//! The Comment of a library part when it is placed (Q-329, measured): not set → the part's name, a text stays, and the
//! automatic position follows the body and the sides that have pins, after turning and mirroring (all texts: Q-466).
use egui_kittest::kittest::Queryable;
use tr_io_refeda::schlib::LibComponent;
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::libclip::{library_clip, settle_texts};

/// Body (0, 0) – (400, 300) mil, 200-mil pins with the given orientations (0 right, 1 up, 2 left, 3 down), a Comment
/// where every library part has it.
fn part(comment: &str, pins: &[u8]) -> LibComponent {
    let mut comp = SchObject::new(SchId(0), SchKind::Component);
    comp.current_part = 1;
    comp.part_count = 2;
    let child = |k: usize, kind| {
        let mut o = SchObject::new(SchId(k as u32), kind);
        o.owner = Some(SchId(0));
        o
    };
    let mut body = child(1, SchKind::Rectangle);
    body.corner = Some(Point::mil(400.0, 300.0));
    let mut text = child(2, SchKind::Parameter);
    text.name = "Comment".into();
    text.text = comment.into();
    text.location = Point::mil(-50.0, -150.0);
    let mut objects = vec![comp, body, text];
    for &side in pins {
        let mut p = child(objects.len(), SchKind::Pin);
        p.orientation = side;
        p.pin_length = mil(200.0);
        p.location = match side {
            0 => Point::mil(400.0, 100.0),
            1 => Point::mil(100.0, 300.0),
            2 => Point::mil(0.0, 100.0),
            _ => Point::mil(100.0, 0.0),
        };
        objects.push(p);
    }
    LibComponent {
        name: "PART7".into(),
        description: String::new(),
        records: vec![Vec::new(); objects.len()],
        objects,
        storage: "/PART7".into(),
        undecoded: 0,
    }
}

fn comment(clip: &[SchObject]) -> &SchObject {
    clip.iter().find(|o| o.kind == SchKind::Parameter).unwrap()
}

#[test]
fn a_comment_that_is_not_set_becomes_the_name_of_the_placed_part() {
    for (stored, placed) in [
        ("*", "PART7"),
        ("", "PART7"),
        ("10k", "10k"),
        ("=Value", "=Value"),
    ] {
        let lib = part(stored, &[2]);
        assert_eq!(comment(&library_clip(&lib)).text, placed, "{stored:?}");
        assert_eq!(comment(&lib.objects).text, stored);
    }
    // a part without a Comment gets none
    let mut lib = part("*", &[2]);
    lib.objects.remove(2);
    assert!(library_clip(&lib)
        .iter()
        .all(|o| o.kind != SchKind::Parameter));
}

#[test]
fn the_comment_stands_where_the_sides_with_pins_leave_room() {
    for (pins, x, y) in [
        (&[][..], 0.0, -100.0),
        (&[0, 2], 0.0, -100.0),
        (&[3, 2], 0.0, -320.0),
        (&[1], 0.0, -200.0),
        (&[1, 3, 2], 400.0, 100.0),
        (&[0, 1, 2, 3], 620.0, 200.0),
    ] {
        let clip = library_clip(&part("10k", pins));
        assert_eq!(comment(&clip).location, Point::mil(x, y), "pins {pins:?}");
    }
}

#[test]
fn the_comment_of_a_turned_or_mirrored_part_is_placed_anew_and_reads_level() {
    // a quarter turn: body (-300, 0) – (0, 400), the pin that pointed left points down
    let mut clip = library_clip(&part("10k", &[2]));
    tr_ui::turn_clip(&mut clip, 1);
    settle_texts(&mut clip);
    let c = comment(&clip);
    assert_eq!(c.location, Point::mil(-300.0, -320.0));
    assert_eq!((c.orientation, c.justification), (0, 0));
    // mirrored about the vertical: body (-400, 0) – (0, 300)
    let mut clip = library_clip(&part("10k", &[2]));
    tr_ui::mirror_clip(&mut clip, true);
    settle_texts(&mut clip);
    assert_eq!(comment(&clip).location, Point::mil(-400.0, -100.0));
    // a comment placed by hand turns with the part
    let mut lib = part("10k", &[2]);
    lib.objects[2].props.set("NotAutoPosition", "T");
    let mut clip = library_clip(&lib);
    assert_eq!(comment(&clip).location, Point::mil(-50.0, -150.0));
    tr_ui::turn_clip(&mut clip, 1);
    settle_texts(&mut clip);
    assert_eq!(comment(&clip).location, Point::mil(150.0, -50.0));
}

/// Only the graphics of the shown part count, and a round body reaches as far as its radius.
#[test]
fn the_shown_part_and_a_round_body_decide_the_edges() {
    let mut lib = part("10k", &[2]);
    let mut circle = SchObject::new(SchId(4), SchKind::Ellipse);
    circle.owner = Some(SchId(0));
    circle.owner_part = 2;
    circle.location = Point::mil(100.0, 0.0);
    circle.radius = mil(250.0);
    circle.radius2 = mil(250.0);
    lib.objects.push(circle);
    let mut clip = library_clip(&lib);
    assert_eq!(comment(&clip).location, Point::mil(0.0, -100.0));
    tr_ui::set_clip_part(&mut clip, 2);
    settle_texts(&mut clip);
    assert_eq!(comment(&clip).location, Point::mil(-150.0, -350.0));
}

/// Measured: a slanted line that leaves the body enlarges the box by 10 mil on the sides it defines, not on the others.
#[test]
fn a_line_outside_the_body_moves_the_comment_by_ten_mil_more() {
    for (from, to, x, y) in [
        ((100.0, 100.0), (-100.0, -50.0), -110.0, -160.0),
        ((100.0, 100.0), (200.0, -50.0), 0.0, -160.0),
        ((-100.0, 200.0), (100.0, 100.0), -110.0, -100.0),
        ((100.0, 100.0), (500.0, 400.0), 0.0, -100.0),
    ] {
        let mut lib = part("10k", &[2]);
        let mut line = SchObject::new(SchId(4), SchKind::Line);
        line.owner = Some(SchId(0));
        line.line_width = 1;
        line.location = Point::mil(from.0, from.1);
        line.corner = Some(Point::mil(to.0, to.1));
        lib.objects.push(line);
        let clip = library_clip(&lib);
        assert_eq!(comment(&clip).location, Point::mil(x, y), "{from:?} {to:?}");
    }
}

/// Measured: lines, polylines and polygons widen the box by their width class, a rectangle does not.
#[test]
fn the_width_of_a_line_widens_the_box() {
    for (width, by) in [(0, 0.0), (1, 10.0), (2, 30.0), (3, 50.0)] {
        for kind in [SchKind::Line, SchKind::Polyline, SchKind::Polygon] {
            let mut lib = part("10k", &[2]);
            lib.objects[1].line_width = width;
            let mut o = SchObject::new(SchId(4), kind);
            o.owner = Some(SchId(0));
            o.line_width = width;
            let ends = [Point::mil(-100.0, 200.0), Point::mil(100.0, -100.0)];
            o.location = ends[0];
            o.corner = Some(ends[1]);
            o.points = ends.to_vec();
            lib.objects.push(o);
            let clip = library_clip(&lib);
            let want = Point::mil(-100.0 - by, -200.0 - by);
            assert_eq!(comment(&clip).location, want, "{kind:?} {width}");
        }
    }
}

/// Q-466, measured: the designator and the parameters leave the places of the library too, the `Value` of a part with
/// two pins comes before the Comment, and a text placed by hand keeps its place and turns with the part.
#[test]
fn all_texts_of_a_placed_part_stand_at_their_automatic_places() {
    let mut lib = part("10k", &[0, 2]);
    for (kind, name) in [
        (SchKind::Designator, "Designator"),
        (SchKind::Parameter, "Tolerance"),
        (SchKind::Parameter, "Value"),
        (SchKind::Parameter, "Fixed"),
    ] {
        let mut o = SchObject::new(SchId(lib.objects.len() as u32), kind);
        o.owner = Some(SchId(0));
        o.name = name.into();
        o.location = Point::mil(700.0, 70.0);
        if name == "Fixed" {
            o.props.set("NotAutoPosition", "T");
        }
        lib.objects.push(o);
    }
    let places = |clip: &[SchObject]| -> Vec<(String, Point)> {
        ["Designator", "Value", "Tolerance", "Comment", "Fixed"]
            .iter()
            .map(|n| {
                let o = clip.iter().find(|o| o.name == *n).unwrap();
                (n.to_string(), o.location)
            })
            .collect()
    };
    let want = |rows: [(f64, f64); 5]| -> Vec<(String, Point)> {
        ["Designator", "Value", "Tolerance", "Comment", "Fixed"]
            .iter()
            .zip(rows)
            .map(|(n, (x, y))| (n.to_string(), Point::mil(x, y)))
            .collect()
    };
    let mut clip = library_clip(&lib);
    let level = [
        (0.0, 300.0),
        (0.0, -100.0),
        (0.0, -200.0),
        (0.0, -300.0),
        (700.0, 70.0),
    ];
    assert_eq!(places(&clip), want(level));
    // a quarter turn: body (-300, 0) – (0, 400), pins up and down
    tr_ui::turn_clip(&mut clip, 1);
    settle_texts(&mut clip);
    let upright = [
        (0.0, 300.0),
        (0.0, 200.0),
        (0.0, 100.0),
        (0.0, 0.0),
        (-70.0, 700.0),
    ];
    assert_eq!(places(&clip), want(upright));
}

/// A component of several parts was not measured: only its Comment is placed, as if it were the only text.
#[test]
fn of_a_component_of_several_parts_only_the_comment_moves() {
    let mut lib = part("10k", &[0, 2]);
    lib.objects[0].part_count = 3;
    let place = Point::mil(700.0, 70.0);
    for (kind, name) in [
        (SchKind::Designator, "Designator"),
        (SchKind::Parameter, "Value"),
    ] {
        let mut o = SchObject::new(SchId(lib.objects.len() as u32), kind);
        o.owner = Some(SchId(0));
        o.name = name.into();
        o.location = place;
        lib.objects.push(o);
    }
    let clip = library_clip(&lib);
    let at = |name: &str| clip.iter().find(|o| o.name == name).unwrap().location;
    assert_eq!(at("Comment"), Point::mil(0.0, -100.0));
    assert_eq!((at("Designator"), at("Value")), (place, place));
}

/// Place › Part in the window, a turn with Space included: the sheet gets the name, not the `*` of the library.
#[test]
fn a_part_placed_in_the_window_shows_its_name_as_comment() {
    let dir = std::env::temp_dir().join(format!("tr-ui-libcomment-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = tr_ui::TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let spec = tr_ui::project::SymbolSpec {
        name: "PART7".into(),
        pins: vec![tr_ui::project::SymbolPin {
            number: "1".into(),
            name: "A".into(),
            electrical: 4,
            side: tr_ui::project::PinSide::Left,
            position: None,
        }],
        ..Default::default()
    };
    let p = app.project.as_mut().unwrap();
    p.create_lib_symbol(Some("Sample.SchLib"), &spec).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut tr_ui::TracetiumApp| app.ui(ui), app);
    h.run();
    for label in ["Place", "Part…  P, P", "PART7", "OK"] {
        h.get_by_label(label).click();
        h.run();
    }
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let pos = view.to_screen(Point::mil(6000.0, 2000.0));
    h.hover_at(pos);
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let sheet = &h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet;
    let part = sheet
        .of_kind(SchKind::Component)
        .find(|c| c.name == "PART7")
        .expect("PART7 on the sheet");
    let c = sheet
        .children(part.id)
        .find(|o| o.kind == SchKind::Parameter)
        .expect("its Comment");
    assert_eq!(
        (c.text.as_str(), c.orientation, c.hidden),
        ("PART7", 0, false)
    );
    // body 600 x 200 mil turned a quarter: (0, 0) – (200, 600), its pin points down (300 mil)
    assert_eq!(c.location - part.location, Point::mil(0.0, -420.0));
    let _ = std::fs::remove_dir_all(dir);
}
