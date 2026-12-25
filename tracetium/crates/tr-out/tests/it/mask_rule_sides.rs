//! The mask and paste rules in the production image: an expansion of its own for the bottom, a closed side and a paste
//! opening in percent of the area. The sizes are the ones RefEDA 26.10.1 wrote for these pads.
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Hole, Layer, PadShape, PadShapeKind, Point, Side};
use tr_out::gerber::{ApShape, Prim};
use tr_out::image::{layer_image, OutLayer};

const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);

/// (width, height, corner radius) of every opening in mil, to 0.01 mil.
fn openings(b: &Board, layer: OutLayer) -> Vec<(f64, f64, f64)> {
    let img = layer_image(b, layer);
    let m = |nm: i64| (nm as f64 / 25_400.0 * 100.0).round() / 100.0;
    let one = |p: &Prim| {
        let Prim::Flash { ap, .. } = p else {
            panic!("not a flash: {p:?}")
        };
        match &img.apertures.list[*ap as usize].0 {
            ApShape::Circle(d) => (m(*d), m(*d), 0.0),
            ApShape::Rect(w, h) | ApShape::Obround(w, h) => (m(*w), m(*h), 0.0),
            ApShape::RoundRect { w, h, r, .. } => (m(*w), m(*h), m(*r)),
            ApShape::Outline(k) => {
                let c = &img.apertures.outlines[*k as usize][0];
                let (x, y) = (c.iter().map(|p| p.x), c.iter().map(|p| p.y));
                let w = x.clone().max().unwrap() - x.min().unwrap();
                (m(w), m(y.clone().max().unwrap() - y.min().unwrap()), 0.0)
            }
            s => panic!("{s:?}"),
        }
    };
    img.prims.iter().map(one).collect()
}

/// A two-layer board with one rule, its keys as in a file.
fn board(kind: &str, keys: &[(&str, &str)]) -> BoardBuilder {
    let mut b = BoardBuilder::new(2, mil(62.0));
    let head = [
        ("RULEKIND", kind),
        ("SCOPE1EXPRESSION", "All"),
        ("SCOPE2EXPRESSION", "All"),
        ("NAME", "Rule"),
        ("ENABLED", "TRUE"),
        ("PRIORITY", "1"),
    ];
    let raw = head.iter().chain(keys);
    b.add_rule_record(
        None,
        raw.map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    );
    b
}

fn simple(kind: PadShapeKind, w: f64, h: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mil(w),
        size_y: mil(h),
        offset: Point::ORIGIN,
    }
}

/// The paste openings of one pad of `land` under a rule with these keys.
fn paste(land: PadShape, keys: &[(&str, &str)]) -> Vec<(f64, f64, f64)> {
    let mut b = board("PasteMaskExpansion", keys);
    b.add_smd_pad(None, "1", Point::ORIGIN, TOP, land, None);
    openings(&b.build(), OutLayer::Paste(Side::Top))
}

#[test]
fn a_paste_rule_in_percent_keeps_that_much_of_the_area() {
    let rule = [("EXPANSION", "3mil"), ("PERCENT", "-20.000000")];
    let rect = PadShape::rect(mil(60.0), mil(40.0));
    assert_eq!(paste(rect.clone(), &rule), [(54.94, 34.94, 0.0)]);
    let circle = PadShape::round(mil(50.0));
    assert_eq!(paste(circle, &rule), [(44.72, 44.72, 0.0)]);
    // without the key the length counts, with it only the key
    assert_eq!(paste(rect.clone(), &rule[..1]), [(66.0, 46.0, 0.0)]);
    let none = [("EXPANSION", "3mil"), ("PERCENT", "0")];
    assert_eq!(paste(rect.clone(), &none), [(60.0, 40.0, 0.0)]);
    for all in ["-100.000000", "-250", "-1e300"] {
        assert!(paste(rect.clone(), &[("PERCENT", all)]).is_empty());
    }
    // a damaged value counts as none, a huge one has an end
    assert_eq!(paste(rect.clone(), &[("PERCENT", "x")]).len(), 1);
    assert!(paste(rect, &[("PERCENT", "1e300")])[0].0 < 1000.0);
}

/// The area of the opening, worked out from its own size: 80 % of the pad's for every shape.
#[test]
fn the_area_is_right_for_every_shape_of_a_pad() {
    use PadShapeKind::*;
    let pi = std::f64::consts::PI;
    let rule = [("PERCENT", "-20.000000")];
    // corners cut off a w x h rectangle whose shorter side is s
    let corner = |kind, s: f64| match kind {
        Round => (4.0 - pi) * (s / 2.0).powi(2),
        RoundedRect { radius_pct } => {
            (4.0 - pi) * (s / 2.0 * f64::from(radius_pct) / 100.0).powi(2)
        }
        Octagon => 2.0 * (s * (1.0 - 0.5f64.sqrt())).powi(2),
        _ => 0.0,
    };
    for kind in [Round, Rect, Octagon, RoundedRect { radius_pct: 50 }] {
        for (w, h) in [(60.0, 40.0), (40.0, 60.0), (50.0, 50.0)] {
            let [(a, b, r)] = paste(simple(kind, w, h), &rule)[..] else {
                panic!("one opening")
            };
            let area = |w: f64, h: f64| w * h - corner(kind, w.min(h));
            let share = area(a, b) / area(w, h);
            assert!((share - 0.8).abs() < 0.001, "{kind:?} {w} x {h}: {share}");
            // the same distance on every side
            assert!((w - a - (h - b)).abs() < 0.02, "{kind:?} {a} x {b}");
            if let RoundedRect { .. } = kind {
                // drawn with the radius less the offset (measured)
                let want = w.min(h) / 4.0 - (w - a) / 2.0;
                assert!((r - want).abs() < 0.02, "{r} {want}");
            }
        }
    }
}

/// An SMD pad on each side (30 x 20 mil), a pad with a hole (60 mil) and a via (40 mil).
fn mask(keys: &[(&str, &str)]) -> [Vec<f64>; 2] {
    let mut b = board("SolderMaskExpansion", keys);
    let at = |x: f64| Point::new(mil(x), 0);
    let smd = PadShape::rect(mil(30.0), mil(20.0));
    b.add_smd_pad(None, "1", at(0.0), TOP, smd.clone(), None);
    b.add_smd_pad(None, "2", at(100.0), BOTTOM, smd, None);
    let hole = Hole::round(mil(30.0), true);
    b.add_th_pad(None, "3", at(200.0), PadShape::round(mil(60.0)), hole, None);
    b.add_via(at(300.0), mil(40.0), mil(20.0), None);
    b.refresh_rule_tenting();
    let b = b.build();
    [Side::Top, Side::Bottom].map(|s| {
        let all = openings(&b, OutLayer::Mask(s));
        all.into_iter().map(|o| o.0).collect()
    })
}

#[test]
fn the_bottom_has_its_own_solder_mask_expansion() {
    let keys = |separate| {
        [
            ("EXPANSION", "3mil"),
            ("USESEPARATEEXPANSIONS", separate),
            ("EXPANSIONBOTTOM", "5mil"),
        ]
    };
    let three = vec![36.0, 66.0, 46.0];
    assert_eq!(mask(&keys("TRUE")), [three.clone(), vec![40.0, 70.0, 50.0]]);
    assert_eq!(mask(&keys("FALSE")), [three.clone(), three.clone()]);
    assert_eq!(mask(&keys("TRUE")[..2]), [three.clone(), three]);
}

#[test]
fn a_rule_closes_one_side_for_every_pad_and_via() {
    let open = vec![36.0, 66.0, 46.0];
    for (top, bottom) in [("TRUE", "FALSE"), ("FALSE", "TRUE"), ("TRUE", "TRUE")] {
        let keys = [
            ("EXPANSION", "3mil"),
            ("ISTENTINGTOP", top),
            ("ISTENTINGBOTTOM", bottom),
        ];
        let want = [top, bottom].map(|closed| match closed {
            "TRUE" => vec![],
            _ => open.clone(),
        });
        assert_eq!(mask(&keys), want, "{top} {bottom}");
    }
}
