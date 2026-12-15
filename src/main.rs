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
