//! QUEUE Q-229 Ph4 (acceptance D, E, G of spec `docs/features/Q-229-sheet-text.md` in the project folder).
//!
//! D: the Smart PDF writes text-frame lines from the same layout as the screen – same line texts and baselines
//! (±1.5 mil), lines that cross a ClipToRect frame inside a `q <frame> re W n … Q` group and only those.
//! E: a Times 10 label with justification 0 sits on its baseline box – baseline = Location.y + the face's descent
//! (19.4 mil, RefEDA Kind 8) ±1.5 mil, first glyph origin on Location.x ±1.5, on the screen and in the PDF.
//! G: two stacked Times 10 labels 100 mil apart (a synthetic title block) have disjoint ink boxes and baselines
//! 100 ± 1 mil apart.
//!
//! Frames: the synthetic zoo "TFZOO" (geometry of the RefEDA measurement Kind 7, generic strings, no private data).
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, UNITS_PER_MIL};
use tr_render::sheet::{frame_layout, sheet_shapes_culled_by};
use tr_render::view::View;

const MM_PER_MIL: f64 = 0.0254;

fn font(name: &str, size: u16) -> SchFont {
    SchFont {
        name: name.into(),
        size,
        bold: false,
        italic: false,
        underline: false,
        rotation: 0,
    }
}

fn sheet(objects: Vec<SchObject>) -> Sheet {
    let mut all = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    all.extend(objects);
    Sheet {
        file_name: "TFZOO.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: vec![font("Times New Roman", 10), font("Arial", 20)],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: all,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

struct Zoo {
    name: &'static str,
    /// Location / Corner in 10-mil record units.
    loc: (i64, i64),
    corner: (i64, i64),
    align: i64,
    wrap: bool,
    clip: bool,
    sans20: bool,
    text: &'static str,
}

const LONG: &str =
    "The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end.";

fn zoo() -> Vec<Zoo> {
    let r = |name, i: i64, align, wrap, clip| Zoo {
        name,
        loc: (200, 700 - 58 * i),
        corner: (350, 730 - 58 * i),
        align,
        wrap,
        clip,
        sans20: false,
        text: "",
    };
    let e = |name, loc, corner, wrap, clip, sans20, text| Zoo {
        name,
        loc,
        corner,
        align: 1,
        wrap,
        clip,
        sans20,
        text,
    };
    vec![
        r("R00", 0, 1, false, false),
        r("R03", 3, 1, true, false),
        r("R04", 4, 0, true, false),
        r("R05", 5, 2, true, false),
        r("R09", 9, 1, true, true),
        r("R10", 10, 0, true, true),
        r("R11", 11, 2, true, true),
        e(
            "E1",
            (600, 650),
            (660, 680),
            true,
            false,
            false,
            "E1 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail",
        ),
        e(
            "E2",
            (600, 580),
            (660, 610),
            true,
            true,
            false,
            "E2 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail",
        ),
        e(
            "E3",
            (600, 500),
            (750, 540),
            false,
            false,
            false,
            "E3 line one~1E3 line two~1E3 line three",
        ),
        e(
            "E4",
            (600, 400),
            (750, 450),
            true,
            true,
            true,
            "E4 Arial 20: The quick brown fox jumps over the lazy dog, 0123456789 end.",
        ),
    ]
}

fn frame_of(z: &Zoo) -> SchObject {
    let mut f = SchObject::new(SchId(1), SchKind::TextFrame);
    f.location = Point::new(mil(10.0 * z.loc.0 as f64), mil(10.0 * z.loc.1 as f64));
    f.corner = Some(Point::new(
        mil(10.0 * z.corner.0 as f64),
        mil(10.0 * z.corner.1 as f64),
    ));
    f.text = if z.text.is_empty() {
        let tag = match z.align {
            1 => "L",
            2 => "R",
            _ => "C",
        };
        format!(
            "{} W{} C{} {tag}: {LONG}",
            z.name, z.wrap as u8, z.clip as u8
        )
    } else {
        z.text.into()
    };
    f.font_id = if z.sans20 { 2 } else { 1 };
    if z.align != 0 {
        f.props.set("Alignment", z.align.to_string());
    }
    if z.wrap {
        f.props.set("WordWrap", "T");
    }
    if z.clip {
        f.props.set("ClipToRect", "T");
    }
    f
}

/// Run `f` with a painter whose context has the sheet's document faces bound (second pass after
/// `sheet_fonts::install_pending`), as the application draws after its first frame.
fn with_bound_faces<R>(sh: &Sheet, mut f: impl FnMut(&egui::Painter) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    // fonts exist only after the first run: request, run, bind, run again with the faces bound
    tr_render::sheet_fonts::request_sheet(sh);
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            out = Some(f(&painter));
        });
        full.textures_delta.clear();
        tr_render::sheet_fonts::install_pending(&ctx);
    }
    out.expect("painted")
}

/// One text line of a PDF content stream: text, baseline origin (sheet mil) and the clip rectangle around it.
#[derive(Debug)]
struct PdfLine {
    text: String,
    x: f64,
    y: f64,
    clip: Option<[f64; 4]>,
}

fn nums(s: &str) -> Vec<f64> {
    s.split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// Text rows of the page: base-14 `(text) Tj`, embedded faces `/T<n> … <glyph ids> Tj` decoded through that font's
/// used glyphs (Type0 / Identity-H, QUEUE Q-379).
fn pdf_lines(pg: &tr_render::sheet_pdf::PdfPage) -> Vec<PdfLine> {
    let mut out = Vec::new();
    let mut clip: Option<[f64; 4]> = None;
    for l in pg.content.lines() {
        if let Some(head) = l.strip_suffix("re W n") {
            let n = nums(head);
            assert_eq!(n.len(), 4, "clip rectangle: {l}");
            clip = Some([n[0], n[1], n[0] + n[2], n[1] + n[3]].map(|v| v / MM_PER_MIL));
            continue;
        }
        if l == "Q" {
            clip = None;
            continue;
        }
        let Some(tm) = l.find(" Tm ") else {
            continue;
        };
        let n = nums(&l[..tm]);
        let body = &l[tm + 4..];
        let text = if let Some(lit) = body.strip_prefix('(') {
            lit.trim_end_matches(") Tj ET").to_string()
        } else {
            let font: usize = l
                .strip_prefix("BT /T")
                .and_then(|r| r.split(' ').next())
                .and_then(|v| v.parse().ok())
                .expect("embedded font of a glyph-id row");
            pg.fonts[font - 1].decode_text(body.trim_end_matches(" Tj ET"))
        };
        out.push(PdfLine {
            text,
            x: n[n.len() - 2] / MM_PER_MIL,
            y: n[n.len() - 1] / MM_PER_MIL,
            clip,
        });
    }
    out
}

/// D: every TFZOO frame's PDF lines are its layout lines (texts exact, baselines and line starts ±1.5 mil); in a
/// ClipToRect frame exactly the lines whose ink crosses the frame edge are clipped by the frame rectangle (±0.5 mil),
/// lines wholly outside are not written, lines inside carry no clip.
#[test]
fn pdf_writes_frame_lines_from_the_layout_with_clip_groups_only_where_needed() {
    let mut groups_total = 0;
    for z in zoo() {
        let f = frame_of(&z);
        let sh = sheet(vec![f.clone()]);
        let pg = with_bound_faces(&sh, |p| tr_render::sheet_pdf::sheet_page(p, &sh));
        let got = pdf_lines(&pg);
        let lay = frame_layout(&sh, &f, &f.text).expect("layout");
        let fnt = &sh.fonts[f.font_id as usize - 1];
        let m = tr_render::sheet_fonts::face(&fnt.name, false)
            .metrics()
            .expect("metrics");
        let (l, b, r, t) = (
            10.0 * z.loc.0 as f64,
            10.0 * z.loc.1 as f64,
            10.0 * z.corner.0 as f64,
            10.0 * z.corner.1 as f64,
        );
        // expected: (text, baseline, x0, crosses the frame edge)
        let mut want = Vec::new();
        for line in &lay.lines {
            let text = line.text.trim_end_matches(' ');
            let Some((lo, hi)) = m.ink_em(text) else {
                continue;
            };
            let (top, bot) = (line.baseline + hi * lay.em, line.baseline + lo * lay.em);
            let (x0, x1) = (line.x0, line.x0 + line.width);
            if z.clip {
                let e = 1e-6;
                if top <= b + e || bot >= t - e || x1 <= l + e || x0 >= r - e {
                    continue;
                }
                let inside = top <= t + e && bot >= b - e && x0 >= l - e && x1 <= r + e;
                want.push((text.to_string(), line.baseline, line.x0, !inside));
            } else {
                want.push((text.to_string(), line.baseline, line.x0, false));
            }
        }
        let texts: Vec<&str> = got.iter().map(|g| g.text.as_str()).collect();
        let wtexts: Vec<&str> = want.iter().map(|w| w.0.as_str()).collect();
        assert_eq!(texts, wtexts, "{}: PDF line texts", z.name);
        for (g, w) in got.iter().zip(&want) {
            assert!(
                (g.y - w.1).abs() <= 1.5,
                "{} {:?}: baseline {} vs layout {}",
                z.name,
                g.text,
                g.y,
                w.1
            );
            assert!(
                (g.x - w.2).abs() <= 1.5,
                "{} {:?}: x0 {} vs layout {}",
                z.name,
                g.text,
                g.x,
                w.2
            );
            assert_eq!(g.clip.is_some(), w.3, "{} {:?}: clip group", z.name, g.text);
            if let Some(c) = g.clip {
                for (v, e) in c.iter().zip([l, b, r, t]) {
                    assert!((v - e).abs() <= 0.5, "{}: clip {c:?} vs frame", z.name);
                }
            }
        }
        let groups = got.iter().filter(|g| g.clip.is_some()).count();
        assert_eq!(pg.stats.pdf_clip_groups, groups, "{}: stats", z.name);
        groups_total += groups;
        if z.name == "E4" {
            // E4's third line crosses the frame bottom: written, clipped (acceptance C on the screen)
            assert_eq!(got.len(), 3, "E4 lines: {texts:?}");
            assert!(got[2].clip.is_some() && got[..2].iter().all(|g| g.clip.is_none()));
        }
        if z.name == "E1" {
            assert_eq!(got.len(), 5, "E1 without clip writes all 5 lines");
        }
    }
    // every frame's clip groups are checked exactly against the layout above; in TFZOO only E4's third line crosses
    // a ClipToRect frame edge (the other clip frames' lines are wholly inside or wholly outside)
    assert_eq!(groups_total, 1, "clip groups written: {groups_total}");
}

fn label(id: u32, x: f64, y: f64, text: &str) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::Label);
    o.location = Point::new(mil(x), mil(y));
    o.text = text.into();
    o.font_id = 1;
    o
}

/// Screen draw of a sheet: (text, baseline origin in sheet mil, ink box in sheet mil [x0, y0, x1, y1]) per text shape.
fn screen_texts(
    sh: &Sheet,
    centre: (f64, f64),
    px_per_mil: f64,
) -> Vec<(String, f64, f64, [f64; 4])> {
    with_bound_faces(sh, |painter| {
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut v = View::new(screen);
        v.scale = px_per_mil / UNITS_PER_MIL as f64;
        v.center = (mil(centre.0) as f64, mil(centre.1) as f64);
        let (shapes, _) = sheet_shapes_culled_by(painter, &v, sh, None);
        let to_mil = |p: Pos2| {
            let w = v.to_world(p);
            (
                w.x as f64 / UNITS_PER_MIL as f64,
                w.y as f64 / UNITS_PER_MIL as f64,
            )
        };
        let mut out = Vec::new();
        for s in &shapes {
            let Shape::Text(t) = s else { continue };
            let row = &t.galley.rows[0];
            let g = &row.row.glyphs[0];
            let (bx, by) = to_mil(t.pos + row.pos.to_vec2() + g.pos.to_vec2());
            let mut ink = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for r in &t.galley.rows {
                for vx in &r.visuals.mesh.vertices {
                    let (x, y) = to_mil(t.pos + r.pos.to_vec2() + vx.pos.to_vec2());
                    ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
                }
            }
            out.push((t.galley.text().to_string(), bx, by, ink));
        }
        out
    })
}

/// E: justification 0 → baseline = Location.y + 19.4 ± 1.5 mil, first glyph origin = Location.x ± 1.5, at several
/// zooms on the screen and in the PDF.
#[test]
fn label_justification_zero_sits_on_its_baseline_box() {
    let sh = sheet(vec![label(1, 3000.0, 2000.0, "Label Hxg 0123")]);
    for scale in [0.25, 0.819, 4.0] {
        let t = screen_texts(&sh, (3000.0, 2000.0), scale);
        assert_eq!(t.len(), 1);
        let (_, x, y, _) = &t[0];
        assert!(
            (y - 2019.4).abs() <= 1.5,
            "screen baseline {y} at {scale} px/mil"
        );
        assert!((x - 3000.0).abs() <= 1.5, "screen x {x} at {scale} px/mil");
    }
    let pg = with_bound_faces(&sh, |p| tr_render::sheet_pdf::sheet_page(p, &sh));
    let l = pdf_lines(&pg);
    assert_eq!(l.len(), 1, "{:?}", l);
    assert_eq!(l[0].text, "Label Hxg 0123");
    assert!((l[0].y - 2019.4).abs() <= 1.5, "PDF baseline {}", l[0].y);
    assert!((l[0].x - 3000.0).abs() <= 1.5, "PDF x {}", l[0].x);
    assert_eq!(pg.stats.baseline_texts, 1);
}

/// Q-428: justification 1 (bottom-centre) sits on the same baseline as justification 0 (measured in RefEDA: 0.0 mil
/// apart) and is centred on Location.x, on the screen and in the PDF.
#[test]
fn label_justification_one_shares_the_baseline_of_zero() {
    let mut centred = label(2, 3000.0, 2000.0, "12");
    centred.justification = 1;
    let sh = sheet(vec![label(1, 2000.0, 2000.0, "Sheet"), centred]);
    // two Times 10 digits are 1 em = 89.8 mil wide
    let check = |what: &str, y0: f64, x: f64, y: f64| {
        assert!((y - y0).abs() <= 0.5, "{what}: baselines {y0} / {y}");
        assert!((y - 2019.4).abs() <= 1.5, "{what}: baseline {y}");
        assert!((x - (3000.0 - 44.9)).abs() <= 1.5, "{what}: x {x}");
    };
    for scale in [0.819, 4.0] {
        let t = screen_texts(&sh, (2500.0, 2000.0), scale);
        assert_eq!((t.len(), t[1].0.as_str()), (2, "12"));
        check("screen", t[0].2, t[1].1, t[1].2);
    }
    let pg = with_bound_faces(&sh, |p| tr_render::sheet_pdf::sheet_page(p, &sh));
    let l = pdf_lines(&pg);
    assert_eq!((l.len(), l[1].text.as_str()), (2, "12"));
    check("PDF", l[0].y, l[1].x, l[1].y);
}

/// G: a synthetic title block – two Times 10 labels 100 mil apart: ink boxes disjoint, baselines 100 ± 1 mil apart
/// (screen at 3 zooms, PDF).
#[test]
fn stacked_title_block_labels_do_not_overlap() {
    let sh = sheet(vec![
        label(1, 8000.0, 700.0, "E-mail: info@example.com"),
        label(2, 8000.0, 600.0, "Web: www.example.com/projects"),
    ]);
    for scale in [0.25, 0.819, 2.0] {
        let t = screen_texts(&sh, (8500.0, 650.0), scale);
        assert_eq!(t.len(), 2, "{t:?}");
        let (hi, lo) = if t[0].2 > t[1].2 {
            (&t[0], &t[1])
        } else {
            (&t[1], &t[0])
        };
        assert!(
            (hi.2 - lo.2 - 100.0).abs() <= 1.0,
            "baselines {} / {}",
            hi.2,
            lo.2
        );
        // the upper label's lowest ink stays above the lower label's highest ink
        assert!(
            hi.3[1] > lo.3[3],
            "ink boxes overlap at {scale}: {:?} / {:?}",
            hi.3,
            lo.3
        );
    }
    let pg = with_bound_faces(&sh, |p| tr_render::sheet_pdf::sheet_page(p, &sh));
    let l = pdf_lines(&pg);
    assert_eq!(l.len(), 2);
    assert!(
        ((l[0].y - l[1].y).abs() - 100.0).abs() <= 1.0,
        "PDF baselines {l:?}"
    );
}
