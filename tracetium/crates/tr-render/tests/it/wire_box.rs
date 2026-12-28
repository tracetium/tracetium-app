//! The selection frame of a wire is the box of its points: the sheet origin, where its unused location is, is not in it.
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect};

#[test]
fn the_box_of_a_wire_is_the_box_of_its_points() {
    let ends = [Point::mil(2900.0, 5900.0), Point::mil(4100.0, 6100.0)];
    let mut wire = SchObject::new(SchId(0), SchKind::Wire);
    wire.points = ends.to_vec();
    let sheet = Sheet {
        objects: vec![wire],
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
    };
    let expected = Rect::new(ends[0], ends[1]);
    assert_eq!(tr_render::pick::object_box(&sheet, SchId(0)), expected);
}
