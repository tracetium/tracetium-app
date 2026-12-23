//! The patch writer on the committed fixtures, in both writing dialects. The proof against the other program's
//! command-line tool (netlist and rule check of the saved files) is recorded in `fixtures/SOURCE.md`.

use std::path::Path;
use tr_io_kicad::project::read_design;
use tr_io_kicad::sch_read::{read_sch_bytes, GRID};
use tr_io_kicad::sch_write::{new_uuid, patch};
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::Point;

fn design(folder: &str) -> Vec<tr_io_kicad::project::DesignSheet> {
    read_design(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch"),
    )
    .unwrap()
}

fn changed_lines(a: &str, b: &str) -> usize {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines().zip(b.lines()).filter(|(x, y)| x != y).count()
}

#[test]
fn nothing_edited_writes_the_file_byte_for_byte() {
    for folder in ["demo7", "demo10", "probe", "busprobe"] {
        let root = if folder == "probe" || folder == "busprobe" {
            format!("{folder}.kicad_sch")
        } else {
            "demo.kicad_sch".to_string()
        };
        let d = read_design(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(folder)
                .join(root),
        )
        .unwrap();
        for s in &d {
            let f = s.file.as_ref().unwrap();
            let p = patch(f, &f.sheet).unwrap();
            assert_eq!(
                (p.changed, p.added, p.deleted),
                (0, 0, 0),
                "{folder}/{}",
                s.doc
            );
            assert_eq!(p.text, f.doc.write(), "{folder}/{}", s.doc);
        }
    }
}

#[test]
fn a_moved_label_is_one_changed_line_and_keeps_every_other_spelling() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let mut s = f.sheet.clone();
        let id = s.of_kind(SchKind::NetLabel).next().unwrap().id.0 as usize;
        s.objects[id].location = s.objects[id].location + Point::new(2 * GRID, -GRID);
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{folder}");
        assert!(!p.structural());
        assert_eq!(changed_lines(&f.doc.write(), &p.text), 1, "{folder}");
        // a number the edit did not touch keeps the spelling of the file (here a long binary fraction)
        if folder == "demo7" {
            assert!(p.text.contains("53.339999999999996"));
        }
        let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        assert_eq!(again.version, f.version);
        assert_eq!(again.sheet.objects[id].location, s.objects[id].location);
        assert_eq!(again.sheet.objects.len(), f.sheet.objects.len());
    }
}

#[test]
fn a_new_reference_goes_into_the_field_and_into_the_placement() {
    let d = design("demo7");
    let f = d[0].file.as_ref().unwrap();
    let mut s = f.sheet.clone();
    let id = s
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Designator && o.text == "R2")
        .unwrap()
        .id
        .0 as usize;
    s.objects[id].text = "R20".into();
    let p = patch(f, &s).unwrap();
    assert_eq!(changed_lines(&f.doc.write(), &p.text), 2);
    assert!(p.text.contains("(property \"Reference\" \"R20\""));
    assert!(p.text.contains("(reference \"R20\") (unit 1)"));
    assert!(!p.text.contains("\"R2\""));
}

#[test]
fn what_cannot_be_written_is_refused_as_a_whole() {
    let d = design("demo7");
    let f = d[0].file.as_ref().unwrap();
    // a sheet symbol squeezed to no width together with a perfectly writable move: nothing comes out
    // (turned / mirrored symbols: tests/turn.rs; another unit, new symbols: tests/paste.rs; a resized sheet
    // symbol and its pins: tests/sheet_pins.rs)
    let mut s = f.sheet.clone();
    let c = s.of_kind(SchKind::SheetSymbol).next().unwrap().id.0 as usize;
    s.objects[c].corner = s.objects[c]
        .corner
        .map(|p| Point::new(s.objects[c].location.x, p.y));
    let j = s.of_kind(SchKind::Junction).next().unwrap().id.0 as usize;
    s.objects[j].location = s.objects[j].location + Point::new(GRID, 0);
    let why = patch(f, &s).unwrap_err();
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(why[0].contains("needs a width and a height"), "{why:?}");
    // a net name with a character the files write in a special form
    let mut s = f.sheet.clone();
    let l = s.of_kind(SchKind::NetLabel).next().unwrap().id.0 as usize;
    s.objects[l].text = "A/B".into();
    assert!(patch(f, &s).unwrap_err()[0].contains("special form"));
    // a new symbol
    let mut s = f.sheet.clone();
    let id = SchId(s.objects.len() as u32);
    s.objects.push(SchObject::new(id, SchKind::Component));
    // (a bare component object: since Place › Part exists the sentence says what it lacks)
    assert!(patch(f, &s).unwrap_err()[0].contains("names no library symbol"));
    // a field deleted without its symbol
    let mut s = f.sheet.clone();
    let p = s.of_kind(SchKind::Designator).next().unwrap().id.0 as usize;
    s.objects[p].deleted = true;
    assert!(patch(f, &s).unwrap_err()[0].contains("belongs to its symbol"));
}

#[test]
fn a_deleted_symbol_leaves_with_everything_it_owns() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let mut s = f.sheet.clone();
        let c = s.of_kind(SchKind::Component).next().unwrap().id;
        for o in s
            .objects
            .iter_mut()
            .filter(|o| o.id == c || o.owner == Some(c))
        {
            o.deleted = true;
        }
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 0, 1), "{folder}");
        let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        assert_eq!(
            again.sheet.of_kind(SchKind::Component).count(),
            2,
            "{folder}"
        );
        // the symbol's definition stays in the sheet's library copy – the other program removes unused ones itself
        assert_eq!(again.lib.len(), f.lib.len());
    }
}

#[test]
fn uuids_are_version_4_and_differ() {
    let (a, b) = (new_uuid(), new_uuid());
    assert_ne!(a, b);
    for u in [a, b] {
        let parts: Vec<&str> = u.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
        assert!(u.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
    }
}
