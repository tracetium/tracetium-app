//! A name a library file cannot hold is refused before anything is written; every name that is taken reads back.
use tr_io_refeda::{pcblib, schlib};

const REFUSED: [&str; 9] = [
    "",
    "A|B",
    "A\0B",
    "A\nB",
    "A/B",
    "A\\B",
    "A:B",
    "A!B",
    "A name of thirty-two characters!",
];
const TAKEN: [&str; 5] = ["PH3-RA", "A=B", "R 0603 (1608)", "10µF ±5 %", "%UTF8%X"];

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr-libname-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_footprint_name_is_stored_whole_or_refused() {
    let dir = dir("pcb");
    let path = dir.join("L.PcbLib");
    let template = pcblib::new_pcblib_bytes("FIRST").unwrap();
    for name in REFUSED.into_iter().chain(["10 kΩ"]) {
        let added = pcblib::add_pcblib_footprint(&template, name, &path);
        assert!(added.is_err() && !path.exists(), "{name:?}");
        assert!(pcblib::new_pcblib_bytes(name).is_err(), "{name:?}");
    }
    for name in TAKEN {
        pcblib::add_pcblib_footprint(&template, name, &path).unwrap();
        let read = pcblib::read_pcblib(&path).unwrap();
        let mut names: Vec<_> = read.iter().map(|f| f.name.as_str()).collect();
        names.sort_by_key(|n| *n != "FIRST");
        assert_eq!(names, ["FIRST", name]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_component_name_is_stored_whole_or_refused() {
    let dir = dir("sch");
    let path = dir.join("L.SchLib");
    let template = schlib::new_schlib_bytes("FIRST").unwrap();
    for name in REFUSED {
        let added = schlib::add_schlib_component(&template, name, &path);
        assert!(added.is_err() && !path.exists(), "{name:?}");
        assert!(schlib::new_schlib_bytes(name).is_err(), "{name:?}");
    }
    for name in TAKEN.into_iter().chain(["10 kΩ"]) {
        schlib::add_schlib_component(&template, name, &path).unwrap();
        let read = schlib::read_schlib(&path).unwrap();
        let mut names: Vec<_> = read.iter().map(|c| c.name.as_str()).collect();
        names.sort_by_key(|n| *n != "FIRST");
        assert_eq!(names, ["FIRST", name]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
