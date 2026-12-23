#![allow(clippy::type_complexity)]
//! Copper text: tr-geom's text objects built with [`LoutFont`] (LOUT's stroke
//! font behind tr-geom's `TextGeometry` hook) against LOUT's own copper layer
//! image of the same board (run 14). Random strings (every printable ASCII
//! character, characters without a glyph, multi-line), heights, stroke widths,
//! rotations (0 / 90 / 45 / arbitrary), mirroring, designator / comment
//! texts of components, hidden texts, TrueType and barcode texts. The two
//! copper sets must agree within `EPS` (polygonization of the round strokes);
//! hidden texts must be absent from both, barcode texts are their bars (run
//! 24; tr-out draws barcodes since its run 21). Clearance findings of a
//! track against a text must match the exact capsule distance to LOUT's
//! stroke centre lines.

use std::sync::Arc;
use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::dist::distance;
use tr_geom::model::{from_model_with_text, TextCopper, TextGeom, TextGeometry};
use tr_geom::plane::PlaneOpts;
use tr_geom::shape::{Shape, MM, UM};
use tr_geom::synth::Rng;
use tr_geom_xcheck_lout::{compare, image_copper, Diff, LoutFont};
use tr_model::*;
use tr_out::image::{layer_image, OutLayer};

/// Allowed disagreement: tr-geom circumscribes the strokes with chord
/// tolerance 1 µm, the image evaluation flattens at 0.25 µm.
const EPS: tr_model::Coord = 2 * UM;

/// LOUT's font with the glyph copper model: these xchecks compare the ink
/// (since run 61 tr-geom's default text copper is the RefEDA text box).
struct LoutGlyphs;

impl TextGeometry for LoutGlyphs {
    fn geometry(&self, b: &Board, t: &Text) -> Option<TextGeom> {
        LoutFont.geometry(b, t)
    }
    fn copper(&self) -> TextCopper {
        TextCopper::Glyphs
    }
}

fn font() -> Option<Arc<dyn TextGeometry>> {
    Some(Arc::new(LoutGlyphs))
}

fn show(case: u32, d: &[Diff]) -> String {
    let mut s = format!("case {case}: {} disagreements\n", d.len());
    for x in d.iter().take(8) {
        s += &format!(
            "  {} at ({:.3}, {:.3}) mm, area {:.1} µm²\n",
            if x.only_in_a {
                "tr-geom only"
            } else {
                "LOUT only"
            },
            x.bbox.min.x as f64 / MM as f64,
            x.bbox.min.y as f64 / MM as f64,
            x.area / (UM as f64 * UM as f64)
        );
    }
    s
}

fn rand_string(r: &mut Rng) -> String {
    let n = r.range(1, 14);
    let mut s = String::new();
    for _ in 0..n {
        let c = match r.range(0, 20) {
            0 => '\n',
            1 => ['µ', 'Ω', '°', 'é'][r.range(0, 3) as usize],
            _ => char::from(r.range(32, 126) as u8),
        };
        s.push(c);
    }
    s
}

/// Random texts on copper layer 0 (and a few elsewhere), no other copper.
fn build(r: &mut Rng) -> (BoardBuilder, Vec<TextId>) {
    let mut b = Board::builder(2, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(60 * MM, 60 * MM)));
    let mut ids = Vec::new();
    for _ in 0..r.range(3, 10) {
        let h = r.range(5, 30) * MM / 10;
        let at = Point::new(r.range(8, 50) * MM, r.range(8, 50) * MM);
        let layer = if r.chance(0.85) {
            Layer::Copper(0)
        } else {
            Layer::Overlay(Side::Top)
        };
        let id = b.add_text(layer, at, h, &rand_string(r));
        let t = b.text_mut(id).unwrap();
        t.stroke_width = (h * r.range(5, 20) / 100).max(50 * UM);
        t.rotation = match r.range(0, 4) {
            0 | 1 => 0.0,
            2 => 90.0 * r.range(1, 3) as f64,
            3 => 45.0,
            _ => r.range(0, 3599) as f64 / 10.0,
        };
        t.mirrored = r.chance(0.3);
        match r.range(0, 9) {
            0 => {
                t.font = Font::TrueType {
                    name: "Sans".into(),
                    bold: false,
                    italic: false,
                }
            }
            1 => {
                t.font = Font::Barcode {
                    kind: "Code39".into(),
                }
            }
            2 => t.hidden = true,
            _ => {}
        }
        ids.push(id);
    }
    // a component whose designator / comment texts resolve from the owner
    let c = b.add_component("U17", "SOIC8", Point::new(30 * MM, 30 * MM), 0.0, Side::Top);
    b.component_mut(c).unwrap().comment = "LM358".into();
    for (role, key, y) in [
        (TextRole::Designator, ".Designator", 4),
        (TextRole::Comment, ".Comment", 56),
    ] {
        let id = b.add_text(Layer::Copper(0), Point::new(10 * MM, y * MM), MM, key);
        let t = b.text_mut(id).unwrap();
        t.component = Some(c);
        t.role = role;
        t.stroke_width = 150 * UM;
        ids.push(id);
    }
    b.take_changes();
    (b, ids)
}

#[test]
fn copper_text_matches_the_lout_image() {
    let mut r = Rng::new(0x7E47);
    let (mut texts, mut drawn, mut barcodes) = (0, 0, 0);
    for case in 0..60u32 {
        let (b, ids) = build(&mut r);
        let (g, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
        let mut ours: Vec<Shape> = Vec::new();
        for id in &ids {
            let t = b.board().texts().get(*id).unwrap();
            texts += 1;
            let o = g.get(id.0);
            let copper = t.layer == Layer::Copper(0);
            let visible = copper
                && !t.hidden
                && if matches!(t.font, Font::Barcode { .. }) {
                    // bars when the symbology encodes the string (run 24: tr-out draws them)
                    LoutFont.geometry(b.board(), t).is_some()
                } else {
                    tr_out::font::resolve(b.board(), t)
                        .chars()
                        .any(|c| !c.is_whitespace())
                };
            assert_eq!(
                o.is_some(),
                visible,
                "case {case}: text {:?} object presence (hidden {}, font {:?})",
                t.text,
                t.hidden,
                t.font
            );
            if let Some(o) = o {
                drawn += 1;
                barcodes += matches!(t.font, Font::Barcode { .. }) as usize;
                ours.push(o.part_on(0).unwrap().shape.clone());
            }
        }
        let a = tr_geom::boolean::union_all(
            ours.iter()
                .map(|s| tr_geom::boolean::to_polys(s, UM / 4, false))
                .collect::<Vec<_>>()
                .iter(),
        );
        let img = layer_image(b.board(), OutLayer::Copper(0));
        let lout = image_copper(&img).expect("supported image");
        let d = compare(&a, &lout, EPS);
        assert!(d.is_empty(), "{}", show(case, &d));
    }
    println!("copper text xcheck: {texts} texts, {drawn} drawn as copper ({barcodes} barcodes)");
    assert!(drawn > 200 && barcodes > 0);
}

/// A track next to a text: tr-geom's clearance finding carries the exact
/// distance between the track capsule and LOUT's stroke capsules.
#[test]
fn text_clearance_uses_the_output_ink() {
    let mut r = Rng::new(0xC1EA);
    let mut found = 0;
    for case in 0..40u32 {
        let mut b = Board::builder(2, 16 * MM / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 40 * MM)));
        let gap = r.range(100, 400) * UM;
        b.add_rule("C", 1, Scope::All, Scope::All, RuleKind::Clearance { gap });
        let n = b.net("SIG");
        let id = b.add_text(
            Layer::Copper(0),
            Point::new(10 * MM, 10 * MM),
            2 * MM,
            "E8&Q",
        );
        let t = b.text_mut(id).unwrap();
        t.rotation = r.range(0, 359) as f64;
        t.mirrored = r.chance(0.5);
        t.stroke_width = 200 * UM;
        let y = 10 * MM + r.range(-3000, 3000) * UM;
        b.add_track(
            Layer::Copper(0),
            Point::new(4 * MM, y),
            Point::new(16 * MM, y + r.range(-2, 2) * MM),
            150 * UM,
            Some(n),
        );
        b.take_changes();
        let (g, _) = from_model_with_text(b.board(), PlaneOpts::default(), font());
        let f = check_all(
            &g,
            b.board(),
            None,
            &CheckOpts {
                parallel: false,
                ..CheckOpts::default()
            },
        );
        let tr = b.board().tracks().iter().next().unwrap();
        let cap = Shape::Capsule {
            a: tr.start,
            b: tr.end,
            hw: tr.width / 2,
        };
        let t = b.board().texts().get(id).unwrap();
        let geom = LoutFont.geometry(b.board(), t).unwrap();
        let tr_geom::model::TextGeom::Strokes { lines, width } = geom else {
            unreachable!()
        };
        let exact = lines
            .iter()
            .flat_map(|l| {
                l.windows(2)
                    .map(|w| Shape::Capsule {
                        a: w[0],
                        b: w[1],
                        hw: width / 2,
                    })
                    .collect::<Vec<_>>()
            })
            .map(|s| distance(&s, &cap))
            .fold(f64::INFINITY, f64::min);
        let hit = f
            .iter()
            .find(|x| x.kind == FindingKind::Clearance && x.objs.contains(&id.0));
        if exact < gap as f64 - 2.0 * UM as f64 {
            let h = hit
                .unwrap_or_else(|| panic!("case {case}: exact {exact} < gap {gap} but no finding"));
            found += 1;
            // the text area is circumscribed (≤ 1 µm + slack outside the ink)
            assert!(
                h.actual <= exact.max(0.0) + 1e-9 && h.actual >= exact - 2.0 * UM as f64,
                "case {case}: finding {} vs exact {exact}",
                h.actual
            );
        } else if exact > gap as f64 + 2.0 * UM as f64 {
            assert!(
                hit.is_none(),
                "case {case}: exact {exact} > gap {gap} but a finding {hit:?}"
            );
        }
    }
    assert!(found > 5, "only {found} violating cases");
}

/// Probe T1 (RefEDA R20261106T0407): the text box of LOUT's stroke font
/// against RefEDA's boxes (offsets from the text location, mil; height
/// 1.5 mm, stroke 0.15 mm, unrotated). Prints the differences – the shared
/// stroke font is not RefEDA's glyph set yet, so only the stroke-width part
/// (box = centre lines ± the full width) is asserted: every box's left edge
/// lies one stroke width before the leftmost centre-line point.
#[test]
fn t1_text_box_with_the_lout_font() {
    let refeda: [(&str, (f64, f64, f64, f64)); 5] = [
        ("x", (-5.905, -5.905, 45.263, 45.263)),
        ("X", (-5.905, -5.905, 45.263, 64.941)),
        ("_", (-5.905, -15.745, 45.263, -3.934)),
        (".", (-5.905, -5.905, 15.745, 15.745)),
        ("W_g", (-5.905, -25.584, 163.335, 64.941)),
    ];
    let mil = tr_model::units::UNITS_PER_MIL as f64;
    let mut b = Board::builder(2, 16 * MM / 10);
    let at = Point::new(10 * MM, 10 * MM);
    for (s, want) in refeda {
        let id = b.add_text(Layer::Copper(0), at, 15 * MM / 10, s);
        b.text_mut(id).unwrap().stroke_width = 15 * MM / 100;
        let t = b.board().texts().get(id).unwrap().clone();
        let r = tr_geom::model::text_box(b.board(), &t, &LoutFont).expect("box");
        let got = (
            (r[0].x - at.x) as f64 / mil,
            (r[0].y - at.y) as f64 / mil,
            (r[2].x - at.x) as f64 / mil,
            (r[2].y - at.y) as f64 / mil,
        );
        println!("T1 box {s:>4}: lout ({:8.3}, {:8.3})…({:8.3}, {:8.3})  refeda ({:8.3}, {:8.3})…({:8.3}, {:8.3})", got.0, got.1, got.2, got.3, want.0, want.1, want.2, want.3);
        let Some(TextGeom::Strokes { lines, width }) = LoutFont.geometry(b.board(), &t) else {
            panic!("stroke text")
        };
        let minx = lines.iter().flatten().map(|p| p.x).min().unwrap();
        assert_eq!(
            r[0].x,
            minx - width,
            "{s}: box = centre lines - the full width"
        );
    }
}
