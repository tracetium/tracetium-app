//! Puts the SolidCraft plugin into the program (`src/solidcraft_live.rs`). It is WebAssembly and built before by
//! `tools/mcad/solidcraft_plugin.sh`; TRACETIUM_SOLIDCRAFT_PLUGIN names the package. Without it the program is built
//! without the plugin and says so in its window.

use std::path::PathBuf;

fn main() {
    const VAR: &str = "TRACETIUM_SOLIDCRAFT_PLUGIN";
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={VAR}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let (mut package, mut version) = (Vec::new(), String::new());
    if let Some(zip) = std::env::var_os(VAR).filter(|v| !v.is_empty()) {
        let mut name = zip.clone();
        name.push(".version");
        for f in [&zip, &name] {
            println!("cargo:rerun-if-changed={}", f.to_string_lossy());
        }
        package = std::fs::read(&zip).expect("the package TRACETIUM_SOLIDCRAFT_PLUGIN names");
        version = std::fs::read_to_string(&name).expect("the .version file beside the package");
    }
    std::fs::write(out.join("solidcraft_plugin.zip"), package).expect("write the package");
    println!(
        "cargo:rustc-env=SOLIDCRAFT_PLUGIN_VERSION={}",
        version.trim()
    );
}
