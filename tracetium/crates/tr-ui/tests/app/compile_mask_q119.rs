//! Q-119 (Q-092 leftovers): the placement defaults of Place › Directives › Compile Mask (Collapsed, Border / Fill
//! colours edited while the tool is paused by Tab), Properties › Width / Height of a placed mask (one undo step, the
//! lower-left corner stays) and the Find Similar rows of a mask (Collapsed, Width, Height, Fill Color).
use tr_edit::SheetEditor;
use tr_model::sch::{SchKind, Sheet};
use tr_model::units::{mil, Point};
use tr_ui::place::{self, MaskLook};

fn blank() -> Sheet {
    let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    tr_io_refeda::schdoc::read_schdoc_bytes("Q119.SchDoc", &bytes).unwrap()
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn placed_mask_takes_the_placement_defaults() {
    let mut ed = SheetEditor::new(blank());
    // factory look: active, the corpus colours
    let a = place::compile_mask(&mut ed, pt(100.0, 100.0), pt(500.0, 300.0)).unwrap();
    let o = ed.sheet.get(a).unwrap().clone();
    assert!(tr_conn::mask::is_active(&o));
    assert_eq!((o.color, o.area_color), (128, 16448250));
    assert_eq!(o.props.get("AreaColor"), Some("16448250"));
    // the defaults of a paused placement: collapsed, other colours
    let look = MaskLook {
        collapsed: true,
        border: 255,
        fill: 65280,
    };
    let b = place::compile_mask_styled(&mut ed, pt(600.0, 100.0), pt(900.0, 400.0), look).unwrap();
    let o = ed.sheet.get(b).unwrap().clone();
    assert!(!tr_conn::mask::is_active(&o));
    assert_eq!(o.props.get("Collapsed"), Some("T"));
    assert_eq!((o.color, o.area_color), (255, 65280));
    assert_eq!(
        (o.props.get("Color"), o.props.get("AreaColor")),
        (Some("255"), Some("65280"))
    );
    assert_eq!(ed.undo_label(), Some("Place Compile Mask"));
    // corners on one line place nothing
    assert!(place::compile_mask_styled(&mut ed, pt(0.0, 0.0), pt(0.0, 500.0), look).is_none());
}

#[test]
fn width_and_height_move_the_opposite_corner_in_one_step() {
    let mut ed = SheetEditor::new(blank());
    // drawn from the top-right to the bottom-left: location / corner normalised by the writer helper
    let id = place::compile_mask(&mut ed, pt(3500.0, 3600.0), pt(2700.0, 2400.0)).unwrap();
    assert!(place::set_mask_size(
        &mut ed,
        &[id],
        Some(mil(1000.0)),
        None
    ));
    let o = ed.sheet.get(id).unwrap().clone();
    assert_eq!(o.location, pt(2700.0, 2400.0));
    assert_eq!(o.corner, Some(pt(3700.0, 3600.0)));
    assert_eq!(ed.undo_label(), Some("Change Size"));
    assert!(place::set_mask_size(&mut ed, &[id], None, Some(mil(800.0))));
    assert_eq!(ed.sheet.get(id).unwrap().corner, Some(pt(3700.0, 3200.0)));
    // refused: zero / negative, the same size, not a mask
    assert!(!place::set_mask_size(&mut ed, &[id], Some(0), None));
    assert!(!place::set_mask_size(
        &mut ed,
        &[id],
        None,
        Some(-mil(10.0))
    ));
    assert!(!place::set_mask_size(
        &mut ed,
        &[id],
        Some(mil(1000.0)),
        Some(mil(800.0))
    ));
    ed.undo();
    assert_eq!(ed.sheet.get(id).unwrap().corner, Some(pt(3700.0, 3600.0)));
    ed.undo();
    assert_eq!(ed.sheet.get(id).unwrap().corner, Some(pt(3500.0, 3600.0)));
    // several masks: one step, each keeps its own lower-left corner; a text frame in the set refuses the change
    let b = place::compile_mask(&mut ed, pt(0.0, 0.0), pt(100.0, 300.0)).unwrap();
    assert!(place::set_mask_size(
        &mut ed,
        &[id, b],
        None,
        Some(mil(500.0))
    ));
    assert_eq!(ed.sheet.get(id).unwrap().corner, Some(pt(3500.0, 2900.0)));
    assert_eq!(ed.sheet.get(b).unwrap().corner, Some(pt(100.0, 500.0)));
    assert_eq!(ed.undo_label(), Some("Change Size"));
    ed.undo();
    assert_eq!(ed.sheet.get(b).unwrap().corner, Some(pt(100.0, 300.0)));
    let tf = ed.add(
        tr_io_refeda::schdoc::new::text_frame(pt(0.0, 0.0), pt(200.0, 200.0), "x"),
        "Place Text Frame",
    );
    assert!(!place::set_mask_size(
        &mut ed,
        &[b, tf],
        Some(mil(50.0)),
        None
    ));
}

#[test]
fn find_similar_rows_of_a_mask() {
    let mut ed = SheetEditor::new(blank());
    let id = place::compile_mask(&mut ed, pt(100.0, 100.0), pt(600.0, 300.0)).unwrap();
    let o = ed.sheet.get(id).unwrap().clone();
    assert_eq!(o.kind, SchKind::CompileMask);
    let rows = tr_ui::find_similar::sheet_attrs(&ed.sheet, &o);
    let get = |n: &str| {
        rows.iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    assert_eq!(get("Object Kind"), "Compile Mask");
    assert_eq!(get("Collapsed"), "False");
    assert_eq!(get("Width"), "500mil");
    assert_eq!(get("Height"), "200mil");
    assert_eq!(get("Fill Color"), "#FAFAFA");
    place::set_masks_collapsed(&mut ed, &[id], true);
    let o = ed.sheet.get(id).unwrap().clone();
    let rows = tr_ui::find_similar::sheet_attrs(&ed.sheet, &o);
    assert!(rows.contains(&("Collapsed".to_string(), "True".to_string())));
}

/// The record-211 text of the one compile mask of the sheet as the writer stores it.
fn mask_record(sh: &Sheet) -> String {
    let bytes = tr_io_refeda::schdoc::write_file_header(sh);
    let text = String::from_utf8_lossy(&bytes).to_string();
    let at = text.find("|RECORD=211|").expect("record 211 written");
    let end = text[at + 1..]
        .find("|RECORD=")
        .map(|e| at + 1 + e)
        .unwrap_or(text.len());
    text[at..end].to_string()
}

/// Q-133 (RefEDA measured, Item 6e): Properties › Border Smallest..Large = key LineWidth 0..3, written only when not
/// Smallest (Medium = `LineWidth=2`); Collapsed and Disabled = `Collapsed=T`, the key only when on. One undo step
/// "Change Border"; a change that changes nothing and widths above Large are refused; read back after the save.
#[test]
fn q133_border_and_collapsed_keys_as_measured() {
    let mut ed = SheetEditor::new(blank());
    let id = place::compile_mask(&mut ed, pt(100.0, 100.0), pt(600.0, 300.0)).unwrap();
    let rec = mask_record(&ed.sheet);
    assert!(!rec.contains("LineWidth"), "{rec}");
    assert!(!rec.contains("Collapsed"), "{rec}");
    assert!(
        !place::set_masks_border(&mut ed, &[id], 0),
        "Smallest already"
    );
    assert!(!place::set_masks_border(&mut ed, &[id], 4));
    assert!(place::set_masks_border(&mut ed, &[id], 2));
    assert_eq!(ed.undo_label(), Some("Change Border"));
    place::set_masks_collapsed(&mut ed, &[id], true);
    let rec = mask_record(&ed.sheet);
    assert!(rec.contains("|LineWidth=2"), "{rec}");
    assert!(rec.contains("|Collapsed=T"), "{rec}");
    assert!(!rec.contains("IsCollapsed"), "{rec}");
    // read back
    let back = tr_io_refeda::schdoc::parse_file_header(
        "Q133.SchDoc",
        &tr_io_refeda::schdoc::write_file_header(&ed.sheet),
    )
    .unwrap();
    let m = back.of_kind(SchKind::CompileMask).next().unwrap();
    assert_eq!(m.line_width, 2);
    assert!(!tr_conn::mask::is_active(m));
    // Smallest again and expanded: both keys gone
    assert!(place::set_masks_border(&mut ed, &[id], 0));
    place::set_masks_collapsed(&mut ed, &[id], false);
    let rec = mask_record(&ed.sheet);
    assert!(!rec.contains("LineWidth"), "{rec}");
    assert!(!rec.contains("Collapsed"), "{rec}");
    // not a mask: refused
    let w = place::wire(&mut ed, &[pt(0.0, 0.0), pt(100.0, 0.0)], 0, false);
    assert!(!place::set_masks_border(&mut ed, &[w], 1));
}
