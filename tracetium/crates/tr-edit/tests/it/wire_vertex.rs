//! Owner click-test #2 item 4 (remaining kinds): vertex / segment drag of a selected wire – the vertex moves freely,
//! a segment moves perpendicular to itself (both vertices), other wires on a moved vertex follow, one undo step,
//! no zero-length segment left behind.
use tr_edit::SheetEditor;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn wire(id: u32, pts: &[(f64, f64)]) -> SchObject {
    let mut w = SchObject::new(SchId(id), SchKind::Wire);
    w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
    w
}

fn sheet() -> Sheet {
    Sheet {
        file_name: "w.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            // L-shaped wire: (100,100) → (500,100) → (500,400)
            wire(1, &[(100.0, 100.0), (500.0, 100.0), (500.0, 400.0)]),
            // a second wire starting on the corner (500,100)
            wire(2, &[(500.0, 100.0), (900.0, 100.0)]),
            // unrelated
            wire(3, &[(100.0, 800.0), (400.0, 800.0)]),
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

#[test]
fn vertex_drag_moves_only_that_vertex_and_wires_on_it() {
    let mut ed = SheetEditor::new(sheet());
    ed.drag_vertices_begin(SchId(1), &[1], "Move");
    ed.drag_to(Point::mil(100.0, 200.0));
    ed.drag_end();
    let w1 = ed.sheet.get(SchId(1)).unwrap();
    assert_eq!(
        w1.points,
        vec![
            Point::mil(100.0, 100.0),
            Point::mil(600.0, 300.0),
            Point::mil(500.0, 400.0)
        ]
    );
    assert_eq!(
        ed.sheet.get(SchId(2)).unwrap().points[0],
        Point::mil(600.0, 300.0),
        "wire on the corner follows"
    );
    assert_eq!(
        ed.sheet.get(SchId(3)).unwrap().points[0],
        Point::mil(100.0, 800.0)
    );
    assert_eq!(ed.undo_label(), Some("Move"));
    assert!(ed.undo());
    assert_eq!(
        ed.sheet.get(SchId(1)).unwrap().points[1],
        Point::mil(500.0, 100.0)
    );
    assert_eq!(
        ed.sheet.get(SchId(2)).unwrap().points[0],
        Point::mil(500.0, 100.0)
    );
}

#[test]
fn segment_drag_moves_perpendicular_only() {
    let mut ed = SheetEditor::new(sheet());
    // horizontal segment 0 (vertices 0, 1): only y follows
    ed.drag_vertices_begin(SchId(1), &[0, 1], "Move");
    ed.drag_to(Point::mil(300.0, -100.0));
    ed.drag_end();
    let w1 = ed.sheet.get(SchId(1)).unwrap();
    assert_eq!(
        w1.points,
        vec![
            Point::mil(100.0, 0.0),
            Point::mil(500.0, 0.0),
            Point::mil(500.0, 400.0)
        ]
    );
    assert_eq!(
        ed.sheet.get(SchId(2)).unwrap().points[0],
        Point::mil(500.0, 0.0)
    );
    // vertical segment 1 (vertices 1, 2): only x follows
    ed.drag_vertices_begin(SchId(1), &[1, 2], "Move");
    ed.drag_to(Point::mil(200.0, 700.0));
    ed.drag_cancel();
    assert_eq!(
        ed.sheet.get(SchId(1)).unwrap().points[2],
        Point::mil(500.0, 400.0),
        "Esc restores"
    );
}

#[test]
fn vertex_dragged_onto_its_neighbour_leaves_no_zero_length_segment() {
    let mut ed = SheetEditor::new(sheet());
    ed.drag_vertices_begin(SchId(1), &[2], "Move");
    ed.drag_to(Point::mil(0.0, -300.0)); // (500,400) → (500,100) = vertex 1
    ed.drag_end();
    assert_eq!(
        ed.sheet.get(SchId(1)).unwrap().points,
        vec![Point::mil(100.0, 100.0), Point::mil(500.0, 100.0)]
    );
}
