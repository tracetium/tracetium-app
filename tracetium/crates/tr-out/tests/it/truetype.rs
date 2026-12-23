//! TrueType text on a layer image (R20261105T0709, `tr_out::ttfont`): with the font installed the text becomes
//! filled regions (no stroke lines) on copper and silk; with an unknown family it keeps the stroke-font fallback.
//! Inverted TrueType text (R20261105T0907): a dark knock-out box (outline extent + margins) with the glyph regions
//! in clear polarity, the counters dark again; box = plain ink bbox + border, first glyph's ink at the anchor
//! (RefEDA probe R20261106T2109 TTINV, exact numbers checked when Consolas / the measured Arial version are installed;
//! glyph grid of N-072: outline hinted at a fixed 1200-unit cell, one unit = round(height_coords / 1200) coords).
//! Uses whichever of DejaVu Sans / Liberation Sans is installed (CI Linux images have DejaVu); skipped when none.

use tr_model::{units::mm, BoardBuilder, Contour, Font, Layer, Point, Rect, Side};
use tr_out::gerber::Prim;
use tr_out::image::{
    layer_image, OutLayer, TEXT_INVERTED_PLAIN, TEXT_TRUETYPE_OUTLINED, TEXT_TRUETYPE_STROKE,
};

fn installed_sans() -> Option<&'static str> {
    ["DejaVu Sans", "Liberation Sans"]
        .into_iter()
        .find(|f| tr_out::ttfont::find_face(f, false, false).is_some())
}

fn board(family: &str, layer: Layer) -> tr_model::Board {
    board_with(family, layer, None, 0.0, false)
}

fn board_with(
    family: &str,
    layer: Layer,
    inverted: Option<(tr_model::Coord, tr_model::Coord)>,
    rotation: f64,
    mirrored: bool,
) -> tr_model::Board {
    board_text(
        family,
        layer,
        inverted,
        rotation,
        mirrored,
        "O1",
        Point::mm(5.0, 5.0),
        mm(3.0),
    )
}

#[allow(clippy::too_many_arguments)]
fn board_text(
    family: &str,
    layer: Layer,
    inverted: Option<(tr_model::Coord, tr_model::Coord)>,
    rotation: f64,
    mirrored: bool,
    text: &str,
    at: Point,
    height: tr_model::Coord,
) -> tr_model::Board {
    let mut bb = BoardBuilder::new(2, mm(1.6));
    bb.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(70.0, 70.0),
    )));
    let t = bb.add_text(layer, at, height, text);
    let tx = bb.text_mut(t).expect("just added");
    tx.font = Font::TrueType {
        name: family.into(),
        bold: false,
        italic: false,
    };
    tx.inverted = inverted;
    tx.rotation = rotation;
    tx.mirrored = mirrored;
    bb.build()
}

fn counts(img: &tr_out::gerber::LayerImage) -> (usize, usize) {
    let regions = img
        .prims
        .iter()
        .filter(|p| matches!(p, Prim::Region { .. }))
        .count();
    let lines = img
        .prims
        .iter()
        .filter(|p| matches!(p, Prim::Line { .. }))
        .count();
    (regions, lines)
}

#[test]
fn installed_truetype_text_is_regions_on_copper_and_silk() {
    let Some(fam) = installed_sans() else {
        eprintln!("no sans font installed – skipped");
        return;
    };
    for (layer, out) in [
        (Layer::Copper(0), OutLayer::Copper(0)),
        (Layer::Overlay(Side::Top), OutLayer::Silk(Side::Top)),
    ] {
        let img = layer_image(&board(fam, layer), out);
        let (r, l) = counts(&img);
        // "O" = one region (counter by cut-in), "1" = one region
        assert_eq!((r, l), (2, 0), "{out:?}: regions / lines");
        assert_eq!(img.skipped.get(TEXT_TRUETYPE_OUTLINED), Some(&1));
        assert_eq!(img.skipped.get(TEXT_TRUETYPE_STROKE), None);
    }
}

#[test]
fn unknown_family_keeps_the_stroke_fallback() {
    let img = layer_image(
        &board("No Such Font 123", Layer::Copper(0)),
        OutLayer::Copper(0),
    );
    let (r, l) = counts(&img);
    assert_eq!(r, 0);
    assert!(l > 0, "stroke lines");
    assert_eq!(img.skipped.get(TEXT_TRUETYPE_STROKE), Some(&1));
}

#[test]
fn inverted_truetype_text_is_a_dark_box_with_clear_glyphs() {
    let Some(fam) = installed_sans() else {
        eprintln!("no sans font installed – skipped");
        return;
    };
    let m = mm(0.5);
    for (rot, mir) in [(0.0, false), (90.0, false), (0.0, true), (270.0, true)] {
        let img = layer_image(
            &board_with(fam, Layer::Copper(0), Some((m, m)), rot, mir),
            OutLayer::Copper(0),
        );
        let ctx = format!("rot {rot} mirrored {mir}");
        // box (dark), clear, "O" + "1" outlines, dark again, the "O" counter – no stroke lines (RefEDA TTINV order)
        let kinds: Vec<&str> = img
            .prims
            .iter()
            .map(|p| match p {
                Prim::Region { .. } => "R",
                Prim::Polarity { dark: true } => "D",
                Prim::Polarity { dark: false } => "C",
                Prim::Line { .. } => "L",
                _ => "?",
            })
            .collect();
        assert_eq!(kinds, ["R", "C", "R", "R", "D", "R"], "{ctx}");
        assert_eq!(img.skipped.get(TEXT_TRUETYPE_OUTLINED), Some(&1), "{ctx}");
        assert_eq!(img.skipped.get(TEXT_INVERTED_PLAIN), None, "{ctx}");
        let pts = |p: &Prim| match p {
            Prim::Region { pts, .. } => pts.iter().map(|v| v.p).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let bx = pts(&img.prims[0]);
        assert_eq!(bx.len(), 4, "{ctx}");
        let (x0, x1) = (
            bx.iter().map(|p| p.x).min().unwrap(),
            bx.iter().map(|p| p.x).max().unwrap(),
        );
        let (y0, y1) = (
            bx.iter().map(|p| p.y).min().unwrap(),
            bx.iter().map(|p| p.y).max().unwrap(),
        );
        // every glyph point inside the box, at least the margin away from its edges (axis-aligned cases)
        let mn = tr_out::geom::nm(m);
        let mg = mn - 2;
        let (mut gx0, mut gx1, mut gy0, mut gy1) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for p in img.prims[2..4].iter().flat_map(pts) {
            assert!(
                p.x - x0 >= mg && x1 - p.x >= mg && p.y - y0 >= mg && y1 - p.y >= mg,
                "{ctx}: {p:?}"
            );
            (gx0, gx1, gy0, gy1) = (gx0.min(p.x), gx1.max(p.x), gy0.min(p.y), gy1.max(p.y));
        }
        // box = glyph extent + margin exactly (±2 nm rounding)
        for (a, b) in [
            (gx0 - x0, mn),
            (x1 - gx1, mn),
            (gy0 - y0, mn),
            (y1 - gy1, mn),
        ] {
            assert!((a - b).abs() <= 2, "{ctx}: margin {a} vs {b}");
        }
    }
}

/// RefEDA probe R20261105T1708: the first glyph's ink starts exactly at the anchor (left side bearing dropped),
/// the baseline is the anchor's y ("H" has its ink bottom on the baseline).
#[test]
fn first_glyph_ink_starts_at_the_anchor() {
    let Some(fam) = installed_sans() else {
        eprintln!("no DejaVu / Liberation Sans installed – skipped");
        return;
    };
    let (bytes, idx) = tr_out::ttfont::find_face(fam, false, false).expect("installed");
    let face = tr_out::ttfont::TextFace::parse(&bytes, idx).expect("face");
    let anchor = tr_out::geom::Pt::new(mm(10.0), mm(10.0));
    for text in ["H", "Hg", "1"] {
        let cs = tr_out::ttfont::text_contours(&face, text, anchor, mm(10.0), 0.0, false);
        let min_x = cs.iter().flatten().map(|p| p.x).min().expect("ink");
        assert!(
            (min_x - anchor.x).abs() <= 2,
            "{text}: ink starts at {min_x}, anchor {}",
            anchor.x
        );
    }
    let cs = tr_out::ttfont::text_contours(&face, "H", anchor, mm(10.0), 0.0, false);
    let min_y = cs.iter().flatten().map(|p| p.y).min().expect("ink");
    assert!((min_y - anchor.y).abs() <= 2, "H sits on the baseline");
}

fn region_pts(p: &Prim) -> Vec<tr_out::geom::Pt> {
    match p {
        Prim::Region { pts, .. } => pts.iter().map(|v| v.p).collect(),
        _ => Vec::new(),
    }
}

/// `[x0, y0, x1, y1]` (nm) of all region points of `prims`.
fn extent(prims: &[Prim]) -> [i64; 4] {
    prims
        .iter()
        .flat_map(region_pts)
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        })
}

/// Plain bbox (glyph regions) and inverted box (first region) of `text` on `layer`.
#[allow(clippy::too_many_arguments)]
fn plain_and_inverted(
    family: &str,
    layer: Layer,
    out: OutLayer,
    text: &str,
    at: Point,
    height: tr_model::Coord,
    rotation: f64,
    mirrored: bool,
    border: tr_model::Coord,
) -> ([i64; 4], [i64; 4]) {
    let plain = layer_image(
        &board_text(family, layer, None, rotation, mirrored, text, at, height),
        out,
    );
    assert!(plain.prims.iter().all(|p| matches!(p, Prim::Region { .. })));
    let inv = layer_image(
        &board_text(
            family,
            layer,
            Some((border, border)),
            rotation,
            mirrored,
            text,
            at,
            height,
        ),
        out,
    );
    assert!(matches!(
        inv.prims.get(1),
        Some(Prim::Polarity { dark: false })
    ));
    (extent(&plain.prims), extent(&inv.prims[..1]))
}

/// RefEDA probe R20261106T2109 (TTINV), font independent: the plain text's ink starts at the anchor (no left side
/// bearing), also rotated 90° and mirrored on the bottom; the inverted box = plain ink bbox + border on every side,
/// so its left edge = anchor − border (not anchor + lsb − border).
#[test]
fn inverted_box_is_plain_ink_bbox_plus_border_with_ink_at_the_anchor() {
    let Some(fam) = installed_sans() else {
        eprintln!("no sans font installed – skipped");
        return;
    };
    let nm = tr_out::geom::nm;
    let (b, at) = (mm(0.5), Point::mm(30.0, 30.0));
    let (ax, ay, bn) = (nm(at.x), nm(at.y), nm(b));
    for (rot, mir, layer, out) in [
        (0.0, false, Layer::Copper(0), OutLayer::Copper(0)),
        (90.0, false, Layer::Copper(0), OutLayer::Copper(0)),
        (0.0, true, Layer::Copper(1), OutLayer::Copper(1)),
    ] {
        let ctx = format!("rot {rot} mirrored {mir}");
        let (p, i) = plain_and_inverted(fam, layer, out, "Hg", at, mm(5.0), rot, mir, b);
        // the ink edge that starts at the anchor: rot 0 → left, rot 90 → bottom, mirrored → right
        let (ink, anchor, boxe, sign) = match (rot as i32, mir) {
            (0, false) => (p[0], ax, i[0], -1),
            (90, false) => (p[1], ay, i[1], -1),
            _ => (p[2], ax, i[2], 1),
        };
        assert!(
            (ink - anchor).abs() <= 2,
            "{ctx}: ink {ink} anchor {anchor}"
        );
        assert!(
            (boxe - (anchor + sign * bn)).abs() <= 2,
            "{ctx}: box edge {boxe} vs anchor ± border"
        );
        for k in 0..4 {
            let want = p[k] + if k < 2 { -bn } else { bn };
            assert!(
                (i[k] - want).abs() <= 2,
                "{ctx}: box[{k}] {} vs {want}",
                i[k]
            );
        }
    }
}

/// Version string (name id 5) of the installed regular face of `family`, as the font file states it.
fn face_version(family: &str) -> Option<String> {
    let (data, index) = tr_out::ttfont::find_face(family, false, false)?;
    let face = ttf_parser::Face::parse(&data, index).ok()?;
    face.names()
        .into_iter()
        .filter(|n| n.name_id == ttf_parser::name_id::VERSION)
        .find_map(|n| n.to_string())
}

/// Arial versions the TTINV cases are checked against (owner decision N-067 option 2: on any other version they
/// print a visible skip; the tolerance is unchanged). The numbers were measured in the reference tool on the
/// owner's build machine, whose Arial is "Version 7.07" (arial.ttf, 1 045 956 bytes); with the N-072 grid model
/// (glyphs hinted at a fixed 1200-unit cell, unit = round(height_coords / 1200) coords) "Version 7.06" (1 045 720
/// bytes) reproduces all three Arial boxes within 0.01 µm (R20261120T1110, container). 7.07 is proven by the
/// Windows build (desktop.yml), where it is the installed Arial.
const TTINV_ARIAL_VERSIONS: &[&str] = &["Version 7.07", "Version 7.06"];

/// Whether the Arial cases of the TTINV test apply to the installed Arial; prints why when they do not.
fn ttinv_arial_applies(installed: Option<&str>) -> Result<(), String> {
    match installed {
        None => Err("Arial not installed".to_string()),
        Some(have) if TTINV_ARIAL_VERSIONS.contains(&have) => Ok(()),
        Some(have) => Err(format!(
            "skipped: other Arial version (installed {have:?}, numbers checked with {TTINV_ARIAL_VERSIONS:?})"
        )),
    }
}

#[test]
fn ttinv_arial_cases_apply_only_to_the_measured_version() {
    assert!(ttinv_arial_applies(None).is_err());
    let other = ttinv_arial_applies(Some("Version 6.90")).unwrap_err();
    assert!(other.starts_with("skipped: other Arial version"), "{other}");
    assert!(other.contains("Version 6.90"), "{other}");
    for v in TTINV_ARIAL_VERSIONS {
        assert!(ttinv_arial_applies(Some(v)).is_ok());
    }
}

/// Exact RefEDA numbers of the TTINV probe (synthetic board, mm relative to the board origin; RefEDA Gerber X2 and
/// BoundingRectangle agree). The Consolas case needs Consolas (Windows); the Arial cases need the Arial version the
/// numbers were measured with (`TTINV_ARIAL_VERSIONS`). Every skip is written to the test output, not captured.
#[test]
fn ttinv_refeda_boxes_with_arial_and_consolas() {
    use std::io::Write as _;
    // written straight to stderr: the test harness captures print! / eprint! of a passing test, not this
    let say = |line: &str| {
        let _ = writeln!(std::io::stderr(), "ttinv_refeda_boxes: {line}");
    };
    let consolas = tr_out::ttfont::find_face("Consolas", false, false).is_some();
    let arial_version = face_version("Arial");
    let arial = ttinv_arial_applies(arial_version.as_deref());
    if !consolas {
        say("Consolas not installed – Consolas case skipped");
    }
    if let Err(why) = &arial {
        say(&format!(
            "{why} – Arial cases skipped (font found: {})",
            tr_out::ttfont::face_description("Arial", false, false)
                .unwrap_or_else(|| "none".to_string())
        ));
    }
    let top = (Layer::Copper(0), OutLayer::Copper(0));
    let bot = (Layer::Copper(1), OutLayer::Copper(1));
    let silk = (Layer::Overlay(Side::Top), OutLayer::Silk(Side::Top));
    // id, family, height, text, layer, rot, mirrored, border, anchor, plain bbox, inverted box (L B R T, mm)
    #[allow(clippy::type_complexity)]
    let cases: [(
        &str,
        &str,
        f64,
        &str,
        (Layer, OutLayer),
        f64,
        bool,
        f64,
        (f64, f64),
        Option<[f64; 4]>,
        [f64; 4],
    ); 4] = [
        (
            "I1/P1",
            "Arial",
            5.0,
            "Hg",
            top,
            0.0,
            false,
            0.5,
            (10.0, 55.0),
            Some([10.0, 53.56274 + 0.5, 15.05704, 58.70334 - 0.5]),
            [9.5, 53.56274, 15.55704, 58.70334],
        ),
        (
            "I2",
            "Consolas",
            3.0,
            "2",
            top,
            90.0,
            false,
            0.25,
            (45.0, 25.0),
            Some([43.34292, 25.0, 45.0, 26.07722]),
            [43.09293, 24.75, 45.25, 26.32723],
        ),
        (
            "I3",
            "Arial",
            5.0,
            "Hg",
            bot,
            0.0,
            true,
            0.5,
            (62.0, 55.0),
            None,
            [56.44296, 53.56274, 62.5, 58.70334],
        ),
        (
            "I4",
            "Arial",
            2.0,
            "W_g",
            silk,
            0.0,
            false,
            0.25,
            (35.0, 62.0),
            None,
            [34.75, 61.3751, 38.78743, 63.53134],
        ),
    ];
    // RefEDA writes 5 decimals (10 nm); allow 1 µm for font rasterisation / rounding differences
    let tol = 1000;
    let mut checked = 0;
    for (id, fam, h, text, (layer, out), rot, mir, b, (x, y), plain, inv) in cases {
        let applies = match fam {
            "Arial" => arial.is_ok(),
            "Consolas" => consolas,
            _ => false,
        };
        if !applies {
            continue;
        }
        checked += 1;
        let (p, i) = plain_and_inverted(
            fam,
            layer,
            out,
            text,
            Point::mm(x, y),
            mm(h),
            rot,
            mir,
            mm(b),
        );
        let close = |got: [i64; 4], want: [f64; 4], what: &str| {
            for k in 0..4 {
                let w = (want[k] * 1e6).round() as i64;
                assert!(
                    (got[k] - w).abs() <= tol,
                    "{id} {what}[{k}]: {} mm vs RefEDA {} mm (all four: {:?} vs {want:?}; font used: {})",
                    got[k] as f64 / 1e6,
                    want[k],
                    got.map(|v| v as f64 / 1e6),
                    tr_out::ttfont::face_description(fam, false, false).unwrap_or_default()
                );
            }
        };
        if let Some(pw) = plain {
            close(p, pw, "plain bbox");
        }
        close(i, inv, "inverted box");
    }
    say(&format!(
        "{checked} of {} cases checked against RefEDA",
        cases.len()
    ));
}
