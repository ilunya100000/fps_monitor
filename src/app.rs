use std::os::windows::ffi::OsStrExt;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Write},
    mem::*,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::*,
    ptr::*,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::*,
        Arc,
    },
    time::*,
};
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::*, SystemInformation::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
const SETTINGS: &str = if cfg!(feature = "lite") {
    "lite-settings-03"
} else {
    "settings-03"
};
const CUT: i32 = if cfg!(feature = "lite") { 156 } else { 0 };
const BG: u32 = 0x211912;
const CARD: u32 = 0x34291f;
const WHITE: u32 = 0xfaf6ef;
const MINT: u32 = 0xb5ed58;
const DIM: u32 = 0xc7af97;
const RED: u32 = 0x6876ff;
const NAMES: [&str; 16] = [
    "FPS",
    "Кадр · мс",
    "1% low",
    "Мин. FPS",
    "Макс. FPS",
    "CPU · %",
    "CPU · °C",
    "CPU · МГц",
    "CPU · Вт",
    "GPU · %",
    "GPU · °C",
    "GPU · МГц",
    "GPU · Вт",
    "VRAM · МБ",
    "Вент. RPM",
    "RAM · ГБ",
];
unsafe fn rect(dc: HDC, x: i32, y: i32, b: i32, h: i32, c: u32) {
    let brush = GetStockObject(DC_BRUSH);
    SetDCBrushColor(dc, c);
    FillRect(
        dc,
        &RECT {
            left: x,
            top: y,
            right: x + b,
            bottom: y + h,
        },
        brush,
    );
}
unsafe fn label(dc: HDC, x: i32, y: i32, size: i32, c: u32, s: &str) {
    let f = CreateFontW(
        -size,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        1,
        0,
        0,
        4,
        0,
        w("Segoe UI").as_ptr(),
    );
    let old = SelectObject(dc, f);
    SetTextColor(dc, c);
    SetBkMode(dc, 1);
    let a = w(s);
    TextOutW(dc, x, y, a.as_ptr(), (a.len() - 1) as i32);
    SelectObject(dc, old);
    DeleteObject(f);
}
enum Event {
    Frame(u32, u64, f64),
    Sensors(String),
    Source(u32, String),
    Stopped,
}
type Streams = HashMap<u64, VecDeque<(Instant, f64)>>;
struct App {
    panel: HWND,
    hud: HWND,
    dir: PathBuf,
    rx: Receiver<(Instant, Event)>,
    target: Arc<AtomicU32>,
    scratch: Vec<f64>,
    children: Vec<Child>,
    data: Streams,
    hw: Vec<String>,
    last: Instant,
    pid: u32,
    pin: bool,
    pm: bool,
    failure: String,
    sources: std::collections::BTreeMap<u32, (String, Instant)>,
    values: [String; 16],
    extra: [String; 3],
    hist: VecDeque<f64>,
    cfg: [usize; 8],
    log: Option<fs::File>,
    status: String,
    buttons: Vec<(i32, i32, i32, i32, usize)>,
}
impl App {
    fn start(
        &mut self,
        pm: bool,
        mut cmd: Command,
        tx: SyncSender<(Instant, Event)>,
        tmp: &PathBuf,
    ) {
        cmd.current_dir(tmp)
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stderr(
                fs::File::create(self.dir.join(if pm { "frames.err" } else { "sensors.err" }))
                    .map(Stdio::from)
                    .unwrap_or_else(|_| Stdio::null()),
            );
        let mut p = match cmd.spawn() {
            Ok(p) => p,
            Err(e) => {
                if pm {
                    self.failure = format!("Ошибка запуска: {}", e.raw_os_error().unwrap_or(0));
                    let _ = fs::write(self.dir.join("frames.err"), e.to_string());
                }
                return;
            }
        };
        {
            let out = p.stdout.take().unwrap();
            self.children.push(p);
            let target = self.target.clone();
            std::thread::spawn(move || {
                let mut stream = BufReader::new(out);
                let mut buf = vec![];
                let mut seen = std::collections::HashSet::new();
                let mut reset = Instant::now();
                while let Ok(n) = stream.read_until(b'\n', &mut buf) {
                    if n == 0 {
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf);
                    if pm {
                        let pid = target.load(Ordering::Relaxed);
                        if reset.elapsed().as_secs() >= 1 {
                            seen.clear();
                            reset = Instant::now();
                        }
                        let Some(actual) =
                            line.split(',').nth(1).and_then(|s| s.parse::<u32>().ok())
                        else {
                            buf.clear();
                            continue;
                        };
                        if actual != pid && seen.contains(&actual) {
                            buf.clear();
                            continue;
                        }
                        if let Some((chain, v)) = super::parse(&line, actual) {
                            if actual != id() && seen.len() < 128 && seen.insert(actual) {
                                let name = line
                                    .split(',')
                                    .next()
                                    .unwrap_or("")
                                    .chars()
                                    .take(28)
                                    .collect();
                                let _ = tx.try_send((Instant::now(), Event::Source(actual, name)));
                            }
                            if actual != pid {
                                buf.clear();
                                continue;
                            }
                            if tx
                                .send((Instant::now(), Event::Frame(pid, chain, v)))
                                .is_err()
                            {
                                return;
                            }
                        }
                    } else if tx
                        .send((Instant::now(), Event::Sensors(line.trim().into())))
                        .is_err()
                    {
                        return;
                    }
                    buf.clear();
                }
                let _ = tx.send((
                    Instant::now(),
                    if pm {
                        Event::Stopped
                    } else {
                        Event::Sensors(String::new())
                    },
                ));
            });
        }
    }
    unsafe fn elevate(&mut self) {
        if IsUserAnAdmin() != 0 {
            self.status = "Уже запущено с правами".into();
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        for k in [16, 17, 20, 24] {
            UnregisterHotKey(self.panel, k);
        }
        let res = ShellExecuteW(
            self.panel,
            w("runas").as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
        if res as usize > 32 {
            PostQuitMessage(0)
        } else {
            self.status = "Перезапуск отменён".into();
            for (i, k) in [16, 17, 20, 24].iter().enumerate() {
                RegisterHotKey(
                    self.panel,
                    *k,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    VK_F8 as u32 + i as u32,
                );
            }
        }
    }
    unsafe fn tick(&mut self) {
        self.sources.retain(|_, (_, t)| t.elapsed().as_secs() < 4);
        let mut prompt = false;
        let mut p = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut p);
        if !self.pin && p != 0 && p != id() && p != self.pid {
            self.pid = p;
            self.hist.clear()
        }
        if self.target.swap(self.pid, Ordering::Relaxed) != self.pid {
            self.data.clear()
        }
        for (t, event) in self.rx.try_iter().take(4096) {
            match event {
                Event::Source(pid, name) => {
                    self.sources.insert(pid, (name, t));
                }
                Event::Stopped => {
                    self.pm = false;
                    let log = fs::read(self.dir.join("frames.err")).unwrap_or_default();
                    let denied = super::denied(&log);
                    self.failure = if denied {
                        "Нет доступа к ETW"
                    } else {
                        "PresentMon остановлен · frames.err"
                    }
                    .into();
                    prompt = denied && IsUserAnAdmin() == 0;
                }
                Event::Frame(pid, key, v) if pid == self.pid => {
                    self.pm = true;
                    if self.data.len() < 8 || self.data.contains_key(&key) {
                        let q = self.data.entry(key).or_default();
                        if q.len() == 8192 {
                            q.pop_front();
                        }
                        q.push_back((t, v));
                    }
                }
                Event::Sensors(s) => {
                    self.hw = s.split('|').map(String::from).collect();
                    self.last = t
                }
                _ => (),
            }
        }
        if prompt && MessageBoxW(self.panel,w("Windows отказала в доступе к счётчикам кадров. Перезапустить Pulse от имени администратора?").as_ptr(),w("Pulse · FPS").as_ptr(),MB_YESNO|MB_ICONQUESTION)==IDYES{self.elevate();return}
        self.data.retain(|_, q| {
            while q.front().is_some_and(|(t, _)| t.elapsed().as_secs() >= 5) {
                q.pop_front();
            }
            !q.is_empty()
        });
        self.extra.fill("—".into());
        self.values.fill("—".into());
        let mut fps = 0.;
        if let Some(q) = self
            .data
            .values()
            .filter(|q| q.back().unwrap().0.elapsed().as_millis() < 1500)
            .max_by_key(|q| q.len())
        {
            let a = &mut self.scratch;
            a.clear();
            a.extend(q.iter().map(|x| x.1));
            let mut s = super::stats(a);
            self.extra[0] = format!("{:.0}", s[0]);
            let now = Instant::now();
            let (count, sum) = q
                .iter()
                .rev()
                .take_while(|x| now.duration_since(x.0).as_millis() < 1000)
                .fold((0usize, 0.), |(n, sum), x| (n + 1, sum + x.1));
            if count > 0 {
                s[0] = 1000. * count as f64 / sum
            }
            fps = s[0];
            for i in 0..5 {
                if i != 2 || a.len() >= 100 {
                    self.values[i] = format!("{:.1}", s[i])
                }
            }
        }
        self.pm = fps > 0.;
        self.hist.push_back(fps);
        if self.hist.len() > 120 {
            self.hist.pop_front();
        }
        if self.last.elapsed().as_secs() > 4 {
            self.hw.clear()
        }
        let off = self.gpu();
        if let Some(v) = self
            .hw
            .get(off + 7)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        {
            self.extra[2] = format!("{v:.3}")
        }
        for i in 0..10 {
            if let Some(s) = self.hw.get(if i < 4 { i } else { off + 1 + i - 4 }) {
                if let Ok(n) = s.parse::<f64>() {
                    if n.is_finite() {
                        self.values[i + 5] = format!("{n:.1}")
                    }
                }
            }
        }
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of_val(&m) as _;
        if GlobalMemoryStatusEx(&mut m) != 0 {
            self.extra[1] = format!("{:.1}", m.ullTotalPhys as f64 / 1073741824.);
            self.values[15] = format!(
                "{:.1}",
                (m.ullTotalPhys - m.ullAvailPhys) as f64 / 1073741824.
            )
        }
        if let Some(f) = &mut self.log {
            if writeln!(
                f,
                "{};{};{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis(),
                self.pid,
                self.values.join(";")
            )
            .is_err()
            {
                self.log = None;
                self.status = "Ошибка записи CSV".into()
            }
        }
        self.place();
        if IsIconic(self.panel) == 0 {
            InvalidateRect(self.panel, null(), 0);
        }
        if self.cfg[1] != 0 {
            InvalidateRect(self.hud, null(), 0);
        }
    }
    fn gpu(&self) -> usize {
        4 + 8 * (self.cfg[5] % ((self.hw.len().saturating_sub(4) / 8).max(1)))
    }
    unsafe fn place(&self) {
        if self.cfg[1] == 0 {
            if IsWindowVisible(self.hud) != 0 {
                ShowWindow(self.hud, SW_HIDE);
            }
            return;
        }
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of_val(&mi) as _;
        GetMonitorInfoW(
            MonitorFromWindow(
                if self.cfg[6] == 0 {
                    GetForegroundWindow()
                } else {
                    self.panel
                },
                2,
            ),
            &mut mi,
        );
        let r = mi.rcMonitor;
        let z = self.cfg[3] as i32;
        let (rows, cols) = super::grid(self.cfg[0]);
        let b = (4 + 5 * cols as i32).max(12) * z + 16;
        let h = 16 + (z + 9) * rows as i32 + 44 * self.cfg[4] as i32;
        let a = self.cfg[2];
        let x = match a % 3 {
            0 => r.left + 16,
            1 => (r.left + r.right - b) / 2,
            _ => r.right - b - 16,
        };
        let y = if a < 3 { r.top + 16 } else { r.bottom - h - 16 };
        let mut prev: RECT = zeroed();
        if IsWindowVisible(self.hud) != 0
            && GetWindowRect(self.hud, &mut prev) != 0
            && (prev.left, prev.top, prev.right, prev.bottom) == (x, y, x + b, y + h)
        {
            return;
        }
        SetWindowPos(
            self.hud,
            HWND_TOPMOST,
            x,
            y,
            b,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    unsafe fn action(&mut self, i: usize) {
        if cfg!(feature = "lite") && matches!(i, 5..=14 | 21) {
            self.status = "Lite · только FPS и RAM".into();
            InvalidateRect(self.panel, null(), 0);
            return;
        }
        if i == 26 {
            self.elevate();
            return;
        }
        if i == 27 {
            if let Some((&pid, _)) = self
                .sources
                .iter()
                .find(|(p, _)| **p > self.pid)
                .or_else(|| self.sources.iter().next())
            {
                self.pid = pid;
                self.pin = true;
                self.hist.clear();
                self.status.clear();
            } else {
                self.status = "Нет активных источников".into()
            }
            return;
        }
        let c = &mut self.cfg;
        match i {
            0..=15 => c[0] ^= 1 << i,
            16 => c[1] ^= 1,
            17 => c[2] = (c[2] + 1) % 6,
            18 => c[3] = if c[3] >= 28 { 14 } else { c[3] + 2 },
            19 => c[4] ^= 1,
            20 => {
                if !self.pin {
                    let mut pid = 0;
                    GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
                    if pid != 0 && pid != id() {
                        self.pid = pid;
                        self.hist.clear();
                    }
                }
                self.pin = !self.pin && self.pid != 0
            }
            21 => c[5] = (c[5] + 1) % ((self.hw.len().saturating_sub(4) / 8).max(1)),
            22 => c[6] ^= 1,
            23 => c[7] = if c[7] >= 100 { 70 } else { c[7] + 10 },
            24 => {
                if self.log.take().is_none() {
                    let name = format!(
                        "Pulse-{}.csv",
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis()
                    );
                    match fs::File::create(self.dir.join(&name)) {
                        Ok(mut f) => {
                            let _ = writeln!(f, "\u{feff}unix_ms;PID;{}", NAMES.join(";"));
                            self.log = Some(f);
                            self.status = name
                        }
                        Err(_) => self.status = "Ошибка CSV".into(),
                    }
                }
            }
            25 => {
                let _ = Command::new("explorer.exe").arg(&self.dir).spawn();
            }
            _ => return,
        }
        if c[0] == 0 && c[4] == 0 {
            c[0] = 1
        }
        let _ = fs::write(self.dir.join(SETTINGS), c.map(|n| n.to_string()).join(" "));
        SetLayeredWindowAttributes(self.hud, 0, (c[7] * 255 / 100) as u8, LWA_ALPHA);
        self.place();
        if IsIconic(self.panel) == 0 {
            InvalidateRect(self.panel, null(), 0);
        }
        if self.cfg[1] != 0 {
            InvalidateRect(self.hud, null(), 0);
        }
    }
    fn color(&self, i: usize) -> u32 {
        if matches!(i, 6 | 10) && self.values[i].parse::<f64>().unwrap_or_default() >= 90. {
            RED
        } else {
            MINT
        }
    }
    unsafe fn graph(&self, d: HDC, x: i32, y: i32, b: i32) {
        let peak = self.hist.iter().copied().fold(60., f64::max);
        for (i, v) in self.hist.iter().rev().enumerate() {
            let h = (v * 38. / peak) as i32;
            rect(
                d,
                x + b - (i as i32 + 1) * b / 120,
                y + 40 - h,
                (b / 120).max(1),
                h,
                MINT,
            )
        }
    }
    unsafe fn draw(&mut self, win: HWND) {
        if IsIconic(win) != 0 {
            ValidateRect(win, null());
            return;
        }
        let mut ps = zeroed();
        let out = BeginPaint(win, &mut ps);
        let mut r = zeroed();
        GetClientRect(win, &mut r);
        let d = CreateCompatibleDC(out);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = r.right;
        info.bmiHeader.biHeight = -r.bottom;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(out, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() {
            DeleteDC(d);
            EndPaint(win, &ps);
            return;
        }
        let old = SelectObject(d, bmp);
        rect(d, 0, 0, r.right, r.bottom, BG);
        let c = self.cfg;
        if win == self.hud {
            let z = c[3] as i32;
            let mut y = 7;
            for (title, accent, fields) in super::GROUPS {
                let mut col = 0;
                for &(slot, bit, unit) in fields {
                    if c[0] & (1 << bit) == 0 {
                        continue;
                    }
                    if col == 0 {
                        if y > 7 {
                            rect(d, 10, y - 2, r.right - 20, 1, CARD)
                        }
                        rect(d, 0, y + 3, 3, z, accent);
                        label(d, 12, y, z, accent, title);
                    }
                    let value = if slot < 16 {
                        &self.values[slot]
                    } else {
                        &self.extra[slot - 16]
                    };
                    let value = match (slot, value.parse::<f64>()) {
                        (13, Ok(v)) => format!("{:.1}", v / 1024.),
                        (1 | 15 | 17 | 18, _) => value.clone(),
                        (_, Ok(v)) => format!("{v:.0}"),
                        _ => value.clone(),
                    };
                    let color = if matches!(slot, 6 | 10) && self.color(slot) == RED {
                        RED
                    } else if slot == 1 {
                        0x629FFF
                    } else if slot == 2 {
                        MINT
                    } else if slot == 0 && value.parse::<u32>().is_ok_and(|n| n < 30) {
                        RED
                    } else {
                        WHITE
                    };
                    let x = (7 + 5 * col) * z;
                    SetTextAlign(d, TA_RIGHT);
                    label(d, x, y, z, color, &value);
                    SetTextAlign(d, TA_LEFT);
                    label(d, x + 4, y + z / 3, z * 3 / 5, DIM, unit);
                    col += 1;
                }
                if col > 0 {
                    y += z + 9
                }
            }
            if c[4] > 0 {
                self.graph(d, 8, y, r.right - 16)
            }
        } else {
            self.buttons.clear();
            label(d, 20, 12, 29, MINT, "PULSE");
            label(
                d,
                135,
                21,
                15,
                DIM,
                &format!(
                    "PID {}   /   {}   /   {}",
                    self.pid,
                    if !self.failure.is_empty() {
                        self.failure.as_str()
                    } else if self.pm {
                        "Захват FPS"
                    } else if self.pid == 0 {
                        "Откройте игру"
                    } else if self.sources.is_empty() {
                        "Ожидание кадров"
                    } else {
                        "Смените процесс"
                    },
                    if self.hw.len() >= 4 {
                        "Датчики подключены"
                    } else {
                        if cfg!(feature = "lite") {
                            "Lite · FPS + RAM"
                        } else {
                            "Нет датчиков"
                        }
                    }
                ),
            );
            self.graph(d, 20, 52, 640);
            for pos in 0..if CUT > 0 { 6usize } else { 16usize } {
                let i = if CUT > 0 && pos == 5 { 15 } else { pos };
                let x = 20 + (pos % 4) as i32 * 162;
                let y = 108 + (pos / 4) as i32 * 66;
                rect(d, x, y, 154, 58, CARD);
                let on = c[0] & (1 << i) != 0;
                if on {
                    rect(d, x, y, 3, 58, MINT)
                }
                label(d, x + 11, y + 4, 14, if on { WHITE } else { DIM }, NAMES[i]);
                label(d, x + 11, y + 21, 23, self.color(i), &self.values[i]);
                self.buttons.push((x, y, 154, 58, i));
            }
            label(
                d,
                20,
                373 - if CUT > 0 { 132 } else { 0 },
                15,
                DIM,
                "Нажмите на показатель, чтобы добавить его в оверлей или убрать.",
            );
            let gpu = self.hw.get(self.gpu()).map(String::as_str).unwrap_or("");
            if CUT == 0 {
                label(d, 20, 397, 15, WHITE, &format!("GPU   {}", gpu));
            }
            let opts = [
                format!("F8   Оверлей {}", if c[1] > 0 { "вкл" } else { "выкл" }),
                format!(
                    "F9   {}",
                    [
                        "↖ Слева",
                        "↑ Центр",
                        "↗ Справа",
                        "↙ Слева",
                        "↓ Центр",
                        "↘ Справа"
                    ][c[2]]
                ),
                format!("Шрифт   {} px", c[3]),
                format!("График   {}", if c[4] > 0 { "вкл" } else { "выкл" }),
                if self.pin {
                    "F10   Открепить"
                } else {
                    "F10   Закрепить"
                }
                .into(),
                "Сменить GPU".into(),
                if c[6] == 0 {
                    "Экран игры"
                } else {
                    "Экран панели"
                }
                .into(),
                format!("Видимость {}%", c[7]),
                if self.log.is_some() {
                    "F11   Стоп CSV"
                } else {
                    "F11   Запись CSV"
                }
                .into(),
                "Открыть папку".into(),
            ];
            for (j, s) in opts.iter().enumerate() {
                if CUT > 0 && j == 5 {
                    continue;
                }
                let pos = if CUT > 0 && j > 5 { j - 1 } else { j };
                let x = 20 + (pos % 4) as i32 * 162;
                let y = 430 - CUT + (pos / 4) as i32 * 49;
                rect(d, x, y, 154, 41, CARD);
                label(
                    d,
                    x + 9,
                    y + 10,
                    16,
                    if matches!(j, 0 | 8) { MINT } else { WHITE },
                    s,
                );
                self.buttons.push((x, y, 154, 41, 16 + j));
            }
            label(d, 345, 539 - CUT, 14, DIM, &self.status);
            let y = 580 - CUT;
            for (x, b, k, text) in [
                (
                    20,
                    220,
                    26,
                    if IsUserAnAdmin() != 0 {
                        "Права администратора ✓"
                    } else {
                        "Запуск от администратора"
                    },
                ),
                (248, 166, 27, "Сменить процесс"),
            ] {
                rect(d, x, y, b, 32, CARD);
                label(d, x + 8, y + 5, 15, MINT, text);
                self.buttons.push((x, y, b, 32, k));
            }
            label(
                d,
                422,
                y + 5,
                14,
                DIM,
                self.sources
                    .get(&self.pid)
                    .map(|x| x.0.as_str())
                    .unwrap_or("Ctrl + Alt + F8–F11"),
            );
        }
        BitBlt(out, 0, 0, r.right, r.bottom, d, 0, 0, SRCCOPY);
        SelectObject(d, old);
        DeleteObject(bmp);
        DeleteDC(d);
        EndPaint(win, &ps);
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, a: usize, b: isize) -> isize {
    if m == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(h, m, a, b)
}
pub unsafe fn run() {
    SetProcessDPIAware();
    let ins = GetModuleHandleW(null());
    let class = w("PulseMonitorRust");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        lpszClassName: class.as_ptr(),
        hInstance: ins,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 680,
        bottom: 620 - CUT,
    };
    AdjustWindowRect(&mut r, style, 0);
    let panel = CreateWindowExW(
        0,
        class.as_ptr(),
        w(if CUT > 0 {
            "Pulse Lite 0.3.1"
        } else {
            "Pulse Full 0.3.1   /   Мониторинг"
        })
        .as_ptr(),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        r.right - r.left,
        r.bottom - r.top,
        null_mut(),
        null_mut(),
        ins,
        null(),
    );
    let hud = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
        class.as_ptr(),
        w("Pulse HUD").as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        ins,
        null(),
    );
    if panel.is_null() || hud.is_null() {
        return;
    }
    let dir =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("PulseMonitor");
    let tmp = dir.join(format!(
        "run-{}-{}",
        id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    if fs::create_dir_all(&tmp).is_err() {
        MessageBoxW(
            panel,
            w("Не удалось создать папку PulseMonitor").as_ptr(),
            class.as_ptr(),
            0,
        );
        return;
    }
    let mut cfg = [0xAEFF, 1, 0, 18, 0, 0, 0, 90];
    if let Ok(s) = fs::read_to_string(dir.join(SETTINGS)) {
        let v: Vec<usize> = s
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if v.len() == 8
            && v[2] < 6
            && (14..=28).contains(&v[3])
            && v[4] <= 1
            && (70..=100).contains(&v[7])
        {
            cfg.copy_from_slice(&v)
        }
    }
    let (tx, rx) = sync_channel(2048);
    if cfg!(feature = "lite") {
        cfg[0] &= 0x801f;
        if cfg[0] == 0 {
            cfg[0] = 1
        }
    }
    let mut app = App {
        panel,
        hud,
        dir,
        rx,
        target: Arc::new(AtomicU32::new(0)),
        scratch: Vec::new(),
        children: vec![],
        data: HashMap::new(),
        hw: vec![],
        last: Instant::now(),
        pid: 0,
        pin: false,
        pm: false,
        failure: String::new(),
        sources: Default::default(),
        values: Default::default(),
        extra: Default::default(),
        hist: VecDeque::new(),
        cfg,
        log: None,
        status: String::new(),
        buttons: vec![],
    };
    let _ = fs::write(
        app.dir.join("PresentMon-LICENSE.txt"),
        include_bytes!("../PM.txt"),
    );
    let _ = fs::write(
        app.dir.join("LibreHardwareMonitor-MPL.txt"),
        include_bytes!("../MPL.txt"),
    );
    let _ = fs::write(app.dir.join("README.txt"), include_bytes!("../README.txt"));
    let files: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/files.rs"));
    for (name, bytes) in files {
        let _ = fs::write(tmp.join(name), bytes);
    }
    let pm = tmp.join("PresentMon.exe");
    let _ = fs::write(&pm, include_bytes!("../PresentMon.exe"));
    let session = format!("PulseRust{}", id());
    let mut cmd = Command::new(&pm);
    cmd.args([
        "--output_stdout",
        "--v1_metrics",
        "--no_console_stats",
        "--no_track_gpu",
        "--no_track_input",
        "--session_name",
        &session,
    ]);
    app.start(true, cmd, tx.clone(), &tmp);
    #[cfg(not(feature = "lite"))]
    app.start(false, Command::new(tmp.join("Sensors.exe")), tx, &tmp);
    for (i, k) in [16, 17, 20, 24].iter().enumerate() {
        if RegisterHotKey(
            panel,
            *k,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_F8 as u32 + i as u32,
        ) == 0
        {
            app.status = "Горячая клавиша занята".into()
        }
    }
    SetLayeredWindowAttributes(hud, 0, (cfg[7] * 255 / 100) as u8, LWA_ALPHA);
    ShowWindow(panel, SW_SHOW);
    SetTimer(panel, 1, 500, None);
    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        if msg.hwnd == panel || msg.hwnd == hud {
            match msg.message {
                WM_PAINT => {
                    app.draw(msg.hwnd);
                    continue;
                }
                WM_TIMER => {
                    app.tick();
                    continue;
                }
                WM_HOTKEY => {
                    app.action(msg.wParam);
                    continue;
                }
                WM_LBUTTONUP => {
                    let x = msg.lParam as i32 & 65535;
                    let y = msg.lParam as i32 >> 16;
                    if let Some(&(_, _, _, _, i)) = app
                        .buttons
                        .iter()
                        .find(|&&(a, b, l, h, _)| x >= a && x < a + l && y >= b && y < b + h)
                    {
                        app.action(i)
                    }
                    continue;
                }
                _ => (),
            }
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let _ = Command::new(pm)
        .args(["--session_name", &session, "--terminate_existing_session"])
        .creation_flags(0x08000000)
        .status();
    for mut child in app.children {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_dir_all(tmp);
}
