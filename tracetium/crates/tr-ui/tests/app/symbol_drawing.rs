//! Place › Drawing Tools in the library editor: arcs, polygons, ellipses and polylines become a part of the symbol, are
//! saved in the library and drawn with a part placed from it.
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{place, SheetPlaceDefaults, TracetiumApp};

const DOC: &str = "Sample.SchLib|RES";
const KINDS: [SchKind; 4] = [
    SchKind::Arc,
    SchKind::Polygon,
    SchKind::Ellipse,
    SchKind::Polyline,
];

#[test]
fn drawings_in_the_library_editor_are_saved_as_a_part_of_the_symbol() {
    let dir = std::env::temp_dir().join(format!("tr-ui-symbol-drawing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(DOC).unwrap();
    let at = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let d = SheetPlaceDefaults::default();
    place::draw_arc(ed, at(25.0, 0.0), mil(25.0), 0.0, 180.0, &d).unwrap();
    let arrow = [at(0.0, 50.0), at(30.0, 60.0), at(30.0, 40.0)];
    place::draw_polygon(ed, &arrow, &d).unwrap();
    place::draw_ellipse(ed, at(0.0, 100.0), mil(20.0), mil(10.0), &d).unwrap();
    place::draw_line(ed, &arrow, &d).unwrap();
    p.save(DOC).unwrap();

    let mut again = TracetiumApp::new();
    again.open_project(&prj).unwrap();
    again.open_document(DOC);
    let p = again.project.as_mut().unwrap();
    let sheet = p.editor(DOC).unwrap().sheet.clone();
    let part = sheet.of_kind(SchKind::Component).next().unwrap().id;
    for kind in KINDS {
        let o = sheet
            .of_kind(kind)
            .next()
            .unwrap_or_else(|| panic!("{kind:?}"));
        assert_eq!(o.owner, Some(part), "{kind:?}");
        assert_eq!(o.color, 0x80_0000, "{kind:?} has the colour of a symbol");
        assert_eq!(o.props.get("OwnerPartId"), Some("1"), "{kind:?}");
    }
    let arc = sheet.of_kind(SchKind::Arc).next().unwrap();
    assert_eq!((arc.location, arc.radius), (at(25.0, 0.0), mil(25.0)));
    assert_eq!((arc.start_angle, arc.end_angle), (0.0, 180.0));

    // on a sheet the same tools stay free drawings
    again.open_document("Child.SchDoc");
    let p = again.project.as_mut().unwrap();
    let ed = p.editor("Child.SchDoc").unwrap();
    let id = place::draw_arc(ed, at(500.0, 500.0), mil(100.0), 0.0, 90.0, &d).unwrap();
    let free = ed.sheet.get(id).unwrap();
    assert_eq!((free.owner, free.color), (None, 0xFF_0000));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pins_that_share_one_end_get_no_junction_in_the_library() {
    let dir = std::env::temp_dir().join(format!("tr-ui-symbol-pins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(DOC).unwrap();
    let pin = ed.sheet.of_kind(SchKind::Pin).next().unwrap().clone();
    for _ in 0..2 {
        ed.add(pin.clone(), "Place Pin");
    }
    let pins: Vec<_> = ed.sheet.of_kind(SchKind::Pin).map(|o| o.id).collect();
    ed.move_by(&pins, Point::new(mil(100.0), 0), "Move");
    let same = ed
        .sheet
        .of_kind(SchKind::Pin)
        .filter(|o| o.location == pin.location + Point::new(mil(100.0), 0));
    assert_eq!(same.count(), 3, "three pins share one end");
    assert_eq!(ed.sheet.of_kind(SchKind::Junction).count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
