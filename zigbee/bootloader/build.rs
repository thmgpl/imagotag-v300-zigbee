//! Udostepnia linkerowi `link/memory.x` i `link/device.x`.

use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["memory.x", "device.x"] {
        let source = PathBuf::from("link").join(name);
        println!("cargo:rerun-if-changed={}", source.display());
        fs::copy(&source, out.join(name)).expect("skopiuj mape pamieci");
    }
    println!("cargo:rustc-link-search={}", out.display());
}
