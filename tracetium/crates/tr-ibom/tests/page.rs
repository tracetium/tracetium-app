//! The page of the interactive bill of materials: what its data says, checked against the board itself and against the
//! ordinary bill of materials. What the script does with it in a browser is checked by `page_check.cjs`.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use tr_ibom::{interactive_bom, BomVariant, PageInfo};
use tr_model::{Board, BoardBuilder, Coord, Layer, PadShape, Point, Rect, Side};
use tr_out::assembly::{bom_csv, Variant};

const INFO: PageInfo = PageInfo {
    project: "Demo",
    board: "Main",
    program: "Tracetium test",
};

fn page(board: &Board, variants: &[BomVariant]) -> String {
    let f = interactive_bom(board, variants, 0, &INFO, "Main.html".into());
    String::from_utf8(f.bytes).unwrap()
}

fn data(html: &str) -> Value {
    let (_, rest) = html
        .split_once("<script type=\"application/json\" id=\"data\">")
        .unwrap();
    serde_json::from_str(rest.split_once("</script>").unwrap().0).unwrap()
}

fn as_designed(board: &Board) -> [BomVariant<'_>; 1] {
    [BomVariant {
        name: "[No Variations]",
        board,
        fitted: Variant::default(),
    }]
}

fn mm(v: f64) -> Coord {
    tr_model::units::mm(v)
}

/// Points along SVG path data (M, L, A, Z), arcs in small steps after the formulas of the SVG specification – written
/// for this test, it shares nothing with the code that makes the paths. One list per closed figure.
fn outline_points(d: &str) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    let spaced: String = d
        .chars()
        .flat_map(|c| match c {
            'M' | 'L' | 'A' | 'Z' => vec![' ', c, ' '],
            c => vec![c],
        })
        .collect();
    let mut words = spaced.split_whitespace();
    while let Some(cmd) = words.next() {
        let mut n = || words.next().unwrap().parse::<f64>().unwrap();
        match cmd {
            "M" => out.push(vec![(n(), n())]),
            "L" => out.last_mut().unwrap().push((n(), n())),
            "Z" => {}
            "A" => {
                let (r, _, _, large, sweep) = (n(), n(), n(), n() == 1.0, n() == 1.0);
                let b = (n(), n());
                let pts = out.last_mut().unwrap();
                let a = *pts.last().unwrap();
                // centre: on the perpendicular through the middle of the chord
                let (mx, my) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let (hx, hy) = ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0);
                let half = hx.hypot(hy);
                let k = (r * r - half * half).max(0.0).sqrt() / half;
                let k = if large == sweep { -k } else { k };
                let c = (mx - k * hy, my + k * hx);
                let start = (a.1 - c.1).atan2(a.0 - c.0);
                let mut turn = (b.1 - c.1).atan2(b.0 - c.0) - start;
                if sweep && turn <= 0.0 {
                    turn += std::f64::consts::TAU;
                } else if !sweep && turn >= 0.0 {
                    turn -= std::f64::consts::TAU;
                }
                let r = (a.0 - c.0).hypot(a.1 - c.1);
                for i in 1..=90 {
                    let t = start + turn * f64::from(i) / 90.0;
                    pts.push((c.0 + r * t.cos(), c.1 + r * t.sin()));
                }
            }
            other => panic!("unknown command {other}"),
        }
    }
    out
}

fn area(pts: &[(f64, f64)]) -> f64 {
    (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

fn extent(figures: &[Vec<(f64, f64)>]) -> [f64; 4] {
    figures.iter().flatten().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[a, b, c, d], p| [a.min(p.0), b.min(p.1), c.max(p.0), d.max(p.1)],
    )
}

/// Quantity per value, footprint and fitted, counted from the lines of the ordinary CSV file.
fn counts_of_csv(csv: &[u8]) -> BTreeMap<(String, String, bool), u64> {
    let text = String::from_utf8(csv.to_vec()).unwrap();
    let mut rows = text.trim_start_matches('\u{feff}').lines().map(|l| {
        // the test boards have no quotes inside a field
        let mut fields = vec![String::new()];
        let mut quoted = false;
        for c in l.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => fields.push(String::new()),
                c => fields.last_mut().unwrap().push(c),
            }
        }
        fields
    });
    let head = rows.next().unwrap();
    let col = |name: &str| {
        head.iter()
            .position(|h| h == name)
            .unwrap_or_else(|| panic!("{name} in {head:?}"))
    };
    let (q, v, f, y) = (
        col("Quantity"),
        col("Value"),
        col("Footprint"),
        col("Fitted"),
    );
    let mut out = BTreeMap::new();
    for r in rows {
        let key = (r[v].clone(), r[f].clone(), r[y] == "Yes");
        *out.entry(key).or_default() += r[q].parse::<u64>().unwrap();
    }
    out
}

fn counts_of_page(variant: &Value) -> BTreeMap<(String, String, bool), u64> {
    let mut out = BTreeMap::new();
    for l in variant["lines"].as_array().unwrap() {
        let text = |k: &str| l[k].as_str().unwrap().to_string();
        let key = (text("value"), text("footprint"), l["fitted"] == true);
        let n = l["parts"].as_array().unwrap().len() as u64;
        assert!(out.insert(key.clone(), n).is_none(), "one line for {key:?}");
    }
    out
}

#[test]
fn counts_are_those_of_the_ordinary_bill_of_materials() {
    let (board, variant) = tr_out::synth::synth_board_variant(7, 4, 3000);
    let mut b = BoardBuilder::from_board(board);
    // parts of one value and footprint, but with different parameters: two lines there, one here
    let ids: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    for id in ids.iter().step_by(5) {
        let c = b.component_mut(*id).unwrap();
        c.parameters.insert("MPN".into(), "OTHER".into());
    }
    b.component_mut(ids[1]).unwrap().kind = tr_model::ComponentKind::Graphical;
    let board = b.build();
    assert!(!variant.not_fitted.is_empty());
    let all = Variant::default();
    let html = page(
        &board,
        &[
            BomVariant {
                name: "All",
                board: &board,
                fitted: all.clone(),
            },
            BomVariant {
                name: "Some",
                board: &board,
                fitted: variant.clone(),
            },
        ],
    );
    let d = data(&html);
    for (i, v) in [&all, &variant].into_iter().enumerate() {
        let want = counts_of_csv(&bom_csv(&board, v));
        assert!(want.len() > 5);
        assert_eq!(counts_of_page(&d["variants"][i]), want);
    }
    let not_fitted = |i: usize| {
        let lines = d["variants"][i]["lines"].as_array().unwrap();
        lines.iter().any(|l| l["fitted"] == false)
    };
    assert!(!not_fitted(0) && not_fitted(1));
}

#[test]
fn every_line_points_at_its_own_parts_of_the_board() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    // two parts with one name (a copied board), one of them with another value
    for (name, value, x) in [("R1", "1k", 1.0), ("R1", "2k", 2.0), ("R1", "1k", 3.0)] {
        let c = b.add_component(name, "R0603", Point::mm(x, 0.0), 0.0, Side::Top);
        b.component_mut(c).unwrap().comment = value.into();
    }
    let board = b.build();
    // the fourth part exists only in the schematic
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_component("X9", "MODULE", Point::ORIGIN, 0.0, Side::Top);
    let with_schematic = b.build();
    let d = data(&page(&board, &as_designed(&with_schematic)));
    let mut seen = BTreeSet::new();
    for l in d["variants"][0]["lines"].as_array().unwrap() {
        for p in l["parts"].as_array().unwrap() {
            let Some(i) = p[1].as_u64() else {
                assert_eq!(p[0], "X9");
                continue;
            };
            let c = board.components().iter().nth(i as usize).unwrap();
            assert_eq!(p[0], c.designator.as_str());
            assert_eq!(l["value"], c.comment.as_str());
            assert!(seen.insert(i));
        }
    }
    assert_eq!(seen.len(), 3);
    assert_eq!(d["parts"].as_array().unwrap().len(), 3);
}

#[test]
fn texts_of_the_design_cannot_leave_their_place() {
    let hostile = "</script><img src=x onerror=alert(1)><!--<script>\"'&\u{2028}\u{0}";
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = b.add_component(hostile, hostile, Point::ORIGIN, 0.0, Side::Top);
    {
        let c = b.component_mut(c).unwrap();
        c.comment = hostile.into();
        c.parameters.insert(hostile.into(), hostile.into());
    }
    let board = b.build();
    let info = PageInfo {
        project: hostile,
        board: hostile,
        program: "Tracetium test",
    };
    let variants = [BomVariant {
        name: hostile,
        board: &board,
        fitted: Variant::default(),
    }];
    let f = interactive_bom(&board, &variants, 9, &info, "x.html".into());
    let html = String::from_utf8(f.bytes).unwrap();
    // every `<` of the page belongs to the page's own elements
    let harmless = page(&board, &[]);
    let tags = |s: &str| {
        s.split('<')
            .skip(1)
            .map(|t| t.chars().take(5).collect::<String>())
            .collect::<Vec<_>>()
    };
    assert_eq!(tags(&html), tags(&harmless));
    // and the texts arrive unchanged
    let d = data(&html);
    let line = &d["variants"][0]["lines"][0];
    assert_eq!(line["value"], hostile);
    assert_eq!(line["parts"][0][0], hostile);
    assert_eq!(d["project"], hostile);
    assert_eq!(d["first"], 0, "a variant that is not there");
}

#[test]
fn drawn_pads_have_the_place_size_and_side_of_the_pads() {
    let (board, _) = tr_out::synth::synth_board_variant(3, 4, 2500);
    let d = data(&page(&board, &as_designed(&board)));
    let last = board.copper_count() - 1;
    let mut checked = [0, 0];
    for (c, part) in board
        .components()
        .iter()
        .zip(d["parts"].as_array().unwrap())
    {
        assert_eq!(part["side"], u8::from(c.side == Side::Bottom));
        for (side, layer) in [0, last].into_iter().enumerate() {
            let drawn = outline_points(part["pads"][side].as_str().unwrap());
            let mut want = Rect::EMPTY;
            for p in board.pads_of(c.id) {
                want = want.union(tr_out::assembly::pad_bbox_exact(p, last + 1, [layer]));
            }
            // a mounting hole without a copper ring has a pad in the file, but no copper to draw
            let bare = |p: &tr_model::Pad| p.hole.as_ref().is_some_and(|h| !h.plated);
            if want.is_empty() || board.pads_of(c.id).all(bare) {
                assert!(drawn.is_empty(), "{} {side}", c.designator);
                continue;
            }
            checked[side] += 1;
            let mm = tr_model::units::to_mm;
            let want = [
                mm(want.min.x),
                mm(want.min.y),
                mm(want.max.x),
                mm(want.max.y),
            ];
            for (got, want) in extent(&drawn).into_iter().zip(want) {
                // paths have steps of 0.1 µm: a half circle between two rounded points bulges a few µm less or more
                assert!((got - want).abs() < 0.005, "{} {got} {want}", c.designator);
            }
        }
    }
    assert!(checked[0] > 50 && checked[1] > 20, "{checked:?}");
}

#[test]
fn shapes_that_overlap_add_up_and_the_cutout_stays_open() {
    let (board, _) = tr_out::synth::synth_board_variant(3, 2, 1500);
    let d = data(&page(&board, &as_designed(&board)));
    let outline = outline_points(d["outline"].as_str().unwrap());
    // 200 × 150 mm with corners of 3 mm, and a cutout of 10 × 10 mm turned the other way
    let corners = (4.0 - std::f64::consts::PI) * 9.0;
    let drawn = area(&outline[0]);
    assert!((drawn - (30_000.0 - corners)).abs() < 0.5, "{drawn}");
    assert!((area(&outline[1]) + 100.0).abs() < 0.01);
    assert_eq!(d["extent"], serde_json::json!([0.0, 0.0, 200.0, 150.0]));
    for part in d["parts"].as_array().unwrap() {
        for figure in outline_points(part["outline"].as_str().unwrap()) {
            assert!(area(&figure) > 0.0);
        }
    }
}

#[test]
fn a_curved_edge_does_not_make_the_board_large() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    // 100 × 50 mm, the upper edge an arc of radius 1000 mm that bulges out by 1.25 mm
    let mut c = tr_model::Contour::rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 50.0)));
    let top = c
        .vertices
        .iter()
        .position(|v| v.p == Point::mm(100.0, 50.0));
    let below = 50.0 - (1000.0_f64 * 1000.0 - 50.0 * 50.0).sqrt();
    c.vertices[top.unwrap()].arc = Some(tr_model::ArcEdge {
        center: Point::mm(50.0, below),
        ccw: true,
    });
    b.outline(c);
    let d = data(&page(&b.build(), &[]));
    let extent: Vec<f64> = serde_json::from_value(d["extent"].clone()).unwrap();
    for (got, want) in extent.into_iter().zip([0.0, 0.0, 100.0, 51.2508]) {
        assert!((got - want).abs() < 0.001, "{got} {want}");
    }
}

#[test]
fn pads_without_a_part_are_drawn_and_vias_are_not() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let round = |b: &mut BoardBuilder, x: f64, layer: u8, d: f64| {
        let shape = PadShape::round(mm(d));
        b.add_smd_pad(
            None,
            "F",
            Point::mm(x, 5.0),
            Layer::Copper(layer),
            shape,
            None,
        )
    };
    round(&mut b, 9.0, 0, 1.0);
    round(&mut b, 20.0, 1, 2.0);
    let two_areas = round(&mut b, 30.0, 0, 0.1);
    b.add_via(Point::mm(50.0, 5.0), mm(0.6), mm(0.3), None);
    // a pad of two copper areas: 28 to 29 mm and 31 to 32 mm
    for x in [28.0, 31.0] {
        let area = Rect::new(Point::mm(x, 4.0), Point::mm(x + 1.0, 6.0));
        let shape = tr_model::Shape {
            outer: tr_model::Contour::rect(area),
            holes: vec![],
        };
        let r = b.add_region(Layer::Copper(0), shape, tr_model::RegionKind::Copper, None);
        b.region_mut(r).unwrap().pad = Some(two_areas);
    }
    // no size at all: reported, not silently missing
    round(&mut b, 40.0, 0, 0.0);
    let board = b.build();
    let f = interactive_bom(&board, &[], 0, &INFO, "x.html".into());
    assert_eq!(f.skipped, [("pad with an empty or zero-size shape", 1)]);
    let d = data(&String::from_utf8(f.bytes).unwrap());
    let top = outline_points(d["free"][0].as_str().unwrap());
    assert_eq!(top.len(), 4);
    assert_eq!(extent(&top), [8.5, 4.0, 32.0, 6.0]);
    let bottom = extent(&outline_points(d["free"][1].as_str().unwrap()));
    for (got, want) in bottom.into_iter().zip([19.0, 4.0, 21.0, 6.0]) {
        assert!((got - want).abs() < 0.001, "{bottom:?}");
    }
}

#[test]
fn damaged_pad_rotation_and_hole_size_are_reported_not_drawn() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let ok = b.add_smd_pad(
        None,
        "1",
        Point::mm(5.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        None,
    );
    let turned = b.add_smd_pad(
        None,
        "2",
        Point::mm(10.0, 5.0),
        Layer::Copper(0),
        PadShape::rect(mm(2.0), mm(1.0)),
        None,
    );
    let ring = PadShape::round(mm(2.0));
    let hole = |d: f64| tr_model::Hole::round(mm(d), true);
    let good_th = b.add_th_pad(
        None,
        "3",
        Point::mm(20.0, 5.0),
        ring.clone(),
        hole(1.0),
        None,
    );
    let bad_th = b.add_th_pad(
        None,
        "4",
        Point::mm(30.0, 5.0),
        ring.clone(),
        hole(-1.0),
        None,
    );
    let inf_th = b.add_th_pad(None, "5", Point::mm(40.0, 5.0), ring, hole(1.0), None);
    b.pad_mut(turned).unwrap().rotation = f64::NAN;
    b.pad_mut(inf_th).unwrap().rotation = f64::INFINITY;
    let _ = (ok, good_th, bad_th);
    let board = b.build();
    let f = interactive_bom(&board, &[], 0, &INFO, "x.html".into());
    assert_eq!(
        f.skipped,
        [
            ("pad hole with a zero or negative diameter", 1),
            ("pad with a rotation that is not a finite number", 2),
        ]
    );
    let d = data(&String::from_utf8(f.bytes).unwrap());
    // the two damaged-rotation pads are missing from the copper, the hole of -1 mm is missing from the holes
    let top = outline_points(d["free"][0].as_str().unwrap());
    let xs: Vec<f64> = top
        .iter()
        .map(|f| extent(std::slice::from_ref(f))[0])
        .collect();
    assert_eq!(top.len(), 3, "{xs:?}");
    assert!(
        xs.iter().all(|x| *x < 35.0 && !(9.0..11.5).contains(x)),
        "{xs:?}"
    );
    let holes = d["holes"].as_str().unwrap();
    assert!(!holes.contains("NaN") && !holes.contains("inf"), "{holes}");
    let drawn = outline_points(holes);
    assert_eq!(drawn.len(), 1, "{holes}");
    assert_eq!(extent(&drawn), [19.5, 4.5, 20.5, 5.5]);
}

#[test]
fn a_parameter_says_which_part_has_which_value() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    for (name, maker) in [("R1", "A"), ("R2", "B"), ("R3", "A")] {
        let c = b.add_component(name, "R0603", Point::ORIGIN, 0.0, Side::Top);
        let parameters = &mut b.component_mut(c).unwrap().parameters;
        parameters.insert("Maker".into(), maker.into());
        parameters.insert("Power".into(), "0.1 W".into());
    }
    let board = b.build();
    let d = data(&page(&board, &as_designed(&board)));
    let want = serde_json::json!([
        ["Maker", [["A", ["R1", "R3"]], ["B", ["R2"]]]],
        ["Power", [["0.1 W"]]]
    ]);
    assert_eq!(d["variants"][0]["lines"][0]["params"], want);
}

#[test]
fn a_board_without_outline_and_parts_still_gives_a_page() {
    let board = BoardBuilder::new(2, mm(1.6)).build();
    let d = data(&page(&board, &as_designed(&board)));
    assert_eq!(d["variants"][0]["lines"], serde_json::json!([]));
    // no pads, no body: the part gets a small place to click
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.add_component("FID1", "", Point::mm(4.0, 5.0), 0.0, Side::Bottom);
    let c = b.add_component("TP1", "TP", Point::mm(9.0, 5.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(9.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        None,
    );
    let board = b.build();
    let d = data(&page(&board, &as_designed(&board)));
    assert_eq!(
        d["parts"][0]["box"],
        serde_json::json!([3.5, 4.5, 4.5, 5.5])
    );
    assert_eq!(d["parts"][1]["pads"][1], "");
}

#[test]
fn a_large_board_stays_a_small_file() {
    let (board, variant) = tr_out::synth::synth_board_variant(11, 4, 60_000);
    let v = [BomVariant {
        name: "Some",
        board: &board,
        fitted: variant,
    }];
    let html = page(&board, &v);
    let parts = data(&html)["parts"].as_array().unwrap().len();
    assert!(parts > 2000, "{parts}");
    assert!(html.len() < 20_000_000, "{} bytes", html.len());
    assert_eq!(html, page(&board, &v), "the same board gives the same file");
    // for the check in a browser (tests/page_check.cjs)
    if let Some(dir) = std::env::var_os("TRACETIUM_IBOM_PAGES") {
        std::fs::write(std::path::Path::new(&dir).join("large.html"), html).unwrap();
    }
}

/// The small board of the check in a browser: three resistors and a chip on top, a capacitor below on the right.
#[test]
fn a_small_board_for_the_browser() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(40.0, 20.0)));
    let mut part = |name: &str, value: &str, x: f64, side: Side| {
        let at = Point::mm(x, 10.0);
        let c = b.add_component(name, "CHIP", at, 0.0, side);
        b.component_mut(c).unwrap().comment = value.into();
        for (pad, dx) in [("1", -1.0), ("2", 1.0)] {
            let layer = Layer::Copper(u8::from(side == Side::Bottom));
            let shape = PadShape::rect(mm(1.0), mm(1.5));
            b.add_smd_pad(Some(c), pad, at + Point::mm(dx, 0.0), layer, shape, None);
        }
        c
    };
    for (i, name) in ["R1", "R2", "R3"].into_iter().enumerate() {
        part(name, "10k", 4.0 + 5.0 * i as f64, Side::Top);
    }
    part("U1", "MCU", 22.0, Side::Top);
    let c1 = part("C1", "100n", 34.0, Side::Bottom);
    let parameters = &mut b.component_mut(c1).unwrap().parameters;
    parameters.insert("Maker".into(), "Capacitor Maker".into());
    let board = b.build();
    let info = PageInfo {
        project: "Demo",
        board: "</script><img src=x onerror=alert(1)>",
        program: "Tracetium test",
    };
    let variants = [
        BomVariant {
            name: "[No Variations]",
            board: &board,
            fitted: Variant::default(),
        },
        BomVariant {
            name: "Without U1",
            board: &board,
            fitted: Variant {
                not_fitted: BTreeSet::from(["U1".to_string()]),
            },
        },
    ];
    let f = interactive_bom(&board, &variants, 0, &info, "small.html".into());
    let html = String::from_utf8(f.bytes).unwrap();
    // below, C1 is drawn on the side of its pads and nowhere else
    let c1 = &data(&html)["parts"][4];
    assert_eq!(c1["pads"][0], "");
    assert_ne!(c1["pads"][1], "");
    if let Some(dir) = std::env::var_os("TRACETIUM_IBOM_PAGES") {
        std::fs::write(std::path::Path::new(&dir).join("small.html"), html).unwrap();
    }
}
