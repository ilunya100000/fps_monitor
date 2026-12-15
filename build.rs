use std::{env, fs, path::PathBuf};
fn main() {
    let mut s = String::from("&[");
    for entry in fs::read_dir("lib").unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() && p.extension().unwrap() == "dll" {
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
