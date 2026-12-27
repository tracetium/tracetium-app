//! A wire is stored by its points alone. Moving, turning or mirroring one writes no location into its record.
use tr_edit::SheetEditor;
use tr_io_refeda::schdoc::{object_from_props, sync_props};
use tr_model::sch::{Props, SchId, Sheet};
use tr_model::units::{mil, Point};

const WIRE: SchId = SchId(0);

fn sheet_with_a_wire() -> SheetEditor {
    let record = "RECORD=27|OwnerPartId=-1|LineWidth=1|LocationCount=2|X1=290|Y1=590|X2=410|Y2=590";
    let props = Props(
        (record.split('|').filter_map(|f| f.split_once('=')))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    );
    SheetEditor::new(Sheet {
        objects: vec![object_from_props(WIRE.0, props)],
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    })
}

/// The points the wire has in its written record, and whether that record holds a location.
fn stored(ed: &SheetEditor) -> (Vec<Point>, bool) {
    let mut wire = ed.sheet.get(WIRE).unwrap().clone();
    sync_props(&mut wire);
    let located = wire.props.0.iter().any(|(k, _)| k.starts_with("Location."));
    (object_from_props(WIRE.0, wire.props).points, located)
}

#[test]
fn a_moved_wire_is_stored_without_a_location() {
    let mut ed = sheet_with_a_wire();
    ed.move_by(&[WIRE], Point::mil(2200.0, -100.0), "Move");
    let there = vec![Point::mil(5100.0, 5800.0), Point::mil(6300.0, 5800.0)];
    assert_eq!(stored(&ed), (there, false));
}

#[test]
fn a_turned_wire_is_stored_without_a_location() {
    let mut ed = sheet_with_a_wire();
    ed.rotate_quarters(&[WIRE], Point::mil(2900.0, 5900.0), 1, "Rotate");
    let there = vec![Point::mil(2900.0, 5900.0), Point::mil(2900.0, 7100.0)];
    assert_eq!(stored(&ed), (there, false));
}

#[test]
fn a_mirrored_wire_is_stored_without_a_location() {
    let mut ed = sheet_with_a_wire();
    ed.mirror(&[WIRE], Point::mil(2900.0, 5900.0), true, "Mirror");
    let there = vec![Point::mil(2900.0, 5900.0), Point::mil(1700.0, 5900.0)];
    assert_eq!(stored(&ed), (there, false));
}
