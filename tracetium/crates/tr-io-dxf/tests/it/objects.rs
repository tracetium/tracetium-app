//! What each kind of object becomes; expected values written out by hand.
use super::*;
use tr_io_dxf::{plan_with, DxfError, Limits};

const L: Layer = Layer::Mechanical(1);

#[test]
fn lines_circles_and_arcs_keep_their_places() {
    let p = on(
        L,
        &[
            "0 LINE|8 A|10 1|20 2|11 3.5|21 -4",
            "0 CIRCLE|8 A|10 10|20 20|40 2.5",
            "0 ARC|8 A|10 5|20 5|40 1|50 30|51 120",
        ],
    );
    assert!(is_at(p.tracks[0].start, 1.0, 2.0) && is_at(p.tracks[0].end, 3.5, -4.0));
    assert_eq!(
        p.tracks[0].width,
        mm(0.2),
        "the width for lines without one"
    );
    assert!(is_at(p.arcs[0].center, 10.0, 20.0));
    assert!((p.arcs[0].radius - mm(2.5)).abs() <= 254);
    assert_eq!((p.arcs[0].start, p.arcs[0].end), (0.0, 360.0));
    assert_eq!((p.arcs[1].start, p.arcs[1].end), (30.0, 120.0));
    assert_eq!(p.objects(), 3);
    assert!(p.left_out.is_empty());
}

#[test]
fn a_polyline_keeps_its_arcs_and_widths() {
    // light form: (0,0) → (2,0) straight, → (2,2) half circle to the right (centre 2 / 1), back to the start
    let light = "0 LWPOLYLINE|8 A|90 3|70 1|43 0.5|10 0|20 0|10 2|20 0|42 1|10 2|20 2";
    let old = "0 POLYLINE|8 A|66 1|70 1|40 0.5|41 0.5";
    let v = [
        "0 VERTEX|8 A|10 0|20 0",
        "0 VERTEX|8 A|10 2|20 0|42 1",
        "0 VERTEX|8 A|10 2|20 2",
    ];
    let end = "0 SEQEND|8 A";
    for entities in [vec![light], vec![old, v[0], v[1], v[2], end]] {
        let p = on(L, &entities);
        assert_eq!((p.tracks.len(), p.arcs.len()), (2, 1));
        assert!(is_at(p.tracks[1].start, 2.0, 2.0) && is_at(p.tracks[1].end, 0.0, 0.0));
        let a = p.arcs[0];
        assert!(is_at(a.center, 2.0, 1.0));
        // counter-clockwise from the lower to the upper corner: over the right side
        assert!((a.start - 270.0).abs() < 1e-6 && (a.end - 90.0).abs() < 1e-6);
        assert!((a.width - mm(0.5)).abs() <= 254 && (p.tracks[0].width - mm(0.5)).abs() <= 254);
    }
    // clockwise: the same circle over the left side
    let p = on(L, &["0 LWPOLYLINE|8 A|70 0|10 2|20 0|42 -1|10 2|20 2"]);
    assert!((p.arcs[0].start - 90.0).abs() < 1e-6 && (p.arcs[0].end - 270.0).abs() < 1e-6);
}

#[test]
fn an_object_drawn_from_below_is_mirrored() {
    let below = "210 0|220 0|230 -1";
    let p = on(
        L,
        &[
            &format!("0 ARC|8 A|10 5|20 5|40 1|50 0|51 90|{below}"),
            &format!("0 LWPOLYLINE|8 A|70 0|10 1|20 0|42 1|10 1|20 2|{below}"),
            &format!("0 TEXT|8 A|10 3|20 4|40 1|50 30|1 x|{below}"),
        ],
    );
    assert!(is_at(p.arcs[0].center, -5.0, 5.0));
    assert_eq!((p.arcs[0].start, p.arcs[0].end), (90.0, 180.0));
    // the half circle went over the right of x = 1, now over the left of x = -1
    assert!(is_at(p.arcs[1].center, -1.0, 1.0));
    assert!((p.arcs[1].start - 90.0).abs() < 1e-6 && (p.arcs[1].end - 270.0).abs() < 1e-6);
    let t = &p.texts[0];
    assert!(is_at(t.at, -3.0, 4.0) && t.mirrored && t.rotation == 330.0);
}

#[test]
fn texts_keep_anchor_height_turn_and_mirror() {
    let p = on(
        L,
        &[
            "0 TEXT|8 A|10 1|20 2|40 1.5|50 90|1 R1 %%c3",
            "0 TEXT|8 A|10 1|20 2|40 1|71 2|1 back",
            "0 TEXT|8 A|10 1|20 2|40 1|71 4|1 down",
        ],
    );
    assert_eq!(p.texts[0].text, "R1 Ø3");
    assert!(is_at(p.texts[0].at, 1.0, 2.0) && p.texts[0].rotation == 90.0);
    assert!((p.texts[0].height - mm(1.5)).abs() <= 254);
    assert!(p.texts[1].mirrored && p.texts[1].rotation == 0.0);
    // upside down = turned by 180 degrees and mirrored
    assert!(p.texts[2].mirrored && p.texts[2].rotation == 180.0);
}

#[test]
fn a_paragraph_becomes_one_text_per_line_from_its_anchor() {
    // centre of the upper edge at 10 / 10, height 1, lines 5/3 apart
    let p = on(
        L,
        &["0 MTEXT|8 A|10 10|20 10|40 1|71 2|1 {\\fArial;abcd}\\Pab"],
    );
    let got: Vec<&str> = p.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(got, ["abcd", "ab"]);
    assert!(is_at(p.texts[0].at, 9.0, 9.0), "{:?}", p.texts[0].at);
    assert!(is_at(p.texts[1].at, 9.5, 9.0 - 5.0 / 3.0));
    // lower right corner, turned by 90 degrees: the lines run up and stand left of the anchor
    let p = on(L, &["0 MTEXT|8 A|10 0|20 0|40 1|71 9|50 90|1 ab"]);
    assert!(is_at(p.texts[0].at, 0.0, -1.0) && p.texts[0].rotation == 90.0);
}

#[test]
fn unit_scale_and_place_apply_to_everything() {
    let d = read(
        dxf(
            "9 $INSUNITS|70 1",
            &[
                "0 LINE|8 A|10 1|20 1|11 2|21 1",
                "0 CIRCLE|8 A|10 3|20 3|40 1",
            ],
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!((d.unit, d.unit_named), (Some(Unit::Inch), true));
    let mut o = options(&d, Target::Layer(L));
    o.scale = 0.5;
    o.at = Point::mm(100.0, 50.0);
    let p = plan(&d, &o, &measure);
    assert!(is_at(p.tracks[0].start, 112.7, 62.7) && is_at(p.tracks[0].end, 125.4, 62.7));
    assert!((p.arcs[0].radius - mm(12.7)).abs() <= 254);
    // the lower left corner is 1 / 1 (the line), the circle starts at 2 / 2
    o.place = Place::LowerLeft;
    let p = plan(&d, &o, &measure);
    assert!(is_at(p.tracks[0].start, 100.0, 50.0));
    assert!(near(p.bounds.min, o.at));
    // only what is imported counts
    let d = drawing(&[
        "0 POINT|8 A|10 0|20 0",
        "0 LINE|8 A|10 5|20 5|11 6|21 6",
        "0 LINE|8 B|10 -9|20 0|11 0|21 0",
    ]);
    let mut o = options(&d, Target::Layer(L));
    o.targets[1] = Target::None;
    o.place = Place::LowerLeft;
    let p = plan(&d, &o, &measure);
    assert!(is_at(p.tracks[0].start, 0.0, 0.0));
    assert_eq!(p.tracks.len(), 1);
}

#[test]
fn a_drawing_without_a_unit_gives_a_guess() {
    let unit = |h: &str| {
        let d = read(dxf(h, &[]).as_bytes()).unwrap();
        (d.unit, d.unit_named)
    };
    assert_eq!(unit(""), (None, false));
    assert_eq!(
        unit("9 $INSUNITS|70 0|9 $MEASUREMENT|70 0"),
        (Some(Unit::Inch), false)
    );
    assert_eq!(unit("9 $MEASUREMENT|70 1"), (Some(Unit::Millimetre), false));
    assert_eq!(unit("9 $INSUNITS|70 6"), (Some(Unit::Metre), true));
}

#[test]
fn what_is_not_read_is_counted() {
    let d = drawing(&[
        "0 INSERT|8 A|2 B|10 0|20 0",
        "0 SPLINE|8 A",
        "0 SPLINE|8 A",
        "0 POLYLINE|8 A|70 64",
        "0 VERTEX|8 A|10 0|20 0|30 0",
        "0 SEQEND",
        "0 LINE|8 A|10 0|20 0|11 1|21 1|67 1",
        "0 LINE|8 A|10 0|20 0|11 1|21 1|60 1",
        "0 LINE|8 A|10 0|20 0|11 1",
        "0 CIRCLE|8 A|10 0|20 0|40 1|210 1|220 0|230 0",
        "0 TEXT|8 A|10 0|20 0|40 1|1  ",
        "0 NEW<THING>|8 A",
    ]);
    let got: Vec<(&str, usize)> = d.left_out.iter().map(|(k, n)| (k.as_str(), *n)).collect();
    assert_eq!(
        got,
        [
            ("3D objects", 1),
            ("NEWTHING objects", 1),
            ("blocks", 1),
            ("damaged objects", 1),
            ("empty texts", 1),
            ("invisible objects", 1),
            ("objects in a tilted plane", 1),
            ("objects in paper space", 1),
            ("splines", 2),
        ]
    );
    assert!(d.entities.is_empty() && d.layers.is_empty());
}

#[test]
fn what_no_board_can_hold_is_counted_and_not_placed() {
    let p = on(
        L,
        &[
            "0 LINE|8 A|10 0|20 0|11 6000|21 0",
            "0 CIRCLE|8 A|10 5000|20 0|40 1000",
            "0 CIRCLE|8 A|10 0|20 0|40 0.0000001",
            // 1 m chord, 2.5 mm high: a radius of 50 m
            "0 LWPOLYLINE|8 A|70 0|10 0|20 0|42 0.005|10 1000|20 0",
            // 1 mm chord, 0.05 µm high: a line
            "0 LWPOLYLINE|8 A|70 0|10 0|20 0|42 0.0001|10 1|20 0",
        ],
    );
    let got: Vec<(&str, usize)> = p.left_out.iter().map(|(k, n)| (*k, *n)).collect();
    assert_eq!(
        got,
        [
            ("objects beyond the largest size of a board", 2),
            ("objects smaller than the grid of the file", 1),
            ("objects with an arc too large for a board file", 1),
        ]
    );
    assert_eq!((p.tracks.len(), p.arcs.len()), (1, 0));
}

#[test]
fn too_many_objects_stop_the_plan() {
    let d = drawing(&["0 LINE|8 A|10 0|20 0|11 1|21 1"; 20]);
    let o = options(&d, Target::Layer(L));
    let limits = Limits {
        objects: 19,
        ..Default::default()
    };
    assert!(plan_with(&d, &o, &measure, limits).too_many);
    assert!(!plan(&d, &o, &measure).too_many);
}

#[test]
fn other_files_are_refused_with_the_reason() {
    assert_eq!(read(b"AutoCAD Binary DXF\r\n\x1a\0"), Err(DxfError::Binary));
    assert_eq!(read(b"AC1032\0\0"), Err(DxfError::Dwg));
    assert!(matches!(read(b""), Err(DxfError::NotDxf(_))));
    assert!(matches!(
        read(b"%PDF-1.7\n1 0 obj\n"),
        Err(DxfError::NotDxf(_))
    ));
    assert!(matches!(read(b"  0\nEOF\n"), Err(DxfError::NotDxf(_))));
}

#[test]
fn a_layer_that_is_off_or_frozen_is_marked() {
    let layers = "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nA\n70\n0\n62\n-7\n\
                  0\nLAYER\n2\nB\n70\n1\n62\n7\n0\nLAYER\n2\nC\n70\n0\n62\n7\n0\nENDTAB\n0\nENDSEC\n";
    let lines: Vec<String> = ["A", "B", "C"]
        .iter()
        .map(|l| format!("0 LINE|8 {l}|10 0|20 0|11 1|21 1"))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let d = read((layers.to_string() + &dxf("", &lines)).as_bytes()).unwrap();
    let got: Vec<(&str, bool, usize)> = d
        .layers
        .iter()
        .map(|l| (l.name.as_str(), l.hidden, l.lines))
        .collect();
    assert_eq!(got, [("A", true, 1), ("B", true, 1), ("C", false, 1)]);
}

#[test]
fn a_3d_polyline_is_read_on_the_sheet_and_says_so() {
    // review PR 209 r1-1: the corners of a 3D polyline carry their own Z
    let d = drawing(&[
        "0 POLYLINE|8 A|70 8|30 0",
        "0 VERTEX|8 A|70 32|10 1|20 2|30 100",
        "0 VERTEX|8 A|70 32|10 3|20 4|30 200",
        "0 SEQEND",
    ]);
    assert_eq!(d.entities.len(), 1, "{:?}", d.left_out);
    assert!(
        d.notes
            .iter()
            .any(|n| n.starts_with("1 object lies above or below the sheet")),
        "{:?}",
        d.notes
    );
    // a flat one says nothing, one whose corner Z is no number is damaged
    let flat = drawing(&[
        "0 POLYLINE|8 A|70 8",
        "0 VERTEX|8 A|70 32|10 1|20 2|30 0",
        "0 VERTEX|8 A|70 32|10 3|20 4|30 0",
        "0 SEQEND",
    ]);
    assert!(
        flat.notes.is_empty() && flat.entities.len() == 1,
        "{:?}",
        flat.notes
    );
    let bad = drawing(&[
        "0 POLYLINE|8 A|70 8",
        "0 VERTEX|8 A|70 32|10 1|20 2|30 x",
        "0 VERTEX|8 A|70 32|10 3|20 4|30 0",
        "0 SEQEND",
    ]);
    assert!(bad.entities.is_empty(), "{:?}", bad.notes);
    assert_eq!(bad.left_out.get("damaged objects"), Some(&1));
}

#[test]
fn an_aligned_text_is_placed_from_its_second_point() {
    // review PR 209 r1-2: the first point is the writer's own measure, the second one is what the text is aligned to
    let d = drawing(&["0 TEXT|8 A|10 3|20 5|11 10|21 5|40 2|72 1|73 0|1 abcd"]);
    let p = plan(&d, &options(&d, Target::Layer(L)), &measure);
    // 4 letters of half the height = 4 mm, centred on 10 / 5
    assert!(is_at(p.texts[0].at, 8.0, 5.0), "{:?}", p.texts[0].at);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
    // right on the base line
    let p = on(L, &["0 TEXT|8 A|10 3|20 5|11 10|21 5|40 2|72 2|1 abcd"]);
    assert!(is_at(p.texts[0].at, 6.0, 5.0), "{:?}", p.texts[0].at);
    // fitted between two points: from the first one, and said
    let d = drawing(&["0 TEXT|8 A|10 3|20 5|11 10|21 5|40 2|72 5|1 abcd"]);
    let p = plan(&d, &options(&d, Target::Layer(L)), &measure);
    assert!(is_at(p.texts[0].at, 3.0, 5.0), "{:?}", p.texts[0].at);
    assert!(
        d.notes
            .iter()
            .any(|n| n.starts_with("1 text is fitted between two points")),
        "{:?}",
        d.notes
    );
}
