//! The Comment of a library part when it is placed (Q-329, measured): not set → the part's name, a text stays, and the
//! automatic position follows the body and the sides that have pins, after turning and mirroring.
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
    // measured: a part without a Comment record gets a visible one with its name at the automatic position
    let mut lib = part("*", &[2]);
    lib.objects.remove(2);
    let clip = library_clip(&lib);
    let c = comment(&clip);
    assert_eq!((c.text.as_str(), c.hidden), ("PART7", false));
    assert_eq!(c.owner, Some(SchId(0)));
    assert_eq!(c.location, Point::mil(0.0, -100.0));
    let keys: Vec<&str> = c.props.0.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "RECORD",
            "OwnerIndex",
            "IndexInSheet",
            "OwnerPartId",
            "Location.X",
            "Location.Y",
            "Color",
            "FontID",
            "Text",
            "Name",
            "UniqueID"
        ]
    );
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
    settle_texts(&mut clip, true);
    let c = comment(&clip);
    assert_eq!(c.location, Point::mil(-300.0, -320.0));
    assert_eq!((c.orientation, c.justification), (0, 0));
    // mirrored about the vertical: body (-400, 0) – (0, 300)
    let mut clip = library_clip(&part("10k", &[2]));
    tr_ui::mirror_clip(&mut clip, true);
    settle_texts(&mut clip, true);
    assert_eq!(comment(&clip).location, Point::mil(-400.0, -100.0));
    // a comment placed by hand turns with the part
    let mut lib = part("10k", &[2]);
    lib.objects[2].props.set("NotAutoPosition", "T");
    let mut clip = library_clip(&lib);
    assert_eq!(comment(&clip).location, Point::mil(-50.0, -150.0));
    tr_ui::turn_clip(&mut clip, 1);
    settle_texts(&mut clip, true);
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
    settle_texts(&mut clip, true);
    assert_eq!(comment(&clip).location, Point::mil(-150.0, -350.0));
}

/// A designator placed as in every library part.
fn with_designator(mut lib: LibComponent) -> LibComponent {
    let mut d = SchObject::new(SchId(lib.objects.len() as u32), SchKind::Designator);
    d.owner = Some(SchId(0));
    d.text = "U?".into();
    d.location = Point::mil(-50.0, 50.0);
    lib.objects.push(d);
    lib
}

fn designator(clip: &[SchObject]) -> &SchObject {
    clip.iter().find(|o| o.kind == SchKind::Designator).unwrap()
}

/// Measured table: body (0, 0) – (400, 300) mil, pins 200 mil.
#[test]
fn the_designator_stands_where_the_sides_with_pins_leave_room() {
    for (pins, x, y) in [
        (&[][..], 0.0, 300.0),
        (&[0, 2], 0.0, 300.0),
        (&[3, 2], 0.0, 300.0),
        (&[1], 0.0, -100.0),
        (&[1, 3, 2], 400.0, 200.0),
        (&[0, 1, 2, 3], 620.0, 300.0),
    ] {
        let clip = library_clip(&with_designator(part("10k", pins)));
        assert_eq!(
            designator(&clip).location,
            Point::mil(x, y),
            "pins {pins:?}"
        );
    }
    // turned upside down: body (-400, -300) – (0, 0), the text stays level with its anchor at the lower left
    let mut clip = library_clip(&with_designator(part("10k", &[2])));
    tr_ui::turn_clip(&mut clip, 2);
    settle_texts(&mut clip, true);
    let d = designator(&clip);
    assert_eq!(d.location, Point::mil(-400.0, 0.0));
    assert_eq!((d.orientation, d.justification), (0, 0));
}

/// Measured: a comment hidden in the library stays hidden and still gets the name; the designator takes its place, as
/// it does when a visible comment was placed by hand.
#[test]
fn the_designator_takes_the_place_a_comment_leaves_free() {
    for (stored, placed) in [("*", "PART7"), ("text", "text")] {
        let mut lib = with_designator(part(stored, &[0, 2]));
        lib.objects[2].hidden = true;
        let clip = library_clip(&lib);
        let c = comment(&clip);
        assert_eq!((c.text.as_str(), c.hidden), (placed, true));
        assert_eq!(c.location, Point::mil(-50.0, -150.0));
        assert_eq!(designator(&clip).location, Point::mil(0.0, -100.0));
        // measured places of the hidden comment after a turn: 20 mil past the left and the top pin
        for (turns, x, y) in [(1, -300.0, 620.0), (2, -620.0, 0.0), (3, 0.0, 220.0)] {
            let mut lib = with_designator(part(stored, &[0, 2]));
            lib.objects[2].hidden = true;
            let mut clip = library_clip(&lib);
            tr_ui::turn_clip(&mut clip, turns);
            settle_texts(&mut clip, true);
            let c = comment(&clip);
            assert_eq!((c.orientation, c.justification), (0, 0));
            assert_eq!(c.location, Point::mil(x, y), "{turns} quarter turns");
        }
    }
    let mut lib = with_designator(part("10k", &[0, 2]));
    lib.objects[2].props.set("NotAutoPosition", "T");
    let clip = library_clip(&lib);
    assert_eq!(comment(&clip).location, Point::mil(-50.0, -150.0));
    assert_eq!(designator(&clip).location, Point::mil(0.0, -100.0));
    // hidden and placed by hand: the same
    lib.objects[2].hidden = true;
    let clip = library_clip(&lib);
    assert_eq!(comment(&clip).location, Point::mil(-50.0, -150.0));
    assert_eq!(designator(&clip).location, Point::mil(0.0, -100.0));
    // a designator placed by hand stays
    let mut lib = with_designator(part("10k", &[0, 2]));
    lib.objects
        .last_mut()
        .unwrap()
        .props
        .set("NotAutoPosition", "T");
    let clip = library_clip(&lib);
    assert_eq!(designator(&clip).location, Point::mil(-50.0, 50.0));
}

/// Measured: outlines made of lines reach further than their vertices by 0 / 10 / 30 / 50 mil (Smallest / Small /
/// Medium / Large) on the sides they define; an arc of any width adds nothing.
#[test]
fn a_line_outside_the_body_moves_the_comment_by_its_width() {
    let place = |kind, width: u8, from: (f64, f64), to: (f64, f64)| {
        let mut lib = part("10k", &[2]);
        let mut o = SchObject::new(SchId(4), kind);
        o.owner = Some(SchId(0));
        o.line_width = width;
        let (a, b) = (Point::mil(from.0, from.1), Point::mil(to.0, to.1));
        match kind {
            SchKind::Line => (o.location, o.corner) = (a, Some(b)),
            SchKind::Arc => {
                o.location = Point::ORIGIN;
                o.radius = mil(100.0);
                (o.start_angle, o.end_angle) = (180.0, 270.0);
            }
            _ => o.points = vec![a, b],
        }
        lib.objects.push(o);
        comment(&library_clip(&lib)).location
    };
    let inside = (100.0, 100.0);
    for kind in [SchKind::Line, SchKind::Polyline, SchKind::Polygon] {
        for (width, by) in [(0, 0.0), (1, 10.0), (2, 30.0), (3, 50.0)] {
            for (to, x, y) in [
                ((-100.0, -50.0), -100.0 - by, -150.0 - by),
                ((200.0, -100.0), 0.0, -200.0 - by),
                ((-100.0, 200.0), -100.0 - by, -100.0),
                ((500.0, 400.0), 0.0, -100.0),
            ] {
                let at = place(kind, width, inside, to);
                assert_eq!(at, Point::mil(x, y), "{kind:?} width {width} to {to:?}");
            }
        }
    }
    for (width, by) in [(0, 0.0), (3, 50.0)] {
        let at = place(SchKind::Bezier, width, inside, (-100.0, -50.0));
        assert_eq!(at, Point::mil(-100.0 - by, -150.0 - by), "Bezier {width}");
    }
    for width in 0..4 {
        let at = place(SchKind::Arc, width, inside, inside);
        assert_eq!(at, Point::mil(-100.0, -200.0), "arc {width}");
    }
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
