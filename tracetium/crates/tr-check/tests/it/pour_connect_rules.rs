//! Connection rules select the same pad/polygon pair in the Rules editor and in the resulting copper.

use tr_check::{BoardFacts, RuleSet};
use tr_geom::dist::contains_point;
use tr_geom::model::{from_model, poly_of, pour_opts, pour_polygon, ModelClearance};
use tr_geom::shape::{Pt, Shape as GeomShape, MM, UM};
use tr_model::*;

fn scoped_board(n: u8, layer: u8) -> (BoardBuilder, PolygonId, Vec<(ObjectId, Pt)>) {
    let mut b = Board::builder(n, 1600 * UM);
    let mut stack = Stackup::simple(n, 1600 * UM);
    if n > 2 {
        for entry in &mut stack.entries {
            if let StackEntry::Copper { index: 1, name, .. } = entry {
                *name = "Signal Mid".into();
            }
        }
    }
    b.stackup(stack);
    let bounds = Rect::new(Point::new(0, 0), Point::new(32 * MM, 24 * MM));
    b.outline_rect(bounds);
    let net = b.net("DP_P");
    let negative = b.net("DP_N");
    b.add_diff_pair("DP", net, negative);
    let mut lands = Vec::new();
    for (name, x) in [(Some("J2"), 6), (Some("R1"), 16), (None, 26)] {
        let component = name.map(|name| {
            let side = if layer == n - 1 {
                Side::Bottom
            } else {
                Side::Top
            };
            b.add_component(name, "X", Point::new(x * MM, 8 * MM), 0.0, side)
        });
        let smd = b.add_smd_pad(
            component,
            "1",
            Point::new(x * MM, 5 * MM),
            Layer::Copper(layer),
            PadShape::rect(MM, MM),
            Some(net),
        );
        let th = b.add_th_pad(
            component,
            "2",
            Point::new(x * MM, 11 * MM),
            PadShape::round(1600 * UM),
            Hole::round(600 * UM, true),
            Some(net),
        );
        // Each point is 0.1 mm outside its land: copper for Direct, air for NoConnect.
        lands.push((smd.into(), Pt::new(x * MM + 600 * UM, 5 * MM)));
        lands.push((th.into(), Pt::new(x * MM + 900 * UM, 11 * MM)));
    }
    let via = b.add_via(Point::new(16 * MM, 18 * MM), 600 * UM, 300 * UM, Some(net));
    lands.push((via.into(), Pt::new(16 * MM + 400 * UM, 18 * MM)));
    let polygon = b.add_polygon(
        "TARGET",
        Layer::Copper(layer),
        Contour::rect(bounds),
        Some(net),
        PourSettings {
            min_neck: 0,
            remove_dead_copper: false,
            ..Default::default()
        },
    );
    (b, polygon, lands)
}

fn connect_record(b: &mut BoardBuilder, a: &str, z: &str, priority: u32, style: &str) -> RuleId {
    b.add_rule_record(
        None,
        [
            ("RULEKIND", "PolygonConnect".into()),
            ("NAME", format!("connect{priority}")),
            ("PRIORITY", priority.to_string()),
            ("SCOPE1EXPRESSION", a.into()),
            ("SCOPE2EXPRESSION", z.into()),
            ("ENABLED", "TRUE".into()),
            ("CONNECTSTYLE", style.into()),
        ]
        .map(|(k, v)| (k.into(), v))
        .to_vec(),
    )
}

fn check_connections(n: u8, layer: u8, a: &str, z: &str, selected: [bool; 7]) {
    let (mut b, polygon, lands) = scoped_board(n, layer);
    let fallback = connect_record(&mut b, "All", "All", 20, "Direct");
    let specific = connect_record(&mut b, a, z, 1, "NoConnect");
    let board = b.board();
    let facts = BoardFacts::build(board);
    let rules = RuleSet::compile(&facts);
    assert!(rules.issues().is_empty(), "{a} / {z}: {:?}", rules.issues());
    let g = from_model(board);
    let fill = pour_polygon(&g, board, polygon, &ModelClearance::new(board)).unwrap();
    let shapes: Vec<_> = fill
        .iter()
        .map(|s| GeomShape::Polygon(poly_of(s, UM)))
        .collect();
    for ((id, point), selected) in lands.into_iter().zip(selected) {
        let chosen = rules
            .rule_for_pair(
                &RuleType::PolygonConnect,
                facts.index_of(id).unwrap(),
                facts.index_of(polygon).unwrap(),
            )
            .rule
            .unwrap()
            .id;
        let context = format!("{a} / {z}, {n} layers, layer {layer}, object {id:?}");
        assert_eq!(
            chosen,
            if selected { specific } else { fallback },
            "{context}"
        );
        let copper = shapes.iter().any(|s| contains_point(s, point));
        assert_eq!(copper, !selected, "{context}: copper at {point:?}");
    }
}

#[test]
fn component_layer_rules_keep_through_hole_pads_on_multilayer() {
    for (n, layer) in [(2, 0), (2, 1), (4, 0), (4, 1), (4, 3)] {
        for (predicate, smd, th) in [
            ("OnTopLayer", layer == 0, false),
            ("OnBottomLayer", layer == n - 1, false),
            ("OnMultiLayer", false, true),
        ] {
            let scope = format!("InComponent('J2') and {predicate}");
            for (a, z) in [(scope.as_str(), "IsPoly"), ("IsPoly", scope.as_str())] {
                check_connections(n, layer, a, z, [smd, th, false, false, false, false, false]);
            }
        }
    }
}

#[test]
fn free_pad_rules_leave_component_pads_connected() {
    for (a, z) in [
        ("IsFree and IsPad", "IsPoly"),
        ("IsPoly", "IsFree and IsPad"),
    ] {
        check_connections(2, 0, a, z, [false, false, false, false, true, true, false]);
    }
    check_connections(
        2,
        0,
        "not IsFree and IsPad",
        "IsPoly",
        [true, true, true, true, false, false, false],
    );
}

#[test]
fn bottom_layer_rules_identify_the_last_copper_layer() {
    for (n, layer) in [(2, 1), (4, 3)] {
        check_connections(
            n,
            layer,
            "InComponent('J2') and OnBottomLayer",
            "IsPoly",
            [true, false, false, false, false, false, false],
        );
    }
}

#[test]
fn custom_layer_name_rules_use_the_board_stack_name() {
    check_connections(
        4,
        1,
        "InComponent('J2') and OnLayer('Signal Mid')",
        "IsPoly",
        [true, false, false, false, false, false, false],
    );
}

#[test]
fn named_layer_rules_use_the_board_stack_and_the_lands_own_layer() {
    for (n, layer, name) in [
        (2, 0, "Top Layer"),
        (2, 1, "Bottom Layer"),
        (4, 3, "Bottom Layer"),
    ] {
        let scope = format!("InComponent('J2') and OnLayer('{name}')");
        check_connections(
            n,
            layer,
            &scope,
            "IsPoly",
            [true, false, false, false, false, false, false],
        );
        check_connections(
            n,
            layer,
            "InComponent('J2') and OnLayer('Multi-Layer')",
            "IsPoly",
            [false, true, false, false, false, false, false],
        );
    }
}

#[test]
fn polygon_name_rules_select_the_polygon_in_the_connection_pair() {
    for name in ["TARGET", "OTHER"] {
        let polygon = format!("InNamedPolygon('{name}')");
        let selected = name == "TARGET";
        for (a, z) in [
            ("InComponent('J2')", polygon.as_str()),
            (polygon.as_str(), "InComponent('J2')"),
        ] {
            check_connections(
                2,
                0,
                a,
                z,
                [selected, selected, false, false, false, false, false],
            );
        }
    }
}

#[test]
fn differential_pair_rules_reach_only_the_selected_components_lands() {
    for pair in ["DP", "OTHER"] {
        let scope = format!("InComponent('J2') and InDifferentialPair('{pair}')");
        let selected = pair == "DP";
        check_connections(
            2,
            0,
            &scope,
            "IsPoly",
            [selected, selected, false, false, false, false, false],
        );
    }
}

#[test]
fn a_damaged_polygon_layer_does_not_panic_while_building_connection_options() {
    for layer in [2, u8::MAX] {
        let (mut b, polygon, _) = scoped_board(2, 0);
        connect_record(&mut b, "All", "All", 20, "Direct");
        connect_record(
            &mut b,
            "IsPad and OnLayer('Top Layer')",
            "IsPoly",
            1,
            "NoConnect",
        );
        b.polygon_mut(polygon).unwrap().layer = Layer::Copper(layer);
        let board = b.board();
        let opts = pour_opts(board, board.polygon(polygon).unwrap());
        use tr_geom::pour::PadConnect::Direct;
        assert_eq!(
            (opts.connect, opts.smd_connect, opts.via_connect),
            (Direct, Direct, Direct)
        );
        let g = from_model(board);
        assert!(pour_polygon(&g, board, polygon, &ModelClearance::new(board)).is_none());
    }
}
