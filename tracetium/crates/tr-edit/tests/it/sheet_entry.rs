//! Owner click-test #2 item 4 (remaining kinds): a sheet entry drags along its sheet symbol's edge – 100 mil grid,
//! side change across the middle, wires on it follow, one undo step, saved as Side / DistanceFromTop.
use tr_edit::{sheet_entry_point, SheetEditor};
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};

fn entry<'a>(sheet: &'a tr_model::sch::Sheet, name: &str) -> &'a SchObject {
    sheet
        .objects
        .iter()
        .find(|o| o.kind == SchKind::SheetEntry && o.name == name)
        .unwrap()
}

#[test]
fn sheet_entry_slides_along_its_symbol_and_saves() {
    let dir = std::env::temp_dir().join(format!("tr_edit_entry_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.parent().unwrap().join("Top.SchDoc");
    let bytes = std::fs::read(&path).unwrap();
    let mut sheet = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    // a wire ending on LIN_TX (right side, 200 mil below the top edge at x = 3000 mil)
    let e0 = entry(&sheet, "LIN_TX").clone();
    let hot = sheet_entry_point(&sheet, &e0).unwrap();
    assert_eq!(hot, Point::mil(3000.0, 4800.0));
    let mut w = SchObject::new(
        tr_model::sch::SchId(sheet.objects.len() as u32),
        SchKind::Wire,
    );
    w.points = vec![hot, Point::mil(3600.0, 4800.0)];
    w.color = 8388608;
    sheet.objects.push(w);
    let wid = sheet.objects.len() - 1;
    let mut ed = SheetEditor::new(sheet);
    // 1) down by 290 mil → snapped to 500 mil from the top (5 steps), the wire end follows exactly
    ed.drag_begin(&[e0.id], "Move");
    ed.drag_to(Point::mil(-40.0, -290.0));
    ed.drag_end();
    let e1 = entry(&ed.sheet, "LIN_TX");
    assert_eq!((e1.style, e1.radius), (1, mil(500.0)));
    assert_eq!(e1.location, e0.location, "own location untouched");
    let p1 = sheet_entry_point(&ed.sheet, e1).unwrap();
    assert_eq!(p1, Point::mil(3000.0, 4500.0));
    assert_eq!(
        ed.sheet.objects[wid].points[0], p1,
        "wire end follows the entry"
    );
    assert_eq!(ed.undo_label(), Some("Move"));
    // 2) across the middle to the left side, 700 mil from the top
    ed.drag_begin(&[e0.id], "Move");
    ed.drag_to(Point::mil(-1900.0, -180.0));
    ed.drag_end();
    let e2 = entry(&ed.sheet, "LIN_TX");
    assert_eq!((e2.style, e2.radius), (0, mil(700.0)));
    // 3) never onto a corner: far below the symbol → last grid step above the bottom edge (1000 mil tall → 900)
    ed.drag_begin(&[e0.id], "Move");
    ed.drag_to(Point::mil(0.0, -5000.0));
    let e3 = entry(&ed.sheet, "LIN_TX");
    assert_eq!(e3.radius, mil(900.0));
    ed.drag_cancel();
    assert_eq!(
        entry(&ed.sheet, "LIN_TX").radius,
        mil(700.0),
        "Esc restores"
    );
    // undo / redo
    assert!(ed.undo());
    assert_eq!(entry(&ed.sheet, "LIN_TX").style, 1);
    assert!(ed.redo());
    // moving the sheet symbol drags the wire on its entry along (entry hot spot = symbol edge, not the origin)
    let sym = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.kind == SchKind::SheetSymbol)
        .unwrap()
        .id;
    let wire_on_left = {
        let at = sheet_entry_point(&ed.sheet, entry(&ed.sheet, "LIN_TX")).unwrap();
        let mut w = SchObject::new(
            tr_model::sch::SchId(ed.sheet.objects.len() as u32),
            SchKind::Wire,
        );
        w.points = vec![Point::mil(200.0, 4300.0), at];
        ed.add(w, "Place Wire")
    };
    ed.drag_begin(&[sym], "Move");
    ed.drag_to(Point::mil(0.0, -300.0));
    ed.drag_end();
    let w = ed.sheet.get(wire_on_left).unwrap();
    assert_eq!(
        *w.points.last().unwrap(),
        sheet_entry_point(&ed.sheet, entry(&ed.sheet, "LIN_TX")).unwrap()
    );
    // save + re-read: Side / DistanceFromTop
    let out = dir.join("Top_saved.SchDoc");
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), &out).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&out).unwrap();
    let b = entry(&back, "LIN_TX");
    assert_eq!((b.style, b.radius), (0, mil(700.0)));
    assert_eq!(b.props.get("DistanceFromTop"), Some("7"));
    assert_eq!(
        b.props.get("Side"),
        None,
        "left side = Side omitted like the reference files"
    );
    let other = entry(&back, "IN_POS");
    assert_eq!((other.style, other.radius), (0, mil(800.0)));
}

/// Place › Sheet Entry (Q-120): where an entry lands for a cursor point – the nearest edge of the sheet symbol
/// under the point, on the 100 mil grid, never on a corner; nothing away from every sheet symbol.
#[test]
fn entry_slot_is_the_nearest_edge_of_the_symbol_under_the_cursor() {
    let dir = std::env::temp_dir().join(format!("tr_edit_entry_slot_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let sheet =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    // the sample's sheet symbol: x 1000 … 3000 mil, y 4000 … 5000 mil
    let sym = sheet.of_kind(SchKind::SheetSymbol).next().unwrap().id;
    let slot = |x: f64, y: f64, all: bool| tr_edit::entry_slot(&sheet, Point::mil(x, y), all);
    // inside, near the right edge, 340 mil below the top → right side, 300 mil
    assert_eq!(slot(2900.0, 4660.0, false), Some((sym, 1, mil(300.0))));
    // just outside the left edge (within 100 mil) still aims at it
    assert_eq!(slot(950.0, 4500.0, false), Some((sym, 0, mil(500.0))));
    // the middle of the symbol, a little left of centre: left side
    assert_eq!(slot(1900.0, 4500.0, false), Some((sym, 0, mil(500.0))));
    // near the top edge: with all four sides the top edge, 700 mil from the left; left / right only: the nearer of
    // the two, and never the corner (100 mil is the first step)
    assert_eq!(slot(1700.0, 4980.0, true), Some((sym, 2, mil(700.0))));
    assert_eq!(slot(1700.0, 4980.0, false), Some((sym, 0, mil(100.0))));
    assert_eq!(slot(2400.0, 4010.0, true), Some((sym, 3, mil(1400.0))));
    // a corner is never taken: bottom-right corner → the last step above it
    assert_eq!(slot(3000.0, 4000.0, false), Some((sym, 1, mil(900.0))));
    assert_eq!(slot(3000.0, 4000.0, true), Some((sym, 1, mil(900.0))));
    // away from the symbol: nothing
    assert_eq!(slot(3200.0, 4500.0, true), None);
    assert_eq!(slot(2000.0, 5200.0, true), None);
    assert_eq!(slot(6000.0, 1000.0, false), None);
}

/// Of two sheet symbols under the cursor (one drawn inside the other) the smaller one takes the entry.
#[test]
fn entry_slot_takes_the_smallest_symbol_under_the_cursor() {
    let dir = std::env::temp_dir().join(format!("tr_edit_entry_nest_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut sheet =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let big = sheet.of_kind(SchKind::SheetSymbol).next().unwrap().id;
    // a second symbol inside the sample's (x 1000 … 3000, y 4000 … 5000): x 1500 … 2500, y 4200 … 4800
    let mut s = SchObject::new(
        tr_model::sch::SchId(sheet.objects.len() as u32),
        SchKind::SheetSymbol,
    );
    s.location = Point::mil(1500.0, 4800.0);
    s.corner = Some(Point::mil(2500.0, 4200.0));
    let small = s.id;
    sheet.objects.push(s);
    assert_eq!(
        tr_edit::entry_slot(&sheet, Point::mil(1600.0, 4500.0), true),
        Some((small, 0, mil(300.0)))
    );
    assert_eq!(
        tr_edit::entry_slot(&sheet, Point::mil(2900.0, 4500.0), true),
        Some((big, 1, mil(500.0)))
    );
}

/// A placed entry is one undo step and is saved with the key set of the reference files' entries, in their order
/// (`Side` / `IOType` only when not 0, no `IndexInSheet`); read back it sits where it was placed.
#[test]
fn a_placed_entry_is_one_step_and_is_saved_with_the_reference_key_set() {
    let dir = std::env::temp_dir().join(format!("tr_edit_entry_new_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.parent().unwrap().join("Top.SchDoc");
    let bytes = std::fs::read(&path).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let before = sheet.of_kind(SchKind::SheetEntry).count();
    let mut ed = SheetEditor::new(sheet);
    let (sym, side, dist) =
        tr_edit::entry_slot(&ed.sheet, Point::mil(2950.0, 4500.0), false).unwrap();
    assert_eq!((side, dist), (1, mil(500.0)));
    let a = ed.add(
        tr_io_refeda::schdoc::new::sheet_entry(sym, side, dist, "Entry1", 2),
        "Place Sheet Entry",
    );
    let (sym, side, dist) =
        tr_edit::entry_slot(&ed.sheet, Point::mil(1000.0, 4400.0), false).unwrap();
    let b = ed.add(
        tr_io_refeda::schdoc::new::sheet_entry(sym, side, dist, "Entry2", 0),
        "Place Sheet Entry",
    );
    assert_eq!(ed.undo_label(), Some("Place Sheet Entry"));
    assert_eq!(
        sheet_entry_point(&ed.sheet, ed.sheet.get(a).unwrap()),
        Some(Point::mil(3000.0, 4500.0))
    );
    assert_eq!(
        sheet_entry_point(&ed.sheet, ed.sheet.get(b).unwrap()),
        Some(Point::mil(1000.0, 4400.0))
    );
    // one step each
    assert!(ed.undo());
    assert_eq!(ed.sheet.of_kind(SchKind::SheetEntry).count(), before + 1);
    assert!(ed.redo());
    assert_eq!(ed.sheet.of_kind(SchKind::SheetEntry).count(), before + 2);
    let out = dir.join("Top_entries.SchDoc");
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), &out).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&out).unwrap();
    assert_eq!(back.of_kind(SchKind::SheetEntry).count(), before + 2);
    let keys = |name: &str| -> Vec<String> {
        entry(&back, name)
            .props
            .0
            .iter()
            .map(|(k, _)| k.clone())
            .collect()
    };
    assert_eq!(
        keys("Entry1"),
        [
            "RECORD",
            "OwnerIndex",
            "OwnerPartId",
            "Side",
            "DistanceFromTop",
            "Color",
            "AreaColor",
            "TextColor",
            "TextFontID",
            "TextStyle",
            "Name",
            "UniqueID",
            "IOType",
            "ArrowKind"
        ]
    );
    assert_eq!(
        keys("Entry2"),
        [
            "RECORD",
            "OwnerIndex",
            "OwnerPartId",
            "DistanceFromTop",
            "Color",
            "AreaColor",
            "TextColor",
            "TextFontID",
            "TextStyle",
            "Name",
            "UniqueID",
            "ArrowKind"
        ]
    );
    let e1 = entry(&back, "Entry1");
    assert_eq!((e1.style, e1.radius), (1, mil(500.0)));
    assert_eq!(e1.props.get("IOType"), Some("2"));
    assert_eq!(e1.props.get("ArrowKind"), Some("Block & Triangle"));
    assert_eq!(
        e1.owner,
        entry(&back, "LIN_TX").owner,
        "same sheet symbol as the file's own entries"
    );
    assert_eq!(
        sheet_entry_point(&back, e1),
        Some(Point::mil(3000.0, 4500.0))
    );
    let e2 = entry(&back, "Entry2");
    assert_eq!((e2.style, e2.radius), (0, mil(600.0)));
    // the entries the file had are untouched
    let old = entry(&back, "LIN_TX");
    assert_eq!((old.style, old.radius), (1, mil(200.0)));
}

/// An entry placed on a sheet symbol that is itself new in this session (not in the file yet): the writer numbers
/// the records anew – the saved entry is owned by the new symbol, the file's own entries by theirs.
#[test]
fn an_entry_on_a_new_sheet_symbol_is_saved_with_its_owner() {
    let dir = std::env::temp_dir().join(format!("tr_edit_entry_newsym_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.parent().unwrap().join("Top.SchDoc");
    let bytes = std::fs::read(&path).unwrap();
    let mut ed = SheetEditor::new(tr_io_refeda::schdoc::read_schdoc(&path).unwrap());
    // a new sheet symbol right of the sample's: x 6000 … 7000, y 3000 … 2000 mil
    let ids = ed.paste(
        &tr_io_refeda::schdoc::new::sheet_symbol(
            Point::mil(6000.0, 3000.0),
            mil(1000.0),
            mil(1000.0),
            "Extra",
            "Extra.SchDoc",
        ),
        Point::new(0, 0),
        "Place Sheet Symbol",
    );
    let sym = ids[0];
    let (owner, side, dist) =
        tr_edit::entry_slot(&ed.sheet, Point::mil(6950.0, 2600.0), false).unwrap();
    assert_eq!((owner, side, dist), (sym, 1, mil(400.0)));
    ed.add(
        tr_io_refeda::schdoc::new::sheet_entry(owner, side, dist, "NEW_OUT", 1),
        "Place Sheet Entry",
    );
    let out = dir.join("Top_newsym.SchDoc");
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), &out).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&out).unwrap();
    let e = entry(&back, "NEW_OUT");
    let owner = back.get(e.owner.unwrap()).unwrap();
    assert_eq!(owner.kind, SchKind::SheetSymbol);
    assert_eq!(owner.location, Point::mil(6000.0, 3000.0));
    assert_eq!(
        sheet_entry_point(&back, e),
        Some(Point::mil(7000.0, 2600.0))
    );
    assert_eq!(e.props.get("IOType"), Some("1"));
    // the file's own entries still belong to the file's own symbol
    let old = back.get(entry(&back, "LIN_TX").owner.unwrap()).unwrap();
    assert_eq!(old.location, Point::mil(1000.0, 5000.0));
}
