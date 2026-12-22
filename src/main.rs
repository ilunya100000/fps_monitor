#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod app;
fn main() {
    #[cfg(windows)]
    unsafe {
        app::run()
    }
}
fn parse(line: &str, target: u32) -> Option<(u64, f64)> {
    let mut parts = line.split(',');
    if parts.nth(1)?.parse::<u32>().ok()? != target || target == 0 {
        return None;
    }
    let raw = parts.next()?;
    let chain =
        u64::from_str_radix(raw.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()?;
    let t = parts.nth(6)?.trim().parse::<f64>().ok()?;
    (t.is_finite() && t > 0.).then_some((chain, t))
}
fn stats(v: &mut [f64]) -> [f64; 5] {
    if v.is_empty() {
        return [0.; 5];
    }
    let last = *v.last().unwrap();
    let start = v.len() - v.len().div_ceil(100);
    v.select_nth_unstable_by(start, f64::total_cmp);
    let min = v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = v.iter().copied().fold(0., f64::max);
    let fps = |s: &[f64]| 1000. * s.len() as f64 / s.iter().sum::<f64>();
    [fps(v), last, fps(&v[start..]), 1000. / max, 1000. / min]
}
#[test]
fn frames() {
    assert_eq!(
        parse("a.exe,42,0x1,DXGI,0,0,0,1,0.03,16.67", 42).unwrap().1,
        16.67
    );
    assert!(parse("header", 42).is_none());
    assert!(parse("x,1,a,b,c,d,e,f,g,NaN", 1).is_none());
    let mut v = [10.; 100];
    v[99] = 50.;
    let s = stats(&mut v);
    assert_eq!(s[2..], [20., 20., 100.]);
    assert!((s[0] - 96.1538).abs() < 0.001);
}

#[test]
fn filters() {
    let row = "demo,22,0xFa,DXGI,0,0,0,1,0,5";
    assert_eq!(parse(row, 22), Some((250, 5.)));
    assert_eq!(parse(row, 23), None);
    assert_eq!(parse(row, 0), None);
}
#[test]
fn percentiles() {
    for n in [1, 99, 100, 101, 250, 1000, 8192usize] {
        let mut samples: Vec<_> = (0..n).map(|x| ((x * 71) % 99 + 1) as f64).collect();
        let last = samples[n - 1];
        let got = stats(&mut samples);
        samples.sort_by(f64::total_cmp);
        let slow = &samples[n - n.div_ceil(100)..];
        assert_eq!(
            got,
            [
                1000. * n as f64 / samples.iter().sum::<f64>(),
                last,
                1000. * slow.len() as f64 / slow.iter().sum::<f64>(),
                1000. / samples[n - 1],
                1000. / samples[0]
            ]
        );
    }
}

// Value slot, controlling card, compact suffix.
const GROUPS: [(&str, u32, &[(usize, usize, &str)]); 4] = [
    (
        "FPS",
        0xF8F8F8,
        &[
            (0, 0, "fps"),
            (1, 1, "ms"),
            (3, 3, "min"),
            (16, 0, "avg"),
            (4, 4, "max"),
            (2, 2, "1%"),
        ],
    ),
    (
        "GPU",
        0x87EB53,
        &[
            (9, 9, "%"),
            (10, 10, "°C"),
            (11, 11, "MHz"),
            (18, 11, "V"),
            (13, 13, "GB"),
            (12, 12, "W"),
            (14, 14, "rpm"),
        ],
    ),
    (
        "CPU",
        0xFFBD61,
        &[(5, 5, "%"), (6, 6, "°C"), (7, 7, "MHz"), (8, 8, "W")],
    ),
    ("RAM", 0xF7AFAE, &[(15, 15, "GB"), (17, 15, "total")]),
];
fn grid(mask: usize) -> (usize, usize) {
    let mut rows = 0;
    let mut cols = 0;
    for (_, _, fields) in GROUPS {
        let count = fields
            .iter()
            .filter(|(_, bit, _)| mask & (1 << bit) != 0)
            .count();
        if count > 0 {
            rows += 1;
            cols = cols.max(count)
        }
    }
    (rows, cols)
}
#[test]
fn layouts() {
    assert_eq!(grid(0xffff), (4, 7));
    assert_eq!(grid(0x801f), (2, 6));
    assert_eq!(grid(0), (0, 0));
    assert_eq!(grid(1 << 6), (1, 1));
}

fn denied(bytes: &[u8]) -> bool {
    let text = if bytes.starts_with(&[255, 254]) || bytes.get(1) == Some(&0) {
        String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|a| u16::from_le_bytes([a[0], a[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let lower = text.to_ascii_lowercase();
    lower.contains("access denied")
        || lower.contains("performance log users")
        || lower.contains("access is denied")
}
#[test]
fn access_errors() {
    let error = "error: failed to start trace session: access denied.";
    assert!(denied(error.as_bytes()));
    let wide: Vec<_> = format!("\u{FEFF}{error}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(denied(&wide));
    assert!(!denied(
        b"warning: PresentMon requires elevated privilege in order to query processes"
    ));
}

fn bounded(x: i32, y: i32, width: i32, height: i32, area: [i32; 4]) -> (i32, i32) {
    let [l, t, r, b] = area;
    (
        x.clamp(l, (r - width).max(l)),
        y.clamp(t, (b - height).max(t)),
    )
}
#[test]
fn monitor_edges() {
    assert_eq!(
        bounded(-1600, 47, 300, 95, [-1920, 0, 0, 1080]),
        (-1600, 47)
    );
    assert_eq!(bounded(-4, 1070, 300, 95, [-1920, 0, 0, 1080]), (-300, 985));
    assert_eq!(bounded(0, 0, 1100, 600, [0, 0, 800, 600]), (0, 0));
}
