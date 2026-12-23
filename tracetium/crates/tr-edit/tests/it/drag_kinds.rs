//! Audit F-E05 (owner click-test #2 item 4 – every object kind drags): a junction, a note (text frame), a No-ERC
//! marker and a directive (parameter set, record 43, with its parameter) drag like a part – one undo step each, Undo
//! restores, saved and read back with the moved coordinates. Synthetic sample project (no private data).
use tr_edit::SheetEditor;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Point;

fn first(sheet: &Sheet, kind: SchKind) -> SchObject {
    sheet
        .objects
        .iter()
        .find(|o| o.kind == kind && !o.deleted)
        .unwrap_or_else(|| panic!("sample has no {kind:?}"))
        .clone()
}

#[test]
fn junction_note_no_erc_directive_drag_undo_and_save() {
    let dir = std::env::temp_dir().join(format!("tr_edit_kinds_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.parent().unwrap().join("Child.SchDoc");
    let template = std::fs::read(&path).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let d = Point::mil(200.0, -100.0);
    let mut ed = SheetEditor::new(sheet);
    let kinds = [
        SchKind::Junction,
        SchKind::TextFrame,
        SchKind::NoErc,
        SchKind::ParameterSet,
    ];
    for kind in kinds {
        let before = first(&ed.sheet, kind);
        let kids: Vec<SchObject> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| o.owner == Some(before.id))
            .cloned()
            .collect();
        let depth = ed.undo_depth();
        ed.drag_begin(&[before.id], "Move");
        ed.drag_to(d);
        ed.drag_end();
        assert_eq!(ed.undo_depth(), depth + 1, "{kind:?}: one undo step");
        assert_eq!(ed.undo_label(), Some("Move"));
        let after = first(&ed.sheet, kind);
        assert_eq!(after.location, before.location + d, "{kind:?} moved");
        if let Some(c) = before.corner {
            assert_eq!(after.corner, Some(c + d), "{kind:?}: corner moves along");
        }
        for k in &kids {
            let now = ed.sheet.get(k.id).unwrap();
            assert_eq!(
                now.location,
                k.location + d,
                "{kind:?}: its parameter moves along"
            );
        }
        // Undo restores, Redo moves again
        assert!(ed.undo());
        assert_eq!(first(&ed.sheet, kind).location, before.location);
        assert!(ed.redo());
        assert_eq!(first(&ed.sheet, kind).location, before.location + d);
    }
    // a junction on a wire corner drags the wire's vertex along (rubber band)
    let j = first(&ed.sheet, SchKind::Junction);
    assert!(
        ed.sheet
            .objects
            .iter()
            .any(|o| o.kind == SchKind::Wire && o.points.contains(&j.location)),
        "the wire corner follows the junction"
    );
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&template), &path).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    for kind in kinds {
        let a = first(&ed.sheet, kind);
        let b = first(&back, kind);
        assert_eq!(
            (a.location, a.corner),
            (b.location, b.corner),
            "{kind:?} saved"
        );
    }
    let p = back
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Parameter && o.name == "Rule")
        .unwrap();
    assert_eq!(
        p.location,
        Point::mil(6600.0, 2200.0) + d,
        "directive parameter saved"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
