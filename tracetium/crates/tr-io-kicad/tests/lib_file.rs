//! A footprint library file read on its own (`libfile`): three hand-written files of three format bands
//! (`fixtures/libfp/`: 7.0, 9.0, 10.0) give the footprint's pads, holes and graphics in the model frame (Y up), name
//! what the model does not hold as warnings, and a file of a newer format, an old one and one that is no footprint
//! are refused with the reason.

use tr_io_kicad::libfile::{
    read_footprint_file, read_footprint_text, FootprintFileError, LibFootprint, NEWEST_FP_VERSION,
};
use tr_io_kicad::pcb_lib;
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_model::units::{mm, Point};
use tr_model::{HoleKind, Layer, PadShape, PadShapeKind, PadStack, Side};

fn path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/libfp")
        .join(name)
}

fn text(name: &str) -> String {
    std::fs::read_to_string(path(name)).unwrap()
}

fn read(name: &str) -> LibFootprint {
    read_footprint_file(&path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Every pad as `name x y size_x size_y` in micrometres, sorted.
fn pads(f: &LibFootprint) -> Vec<String> {
    let um = |v: i64| v * 1000 / mm(1.0);
    let mut v: Vec<String> = f
        .board
        .pads_of(f.component)
        .map(|p| {
            let (sx, sy) = match &p.stack {
                PadStack::Smd {
                    shape: PadShape::Simple { size_x, size_y, .. },
                    ..
                }
                | PadStack::Through {
                    top: PadShape::Simple { size_x, size_y, .. },
                    ..
                } => (*size_x, *size_y),
                _ => (0, 0),
            };
            format!(
                "{} {} {} {} {}",
                p.name,
                um(p.position.x),
                um(p.position.y),
                um(sx),
                um(sy)
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn a_chip_footprint_of_the_older_dialect_reads_with_its_pads_and_graphics() {
    let f = read("C_0603_v7.kicad_mod");
    assert_eq!((f.name.as_str(), f.version), ("C_0603_v7", 20_221_018));
    assert_eq!(f.description, "Capacitor 0603, hand-written test footprint");
    let c = f.board.component(f.component).unwrap();
    assert_eq!(
        (c.footprint.as_str(), c.position, c.side),
        ("C_0603_v7", Point::ORIGIN, Side::Top)
    );
    assert_eq!(pads(&f), ["1 -775 0 900 950", "2 775 0 900 950"]);
    for p in f.board.pads_of(f.component) {
        assert!(p.hole.is_none());
        assert!(matches!(
            p.stack,
            PadStack::Smd {
                layer: Layer::Copper(0),
                shape: PadShape::Simple {
                    kind: PadShapeKind::RoundedRect { radius_pct: 50 },
                    ..
                }
            }
        ));
    }
    // the silk line above the body (file y −0.51) is above in the model (y +0.51); the two rectangles are four
    // lines each, on the courtyard (15) and the fabrication (13) layer
    let tracks: Vec<_> = f
        .board
        .tracks()
        .iter()
        .filter(|t| t.component == Some(f.component))
        .collect();
    assert_eq!(tracks.len(), 9);
    let silk: Vec<_> = tracks
        .iter()
        .filter(|t| t.layer == Layer::Overlay(Side::Top))
        .collect();
    assert_eq!(silk.len(), 1);
    assert_eq!(silk[0].start.y, mm(0.51));
    for (layer, n) in [(Layer::Mechanical(15), 4), (Layer::Mechanical(13), 4)] {
        assert_eq!(
            tracks.iter().filter(|t| t.layer == layer).count(),
            n,
            "{layer:?}"
        );
    }
    // nothing lost but the estimated text anchors
    assert_eq!(
        f.warnings,
        ["text anchor estimated from the character count (2×)"]
    );
}

#[test]
fn a_footprint_read_alone_is_the_footprint_a_board_shows_for_the_same_file() {
    let board = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/board7/board.kicad_pcb"),
    )
    .unwrap();
    let file = read_pcb_bytes("board", board.into_bytes()).unwrap();
    let lib = text("C_0603_v7.kicad_mod");
    let (b, id) = pcb_lib::footprint(&file, &lib, "").unwrap();
    let alone = read_footprint_text(&lib).unwrap();
    let shape = |b: &tr_model::Board, c| {
        let mut v: Vec<String> = b
            .pads_of(c)
            .map(|p| {
                format!(
                    "{} {:?} {} {:?} {:?}",
                    p.name, p.position, p.rotation, p.stack, p.hole
                )
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(shape(&alone.board, alone.component), shape(&b, id));
}

#[test]
fn an_soic_of_the_tab_dialect_keeps_pin_one_top_left_with_y_up() {
    let f = read("SOIC-8_v9.kicad_mod");
    assert_eq!((f.name.as_str(), f.version), ("SOIC-8_v9", 20_241_229));
    // file y grows downwards: pin 1 at file (−2.475, −1.905) is top left, model y +1.905
    assert_eq!(
        pads(&f),
        [
            "1 -2475 1905 1950 600",
            "2 -2475 635 1950 600",
            "3 -2475 -635 1950 600",
            "4 -2475 -1905 1950 600",
            "5 2475 -1905 1950 600",
            "6 2475 -635 1950 600",
            "7 2475 635 1950 600",
            "8 2475 1905 1950 600",
        ]
    );
    // the filled pin-1 marker is a region on the top overlay
    let regions: Vec<_> = f
        .board
        .regions()
        .iter()
        .filter(|r| r.component == Some(f.component))
        .collect();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].layer, Layer::Overlay(Side::Top));
    // the hidden datasheet property is a parameter, not a drawn text
    let c = f.board.component(f.component).unwrap();
    assert_eq!(c.parameters.get("Datasheet").map(String::as_str), Some(""));
    assert!(
        f.warnings
            .contains(&"3D model \"${MODELS_3D}/SOIC-8.step\" not imported".to_string()),
        "{:?}",
        f.warnings
    );
}

#[test]
fn a_through_hole_footprint_keeps_plated_holes_the_slot_and_the_unplated_hole() {
    let f = read("Conn_THT_v10.kicad_mod");
    assert_eq!(f.version, 20_260_206);
    assert_eq!(
        pads(&f),
        [
            " 1270 5000 3200 3200",
            "1 0 0 1700 1700",
            "2 2540 0 1700 2400"
        ]
    );
    let by = |n: &str| {
        f.board
            .pads_of(f.component)
            .find(|p| p.name == n)
            .unwrap()
            .clone()
    };
    let p1 = by("1");
    let h1 = p1.hole.unwrap();
    assert!(matches!(
        p1.stack,
        PadStack::Through {
            top: PadShape::Simple {
                kind: PadShapeKind::Rect,
                ..
            },
            ..
        }
    ));
    assert_eq!(
        (h1.diameter, h1.plated, h1.kind),
        (mm(1.0), true, HoleKind::Round)
    );
    let h2 = by("2").hole.unwrap();
    assert_eq!(
        (h2.diameter, h2.plated, h2.kind),
        (
            mm(1.0),
            true,
            HoleKind::Slot {
                length: mm(1.6),
                rotation: 90.0
            }
        )
    );
    let npth = by("");
    let h = npth.hole.unwrap();
    assert_eq!((h.diameter, h.plated), (mm(3.2), false));
    assert_eq!(npth.position, Point::new(mm(1.27), mm(5.0)));
    // the unfilled silk polygon is four lines, the courtyard circle an arc
    let silk = f
        .board
        .tracks()
        .iter()
        .filter(|t| t.component == Some(f.component) && t.layer == Layer::Overlay(Side::Top))
        .count();
    assert_eq!(silk, 4);
    assert_eq!(
        f.board
            .arcs()
            .iter()
            .filter(|a| a.component == Some(f.component) && a.layer == Layer::Mechanical(15))
            .count(),
        1
    );
    // what the model does not hold is named, nothing silently
    for w in [
        "3D model \"${MODELS_3D}/Conn_THT.step\" not imported",
        "footprint-wide solder_mask_margin not applied to the pads",
        "pad setting zone_connect not imported (pad \"2\")",
    ] {
        assert!(f.warnings.contains(&w.to_string()), "{w}: {:?}", f.warnings);
    }
}

#[test]
fn a_footprint_file_of_a_newer_format_is_refused_with_the_reason() {
    let newer = NEWEST_FP_VERSION + 1;
    let t =
        text("Conn_THT_v10.kicad_mod").replace("(version 20260206)", &format!("(version {newer})"));
    let e = read_footprint_text(&t).unwrap_err();
    assert_eq!(e, FootprintFileError::TooNew(newer));
    assert_eq!(
        e.to_string(),
        format!("the footprint file has format version {newer}, newer than the newest this version reads (20260206) – save it in an older format version or use a newer Tracetium")
    );
    // the newest version itself is read
    assert!(read_footprint_text(&text("Conn_THT_v10.kicad_mod")).is_ok());
}

#[test]
fn what_is_no_readable_footprint_file_is_refused_with_the_reason() {
    let e = read_footprint_text("(module C_0603 (layer F.Cu) (tedit 5A0FFFFF))\n").unwrap_err();
    assert!(
        matches!(&e, FootprintFileError::Unreadable(s) if s.contains("5 or older")),
        "{e}"
    );
    let e = read_footprint_text("(kicad_symbol_lib (version 20220914))\n").unwrap_err();
    assert_eq!(
        e,
        FootprintFileError::NotFootprint("kicad_symbol_lib".into())
    );
    assert_eq!(
        e.to_string(),
        "the file is not a footprint (it starts with \"kicad_symbol_lib\")"
    );
    assert!(matches!(
        read_footprint_text("(footprint \"X\""),
        Err(FootprintFileError::Parse(_))
    ));
    assert!(matches!(
        read_footprint_text(""),
        Err(FootprintFileError::NotFootprint(_))
    ));
    assert!(matches!(
        read_footprint_text("(footprint \"X\" (version 20221018))\n"),
        Err(FootprintFileError::Unreadable(_))
    ));
    assert!(matches!(
        read_footprint_file(&path("no_such_file.kicad_mod")),
        Err(FootprintFileError::Io(_))
    ));
}

/// A footprint of one SMD pad `1` whose list ends with `extra` (the lists of the pad, after its layers).
fn one_pad(extra: &str) -> String {
    format!(
        "(footprint \"P\" (version 20241229) (layer \"F.Cu\")\n  (pad \"1\" smd roundrect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") {extra})\n)\n"
    )
}

fn pad_warnings(f: &LibFootprint) -> Vec<&str> {
    f.warnings
        .iter()
        .map(String::as_str)
        .filter(|w| w.starts_with("pad setting"))
        .collect()
}

#[test]
fn a_pad_padstack_is_a_warning_naming_it_and_the_pad() {
    let f = read_footprint_text(&one_pad(
        "(padstack (mode front_inner_back) (layer \"B.Cu\" (shape circle) (size 0.5 0.5)))",
    ))
    .unwrap();
    assert_eq!(
        pad_warnings(&f),
        ["pad setting padstack not imported (pad \"1\")"]
    );
    // the front shape is still read
    assert_eq!(pads(&f), ["1 0 0 1000 1000"]);
}

#[test]
fn an_unknown_pad_list_is_a_warning_naming_it_and_the_pad() {
    let f = read_footprint_text(&one_pad("(some_later_setting 3)")).unwrap();
    assert_eq!(
        pad_warnings(&f),
        ["pad setting some_later_setting not imported (pad \"1\")"]
    );
    // a setting the model has no place for, and a remove_unused_layers that removes layers, too
    let f =
        read_footprint_text(&one_pad("(pinfunction \"A\") (remove_unused_layers yes)")).unwrap();
    assert_eq!(
        pad_warnings(&f),
        [
            "pad setting pinfunction not imported (pad \"1\")",
            "pad setting remove_unused_layers not imported (pad \"1\")"
        ]
    );
}

#[test]
fn the_pad_lists_the_reader_reads_give_no_warning() {
    let f = read_footprint_text(&one_pad(
        "(roundrect_rratio 0.25) (chamfer_ratio 0) (net 1 \"GND\") (solder_mask_margin 0.05) (solder_paste_margin -0.02) (clearance 0.2) (remove_unused_layers no) (keep_end_layers no) (uuid \"44000000-0000-4000-8000-000000000001\") (tstamp 44000000-0000-4000-8000-000000000002)",
    ))
    .unwrap();
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
}

#[test]
fn a_pad_warning_names_every_pad_up_to_eight_then_counts_the_rest() {
    let pad = |n: usize| {
        format!("  (pad \"{n}\" smd rect (at {n} 0) (size 0.5 0.5) (layers \"F.Cu\") (zone_connect 0))\n")
    };
    let body = |k: usize| -> String { (1..=k).map(pad).collect() };
    let file = |k: usize| {
        format!(
            "(footprint \"P\" (version 20241229) (layer \"F.Cu\")\n{})\n",
            body(k)
        )
    };
    let f = read_footprint_text(&file(2)).unwrap();
    assert_eq!(
        pad_warnings(&f),
        ["pad setting zone_connect not imported (pads \"1\", \"2\")"]
    );
    let f = read_footprint_text(&file(10)).unwrap();
    assert_eq!(
        pad_warnings(&f),
        ["pad setting zone_connect not imported (pads \"1\", \"2\", \"3\", \"4\", \"5\", \"6\", \"7\", \"8\" and 2 more)"]
    );
}
