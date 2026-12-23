//! Width and neck findings (`check::FindingKind::{Width, Neck}`, DESIGN.md §6e).

use tr_geom::check::{check_all, width_findings, CheckOpts, FindingKind, OnlineCheck};
use tr_geom::model::{from_model, gid, ModelClearance, PourCache};
use tr_geom::shape::*;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

#[test]
fn width_rules_flag_too_thin_and_too_wide_tracks_and_arcs() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let a = b.net("A");
    let p = b.net("PWR");
    b.add_rule(
        "W",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 8 * MIL,
                preferred: 10 * MIL,
                max: 20 * MIL,
            },
        },
    );
    // power net: wide tracks allowed (net-scoped rule wins by priority)
    b.add_rule(
        "W-PWR",
        1,
        Scope::Net("PWR".into()),
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 8 * MIL,
                preferred: 30 * MIL,
                max: 80 * MIL,
            },
        },
    );
    // arcs only: at least 12 mil (kind-scoped query, evaluated with the kind)
    b.add_rule(
        "W-ARC",
        0,
        Scope::Query("IsArc".into()),
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 12 * MIL,
                preferred: 12 * MIL,
                max: 0,
            },
        },
    );
    let thin = b.add_track(
        Layer::Copper(0),
        Point::new(MM, MM),
        Point::new(10 * MM, MM),
        6 * MIL,
        Some(a),
    );
    let ok = b.add_track(
        Layer::Copper(0),
        Point::new(MM, 3 * MM),
        Point::new(10 * MM, 3 * MM),
        10 * MIL,
        Some(a),
    );
    let wide = b.add_track(
        Layer::Copper(1),
        Point::new(MM, 5 * MM),
        Point::new(10 * MM, 5 * MM),
        25 * MIL,
        Some(a),
    );
    let pwr = b.add_track(
        Layer::Copper(1),
        Point::new(MM, 7 * MM),
        Point::new(10 * MM, 7 * MM),
        60 * MIL,
        Some(p),
    );
    // exactly at the bound within file-unit rounding: no finding
    let edge = b.add_track(
        Layer::Copper(0),
        Point::new(MM, 9 * MM),
        Point::new(10 * MM, 9 * MM),
        8 * MIL - 2 * NM,
        Some(a),
    );
    let arc_thin = b.add_arc(
        Layer::Copper(0),
        Point::new(20 * MM, 20 * MM),
        3 * MM,
        0.0,
        90.0,
        10 * MIL,
        Some(a),
    );
    let arc_ok = b.add_arc(
        Layer::Copper(0),
        Point::new(20 * MM, 10 * MM),
        3 * MM,
        0.0,
        90.0,
        40 * MIL,
        Some(a),
    );
    let f = width_findings(b.board());
    let ids: Vec<u64> = f.iter().map(|x| x.objs[0]).collect();
    assert!(
        ids.contains(&gid(thin)) && ids.contains(&gid(wide)) && ids.contains(&gid(arc_thin)),
        "{f:#?}"
    );
    for id in [gid(ok), gid(pwr), gid(edge), gid(arc_ok)] {
        assert!(!ids.contains(&id), "{id}: {f:#?}");
    }
    let w = f.iter().find(|x| x.objs[0] == gid(wide)).unwrap();
    assert_eq!(
        (w.layer, w.actual, w.required),
        (Some(1), (25 * MIL) as f64, 20 * MIL)
    );
    let t = f.iter().find(|x| x.objs[0] == gid(arc_thin)).unwrap();
    assert_eq!(t.required, 12 * MIL);
    // the arc marker sits on the arc (mid-sweep, 45°)
    let r = ((t.at.x - 20 * MM) as f64).hypot((t.at.y - 20 * MM) as f64);
    assert!(
        (r - (3 * MM) as f64).abs() < UM as f64 && t.at.x > 20 * MM && t.at.y > 20 * MM,
        "{:?}",
        t.at
    );
    // the live report follows a width edit
    let rule = ModelClearance::new(b.board());
    let g = from_model(b.board());
    let opts = CheckOpts {
        widths: true,
        ..CheckOpts::none()
    };
    let _ = b.take_changes();
    let cache = PourCache::new(5 * MM);
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    assert_eq!(oc.len(), 3);
    b.track_mut(thin).unwrap().width = 9 * MIL;
    b.track_mut(ok).unwrap().width = 21 * MIL;
    let mut g = g;
    let mut cache = cache;
    let applied = cache.apply(&mut g, &mut b, &rule);
    let d = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
    assert_eq!(d.removed.len(), 1, "{d:?}");
    assert_eq!(d.upserted.len(), 1, "{d:?}");
    assert_eq!(oc.findings(), check_all(&g, b.board(), Some(&cache), &opts));
}

/// A GND pour squeezed between other-net pads: without a min neck the pour
/// keeps thin bridges (neck findings, thinner than the width); poured with
/// that min neck the fill has none (the opening is idempotent up to the
/// documented band) and the check stays quiet.
#[test]
fn necks_of_a_squeezed_pour_and_none_after_a_min_neck_pour() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM)));
    let gnd = b.net("GND");
    let s = b.net("S");
    b.add_rule(
        "cl",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    // rows of S pads with gaps of 0.55 mm between their clearance zones' edges
    // (pad 1 mm, pitch 2.15 mm: gap between pads 1.15 mm, minus 2 × 0.2 mm clearance
    // = 0.75 mm of copper, narrowed by rounded rotated pads in the second row)
    for i in 0..10 {
        let x = 3 * MM + i * 2150 * UM;
        b.add_smd_pad(
            None,
            "1",
            Point::new(x, 8 * MM),
            Layer::Copper(0),
            PadShape::rect(MM, MM),
            Some(s),
        );
        let id = b.add_smd_pad(
            None,
            "2",
            Point::new(x + 1075 * UM, 9 * MM + 300 * UM),
            Layer::Copper(0),
            PadShape::rect(MM, MM),
            Some(s),
        );
        b.pad_mut(id).unwrap().rotation = 30.0 + 7.0 * i as f64;
    }
    let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(29 * MM, 19 * MM)));
    let poly = b.add_polygon(
        "G",
        Layer::Copper(0),
        zone,
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let width = 400 * UM;
    let opts = CheckOpts {
        necks: true,
        neck_width: width,
        ..CheckOpts::none()
    };
    let f = check_all(&g, b.board(), Some(&cache), &opts);
    assert_eq!(f.len(), 1, "{f:#?}");
    assert_eq!(
        (f[0].kind, f[0].objs.clone(), f[0].required),
        (FindingKind::Neck, vec![gid(poly)], width)
    );
    assert!(f[0].actual < width as f64 && f[0].actual > 0.0, "{f:?}");
    let sites = tr_geom::neck::polygon_necks(b.board().polygon(poly).unwrap(), width);
    assert!(sites.len() >= 5, "{} sites", sites.len());
    assert!(
        sites
            .iter()
            .all(|s| s.thickness < width && s.at.y > 7 * MM && s.at.y < 11 * MM),
        "{sites:#?}"
    );
    // default options: the polygon has no min neck, nothing is checked
    assert!(check_all(
        &g,
        b.board(),
        Some(&cache),
        &CheckOpts {
            necks: true,
            ..CheckOpts::none()
        }
    )
    .is_empty());
    // re-pour with that min neck: no neck left, on both fill forms
    b.polygon_mut(poly).unwrap().settings.min_neck = width;
    let _ = b.take_changes();
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let f = check_all(
        &g,
        b.board(),
        Some(&cache),
        &CheckOpts {
            necks: true,
            ..CheckOpts::none()
        },
    );
    assert!(f.is_empty(), "{f:#?}");
    cache.merge_fills(&mut g, &mut b);
    assert!(tr_geom::neck::polygon_necks(b.board().polygon(poly).unwrap(), 0).is_empty());
}
