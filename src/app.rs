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
    "lite-settings-04"
} else {
    "settings-04"
};
const CUT: i32 = if cfg!(feature = "lite") { 156 } else { 0 };
const BG: u32 = 0x19130f;
const CARD: u32 = 0x30261f;
const WHITE: u32 = 0xfaf6ef;
const MINT: u32 = 0xc9ed61;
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
const PALETTES: [[u32; 4]; 4] = [
    [0x74eaff, 0xb7ed55, 0xffb56d, 0xff95cd],
    [0xffef68, 0xffab86, 0xff93eb, 0xc4ffa9],
    [0x88caff, 0x8790ff, 0xb977ff, 0xe29bff],
    [0xf6f6f6, 0xe0e0e0, 0xcdcdcd, 0xbebebe],
];
fn group(i: usize) -> usize {
    match i {
        0..=4 => 0,
        5..=8 => 2,
        9..=14 => 1,
        _ => 3,
    }
}
unsafe fn tile(d: HDC, x: i32, y: i32, w: i32, h: i32, color: u32) {
    let old = SelectObject(d, GetStockObject(DC_BRUSH));
    let pen = SelectObject(d, GetStockObject(NULL_PEN));
    SetDCBrushColor(d, color);
    RoundRect(d, x, y, x + w, y + h, 14, 14);
    SelectObject(d, old);
    SelectObject(d, pen);
}
unsafe fn hud_label(d: HDC, x: i32, y: i32, z: i32, color: u32, s: &str, outline: bool) {
    if outline {
        for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
            label(d, x + dx, y + dy, z, 0x010101, s)
        }
    }
    label(d, x, y, z, color, s)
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
    cfg: [usize; 13],
    edit: bool,
    drag: Option<(i32, i32)>,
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
        for k in [28, 16, 17, 20, 24] {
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
            for (i, k) in [28, 16, 17, 20, 24].iter().enumerate() {
                RegisterHotKey(
                    self.panel,
                    *k,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    VK_F7 as u32 + i as u32,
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
    unsafe fn appearance(&self) {
        let style = GetWindowLongW(self.hud, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            self.hud,
            GWL_EXSTYLE,
            if self.edit {
                style & !WS_EX_TRANSPARENT
            } else {
                style | WS_EX_TRANSPARENT
            } as i32,
        );
        let clear = self.cfg[8] == 1 && !self.edit;
        SetLayeredWindowAttributes(
            self.hud,
            BG,
            if self.edit {
                255
            } else {
                (self.cfg[7] * 255 / 100) as u8
            },
            LWA_ALPHA | if clear { LWA_COLORKEY } else { 0 },
        );
    }
    fn save(&self) {
        let _ = fs::write(
            self.dir.join(SETTINGS),
            self.cfg.map(|n| n.to_string()).join(" "),
        );
    }
    unsafe fn shift(&mut self, x: i32, y: i32) {
        self.cfg[2] = 6;
        self.cfg[10] = x as u32 as usize;
        self.cfg[11] = y as u32 as usize;
        self.place();
        InvalidateRect(self.panel, null(), 0);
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
            if self.cfg[2] == 6 {
                MonitorFromPoint(
                    POINT {
                        x: self.cfg[10] as i32,
                        y: self.cfg[11] as i32,
                    },
                    2,
                )
            } else {
                MonitorFromWindow(
                    if self.cfg[6] == 0 {
                        GetForegroundWindow()
                    } else {
                        self.panel
                    },
                    2,
                )
            },
            &mut mi,
        );
        let r = mi.rcMonitor;
        let z = self.cfg[3] as i32;
        let (rows, cols) = super::grid(self.cfg[0]);
        let b = (4 + 5 * cols as i32).max(12) * z + 16;
        let h = 16
            + (z + if self.cfg[12] == 1 { 4 } else { 9 }) * rows as i32
            + 44 * self.cfg[4] as i32;
        let a = self.cfg[2];
        let x = match a % 3 {
            0 => r.left + 16,
            1 => (r.left + r.right - b) / 2,
            _ => r.right - b - 16,
        };
        let y = if a < 3 { r.top + 16 } else { r.bottom - h - 16 };
        let (x, y) = if a == 6 {
            (self.cfg[10] as i32, self.cfg[11] as i32)
        } else {
            (x, y)
        };
        let (x, y) = super::bounded(x, y, b, h, [r.left, r.top, r.right, r.bottom]);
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
            16 => {
                self.edit = false;
                c[1] ^= 1
            }
            28 => {
                self.edit = !self.edit;
                c[1] = 1
            }
            29 => c[8] ^= 1,
            30 => c[9] = (c[9] + 1) % 4,
            31 => c[12] ^= 1,
            32 => {
                c[0] = 0xAEFF;
                if CUT > 0 {
                    c[0] &= 0x801f
                }
                c[2] = 0;
                c[3] = 18;
                c[4] = 0;
                c[7] = 90;
                c[8] = 0;
                c[9] = 0;
                c[12] = 0;
                self.edit = false
            }
            33 => c[3] = if c[3] <= 14 { 28 } else { c[3] - 2 },
            17 => c[2] = if c[2] == 6 { 0 } else { (c[2] + 1) % 6 },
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
            22 => {
                c[6] ^= 1;
                if c[2] == 6 {
                    c[2] = 0
                }
            }
            23 => c[7] = if c[7] >= 100 { 40 } else { c[7] + 10 },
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
        self.save();
        self.appearance();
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
            let clear = c[8] == 1 && !self.edit;
            let mut y = 7;
            if self.edit {
                rect(d, 0, 0, r.right, 3, MINT)
            }
            for (index, (title, _, fields)) in super::GROUPS.into_iter().enumerate() {
                let accent = PALETTES[c[9]][index];
                let mut col = 0;
                for &(slot, bit, unit) in fields {
                    if c[0] & (1 << bit) == 0 {
                        continue;
                    }
                    if col == 0 {
                        if y > 7 && !clear && c[12] == 0 {
                            rect(d, 10, y - 2, r.right - 20, 1, CARD)
                        }
                        if !clear {
                            rect(d, 0, y + 3, 3, z, accent);
                        }
                        hud_label(d, 12, y, z, accent, title, clear);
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
                    hud_label(
                        d,
                        x,
                        y,
                        z,
                        if color == WHITE { accent } else { color },
                        &value,
                        clear,
                    );
                    SetTextAlign(d, TA_LEFT);
                    hud_label(d, x + 4, y + z / 3, z * 3 / 5, WHITE, unit, clear);
                    col += 1;
                }
                if col > 0 {
                    y += z + if c[12] == 1 { 4 } else { 9 }
                }
            }
            if c[4] > 0 {
                self.graph(d, 8, y, r.right - 16)
            }
        } else {
            let mut buttons = std::mem::take(&mut self.buttons);
            buttons.clear();
            let palette = PALETTES[c[9]];
            let accent = palette[1];
            let mut button = |x, y, b, h, k, text: &str, on: bool| {
                tile(d, x, y, b, h, if on { accent } else { CARD });
                label(
                    d,
                    x + 12,
                    y + (h - 20) / 2,
                    15,
                    if on { BG } else { WHITE },
                    text,
                );
                buttons.push((x, y, b, h, k));
            };
            for (i, h) in [10, 22, 32, 17].iter().enumerate() {
                tile(d, 22 + i as i32 * 7, 36 - h / 2, 6, *h, palette[i]);
            }
            label(d, 61, 13, 32, WHITE, "Pulse");
            label(
                d,
                155,
                26,
                14,
                accent,
                if CUT == 0 {
                    "FULL   /   0.4"
                } else {
                    "LITE   /   0.4"
                },
            );
            let state = if !self.failure.is_empty() {
                self.failure.as_str()
            } else if self.pm {
                "Захват FPS"
            } else if self.pid == 0 {
                "Откройте игру"
            } else if self.sources.is_empty() {
                "Ожидание кадров"
            } else {
                "Смените процесс"
            };
            label(
                d,
                264,
                25,
                14,
                if self.failure.is_empty() { DIM } else { RED },
                &format!("{}   ·   PID {}", state, self.pid),
            );
            rect(d, 562, 0, 342, 636, 0x231c16);
            label(d, 584, 17, 24, WHITE, "Оверлей");
            button(
                758,
                15,
                124,
                37,
                16,
                if c[1] == 1 {
                    "F8   Включён"
                } else {
                    "F8   Скрыт"
                },
                c[1] == 1,
            );
            tile(d, 20, 70, 522, 94, 0x29211a);
            label(d, 36, 81, 13, palette[0], "FPS   /   60 с");
            label(d, 34, 99, 34, WHITE, &self.values[0]);
            for y in [91, 111, 131, 151] {
                rect(d, 162, y, 360, 1, CARD)
            }
            self.graph(d, 162, 107, 360);
            label(d, 20, 177, 18, WHITE, "Показатели");
            label(
                d,
                167,
                180,
                14,
                DIM,
                "Нажмите на карточку для показа в игре",
            );
            let order: &[usize] = if CUT == 0 {
                &[0, 1, 2, 3, 4, 15, 13, 14, 9, 10, 11, 12, 5, 6, 7, 8]
            } else {
                &[0, 1, 2, 3, 4, 15]
            };
            for (pos, &i) in order.iter().enumerate() {
                let n = if CUT == 0 { 4 } else { 3 };
                let width = 528 / n;
                let h = if CUT == 0 { 62 } else { 125 };
                let x = 20 + pos as i32 % n * width;
                let y = 207 + pos as i32 / n * h;
                let color = palette[group(i)];
                let on = c[0] & (1 << i) != 0;
                tile(d, x, y, width - 6, h - 6, if on { CARD } else { 0x241d18 });
                label(d, x + 10, y + 4, 14, color, NAMES[i]);
                tile(
                    d,
                    x + width - 26,
                    y + 9,
                    10,
                    10,
                    if on { color } else { 0x59493e },
                );
                label(
                    d,
                    x + 10,
                    y + if CUT == 0 { 21 } else { 38 },
                    if CUT == 0 { 23 } else { 31 },
                    if self.color(i) == RED {
                        RED
                    } else if on {
                        WHITE
                    } else {
                        DIM
                    },
                    &self.values[i],
                );
            }
            let name = self
                .sources
                .get(&self.pid)
                .map(|x| x.0.as_str())
                .unwrap_or("Автовыбор");
            label(
                d,
                20,
                467,
                15,
                DIM,
                &name.chars().take(28).collect::<String>(),
            );
            button(249, 458, 146, 36, 27, "Смена процесса", false);
            button(
                403,
                458,
                139,
                36,
                20,
                if self.pin {
                    "F10   Отвязать"
                } else {
                    "F10   Закрепить"
                },
                self.pin,
            );
            button(
                20,
                504,
                168,
                38,
                24,
                if self.log.is_some() {
                    "F11   Стоп CSV"
                } else {
                    "F11   Записать CSV"
                },
                self.log.is_some(),
            );
            button(197, 504, 133, 38, 25, "Папка логов", false);
            button(
                339,
                504,
                203,
                38,
                26,
                if IsUserAnAdmin() != 0 {
                    "Администратор  ✓"
                } else {
                    "От администратора"
                },
                false,
            );
            if CUT == 0 {
                button(20, 553, 137, 36, 21, "Сменить GPU", false);
                label(
                    d,
                    171,
                    561,
                    14,
                    palette[1],
                    &self
                        .hw
                        .get(self.gpu())
                        .map(String::as_str)
                        .unwrap_or("Ожидание датчиков")
                        .chars()
                        .take(43)
                        .collect::<String>(),
                );
            } else {
                label(
                    d,
                    20,
                    562,
                    15,
                    DIM,
                    "Lite   /   Опрос датчиков оборудования отключён",
                )
            }
            label(
                d,
                20,
                600,
                14,
                DIM,
                if self.status.is_empty() {
                    "Горячие клавиши    Ctrl + Alt + F7 … F11"
                } else {
                    &self.status
                },
            );
            label(d, 584, 72, 14, DIM, "РАСПОЛОЖЕНИЕ");
            button(
                584,
                99,
                298,
                42,
                28,
                if self.edit {
                    "F7    Готово   ·   закрепить оверлей"
                } else {
                    "F7    Переместить мышью"
                },
                self.edit,
            );
            let mut pos = zeroed();
            GetWindowRect(self.hud, &mut pos);
            label(
                d,
                584,
                148,
                14,
                accent,
                &format!(
                    "X  {}     Y  {}     {}",
                    pos.left,
                    pos.top,
                    if self.edit {
                        "Стрелки  ·  Shift ×10"
                    } else {
                        "Ctrl + Alt + F7"
                    }
                ),
            );
            button(
                584,
                180,
                146,
                37,
                17,
                [
                    "F9   ↖ Слева",
                    "F9   ↑ Центр",
                    "F9   ↗ Справа",
                    "F9   ↙ Слева",
                    "F9   ↓ Центр",
                    "F9   ↘ Справа",
                    "F9   Вручную",
                ][c[2]],
                false,
            );
            button(
                738,
                180,
                144,
                37,
                22,
                if c[2] == 6 {
                    "По координатам"
                } else if c[6] == 0 {
                    "Экран игры"
                } else {
                    "Экран панели"
                },
                false,
            );
            label(d, 584, 240, 14, DIM, "ОФОРМЛЕНИЕ");
            button(
                584,
                270,
                298,
                44,
                30,
                [
                    "Цвета    Спектр",
                    "Цвета    Полярное сияние",
                    "Цвета    Закат",
                    "Цвета    Серебро",
                ][c[9]],
                false,
            );
            for i in 0..4 {
                tile(d, 795 + 19 * i, 285, 14, 14, palette[i as usize]);
            }
            button(
                584,
                324,
                146,
                40,
                29,
                if c[8] == 1 {
                    "Без фона"
                } else {
                    "Тёмный фон"
                },
                c[8] == 1,
            );
            button(
                738,
                324,
                144,
                40,
                23,
                &format!("Видимость  {}%", c[7]),
                false,
            );
            button(584, 374, 51, 40, 33, "  −", false);
            label(d, 660, 382, 17, WHITE, &format!("Шрифт     {} px", c[3]));
            button(831, 374, 51, 40, 18, "  +", false);
            button(
                584,
                424,
                146,
                40,
                31,
                if c[12] == 1 {
                    "Компактно"
                } else {
                    "Свободно"
                },
                c[12] == 1,
            );
            button(738, 424, 144, 40, 19, "График FPS", c[4] == 1);
            rect(d, 584, 486, 298, 1, CARD);
            label(d, 584, 503, 14, DIM, "Перетащите оверлей в режиме F7.");
            label(d, 584, 524, 14, DIM, "Нажмите Enter для фиксации.");
            button(
                584,
                568,
                298,
                42,
                32,
                "Сбросить оформление и позицию",
                false,
            );
            drop(button);
            self.buttons = buttons;
            for (pos, &i) in order.iter().enumerate() {
                let n = if CUT == 0 { 4 } else { 3 };
                let width = 528 / n;
                let h = if CUT == 0 { 62 } else { 125 };
                self.buttons.push((
                    20 + pos as i32 % n * width,
                    207 + pos as i32 / n * h,
                    width - 6,
                    h - 6,
                    i,
                ));
            }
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
        right: 904,
        bottom: 636,
    };
    AdjustWindowRect(&mut r, style, 0);
    let panel = CreateWindowExW(
        0,
        class.as_ptr(),
        w(if CUT > 0 {
            "Pulse Lite 0.4.0"
        } else {
            "Pulse Full 0.4.0   /   Мониторинг"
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
    let mut cfg = [0xAEFF, 1, 0, 18, 0, 0, 0, 90, 0, 0, 0, 0, 0];
    if let Ok(s) = fs::read_to_string(dir.join(SETTINGS)) {
        let v: Vec<usize> = s
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if v.len() == 13
            && v[8] <= 1
            && v[9] < 4
            && v[12] <= 1
            && v[1] <= 1
            && v[6] <= 1
            && v[5] < 128
            && v[2] <= 6
            && (14..=28).contains(&v[3])
            && v[4] <= 1
            && (40..=100).contains(&v[7])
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
        edit: false,
        drag: None,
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
    for (i, k) in [28, 16, 17, 20, 24].iter().enumerate() {
        if RegisterHotKey(
            panel,
            *k,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_F7 as u32 + i as u32,
        ) == 0
        {
            app.status = "Горячая клавиша занята".into()
        }
    }
    app.appearance();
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
                WM_LBUTTONDOWN if msg.hwnd == hud && app.edit => {
                    app.drag = Some((msg.lParam as i32 & 65535, (msg.lParam as i32 >> 16) & 65535));
                    SetCapture(hud);
                    continue;
                }
                WM_MOUSEMOVE if app.drag.is_some() && app.edit => {
                    if GetCapture() == hud {
                        let mut pt = zeroed();
                        GetCursorPos(&mut pt);
                        let (dx, dy) = app.drag.unwrap();
                        app.shift(pt.x - dx, pt.y - dy)
                    } else {
                        app.drag = None
                    }
                    continue;
                }
                WM_LBUTTONUP if msg.hwnd == hud => {
                    app.drag = None;
                    ReleaseCapture();
                    app.save();
                    continue;
                }
                WM_KEYDOWN if app.edit => {
                    let mut r = zeroed();
                    GetWindowRect(hud, &mut r);
                    let delta = if GetKeyState(VK_SHIFT as i32) < 0 {
                        10
                    } else {
                        1
                    };
                    match msg.wParam as u16 {
                        VK_ESCAPE | VK_RETURN => {
                            app.action(28);
                            continue;
                        }
                        VK_UP => r.top -= delta,
                        VK_DOWN => r.top += delta,
                        VK_LEFT => r.left -= delta,
                        VK_RIGHT => r.left += delta,
                        _ => continue,
                    }
                    app.shift(r.left, r.top);
                    app.save();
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
