//! Embeds every `toolchains/*.toml` in the binary: adding a toolchain is
//! adding a file, with no Rust to write.

use std::path::Path;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=toolchains");
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("toolchains");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("toolchains/ is missing")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();

    let mut out = String::from("&[\n");
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let name = file.file_name().unwrap().to_str().unwrap();
        out += &format!("    ({name:?}, include_str!({:?})),\n", file.to_str().unwrap());
    }
    out += "]\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("builtin.rs"), out).unwrap();
}
