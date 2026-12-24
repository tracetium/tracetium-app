//! QUEUE Q-229 Ph2 (acceptance B and C): text frames are drawn from the layout in sheet units – the same lines at
//! every zoom, placed by their baselines, cut geometrically by ClipToRect.
//!
//! Frames of the synthetic zoo "TFZOO" (geometry of the RefEDA measurement Kind 7, generic test strings, no customer
//! data): the expected line texts themselves are acceptance A (`tests/text_layout.rs`); here every frame is drawn at
//! the 10 scales of spec §5 B and the drawn lines are compared with the layout and with each other.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect, UNITS_PER_MIL};
use tr_render::sheet::{frame_layout, sheet_shapes_culled_by, PaintStats};
use tr_render::view::View;

/// px per mil: the 4 zooms of the RefEDA measurement (0.110, 0.179, 0.427, 0.819) and 6 others.
const SCALES: [f64; 10] = [0.05, 0.110, 0.179, 0.25, 0.427, 0.6, 0.819, 1.2, 2.0, 4.0];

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

fn zoo() -> Vec<Zoo> {
    let r = |name, i: i64, align, wrap, clip, text| Zoo {
        name,
        loc: (200, 700 - 58 * i),
        corner: (350, 730 - 58 * i),
        align,
        wrap,
        clip,
        sans20: false,
        text,
    };
    vec![
        r("R00", 0, 1, false, false, "R00 W0 C0 L: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R01", 1, 0, false, false, "R01 W0 C0 C: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R03", 3, 1, true, false, "R03 W1 C0 L: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R04", 4, 0, true, false, "R04 W1 C0 C: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R05", 5, 2, true, false, "R05 W1 C0 R: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R09", 9, 1, true, true, "R09 W1 C1 L: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R10", 10, 0, true, true, "R10 W1 C1 C: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        r("R11", 11, 2, true, true, "R11 W1 C1 R: The quick brown fox jumps over the lazy dog, 0123456789 and again the lazy dog end."),
        Zoo {
            name: "E1",
            loc: (600, 650),
            corner: (660, 680),
            align: 1,
            wrap: true,
            clip: false,
            sans20: false,
            text: "E1 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail",
        },
        Zoo {
            name: "E2",
            loc: (600, 580),
            corner: (660, 610),
            align: 1,
            wrap: true,
            clip: true,
            sans20: false,
            text: "E2 Supercalifragilisticexpialidocious_ABCDEFGHIJ tail",
        },
        Zoo {
            name: "E3",
            loc: (600, 500),
            corner: (750, 540),
            align: 1,
            wrap: false,
            clip: false,
            sans20: false,
            text: "E3 line one~1E3 line two~1E3 line three",
        },
        Zoo {
            name: "E4",
            loc: (600, 400),
            corner: (750, 450),
            align: 1,
            wrap: true,
            clip: true,
            sans20: true,
            text: "E4 Arial 20: The quick brown fox jumps over the lazy dog, 0123456789 end.",
        },
    ]
}

fn sheet_of(z: &Zoo) -> (Sheet, SchObject) {
    let mut f = SchObject::new(SchId(1), SchKind::TextFrame);
    f.location = Point::new(mil(10.0 * z.loc.0 as f64), mil(10.0 * z.loc.1 as f64));
    f.corner = Some(Point::new(
        mil(10.0 * z.corner.0 as f64),
        mil(10.0 * z.corner.1 as f64),
    ));
    f.text = z.text.into();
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
    let font = |name: &str, size| SchFont {
        name: name.into(),
        size,
        bold: false,
        italic: false,
        underline: false,
        rotation: 0,
    };
    let sh = Sheet {
        file_name: "TFZOO.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: vec![font("Times New Roman", 10), font("Arial", 20)],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), f.clone()],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    (sh, f)
}

/// What one draw of a frame produced.
#[derive(Debug, Default)]
struct Drawn {
    /// Whole lines: (text, screen baseline y, screen first-glyph x, drawn width).
    whole: Vec<(String, f32, f32, f32)>,
    /// Cut lines (meshes of the font atlas): their vertices.
    cut: Vec<Vec<Pos2>>,
    stats: PaintStats,
    view: Option<View>,
}

fn draw(sh: &Sheet, centre: Point, px_per_mil: f64) -> Drawn {
    let ctx = Context::default();
    let mut out = Drawn::default();
    // twice: the first run binds nothing new, the second is the steady state (same as the first here)
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
            let mut v = View::new(screen);
            v.scale = px_per_mil / UNITS_PER_MIL as f64;
            v.center = (centre.x as f64, centre.y as f64);
            let (shapes, st) = sheet_shapes_culled_by(&painter, &v, sh, None);
            let mut d = Drawn {
                stats: st,
                view: Some(v),
                ..Default::default()
            };
            for s in &shapes {
                match s {
                    Shape::Text(t) => {
                        let row = &t.galley.rows[0];
                        let g = &row.row.glyphs[0];
                        d.whole.push((
                            t.galley.text().to_string(),
                            t.pos.y + row.pos.y + g.pos.y,
                            t.pos.x + row.pos.x + g.pos.x,
                            t.galley.size().x,
                        ));
                    }
                    Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => {
                        d.cut.push(m.vertices.iter().map(|v| v.pos).collect());
                    }
                    _ => {}
                }
            }
            out = d;
        });
        full.textures_delta.clear();
    }
    out
}

fn frame_rect(z: &Zoo) -> WRect {
    WRect::new(
        Point::new(mil(10.0 * z.loc.0 as f64), mil(10.0 * z.loc.1 as f64)),
        Point::new(mil(10.0 * z.corner.0 as f64), mil(10.0 * z.corner.1 as f64)),
    )
}

/// B: at each of the 10 scales every frame draws the same lines (texts, order, whole / cut) – no frame loses or gains
/// a line; a frame without ClipToRect draws exactly the lines of its layout; every whole line sits on its layout
/// baseline and line start (±1 px) with the layout's width (±1 px).
#[test]
fn every_frame_draws_the_same_lines_at_every_zoom() {
    for z in zoo() {
        let (sh, f) = sheet_of(&z);
        let lay = frame_layout(&sh, &f, z.text).expect("layout");
        let centre = frame_rect(&z).center();
        let mut first: Option<(Vec<String>, usize, PaintStats)> = None;
        for s in SCALES {
            let d = draw(&sh, centre, s);
            let texts: Vec<String> = d.whole.iter().map(|w| w.0.clone()).collect();
            let v = d.view.unwrap();
            if !z.clip {
                let want: Vec<String> = lay
                    .lines
                    .iter()
                    .map(|l| l.text.trim_end().to_string())
                    .filter(|t| !t.is_empty())
                    .collect();
                assert_eq!(texts, want, "{} at {s} px/mil", z.name);
                assert!(
                    d.cut.is_empty(),
                    "{}: nothing cut without ClipToRect",
                    z.name
                );
            }
            for (t, by, gx, w) in &d.whole {
                let l = lay
                    .lines
                    .iter()
                    .find(|l| l.text.trim_end() == t)
                    .expect("a drawn line is a layout line");
                let at = v.to_screen(Point::new(mil(l.x0), mil(l.baseline)));
                assert!(
                    (by - at.y).abs() <= 1.0 && (gx - at.x).abs() <= 1.0,
                    "{} {t:?} at {s} px/mil: drawn ({gx}, {by}), layout ({}, {})",
                    z.name,
                    at.x,
                    at.y
                );
                let lw = v.len(mil(l.width));
                assert!(
                    (w - lw).abs() <= 1.0,
                    "{} {t:?} at {s} px/mil: width {w} vs layout {lw}",
                    z.name
                );
            }
            assert_eq!(
                d.stats.frame_lines,
                d.whole.len() + d.cut.len(),
                "{} at {s}",
                z.name
            );
            let now = (texts, d.cut.len(), d.stats);
            match &first {
                None => first = Some(now),
                Some((t0, c0, st0)) => {
                    assert_eq!(&now.0, t0, "{}: whole lines at {s} px/mil", z.name);
                    assert_eq!(now.1, *c0, "{}: cut lines at {s} px/mil", z.name);
                    assert_eq!(
                        (now.2.frame_lines, now.2.clipped_rows),
                        (st0.frame_lines, st0.clipped_rows),
                        "{} at {s} px/mil",
                        z.name
                    );
                }
            }
        }
    }
}

/// C: no drawn glyph pixel of a ClipToRect frame lies outside the frame (+1 px); E2 shows 3 lines (2 whole, the third
/// cut), E4's third line is drawn and cut (ink in the top half of its line box, none below the frame); without
/// ClipToRect E1 draws its 5 lines, 2 of them below the frame bottom.
#[test]
fn clip_to_rect_cuts_lines_geometrically_and_drops_none_inside() {
    let zoo = zoo();
    for s in [0.110, 0.819, 4.0] {
        for z in zoo.iter().filter(|z| z.clip) {
            let (sh, _) = sheet_of(z);
            let r = frame_rect(z);
            let d = draw(&sh, r.center(), s);
            let v = d.view.unwrap();
            let fr = egui::Rect::from_two_pos(v.to_screen(r.min), v.to_screen(r.max)).expand(1.0);
            for m in &d.cut {
                assert!(
                    m.iter().all(|p| fr.contains(*p)),
                    "{} at {s}: cut line ink outside the frame",
                    z.name
                );
            }
            for (t, by, ..) in &d.whole {
                assert!(
                    *by <= fr.max.y && *by >= fr.min.y,
                    "{} {t:?} at {s}: whole line outside",
                    z.name
                );
            }
            if z.name == "E2" {
                // the third line's descenders end 0.6 mil above the frame bottom (whole), the fourth line's caps
                // 21 mil below it (invisible)
                assert_eq!(d.whole.len() + d.cut.len(), 3, "E2 at {s}: {:?}", d.whole);
                assert_eq!(d.stats.frame_lines, 3);
            }
            if z.name == "E4" {
                assert_eq!(
                    (d.whole.len(), d.cut.len()),
                    (2, 1),
                    "E4 at {s}: {:?}",
                    d.whole
                );
                // third line: baseline 3936.4 mil (PDF), em 179.6 mil → its box top ≈ 4099 mil, frame bottom 4000
                let (sh2, f2) = sheet_of(z);
                let l3 = &frame_layout(&sh2, &f2, z.text).unwrap().lines[2];
                let top = v.to_screen(Point::new(0, mil(l3.baseline + 0.9 * 179.6))).y;
                let mid = v
                    .to_screen(Point::new(0, mil(l3.baseline + 0.45 * 179.6)))
                    .y;
                let bottom = v.to_screen(r.min).y;
                let cut = &d.cut[0];
                assert!(
                    cut.iter().any(|p| p.y >= top - 1.0 && p.y <= mid),
                    "E4 at {s}: ink in the top half of the third line"
                );
                assert!(cut.iter().all(|p| p.y <= bottom + 1.0));
            }
        }
    }
    let e1 = zoo.iter().find(|z| z.name == "E1").unwrap();
    let (sh, _) = sheet_of(e1);
    let r = frame_rect(e1);
    let d = draw(&sh, r.center(), 0.819);
    let v = d.view.unwrap();
    let bottom = v.to_screen(r.min).y;
    assert_eq!(d.whole.len(), 5, "E1: {:?}", d.whole);
    assert_eq!(d.whole.iter().filter(|w| w.1 > bottom).count(), 2);
    assert_eq!(d.stats.clipped_rows, 0);
}

/// Below 2 px per em a line is a thin bar of its layout width – still drawn, the line count unchanged (spec §8).
#[test]
fn lines_below_two_pixels_are_bars_not_dropped() {
    let z = &zoo()[2]; // R03, 3 lines
    let (sh, f) = sheet_of(z);
    let n = frame_layout(&sh, &f, z.text).unwrap().lines.len();
    let d = draw(&sh, frame_rect(z).center(), 0.01);
    assert!(d.whole.is_empty());
    assert_eq!(d.stats.frame_lines, n);
}

/// The most the view zooms in: 1e-3 px per unit.
const DEEPEST: f64 = 1e-3 * UNITS_PER_MIL as f64;

/// A label and a frame, each at every zoom up to the deepest: the letters outgrow the font texture (egui stops the
/// program there), but the texts are still drawn, at their place and as wide as the zoom says.
#[test]
fn texts_far_larger_than_the_font_texture_are_drawn_to_scale() {
    let mut z = zoo().remove(0);
    z.text = "WMW";
    let (mut sh, f) = sheet_of(&z);
    let mut label = SchObject::new(SchId(2), SchKind::Label);
    label.location = Point::new(mil(1000.0), mil(1000.0));
    label.text = "MWM".into();
    label.font_id = 1;
    sh.objects.push(label);
    let lay = frame_layout(&sh, &f, z.text).expect("layout");
    let line = &lay.lines[0];
    let frame_at = Point::new(mil(line.x0), mil(line.baseline));
    // place (first glyph against its anchor) and width of both texts in mil, measured at 4 px/mil
    let measure = |s: f64| {
        let d = draw(&sh, frame_at, s);
        let v = d.view.unwrap();
        let of = |text: &str, at: Point| {
            let w = d.whole.iter().find(|w| w.0 == text).expect("drawn");
            let p = v.to_screen(at);
            [(w.2 - p.x) as f64, (w.1 - p.y) as f64, w.3 as f64].map(|px| px / s)
        };
        [
            of("WMW", frame_at),
            of("MWM", Point::new(mil(1000.0), mil(1000.0))),
        ]
    };
    let want = measure(4.0);
    for s in [9.0, 30.0, DEEPEST] {
        // egui rounds to the pixel of the largest size a text is laid out at (768 px here, for an em of 90 mil)
        for (got, want) in measure(s).iter().flatten().zip(want.iter().flatten()) {
            assert!(
                (got - want).abs() < 0.6,
                "{s} px/mil: {got} mil, want {want}"
            );
        }
    }
}

/// The letters of an enlarged text cover the area the zoom says (the mesh, not only the box), the format the sheet
/// output reads has the full size, and a screen with more pixels per point takes no larger letters.
#[test]
fn an_enlarged_text_has_its_letters_and_its_format_enlarged() {
    for ppp in [1.0f32, 2.0] {
        let ctx = Context::default();
        ctx.set_pixels_per_point(ppp);
        let mut seen = 0;
        for _ in 0..2 {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.ctx().layer_painter(LayerId::background());
                let at = |size: f32| {
                    let fmt = |px| {
                        tr_render::sheet::text_format(None, px, egui::Color32::RED, false, None)
                    };
                    tr_render::big_text::layout(&p, "Wg".into(), size, fmt)
                };
                let most = tr_render::big_text::largest(&p, "Wg", egui::FontId::proportional);
                assert_eq!(most, 768.0 / ppp);
                let (small, big) = (at(most), at(most * 1000.0));
                for (a, b) in [
                    (small.mesh_bounds.height(), big.mesh_bounds.height()),
                    (small.mesh_bounds.width(), big.mesh_bounds.width()),
                    (small.size().x, big.size().x),
                    (most, big.job.sections[0].format.font_id.size),
                    (
                        small.rows[0].row.glyphs[1].pos.x,
                        big.rows[0].row.glyphs[1].pos.x,
                    ),
                ] {
                    assert!(a > 0.0 && (b / a - 1000.0).abs() < 0.01, "{a} {b}");
                }
                seen += 1;
            });
            full.textures_delta.clear();
        }
        assert_eq!(seen, 2);
    }
}

/// The letter size follows the font texture of the graphics card and the widest letter of the text.
#[test]
fn a_small_font_texture_or_a_wide_letter_takes_smaller_letters() {
    let largest = |side: usize, text: &str| {
        let ctx = Context::default();
        let input = egui::RawInput {
            max_texture_side: Some(side),
            ..Default::default()
        };
        let mut size = 0.0;
        let mut full = ctx.run_ui(input, |ui| {
            let p = ui.ctx().layer_painter(LayerId::background());
            size = tr_render::big_text::largest(&p, text, egui::FontId::proportional);
        });
        full.textures_delta.clear();
        size
    };
    assert_eq!(largest(16384, "Wg"), 768.0);
    assert_eq!(largest(2048, "Wg"), 768.0);
    assert_eq!(largest(1024, "Wg"), 512.0);
    eprintln!(
        "ZZ {:?}",
        [
            "\u{1c4}",
            "\u{33be}",
            "\u{1f5d6}",
            "\u{2026}",
            "\u{1f600}",
            "\u{fdfa}",
            "\u{2e3a}"
        ]
        .map(|t| largest(1024, t))
    );
}
