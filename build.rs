use std::{env, fs, path::PathBuf};
fn main() {
    let mut s = String::from("&[");
    for entry in fs::read_dir("lib").unwrap() {
        let p = entry.unwrap().path();
        if env::var_os("CARGO_FEATURE_LITE").is_none()
            && p.is_file()
            && (p.ends_with("Sensors.exe") || p.extension().unwrap() == "dll")
            && !matches!(
                p.file_stem().unwrap().to_str().unwrap(),
                "Aga.Controls"
                    | "OxyPlot"
                    | "OxyPlot.WindowsForms"
                    | "Microsoft.Win32.TaskScheduler"
            )
        {
            s += &format!(
                "({:?},include_bytes!({:?}) as &[u8]),",
                p.file_name().unwrap(),
                p.canonicalize().unwrap()
            );
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("files.rs"),
        s + "]",
    )
    .unwrap();
    println!("cargo:rerun-if-changed=lib");
}
