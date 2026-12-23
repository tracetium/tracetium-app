//! Symbol library files (`.kicad_sym`) read with the file reader: the fixtures saved by releases 7.0 and 10.0.

use std::path::PathBuf;
use tr_io_kicad::symbols::{read_symbol_lib_file, NEWEST_SYM_VERSION};

fn fixture(folder: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(folder)
        .join("parts.kicad_sym")
}

#[test]
fn place_fixtures_read_with_properties() {
    for (folder, version) in [("place7", 20_220_914), ("place10", NEWEST_SYM_VERSION)] {
        let f = read_symbol_lib_file(&fixture(folder)).unwrap();
        assert_eq!(f.version, version, "{folder}");
        let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.len(), 4, "{folder}: {names:?}");
        assert!(f.warnings.is_empty(), "{folder}: {:?}", f.warnings);

        let dual = f.symbol("DUAL").unwrap();
        assert_eq!(dual.unit_count(), 2, "{folder}");
        assert_eq!((dual.reference(), dual.value()), ("U", "DUAL"), "{folder}");
        assert_eq!(dual.description(), "Two buffers in one package", "{folder}");

        let vbus = f.symbol("VBUS").unwrap();
        assert!(vbus.power, "{folder}");
        assert!(vbus.reference().starts_with("#PWR"), "{folder}");

        let led = f.symbol("LED").unwrap();
        let red = f.symbol("LED_RED").unwrap();
        assert_eq!(red.extends.as_deref(), Some("LED"), "{folder}");
        assert_eq!(red.parts, led.parts, "{folder}");
        assert_eq!(
            (red.reference(), red.value(), red.footprint()),
            ("D", "LED_RED", "syn:LED_0603"),
            "{folder}"
        );
        assert_eq!(red.description(), "Red light emitting diode", "{folder}");
    }
}

#[test]
fn missing_file_is_an_io_error() {
    let e = read_symbol_lib_file(&fixture("no_such_folder")).unwrap_err();
    assert!(e
        .to_string()
        .starts_with("the symbol library file cannot be read"));
}
