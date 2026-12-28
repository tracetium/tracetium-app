//! A name a library file cannot hold is refused before anything is written; every name that is taken reads back.
use std::io::{Read, Write};
use tr_io_refeda::library_name::same_name;
use tr_io_refeda::{pcblib, schlib};

const REFUSED: [&str; 13] = [
    "",
    "A|B",
    "A\0B",
    "A\nB",
    "A/B",
    "A\\B",
    "A:B",
    "A!B",
    "A name of thirty-two characters!",
    ".",
    "..",
    "FileVersionInfo",
    "fileheader",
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

/// The compound file tells no case apart, in letters with accents as well: a second name of that kind would take the
/// place of the first item.
#[test]
fn a_name_that_differs_only_in_case_is_refused() {
    let dir = dir("case");
    for (first, second) in [("É1", "é1"), ("Ø 3", "ø 3"), ("ab", "AB")] {
        let path = dir.join("L.PcbLib");
        let template = pcblib::new_pcblib_bytes(first).unwrap();
        let added = pcblib::add_pcblib_footprint(&template, second, &path);
        assert!(added.is_err() && !path.exists(), "{first} {second}");

        let path = dir.join("L.SchLib");
        let template = schlib::new_schlib_bytes(first).unwrap();
        let added = schlib::add_schlib_component(&template, second, &path);
        assert!(added.is_err() && !path.exists(), "{first} {second}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A storage can have another name than its component: its name is taken all the same.
#[test]
fn a_component_does_not_replace_a_storage_of_another_name() {
    let dir = dir("storage");
    let path = dir.join("L.SchLib");
    for (storage, name) in [("É1", "é1"), ("É1", "É1"), ("ab", "AB")] {
        let bytes = schlib::new_schlib_bytes("FIRST").unwrap();
        let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
        let mut data = Vec::new();
        let mut stream = file.open_stream("/FIRST/Data").unwrap();
        stream.read_to_end(&mut data).unwrap();
        drop(stream);
        file.create_storage(format!("/{storage}")).unwrap();
        let mut stream = file.create_stream(format!("/{storage}/Data")).unwrap();
        stream.write_all(&data).unwrap();
        drop(stream);
        file.remove_storage_all("/FIRST").unwrap();
        file.flush().unwrap();
        let template = file.into_inner().into_inner();
        let read = schlib::read_schlib_bytes(&template).unwrap();
        assert_eq!(read[0].name, "FIRST");

        let added = schlib::add_schlib_component(&template, name, &path);
        assert!(added.is_err() && !path.exists(), "{storage} {name}");
        let old = dir.join("Old.SchLib");
        std::fs::write(&old, &template).unwrap();
        let part = schlib::LibEdit {
            props: tr_io_refeda::records::parse_props(schlib::NEW_COMPONENT_RECORD.as_bytes()),
            record: None,
            untouched: false,
        };
        let imported =
            schlib::add_schlib_component_with_objects(Some(&old), &path, name, "", &[part]);
        let why = imported.unwrap_err().to_string();
        assert!(why.contains("exists") && !path.exists(), "{why}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every pair of letters that is one storage of a compound file is one name here.
#[test]
fn names_of_one_storage_are_the_same_name() {
    let mut file = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
    let mut pairs = 0;
    for letter in ('\u{80}'..'\u{2C00}').filter(|c| c.is_alphabetic()) {
        let storage = format!("/{letter}");
        let new = !file.exists(&storage);
        if new {
            file.create_storage(&storage).unwrap();
        }
        for other in letter.to_uppercase().chain(letter.to_lowercase()) {
            let one = file.exists(format!("/{other}"));
            pairs += u32::from(one && other != letter);
            let (a, b) = (letter.to_string(), other.to_string());
            assert!(!one || same_name(&a, &b), "{a} {b}");
        }
        if new {
            file.remove_storage(&storage).unwrap();
        }
    }
    assert!(pairs > 1000, "{pairs}");
}
