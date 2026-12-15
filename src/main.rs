#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod app;
fn main() {
    #[cfg(windows)]
    unsafe {
        app::run()
    }
}
fn parse(line: &str) -> Option<(u32, String, f64)> {
    let v: Vec<_> = line.split(',').collect();
    let t: f64 = v.get(9)?.trim().parse().ok()?;
    if !t.is_finite() || t <= 0. {
        return None;
    }
    Some((v[1].parse().ok()?, v[2].into(), t))
}
fn stats(v: &mut [f64]) -> [f64; 5] {
    if v.is_empty() {
        return [0.; 5];
    }
    let last = *v.last().unwrap();
    v.sort_by(f64::total_cmp);
    let fps = |s: &[f64]| 1000. * s.len() as f64 / s.iter().sum::<f64>();
    [
        fps(v),
        last,
        fps(&v[v.len() - v.len().div_ceil(100)..]),
        1000. / v[v.len() - 1],
        1000. / v[0],
    ]
}
#[test]
fn frames() {
    assert_eq!(
        parse("a.exe,42,0x1,DXGI,0,0,0,1,0.03,16.67").unwrap().2,
        16.67
    );
    assert!(parse("header").is_none());
    assert!(parse("x,1,a,b,c,d,e,f,g,NaN").is_none());
    let mut v = [10.; 100];
    v[99] = 50.;
    let s = stats(&mut v);
    assert_eq!(s[2..], [20., 20., 100.]);
    assert!((s[0] - 96.1538).abs() < 0.001);
}
