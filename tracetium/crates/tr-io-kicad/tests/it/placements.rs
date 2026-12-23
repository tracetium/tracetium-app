//! A sheet file placed twice (`fixtures/inst7`, `inst10`: the child sheet `load.kicad_sch` under the sheet symbols
//! "Load" and "Load2"): which placement the model sheet shows, and an edited reference going into that placement
//! only. Reference (the other program's command-line tool 10.0.6, black box; numbers in `fixtures/SOURCE.md`): the
//! saved files of this test give the netlist of the original with exactly one reference renamed.
use std::path::Path;
use tr_io_kicad::project::{
    chain_label, instance_designators, read_design, show_placement, DesignSheet,
};
use tr_io_kicad::sch_write::patch;
use tr_model::sch::{SchKind, Sheet};

const A: &str = "/10000000-0000-4000-8000-0000000000aa";
const B: &str = "/10000000-0000-4000-8000-0000000000ab";

fn design(folder: &str) -> Vec<DesignSheet> {
    read_design(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch"),
    )
    .unwrap()
}

fn designators(s: &Sheet) -> Vec<String> {
    let mut v: Vec<String> = s
        .of_kind(SchKind::Designator)
        .map(|o| o.text.clone())
        .collect();
    v.sort();
    v
}

fn rename(s: &mut Sheet, from: &str, to: &str) {
    let o = s
        .objects
        .iter_mut()
        .find(|o| o.kind == SchKind::Designator && o.text == from)
        .unwrap_or_else(|| panic!("no designator {from}"));
    o.text = to.to_string();
    o.props.set("Text", to.to_string());
}

fn differing_lines(a: &str, b: &str) -> Vec<(String, String)> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines()
        .zip(b.lines())
        .filter(|(x, y)| x != y)
        .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
        .collect()
}

#[test]
fn a_sheet_placed_twice_shows_the_placement_asked_for() {
    for folder in ["inst7", "inst10"] {
        let mut d = design(folder);
        assert_eq!(d.len(), 2, "{folder}");
        assert_eq!(d[1].chains, [A, B], "{folder}");
        assert_eq!(chain_label(&d, ""), "/");
        assert_eq!(chain_label(&d, A), "/Load/");
        assert_eq!(chain_label(&d, B), "/Load2/");
        assert_eq!(chain_label(&d, "/nowhere"), "/nowhere/");
        // read: the first placement
        let f = d[1].file.as_ref().unwrap();
        assert_eq!(designators(&f.sheet), ["R4"], "{folder}");
        assert_eq!(
            f.shown.as_deref(),
            Some("/10000000-0000-4000-8000-000000000001/10000000-0000-4000-8000-0000000000aa")
        );
        // the second one, and back; the file's text is never touched by looking
        let text = f.doc.write();
        assert!(show_placement(&mut d, 1, B));
        let f = d[1].file.as_ref().unwrap();
        assert_eq!(designators(&f.sheet), ["R5"], "{folder}");
        assert!(f.shown.as_deref().unwrap().ends_with(B));
        let p = patch(f, &f.sheet).unwrap();
        assert_eq!((p.changed, p.text == text), (0, true), "{folder}");
        assert!(show_placement(&mut d, 1, A));
        assert_eq!(designators(&d[1].file.as_ref().unwrap().sheet), ["R4"]);
        // what is no placement of the sheet is refused
        assert!(!show_placement(&mut d, 1, "/nowhere"));
        assert!(!show_placement(&mut d, 1, ""));
        assert!(!show_placement(&mut d, 7, A));
        assert!(show_placement(&mut d, 0, ""));
        // the netlist's references come from every placement, whichever is shown
        let all = instance_designators(&d);
        let mut refs: Vec<&str> = all.values().map(String::as_str).collect();
        refs.sort_unstable();
        assert_eq!(
            refs,
            ["#PWR01", "#PWR02", "#PWR03", "R1", "R2", "R3", "R4", "R5"],
            "{folder}"
        );
    }
}

#[test]
fn an_edited_reference_goes_into_the_placement_shown_only() {
    for folder in ["inst7", "inst10"] {
        // second placement: R5 → R9. One line of the file changes – the placement's `(reference …)`; the symbol's
        // own property keeps the first placement's reference
        let mut d = design(folder);
        assert!(show_placement(&mut d, 1, B));
        let f = d[1].file.as_ref().unwrap();
        let mut s = f.sheet.clone();
        rename(&mut s, "R5", "R9");
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{folder}");
        let diff = differing_lines(&f.doc.write(), &p.text);
        assert_eq!(diff.len(), 1, "{folder}: {diff:?}");
        assert!(
            diff[0].0.contains("(reference \"R5\")") && diff[0].1.contains("(reference \"R9\")"),
            "{folder}: {diff:?}"
        );
        assert!(p.text.contains("(property \"Reference\" \"R4\""));
        // first placement: R4 → R8. Two lines – the placement's reference and the symbol's property (the copy of
        // the first placement listed)
        assert!(show_placement(&mut d, 1, A));
        let f = d[1].file.as_ref().unwrap();
        let mut s = f.sheet.clone();
        rename(&mut s, "R4", "R8");
        let p = patch(f, &s).unwrap();
        let diff = differing_lines(&f.doc.write(), &p.text);
        assert_eq!(diff.len(), 2, "{folder}: {diff:?}");
        assert!(p.text.contains("(property \"Reference\" \"R8\""));
        assert!(p.text.contains("(reference \"R8\")") && p.text.contains("(reference \"R5\")"));
        assert!(!p.text.contains("\"R4\""), "{folder}");
        // the saved text read as the design's child: the other placement still has its own reference
        let mut again = design(folder);
        again[1].file =
            tr_io_kicad::sch_read::read_sch_bytes("load.kicad_sch", p.text.into_bytes())
                .map_err(|e| e.to_string());
        let all = instance_designators(&again);
        assert_eq!(
            all.get(&(
                A.to_string(),
                "20000000-0000-4000-8000-000000000304".to_string()
            ))
            .map(String::as_str),
            Some("R8")
        );
        assert_eq!(
            all.get(&(
                B.to_string(),
                "20000000-0000-4000-8000-000000000304".to_string()
            ))
            .map(String::as_str),
            Some("R5")
        );
    }
}

#[test]
fn a_sheet_read_alone_does_not_guess_the_placement() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inst7/load.kicad_sch");
    let f = tr_io_kicad::sch_read::read_sch_bytes("load.kicad_sch", std::fs::read(path).unwrap())
        .unwrap();
    assert_eq!(f.shown, None);
    let mut s = f.sheet.clone();
    rename(&mut s, "R4", "R8");
    let e = patch(&f, &s).unwrap_err();
    assert!(e[0].contains("used 2 times"), "{e:?}");
    // moving the symbol is no matter of placements
    let mut s = f.sheet.clone();
    let c = s
        .objects
        .iter_mut()
        .find(|o| o.kind == SchKind::NetLabel || o.kind == SchKind::Port)
        .unwrap();
    c.location.x += tr_io_kicad::sch_read::GRID;
    assert!(patch(&f, &s).is_ok());
}
