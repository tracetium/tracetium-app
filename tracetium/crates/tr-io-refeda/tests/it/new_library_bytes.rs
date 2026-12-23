//! Q-354 D1 (a): Add New › Schematic Library / PCB Library hold a new library as bytes until its first save. The bytes
//! come from the same writer code as the path functions (same streams; a new SchLib differs only in its fresh
//! `UniqueID`, cfb storage timestamps are not compared) and read back as one component / footprint without objects.
use std::io::Read;
use tr_io_refeda::pcblib::{
    add_pcblib_footprint, empty_pcblib_bytes, new_pcblib_bytes, read_pcblib_bytes,
};
use tr_io_refeda::schlib::{
    add_schlib_component_with_objects, new_schlib_bytes, read_schlib_bytes, LibEdit,
    NEW_COMPONENT_RECORD,
};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr_q354_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Every stream of a compound file (path, content), sorted by path.
fn streams(file: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut out: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect();
    out.sort();
    out
}

/// The `FileHeader` text with its `UniqueID` value blanked (8 letters, fresh per new library).
fn without_unique_id(s: &[u8]) -> String {
    let t = String::from_utf8_lossy(s).to_string();
    match t.find("|UniqueID=") {
        Some(i) => format!("{}{}", &t[..i + 10], &t[i + 18..]),
        None => t,
    }
}

#[test]
fn new_schlib_bytes_equal_the_new_library_file_and_hold_one_bare_component() {
    let d = tmp("schlib");
    let path = d.join("Schlib1.SchLib");
    let comp = LibEdit {
        props: tr_io_refeda::records::parse_props(NEW_COMPONENT_RECORD.as_bytes()),
        record: None,
        untouched: false,
    };
    add_schlib_component_with_objects(None, &path, "Component_1", "", &[comp]).unwrap();
    let file = std::fs::read(&path).unwrap();
    let bytes = new_schlib_bytes("Component_1").unwrap();
    let (a, b) = (streams(&file), streams(&bytes));
    assert_eq!(
        a.iter().map(|s| &s.0).collect::<Vec<_>>(),
        b.iter().map(|s| &s.0).collect::<Vec<_>>()
    );
    for ((n, x), (_, y)) in a.iter().zip(&b) {
        if n == "/FileHeader" {
            assert_eq!(without_unique_id(x), without_unique_id(y));
        } else {
            assert_eq!(x, y, "stream {n}");
        }
    }
    let lib = read_schlib_bytes(&bytes).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].name, "Component_1");
    assert_eq!(lib[0].records.len(), 1, "component record only");
    // the path function still never overwrites a file
    let comp = LibEdit {
        props: tr_io_refeda::records::parse_props(NEW_COMPONENT_RECORD.as_bytes()),
        record: None,
        untouched: false,
    };
    assert!(add_schlib_component_with_objects(None, &path, "Other", "", &[comp]).is_err());
    assert!(new_schlib_bytes("").is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn new_pcblib_bytes_equal_the_blank_footprint_file_and_hold_one_empty_footprint() {
    let d = tmp("pcblib");
    let path = d.join("PcbLib1.PcbLib");
    add_pcblib_footprint(&empty_pcblib_bytes().unwrap(), "PCBComponent_1", &path).unwrap();
    let file = std::fs::read(&path).unwrap();
    let bytes = new_pcblib_bytes("PCBComponent_1").unwrap();
    assert_eq!(streams(&file), streams(&bytes));
    let fps = read_pcblib_bytes(&bytes).unwrap();
    assert_eq!(fps.len(), 1);
    assert_eq!(fps[0].name, "PCBComponent_1");
    assert_eq!(fps[0].board.pads().iter().count(), 0);
    assert_eq!(fps[0].board.tracks().iter().count(), 0);
    assert!(new_pcblib_bytes("bad/name").is_err());
    let _ = std::fs::remove_dir_all(&d);
}
