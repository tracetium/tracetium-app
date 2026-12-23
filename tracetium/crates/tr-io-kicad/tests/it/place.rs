//! A symbol that is NEW on a sheet (Place › Part): from the sheet's own `lib_symbols` or from a symbol library
//! file, in both writing dialects. The proof against the other program's command-line tool (every embedded symbol
//! placed once more, symbols of the project's libraries placed, the first symbol of an emptied sheet) is the
//! `place`, `placelib` and `placefirst` modes of `tools/kicad/blackbox.sh`.

use std::path::Path;
use tr_edit::SheetEditor;
use tr_io_kicad::project::read_design;
use tr_io_kicad::sch_place::{placed, sheet_entries, template, Library, Placing};
use tr_io_kicad::sch_read::{read_sch_bytes, SheetFile, GRID};
use tr_io_kicad::sch_write::{patch, patch_with};
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::Point;

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn design(folder: &str, k: usize) -> SheetFile {
    read_design(&fixtures().join(folder).join("demo.kicad_sch"))
        .unwrap()
        .remove(k)
        .file
        .unwrap()
}

fn library(folder: &str) -> Library {
    Library::read(
        "parts",
        std::fs::read(fixtures().join(folder).join("parts.kicad_sym")).unwrap(),
    )
    .unwrap()
}

/// Place `lib_id` with the window's own steps: the template's objects pasted at `at`.
fn place(f: &SheetFile, sheet: &Sheet, lib_id: &str, info: &Placing, at: Point) -> (Sheet, SchId) {
    let t = template(f, lib_id, info).unwrap();
    let clip = t.clip();
    let mut ed = SheetEditor::new(sheet.clone());
    let tops = ed.paste(&clip, at - clip[0].location, "Place Part");
    (ed.sheet.clone(), tops[0])
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

/// Every line of `before` is in `after`, in order.
fn keeps_lines(before: &str, after: &str, why: &str) {
    let mut lines = after.lines();
    for l in before.lines() {
        assert!(lines.any(|x| x == l), "{why}: lost line {l}");
    }
}

#[test]
fn a_symbol_of_the_sheets_own_library_is_placed_and_saved() {
    for folder in ["demo7", "demo10"] {
        let f = design(folder, 0);
        assert!(sheet_entries(&f)
            .iter()
            .any(|e| e.lib_id == "syn:R" && !e.power));
        let at = Point::new(GRID * 110, GRID * 60);
        let (s, top) = place(&f, &f.sheet, "syn:R", &Placing::default(), at);
        assert_eq!(s.get(top).unwrap().location, at);
        // the copy path is not taken (no symbol of the sheet was copied): the template is, and nothing is embedded
        let p = patch_with(&f, &s, &Placing::default()).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 1, 0), "{folder}");
        keeps_lines(&f.doc.write(), &p.text, folder);
        let again = read_sch_bytes("demo.kicad_sch", p.text.clone().into_bytes()).unwrap();
        let new: Vec<_> = again
            .sheet
            .live()
            .filter(|o| o.kind == SchKind::Designator && o.text == "R?")
            .collect();
        assert_eq!(new.len(), 1, "{folder}");
        let c = again.sheet.get(new[0].owner.unwrap()).unwrap();
        assert_eq!(c.location, at, "{folder}");
        assert_eq!(c.name, "syn:R");
        assert_eq!(count(&p.text, "(reference \"R?\")"), 1, "{folder}");
        // its value is the library symbol's
        assert!(again
            .sheet
            .children(c.id)
            .any(|o| o.name == "Comment" && o.text == "R"));
        // the plain writer (no libraries) writes it too: the library symbol is in the sheet
        assert_eq!(patch(&f, &s).unwrap().added, 1, "{folder}");
    }
}

#[test]
fn a_symbol_of_a_library_file_is_embedded_once() {
    for (folder, lib) in [
        ("demo7", "place7"),
        ("demo10", "place10"),
        ("demo10", "place7"),
    ] {
        let f = design(folder, 0);
        let libs = [library(lib)];
        let info = Placing {
            project: "demo",
            paths: &[],
            libraries: &libs,
        };
        let (s, _) = place(
            &f,
            &f.sheet,
            "parts:LED",
            &info,
            Point::new(GRID * 110, GRID * 60),
        );
        let (s, _) = place(
            &f,
            &s,
            "parts:LED",
            &info,
            Point::new(GRID * 120, GRID * 60),
        );
        let p = patch_with(&f, &s, &info).unwrap();
        // two symbols + one library symbol
        assert_eq!((p.changed, p.added, p.deleted), (0, 3, 0), "{folder} {lib}");
        assert_eq!(count(&p.text, "(symbol \"parts:LED\""), 1, "{folder} {lib}");
        assert_eq!(count(&p.text, "\"LED_1_1\""), 1, "{folder} {lib}");
        assert_eq!(
            count(&p.text, "(lib_id \"parts:LED\")"),
            2,
            "{folder} {lib}"
        );
        assert_eq!(count(&p.text, "(reference \"D?\")"), 2, "{folder} {lib}");
        // the library's own description fields are not fields of the placed symbol
        let again = read_sch_bytes("demo.kicad_sch", p.text.clone().into_bytes()).unwrap();
        let d: Vec<_> = again
            .sheet
            .live()
            .filter(|o| o.kind == SchKind::Component && o.name == "parts:LED")
            .collect();
        assert_eq!(d.len(), 2);
        assert!(!again
            .sheet
            .children(d[0].id)
            .any(|o| o.name.starts_with("ki_")));
        assert_eq!(
            again
                .sheet
                .children(d[0].id)
                .filter(|o| o.kind == SchKind::Pin)
                .count(),
            2
        );
        keeps_lines(&f.doc.write(), &p.text, folder);
        // without the library the save says which one is missing
        let why = patch(&f, &s).unwrap_err();
        assert!(
            why[0].contains("symbol library \"parts\" is not loaded"),
            "{why:?}"
        );
    }
}

#[test]
fn a_derived_symbol_is_written_out_whole() {
    for (folder, lib) in [("demo7", "place7"), ("demo10", "place10")] {
        let f = design(folder, 0);
        let libs = [library(lib)];
        let e = libs[0].entries();
        let red = e.iter().find(|x| x.name == "LED_RED").unwrap();
        assert_eq!(red.lib_id, "parts:LED_RED");
        assert_eq!(red.description, "Red light emitting diode");
        let info = Placing {
            project: "demo",
            paths: &[],
            libraries: &libs,
        };
        let text = placed(&f, "parts:LED_RED", &info).unwrap();
        assert_eq!(count(&text, "extends"), 0, "{folder}");
        // the parent's drawing under the child's name, the child's fields, the parent's fields it lacks
        assert_eq!(count(&text, "(symbol \"parts:LED_RED\""), 1, "{folder}");
        assert_eq!(count(&text, "\"LED_RED_0_1\""), 1, "{folder}");
        assert_eq!(count(&text, "\"LED_RED_1_1\""), 1, "{folder}");
        assert_eq!(count(&text, "\"LED_0_1\""), 0, "{folder}");
        assert_eq!(count(&text, "\"ki_keywords\" \"LED diode\""), 1, "{folder}");
        let again = read_sch_bytes("demo.kicad_sch", text.into_bytes()).unwrap();
        let c = again
            .sheet
            .live()
            .find(|o| o.kind == SchKind::Component && o.name == "parts:LED_RED")
            .unwrap();
        let field = |name: &str| {
            again
                .sheet
                .children(c.id)
                .find(|o| o.name == name)
                .map(|o| o.text.clone())
        };
        assert_eq!(field("Comment").as_deref(), Some("LED_RED"));
        assert_eq!(field("Footprint").as_deref(), Some("syn:LED_0603"));
        assert_eq!(field("Designator").as_deref(), Some("D?"));
    }
}

#[test]
fn a_symbol_with_two_units_lists_every_pin_number() {
    for (folder, lib) in [("demo7", "place7"), ("demo10", "place10")] {
        let f = design(folder, 0);
        let libs = [library(lib)];
        let info = Placing {
            project: "demo",
            paths: &[],
            libraries: &libs,
        };
        let text = placed(&f, "parts:DUAL", &info).unwrap();
        let before = f.doc.write();
        for n in 1..=4 {
            let pin = format!("(pin \"{n}\"");
            assert_eq!(count(&text, &pin), count(&before, &pin) + 1, "{folder} {n}");
        }
        let (s, top) = place(
            &f,
            &f.sheet,
            "parts:DUAL",
            &info,
            Point::new(GRID * 110, GRID * 60),
        );
        // unit 1 is on the sheet: its two pins
        assert_eq!(s.get(top).unwrap().current_part, 1);
        let p = patch_with(&f, &s, &info).unwrap();
        assert_eq!(p.added, 2, "{folder}");
        assert_eq!(count(&p.text, "(reference \"U?\")"), 1, "{folder}");
    }
}

#[test]
fn a_power_symbol_of_a_library_file_lands_as_a_power_port() {
    for (folder, lib) in [("demo7", "place7"), ("demo10", "place10")] {
        let f = design(folder, 0);
        let libs = [library(lib)];
        assert!(libs[0]
            .entries()
            .iter()
            .any(|e| e.name == "VBUS" && e.power));
        let info = Placing {
            project: "demo",
            paths: &[],
            libraries: &libs,
        };
        let t = template(&f, "parts:VBUS", &info).unwrap();
        let clip = t.clip();
        assert_eq!(clip.len(), 1, "{folder}");
        assert_eq!(clip[0].kind, SchKind::PowerPort);
        assert_eq!(clip[0].text, "VBUS");
        let at = Point::new(GRID * 110, GRID * 60);
        let mut ed = SheetEditor::new(f.sheet.clone());
        ed.paste(&clip, at - clip[0].location, "Place Part");
        let p = patch_with(&f, &ed.sheet, &info).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 2, 0), "{folder}");
        let again = read_sch_bytes("demo.kicad_sch", p.text.clone().into_bytes()).unwrap();
        let port = again
            .sheet
            .live()
            .find(|o| o.kind == SchKind::PowerPort && o.text == "VBUS")
            .unwrap();
        assert_eq!(port.location, at, "{folder}");
        // numbered behind the sheet's last power reference
        assert_eq!(count(&p.text, "\"Reference\" \"#PWR?\""), 0, "{folder}");
        assert_eq!(count(&p.text, "(symbol \"parts:VBUS\""), 1, "{folder}");
    }
}

#[test]
fn refusals_are_sentences() {
    let f = design("demo7", 0);
    // a library older than the 6.0 format
    let old = Library::read(
        "old",
        b"(kicad_symbol_lib (version 20201005) (generator kicad_symbol_editor)\n  (symbol \"old:X\" (in_bom yes) (on_board yes)\n  )\n)\n"
            .to_vec(),
    )
    .unwrap();
    // a library of a newer release than the sheet
    let new = library("place10");
    let libs = [
        old,
        Library {
            nick: "new".into(),
            ..new
        },
    ];
    let info = Placing {
        project: "demo",
        paths: &[],
        libraries: &libs,
    };
    let why = placed(&f, "old:X", &info).unwrap_err();
    assert!(why.contains("older than 6.0"), "{why}");
    let why = placed(&f, "new:LED", &info).unwrap_err();
    assert!(why.contains("is newer than this schematic"), "{why}");
    let why = placed(&f, "parts:LED", &info).unwrap_err();
    assert!(why.contains("\"parts\" is not loaded"), "{why}");
    let libs = [library("place7")];
    let info = Placing {
        project: "demo",
        paths: &[],
        libraries: &libs,
    };
    let why = placed(&f, "parts:NONE", &info).unwrap_err();
    assert!(why.contains("holds no symbol \"NONE\""), "{why}");
    assert!(Library::read("x", b"(kicad_sch (version 1))".to_vec()).is_err());
}

/// The sheet text without its placed symbols (the lists `(symbol (lib_id …` / `(symbol\n\t\t(lib_id …`).
fn emptied(f: &SheetFile) -> SheetFile {
    let mut doc = f.doc.clone();
    let src = doc.src().to_string();
    let items = doc.root_mut().unwrap().items_mut().unwrap();
    items.retain(|c| !c.is(&src, "symbol"));
    read_sch_bytes("demo.kicad_sch", doc.write().into_bytes()).unwrap()
}

#[test]
fn the_first_symbol_of_a_sheet_takes_its_paths_from_the_design() {
    for folder in ["demo7", "demo10"] {
        let f = emptied(&design(folder, 0));
        assert_eq!(f.sheet.of_kind(SchKind::Component).count(), 0);
        // opened alone: no paths
        let why = placed(&f, "syn:R", &Placing::default()).unwrap_err();
        assert!(why.contains("holds no symbol yet"), "{why}");
        let paths = [format!("/{}", f.uuid)];
        let info = Placing {
            project: "demo",
            paths: &paths,
            libraries: &[],
        };
        let text = placed(&f, "syn:R", &info).unwrap();
        assert_eq!(
            count(&text, "(project \"demo\""),
            count(&f.doc.write(), "(project \"demo\"") + 1,
            "{folder}"
        );
        // (the sheet symbol of the child sheet stores a path of its own)
        let path = format!("(path \"/{}\"", f.uuid);
        assert_eq!(
            count(&text, &path),
            count(&f.doc.write(), &path) + 1,
            "{folder}"
        );
        let again = read_sch_bytes("demo.kicad_sch", text.clone().into_bytes()).unwrap();
        assert_eq!(again.sheet.of_kind(SchKind::Component).count(), 1);
        assert_eq!(again.instances.len(), 1);
        assert_eq!(again.instances[0].reference, "R?");
        // the list a release of that format writes (the new list takes the file's own line ends: a checkout with
        // CR LF fixtures gives CR LF here)
        let text = text.replace("\r\n", "\n");
        if folder == "demo7" {
            assert!(
                text.contains("(unit 1)\n    (in_bom yes) (on_board yes) (dnp no)\n"),
                "{text}"
            );
        } else {
            assert!(
                text.contains("\t\t(unit 1)\n\t\t(body_style 1)\n\t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(in_pos_files yes)\n\t\t(dnp no)\n"),
                "{text}"
            );
        }
        let (s, _) = place(
            &f,
            &f.sheet,
            "syn:R",
            &info,
            Point::new(GRID * 110, GRID * 60),
        );
        assert_eq!(patch_with(&f, &s, &info).unwrap().added, 1, "{folder}");
    }
}

#[test]
fn a_new_symbol_on_a_sheet_used_twice_is_unlettered_in_every_placement() {
    for folder in ["inst7", "inst10"] {
        let f = design(folder, 1);
        let at = Point::new(GRID * 110, GRID * 60);
        let (s, _) = place(&f, &f.sheet, "syn:R", &Placing::default(), at);
        let p = patch_with(&f, &s, &Placing::default()).unwrap();
        assert_eq!(p.added, 1, "{folder}");
        assert_eq!(count(&p.text, "(reference \"R?\")"), 2, "{folder}");
        // a new power symbol there: `#PWR?` in both placements
        let (s, _) = place(&f, &f.sheet, "syn:GND", &Placing::default(), at);
        let p = patch_with(&f, &s, &Placing::default()).unwrap();
        assert_eq!(count(&p.text, "(reference \"#PWR?\")"), 2, "{folder}");
        assert_eq!(count(&p.text, "\"Reference\" \"#PWR?\""), 1, "{folder}");
    }
}

/// A sheet file shared with another project keeps that project's paths in its symbols; a new symbol belongs to the
/// design it is placed in: its own path only, under the project name the file stores with that path.
#[test]
fn a_new_symbol_gets_the_paths_of_its_own_design_only() {
    for folder in ["demo7", "demo10"] {
        let f = design(folder, 0);
        // R1 gains a placement of a foreign project
        let text = f.doc.write();
        let own = format!("/{}", f.uuid);
        let foreign = if folder == "demo7" {
            "\n      (project \"other\"\n        (path \"/99999999-0000-4000-8000-000000000001\"\n          (reference \"R77\") (unit 1)\n        )\n      )"
        } else {
            "\n\t\t\t(project \"other\"\n\t\t\t\t(path \"/99999999-0000-4000-8000-000000000001\"\n\t\t\t\t\t(reference \"R77\")\n\t\t\t\t\t(unit 1)\n\t\t\t\t)\n\t\t\t)"
        };
        let at = text.find("(instances").unwrap() + "(instances".len();
        let shared = format!("{}{foreign}{}", &text[..at], &text[at..]);
        let f = read_sch_bytes("demo.kicad_sch", shared.into_bytes()).unwrap();
        let paths = [own.clone()];
        let info = Placing {
            project: "renamed",
            paths: &paths,
            libraries: &[],
        };
        let (mut s, top) = place(
            &f,
            &f.sheet,
            "syn:R",
            &info,
            Point::new(GRID * 110, GRID * 60),
        );
        // lettered by the user: one placement, so the reference is written
        let d = s
            .objects
            .iter_mut()
            .find(|o| o.owner == Some(top) && o.kind == SchKind::Designator)
            .unwrap();
        d.text = "R9".into();
        let p = patch_with(&f, &s, &info).unwrap();
        assert_eq!(count(&p.text, "(reference \"R9\")"), 1, "{folder}");
        assert_eq!(
            count(&p.text, "99999999-0000-4000-8000-000000000001"),
            1,
            "{folder}"
        );
        // the name stored with the design's own path wins over the project file's name
        assert_eq!(count(&p.text, "(project \"renamed\""), 0, "{folder}");
        // opened without its project: the paths a symbol of the file stores, all of them, unlettered
        let alone = placed(&f, "syn:R", &Placing::default()).unwrap();
        assert_eq!(
            count(&alone, "99999999-0000-4000-8000-000000000001"),
            2,
            "{folder}"
        );
        assert_eq!(count(&alone, "(reference \"R?\")"), 2, "{folder}");
    }
}
