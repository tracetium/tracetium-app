//! Hostile / degenerate boards (run 15): every writer of the output package must survive boards an editor user can
//! produce – an empty board, no outline, zero-length and zero-width tracks, zero-radius and full-circle arcs, regions
//! with < 3 or collinear points, bow-tie regions, zero-size pads and fills, holes larger than their pads, slots of
//! zero length, empty / control-character / non-ASCII / very long texts and net names, duplicate and empty
//! designators, coordinates at the far end of the Gerber 4.6 format and beyond, a single copper layer.
//!
//! Checks per board:
//! 1. no writer panics (`output_package` under `catch_unwind`), and the output is deterministic;
//! 2. a Rust lint of every Gerber (header, `M02*` last, balanced `%`, every used D-code defined, coordinates within
//!    `%FSLAX46Y46*%`, ASCII-only bytes outside attribute values, attribute values escaped) and Excellon (header,
//!    `M30` last, every tool used defined);
//! 3. independent readers when installed: gerbonara (every Gerber + drill), Python's XML parser (IPC-2581), tarfile
//!    (ODB++), zipfile (XLSX), `qpdf --check` (PDF) – opt-in exactly like the other reader tests
//!    (`TR_OUT_REQUIRE_GERBONARA=1`, `TR_OUT_REQUIRE_PDFTOOLS=1` make them mandatory).

use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::Command;

use tr_model::{
    mm, ArcEdge, Board, BoardBuilder, Contour, Hole, HoleKind, Layer, PadShape, PadShapeKind,
    Point, PourSettings, Rect, RegionKind, Shape, Side, Vertex,
};
use tr_out::assembly::Variant;
use tr_out::{output_package, OutFile};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("edge_cases")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ---------------------------------------------------------------------------------------------------------------
// Boards

fn empty_board() -> Board {
    BoardBuilder::new(2, mm(1.6)).build()
}

fn single_layer() -> Board {
    let mut b = BoardBuilder::new(1, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(30.0, 20.0)));
    let n = b.net("SIG");
    let c = b.add_component("R1", "R0603", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(9.0, 10.0),
        Layer::Copper(0),
        PadShape::rect(mm(0.9), mm(1.0)),
        Some(n),
    );
    b.add_th_pad(
        None,
        "TP",
        Point::mm(20.0, 10.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(n),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(9.0, 10.0),
        Point::mm(20.0, 10.0),
        mm(0.25),
        Some(n),
    );
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(2.0, 2.0),
        mm(1.0),
        "ONE LAYER",
    );
    b.build()
}

/// Everything degenerate at once (no outline on purpose: the profile comes from the objects' extent or is empty).
fn degenerate(with_outline: bool) -> Board {
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.name("edge \u{2013} \u{00e9}\u{00e8} \"q\" <x> & %*,");
    if with_outline {
        // outline with a duplicate vertex, a zero-length edge and a full-circle arc corner
        b.outline(Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(0.0, 0.0),
            Point::mm(60.0, 0.0),
            Point::mm(60.0, 40.0),
            Point::mm(0.0, 40.0),
        ]));
        // cutout with two points only
        b.add_cutout(Contour::from_points([
            Point::mm(5.0, 5.0),
            Point::mm(6.0, 6.0),
        ]));
    }
    let long: String = "N".repeat(1000);
    let nets = [
        b.net(""),
        b.net("A,B*C%D\\E"),
        b.net("\u{00e9}t\u{00e9} \u{03a9} \u{4e2d}"),
        b.net("tab\there\nnewline"),
        b.net(&long),
        b.net("GND"),
    ];
    let l0 = Layer::Copper(0);
    // tracks: zero length, zero width, both
    b.add_track(
        l0,
        Point::mm(1.0, 1.0),
        Point::mm(1.0, 1.0),
        mm(0.2),
        Some(nets[0]),
    );
    b.add_track(
        l0,
        Point::mm(1.0, 2.0),
        Point::mm(5.0, 2.0),
        0,
        Some(nets[1]),
    );
    b.add_track(
        l0,
        Point::mm(1.0, 3.0),
        Point::mm(1.0, 3.0),
        0,
        Some(nets[2]),
    );
    b.add_track(
        Layer::Copper(1),
        Point::mm(1.0, 4.0),
        Point::mm(9.0, 4.0),
        mm(0.3),
        Some(nets[3]),
    );
    // arcs: zero radius, zero sweep, full circle, tiny sweep, > 360°, negative sweep, zero width
    let c = Point::mm(20.0, 20.0);
    b.add_arc(l0, c, 0, 0.0, 90.0, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(2.0), 45.0, 45.0, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(3.0), 0.0, 360.0, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(4.0), 10.0, 10.0001, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(5.0), -30.0, 400.0, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(6.0), 90.0, -90.0, mm(0.2), Some(nets[4]));
    b.add_arc(l0, c, mm(7.0), 0.0, 180.0, 0, Some(nets[4]));
    // regions: 0, 1, 2 points, collinear, bow-tie, arc edge with zero radius, hole outside the outer contour
    for pts in [
        vec![],
        vec![Point::mm(30.0, 5.0)],
        vec![Point::mm(30.0, 5.0), Point::mm(31.0, 5.0)],
        vec![
            Point::mm(30.0, 6.0),
            Point::mm(31.0, 6.0),
            Point::mm(32.0, 6.0),
        ],
        vec![
            Point::mm(30.0, 8.0),
            Point::mm(32.0, 10.0),
            Point::mm(32.0, 8.0),
            Point::mm(30.0, 10.0),
        ],
    ] {
        b.add_region(
            l0,
            Shape::new(Contour::from_points(pts)),
            RegionKind::Copper,
            Some(nets[5]),
        );
    }
    let arc_zero = Contour {
        vertices: vec![
            Vertex {
                p: Point::mm(40.0, 5.0),
                arc: Some(ArcEdge {
                    center: Point::mm(40.0, 5.0),
                    ccw: true,
                }),
            },
            Vertex::line(Point::mm(42.0, 5.0)),
            Vertex::line(Point::mm(42.0, 7.0)),
        ],
    };
    b.add_region(l0, Shape::new(arc_zero), RegionKind::Copper, None);
    let mut holed = Shape::new(Contour::rect(Rect::new(
        Point::mm(44.0, 5.0),
        Point::mm(46.0, 7.0),
    )));
    holed.holes.push(Contour::rect(Rect::new(
        Point::mm(50.0, 5.0),
        Point::mm(51.0, 6.0),
    )));
    holed
        .holes
        .push(Contour::from_points([Point::mm(45.0, 6.0)]));
    b.add_region(Layer::Copper(3), holed, RegionKind::Copper, None);
    b.add_region(
        Layer::Overlay(Side::Top),
        Shape::new(Contour::from_points([])),
        RegionKind::Copper,
        None,
    );
    b.add_region(
        l0,
        Shape::new(Contour::from_points([
            Point::mm(1.0, 30.0),
            Point::mm(2.0, 31.0),
        ])),
        RegionKind::BoardCutout,
        None,
    );
    // fills: zero size, zero width, rotated zero size
    b.add_fill(l0, Point::mm(10.0, 30.0), Point::mm(10.0, 30.0), 0.0, None);
    b.add_fill(l0, Point::mm(11.0, 30.0), Point::mm(11.0, 33.0), 37.0, None);
    b.add_fill(
        Layer::Paste(Side::Bottom),
        Point::mm(12.0, 30.0),
        Point::mm(12.0, 30.0),
        45.0,
        None,
    );
    // pads: zero size, hole larger than the pad, zero hole, zero-length slot, square hole, custom pad without points
    let comp = b.add_component("", "", Point::mm(30.0, 30.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(comp),
        "",
        Point::mm(30.0, 30.0),
        l0,
        PadShape::rect(0, 0),
        Some(nets[0]),
    );
    b.add_smd_pad(
        Some(comp),
        "2",
        Point::mm(31.0, 30.0),
        l0,
        PadShape::Simple {
            kind: PadShapeKind::RoundedRect { radius_pct: 100 },
            size_x: mm(1.0),
            size_y: 0,
            offset: Point::ORIGIN,
        },
        None,
    );
    b.add_smd_pad(
        Some(comp),
        "3",
        Point::mm(32.0, 30.0),
        Layer::Copper(3),
        PadShape::Custom {
            shape: Shape::new(Contour::from_points([])),
        },
        None,
    );
    b.add_th_pad(
        Some(comp),
        "4",
        Point::mm(33.0, 30.0),
        PadShape::round(mm(1.0)),
        Hole::round(mm(2.0), true),
        Some(nets[1]),
    );
    b.add_th_pad(
        Some(comp),
        "5",
        Point::mm(35.0, 30.0),
        PadShape::round(mm(1.0)),
        Hole::round(0, true),
        None,
    );
    b.add_th_pad(
        None,
        "6",
        Point::mm(37.0, 30.0),
        PadShape::rect(mm(2.0), mm(1.0)),
        Hole {
            diameter: mm(0.8),
            kind: HoleKind::Slot {
                length: 0,
                rotation: 30.0,
            },
            plated: false,
            offset: Point::ORIGIN,
            tol_plus: 0,
            tol_minus: 0,
        },
        None,
    );
    b.add_th_pad(
        None,
        "7",
        Point::mm(39.0, 30.0),
        PadShape::rect(mm(2.0), mm(2.0)),
        Hole {
            diameter: mm(1.0),
            kind: HoleKind::Square,
            plated: true,
            offset: Point::mm(0.3, 0.0),
            tol_plus: 0,
            tol_minus: 0,
        },
        Some(nets[2]),
    );
    // duplicate designators, a component without pads, a designator with characters CSV / XML / PDF must escape
    for (d, s) in [
        ("R1", Side::Top),
        ("R1", Side::Bottom),
        ("Q\"<&>,;\u{00e9}", Side::Bottom),
    ] {
        let c = b.add_component(d, "FP,\"x\"", Point::mm(50.0, 30.0), 123.456, s);
        if let Some(cm) = b.component_mut(c) {
            cm.comment = "val\n\"x\",y\u{2126}".into();
        }
    }
    // vias: zero hole, hole == land, inverted / out-of-stack span
    b.add_via(Point::mm(50.0, 20.0), mm(0.6), 0, Some(nets[5]));
    b.add_via(Point::mm(51.0, 20.0), mm(0.3), mm(0.3), Some(nets[5]));
    b.add_via_span(Point::mm(52.0, 20.0), mm(0.6), mm(0.3), 2, 1, Some(nets[5]));
    b.add_via_span(Point::mm(53.0, 20.0), mm(0.6), mm(0.3), 0, 9, Some(nets[5]));
    // texts: empty, whitespace, control characters, non-ASCII, zero height, huge
    for (i, t) in [
        "",
        "   ",
        "a\u{0}b\u{7}c\r\n",
        "\u{4e2d}\u{6587} \u{1f600}",
        "OK",
    ]
    .iter()
    .enumerate()
    {
        b.add_text(
            Layer::Overlay(Side::Top),
            Point::mm(2.0, 35.0 - i as f64),
            mm(1.0),
            t,
        );
    }
    b.add_text(
        Layer::Overlay(Side::Bottom),
        Point::mm(2.0, 38.0),
        0,
        "ZERO",
    );
    b.add_text(Layer::Copper(0), Point::mm(2.0, 38.0), mm(50.0), "BIG");
    // barcodes: empty, control / non-ASCII characters, zero / negative module, unknown kind, huge, 45°
    for (i, (kind, t, w, h)) in [
        ("Code128", "", mm(0.2), mm(3.0)),
        ("Code128", "a\u{0}b", mm(0.2), mm(3.0)),
        ("Code39", "\u{4e2d}", mm(0.2), mm(3.0)),
        ("Code39", "OK", 0, mm(3.0)),
        ("Code39", "OK", -mm(0.2), mm(3.0)),
        ("Code128", "OK", mm(0.2), 0),
        ("EAN13", "123", mm(0.2), mm(3.0)),
        ("Code128", "HUGE", mm(40.0), mm(500.0)),
        ("code 39", "TILT", mm(0.2), mm(3.0)),
    ]
    .into_iter()
    .enumerate()
    {
        let id = b.add_text(
            Layer::Overlay(Side::Top),
            Point::mm(60.0, 2.0 + 4.0 * i as f64),
            h,
            t,
        );
        let tm = b.text_mut(id).unwrap();
        tm.stroke_width = w;
        tm.rotation = 45.0 * (i % 2) as f64;
        tm.font = tr_model::Font::Barcode { kind: kind.into() };
    }
    // barcode parameters (tr-model 0.9.0): margins larger than the full size, negative / zero values, a full width
    // smaller than the margins, inverted with a huge margin, show text
    for (i, p) in [
        tr_model::BarcodeParams {
            full_width: Some(mm(1.0)),
            margin: (mm(2.0), 0),
            render: tr_model::BarcodeRender::ByFullWidth,
            ..Default::default()
        },
        tr_model::BarcodeParams {
            full_height: Some(mm(1.0)),
            margin: (0, mm(1.0)),
            ..Default::default()
        },
        tr_model::BarcodeParams {
            module_width: Some(-mm(0.2)),
            margin: (-mm(5.0), -mm(5.0)),
            ..Default::default()
        },
        tr_model::BarcodeParams {
            module_width: Some(mm(0.2)),
            full_height: Some(mm(3.0)),
            margin: (mm(300.0), mm(0.5)),
            inverted: true,
            show_text: true,
            ..Default::default()
        },
        tr_model::BarcodeParams {
            full_width: Some(0),
            render: tr_model::BarcodeRender::ByFullWidth,
            inverted: true,
            ..Default::default()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let id = b.add_text(
            Layer::Overlay(Side::Bottom),
            Point::mm(70.0, 2.0 + 4.0 * i as f64),
            mm(3.0),
            "P1",
        );
        let tm = b.text_mut(id).unwrap();
        tm.stroke_width = mm(0.2);
        tm.rotation = 30.0 * i as f64;
        tm.mirrored = true;
        tm.font = tr_model::Font::Barcode {
            kind: "Code128".into(),
        };
        tm.barcode = Some(p);
    }
    // polygon with a degenerate outline (no pour stored)
    b.add_polygon(
        "P",
        l0,
        Contour::from_points([Point::mm(1.0, 1.0)]),
        Some(nets[5]),
        PourSettings::default(),
    );
    b.build()
}

/// Coordinates at the far end of the Gerber 4.6 format (±9999.999999 mm) and beyond it.
fn far(beyond: bool) -> Board {
    let lim = if beyond { 12_000.0 } else { 9_000.0 };
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(-lim, -lim), Point::mm(lim, lim)));
    let n = b.net("FAR");
    b.add_track(
        Layer::Copper(0),
        Point::mm(-lim + 1.0, -lim + 1.0),
        Point::mm(lim - 1.0, lim - 1.0),
        mm(0.2),
        Some(n),
    );
    b.add_th_pad(
        None,
        "1",
        Point::mm(lim - 2.0, -lim + 2.0),
        PadShape::round(mm(1.5)),
        Hole::round(mm(0.8), true),
        Some(n),
    );
    b.add_via(Point::mm(-lim + 2.0, lim - 2.0), mm(0.6), mm(0.3), Some(n));
    let c = b.add_component(
        "U1",
        "SOIC",
        Point::mm(lim - 5.0, lim - 5.0),
        0.0,
        Side::Top,
    );
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(lim - 5.0, lim - 5.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(0.5)),
        Some(n),
    );
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(-lim + 3.0, -lim + 3.0),
        mm(1.0),
        "FAR",
    );
    b.build()
}

fn boards() -> Vec<(&'static str, Board)> {
    vec![
        ("empty", empty_board()),
        ("single_layer", single_layer()),
        ("degenerate", degenerate(true)),
        ("degenerate_no_outline", degenerate(false)),
        ("far", far(false)),
        ("beyond_format", far(true)),
    ]
}

// ---------------------------------------------------------------------------------------------------------------
// Lints

/// Problems found in a Gerber file (empty = clean).
fn lint_gerber(name: &str, bytes: &[u8]) -> Vec<String> {
    let mut errs = Vec::new();
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => return vec![format!("{name}: not UTF-8: {e}")],
    };
    if !text.contains("%FSLAX46Y46*%") {
        errs.push(format!("{name}: no %FSLAX46Y46*%"));
    }
    if !text.trim_end().ends_with("M02*") {
        errs.push(format!("{name}: does not end with M02*"));
    }
    if text.matches('%').count() % 2 != 0 {
        errs.push(format!("{name}: unbalanced %"));
    }
    let mut defined: HashSet<u32> = HashSet::new();
    let mut in_ext = false;
    let mut word = String::new();
    for ch in text.chars() {
        if ch == '%' {
            in_ext = !in_ext;
            continue;
        }
        if ch == '\n' || ch == '\r' {
            continue;
        }
        if ch != '*' {
            word.push(ch);
            continue;
        }
        let w = std::mem::take(&mut word);
        if in_ext {
            if let Some(rest) = w.strip_prefix("ADD") {
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                defined.insert(n.parse().unwrap_or(0));
            }
            // attribute values may carry UTF-8 (spec 5.1); the reserved characters must be escaped
            if w.starts_with("TF") || w.starts_with("TA") || w.starts_with("TO") {
                if w.contains('%') {
                    errs.push(format!("{name}: unescaped % in attribute {w}"));
                }
            } else if !w.is_ascii() {
                errs.push(format!("{name}: non-ASCII outside an attribute: {w}"));
            }
            continue;
        }
        if !w.is_ascii() {
            errs.push(format!("{name}: non-ASCII in a data word: {w}"));
            continue;
        }
        if w.starts_with("G04") {
            continue;
        }
        // D-code selection: optional G54 prefix, then Dnn with nn >= 10
        let sel = w.strip_prefix("G54").unwrap_or(&w);
        if let Some(n) = sel.strip_prefix('D') {
            if let Ok(n) = n.parse::<u32>() {
                if n >= 10 && !defined.contains(&n) {
                    errs.push(format!("{name}: D{n} used before definition"));
                }
            }
        }
        // coordinates: at most 4 integer + 6 decimal digits (leading zeros omitted, so <= 10 digits)
        let b = w.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if matches!(b[i], b'X' | b'Y' | b'I' | b'J') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
                    j += 1;
                }
                let s = j;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j - s > 10 {
                    errs.push(format!("{name}: coordinate outside the 4.6 format in {w}"));
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    errs
}

fn lint_excellon(name: &str, bytes: &[u8]) -> Vec<String> {
    let mut errs = Vec::new();
    let text = String::from_utf8_lossy(bytes);
    if !text.starts_with("M48") {
        errs.push(format!("{name}: does not start with M48"));
    }
    if text.trim_end().lines().last() != Some("M30") {
        errs.push(format!("{name}: does not end with M30"));
    }
    let mut defined = HashSet::new();
    let mut header = true;
    for l in text.lines() {
        if l == "%" {
            header = false;
            continue;
        }
        if let Some(rest) = l.strip_prefix('T') {
            let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if header {
                defined.insert(n);
            } else if !n.is_empty() && n != "0" && !defined.contains(&n) {
                errs.push(format!("{name}: tool T{n} used but not defined"));
            }
        }
    }
    errs
}

// ---------------------------------------------------------------------------------------------------------------
// Tests

fn package(board: &Board) -> Vec<OutFile> {
    let mut v = output_package(board, &Variant::default(), &Default::default());
    // run 22: the silk clipped at the mask openings (opt-in) goes through the same lint, as `clip_silk_*.gbr`;
    // run 23: the clipped IPC-2581 / ODB++ documents go through the no-panic and determinism checks as `clip_*`
    let fab = tr_out::FabOptions {
        silk_clip: Some(tr_out::silk_clip::ClipOptions { clearance: 50_000 }),
    };
    for f in tr_out::output_package_with(board, &Variant::default(), &Default::default(), &fab) {
        if f.name.starts_with("silk_") || f.name.ends_with(".xml") || f.name.ends_with(".tgz") {
            v.push(OutFile {
                name: format!("clip_{}", f.name),
                ..f
            });
        }
    }
    v
}

#[test]
fn hostile_boards_no_panic_and_lint_clean() {
    let mut problems = Vec::new();
    for (name, board) in boards() {
        let r = catch_unwind(AssertUnwindSafe(|| package(&board)));
        let files = match r {
            Ok(f) => f,
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                problems.push(format!("{name}: output_package panicked: {msg}"));
                continue;
            }
        };
        let again = package(&board);
        for (a, b) in files.iter().zip(&again) {
            if a.bytes != b.bytes {
                problems.push(format!("{name}/{}: not deterministic", a.name));
            }
        }
        for f in &files {
            if f.name.ends_with(".gbr") {
                problems.extend(lint_gerber(&format!("{name}/{}", f.name), &f.bytes));
            } else if f.name.ends_with(".drl") {
                problems.extend(lint_excellon(&format!("{name}/{}", f.name), &f.bytes));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Coordinates beyond ±9999.999999 mm cannot be written in the 4.6 format: they must be reported, not written.
#[test]
fn beyond_format_is_reported() {
    let files = package(&far(true));
    let rep = files
        .iter()
        .find(|f| f.name == "outputs_report.txt")
        .expect("report");
    let rep = String::from_utf8_lossy(&rep.bytes);
    assert!(
        rep.contains("outside the coordinate format"),
        "report does not mention the clamped coordinates:\n{rep}"
    );
    // run 16: the Excellon files clamp like the Gerber files (drill and copper agree) and report it
    let drl: Vec<&OutFile> = files.iter().filter(|f| f.name.ends_with(".drl")).collect();
    assert!(
        drl.iter().any(|f| f
            .skipped
            .iter()
            .any(|(k, _)| k.contains("outside the coordinate format"))),
        "drill clamping not reported"
    );
    for f in drl {
        for l in String::from_utf8_lossy(&f.bytes).lines() {
            for (i, _) in l.match_indices(['X', 'Y']) {
                let num: String = l[i + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                    .collect();
                if let Ok(v) = num.parse::<f64>() {
                    assert!(v.abs() <= 9999.999999 + 1e-9, "{}: {l}", f.name);
                }
            }
        }
    }
    // inside the format: nothing reported
    let files = package(&far(false));
    let rep = files
        .iter()
        .find(|f| f.name == "outputs_report.txt")
        .unwrap();
    assert!(!String::from_utf8_lossy(&rep.bytes).contains("outside the coordinate format"));
}

fn have(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn hostile_boards_independent_readers() {
    let gerbonara = have("python3", &["-I", "-c", "import gerbonara"]);
    let qpdf = have("qpdf", &["--version"]);
    if !gerbonara {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP readers: python3 -m pip install gerbonara");
    }
    if !qpdf {
        assert!(
            std::env::var("TR_OUT_REQUIRE_PDFTOOLS").is_err(),
            "qpdf required but not installed"
        );
    }
    let mut problems = Vec::new();
    for (name, board) in boards() {
        let dir = tmp(name);
        for f in package(&board) {
            if f.name.ends_with(".pdf") && qpdf {
                let p = dir.join(&f.name);
                std::fs::write(&p, &f.bytes).unwrap();
                let o = Command::new("qpdf")
                    .arg("--check")
                    .arg(&p)
                    .output()
                    .unwrap();
                if !o.status.success() {
                    problems.push(format!(
                        "{name}/{}: qpdf --check: {}",
                        f.name,
                        String::from_utf8_lossy(&o.stdout)
                    ));
                }
            }
            std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
        }
        if gerbonara {
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/edge_check.py");
            let o = Command::new("python3")
                .arg("-I")
                .arg(script)
                .arg(&dir)
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&o.stdout);
            if !o.status.success() {
                problems.push(format!(
                    "{name}: readers failed:\n{out}{}",
                    String::from_utf8_lossy(&o.stderr)
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What the degenerate board cannot carry is listed in `outputs_report.txt` – nothing is dropped silently.
#[test]
fn degenerate_is_reported() {
    let files = package(&degenerate(true));
    let rep = files
        .iter()
        .find(|f| f.name == "outputs_report.txt")
        .expect("report");
    let rep = String::from_utf8_lossy(&rep.bytes);
    for what in [
        "invalid region (self-intersecting or hole outside) rewritten as valid contours",
        "region without area (not written)",
        "pad with an empty or zero-size shape",
        "pad opening with an empty or zero-size shape",
        "zero-radius arc",
        "via span beyond the layer stack (clamped to the stack)",
        "via without a hole (not drilled)",
        "pad hole of zero diameter (not drilled)",
        "square hole (drilled round)",
        "text character without glyph",
        "barcode of an unsupported kind (not drawn)",
        "barcode text with characters the symbology cannot encode (not drawn)",
        "barcode text without content or size (not drawn)",
    ] {
        assert!(rep.contains(what), "report lacks {what:?}:\n{rep}");
    }
    // the clamped 0..9 via of a 4-layer board is a through via: no drill file for a layer that does not exist
    assert!(files.iter().all(|f| !f.name.contains("l10")), "{rep}");
    // repaired bow-tie: two triangles of 1 mm² each on L1 (one region each)
    let l1 = files.iter().find(|f| f.name == "copper_l1.gbr").unwrap();
    let t = String::from_utf8_lossy(&l1.bytes);
    assert!(t.matches("G36*").count() >= 2, "{t}");
}

/// Random garbage boards (deterministic LCG): every primitive kind with sizes drawn from a set that includes 0,
/// negative-free tiny values and large ones, random layers (also non-copper), random spans, random contours (often
/// self-intersecting). The whole package must be written without a panic and every Gerber / drill must lint clean.
fn garbage(seed: u64) -> Board {
    use tr_out::synth::Rng;
    let mut r = Rng::new(seed);
    let copper = r.pick(&[1u8, 2, 4, 6]);
    let mut b = BoardBuilder::new(copper, mm(1.6));
    let sizes = [0.0, 0.001, 0.1, 0.5, 2.0, 50.0];
    let pt = |r: &mut Rng| Point::new(r.coord(-20.0, 120.0), r.coord(-20.0, 120.0));
    let contour = |r: &mut Rng| {
        let n = r.range(0, 7) as usize;
        let mut vs = Vec::new();
        for _ in 0..n {
            let p = Point::new(r.coord(-5.0, 105.0), r.coord(-5.0, 105.0));
            let arc = if r.range(0, 4) == 0 {
                Some(ArcEdge {
                    center: Point::new(r.coord(-5.0, 105.0), r.coord(-5.0, 105.0)),
                    ccw: r.range(0, 2) == 0,
                })
            } else {
                None
            };
            vs.push(Vertex { p, arc });
        }
        Contour { vertices: vs }
    };
    if r.range(0, 4) != 0 {
        let c = contour(&mut r);
        b.outline(c);
    }
    let layers = |r: &mut Rng, copper: u8| -> Layer {
        match r.range(0, 6) {
            0 => Layer::Overlay(if r.range(0, 2) == 0 {
                Side::Top
            } else {
                Side::Bottom
            }),
            1 => Layer::Paste(if r.range(0, 2) == 0 {
                Side::Top
            } else {
                Side::Bottom
            }),
            2 => Layer::SolderMask(if r.range(0, 2) == 0 {
                Side::Top
            } else {
                Side::Bottom
            }),
            3 => Layer::Mechanical(r.range(1, 4) as u16),
            _ => Layer::Copper(r.range(0, copper as i64) as u8),
        }
    };
    let nets: Vec<_> = (0..4).map(|i| b.net(&format!("N{i}"))).collect();
    let net = |r: &mut Rng| {
        if r.range(0, 3) == 0 {
            None
        } else {
            Some(nets[r.range(0, 4) as usize])
        }
    };
    let comps: Vec<_> = (0..3)
        .map(|i| {
            let side = if r.range(0, 2) == 0 {
                Side::Top
            } else {
                Side::Bottom
            };
            let at = pt(&mut r);
            let rot = r.range(0, 360) as f64;
            b.add_component(&format!("U{i}"), "FP", at, rot, side)
        })
        .collect();
    for _ in 0..60 {
        let w = mm(r.pick(&sizes));
        match r.range(0, 9) {
            0 => {
                let (a, c) = (pt(&mut r), pt(&mut r));
                let l = layers(&mut r, copper);
                let n = net(&mut r);
                b.add_track(l, a, c, w, n);
            }
            1 => {
                let c = pt(&mut r);
                let l = layers(&mut r, copper);
                let rad = mm(r.pick(&sizes));
                let (s, e) = (r.range(-400, 400) as f64, r.range(-400, 400) as f64);
                let n = net(&mut r);
                b.add_arc(l, c, rad, s, e, w, n);
            }
            2 => {
                let (a, c) = (pt(&mut r), pt(&mut r));
                let l = layers(&mut r, copper);
                let rot = r.range(0, 360) as f64;
                let n = net(&mut r);
                b.add_fill(l, a, c, rot, n);
            }
            3 => {
                let mut s = Shape::new(contour(&mut r));
                for _ in 0..r.range(0, 3) {
                    s.holes.push(contour(&mut r));
                }
                let l = layers(&mut r, copper);
                let k = r.pick(&[
                    RegionKind::Copper,
                    RegionKind::Copper,
                    RegionKind::BoardCutout,
                ]);
                let n = net(&mut r);
                b.add_region(l, s, k, n);
            }
            4 | 5 => {
                let c = if r.range(0, 2) == 0 {
                    Some(comps[r.range(0, 3) as usize])
                } else {
                    None
                };
                let kind = r.pick(&[
                    PadShapeKind::Round,
                    PadShapeKind::Rect,
                    PadShapeKind::Octagon,
                    PadShapeKind::RoundedRect { radius_pct: 100 },
                    PadShapeKind::Chamfered {
                        chamfer_pct: 50,
                        corners: 0b1111,
                    },
                ]);
                let shape = if r.range(0, 5) == 0 {
                    let mut s = Shape::new(contour(&mut r).translated(Point::mm(-50.0, -50.0)));
                    if r.range(0, 2) == 0 {
                        s.holes
                            .push(contour(&mut r).translated(Point::mm(-50.0, -50.0)));
                    }
                    PadShape::Custom { shape: s }
                } else {
                    PadShape::Simple {
                        kind,
                        size_x: mm(r.pick(&sizes)),
                        size_y: mm(r.pick(&sizes)),
                        offset: Point::new(r.coord(-1.0, 1.0), 0),
                    }
                };
                let at = pt(&mut r);
                let n = net(&mut r);
                let name = r.range(0, 5).to_string();
                if r.range(0, 2) == 0 {
                    let l = Layer::Copper(r.pick(&[0, copper - 1]));
                    b.add_smd_pad(c, &name, at, l, shape, n);
                } else {
                    let d = mm(r.pick(&sizes));
                    let kind = match r.range(0, 3) {
                        0 => HoleKind::Round,
                        1 => HoleKind::Square,
                        _ => HoleKind::Slot {
                            length: mm(r.pick(&sizes)),
                            rotation: r.range(0, 360) as f64,
                        },
                    };
                    let hole = Hole {
                        diameter: d,
                        kind,
                        plated: r.range(0, 3) != 0,
                        offset: Point::new(r.coord(-0.5, 0.5), 0),
                        tol_plus: 0,
                        tol_minus: 0,
                    };
                    b.add_th_pad(c, &name, at, shape, hole, n);
                }
            }
            6 => {
                let at = pt(&mut r);
                let (d, h) = (mm(r.pick(&sizes)), mm(r.pick(&sizes)));
                let (f, t) = (r.range(0, 8) as u8, r.range(0, 8) as u8);
                let n = net(&mut r);
                b.add_via_span(at, d, h, f, t, n);
            }
            7 => {
                let at = pt(&mut r);
                let l = layers(&mut r, copper);
                let txt = r.pick(&[
                    "",
                    "R1",
                    "\u{00b5}F \u{2126}",
                    "a\u{0}b",
                    "X\nY",
                    "\u{4e2d}",
                ]);
                let id = b.add_text(l, at, w, txt);
                if r.range(0, 3) == 0 {
                    let kind = r.pick(&["Code39", "Code128", "QR", ""]);
                    let sw = mm(r.pick(&sizes));
                    let tm = b.text_mut(id).unwrap();
                    tm.font = tr_model::Font::Barcode { kind: kind.into() };
                    tm.stroke_width = sw;
                    tm.rotation = r.range(-720, 720) as f64;
                    if r.range(0, 2) == 0 {
                        let v = |r: &mut Rng| mm(r.pick(&sizes)) * r.range(-1, 3);
                        tm.barcode = Some(tr_model::BarcodeParams {
                            module_width: Some(v(&mut r)),
                            full_width: Some(v(&mut r)),
                            full_height: Some(v(&mut r)),
                            margin: (v(&mut r), v(&mut r)),
                            inverted: r.range(0, 2) == 0,
                            show_text: r.range(0, 2) == 0,
                            render: if r.range(0, 2) == 0 {
                                tr_model::BarcodeRender::ByFullWidth
                            } else {
                                tr_model::BarcodeRender::ByMinWidth
                            },
                        });
                    }
                }
            }
            _ => {
                let c = contour(&mut r);
                let l = Layer::Copper(r.range(0, copper as i64) as u8);
                let n = net(&mut r);
                b.add_polygon("P", l, c, n, PourSettings::default());
            }
        }
    }
    b.build()
}

/// Seed range from `var` (`<from>..<to>`), else `default` – opt-in long fuzz campaigns.
fn seed_range(var: &str, default: std::ops::Range<u64>) -> std::ops::Range<u64> {
    std::env::var(var)
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once("..")?;
            Some(a.trim().parse::<u64>().ok()?..b.trim().parse::<u64>().ok()?)
        })
        .unwrap_or(default)
}

#[test]
fn garbage_boards_no_panic_and_lint_clean() {
    let mut problems = Vec::new();
    // Opt-in long campaign: `TR_OUT_FUZZ_SEEDS=<from>..<to>` (release mode recommended).
    for seed in seed_range("TR_OUT_FUZZ_SEEDS", 0..60) {
        let board = garbage(seed);
        let files = match catch_unwind(AssertUnwindSafe(|| package(&board))) {
            Ok(f) => f,
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                problems.push(format!("seed {seed}: panicked: {msg}"));
                continue;
            }
        };
        for f in &files {
            let n = format!("seed {seed}/{}", f.name);
            if f.name.ends_with(".gbr") {
                problems.extend(lint_gerber(&n, &f.bytes));
            } else if f.name.ends_with(".drl") {
                problems.extend(lint_excellon(&n, &f.bytes));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The same garbage boards through the independent readers (fewer seeds: a python start per board).
#[test]
fn garbage_boards_independent_readers() {
    if !have("python3", &["-I", "-c", "import gerbonara"]) {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        return;
    }
    let mut problems = Vec::new();
    // Opt-in: `TR_OUT_FUZZ_READER_SEEDS=<from>..<to>` (one python start per board).
    for seed in seed_range("TR_OUT_FUZZ_READER_SEEDS", 0..12) {
        let dir = tmp(&format!("garbage{seed}"));
        for f in package(&garbage(seed)) {
            std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/edge_check.py");
        let o = Command::new("python3")
            .arg("-I")
            .arg(script)
            .arg(&dir)
            .output()
            .unwrap();
        if !o.status.success() {
            problems.push(format!(
                "seed {seed}:\n{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
