//! Synthetic boards for the tr-check tests (no private data).
#![allow(dead_code)]

use tr_model::{
    Board, BoardBuilder, Contour, Hole, Layer, PadShape, Point, PourSettings, Range3, Rect,
    RegionKind, RuleKind, Scope, Shape, Side,
};

pub const MM: i64 = tr_model::units::UNITS_PER_MM;
pub const UM: i64 = tr_model::units::UNITS_PER_UM;

pub fn p(x_um: i64, y_um: i64) -> Point {
    Point::new(x_um * UM, y_um * UM)
}

/// Rules of the zoo: one of every type this version checks.
pub fn zoo_rules(b: &mut BoardBuilder) {
    let all = || Scope::All;
    b.add_rule(
        "Clearance",
        1,
        all(),
        all(),
        RuleKind::Clearance { gap: 200 * UM },
    );
    b.add_rule(
        "ShortCircuit",
        1,
        all(),
        all(),
        RuleKind::ShortCircuit { allowed: false },
    );
    b.add_rule(
        "UnRoutedNet",
        1,
        all(),
        all(),
        RuleKind::UnRoutedNet {
            check_bad_connections: true,
        },
    );
    b.add_rule("UnConnectedPin", 1, all(), all(), RuleKind::UnConnectedPin);
    b.add_rule(
        "UnpouredPolygon",
        1,
        all(),
        all(),
        RuleKind::ModifiedPolygon,
    );
    b.add_rule(
        "Width",
        1,
        all(),
        all(),
        RuleKind::Width {
            width: Range3 {
                min: 150 * UM,
                preferred: 250 * UM,
                max: 2000 * UM,
            },
        },
    );
    b.add_rule(
        "RoutingLayers",
        1,
        all(),
        all(),
        RuleKind::RoutingLayers { layers: vec![0] },
    );
    b.add_rule(
        "RoutingVias",
        1,
        all(),
        all(),
        RuleKind::ViaStyle {
            diameter: Range3 {
                min: 500 * UM,
                preferred: 600 * UM,
                max: 1200 * UM,
            },
            hole: Range3 {
                min: 200 * UM,
                preferred: 300 * UM,
                max: 700 * UM,
            },
        },
    );
    b.add_rule(
        "HoleSize",
        1,
        all(),
        all(),
        RuleKind::HoleSize {
            min: 250 * UM,
            max: 3000 * UM,
        },
    );
    b.add_rule(
        "HoleToHoleClearance",
        1,
        all(),
        all(),
        RuleKind::HoleToHoleClearance { gap: 250 * UM },
    );
    b.add_rule(
        "MinimumAnnularRing",
        1,
        all(),
        all(),
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    b.add_rule(
        "BoardOutlineClearance",
        1,
        all(),
        all(),
        RuleKind::BoardOutlineClearance { gap: 300 * UM },
    );
    b.add_rule(
        "Height",
        1,
        all(),
        all(),
        RuleKind::Height {
            height: Range3 {
                min: 0,
                preferred: 2 * MM,
                max: 5 * MM,
            },
        },
    );
    // the Q-052 checks
    b.add_rule(
        "AcuteAngle",
        1,
        all(),
        all(),
        RuleKind::AcuteAngle {
            min_angle_deg: 60.0,
            tracks_only: false,
        },
    );
    b.add_rule(
        "SMDNeckDown",
        1,
        all(),
        all(),
        RuleKind::SmdNeckDown { percent: 50.0 },
    );
    b.add_rule(
        "NetAntennae",
        1,
        all(),
        all(),
        RuleKind::NetAntennae { tolerance: 0 },
    );
    b.add_rule(
        "SMDToCorner",
        1,
        all(),
        all(),
        RuleKind::SmdToCorner { distance: 0 },
    );
    b.add_rule(
        "SMDToPlane",
        1,
        all(),
        all(),
        RuleKind::SmdToPlane { distance: 0 },
    );
    b.add_rule(
        "SilkToSolderMaskClearance",
        1,
        all(),
        all(),
        RuleKind::SilkToSolderMask { gap: 100 * UM },
    );
    b.add_rule(
        "SilkToSilkClearance",
        1,
        all(),
        all(),
        RuleKind::SilkToSilk { gap: 100 * UM },
    );
    b.add_rule(
        "MinimumSolderMaskSliver",
        1,
        all(),
        all(),
        RuleKind::MinSolderMaskSliver { width: 100 * UM },
    );
    b.add_rule(
        "ComponentClearance",
        1,
        all(),
        all(),
        RuleKind::ComponentClearance {
            gap: 200 * UM,
            vertical_gap: 200 * UM,
            mode: 0,
            show_distances: false,
        },
    );
    b.add_rule(
        "DiffPairsRouting",
        1,
        all(),
        all(),
        RuleKind::DiffPair {
            width: Range3::fixed(150 * UM),
            gap: Range3::fixed(150 * UM),
            max_uncoupled: 2 * MM,
        },
    );
    b.add_rule(
        "SMDEntry",
        1,
        all(),
        all(),
        RuleKind::SmdEntry {
            any_angle: false,
            corner: false,
            side: true,
        },
    );
}

pub fn empty_board() -> BoardBuilder {
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
    b
}

/// A board that keeps every zoo rule: two routed nets, a component, a via, a poured polygon.
pub fn clean_board() -> Board {
    let mut b = empty_board();
    zoo_rules(&mut b);
    let top = Layer::Copper(0);
    let (a, bn) = (b.net("A"), b.net("B"));
    let c = b.add_component("R1", "0603", p(10_000, 10_000), 0.0, Side::Top);
    b.component_mut(c).unwrap().height = MM;
    b.add_smd_pad(
        Some(c),
        "1",
        p(9_000, 10_000),
        top,
        PadShape::rect(800 * UM, 800 * UM),
        Some(a),
    );
    b.add_smd_pad(
        Some(c),
        "2",
        p(11_000, 10_000),
        top,
        PadShape::rect(800 * UM, 800 * UM),
        Some(bn),
    );
    b.add_track(top, p(9_000, 10_000), p(5_000, 10_000), 250 * UM, Some(a));
    b.add_via(p(5_000, 10_000), 600 * UM, 300 * UM, Some(a));
    // the via sits in a pad of its net (a via that connects nothing else would end a net antenna)
    b.add_smd_pad(
        None,
        "TP",
        p(5_000, 10_000),
        top,
        PadShape::rect(800 * UM, 800 * UM),
        Some(a),
    );
    b.add_track(
        top,
        p(11_000, 10_000),
        p(15_000, 10_000),
        250 * UM,
        Some(bn),
    );
    // the track of net B ends on a pad (an open end would be a net antenna)
    b.add_smd_pad(
        None,
        "TP",
        p(15_000, 10_000),
        top,
        PadShape::rect(800 * UM, 800 * UM),
        Some(bn),
    );
    let zone = Contour::rect(Rect::new(p(30_000, 20_000), p(40_000, 30_000)));
    let poly = b.add_polygon("GND_TOP", top, zone.clone(), None, PourSettings::default());
    b.polygon_mut(poly).unwrap().fill = Some(vec![Shape::new(zone)]);
    b.build()
}

/// A board with one violation of every check kind, each in its own corner.
pub fn zoo_board() -> Board {
    let mut b = empty_board();
    zoo_rules(&mut b);
    let (top, bot) = (Layer::Copper(0), Layer::Copper(1));
    let n = |b: &mut BoardBuilder, s: &str| Some(b.net(s));
    // clearance: two parallel tracks of different nets 100 µm apart (rule 200 µm)
    let (c1, c2) = (n(&mut b, "CLR1"), n(&mut b, "CLR2"));
    b.add_track(top, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, c1);
    b.add_track(top, p(5_000, 5_300), p(10_000, 5_300), 200 * UM, c2);
    // short: two crossing tracks of different nets
    let (s1, s2) = (n(&mut b, "SH1"), n(&mut b, "SH2"));
    b.add_track(top, p(15_000, 5_000), p(20_000, 5_000), 200 * UM, s1);
    b.add_track(top, p(17_500, 3_000), p(17_500, 7_000), 200 * UM, s2);
    // board edge: a track 100 µm from the outline (rule 300 µm)
    let e = n(&mut b, "EDGE");
    b.add_track(top, p(25_000, 200), p(30_000, 200), 200 * UM, e);
    // width: 100 µm (rule min 150 µm)
    let w = n(&mut b, "THIN");
    b.add_track(top, p(35_000, 5_000), p(40_000, 5_000), 100 * UM, w);
    // routing layers: a net track on the bottom layer (rule: top only)
    let rl = n(&mut b, "BOTTOM");
    b.add_track(bot, p(45_000, 5_000), p(50_000, 5_000), 250 * UM, rl);
    // hole to hole: two via holes of one net 100 µm apart (rule 250 µm)
    let h = n(&mut b, "HOLES");
    b.add_via(p(5_000, 15_000), 600 * UM, 300 * UM, h);
    b.add_via(p(5_400, 15_000), 600 * UM, 300 * UM, h);
    // annular ring: 50 µm (rule 100 µm)
    let r = n(&mut b, "RING");
    b.add_via(p(15_000, 15_000), 600 * UM, 500 * UM, r);
    // hole size: 200 µm hole (rule min 250 µm; via style min 200 µm is kept)
    let hs = n(&mut b, "SMALLHOLE");
    b.add_via(p(25_000, 15_000), 600 * UM, 200 * UM, hs);
    // via style: 1.5 mm land (rule max 1.2 mm)
    let vs = n(&mut b, "BIGVIA");
    b.add_via(p(35_000, 15_000), 1500 * UM, 400 * UM, vs);
    // un-routed net: two pads of one net, not connected
    let open = n(&mut b, "OPEN");
    b.add_smd_pad(
        None,
        "A",
        p(45_000, 15_000),
        top,
        PadShape::rect(MM, MM),
        open,
    );
    b.add_smd_pad(
        None,
        "B",
        p(50_000, 15_000),
        top,
        PadShape::rect(MM, MM),
        open,
    );
    // height 8 mm (rule max 5 mm) + un-connected pin: a component pad without a net
    let c = b.add_component("U1", "TALL", p(10_000, 25_000), 0.0, Side::Top);
    b.component_mut(c).unwrap().height = 8 * MM;
    b.add_smd_pad(
        Some(c),
        "1",
        p(10_000, 25_000),
        top,
        PadShape::rect(MM, MM),
        None,
    );
    // modified polygon: never poured
    let zone = Contour::rect(Rect::new(p(20_000, 22_000), p(28_000, 30_000)));
    b.add_polygon("NOT_POURED", top, zone, None, PourSettings::default());
    // keep-out: a plated pad 100 µm from a keep-out region
    let k = n(&mut b, "KEEP");
    let sq = Contour::rect(Rect::new(p(40_000, 22_000), p(45_000, 27_000)));
    b.add_region(Layer::KeepOut, Shape::new(sq), RegionKind::Copper, None);
    b.add_th_pad(
        None,
        "K1",
        p(46_100, 24_000),
        PadShape::round(2 * MM),
        Hole::round(MM, true),
        k,
    );
    b.build()
}
