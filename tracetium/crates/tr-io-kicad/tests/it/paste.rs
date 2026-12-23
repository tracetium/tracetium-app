//! New symbols on a sheet (paste, duplicate): saved as a copy of the list of a symbol the file already holds –
//! the file's own dialect – with new uuids, the new place, turn, reference and fields. The proof against the other
//! program's command-line tool (every symbol of every shipped sheet copied: one more component per copy in its
//! netlist) is the `paste` mode of `tools/kicad/blackbox.sh`.

use std::path::Path;
use tr_edit::{mirror_object, rotate_object_quarters, SheetEditor};
use tr_io_kicad::project::read_design;
use tr_io_kicad::sch_read::{read_sch_bytes, SheetFile, GRID};
use tr_io_kicad::sch_write::patch;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::Point;

fn sheet(folder: &str) -> SheetFile {
    read_design(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch"),
    )
    .unwrap()
    .remove(0)
    .file
    .unwrap()
}

fn symbol(s: &Sheet, reference: &str) -> SchId {
    s.live()
        .find(|o| o.kind == SchKind::Designator && o.text == reference)
        .and_then(|o| o.owner)
        .unwrap()
}

/// Copy + paste with the editor's own operations; returns the sheet and the new top-level ids.
fn pasted(f: &SheetFile, ids: &[SchId], offset: Point) -> (Sheet, Vec<SchId>) {
    let mut ed = SheetEditor::new(f.sheet.clone());
    let clip = ed.copy(ids);
    let tops = ed.paste(&clip, offset, "Paste");
    (ed.sheet.clone(), tops)
}

fn uuids(text: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("(uuid ") {
        rest = &rest[i + 6..];
        let end = rest.find(')').unwrap();
        v.push(rest[..end].trim_matches('"').to_string());
    }
    v
}

#[test]
fn a_pasted_symbol_is_a_copy_of_its_list_with_new_uuids() {
    for folder in ["demo7", "demo10"] {
        let f = sheet(folder);
        let r1 = symbol(&f.sheet, "R1");
        let (mut s, tops) = pasted(&f, &[r1], Point::new(GRID * 20, GRID * 4));
        // the user letters the copy
        let d = s
            .objects
            .iter_mut()
            .find(|o| o.owner == Some(tops[0]) && o.kind == SchKind::Designator)
            .unwrap();
        d.text = "R9".into();
        let p = patch(&f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 1, 0), "{folder}");
        let before = f.doc.write();
        // every line of the file is still there, in order: the new list is the only difference
        let mut lines = p.text.lines();
        for l in before.lines() {
            assert!(lines.any(|x| x == l), "{folder}: lost line {l}");
        }
        // three new uuids (the symbol and its two pins), none of them in the file before
        let distinct = |t: &str| {
            let mut u = uuids(t);
            u.sort();
            u.dedup();
            u
        };
        let (was, now) = (distinct(&before), distinct(&p.text));
        assert_eq!(now.len(), was.len() + 3, "{folder}");
        assert!(was.iter().all(|u| now.contains(u)), "{folder}");
        let again = read_sch_bytes("demo.kicad_sch", p.text.clone().into_bytes()).unwrap();
        assert_eq!(
            again.sheet.of_kind(SchKind::Component).count(),
            f.sheet.of_kind(SchKind::Component).count() + 1
        );
        let new = symbol(&again.sheet, "R9");
        let old = symbol(&again.sheet, "R1");
        let (n, o) = (again.sheet.get(new).unwrap(), again.sheet.get(old).unwrap());
        assert_eq!(n.location, o.location + Point::new(GRID * 20, GRID * 4));
        assert_eq!(n.name, o.name);
        // the placement inside the symbol carries the new reference
        assert!(again
            .instances
            .iter()
            .any(|i| i.reference == "R9" && i.symbol == n.props.get("UniqueID").unwrap()));
        assert_eq!(p.text.matches("(reference \"R9\")").count(), 1, "{folder}");
        assert_eq!(
            p.text.matches("\"Reference\" \"R9\"").count(),
            1,
            "{folder}"
        );
    }
}

#[test]
fn a_pasted_symbol_turned_and_mirrored_reads_back_as_edited() {
    for folder in ["demo7", "demo10"] {
        let f = sheet(folder);
        let r1 = symbol(&f.sheet, "R1");
        for (quarters, mirror) in [(1, false), (2, false), (3, true), (0, true)] {
            let (mut s, tops) = pasted(&f, &[r1], Point::new(GRID * 30, 0));
            let c = s.get(tops[0]).unwrap().location;
            for o in s
                .objects
                .iter_mut()
                .filter(|o| o.id == tops[0] || o.owner == Some(tops[0]))
            {
                rotate_object_quarters(o, c, quarters);
                if mirror {
                    mirror_object(o, c, true);
                }
            }
            // `patch` hands a text out only when it reads back as the edited sheet (pins, fields, places)
            let p = patch(&f, &s).unwrap_or_else(|e| panic!("{folder} {quarters} {mirror}: {e:?}"));
            assert_eq!(p.added, 1);
        }
    }
}

#[test]
fn a_pasted_power_symbol_gets_the_next_reference() {
    for folder in ["demo7", "demo10"] {
        let f = sheet(folder);
        let gnd = f
            .sheet
            .live()
            .find(|o| {
                o.kind == SchKind::PowerPort && o.props.get("KiCadKind") == Some("power_symbol")
            })
            .unwrap()
            .id;
        let (s, _) = pasted(&f, &[gnd], Point::new(GRID * 10, 0));
        let p = patch(&f, &s).unwrap();
        // the editor itself may add a junction where the pasted pin lands on a wire
        assert!(p.added >= 1 && p.changed == 0 && p.deleted == 0, "{folder}");
        let last = p.text.matches("(reference \"#PWR").count();
        assert_eq!(last, f.doc.write().matches("(reference \"#PWR").count() + 1);
        let mut refs: Vec<&str> = p
            .text
            .match_indices("(reference \"#PWR")
            .map(|(i, _)| &p.text[i + 12..i + 12 + 7])
            .collect();
        let n = refs.len();
        refs.sort();
        refs.dedup();
        assert_eq!(refs.len(), n, "{folder}: {refs:?}");
    }
}

#[test]
fn a_symbol_the_sheet_does_not_hold_is_refused() {
    let f = sheet("demo7");
    let r1 = symbol(&f.sheet, "R1");
    let (mut s, tops) = pasted(&f, &[r1], Point::new(GRID * 20, 0));
    let k = tops[0].0 as usize;
    s.objects[k].props.set("LibReference", "Elsewhere:X");
    // (since Place › Part exists the sentence names what is missing: the sheet does not embed the symbol and no
    // library of that name was handed to the writer)
    let e = patch(&f, &s).unwrap_err();
    assert!(
        e[0].contains("symbol library \"Elsewhere\" is not loaded (symbol \"Elsewhere:X\")"),
        "{e:?}"
    );
}

#[test]
fn pasted_labels_and_text_are_copies_of_their_lists() {
    for folder in ["demo7", "demo10"] {
        let f = sheet(folder);
        let global = f
            .sheet
            .live()
            .find(|o| o.props.get("KiCadKind") == Some("global_label"))
            .unwrap()
            .id;
        let text = f
            .sheet
            .of_kind(SchKind::Label)
            .find(|o| o.owner.is_none())
            .unwrap()
            .id;
        let (mut s, tops) = pasted(&f, &[global, text], Point::new(GRID * 40, GRID * 2));
        assert_eq!(tops.len(), 2);
        // the copy of the global label gets another name and stands the other way round
        let g = s
            .objects
            .iter_mut()
            .find(|o| tops.contains(&o.id) && o.kind == SchKind::PowerPort)
            .unwrap();
        g.text = "VIN2".into();
        g.name = "VIN2".into();
        let c = g.location;
        rotate_object_quarters(g, c, 2);
        let p = patch(&f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 2, 0), "{folder}");
        let before = f.doc.write();
        assert_eq!(
            p.text.matches("(global_label \"VIN2\"").count(),
            1,
            "{folder}"
        );
        assert_eq!(
            p.text.matches("(global_label ").count(),
            before.matches("(global_label ").count() + 1
        );
        assert_eq!(
            p.text.matches("(text \"").count(),
            before.matches("(text \"").count() + 1
        );
        let mut lines = p.text.lines();
        for l in before.lines() {
            assert!(lines.any(|x| x == l), "{folder}: lost line {l}");
        }
    }
}

#[test]
fn a_text_on_a_sheet_without_text_comes_from_the_template_of_the_dialect() {
    for folder in ["demo7", "demo10"] {
        let f = sheet(folder);
        let mut s = f.sheet.clone();
        for o in s
            .objects
            .iter_mut()
            .filter(|o| o.kind == SchKind::Label && o.owner.is_none())
        {
            o.deleted = true;
        }
        let saved = patch(&f, &s).unwrap().text;
        let f2 = read_sch_bytes("demo.kicad_sch", saved.into_bytes()).unwrap();
        let mut s = f2.sheet.clone();
        let id = SchId(s.objects.len() as u32);
        let mut o = tr_model::sch::SchObject::new(id, SchKind::Label);
        o.location = Point::new(GRID * 100, GRID * 100);
        o.text = "a note with \"quotes\"".into();
        s.objects.push(o);
        let p = patch(&f2, &s).unwrap();
        assert_eq!(p.added, 1, "{folder}");
        assert!(
            p.text.contains("(text \"a note with \\\"quotes\\\"\""),
            "{folder}"
        );
    }
}
