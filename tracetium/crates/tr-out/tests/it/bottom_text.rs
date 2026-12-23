//! Owner feedback (main TASKS, Gerber "grain"): bottom-silk text mirrored outside the board and a "scribble block"
//! on silk_bot. Reproduced on synthetic boards with bottom-side texts (no private data):
//!
//! 1. **Flip consistency** – a part with its texts flipped to the bottom (tr-model convention: positions mirrored in
//!    X about the component reference, `mirrored = true`, text rotation `−θ`, which is what mirror-first-then-rotate
//!    gives for a physically flipped text) must give exactly the mirror image of the top-side silk. A text that is
//!    inside the board on the top stays inside after the flip.
//! 2. **Diagnostics** – a text whose ink leaves the board outline's bounding box and a text whose stroke is at least
//!    its height (every glyph collapses to one dot → a solid bar, the likely "scribble block") are drawn but counted
//!    in `LayerImage::skipped`, so the export messages name them.

use tr_model::{units::mm, Board, BoardBuilder, Contour, Layer, Point, Rect, Side, TextRole};
use tr_out::geom::Pt;
use tr_out::gerber::Prim;
use tr_out::image::{layer_image, OutLayer, TEXT_OUTSIDE_OUTLINE, TEXT_STROKE_GE_HEIGHT};

const W: f64 = 60.0;
const H: f64 = 40.0;

struct Case {
    s: &'static str,
    comp: (f64, f64),
    comp_rot: f64,
    at: (f64, f64),
    rot: f64,
    h: f64,
    w: f64,
    role: TextRole,
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    let texts = [
        ("R12", TextRole::Designator),
        ("10k 1%", TextRole::Free),
        ("U7\nREV B", TextRole::Free),
    ];
    let mut k = 0;
    for rot in [0.0, 45.0, 90.0, 180.0, 270.0, 315.0] {
        for comp_rot in [0.0, 90.0] {
            for (s, role) in texts {
                let cx = 15.0 + (k % 6) as f64 * 15.0;
                let cy = 8.0 + (k / 6 % 4) as f64 * 8.0;
                v.push(Case {
                    s,
                    comp: (cx, cy),
                    comp_rot,
                    at: (cx - 1.5, cy + 1.0),
                    rot,
                    h: 1.0 + (k % 3) as f64 * 0.25,
                    w: 0.12 + (k % 4) as f64 * 0.02,
                    role,
                });
                k += 1;
            }
        }
    }
    v
}

fn board(cs: &[Case], bottom: bool) -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    // wide enough that every case is inside on both sides (cx 15 … 90, texts ≤ 12 mm)
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(2.0 * W, H),
    )));
    for (i, c) in cs.iter().enumerate() {
        let side = if bottom { Side::Bottom } else { Side::Top };
        let comp = b.add_component(
            &format!("X{i}"),
            "SYN",
            Point::mm(c.comp.0, c.comp.1),
            c.comp_rot,
            side,
        );
        let (x, y) = if bottom {
            (2.0 * c.comp.0 - c.at.0, c.at.1)
        } else {
            c.at
        };
        let s = if c.role == TextRole::Designator {
            ".Designator"
        } else {
            c.s
        };
        let t = b.add_text(Layer::Overlay(side), Point::mm(x, y), mm(c.h), s);
        let tm = b.text_mut(t).unwrap();
        tm.stroke_width = mm(c.w);
        tm.rotation = if bottom {
            (360.0 - c.rot) % 360.0
        } else {
            c.rot
        };
        tm.mirrored = bottom;
        tm.component = Some(comp);
        tm.role = c.role;
    }
    b.build()
}

/// Line primitives as (a, b) with a ≤ b, sorted; mirrored about x = mx when given.
fn lines(b: &Board, side: Side, mirror_about: Option<i64>) -> Vec<(Pt, Pt)> {
    let img = layer_image(b, OutLayer::Silk(side));
    let mut v: Vec<(Pt, Pt)> = img
        .prims
        .iter()
        .filter_map(|p| match p {
            Prim::Line { a, b, .. } => Some((*a, *b)),
            _ => None,
        })
        .map(|(a, b)| match mirror_about {
            Some(mx) => (Pt::new(2 * mx - a.x, a.y), Pt::new(2 * mx - b.x, b.y)),
            None => (a, b),
        })
        .map(|(a, b)| {
            if (a.x, a.y) <= (b.x, b.y) {
                (a, b)
            } else {
                (b, a)
            }
        })
        .collect();
    v.sort_by_key(|(a, b)| (a.x, a.y, b.x, b.y));
    v
}

#[test]
fn flipped_part_texts_are_the_mirror_image_of_the_top_side() {
    // one case per board so each text is mirrored about its own component reference
    for (i, c) in cases().into_iter().enumerate() {
        let mx = (c.comp.0 * 1e6).round() as i64;
        let cs = [c];
        let top = board(&cs, false);
        let bot = board(&cs, true);
        let want = lines(&top, Side::Top, Some(mx));
        let got = lines(&bot, Side::Bottom, None);
        assert!(!want.is_empty(), "case {i}: no strokes");
        assert_eq!(want.len(), got.len(), "case {i}: stroke count");
        for (k, (w, g)) in want.iter().zip(&got).enumerate() {
            let d = (w.0.x - g.0.x)
                .abs()
                .max((w.0.y - g.0.y).abs())
                .max((w.1.x - g.1.x).abs())
                .max((w.1.y - g.1.y).abs());
            assert!(d <= 2, "case {i} stroke {k}: {w:?} vs {g:?}");
        }
        // inside on top → inside after the flip (the top cases are all inside the board)
        for (b, side) in [(&top, Side::Top), (&bot, Side::Bottom)] {
            let img = layer_image(b, OutLayer::Silk(side));
            assert!(
                !img.skipped.contains_key(TEXT_OUTSIDE_OUTLINE),
                "case {i} {side:?}: {:?}",
                img.skipped
            );
        }
    }
}

fn one_text(at: (f64, f64), h: f64, w: f64, rot: f64, mirrored: bool) -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(Point::ORIGIN, Point::mm(W, H))));
    let t = b.add_text(
        Layer::Overlay(Side::Bottom),
        Point::mm(at.0, at.1),
        mm(h),
        "REV 3",
    );
    let tm = b.text_mut(t).unwrap();
    tm.stroke_width = mm(w);
    tm.rotation = rot;
    tm.mirrored = mirrored;
    b.build()
}

fn notes(b: &Board) -> std::collections::BTreeMap<&'static str, usize> {
    layer_image(b, OutLayer::Silk(Side::Bottom)).skipped
}

#[test]
fn bottom_text_near_edges_is_reported_only_when_its_ink_leaves_the_board() {
    // "REV 3", h 2 mm, w 0.2 mm: u = 0.225 mm, ink width 4 · 1.55 + 1.1 = 7.3 mm (5th glyph ends it), ink height 0 … 2 mm.
    // mirrored, anchor 1 mm from the left edge → runs left, outside (the reported symptom)
    let n = notes(&one_text((1.0, 5.0), 2.0, 0.2, 0.0, true));
    assert_eq!(n.get(TEXT_OUTSIDE_OUTLINE), Some(&1), "{n:?}");
    // the same text placed as a flip of an inside text: anchor 10 mm from the left edge → inside
    let n = notes(&one_text((10.0, 5.0), 2.0, 0.2, 0.0, true));
    assert!(n.is_empty(), "{n:?}");
    // near every edge, each orientation, just inside: no note
    for (at, rot) in [
        ((W - 0.5, 5.0), 0.0),   // mirrored 0°: x W−7.8 … W−0.5
        ((0.5, 5.0), 180.0),     // mirrored 180°: runs right, y 3 … 5
        ((20.0, H - 0.5), 90.0), // mirrored 90°: runs down, x 18 … 20
        ((20.0, 0.5), 270.0),    // mirrored 270°: runs up, x 20 … 22
    ] {
        let n = notes(&one_text(at, 2.0, 0.2, rot, true));
        assert!(n.is_empty(), "{at:?} {rot}: {n:?}");
    }
    // and just outside: 0.1 mm beyond each edge
    for (at, rot) in [
        ((W + 0.1, 5.0), 0.0),
        ((7.2, 5.0), 0.0),
        ((20.0, H + 0.1), 90.0),
        ((20.0, -0.1), 270.0),
        ((10.0, H - 1.9), 0.0),
    ] {
        let n = notes(&one_text(at, 2.0, 0.2, rot, true));
        assert_eq!(n.get(TEXT_OUTSIDE_OUTLINE), Some(&1), "{at:?} {rot}: {n:?}");
    }
}

#[test]
fn stroke_at_least_as_wide_as_the_text_is_reported() {
    // normal
    assert!(notes(&one_text((20.0, 20.0), 1.0, 0.15, 0.0, true)).is_empty());
    // w = h and w > h: every glyph is one dot → a bar of overlapping dots (the "scribble block")
    for w in [1.0, 2.5] {
        let b = one_text((20.0, 20.0), 1.0, w, 0.0, true);
        let n = notes(&b);
        assert_eq!(n.get(TEXT_STROKE_GE_HEIGHT), Some(&1), "{w}: {n:?}");
        // still drawn
        let img = layer_image(&b, OutLayer::Silk(Side::Bottom));
        assert!(!img.prims.is_empty());
    }
}

#[test]
fn notes_reach_the_output_package() {
    let b = one_text((1.0, 5.0), 1.0, 1.0, 0.0, true);
    let files = tr_out::fabrication_set(&b, &tr_out::gerber::GerberOptions::default());
    let silk = files
        .iter()
        .find(|f| f.name.contains("silk_bot"))
        .expect("silk_bot file");
    let what: Vec<&str> = silk.skipped.iter().map(|(w, _)| *w).collect();
    assert!(what.contains(&TEXT_OUTSIDE_OUTLINE), "{what:?}");
    assert!(what.contains(&TEXT_STROKE_GE_HEIGHT), "{what:?}");
}

/// Ink box (stroke centre lines grown by half the stroke width), nm: (min x, min y, max x, max y).
fn ink_box(b: &Board, w_mm: f64) -> (i64, i64, i64, i64) {
    let hw = (w_mm * 1e6 / 2.0).round() as i64;
    let v = lines(b, Side::Bottom, None);
    assert!(!v.is_empty());
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (a, c) in v {
        for p in [a, c] {
            x0 = x0.min(p.x - hw);
            y0 = y0.min(p.y - hw);
            x1 = x1.max(p.x + hw);
            y1 = y1.max(p.y + hw);
        }
    }
    (x0, y0, x1, y1)
}

/// the model notes LOUT 26b (tr-model 0.10.0, observed on RefEDA's own Gerber as a black box): a mirrored bottom text
/// at rotation 0 has its right ink edge exactly at the stored location and runs left of it, ink above the anchor;
/// at rotation 270 the ink lies at x ≥ x0 and y ≥ y0 ("mirror local X, then rotate CCW"). Pins tr-out's convention
/// to that observation (an off-board bottom silk is therefore a placement in the design, reported by
/// `TEXT_OUTSIDE_OUTLINE`, not an anchor error in tr-out).
#[test]
fn mirrored_anchor_matches_the_reference_observation() {
    let (ax, ay) = (30.0, 20.0);
    let (nx, ny) = ((ax * 1e6) as i64, (ay * 1e6) as i64);
    let tol = 2_000; // 2 µm
    let (x0, y0, x1, y1) = ink_box(&one_text((ax, ay), 5.0, 0.3, 0.0, true), 0.3);
    assert!((x1 - nx).abs() <= tol, "right ink edge {x1} vs anchor {nx}");
    assert!(x0 < nx - 10_000_000, "runs left of the anchor: {x0}");
    assert!(
        (y0 - ny).abs() <= tol,
        "ink starts at the anchor height: {y0} vs {ny}"
    );
    assert!(y1 > ny && y1 <= ny + 5_000_000 + tol, "{y1}");
    let (x0, y0, _, _) = ink_box(&one_text((ax, ay), 5.0, 0.3, 270.0, true), 0.3);
    assert!(
        x0 >= nx - tol && y0 >= ny - tol,
        "270°: ({x0}, {y0}) vs ({nx}, {ny})"
    );
    // the unmirrored top-side convention stays the mirror image: left ink edge at the anchor
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(Point::ORIGIN, Point::mm(W, H))));
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(ax, ay),
        mm(5.0),
        "REV 3",
    );
    b.text_mut(t).unwrap().stroke_width = mm(0.3);
    let top = b.build();
    let v = lines(&top, Side::Top, None);
    let lx = v.iter().flat_map(|(a, c)| [a.x, c.x]).min().unwrap() - 150_000;
    assert!((lx - nx).abs() <= tol, "top left ink edge {lx} vs {nx}");
}

fn inverted_text(at: (f64, f64), rot: f64, mirrored: bool, margin: (f64, f64)) -> Board {
    let mut bb = BoardBuilder::new(2, mm(1.6));
    bb.outline(Contour::rect(Rect::new(Point::ORIGIN, Point::mm(W, H))));
    let t = bb.add_text(
        Layer::Overlay(Side::Bottom),
        Point::mm(at.0, at.1),
        mm(2.0),
        "REV 3",
    );
    let tm = bb.text_mut(t).unwrap();
    tm.stroke_width = mm(0.2);
    tm.rotation = rot;
    tm.mirrored = mirrored;
    tm.inverted = Some((mm(margin.0), mm(margin.1)));
    bb.build()
}

/// tr-model 0.10.0 `Text::inverted` (run 24): a dark box – ink extent in the text frame plus the margins – then
/// the unchanged strokes in clear polarity, then back to dark. No "drawn without its knock-out box" note any more.
#[test]
fn inverted_text_is_a_knock_out_box() {
    let plain = one_text((20.0, 20.0), 2.0, 0.2, 0.0, true);
    let b = inverted_text((20.0, 20.0), 0.0, true, (0.3, 0.2));
    let n = notes(&b);
    assert!(n.is_empty(), "{n:?}");
    assert_eq!(
        lines(&b, Side::Bottom, None),
        lines(&plain, Side::Bottom, None),
        "strokes unchanged"
    );
    let img = layer_image(&b, OutLayer::Silk(Side::Bottom));
    // order: Region (box), Polarity clear, Line…, Polarity dark
    let p = &img.prims;
    assert!(matches!(p[0], Prim::Region { .. }), "{:?}", p[0]);
    assert!(matches!(p[1], Prim::Polarity { dark: false }));
    assert!(p[2..p.len() - 1]
        .iter()
        .all(|q| matches!(q, Prim::Line { .. })));
    assert!(matches!(p[p.len() - 1], Prim::Polarity { dark: true }));
    // mirrored 0°: ink x 20 − 7.3 − 0.1 … 20 + 0.1 (strokes ± w/2: 0 … 7.3 mm is the stroke-centre-to-edge width
    // of "REV 3" incl. the half strokes), y 20 − 0.1 … 22 + 0.1, then the margins 0.3 / 0.2
    let Prim::Region { pts, .. } = &p[0] else {
        unreachable!()
    };
    assert_eq!(pts.len(), 4);
    let xs: Vec<i64> = pts.iter().map(|v| v.p.x).collect();
    let ys: Vec<i64> = pts.iter().map(|v| v.p.y).collect();
    let (x0, x1) = (*xs.iter().min().unwrap(), *xs.iter().max().unwrap());
    let (y0, y1) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
    // ink box from the strokes themselves
    let h = 100_000;
    let ink: Vec<Pt> = lines(&plain, Side::Bottom, None)
        .into_iter()
        .flat_map(|(a, b)| [a, b])
        .collect();
    let ix0 = ink.iter().map(|q| q.x).min().unwrap() - h;
    let ix1 = ink.iter().map(|q| q.x).max().unwrap() + h;
    let iy0 = ink.iter().map(|q| q.y).min().unwrap() - h;
    let iy1 = ink.iter().map(|q| q.y).max().unwrap() + h;
    assert_eq!(
        (x0, x1, y0, y1),
        (ix0 - 300_000, ix1 + 300_000, iy0 - 200_000, iy1 + 200_000)
    );
    // the anchor convention holds for the box too: right ink edge (incl. w/2) at the anchor, + the margin
    assert_eq!(x1, 20_000_000 + 300_000);
    // counter-clockwise
    let a2: i128 = (0..4)
        .map(|i| {
            let (a, b) = (pts[i].p, pts[(i + 1) % 4].p);
            a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
        })
        .sum();
    assert!(a2 > 0, "box orientation");
}

/// The box turns with the text: for every rotation (mirrored or not) each stroke end lies inside the box, at least
/// w/2 + the margin from its edges, and some stroke end touches that inner limit on all four sides (tight box).
#[test]
fn inverted_box_follows_rotation_and_mirror() {
    for mirrored in [false, true] {
        for rot in [0.0, 30.0, 90.0, 180.0, 270.0, 315.0] {
            let b = inverted_text((30.0, 20.0), rot, mirrored, (0.3, 0.2));
            let img = layer_image(&b, OutLayer::Silk(Side::Bottom));
            let Prim::Region { pts, .. } = &img.prims[0] else {
                panic!("{rot} {mirrored}: no box")
            };
            let c: Vec<(f64, f64)> = pts.iter().map(|v| (v.p.x as f64, v.p.y as f64)).collect();
            // edge k: from c[k] to c[k+1]; distance of q to the edge line (positive inside, ccw box)
            let dist = |k: usize, q: Pt| {
                let (a, b) = (c[k], c[(k + 1) % 4]);
                let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                let l = ex.hypot(ey);
                (ex * (q.y as f64 - a.1) - ey * (q.x as f64 - a.0)) / l
            };
            let ends: Vec<Pt> = img
                .prims
                .iter()
                .filter_map(|p| match p {
                    Prim::Line { a, b, .. } => Some([*a, *b]),
                    _ => None,
                })
                .flatten()
                .collect();
            for k in 0..4 {
                // edges alternate: text-frame bottom/top use the y margin, the sides the x margin
                let lens: Vec<f64> = ends.iter().map(|q| dist(k, *q)).collect();
                let min = lens.iter().cloned().fold(f64::MAX, f64::min);
                let want = [100_000.0 + 200_000.0, 100_000.0 + 300_000.0];
                let ok = want.iter().any(|w| (min - w).abs() < 3.0);
                assert!(
                    ok,
                    "rot {rot} mirrored {mirrored} edge {k}: min distance {min}"
                );
            }
        }
    }
}

/// Black-box check of the meaning: pygerber renders the bottom silk; the dark area is the box minus the plain
/// text's ink (the clear strokes erase only inside the box). Skipped without pygerber unless
/// TR_OUT_REQUIRE_PYGERBER=1.
#[test]
fn inverted_text_renders_as_box_minus_ink() {
    use std::process::Command;
    let ok = Command::new("python3")
        .args(["-I", "-c", "import pygerber, gerbonara, numpy, PIL"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_PYGERBER").is_err(),
            "pygerber + gerbonara required but not installed"
        );
        eprintln!("SKIP: pygerber missing");
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("inverted_text");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let plain = one_text((20.0, 20.0), 2.0, 0.2, 30.0, true);
    let inv = inverted_text((20.0, 20.0), 30.0, true, (0.3, 0.2));
    let o = tr_out::gerber::GerberOptions::default();
    let silk = |b: &Board| {
        tr_out::fabrication_set(b, &o)
            .into_iter()
            .find(|f| f.name == "silk_bot.gbr")
            .expect("silk_bot.gbr")
            .bytes
    };
    std::fs::write(dir.join("plain.gbr"), silk(&plain)).unwrap();
    std::fs::write(dir.join("inv.gbr"), silk(&inv)).unwrap();
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/pygerber_check.py"
        ))
        .args([dir.to_str().unwrap(), "40"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let row = |name: &str| -> Vec<f64> {
        let l = stdout.lines().find(|l| l.starts_with(name)).expect(name);
        l.split(' ').skip(1).map(|x| x.parse().unwrap()).collect()
    };
    let (p, i) = (row("plain.gbr"), row("inv.gbr"));
    eprintln!("plain {p:?}\ninv {i:?}");
    // readers agree on both files
    for r in [&p, &i] {
        assert!(
            r[10] <= 32.0 + r[8].max(r[9]) / 20000.0,
            "readers disagree: {r:?}"
        );
    }
    // box area (from the image's region, shoelace) at 40 px/mm
    let img = layer_image(&inv, OutLayer::Silk(Side::Bottom));
    let Prim::Region { pts, .. } = &img.prims[0] else {
        panic!()
    };
    let a2: f64 = (0..4)
        .map(|k| {
            let (a, b) = (pts[k].p, pts[(k + 1) % 4].p);
            a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
        })
        .sum();
    let box_px = a2 / 2.0 / 1e12 * 1600.0;
    let want = box_px - p[8];
    let got = i[8];
    assert!(
        (got - want).abs() < 0.01 * box_px,
        "dark {got} px, box − ink = {want} px (box {box_px})"
    );
    // sensitivity: without the knock-out the box would be (nearly) all dark
    assert!(
        got < box_px - 0.8 * p[8],
        "strokes not knocked out: {got} of {box_px}"
    );
}

/// The documentation PDF paints the knock-out in the page colour inside a saved graphics state (pdf.rs clear runs):
/// the layer pages of an inverted text have one such run (the bottom-silk page), the plain text none.
#[test]
fn inverted_text_pdf_page_has_a_white_run() {
    let page = |b: &Board| {
        tr_out::pdf::layer_pages(b)
            .into_iter()
            .map(|p| p.content)
            .collect::<String>()
    };
    let inv = page(&inverted_text((20.0, 20.0), 0.0, true, (0.3, 0.2)));
    let plain = page(&one_text((20.0, 20.0), 2.0, 0.2, 0.0, true));
    assert_eq!(inv.matches("q 1 g 1 G\n").count(), 1);
    assert_eq!(plain.matches("q 1 g 1 G\n").count(), 0);
    let a = assembly(&inverted_text((20.0, 20.0), 0.0, true, (0.3, 0.2)));
    assert_eq!(a.matches("q 1 g 1 G\n").count(), 1);
}

fn assembly(b: &Board) -> String {
    tr_out::pdf::assembly_page(b, Side::Bottom).content
}

/// tr-model 0.11.0 `BoardBuilder::flip_component` (RefEDA `L`): flipping a top part with the model's own operation
/// gives exactly the bottom board of `flipped_part_texts_are_the_mirror_image_of_the_top_side` – tr-out draws the
/// flipped texts as the mirror image of the top silk – and an inverted text's knock-out box flips with it.
#[test]
fn model_flip_matches_the_mirror_image() {
    for (i, c) in cases().into_iter().enumerate() {
        let mx = (c.comp.0 * 1e6).round() as i64;
        let axis = mm(c.comp.0);
        let cs = [c];
        let top = board(&cs, false);
        let id = top.components().iter().next().expect("component").id;
        let mut bb = BoardBuilder::from_board(top.clone());
        for t in top.texts().iter() {
            bb.text_mut(t.id).unwrap().inverted = (i % 3 == 0).then(|| (mm(0.2), mm(0.1)));
        }
        let top = bb.build();
        let mut bb = BoardBuilder::from_board(top.clone());
        assert!(bb.flip_component(id, axis));
        let bot = bb.build();
        let want = lines(&top, Side::Top, Some(mx));
        let got = lines(&bot, Side::Bottom, None);
        assert!(!want.is_empty(), "case {i}: no strokes");
        assert_eq!(want.len(), got.len(), "case {i}: stroke count");
        for (k, (w, g)) in want.iter().zip(&got).enumerate() {
            let d = (w.0.x - g.0.x)
                .abs()
                .max((w.0.y - g.0.y).abs())
                .max((w.1.x - g.1.x).abs())
                .max((w.1.y - g.1.y).abs());
            assert!(d <= 2, "case {i} stroke {k}: {w:?} vs {g:?}");
        }
        // knock-out boxes: same corner set after mirroring
        let boxes = |b: &Board, side: Side, m: Option<i64>| {
            let mut v: Vec<(i64, i64)> = layer_image(b, OutLayer::Silk(side))
                .prims
                .iter()
                .filter_map(|p| match p {
                    Prim::Region { pts, .. } => Some(pts.clone()),
                    _ => None,
                })
                .flatten()
                .map(|r| (m.map_or(r.p.x, |m| 2 * m - r.p.x), r.p.y))
                .collect();
            v.sort();
            v
        };
        let (bw, bg) = (
            boxes(&top, Side::Top, Some(mx)),
            boxes(&bot, Side::Bottom, None),
        );
        assert_eq!(bw.len(), bg.len(), "case {i}: box corners");
        assert_eq!(bw.is_empty(), i % 3 != 0);
        for (w, g) in bw.iter().zip(&bg) {
            assert!(
                (w.0 - g.0).abs() <= 2 && (w.1 - g.1).abs() <= 2,
                "case {i}: box {w:?} vs {g:?}"
            );
        }
    }
}
