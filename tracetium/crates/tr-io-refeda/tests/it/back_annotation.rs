//! QUEUE Q-050: the three sheet edits of Design › Update Schematics (designator text, Comment parameter text, the
//! footprint model's name / library / current mark) are stored by the SchDoc writer and read back; every record the
//! edits do not touch keeps its properties.
use tr_conn::compare::{design_edits, SchChange, SchRow, SheetProp};
use tr_conn::{compile, Options, SheetIn};
use tr_model::sch::{SchKind, Sheet};

fn sample(tag: &str) -> (std::path::PathBuf, Sheet, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr-io-back-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join("Child.SchDoc");
    let bytes = std::fs::read(&path).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    (dir, sheet, bytes)
}

fn row(kind: SheetProp, from: &str, to: &str, library: &str) -> SchRow {
    SchRow {
        id: 1,
        change: SchChange {
            kind,
            component: 0,
            designator: "R1".into(),
            doc: "Child.SchDoc".into(),
            from: from.into(),
            to: to.into(),
            library: library.into(),
            targets: Vec::new(),
            uid_path: String::new(),
            params: Vec::new(),
        },
        enabled: true,
        check: None,
        done: None,
        probe: None,
    }
}

/// Apply the edits of `rows` to the sheet the way the editor does, save with the original file as template, read
/// back: (the sheet as edited, the sheet read back, ids of the edited objects).
fn round_trip(tag: &str, rows: &[SchRow]) -> (Sheet, Sheet, Sheet, Vec<tr_model::sch::SchId>) {
    let (dir, before, bytes) = sample(tag);
    let design = compile(
        &[SheetIn {
            doc: "Child.SchDoc",
            sheet: &before,
        }],
        &Options::default(),
    );
    assert_eq!(design.components.len(), 1);
    let mut sheet = before.clone();
    let mut touched = Vec::new();
    for r in rows {
        let edits = design_edits(r, &design);
        assert!(!edits.is_empty(), "{r:?}");
        for e in edits {
            let o = sheet.objects.iter_mut().find(|o| o.id == e.id).unwrap();
            match (e.key, e.value) {
                ("Text", Some(v)) => {
                    o.text = v.clone();
                    o.props.set("Text", v);
                }
                (k, Some(v)) => o.props.set(k, v),
                (k, None) => o.props.remove(k),
            }
            o.touch();
            touched.push(e.id);
        }
    }
    touched.sort();
    touched.dedup();
    let path = dir.join("Child.SchDoc");
    tr_io_refeda::schdoc::write_schdoc(&sheet, Some(&bytes), &path).unwrap();
    let again = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (before, sheet, again, touched)
}

fn untouched_equal(before: &Sheet, again: &Sheet, touched: &[tr_model::sch::SchId]) {
    assert_eq!(before.objects.len(), again.objects.len());
    for (a, b) in before.objects.iter().zip(&again.objects) {
        if !touched.contains(&a.id) {
            assert_eq!(a.props, b.props, "record {:?} changed", a.id);
        }
    }
}

#[test]
fn designator_comment_and_footprint_name_survive_the_writer() {
    let rows = [
        row(SheetProp::Designator, "R1", "R7", ""),
        row(SheetProp::Comment, "10k", "4k7", ""),
        row(SheetProp::Footprint, "R0603", "R0805", "Board.PcbLib"),
    ];
    let (before, _, again, touched) = round_trip("three", &rows);
    assert_eq!(touched.len(), 3, "designator, comment and ONE model record");
    let text = |k: SchKind, name: &str| {
        again
            .objects
            .iter()
            .find(|o| o.kind == k && (name.is_empty() || o.name == name))
            .map(|o| o.text.clone())
            .unwrap()
    };
    assert_eq!(text(SchKind::Designator, ""), "R7");
    assert_eq!(text(SchKind::Parameter, "Comment"), "4k7");
    let m = again
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Implementation)
        .unwrap();
    assert_eq!(m.props.get("ModelName"), Some("R0805"));
    assert_eq!(m.props.get("ModelDatafileEntity0"), Some("Board.PcbLib"));
    assert_eq!(m.props.get("IsCurrent"), Some("T"));
    assert_eq!(m.props.get("ModelType"), Some("PCBLIB"));
    untouched_equal(&before, &again, &touched);
    // the compiled design sees the new values
    let design = compile(
        &[SheetIn {
            doc: "Child.SchDoc",
            sheet: &again,
        }],
        &Options::default(),
    );
    let c = &design.components[0];
    assert_eq!(
        (
            c.designator.as_str(),
            c.comment.as_str(),
            c.footprint.as_str()
        ),
        ("R7", "4k7", "R0805")
    );
    assert_eq!(c.footprint_library, "Board.PcbLib");
    // each edit alone
    for r in rows {
        let (before, edited, again, touched) = round_trip("one", std::slice::from_ref(&r));
        untouched_equal(&before, &again, &touched);
        for id in &touched {
            let (a, b) = (
                edited.objects.iter().find(|o| o.id == *id).unwrap(),
                again.objects.iter().find(|o| o.id == *id).unwrap(),
            );
            assert_eq!(a.text, b.text);
            assert_eq!(a.props, b.props, "{:?}", r.change.kind);
        }
    }
}
