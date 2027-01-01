//! Board Outline Clearance has a distance per object kind, separately for the outline and for a cut-out, and checks
//! the silkscreen as well (all measured in RefEDA 26.10.1).
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState, Violation};
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Coord, Layer, PadShape, Point, PourSettings, Rect, RegionKind,
    RuleKind, RuleType, Scope, Shape, Side,
};

const TOP: Layer = Layer::Copper(0);
const SILK: Layer = Layer::Overlay(Side::Top);

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(at(x0, y0), at(x1, y1)))
}

/// A board of 2000 x 2000 mil with a cut-out from (1000, 800) to (1200, 1200) and one rule: 10 mil and `cells`, given
/// as in a file. `GAP` holds a value that would report everything.
fn board(generic: &str, cells: &str) -> BoardBuilder {
    let mut b = Board::builder(2, mil(63.0));
    b.outline(rect(0.0, 0.0, 2000.0, 2000.0));
    b.add_cutout(rect(1000.0, 800.0, 1200.0, 1200.0));
    let keys = [
        ("RULEKIND", "BoardOutlineClearance"),
        ("SCOPE1EXPRESSION", "All"),
        ("SCOPE2EXPRESSION", "All"),
        ("NAME", "Edge"),
        ("ENABLED", "TRUE"),
        ("PRIORITY", "1"),
        ("GAP", "900mil"),
        ("GENERICCLEARANCE", generic),
        ("OBJECTCLEARANCES", cells),
    ];
    let raw = keys.map(|(k, v)| (k.to_string(), v.to_string()));
    b.add_rule_record(None, raw.to_vec());
    b
}

/// What the batch check finds; the check while editing must find the same.
fn found(b: BoardBuilder) -> Vec<Violation> {
    let b = b.build();
    let types: BTreeSet<RuleType> = [RuleType::BoardOutlineClearance].into();
    let mut online = OnlineState::new(&b, &types).violations();
    let o = BatchOptions {
        types,
        ..BatchOptions::default()
    };
    let mut batch = run_batch(&b, &o, &AtomicBool::new(false), &mut |_| {}).violations;
    let key = |v: &Violation| (v.message.clone(), v.actual, v.required);
    online.sort_by_key(key);
    batch.sort_by_key(key);
    assert_eq!(
        online.iter().map(key).collect::<Vec<_>>(),
        batch.iter().map(key).collect::<Vec<_>>()
    );
    batch
}

/// An object of the kind whose copper or ink begins 20 mil right of `x` in the height of the cut-out.
fn put(b: &mut BoardBuilder, kind: &str, layer: Layer, x: f64) {
    let (l, y) = (x + 20.0, 1000.0);
    match kind {
        "Track" => {
            b.add_track(layer, at(l + 5.0, y), at(l + 90.0, y), mil(10.0), None);
        }
        "Arc" => {
            b.add_arc(
                layer,
                at(l + 35.0, y),
                mil(30.0),
                0.0,
                360.0,
                mil(10.0),
                None,
            );
        }
        "SMDPad" => {
            let size = PadShape::round(mil(60.0));
            b.add_smd_pad(None, "1", at(l + 30.0, y), layer, size, None);
        }
        "THPad" => {
            let size = PadShape::round(mil(60.0));
            let hole = tr_model::Hole::round(mil(30.0), true);
            b.add_th_pad(None, "1", at(l + 30.0, y), size, hole, None);
        }
        "Via" => {
            b.add_via(at(l + 15.0, y), mil(30.0), mil(15.0), None);
        }
        "Fill" => {
            b.add_fill(layer, at(l, y), at(l + 50.0, y + 50.0), 0.0, None);
        }
        "Region" => {
            let shape = Shape::new(rect(l, y, l + 50.0, y + 50.0));
            b.add_region(layer, shape, RegionKind::Copper, None);
        }
        _ => unreachable!("{kind}"),
    }
}

const KINDS: [&str; 7] = ["Track", "Arc", "SMDPad", "THPad", "Via", "Fill", "Region"];

/// The limit and the distance of every row, in mil.
fn values(v: &[Violation]) -> Vec<(f64, f64)> {
    let mil = |c: Option<Coord>| (c.unwrap() as f64 / mil(1.0) as f64 * 1000.0).round() / 1000.0;
    let pair = |v: &Violation| (mil(v.required), mil(v.actual));
    let mut v: Vec<_> = v.iter().map(pair).collect();
    // a pad or via with a hole has a row per layer
    v.dedup();
    v
}

/// (outline, cut-out) rows of an object of the kind 20 mil from each.
fn rows(kind: &str, layer: Layer, generic: &str, cells: &str) -> [Vec<(f64, f64)>; 2] {
    [0.0, 1200.0].map(|x| {
        let mut b = board(generic, cells);
        put(&mut b, kind, layer, x);
        values(&found(b))
    })
}

#[test]
fn every_kind_has_its_own_distance_from_the_outline_and_from_a_cutout() {
    for kind in KINDS {
        let layers = match kind {
            "Track" | "Arc" | "Fill" | "Region" => vec![TOP, SILK],
            _ => vec![TOP],
        };
        for layer in layers {
            let ask = |generic, cells: &str| rows(kind, layer, generic, cells);
            let cell = |edge, v| format!("ClearanceObj_{kind}-ClearanceObj_{edge}Edge:{v}");
            let none = || vec![];
            assert_eq!(ask("10mil", ""), [none(), none()], "{kind} {layer:?}");
            let (o, c) = (cell("Outline", 250000), cell("Cutout", 300000));
            assert_eq!(
                ask("10mil", &o),
                [vec![(25.0, 20.0)], none()],
                "{kind} {layer:?}"
            );
            assert_eq!(
                ask("10mil", &c),
                [none(), vec![(30.0, 20.0)]],
                "{kind} {layer:?}"
            );
            // the value of another kind and the general one for a kind without a cell
            let other = if kind == "Via" { "Track" } else { "Via" };
            let o = format!("ClearanceObj_{other}-ClearanceObj_OutlineEdge:250000");
            assert_eq!(ask("10mil", &o), [none(), none()], "{kind} {layer:?}");
            let all = [vec![(25.0, 20.0)], vec![(25.0, 20.0)]];
            assert_eq!(ask("25mil", ""), all, "{kind} {layer:?}");
            assert_eq!(
                ask("25mil", &cell("Cutout", 0)),
                [vec![(25.0, 20.0)], none()],
                "{kind} {layer:?}"
            );
        }
    }
}

#[test]
fn zero_switches_a_kind_off_even_outside_the_board_and_in_a_cutout() {
    for (x, edge) in [(2100.0, "Outline"), (1050.0, "Cutout")] {
        for (layer, value, n) in [(TOP, 0, 0), (TOP, 1, 1), (SILK, 0, 0), (SILK, 1, 1)] {
            let cells = format!("ClearanceObj_Track-ClearanceObj_{edge}Edge:{value}");
            let mut b = board("10mil", &cells);
            put(&mut b, "Track", layer, x);
            let v = found(b);
            assert_eq!(v.len(), n, "{edge} {layer:?} {value}");
            assert!(v.iter().all(|v| v.actual == Some(0)));
        }
    }
}

#[test]
fn only_copper_and_the_silkscreen_are_checked() {
    let others = [
        Layer::SolderMask(Side::Top),
        Layer::Paste(Side::Top),
        Layer::Mechanical(1),
    ];
    for layer in others {
        assert_eq!(rows("Track", layer, "25mil", ""), [vec![], vec![]]);
    }
}

/// RefEDA takes the whole stroke width of a text off the distance of its centre line, not half of it (measured: 24 mil
/// for a stroke of 6 mil whose centre line is 30 mil from the edge).
#[test]
fn a_text_counts_with_its_whole_stroke_width() {
    for layer in [TOP, SILK] {
        for (width, generic, rows) in [(6.0, "25mil", 1), (6.0, "24mil", 0), (4.0, "25mil", 0)] {
            let mut b = board(generic, "");
            let t = b.add_text(layer, at(0.0, 1000.0), mil(60.0), "I");
            b.text_mut(t).unwrap().stroke_width = mil(width);
            // put the leftmost centre line 30 mil from the outline
            let nm = tr_out::geom::nm;
            let origin = tr_out::geom::pt(at(0.0, 1000.0));
            let laid = tr_out::font::layout("I", origin, nm(mil(60.0)), nm(mil(width)), 0.0, false);
            let left = laid.strokes.iter().flatten().map(|p| p.x).min().unwrap();
            b.text_mut(t).unwrap().position.x = mil(30.0) - left * 100;
            let v = values(&found(b));
            assert_eq!(v.len(), rows, "{layer:?} {width} {generic}");
            assert!(v.iter().all(|v| (v.1 - 24.0).abs() < 0.001), "{v:?}");
        }
    }
}

/// The poured copper of a polygon has the values of the kind "Poly", not those of a region, and a new pour keeps
/// them: another one from the outline than from the cut-out.
#[test]
fn a_polygon_keeps_the_values_of_its_kind() {
    let cells = "ClearanceObj_Poly-ClearanceObj_OutlineEdge:250000;\
                 ClearanceObj_Poly-ClearanceObj_CutoutEdge:400000;\
                 ClearanceObj_Region-ClearanceObj_OutlineEdge:900000";
    let build = |cells: &str| {
        let mut b = board("10mil", cells);
        let net = b.net("GND");
        let settings = PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        };
        let all = rect(0.0, 0.0, 2000.0, 2000.0);
        let id = b.add_polygon("P", TOP, all, Some(net), settings);
        (b, id)
    };
    let (mut b, id) = build(cells);
    let clearance = tr_geom::model::ModelClearance::new(b.board());
    let mut g = tr_geom::model::from_model(b.board());
    tr_geom::model::pour_all(&mut g, &mut b, &clearance);
    let fill = b.board().polygon(id).unwrap().fill.clone().unwrap();
    // the copper on the line through the middle: from 25 mil of the outline to 40 mil of the cut-out
    let xs = |c: &Contour| -> Vec<f64> {
        let points = c.vertices.iter().map(|v| v.p);
        points.map(|p| p.x as f64 / mil(1.0) as f64).collect()
    };
    let least = |v: Vec<f64>| v.into_iter().fold(f64::MAX, f64::min);
    let outer = least(fill.iter().flat_map(|s| xs(&s.outer)).collect());
    let hole = least(fill.iter().flat_map(|s| &s.holes).flat_map(xs).collect());
    assert!((25.0..26.0).contains(&outer), "{outer}");
    assert!((959.0..960.0).contains(&hole), "{hole}");
    assert!(found(b).is_empty());
    // the same copper under a rule that asks for more from the outline
    let (mut b, id) = build(&cells.replace("Edge:250000", "Edge:300000"));
    b.polygon_mut(id).unwrap().fill = Some(fill);
    let v = values(&found(b));
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].0, 30.0);
}

/// Texts on copper are checked under every rule, also with a limit of their own.
#[test]
fn a_text_on_copper_is_checked() {
    let cells = "ClearanceObj_Text-ClearanceObj_OutlineEdge:1000000";
    for (cells, n) in [("", 0), (cells, 1)] {
        for layer in [TOP, Layer::Copper(1), SILK] {
            let mut b = board("10mil", cells);
            b.add_text(layer, at(40.0, 1000.0), mil(60.0), "I");
            assert_eq!(found(b).len(), n, "{layer:?} {cells}");
        }
    }
    let mut b = Board::builder(2, mil(63.0));
    b.outline(rect(0.0, 0.0, 2000.0, 2000.0));
    let kind = RuleKind::BoardOutlineClearance { gap: mil(100.0) };
    b.add_rule("Edge", 1, Scope::All, Scope::All, kind);
    b.add_text(TOP, at(40.0, 1000.0), mil(60.0), "I");
    assert_eq!(found(b).len(), 1);
}

/// A rule without values per kind – made in code or read from another format – is for copper alone.
#[test]
fn a_plain_rule_does_not_ask_the_silkscreen() {
    for (layer, n) in [(TOP, 1), (SILK, 0)] {
        let mut b = Board::builder(2, mil(63.0));
        b.outline(rect(0.0, 0.0, 2000.0, 2000.0));
        let kind = RuleKind::BoardOutlineClearance { gap: mil(25.0) };
        b.add_rule("Edge", 1, Scope::All, Scope::All, kind);
        put(&mut b, "Track", layer, 0.0);
        assert_eq!(found(b).len(), n, "{layer:?}");
    }
}

/// A non-plated 20/20 pad is a THPad for this check (measured 2026-12-25), even without a copper land.
#[test]
fn non_plated_holes_keep_the_through_pad_edge_clearance() {
    let cells = "ClearanceObj_THPad-ClearanceObj_OutlineEdge:140000;\
                 ClearanceObj_THPad-ClearanceObj_CutoutEdge:240000";
    for land in [20.0, 0.0] {
        for (x, required, actual) in [
            (15.0, 14.0, 5.0),
            (985.0, 24.0, 5.0),
            (-5.0, 14.0, 0.0),
            (-40.0, 14.0, 0.0),
            (1015.0, 24.0, 0.0),
        ] {
            let mut b = board("1mil", cells);
            b.add_th_pad(
                None,
                "1",
                at(x, 1000.0),
                PadShape::round(mil(land)),
                tr_model::Hole::round(mil(20.0), false),
                None,
            );
            let v = found(b);
            assert_eq!(v.len(), 2, "land {land}, x {x}: {v:?}");
            assert_eq!(values(&v), vec![(required, actual)], "land {land}, x {x}");
        }
    }
}

fn edge_scope(b: &mut BoardBuilder, query: &str) {
    let id = b.board().rules().iter().next().unwrap().id;
    assert!(b.set_rule_param(id, "SCOPE1EXPRESSION", query));
}

fn polygon(b: &mut BoardBuilder, outline: Contour) -> tr_model::PolygonId {
    b.add_polygon(
        "P",
        TOP,
        outline,
        None,
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    )
}

fn repour(b: &mut BoardBuilder) {
    let rule = tr_geom::model::ModelClearance::new(b.board());
    let mut g = tr_geom::model::from_model(b.board());
    tr_geom::model::pour_all(&mut g, b, &rule);
}

#[test]
fn poured_copper_matches_polygon_scopes_instead_of_region_scopes() {
    let cells = "ClearanceObj_Poly-ClearanceObj_OutlineEdge:300000";
    let mut b = board("10mil", cells);
    edge_scope(&mut b, "IsPolygon");
    b.add_rule(
        "AllEdge",
        2,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: mil(10.0) },
    );
    let id = polygon(&mut b, rect(20.0, 500.0, 800.0, 1500.0));
    b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(rect(20.0, 500.0, 800.0, 1500.0))]);
    let v = found(b);
    assert_eq!(values(&v), vec![(30.0, 20.0)]);
    assert_eq!(v[0].rule_name, "Edge");

    // A region-only rule must not reject freshly poured polygon copper.
    let mut b = board("50mil", "");
    edge_scope(&mut b, "IsRegion");
    b.add_rule(
        "AllEdge",
        2,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: mil(10.0) },
    );
    polygon(&mut b, rect(0.0, 500.0, 800.0, 1500.0));
    repour(&mut b);
    assert!(found(b).is_empty());
}

#[test]
fn the_pour_view_preserves_scoped_rule_records_and_edge_cells() {
    use tr_model::edge_clearance::EdgeGaps;
    let cells = "ClearanceObj_Poly-ClearanceObj_OutlineEdge:250000;\
                 ClearanceObj_Poly-ClearanceObj_CutoutEdge:400000";
    let mut b = board("10mil", cells);
    edge_scope(&mut b, "IsPoly");
    let original = b.board().rules().iter().next().unwrap().clone();
    let view = tr_check::pour_view(b.board());
    assert_eq!(
        tr_geom::model::edge_clearance_for(&view, None, TOP, Some("Polygon")),
        EdgeGaps {
            outline: Some(mil(25.0)),
            cutout: Some(mil(40.0)),
        }
    );
    let rule = view.rules().iter().next().unwrap();
    assert_eq!(rule.raw, original.raw);
    assert_eq!(rule.id, original.id);
    assert_eq!(rule.scope1, original.scope1);
    let mut b = BoardBuilder::from_board(view);
    polygon(&mut b, rect(0.0, 0.0, 2000.0, 2000.0));
    repour(&mut b);
    assert!(found(b).is_empty());
}

#[test]
fn unmatched_copper_has_no_active_edge_constraint() {
    use tr_model::edge_clearance::EdgeGaps;
    let mut b = board("10mil", "");
    edge_scope(&mut b, "InNet('NET_A')");
    let other = b.net("NET_B");
    for layer in [TOP, SILK] {
        b.add_track(
            layer,
            at(-100.0, 900.0),
            at(-100.0, 1100.0),
            mil(10.0),
            Some(other),
        );
    }
    b.add_text(TOP, at(-200.0, 1000.0), mil(60.0), "I");
    assert_eq!(
        tr_geom::model::edge_clearance_for(b.board(), Some(other), TOP, Some("Track")),
        EdgeGaps {
            outline: None,
            cutout: None
        }
    );
    assert!(found(b).is_empty());
}

/// Solid-pour edge offsets measured 2026-12-25: disabled outline, general/cell fallbacks and the cut-out maximum.
#[test]
fn pours_disable_outline_clipping_and_keep_the_larger_cutout_clearance() {
    for (outline, cutout, generic, clearance, pair, outer_gap, hole_gap) in [
        (Some(44), Some(0), 13, 12, None, Some(44.380), 12.235),
        (Some(0), Some(46), 13, 12, None, None, 46.397),
        (Some(44), Some(46), 13, 90, None, Some(44.380), 90.436),
        (Some(44), Some(46), 13, 12, Some(90), Some(44.380), 90.436),
        (Some(44), None, 13, 17, None, Some(44.380), 17.333),
        (None, None, 0, 12, None, None, 12.235),
        (Some(44), Some(0), 13, 0, None, Some(44.380), 0.0),
        (None, None, 13, 0, None, Some(13.255), 13.255),
    ] {
        let mut cells = Vec::new();
        for (edge, value) in [("Outline", outline), ("Cutout", cutout)] {
            if let Some(value) = value {
                cells.push(format!(
                    "ClearanceObj_Poly-ClearanceObj_{edge}Edge:{}",
                    value * 10000
                ));
            }
        }
        let mut b = board(&format!("{generic}mil"), &cells.join(";"));
        let pair = pair.map(|v| format!("ClearanceObj_Poly-ClearanceObj_Region:{}", v * 10000));
        let raw = [
            ("RULEKIND", "Clearance".to_string()),
            ("NAME", "Copper".to_string()),
            ("ENABLED", "TRUE".to_string()),
            ("SCOPE1EXPRESSION", "IsPolygon".to_string()),
            ("SCOPE2EXPRESSION", "IsRegion".to_string()),
            ("GENERICCLEARANCE", format!("{clearance}mil")),
            ("GAP", "900mil".to_string()),
            ("OBJECTCLEARANCES", pair.unwrap_or_default()),
        ];
        b.add_rule_record(
            None,
            raw.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        );
        let id = polygon(&mut b, rect(-100.0, -100.0, 2100.0, 2100.0));
        let p = b.board().polygon(id).unwrap();
        let zone = tr_geom::model::zone_of(b.board(), p, mil(0.5));
        let fill = tr_geom::model::to_model_shapes(&zone.shapes);
        let least_x = |c: &Contour| c.vertices.iter().map(|v| v.p.x).min().unwrap();
        let outer = fill.iter().map(|s| least_x(&s.outer)).min().unwrap();
        let hole = fill
            .iter()
            .flat_map(|s| &s.holes)
            .map(least_x)
            .min()
            .unwrap();
        let outer = outer as f64 / mil(1.0) as f64;
        let hole_gap_actual = 1000.0 - hole as f64 / mil(1.0) as f64;
        assert!(
            (outer - outer_gap.unwrap_or(-100.0)).abs() < 0.01,
            "outline {outline:?}, cutout {cutout:?}, generic {generic}: outer {outer}"
        );
        assert!(
            (hole_gap_actual - hole_gap).abs() < 0.01,
            "outline {outline:?}, cutout {cutout:?}, clearance {clearance}: hole {hole_gap_actual}"
        );
    }
}

/// A board cut-out has no net, so same-net rules cannot change its clearance from a polygon.
#[test]
fn same_net_rules_do_not_override_polygon_cutout_clearance() {
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for (record, cell, gap) in [
        (1, None, 12.235),
        (1, Some(17), 17.333),
        (2, None, 12.235),
        (0, None, 10.195),
    ] {
        for same_gap in [0, 50] {
            for netted in [false, true] {
                for reversed in [false, true] {
                    let mut b = board("0mil", "");
                    let raw = [
                        ("RULEKIND", "Clearance".to_string()),
                        ("NAME", "Same net".to_string()),
                        ("ENABLED", "TRUE".to_string()),
                        ("PRIORITY", "1".to_string()),
                        ("NETSCOPE", "SameNet".to_string()),
                        ("SCOPE1EXPRESSION", "All".to_string()),
                        ("SCOPE2EXPRESSION", "All".to_string()),
                        ("GENERICCLEARANCE", format!("{same_gap}mil")),
                        ("GAP", format!("{same_gap}mil")),
                    ];
                    b.add_rule_record(
                        None,
                        raw.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                    );
                    assert!(b.board().rules().iter().any(|r| {
                        r.name == "Same net" && r.net_scope == tr_model::NetScope::SameNet
                    }));
                    let (a, c) = ("IsPolygon And OnLayer('Top Layer')", "IsRegion");
                    let (a, c) = if reversed { (c, a) } else { (a, c) };
                    if record == 1 {
                        let raw = [
                            ("RULEKIND", "Clearance".to_string()),
                            ("NAME", "Different nets".to_string()),
                            ("ENABLED", "TRUE".to_string()),
                            ("PRIORITY", "2".to_string()),
                            ("NETSCOPE", "DifferentNets".to_string()),
                            ("SCOPE1EXPRESSION", a.to_string()),
                            ("SCOPE2EXPRESSION", c.to_string()),
                            ("GENERICCLEARANCE", "12mil".to_string()),
                            ("GAP", "900mil".to_string()),
                            (
                                "OBJECTCLEARANCES",
                                cell.map(|v| {
                                    format!("ClearanceObj_Poly-ClearanceObj_Region:{}", v * 10000)
                                })
                                .unwrap_or_default(),
                            ),
                        ];
                        b.add_rule_record(
                            None,
                            raw.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                        );
                    } else if record == 2 {
                        b.add_rule(
                            "Different nets",
                            2,
                            Scope::Query(a.into()),
                            Scope::Query(c.into()),
                            RuleKind::Clearance { gap: mil(12.0) },
                        );
                    }
                    let id = polygon(&mut b, rect(-100.0, -100.0, 2100.0, 2100.0));
                    if netted {
                        let net = b.net("GND");
                        b.polygon_mut(id).unwrap().net = Some(net);
                    }
                    let p = b.board().polygon(id).unwrap();
                    let zone = tr_geom::model::zone_of(b.board(), p, mil(0.5));
                    let fill = tr_geom::model::to_model_shapes(&zone.shapes);
                    let hole_x = fill
                        .iter()
                        .flat_map(|s| &s.holes)
                        .flat_map(|c| &c.vertices)
                        .map(|v| v.p.x)
                        .min()
                        .unwrap();
                    actual.push(1000.0 - hole_x as f64 / mil(1.0) as f64);
                    // Recorded 10/12/17 mil offsets, independent of the production rule resolver.
                    expected.push(gap);
                }
            }
        }
    }
    assert!(
        actual
            .iter()
            .zip(&expected)
            .all(|(a, e)| (a - e).abs() < 0.01),
        "actual {actual:?}, expected {expected:?}"
    );
}
