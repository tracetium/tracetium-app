//! Positions and sizes at the ends of their range: a number up to 1 km is read without an overflow in every reader, a
//! larger one refuses the file with a sentence that names the line and the object.

use std::path::{Path, PathBuf};
use tr_io_kicad::range::MAX_COORD;
use tr_io_kicad::{blank, libfile, pcb_lib, pcb_read, rules, sch_place, sch_read, symbols};
use tr_model::units::mm;
use tr_model::Point;

const LARGEST: &str = "1000000";
const SMALLEST: &str = "-1000000";
/// The first is just beyond the range, the second the end of the 64-bit range of the model.
const BEYOND: [&str; 4] = [
    "1000000.00000001",
    "92233720368.54775807",
    "-1e300",
    "1e999",
];

/// Every object kind the board reader calculates with, on the outline layer too.
const SHAPES: &str = r#"(kicad_pcb (version 20221018) (general (thickness 1.6)) (paper "User" 300 200)
  (layers (0 "F.Cu" signal) (1 "In1.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0.05))
  (net 0 "") (net 1 "A")
  (gr_circle (center 10 10) (end 14 13) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (gr_circle (center 10 10) (end 11 12) (stroke (width 0.1) (type solid)) (fill solid) (layer "Edge.Cuts"))
  (gr_arc (start 1 1) (mid 2 3) (end 5 4) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 5 4) (end 1 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_rect (start 1 1) (end 5 4) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (gr_curve (pts (xy 1 1) (xy 2 3) (xy 4 3) (xy 5 1)) (stroke (width 0.1) (type solid)) (layer "F.SilkS"))
  (gr_poly (pts (xy 1 1) (xy 2 3) (xy 4 3)) (stroke (width 0.1) (type solid)) (fill solid) (layer "F.SilkS"))
  (gr_text "a long text" (at 5 6 30) (layer "F.SilkS") (effects (font (size 1 1.2) (thickness 0.15)) (justify right)))
  (footprint "syn:X" (layer "F.Cu") (at 20 30 33)
    (fp_text reference "J7" (at 0 -2 33) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
    (fp_arc (start 1 1) (end 2 3) (angle 77) (stroke (width 0.1) (type solid)) (layer "F.SilkS"))
    (fp_circle (center 1 1) (end 2 3) (stroke (width 0.1) (type solid)) (fill none) (layer "F.SilkS"))
    (pad "1" thru_hole oval (at 1 2 33) (size 2 3) (drill oval 1 1.5 (offset 0.1 0.2)) (layers "*.Cu" "*.Mask")
      (net 1 "A") (solder_mask_margin 0.1) (solder_paste_margin 0.1) (clearance 0.2)))
  (segment (start 1 2) (end 3 4) (width 0.2) (layer "F.Cu") (net 1))
  (arc (start 1 2) (mid 2 3) (end 5 4) (width 0.2) (layer "F.Cu") (net 1))
  (via (at 5 5) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
  (zone (net 1) (net_name "A") (layer "F.Cu") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 1 1) (xy 9 1) (xy 9 9)))
    (filled_polygon (layer "F.Cu") (pts (xy 1 1) (xy 9 1) (xy 9 9))))
)
"#;

/// Every object kind the sheet reader calculates with.
const SHEET: &str = r#"(kicad_sch (version 20230121) (uuid 10000000-0000-4000-8000-000000000001) (paper "User" 300 200)
  (lib_symbols (symbol "s:U"
    (property "Reference" "U" (at 1 2 0)) (property "Value" "U" (at 1 2 0))
    (symbol "U_1_1"
      (rectangle (start 1 2) (end 3 4) (stroke (width 0.2)) (fill (type none)))
      (polyline (pts (xy 1 2) (xy 3 4)) (stroke (width 0.2)) (fill (type none)))
      (circle (center 1 2) (radius 3) (stroke (width 0.2)) (fill (type none)))
      (arc (start 1 2) (mid 3 3) (end 5 2) (stroke (width 0.2)) (fill (type none)))
      (text "t" (at 1 2 0) (effects (font (size 1 1))))
      (pin power_in line (at 5 6 180) (length 2) hide (name "V") (number "1")))))
  (symbol (lib_id "s:U") (at 50 60 90) (mirror x) (unit 1) (uuid 10000000-0000-4000-8000-000000000002)
    (property "Reference" "U9" (at 51 61 0)) (property "Value" "U" (at 52 62 0)))
  (sheet (at 100 50) (size 20 30) (uuid 10000000-0000-4000-8000-000000000003)
    (property "Sheetname" "S" (at 100 49 0)) (property "Sheetfile" "s.kicad_sch" (at 100 81 0))
    (pin "P" input (at 100 60 180)) (pin "Q" input (at 107 61 0)))
  (wire (pts (xy 1 2) (xy 3 4)) (uuid 10000000-0000-4000-8000-000000000004))
  (bus_entry (at 5 6) (size 2.54 2.54) (uuid 10000000-0000-4000-8000-000000000005))
  (label "L" (at 7 8 0) (uuid 10000000-0000-4000-8000-000000000006))
  (text "note" (at 9 9 0) (uuid 10000000-0000-4000-8000-000000000007))
)
"#;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn fixture(path: &str) -> String {
    std::fs::read_to_string(fixtures().join(path)).unwrap()
}

/// Byte ranges of the numbers of `text`, without those inside quoted strings.
fn numbers(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let (mut quoted, mut start) = (false, 0);
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if quoted || c == '"' || c.is_whitespace() || matches!(c, '(' | ')') {
            if !quoted && text[start..i].parse::<f64>().is_ok() {
                out.push(start..i);
            }
            start = i + c.len_utf8();
        }
    }
    out
}

/// `text` with one number replaced, for every number after the format version; then with all of them replaced.
fn each_number(text: &str, new: &str, mut check: impl FnMut(&str)) {
    let all = numbers(text);
    let version = text
        .find("(version ")
        .map_or(0, |i| i + "(version 20221018".len());
    let mut every = String::new();
    let mut copied = 0;
    let mut count = 0;
    for r in all.into_iter().filter(|r| r.start > version) {
        check(&format!("{}{new}{}", &text[..r.start], &text[r.end..]));
        every.push_str(&text[copied..r.start]);
        every.push_str(new);
        copied = r.end;
        count += 1;
    }
    assert!(count > 10, "only {count} numbers");
    every.push_str(&text[copied..]);
    check(&every);
}

fn sheets() -> Vec<String> {
    let mut v = vec![SHEET.to_string()];
    v.extend(["demo7/demo.kicad_sch", "demo10/load.kicad_sch"].map(fixture));
    v
}

/// The readers take a number in quotes as a number, so it has the same range.
#[test]
fn a_number_in_quotes_beyond_the_range_refuses_the_file_too() {
    for (from, to, said) in [
        (
            "(via (at 5 5)",
            "(via (at \"92233720368\" 5)",
            "at of via holds 92233720368 mm",
        ),
        (
            "(size 0.8)",
            "(size \"1e300\")",
            "size of via holds 1e300 mm",
        ),
    ] {
        assert_eq!(SHAPES.matches(from).count(), 1, "{from}");
        let text = SHAPES.replace(from, to);
        let why = pcb_read::read_pcb_bytes("b", text.into_bytes()).unwrap_err();
        assert!(why.to_string().contains(said), "{why}");
        let inside = SHAPES.replace(
            from,
            &to.replace("92233720368", "5").replace("1e300", "0.8"),
        );
        let f = pcb_read::read_pcb_bytes("b", inside.into_bytes()).unwrap();
        assert_eq!(f.board.vias().iter().count(), 1);
    }
}

#[test]
fn boards_with_the_largest_and_smallest_numbers_are_read() {
    for text in [SHAPES.to_string(), fixture("board7/board.kicad_pcb")] {
        for new in [LARGEST, SMALLEST] {
            each_number(&text, new, |t| {
                let f = pcb_read::read_pcb_bytes("b", t.as_bytes().to_vec()).unwrap();
                assert_eq!(f.doc.write(), t);
            });
        }
    }
}

#[test]
fn sheets_with_the_largest_and_smallest_numbers_are_read_and_take_a_new_sheet_or_say_why_not() {
    let mut refused = 0;
    for text in sheets() {
        for new in [LARGEST, SMALLEST] {
            each_number(&text, new, |t| {
                let f = sch_read::read_sch_bytes("s", t.as_bytes().to_vec()).unwrap();
                match blank::with_sheet_symbol(&f, "p", "New", "new.kicad_sch") {
                    // what is written can be read again
                    Ok(added) => {
                        sch_read::read_sch_bytes("s", added.text.into_bytes()).unwrap();
                    }
                    Err(why) => {
                        assert!(why.contains("no room"), "{why}");
                        refused += 1;
                    }
                }
            });
        }
    }
    assert!(refused > 0);
}

#[test]
fn libraries_with_the_largest_and_smallest_numbers_are_read() {
    let board =
        pcb_read::read_pcb_bytes("b", fixture("board10/board.kicad_pcb").into_bytes()).unwrap();
    for new in [LARGEST, SMALLEST] {
        for name in ["C_0603_v7", "SOIC-8_v9", "Conn_THT_v10"] {
            each_number(&fixture(&format!("libfp/{name}.kicad_mod")), new, |t| {
                libfile::read_footprint_text(t).unwrap();
                pcb_lib::footprint(&board, t, "syn").unwrap();
            });
        }
        each_number(&fixture("place7/parts.kicad_sym"), new, |t| {
            symbols::read_symbol_lib_text(t).unwrap();
            sch_place::Library::read("parts", t.as_bytes().to_vec()).unwrap();
        });
    }
}

#[test]
fn a_number_beyond_the_range_refuses_the_file_and_names_line_and_object() {
    let board = |t: &str| {
        pcb_read::read_pcb_bytes("b", t.as_bytes().to_vec())
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let sheet = |t: &str| {
        sch_read::read_sch_bytes("s", t.as_bytes().to_vec())
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    type Read<'a> = &'a dyn Fn(&str) -> Result<(), String>;
    let cases: [(&str, &str, Read, &str); 9] = [
        (SHAPES, "(via (at 5 5", &board, "at of via holds # mm"),
        (
            SHAPES,
            "(pad \"1\" thru_hole oval (at 1 2",
            &board,
            "at of footprint \"J7\" holds # mm",
        ),
        (SHAPES, "(end 3 4", &board, "end of segment holds # mm"),
        (SHAPES, "(xy 9 9", &board, "xy of zone holds # mm"),
        (
            SHAPES,
            "(thickness 1.6",
            &board,
            "thickness of general holds # mm",
        ),
        (SHEET, "(at 50 60", &sheet, "at of symbol \"U9\" holds # mm"),
        (
            SHEET,
            "(length 2",
            &sheet,
            "length of symbol \"s:U\" holds # mm",
        ),
        (SHEET, "(size 20 30", &sheet, "size of sheet holds # mm"),
        (SHEET, "(at 7 8", &sheet, "at of label \"L\" holds # mm"),
    ];
    for (text, place, read, want) in cases {
        let end = text.find(place).unwrap() + place.len();
        let start = text[..end].rfind(' ').unwrap() + 1;
        for number in BEYOND {
            let e = read(&format!("{}{number}{}", &text[..start], &text[end..])).unwrap_err();
            let line = text[..start].matches('\n').count() + 1;
            let want = format!("line {line}: {}", want.replace('#', number));
            assert!(
                e.starts_with("the file is damaged") && e.contains(&want),
                "{e}\n{want}"
            );
        }
    }
}

#[test]
fn a_library_beyond_the_range_is_refused_with_the_part_named() {
    let far = |path: &str, from: &str| {
        let t = fixture(path);
        assert!(t.contains(from), "{path}: {from}");
        t.replacen(from, "(at 92233720368 ", 1)
    };
    let symbol = far("place7/parts.kicad_sym", "(at 0 ");
    let e = symbols::read_symbol_lib_text(&symbol)
        .unwrap_err()
        .to_string();
    assert!(e.contains("line ") && e.contains("at of symbol \""), "{e}");
    let e = sch_place::Library::read("parts", symbol.into_bytes())
        .err()
        .unwrap();
    assert!(e.contains("at of symbol \""), "{e}");
    let footprint = far("libfp/SOIC-8_v9.kicad_mod", "(at -2.475 ");
    let e = libfile::read_footprint_text(&footprint)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("line ") && e.contains("holds 92233720368 mm"),
        "{e}"
    );
}

/// Numbers that are no position or size stay as they were: a large angle, a time stamp, a design setting.
#[test]
fn large_numbers_that_are_no_length_are_accepted() {
    for (from, to) in [
        ("(at 20 30 33)", "(at 20 30 33000000000)"),
        (
            "(pad_to_mask_clearance 0.05)",
            "(pad_to_mask_clearance 99999999999)",
        ),
        ("(via (at 5 5)", "(via (tstamp 99999999999) (at 5 5)"),
    ] {
        assert!(SHAPES.contains(from));
        let t = SHAPES.replacen(from, to, 1);
        pcb_read::read_pcb_bytes("b", t.into_bytes()).unwrap();
    }
}

/// The highest unit and body style a sheet or a library can name.
#[test]
fn the_largest_unit_and_style_numbers_do_not_overflow() {
    let (max, min) = (i32::MAX, i32::MIN);
    let t = SHEET
        .replace("\"U_1_1\"", &format!("\"U_{max}_{min}\""))
        .replace("(unit 1)", &format!("(unit {max}) (convert {min})"));
    sch_read::read_sch_bytes("s", t.into_bytes()).unwrap();
}

/// An arc of ordinary size whose middle is only 1 nm off a chord of 1 km: its centre is out of reach, it is read
/// as the straight track it is.
#[test]
fn an_almost_straight_arc_is_a_straight_track() {
    let t = SHAPES.replace(
        "(arc (start 1 2) (mid 2 3) (end 5 4)",
        "(arc (start 0 0) (mid 500000 0.000001) (end 1000000 0)",
    );
    assert_ne!(t, SHAPES);
    let f = pcb_read::read_pcb_bytes("b", t.into_bytes()).unwrap();
    let end = Point::new(MAX_COORD, 0);
    assert!(f
        .board
        .tracks()
        .iter()
        .any(|t| t.start == Point::ORIGIN && t.end == end));
    // a flat arc of a real board stays an arc
    let (c, r, _) = pcb_read::arc_three(
        Point::ORIGIN,
        Point::new(mm(50.0), mm(0.001)),
        Point::new(mm(100.0), 0),
    )
    .unwrap();
    // r = (c²/4 + h²) / 2h with chord c = 100 mm and height h = 1 µm
    assert!((r - mm(1_250_000.0)).abs() < mm(1.0), "{r}");
    assert_eq!(c.x, mm(50.0));
}

#[test]
fn project_rules_beyond_the_range_are_refused_with_the_key_named() {
    let class = |v: &str| {
        rules::read_project_rules(&format!(
            r#"{{"net_settings": {{"classes": [{{"name": "pwr", "clearance": {v}}}]}}}}"#
        ))
    };
    let board = |v: &str| {
        rules::read_project_rules(&format!(
            r#"{{"board": {{"design_settings": {{"rules": {{"min_clearance": {v}}}}}}}}}"#
        ))
    };
    assert_eq!(
        class(LARGEST).unwrap().classes[0].value("clearance"),
        Some(MAX_COORD)
    );
    assert_eq!(
        board(SMALLEST).unwrap().constraint("min_clearance"),
        Some(-MAX_COORD)
    );
    for v in ["1000001", "92233720368", "-1e300"] {
        let e = class(v).unwrap_err();
        assert!(e.contains("clearance of net class \"pwr\""), "{e}");
        let e = board(v).unwrap_err();
        assert!(e.contains("min_clearance of the board constraints"), "{e}");
    }
}
