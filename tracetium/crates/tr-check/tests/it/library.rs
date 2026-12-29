//! Component Rule Check (QUEUE Q-508): one bad case per check, and a clean symbol and footprint that report nothing.
//! The expected values are worked out by hand from the sizes in each case, not by the code under test.
use std::collections::BTreeMap;
use tr_check::library::{
    check_footprint, check_pair, check_symbol, csv, LibCheck, LibFinding, Limits, Place,
};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, mm};
use tr_model::{
    Board, BoardBuilder, BodyModel, Contour, Hole, Layer, ObjectId, PadShape, Point, RegionKind,
    RuleKind, Scope, Shape, Side,
};

const TOP: Layer = Layer::Overlay(Side::Top);

fn checks(f: &[LibFinding]) -> Vec<LibCheck> {
    f.iter().map(|f| f.check).collect()
}

/// A resistor: `R?`, pins 1 and 2 on the 100 mil grid.
fn symbol() -> Sheet {
    let mut s = Sheet {
        file_name: "Test.SchLib".into(),
        width: mil(11500.0),
        height: mil(7600.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: Vec::new(),
        header: Default::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    let object = |id, kind, text: &str| {
        let mut o = SchObject::new(SchId(id), kind);
        o.text = text.into();
        o
    };
    s.objects.push(object(0, SchKind::Sheet, ""));
    s.objects.push(object(1, SchKind::Component, ""));
    s.objects.push(object(2, SchKind::Designator, "R?"));
    for (id, number, x, turn) in [(3, "1", -100.0, 2), (4, "2", 100.0, 0)] {
        let mut p = object(id, SchKind::Pin, number);
        p.name = number.into();
        p.location = Point::new(mil(x), 0);
        p.pin_length = mil(200.0);
        p.orientation = turn;
        s.objects.push(p);
    }
    s
}

fn add_pin(s: &mut Sheet, number: &str, y: f64) -> SchId {
    let id = SchId(s.objects.len() as u32);
    let mut p = SchObject::new(id, SchKind::Pin);
    p.text = number.into();
    p.name = number.into();
    p.location = Point::new(mil(100.0), mil(y));
    p.pin_length = mil(200.0);
    s.objects.push(p);
    id
}

fn check(s: &Sheet) -> Vec<LibFinding> {
    check_symbol(s, "Resistor", "R0603", &Limits::default())
}

#[test]
fn clean_symbol_reports_nothing() {
    assert_eq!(check(&symbol()), []);
}

#[test]
fn duplicate_pins_of_all_parts_but_not_of_another_drawing() {
    let mut s = symbol();
    let id = add_pin(&mut s, "2", 100.0);
    s.objects[id.0 as usize].owner_part = 2;
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::DuplicatePins]);
    assert_eq!(f[0].text, "2 pins have the number 2");
    assert_eq!(f[0].place, Place::Symbol(vec![SchId(4), id]));

    s.objects[id.0 as usize].owner_display_mode = 1;
    // no duplicate there; that drawing now has pin 2 alone, which is its own finding
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::MissingPins]);
    assert_eq!(f[0].text, "no pin 1 in the alternate drawing 1");
    s.objects[id.0 as usize].owner_display_mode = 0;
    s.objects[id.0 as usize].deleted = true;
    assert_eq!(check(&s), []);
}

#[test]
fn missing_pins_are_listed_only_for_plain_numbers() {
    let mut s = symbol();
    add_pin(&mut s, "4", 100.0);
    add_pin(&mut s, "8", 200.0);
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::MissingPins]);
    assert_eq!(f[0].text, "no pin 3, 5-7");
    // a huge number neither hangs nor overflows
    add_pin(&mut s, "4294967295", 300.0);
    assert_eq!(check(&s)[0].text, "no pin 3, 5-7, 9-4294967294");
    // a ball grid has names like A1: no sequence to look for
    add_pin(&mut s, "A1", 400.0);
    assert_eq!(check(&s), []);
}

#[test]
fn pin_end_off_the_grid() {
    let mut s = symbol();
    let id = add_pin(&mut s, "3", 50.0);
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::PinOffGrid]);
    assert_eq!(
        f[0].text,
        "pin 3 connects at 300, 50 mil, not on the 100 mil grid"
    );
    assert_eq!(f[0].place, Place::Symbol(vec![id]));
    let fine = Limits {
        pin_grid: mil(50.0),
        ..Limits::default()
    };
    assert_eq!(check_symbol(&s, "Resistor", "R0603", &fine), []);
    // the end counts, not the root at the body
    s.objects[id.0 as usize].location = Point::new(mil(130.0), 0);
    s.objects[id.0 as usize].pin_length = mil(170.0);
    assert_eq!(check(&s), []);
    // a length that leaves the drawing range is reported
    s.objects[id.0 as usize].pin_length = tr_model::Coord::MAX;
    assert_eq!(check(&s)[0].text, "pin 3 ends outside the drawing range");
}

#[test]
fn empty_designator_description_footprint_and_pin_number() {
    let mut s = symbol();
    s.objects[2].text = "?".into();
    let id = add_pin(&mut s, " ", 100.0);
    s.objects[id.0 as usize].name = "NC".into();
    let f = check_symbol(&s, " ", "", &Limits::default());
    assert_eq!(
        checks(&f),
        [
            LibCheck::NoDesignator,
            LibCheck::NoDesignator,
            LibCheck::NoDescription,
            LibCheck::NoFootprint
        ]
    );
    assert_eq!(f[0].place, Place::Symbol(vec![SchId(2)]));
    assert_eq!(f[1].text, "pin \"NC\" has no number");
    // a symbol without the record at all
    s.objects[2].deleted = true;
    assert_eq!(check(&s)[0].place, Place::Component);
}

/// Two 1 × 1 mm lands at ±1 mm, a line above them, a body.
fn footprint() -> BoardBuilder {
    let mut b = BoardBuilder::new(2, mm(1.6));
    for (name, x) in [("1", -1.0), ("2", 1.0)] {
        b.add_smd_pad(
            None,
            name,
            Point::new(mm(x), 0),
            Layer::Copper(0),
            PadShape::rect(mm(1.0), mm(1.0)),
            None,
        );
    }
    line(&mut b, TOP, (-1.5, 0.8), (1.5, 0.8));
    b.add_body(
        None,
        Layer::Mechanical(13),
        Side::Top,
        BodyModel::Extruded,
        Point::ORIGIN,
        [0.0; 3],
        0,
    );
    b
}

/// A 0.2 mm wide line.
fn line(b: &mut BoardBuilder, layer: Layer, from: (f64, f64), to: (f64, f64)) {
    let p = |(x, y)| Point::new(mm(x), mm(y));
    b.add_track(layer, p(from), p(to), mm(0.2), None);
}

fn found(b: Board) -> Vec<LibFinding> {
    check_footprint(&b, &Limits::default())
}

#[test]
fn clean_footprint_reports_nothing() {
    assert_eq!(found(footprint().build()), []);
}

#[test]
fn duplicate_pads_but_not_pads_without_a_name() {
    let mut b = footprint();
    let shape = PadShape::round(mm(0.5));
    let at = |y| Point::new(0, mm(y));
    let mut add = |name, y| b.add_smd_pad(None, name, at(y), Layer::Copper(0), shape.clone(), None);
    add("", 2.0);
    add("", 3.0);
    let id = add("2", 4.0);
    let f = found(b.build());
    // the two pads without a name are listed as that, never as duplicates of each other
    let no_name = LibCheck::NoPadName;
    assert_eq!(checks(&f), [LibCheck::DuplicatePads, no_name, no_name]);
    assert_eq!(f[0].text, "2 pads have the name 2");
    let Place::Footprint { objects, .. } = &f[0].place else {
        panic!()
    };
    assert!(objects.contains(&id.into()) && objects.len() == 2);
}

#[test]
fn silkscreen_over_a_pad_on_its_own_side() {
    // the upper edge of the land is at 0.5 mm and the line 0.2 mm wide: 0.61 is clear, 0.59 covers 10 µm
    for (y, over) in [(0.61, false), (0.59, true), (0.0, true)] {
        let mut b = footprint();
        line(&mut b, TOP, (-1.2, y), (-0.8, y));
        let f = found(b.build());
        let expected: &[LibCheck] = if over { &[LibCheck::SilkOverPad] } else { &[] };
        assert_eq!(checks(&f), expected, "{y}");
        if over {
            assert_eq!(f[0].text, "silkscreen over pad 1");
        }
    }
    // the other side has no copper there
    let mut b = footprint();
    line(
        &mut b,
        Layer::Overlay(Side::Bottom),
        (-1.2, 0.0),
        (-0.8, 0.0),
    );
    assert_eq!(found(b.build()), []);
    // a plated pad has copper on both
    let mut b = footprint();
    let hole = Hole::round(mm(1.0), true);
    let shape = PadShape::round(mm(2.0));
    b.add_th_pad(None, "3", Point::new(0, mm(5.0)), shape, hole, None);
    line(
        &mut b,
        Layer::Overlay(Side::Bottom),
        (-0.2, 5.8),
        (0.2, 5.8),
    );
    let f = found(b.build());
    assert_eq!(checks(&f), [LibCheck::SilkOverPad]);
    assert_eq!(f[0].text, "silkscreen over pad 3");
}

#[test]
fn texts_over_a_pad_count_except_the_designator() {
    let mut b = footprint();
    b.add_text(TOP, Point::new(mm(-1.4), mm(-0.3)), mm(0.8), ".Designator");
    assert_eq!(found(b.clone().build()), []);
    b.add_text(TOP, Point::new(mm(-1.4), mm(-0.3)), mm(0.8), "H");
    assert_eq!(checks(&found(b.build())), [LibCheck::SilkOverPad]);
}

#[test]
fn custom_pad_copper_counts_as_the_pad() {
    let mut b = footprint();
    let pad = b.board().pads().iter().next().unwrap().id;
    let square = [(-1.2, -3.0), (-0.8, -3.0), (-0.8, 0.0), (-1.2, 0.0)];
    let square = square.map(|(x, y)| Point::new(mm(x), mm(y)));
    let shape = Shape::new(Contour::from_points(square));
    let id = b.add_region(Layer::Copper(0), shape, RegionKind::Copper, None);
    line(&mut b, TOP, (-1.5, -2.0), (-0.5, -2.0));
    assert_eq!(found(b.clone().build()), []);
    b.region_mut(id).unwrap().pad = Some(pad);
    assert_eq!(checks(&found(b.build())), [LibCheck::SilkOverPad]);
}

/// Moves every object to the right.
fn shift(b: &mut BoardBuilder, dx: tr_model::Coord) {
    let now = b.board().clone();
    let pads = now.pads().iter().map(|p| ObjectId::from(p.id));
    let tracks = now.tracks().iter().map(|t| ObjectId::from(t.id));
    let bodies = now.bodies().iter().map(|x| ObjectId::from(x.id));
    for id in pads.chain(tracks).chain(bodies) {
        assert!(b.translate(id, Point::new(dx, 0)));
    }
}

#[test]
fn origin_outside_the_component() {
    let mut b = BoardBuilder::from_board(footprint().build());
    shift(&mut b, mm(1.6));
    // the leftmost ink is the round end of the line, 1.6 mm left of the old origin: exactly at the edge
    assert_eq!(found(b.clone().build()), []);
    shift(&mut b, mm(0.1));
    let f = found(b.build());
    assert_eq!(checks(&f), [LibCheck::OriginOutside]);
    assert_eq!(
        f[0].text,
        "the origin is outside the component, which spans 0.1, -0.5 to 3.3, 0.9 mm"
    );
}

#[test]
fn no_outline_no_body_and_an_empty_footprint() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    // a text is no outline
    b.add_text(TOP, Point::ORIGIN, mm(1.0), "X");
    let f = found(b.build());
    assert_eq!(checks(&f), [LibCheck::NoOutline, LibCheck::NoBody]);
}

#[test]
fn annular_ring_below_the_limit() {
    for (outer, thin) in [(1.3, false), (1.28, true)] {
        let mut b = footprint();
        // a rule in the file does not decide, the limit of the window does
        let kind = RuleKind::MinAnnularRing { ring: mm(0.01) };
        b.add_rule("Loose", 1, Scope::All, Scope::All, kind);
        let hole = Hole::round(mm(1.0), true);
        let shape = PadShape::round(mm(outer));
        b.add_th_pad(None, "3", Point::new(0, mm(5.0)), shape, hole, None);
        let f = found(b.build());
        if thin {
            assert_eq!(checks(&f), [LibCheck::AnnularRing]);
            assert_eq!(
                f[0].text,
                "pad 3 has 0.14 mm of copper around its hole, less than 0.15 mm"
            );
        } else {
            assert_eq!(f, []);
        }
    }
}

#[test]
fn pins_against_pads() {
    let b = footprint().build();
    let none = BTreeMap::new();
    let mut s = symbol();
    assert_eq!(check_pair(&s, &none, "R0603", &b), []);
    s.objects[4].text = "K".into();
    let f = check_pair(&s, &none, "R0603", &b);
    assert_eq!(
        checks(&f),
        [LibCheck::PinWithoutPad, LibCheck::PadWithoutPin]
    );
    assert_eq!(f[0].text, "pin K has no pad in R0603");
    assert_eq!(f[0].place, Place::Symbol(vec![SchId(4)]));
    assert_eq!(f[1].text, "pad 2 of R0603 has no pin");
    // the pad itself is the place: the second pad of the footprint, at x = 1 mm
    let second = b.pads().iter().nth(1).unwrap().id;
    let at = Point::new(mm(1.0), 0);
    let objects = vec![ObjectId::from(second)];
    assert_eq!(f[1].place, Place::Footprint { objects, at });
    // the pin map of the model joins them
    let map = |to: &[&str]| {
        let to = to.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        BTreeMap::from([("K".to_string(), to)])
    };
    assert_eq!(check_pair(&s, &map(&["2"]), "R0603", &b), []);
    let f = check_pair(&s, &map(&["2", "9"]), "R0603", &b);
    assert_eq!(f[0].text, "pin K (pad 9) has no pad in R0603");
    assert_eq!(f.len(), 1);
}

#[test]
fn csv_quotes_what_needs_it() {
    let mut s = symbol();
    let id = add_pin(&mut s, "", 100.0);
    s.objects[id.0 as usize].name = "A,B".into();
    let rows: Vec<_> = check(&s)
        .into_iter()
        .map(|f| ("RES".to_string(), f))
        .collect();
    assert_eq!(
        csv(&rows),
        "Component,Check,Finding\r\nRES,Empty designator,\"pin \"\"A,B\"\" has no number\"\r\n"
    );
}

/// Footprints read from a library file: the chip footprints of the sample library are complete.
#[test]
fn sample_footprints_report_nothing() {
    let dir = std::env::temp_dir().join(format!("tr-libcheck-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Body.PcbLib");
    tr_io_refeda::sample::write_sample_body_pcblib(&path).unwrap();
    for f in tr_io_refeda::pcblib::read_pcblib(&path).unwrap() {
        assert_eq!(found(f.board.clone()), [], "{}", f.name);
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_gap_in_an_alternate_drawing_is_not_filled_by_the_normal_one() {
    // the normal drawing has 1 and 2, the alternate one 1 and 3: only the alternate one misses pin 2
    let mut s = symbol();
    for number in ["1", "3"] {
        let id = add_pin(&mut s, number, 100.0);
        s.objects[id.0 as usize].owner_display_mode = 1;
    }
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::MissingPins]);
    assert_eq!(f[0].text, "no pin 2 in the alternate drawing 1");
    // names that are no numbers in the alternate drawing leave the gap of the normal one in the list
    let mut s = symbol();
    add_pin(&mut s, "4", 100.0);
    let id = add_pin(&mut s, "A1", 200.0);
    s.objects[id.0 as usize].owner_display_mode = 1;
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::MissingPins]);
    assert_eq!(f[0].text, "no pin 3");
    // complete drawings, each alone: nothing
    let mut s = symbol();
    for number in ["1", "2"] {
        let id = add_pin(&mut s, number, 100.0);
        s.objects[id.0 as usize].owner_display_mode = 1;
    }
    assert_eq!(check(&s), []);
}

#[test]
fn a_pin_with_a_number_and_no_name_is_listed() {
    let mut s = symbol();
    s.objects[3].name = " ".into();
    let f = check(&s);
    assert_eq!(checks(&f), [LibCheck::NoPinName]);
    assert_eq!(f[0].text, "pin 1 has no name");
    assert_eq!(f[0].place, Place::Symbol(vec![SchId(3)]));
    // without a number it is the pin without a number, once
    s.objects[3].text.clear();
    let f = check(&s);
    assert!(!checks(&f).contains(&LibCheck::NoPinName), "{f:?}");
    assert!(checks(&f).contains(&LibCheck::NoDesignator), "{f:?}");
}

#[test]
fn a_pad_with_copper_and_no_name_is_listed_but_not_a_mounting_hole() {
    let mut b = footprint();
    let shape = PadShape::round(mm(2.0));
    let smd = b.add_smd_pad(
        None,
        "",
        Point::new(0, mm(3.0)),
        Layer::Copper(0),
        shape.clone(),
        None,
    );
    // a hole without plating needs no name; a plated one does
    let bare = Hole::round(mm(1.0), false);
    b.add_th_pad(None, "", Point::new(0, mm(6.0)), shape.clone(), bare, None);
    let plated = Hole::round(mm(1.0), true);
    let th = b.add_th_pad(None, " ", Point::new(0, mm(-4.5)), shape, plated, None);
    let f = found(b.build());
    assert_eq!(checks(&f), [LibCheck::NoPadName, LibCheck::NoPadName]);
    assert_eq!(f[0].text, "the pad at 0, 3 mm has no name");
    assert_eq!(f[1].text, "the pad at 0, -4.5 mm has no name");
    let place = |id: tr_model::PadId, y| Place::Footprint {
        objects: vec![id.into()],
        at: Point::new(0, mm(y)),
    };
    assert_eq!(f[0].place, place(smd, 3.0));
    assert_eq!(f[1].place, place(th, -4.5));
}

#[test]
fn a_plated_hole_with_copper_on_no_layer_is_listed() {
    // no copper at all cannot be 0.15 mm of it; with the limit at zero it is still no pad to solder
    for ring in [mm(0.15), 0] {
        let mut b = footprint();
        let hole = Hole::round(mm(1.0), true);
        let at = Point::new(0, mm(5.0));
        let id = b.add_th_pad(None, "3", at, PadShape::round(0), hole, None);
        let limits = Limits {
            ring,
            ..Limits::default()
        };
        let f = check_footprint(&b.build(), &limits);
        assert_eq!(checks(&f), [LibCheck::AnnularRing]);
        assert_eq!(f[0].text, "pad 3 has a plated hole and no copper around it");
        let objects = vec![id.into()];
        assert_eq!(f[0].place, Place::Footprint { objects, at });
    }
    // the same hole without plating is a mounting hole: nothing (it has a name here)
    let mut b = footprint();
    let hole = Hole::round(mm(1.0), false);
    b.add_th_pad(
        None,
        "3",
        Point::new(0, mm(5.0)),
        PadShape::round(0),
        hole,
        None,
    );
    assert_eq!(found(b.build()), []);
}
