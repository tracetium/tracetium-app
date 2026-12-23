//! Links the brand program icon into the Windows executable (BRAND.md §1, brand slice 1): the `.ico` becomes a
//! compiled resource file (`build_res.rs`, no resource compiler needed) that the MSVC linker takes as an input.
//! Other targets: nothing to do (Linux / macOS take the icon from the package and the window).

#[path = "build_res.rs"]
mod build_res;

fn main() {
    let ico = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/brand/icons/tracetium.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed=build_res.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    let bytes = std::fs::read(&ico).expect("brand icon assets/brand/icons/tracetium.ico");
    let res = build_res::icon_res(&bytes).expect("valid .ico");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"))
        .join("tracetium_icon.res");
    std::fs::write(&out, res).expect("write the icon resource");
    // link.exe accepts .res inputs directly (it converts them with its built-in cvtres step)
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
