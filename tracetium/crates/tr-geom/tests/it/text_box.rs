//! Probe T1 (RefEDA R20261106T0407, model request "Finding for LGEO,
//! probe T1"), run 61: a copper text's copper for clearance and pours is its
//! TEXT BOX ([`tr_geom::model::text_box`]) – the ink extents in the text frame,
//! stroke centre lines grown by the full stroke width, an inverted text's box
//! grown by its border – and the pour hole is that box grown by the clearance
//! as a rectangle (square corners), rotated / mirrored with the text.
//!
//! The provider is a toy "probe font" fitted to the probe numbers: '_' is the
//! centre line (0, −0.25 mm)–(1 mm, −0.25 mm), 'L' is (0, 1.5 mm)–(0, 0)–
//! (1 mm, 0); glyphs advance 1.3 mm. Mirroring negates x in the text frame,
//! then the text rotates about its position (T1m).

use std::sync::Arc;
use tr_geom::board::Kind;
use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::dist::distance;
use tr_geom::model::{
    from_model_with_text, text_box, ModelClearance, PourCache, TextGeom, TextGeometry,
};
use tr_geom::plane::PlaneOpts;
use tr_geom::shape::{Poly, Pt, Shape, MM, NM, UM};
use tr_model::units::UNITS_PER_MIL as MIL;
use tr_model::*;

struct ProbeFont;

impl ProbeFont {
    fn glyph(c: char) -> Vec<Vec<(f64, f64)>> {
        match c {
            '_' => vec![vec![(0.0, -0.25), (1.0, -0.25)]],
            'L' => vec![vec![(0.0, 1.5), (0.0, 0.0), (1.0, 0.0)]],
            _ => Vec::new(),
        }
    }
}

impl TextGeometry for ProbeFont {
    fn geometry(&self, _b: &Board, t: &Text) -> Option<TextGeom> {
        let (s, c) = t.rotation.to_radians().sin_cos();
        let m = if t.mirrored { -1.0 } else { 1.0 };
        let lines: Vec<Vec<Pt>> = t
            .text
            .chars()
            .enumerate()
            .flat_map(|(k, ch)| {
                ProbeFont::glyph(ch).into_iter().map(move |l| {
                    l.into_iter()
                        .map(|(x, y)| {
                            let (x, y) = (m * (x + 1.3 * k as f64) * MM as f64, y * MM as f64);
                            Pt::new(
                                t.position.x + (x * c - y * s).round() as Coord,
                                t.position.y + (x * s + y * c).round() as Coord,
                            )
                        })
                        .collect()
                })
            })
            .collect();
        (!lines.is_empty()).then_some(TextGeom::Strokes {
            lines,
            width: t.stroke_width,
        })
    }
}

fn font() -> Option<Arc<dyn TextGeometry>> {
    Some(Arc::new(ProbeFont))
}

const AT: Point = Point {
    x: 20 * MM,
    y: 20 * MM,
};

/// Probe board: 40 × 40 mm, Clearance 10 mil All–All, one text on Top,
/// height 1.5 mm, stroke 0.15 mm.
fn board(s: &str) -> (BoardBuilder, NetId, TextId) {
    let mut b = Board::builder(2, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 40 * MM)));
    b.add_rule(
        "C",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 10 * MIL },
    );
    let gnd = b.net("GND");
    let t = b.add_text(Layer::Copper(0), AT, 15 * MM / 10, s);
    b.text_mut(t).unwrap().stroke_width = 15 * MM / 100;
    b.take_changes();
    (b, gnd, t)
}

/// Box corners in mil relative to the text position (unrotated texts).
fn box_mil(b: &Board, t: TextId) -> [(f64, f64); 4] {
    let txt = b.texts().get(t).unwrap().clone();
    let r = text_box(b, &txt, &ProbeFont).expect("box");
    r.map(|p| {
        (
            (p.x - AT.x) as f64 / MIL as f64,
            (p.y - AT.y) as f64 / MIL as f64,
        )
    })
}

fn close(a: (f64, f64), b: (f64, f64), tol_mil: f64) -> bool {
    (a.0 - b.0).abs() <= tol_mil && (a.1 - b.1).abs() <= tol_mil
}

/// 0.02 mil = 0.5 µm: the toy glyphs are fitted to the probe's box to ±0.1 µm
const FIT: f64 = 0.02;

#[test]
fn t1_stroke_box_is_the_centre_lines_grown_by_the_full_width() {
    let (mut b, _, t) = board("_");
    let r = box_mil(b.board(), t);
    // RefEDA '_' (−5.905, −15.745)…(45.263, −3.934) mil
    assert!(
        close(r[0], (-5.905, -15.745), FIT) && close(r[2], (45.263, -3.934), FIT),
        "{r:?}"
    );
    // 'L' (−5.905, −5.905)…(45.263, 64.941)
    b.text_mut(t).unwrap().text = "L".into();
    let r = box_mil(b.board(), t);
    assert!(
        close(r[0], (-5.905, -5.905), FIT) && close(r[2], (45.263, 64.941), FIT),
        "{r:?}"
    );
    // inverted, border 0.25 mm: + 9.8425 mil on every side (exact in RefEDA)
    b.text_mut(t).unwrap().inverted = Some((25 * MM / 100, 25 * MM / 100));
    let ri = box_mil(b.board(), t);
    let bd = 9.8425;
    assert!(
        close(ri[0], (-5.905 - bd, -5.905 - bd), FIT)
            && close(ri[2], (45.263 + bd, 64.941 + bd), FIT),
        "{ri:?}"
    );
    // mirrored (T1m): x negated in the text frame
    b.text_mut(t).unwrap().inverted = None;
    b.text_mut(t).unwrap().mirrored = true;
    let rm = box_mil(b.board(), t);
    let (x0, x1) = (
        rm.iter().map(|p| p.0).fold(f64::MAX, f64::min),
        rm.iter().map(|p| p.0).fold(f64::MIN, f64::max),
    );
    assert!(
        (x0 + 45.263).abs() <= FIT && (x1 - 5.905).abs() <= FIT,
        "mirrored {rm:?}"
    );
}

/// Clearance findings of the text against `via`.
fn text_findings(b: &BoardBuilder, t: TextId, via: ViaId) -> Vec<(FindingKind, f64)> {
    let g = from_model_with_text(b.board(), PlaneOpts::default(), font()).0;
    assert_eq!(g.get(t.0).unwrap().kind, Kind::Text);
    let f = check_all(
        &g,
        b.board(),
        None,
        &CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
    );
    f.iter()
        .filter(|x| x.objs.contains(&t.0) && x.objs.contains(&via.0))
        .map(|x| (x.kind, x.actual / MIL as f64))
        .collect()
}

/// T1d: a GND via (Ø10 mil) 20 mil right of the location measures to the box
/// top, not to the stroke.
#[test]
fn t1d_underscore_via_violates_against_the_box() {
    let via_at = |b: &mut BoardBuilder, gnd, y_mil: Coord| {
        b.add_via(
            Point::new(AT.x + 20 * MIL, AT.y + y_mil * MIL),
            10 * MIL,
            5 * MIL,
            Some(gnd),
        )
    };
    // plain '_' + via at +9 mil → 7.934 mil (gap to the box top −3.934 mil)
    let (mut b, gnd, t) = board("_");
    let v = via_at(&mut b, gnd, 9);
    let f = text_findings(&b, t, v);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(
        f[0].0 == FindingKind::Clearance && (f[0].1 - 7.934).abs() <= FIT,
        "{f:?}"
    );
    // inverted '_' (border 0.25 mm) + via at +20 mil → 9.091 mil
    let (mut b, gnd, t) = board("_");
    b.text_mut(t).unwrap().inverted = Some((25 * MM / 100, 25 * MM / 100));
    let v = via_at(&mut b, gnd, 20);
    let f = text_findings(&b, t, v);
    assert!(f.len() == 1 && (f[0].1 - 9.091).abs() <= FIT, "{f:?}");
    // via at +22 mil → none
    let (mut b, gnd, t) = board("_");
    b.text_mut(t).unwrap().inverted = Some((25 * MM / 100, 25 * MM / 100));
    let v = via_at(&mut b, gnd, 22);
    assert!(text_findings(&b, t, v).is_empty());
}

/// T1e: a via in the notch of an 'L' (≥ 24 mil from both strokes, inside the
/// box) collides with the text AND is a Short-Circuit Text–Via (the text has
/// no net; the finding names the via's net only).
#[test]
fn t1e_via_in_the_l_notch_collides_with_the_box() {
    let (mut b, gnd, t) = board("L");
    let v = b.add_via(
        Point::new(AT.x + 30 * MIL, AT.y + 35 * MIL),
        10 * MIL,
        5 * MIL,
        Some(gnd),
    );
    let f = text_findings(&b, t, v);
    assert!(
        f.iter()
            .any(|(k, a)| *k == FindingKind::Clearance && *a == 0.0),
        "{f:?}"
    );
    assert!(f.iter().any(|(k, _)| *k == FindingKind::Short), "{f:?}");
    let g = from_model_with_text(b.board(), PlaneOpts::default(), font()).0;
    // the same short from the connectivity pass (clearance off)
    for opts in [
        CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
        CheckOpts {
            clearance: false,
            parallel: false,
            ..CheckOpts::default()
        },
    ] {
        let s: Vec<_> = check_all(&g, b.board(), None, &opts)
            .into_iter()
            .filter(|x| x.kind == FindingKind::Short)
            .collect();
        assert_eq!(s.len(), 1, "clearance {}: {s:?}", opts.clearance);
        assert_eq!(
            (s[0].objs.clone(), s[0].nets.clone()),
            (vec![v.0.min(t.0), v.0.max(t.0)], vec![gnd])
        );
    }
    // two texts overlapping: no net on either side, no short
    let t2 = b.add_text(
        Layer::Copper(0),
        Point::new(AT.x + MM / 2, AT.y),
        15 * MM / 10,
        "L",
    );
    b.take_changes();
    let g = from_model_with_text(b.board(), PlaneOpts::default(), font()).0;
    let f = check_all(
        &g,
        b.board(),
        None,
        &CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
    );
    assert!(!f
        .iter()
        .any(|x| x.kind == FindingKind::Short && x.objs.contains(&t2.0) && x.objs.contains(&t.0)));
}

/// Text–copper shorts in the live report: moving a text over vias and tracks
/// of two nets (on / off), live findings = a fresh check after every step.
#[test]
fn text_shorts_follow_edits_live() {
    use tr_geom::check::OnlineCheck;
    let (mut b, gnd, t) = board("L_L");
    let sig = b.net("SIG");
    for k in 0..6 {
        b.add_via(
            Point::new(AT.x + k * 700 * UM, AT.y + 2 * MM),
            10 * MIL,
            5 * MIL,
            Some(if k % 2 == 0 { gnd } else { sig }),
        );
    }
    b.add_track(
        Layer::Copper(0),
        Point::new(AT.x - MM, AT.y + 3 * MM),
        Point::new(AT.x + 5 * MM, AT.y + 3 * MM),
        200 * UM,
        Some(sig),
    );
    b.take_changes();
    let rule = ModelClearance::new(b.board());
    let (mut g, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
    let mut cache = PourCache::new(6 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let mut seen = 0;
    for step in 0..10 {
        let d = Point::new(
            if step % 3 == 2 { -MM / 2 } else { MM / 5 },
            if step < 5 { MM / 2 } else { -MM / 2 },
        );
        b.translate(t, d);
        if step == 6 {
            b.text_mut(t).unwrap().rotation = 30.0;
        }
        let ap = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &ap);
        let key = |f: &tr_geom::check::Finding| (f.kind, f.layer, f.objs.clone(), f.nets.clone());
        let mut got: Vec<_> = oc.findings().iter().map(key).collect();
        let mut want: Vec<_> = check_all(&g, b.board(), Some(&cache), &opts)
            .iter()
            .map(key)
            .collect();
        got.sort();
        want.sort();
        assert_eq!(got, want, "step {step}");
        seen += want
            .iter()
            .filter(|w| w.0 == FindingKind::Short && w.2.contains(&t.0))
            .count();
    }
    assert!(seen > 3, "the walk crosses copper: {seen} text shorts");
}

/// Fill of the board's only polygon as polygons.
fn fill(b: &Board) -> Vec<Shape> {
    let p = b.polygons().iter().next().unwrap();
    p.fill
        .as_ref()
        .unwrap()
        .iter()
        .map(|s| {
            Shape::Polygon(Poly {
                outer: s.outer.flatten(UM),
                holes: s.holes.iter().map(|h| h.flatten(UM)).collect(),
            })
        })
        .collect()
}

fn copper_at(f: &[Shape], p: Pt) -> bool {
    f.iter()
        .any(|s| distance(s, &Shape::Circle { c: p, r: 0 }) == 0.0)
}

/// Pour on GND around a text rotated by 30° (T1r): the hole is the box grown
/// by 10 mil with SQUARE corners in the text frame; edits re-pour
/// incrementally (= fresh), also for a mirrored text.
#[test]
fn t1r_pour_hole_is_the_box_plus_clearance_as_a_rectangle() {
    let (mut b, gnd, t) = board("_L_");
    b.text_mut(t).unwrap().rotation = 30.0;
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(2 * MM, 2 * MM),
            Point::new(38 * MM, 38 * MM),
        )),
        Some(gnd),
        PourSettings::default(),
    );
    b.add_via(
        Point::new(35 * MM, 35 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    b.take_changes();
    let rule = ModelClearance::new(b.board());
    let (mut g, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
    let mut cache = PourCache::new(6 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let cl = (10 * MIL) as f64;
    let check = |b: &BoardBuilder, step: usize| {
        let txt = b.board().texts().get(t).unwrap().clone();
        let r = text_box(b.board(), &txt, &ProbeFont).unwrap();
        let f = fill(b.board());
        let bx = Shape::Polygon(Poly {
            outer: r.to_vec(),
            holes: vec![],
        });
        // no copper closer than the clearance to the box
        for s in &f {
            assert!(
                distance(s, &bx) >= cl - NM as f64,
                "step {step}: copper {} from the box",
                distance(s, &bx)
            );
        }
        for i in 0..4 {
            let (p, prev, next) = (r[i], r[(i + 3) % 4], r[(i + 1) % 4]);
            let u = |a: Pt, q: Pt| {
                let (dx, dy) = ((a.x - q.x) as f64, (a.y - q.y) as f64);
                let l = dx.hypot(dy);
                (dx / l, dy / l)
            };
            let (a, c) = (u(p, prev), u(p, next));
            let at = |k: f64| {
                Pt::new(
                    p.x + (k * cl * (a.0 + c.0)).round() as Coord,
                    p.y + (k * cl * (a.1 + c.1)).round() as Coord,
                )
            };
            // square corner: the corner of the grown rectangle is no copper
            // (a rounded offset would have copper at 0.95 of the diagonal)
            assert!(!copper_at(&f, at(0.95)), "step {step}: corner {i} rounded");
            assert!(
                copper_at(&f, at(1.1)),
                "step {step}: copper beyond corner {i}"
            );
        }
    };
    check(&b, 0);
    for step in 1..5 {
        match step {
            2 => b.text_mut(t).unwrap().mirrored = true,
            3 => b.text_mut(t).unwrap().inverted = Some((25 * MM / 100, 25 * MM / 100)),
            _ => {}
        }
        b.translate(t, Point::new(7 * MM / 10, -MM / 3));
        cache.apply(&mut g, &mut b, &rule);
        check(&b, step);
        let mut c = BoardBuilder::from_board(b.board().clone());
        let r = ModelClearance::new(c.board());
        let (mut gg, _) = from_model_with_text(c.board(), PlaneOpts::default(), font());
        PourCache::new(6 * MM).pour_all(&mut gg, &mut c, &r);
        let area = |b: &Board| -> f64 {
            b.polygons()
                .iter()
                .next()
                .unwrap()
                .fill
                .as_ref()
                .unwrap()
                .iter()
                .map(|s| {
                    s.outer.signed_area().abs()
                        - s.holes.iter().map(|h| h.signed_area().abs()).sum::<f64>()
                })
                .sum()
        };
        let (ai, af) = (area(b.board()), area(c.board()));
        assert!(
            (ai - af).abs() < 1e-6 * af,
            "step {step}: incremental {ai} vs fresh {af}"
        );
    }
}
