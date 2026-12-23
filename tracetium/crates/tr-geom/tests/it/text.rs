//! Copper text through a [`TextGeometry`] provider (run 13). tr-geom has no
//! font; the tests use a toy provider ("box font": every character is the
//! closed outline of its cell, drawn as strokes) to check that copper texts
//! are clearance objects, pour obstacles and follow edits – and that without
//! a provider (or for hidden / non-copper texts) nothing changes. Since run
//! 61 (probe T1) the default copper of a text is its box; the run-13 tests
//! below pin the `Glyphs` model through a provider override, the T1 tests at
//! the end the `Box` model.

use std::sync::Arc;
use tr_geom::board::{GeomBoard, Kind};
use tr_geom::check::{check_all, CheckOpts, FindingKind, OnlineCheck};
use tr_geom::dist::distance;
use tr_geom::model::{
    from_model, from_model_with_text, ModelClearance, PourCache, TextCopper, TextGeom, TextGeometry,
};
use tr_geom::plane::PlaneOpts;
use tr_geom::shape::{Pt, Shape, MM, NM, UM};
use tr_model::*;

/// Box font: character k of the string is the closed rectangle
/// [x0 + k·0.8h, x0 + k·0.8h + 0.6h] × [y0, y0 + h] (stroke centre lines),
/// spaces are empty; no rotation / mirroring (the tests do not need them).
struct BoxFont;

impl BoxFont {
    fn lines(t: &Text) -> Vec<Vec<Pt>> {
        let h = t.height;
        t.text
            .chars()
            .enumerate()
            .filter(|(_, c)| !c.is_whitespace())
            .map(|(k, _)| {
                let x = t.position.x + k as Coord * h * 8 / 10;
                let y = t.position.y;
                let w = h * 6 / 10;
                vec![
                    Pt::new(x, y),
                    Pt::new(x + w, y),
                    Pt::new(x + w, y + h),
                    Pt::new(x, y + h),
                    Pt::new(x, y),
                ]
            })
            .collect()
    }
}

impl TextGeometry for BoxFont {
    fn geometry(&self, _b: &Board, t: &Text) -> Option<TextGeom> {
        let lines = BoxFont::lines(t);
        (!lines.is_empty()).then_some(TextGeom::Strokes {
            lines,
            width: t.stroke_width,
        })
    }
    fn copper(&self) -> TextCopper {
        TextCopper::Glyphs
    }
}

/// The box font with the glyph copper model (runs 13–60).
fn font() -> Option<Arc<dyn TextGeometry>> {
    Some(Arc::new(BoxFont))
}

/// True stroke capsules of a text (for exact distances).
fn capsules(t: &Text) -> Vec<Shape> {
    BoxFont::lines(t)
        .iter()
        .flat_map(|l| {
            l.windows(2)
                .map(|w| Shape::Capsule {
                    a: w[0],
                    b: w[1],
                    hw: t.stroke_width / 2,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

const GAP: Coord = 200 * UM;

fn board() -> (BoardBuilder, NetId, TextId) {
    let mut b = Board::builder(2, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "C",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: GAP },
    );
    let gnd = b.net("GND");
    let t = b.add_text(
        Layer::Copper(0),
        Point::new(10 * MM, 10 * MM),
        2 * MM,
        "AB C",
    );
    b.take_changes();
    (b, gnd, t)
}

fn geom(b: &Board) -> GeomBoard {
    from_model_with_text(b, PlaneOpts::default(), font()).0
}

#[test]
fn texts_are_not_copper_without_a_provider() {
    let (b, _, t) = board();
    let g = from_model(b.board());
    assert!(g.get(t.0).is_none());
    let g = geom(b.board());
    let o = g.get(t.0).expect("copper text object");
    assert_eq!((o.kind, o.net), (Kind::Text, None));
    assert!(o.part_on(0).is_some() && o.part_on(1).is_none());
}

#[test]
fn hidden_and_silkscreen_texts_are_not_copper() {
    let (mut b, _, t) = board();
    b.text_mut(t).unwrap().hidden = true;
    let s = b.add_text(Layer::Overlay(Side::Top), Point::new(MM, MM), MM, "SILK");
    let g = geom(b.board());
    assert!(g.get(t.0).is_none() && g.get(s.0).is_none());
}

#[test]
fn text_clearance_is_measured_to_its_strokes() {
    let (mut b, gnd, t) = board();
    // a track 150 µm below the bottom stroke edge of the first glyph: violation
    let y = 10 * MM - 2 * MM / 10 / 2 - 150 * UM - 100 * UM;
    let tr = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y),
        Point::new(11 * MM, y),
        200 * UM,
        Some(gnd),
    );
    // a track inside the third glyph's cell ("C" at index 3), 300 µm from every stroke: no violation
    let x3 = 10 * MM + 3 * 2 * MM * 8 / 10;
    let ok = b.add_track(
        Layer::Copper(0),
        Point::new(x3 + 600 * UM, 11 * MM),
        Point::new(x3 + 600 * UM, 11 * MM),
        200 * UM,
        Some(gnd),
    );
    let g = geom(b.board());
    let f = check_all(
        &g,
        b.board(),
        None,
        &CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
    );
    let txt = b.board().texts().get(t).unwrap().clone();
    let pair = |id: u64| {
        f.iter().find(|x| {
            x.kind == FindingKind::Clearance && x.objs.contains(&t.0) && x.objs.contains(&id)
        })
    };
    let v = pair(tr.0).expect("text / track violation");
    let truth = capsules(&txt)
        .iter()
        .map(|c| {
            distance(
                c,
                &Shape::Capsule {
                    a: Pt::new(5 * MM, y),
                    b: Pt::new(11 * MM, y),
                    hw: 100 * UM,
                },
            )
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        (v.actual - truth).abs() <= 2.0 * UM as f64,
        "measured {} vs true {truth}",
        v.actual
    );
    assert!((truth - 150.0 * UM as f64).abs() < 1.0, "{truth}");
    assert_eq!(v.required, GAP);
    assert!(
        pair(ok.0).is_none(),
        "track inside a glyph cell keeps the gap"
    );
}

#[test]
fn pours_keep_clear_of_copper_text_and_follow_text_edits() {
    let (mut b, gnd, t) = board();
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(2 * MM, 2 * MM),
            Point::new(38 * MM, 28 * MM),
        )),
        Some(gnd),
        PourSettings::default(),
    );
    // an anchor for the pour
    b.add_via(
        Point::new(30 * MM, 20 * MM),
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
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let fill_gap = |b: &BoardBuilder| {
        let txt = b.board().texts().get(t).unwrap().clone();
        let poly = b.board().polygons().iter().next().unwrap();
        let caps = capsules(&txt);
        let mut m = f64::INFINITY;
        for s in poly.fill.as_ref().unwrap() {
            for c in std::iter::once(&s.outer).chain(s.holes.iter()) {
                let r = c.flatten(UM);
                for i in 0..r.len() {
                    let e = Shape::Capsule {
                        a: r[i],
                        b: r[(i + 1) % r.len()],
                        hw: 0,
                    };
                    for cap in &caps {
                        m = m.min(distance(cap, &e));
                    }
                }
            }
        }
        m
    };
    let area = |b: &BoardBuilder| {
        b.board()
            .polygons()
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
            .sum::<f64>()
    };
    let m0 = fill_gap(&b);
    assert!(
        m0 >= GAP as f64 - NM as f64,
        "pour copper {m0} from the text strokes < {GAP}"
    );
    assert!(
        m0 < GAP as f64 + 20.0 * UM as f64,
        "pour keeps the rule, not much more: {m0}"
    );
    let a0 = area(&b);
    // the glyph cells are closed: the copper inside them is dead and removed
    let no_text = {
        let mut c = BoardBuilder::from_board(b.board().clone());
        c.remove(t);
        c.take_changes();
        let r = ModelClearance::new(c.board());
        let (mut gg, _) = from_model_with_text(c.board(), PlaneOpts::default(), font());
        PourCache::new(6 * MM).pour_all(&mut gg, &mut c, &r);
        area(&c)
    };
    assert!(a0 < no_text, "the text takes copper away");
    // move the text: the pour follows incrementally, the live report equals a fresh check
    for step in 0..6 {
        let d = Point::new(if step % 2 == 0 { 3 * MM } else { -MM }, MM / 2);
        b.translate(t, d);
        // run 24: invert it for a few steps (box knocked out of the pour)
        match step {
            2 => b.text_mut(t).unwrap().inverted = Some((300 * UM, 200 * UM)),
            5 => b.text_mut(t).unwrap().inverted = None,
            _ => {}
        }
        let ap = cache.apply(&mut g, &mut b, &rule);
        assert!(ap.synced.contains(&t.0), "text edit synced");
        oc.update(&g, b.board(), &rule, Some(&cache), &ap);
        let mut got: Vec<_> = oc
            .findings()
            .iter()
            .map(|f| (f.kind, f.objs.clone()))
            .collect();
        let mut want: Vec<_> = check_all(&g, b.board(), Some(&cache), &opts)
            .iter()
            .map(|f| (f.kind, f.objs.clone()))
            .collect();
        got.sort();
        want.sort();
        assert_eq!(got, want, "step {step}");
        let m = fill_gap(&b);
        assert!(
            m >= GAP as f64 - NM as f64,
            "step {step}: pour copper {m} from the moved text"
        );
        // incremental pour = fresh pour
        let mut c = BoardBuilder::from_board(b.board().clone());
        let r = ModelClearance::new(c.board());
        let (mut gg, _) = from_model_with_text(c.board(), PlaneOpts::default(), font());
        PourCache::new(6 * MM).pour_all(&mut gg, &mut c, &r);
        assert!(
            (area(&b) - area(&c)).abs() < 1e-6 * area(&c),
            "step {step}: incremental {} vs fresh {}",
            area(&b),
            area(&c)
        );
    }
    // hide it: the pour flows back
    b.text_mut(t).unwrap().hidden = true;
    cache.apply(&mut g, &mut b, &rule);
    assert!(g.get(t.0).is_none());
    assert!(
        (area(&b) - no_text).abs() < 1e-6 * no_text,
        "hidden text: {} vs {no_text}",
        area(&b)
    );
}

/// Run 14: a copper text on a negative plane layer is a void of its glyph
/// area – the plane copper keeps out of every stroke, the void follows text
/// edits incrementally (= a fresh build), a hidden text or a board without a
/// provider leaves the plane whole, and the text is no copper object there.
#[test]
fn text_on_a_plane_layer_is_a_void() {
    use tr_geom::boolean::{self, area};
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let gnd = b.net("GND");
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            *kind = CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
    }
    b.stackup(st);
    b.add_via(
        Point::new(30 * MM, 20 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    let t = b.add_text(
        Layer::Copper(1),
        Point::new(10 * MM, 10 * MM),
        2 * MM,
        "AB C",
    );
    b.take_changes();
    let plane_area = |g: &GeomBoard| -> f64 {
        let v: Vec<Shapes> = g
            .plane_objs()
            .filter(|o| o.part_on(1).is_some())
            .map(|o| boolean::to_polys(&o.part_on(1).unwrap().shape, UM, false))
            .collect();
        area(&boolean::union_all(v.iter()))
    };
    let plane_gap = |g: &GeomBoard, b: &Board| -> f64 {
        let txt = b.texts().get(t).unwrap().clone();
        let caps = capsules(&txt);
        let mut m = f64::INFINITY;
        for o in g.plane_objs().filter(|o| o.part_on(1).is_some()) {
            let c = g.core(o.id, 1);
            for cap in &caps {
                m = m.min(tr_geom::dist::core_distance(
                    &tr_geom::dist::core_of(cap, UM),
                    c,
                ));
            }
        }
        m
    };
    use tr_geom::boolean::Shapes;
    let (g0, _) = from_model_with_text(b.board(), PlaneOpts::default(), None);
    let whole = plane_area(&g0);
    let (mut g, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
    assert!(
        g.get(t.0).is_none(),
        "a text on a plane layer is no copper object"
    );
    let a = plane_area(&g);
    // 3 closed cells of 1.2 × 2 mm outline, 0.2 mm strokes: the void includes the stroke area
    assert!(
        a < whole - 3.0 * 1.2 * 0.2 * (MM * MM) as f64,
        "void area: {whole} → {a}"
    );
    assert!(
        plane_gap(&g, b.board()) >= -1.0,
        "plane copper overlaps the text strokes"
    );
    // edits through PourCache: move, hide, show – incremental = fresh
    let rule = ModelClearance::new(b.board());
    let mut cache = PourCache::new(6 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    for step in 0..5 {
        match step {
            3 => b.text_mut(t).unwrap().hidden = true,
            4 => b.text_mut(t).unwrap().hidden = false,
            _ => {
                b.translate(t, Point::new(4 * MM, MM));
            }
        }
        let ap = cache.apply(&mut g, &mut b, &rule);
        assert!(ap.synced.contains(&t.0));
        let (fresh, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
        let (ai, af) = (plane_area(&g), plane_area(&fresh));
        assert!(
            (ai - af).abs() < 1e-9 * af,
            "step {step}: incremental {ai} vs fresh {af}"
        );
        if step == 3 {
            assert!(
                (ai - whole).abs() < 1e-9 * whole,
                "hidden text leaves the plane whole"
            );
        } else {
            assert!(ai < whole - 1e6, "step {step}: void missing");
            assert!(
                plane_gap(&g, b.board()) >= -1.0,
                "step {step}: plane copper on the text"
            );
        }
    }
}

/// Inverted text (tr-model 0.10.0 `Text::inverted`, run 24): the copper is the
/// box (glyph box grown by the margins) minus the glyphs – the margin is
/// copper, a glyph stroke is not, an other-net via in the margin violates.
#[test]
fn inverted_text_is_its_box_minus_the_glyphs() {
    let (mut b, gnd, t) = board();
    let m = 300 * UM;
    b.text_mut(t).unwrap().inverted = Some((m, m));
    b.take_changes();
    let g = geom(b.board());
    let o = g.get(t.0).expect("copper text object");
    let tx = b
        .board()
        .texts()
        .iter()
        .find(|x| x.id == t)
        .unwrap()
        .clone();
    let inside = |p: Pt| distance(o.shape(), &Shape::Circle { c: p, r: 0 }) == 0.0;
    // RefEDA's text box (probe T1, run 61): centre lines ± the full stroke
    // width, + the border: [x0 - sw - m, …] × [y0 - sw - m, y0 + h + sw + m]
    let (x0, y0, h, sw) = (
        tx.position.x,
        tx.position.y,
        tx.height,
        tx.stroke_width.max(1),
    );
    let below = Pt::new(x0 + h / 4, y0 - sw / 2 - m / 2);
    assert!(inside(below), "margin below the glyphs is copper");
    assert!(
        inside(Pt::new(x0 + h * 3 / 10, y0 + h / 2)),
        "a glyph counter is copper (inside the box, off the strokes)"
    );
    assert!(
        !inside(Pt::new(x0 + sw / 4, y0 + h / 2)),
        "a glyph stroke is a hole"
    );
    assert!(
        inside(Pt::new(x0 - sw - m + 10 * UM, y0)),
        "inside the box (beyond the ink box)"
    );
    assert!(
        !inside(Pt::new(x0 - sw - m - 10 * UM, y0)),
        "outside the box"
    );
    // an other-net via in the bottom margin: a clearance finding only when inverted
    // 50 µm from the box, 350 + sw/2 µm from the ink (rule 200 µm)
    b.add_via(
        Point::new(below.x + 2 * MM, y0 - sw - m - 100 * UM),
        100 * UM,
        50 * UM,
        Some(gnd),
    );
    b.take_changes();
    let g = geom(b.board());
    let n_inv = check_all(&g, b.board(), None, &CheckOpts::default())
        .iter()
        .filter(|f| f.kind == FindingKind::Clearance && f.objs.contains(&t.0))
        .count();
    b.text_mut(t).unwrap().inverted = None;
    b.take_changes();
    let g = geom(b.board());
    let n_plain = check_all(&g, b.board(), None, &CheckOpts::default())
        .iter()
        .filter(|f| f.kind == FindingKind::Clearance && f.objs.contains(&t.0))
        .count();
    assert_eq!((n_inv, n_plain), (1, 0));
}

/// The inverted box follows the text rotation (box in the text's frame).
#[test]
fn inverted_box_is_aligned_with_the_text() {
    use tr_geom::boolean::{self, area};
    use tr_geom::model::inverted_box;
    use tr_geom::shape::Poly;
    let tol = UM;
    let at = Pt::new(5 * MM, 5 * MM);
    // ink: a 2 × 1 mm bar from `at` along +x, rotated by 30°
    let rot = 30.0f64;
    let (s, c) = rot.to_radians().sin_cos();
    let w = |x: Coord, y: Coord| {
        Pt::new(
            at.x + (x as f64 * c - y as f64 * s).round() as Coord,
            at.y + (x as f64 * s + y as f64 * c).round() as Coord,
        )
    };
    let bar = Poly {
        outer: vec![w(0, 0), w(2 * MM, 0), w(2 * MM, MM), w(0, MM)],
        holes: vec![],
    };
    let ink = boolean::to_polys(&Shape::Polygon(bar), tol, false);
    let m = (MM / 2, MM / 4);
    let cu = inverted_box(&ink, at, rot, m, tol).expect("box");
    // aligned box: (2 + 1) × (1 + 0.5) mm minus the 2 × 1 mm bar = 2.5 mm²
    let a = area(&cu) / (MM as f64 * MM as f64);
    assert!(
        (a - 2.5).abs() < 1e-3,
        "area {a} mm² (an axis-aligned box would be larger)"
    );
    assert!(inverted_box(&Vec::new(), at, rot, m, tol).is_none());
}
