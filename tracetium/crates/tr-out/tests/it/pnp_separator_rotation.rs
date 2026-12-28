//! Pick-and-place: coordinates use the chosen decimal separator (and only that one), whole-turn rotations are
//! printed as 0 – 360°, 720°, −360°, in the plain file also one that rounds up to 360° – and other rotations land in [0, 360).

use tr_model::{mm, Board, Layer, PadShape, Point, Rect, Side};
use tr_out::assembly::{pick_and_place_csv, PlacePoint, PnpOptions, Variant};
use tr_out::pnp_report::{pick_and_place_report_csv, PnpHeader, PnpReportFormat};

/// (designator, rotation in degrees, expected report rotation, expected plain-CSV rotation)
const PARTS: &[(&str, f64, &str, &str)] = &[
    ("R1", 0.0, "0", "0.000"),
    ("R2", 360.0, "0", "0.000"),
    ("R3", 720.0, "0", "0.000"),
    ("R4", -360.0, "0", "0.000"),
    // the report keeps the decimals (measured), the plain file has three
    ("R5", 359.9996, "359.9996", "0.000"),
    ("R6", -90.0, "270", "270.000"),
    ("R7", 450.0, "90", "90.000"),
];

fn board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(60.0, 20.0)));
    for (i, &(des, rot, _, _)) in PARTS.iter().enumerate() {
        let at = Point::mm(5.25 + 7.0 * i as f64, 10.5);
        let c = b.add_component(des, "R0603", at, rot, Side::Top);
        b.add_smd_pad(
            Some(c),
            "1",
            at,
            Layer::Copper(0),
            PadShape::rect(mm(0.8), mm(0.9)),
            None,
        );
    }
    b.build()
}

/// RFC 4180 fields of one line.
fn fields(l: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (Vec::new(), String::new(), false);
    let mut it = l.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if q && it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn report(separator: &str) -> Vec<Vec<String>> {
    let f = PnpReportFormat {
        separator: separator.into(),
        show_units: false,
        ..Default::default()
    };
    let bytes = pick_and_place_report_csv(&board(), &Variant::default(), &f, &PnpHeader::default());
    let text = String::from_utf8(bytes).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let head = lines
        .iter()
        .position(|l| l.starts_with("\"Designator\""))
        .expect("column line");
    lines[head + 1..]
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| fields(l))
        .collect()
}

#[test]
fn report_coordinates_use_the_chosen_decimal_separator() {
    for (sep, other) in [(",", '.'), (".", ',')] {
        let rows = report(sep);
        assert_eq!(rows.len(), PARTS.len());
        for (i, r) in rows.iter().enumerate() {
            // Designator, Center-X, Center-Y, Layer, Rotation
            let x = format!("{}{sep}2500", 5 + 7 * i);
            assert_eq!(r[1], x, "{}: Center-X with separator {sep:?}", r[0]);
            assert_eq!(r[2], format!("10{sep}5000"), "{}: Center-Y", r[0]);
            for v in &r[1..3] {
                assert!(!v.contains(other), "{}: {v} contains {other:?}", r[0]);
            }
        }
    }
}

#[test]
fn whole_turn_rotations_are_printed_as_zero() {
    let rows = report(".");
    for (r, &(des, _, want, _)) in rows.iter().zip(PARTS) {
        assert_eq!(r[0], des);
        assert_eq!(r[4], want, "{des}: report rotation");
    }
    let csv = String::from_utf8(pick_and_place_csv(
        &board(),
        &Variant::default(),
        &PnpOptions::default(),
    ))
    .unwrap();
    let rows: Vec<Vec<String>> = csv.lines().skip(1).map(fields).collect();
    assert_eq!(rows.len(), PARTS.len());
    for r in &rows {
        let (_, _, _, want) = PARTS.iter().find(|p| p.0 == r[0]).unwrap();
        assert_eq!(r[6], *want, "{}: pick-and-place rotation", r[0]);
    }
}

#[test]
fn the_report_names_the_centre_of_the_pad_centres_like_the_command() {
    // a small land at x = 10 mm and a wide one at x = 14 mm: the middle of the centres is 12 mm, that of the
    // outlines 12.5 mm
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(60.0, 20.0)));
    let j = b.add_component("J1", "CONN", Point::mm(10.0, 5.0), 0.0, Side::Top);
    for (pin, x, width) in [("1", 10.0, 1.0), ("2", 14.0, 3.0)] {
        let land = PadShape::rect(mm(width), mm(1.0));
        b.add_smd_pad(
            Some(j),
            pin,
            Point::mm(x, 5.0),
            Layer::Copper(0),
            land,
            None,
        );
    }
    let board = b.build();
    let format = PnpReportFormat {
        show_units: false,
        ..Default::default()
    };
    let header = PnpHeader::default();
    let report = pick_and_place_report_csv(&board, &Variant::default(), &format, &header);
    let report = String::from_utf8(report).unwrap();
    assert!(report.contains("\"J1\",\"12.0000\",\"5.0000\""), "{report}");
    let command = PnpOptions {
        point: PlacePoint::PadCentres,
        ..Default::default()
    };
    let command = pick_and_place_csv(&board, &Variant::default(), &command);
    let command = String::from_utf8(command).unwrap();
    assert!(command.contains(",12.0000,5.0000,"), "{command}");
}
