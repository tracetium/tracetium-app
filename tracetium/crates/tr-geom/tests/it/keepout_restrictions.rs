//! Restrictions of a keep-out (Via 1, Track 2, Copper 4, SMD pad 8, TH pad 16): which copper the DRC reports inside it
//! and whether a pour keeps off it. The expected table is the one measured in the reference tool, written out here.
use std::sync::Arc;
use tr_geom::dist::contains_point;
use tr_geom::model::{
    check_keepouts, from_model, from_model_with_text, pour_all, ModelClearance, TextGeom,
    TextGeometry,
};
use tr_geom::shape::Pt;
use tr_model::*;

/// Every text is one stroke, 1 mm long.
struct Dash;

impl TextGeometry for Dash {
    fn geometry(&self, _: &Board, t: &Text) -> Option<TextGeom> {
        let (a, b) = (t.position, t.position + p(1.0, 0.0));
        let lines = vec![vec![Pt::new(a.x, a.y), Pt::new(b.x, b.y)]];
        let width = t.stroke_width;
        Some(TextGeom::Strokes { lines, width })
    }
}

const KINDS: [Of; 4] = [
    Of::Track,
    Of::FlaggedFill,
    Of::FlaggedRegion,
    Of::LayerRegion,
];

const TOP: Layer = Layer::Copper(0);

fn p(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

/// How the keep-out over (10, 10) – (30, 20) mm is stored.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Of {
    /// A wide track on the Keep-Out layer.
    Track,
    /// A fill on the top layer with the keep-out flag.
    FlaggedFill,
    /// A region on the top layer with the keep-out flag.
    FlaggedRegion,
    /// A region on the Keep-Out layer.
    LayerRegion,
}

fn keepout(b: &mut BoardBuilder, of: Of, mask: u8, net: Option<NetId>) {
    let (a, c) = (p(10.0, 10.0), p(30.0, 20.0));
    let mut flags = PrimFlags {
        keepout: true,
        ..Default::default()
    };
    flags.set_keepout_restrictions(mask);
    assert_eq!(flags.keepout_restrictions(), mask);
    match of {
        Of::Track => {
            let (l, r) = (p(15.0, 15.0), p(25.0, 15.0));
            let id = b.add_track(Layer::KeepOut, l, r, mm(10.0), net);
            b.track_mut(id).unwrap().flags = flags;
        }
        Of::FlaggedFill => {
            let id = b.add_fill(TOP, a, c, 0.0, net);
            b.fill_mut(id).unwrap().flags = flags;
        }
        Of::FlaggedRegion | Of::LayerRegion => {
            let layer = if of == Of::LayerRegion {
                Layer::KeepOut
            } else {
                TOP
            };
            let shape = Shape::new(Contour::rect(Rect::new(a, c)));
            let id = b.add_region(layer, shape, RegionKind::Copper, net);
            b.region_mut(id).unwrap().flags = flags;
        }
    }
}

fn blank() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(p(0.0, 0.0), p(40.0, 30.0)));
    b.add_rule(
        "c",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.25) },
    );
    b
}

/// Names of the copper objects reported inside the keep-out, sorted.
fn reported(of: Of, mask: u8, on_net: bool) -> Vec<&'static str> {
    let mut b = blank();
    let net = b.net("A");
    keepout(&mut b, of, mask, on_net.then_some(net));
    let n = Some(net);
    let square = Contour::rect(Rect::new(p(20.0, 16.0), p(21.0, 17.0)));
    let mut names: Vec<(ObjectId, &'static str)> = vec![
        (b.add_via(p(13.0, 13.0), mm(0.6), mm(0.3), n).into(), "via"),
        (
            b.add_track(TOP, p(15.0, 13.0), p(16.0, 13.0), mm(0.2), n)
                .into(),
            "track",
        ),
        (
            b.add_arc(TOP, p(19.0, 13.0), mm(1.0), 0.0, 180.0, mm(0.2), n)
                .into(),
            "arc",
        ),
        (
            b.add_fill(TOP, p(22.0, 12.0), p(23.0, 13.0), 0.0, n).into(),
            "fill",
        ),
        (
            b.add_region(TOP, Shape::new(square), RegionKind::Copper, n)
                .into(),
            "region",
        ),
        (b.add_text(TOP, p(15.0, 16.0), mm(1.0), "T").into(), "text"),
    ];
    let round = PadShape::round(mm(1.0));
    let hole = Hole::round(mm(0.5), true);
    let smd = b.add_smd_pad(None, "1", p(25.0, 13.0), TOP, round.clone(), n);
    names.push((smd.into(), "SMD pad"));
    let th = b.add_th_pad(None, "2", p(27.0, 16.0), round, hole, n);
    names.push((th.into(), "TH pad"));
    let g = from_model_with_text(b.board(), Default::default(), Some(Arc::new(Dash))).0;
    let mut out: Vec<&str> = check_keepouts(&g, b.board())
        .iter()
        .map(|v| {
            let hit = names.iter().find(|(id, _)| id.0 == v.a);
            hit.expect("a copper object of this test").1
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

const ALL: [&str; 8] = [
    "SMD pad", "TH pad", "arc", "fill", "region", "text", "track", "via",
];

#[test]
fn the_check_reports_only_the_restricted_kinds() {
    for of in KINDS {
        for (mask, want) in [
            (0, &[][..]),
            (1, &["via"][..]),
            (2, &["arc", "track"]),
            (4, &["fill", "region", "text"]),
            (8, &["SMD pad"]),
            (16, &["TH pad"]),
            (17, &["TH pad", "via"]),
            (31, &ALL),
        ] {
            assert_eq!(reported(of, mask, false), want, "{of:?}, mask {mask}");
        }
    }
}

/// The keep-out on the net of the copper: no exception.
#[test]
fn the_net_of_a_keepout_changes_nothing() {
    for of in [Of::Track, Of::FlaggedFill] {
        assert_eq!(reported(of, 1, true), ["via"]);
        assert_eq!(reported(of, 31, true), ALL);
    }
}

/// A keep-out on an inner layer restricts what passes through that layer.
#[test]
fn an_inner_keepout_restricts_vias_and_through_pads() {
    let found = |mask: u8| {
        let mut b = Board::builder(4, mm(1.6));
        let n = Some(b.net("A"));
        let id = b.add_fill(Layer::Copper(1), p(10.0, 10.0), p(30.0, 20.0), 0.0, None);
        let f = &mut b.fill_mut(id).unwrap().flags;
        f.keepout = true;
        f.set_keepout_restrictions(mask);
        let round = PadShape::round(mm(1.0));
        let hole = Hole::round(mm(0.5), true);
        let via = b.add_via(p(13.0, 13.0), mm(0.6), mm(0.3), n);
        let th = b.add_th_pad(None, "1", p(17.0, 13.0), round.clone(), hole, n);
        b.add_smd_pad(None, "2", p(21.0, 13.0), TOP, round, n);
        let g = from_model(b.board());
        let hits = check_keepouts(&g, b.board());
        assert!(hits.iter().all(|v| v.a == via.0 || v.a == th.0));
        [via.0, th.0].map(|id| hits.iter().any(|v| v.a == id))
    };
    for (mask, want) in [
        (31, [true, true]),
        (1, [true, false]),
        (30, [false, true]),
        (16, [false, true]),
        (8, [false, false]),
    ] {
        assert_eq!(found(mask), want, "mask {mask}");
    }
}

/// Is a pour on the top layer cut by the keep-out?
fn cuts(of: Of, mask: u8, on_net: bool, fill: PourFill) -> bool {
    let mut b = blank();
    let gnd = b.net("GND");
    keepout(&mut b, of, mask, on_net.then_some(gnd));
    b.add_via(p(5.0, 25.0), mm(0.6), mm(0.3), Some(gnd));
    let zone = Contour::rect(Rect::new(p(1.0, 1.0), p(39.0, 29.0)));
    let settings = PourSettings {
        fill,
        ..Default::default()
    };
    b.add_polygon("GND", TOP, zone, Some(gnd), settings);
    let mut g = from_model(b.board());
    let mc = ModelClearance::new(b.board());
    pour_all(&mut g, &mut b, &mc);
    let copper = |x: f64, y: f64| {
        let at = Pt::new(mm(x), mm(y));
        b.board().polygons().iter().any(|q| {
            q.fill.iter().flatten().any(|s| {
                let s = tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, 1));
                contains_point(&s, at)
            })
        })
    };
    // on a grid line of the hatched pour as well as inside the solid one
    let inside = (0..200).any(|k| copper(20.0 + 0.01 * f64::from(k), 15.0));
    assert!(
        (0..200).any(|k| copper(35.0 + 0.01 * f64::from(k), 15.0)),
        "poured outside"
    );
    if inside {
        assert!((0..200).any(|k| copper(9.5 + 0.01 * f64::from(k), 15.0)));
    }
    !inside
}

#[test]
fn a_pour_keeps_off_a_keepout_only_when_it_restricts_copper() {
    for of in KINDS {
        for (mask, cut) in [(0, false), (4, true), (27, false), (31, true)] {
            assert_eq!(
                cuts(of, mask, false, PourFill::Solid),
                cut,
                "{of:?}, mask {mask}"
            );
        }
    }
    // the pour is on the net of the keep-out
    assert!(!cuts(Of::FlaggedFill, 27, true, PourFill::Solid));
    assert!(cuts(Of::FlaggedFill, 4, true, PourFill::Solid));
    let hatched = PourFill::Hatched {
        track_width: mm(0.3),
        grid: mm(0.8),
        hatch_45: false,
        lines: HatchLines::Both,
    };
    for (mask, cut) in [
        (0, false),
        (2, false),
        (25, false),
        (27, false),
        (4, true),
        (6, true),
        (31, true),
    ] {
        assert_eq!(
            cuts(Of::FlaggedFill, mask, false, hatched),
            cut,
            "hatched, mask {mask}"
        );
    }
}
