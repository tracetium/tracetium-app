//! A net label with backslash negation (QUEUE Q-338): bars over the negated characters, no backslashes, the text
//! itself where it was. Expected numbers = values measured in the reference tool's vector output (text NRST, every
//! character negated, unless a case says otherwise; accuracy about ±3 mil). Synthetic data only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};
use tr_render::net_label::{extent, NetLabelText};
use tr_render::sheet::sheet_shapes;
use tr_render::View;

const HOT: (f64, f64) = (3000.0, 2000.0);

fn sheet(font: (&str, u16, bool), text: &str, orientation: u8) -> Sheet {
    let mut label = SchObject::new(SchId(1), SchKind::NetLabel);
    label.location = Point::new(mil(HOT.0), mil(HOT.1));
    label.font_id = 1;
    label.orientation = orientation;
    label.text = text.into();
    Sheet {
        file_name: "Negation.SchDoc".into(),
        width: mil(6000.0),
        height: mil(4000.0),
        fonts: vec![SchFont {
            name: font.0.into(),
            size: font.1,
            bold: font.2,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), label],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Runs `f` with the sheet's own font faces bound.
fn with_faces<R>(s: &Sheet, mut f: impl FnMut(&egui::Painter) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    tr_render::sheet_fonts::request_sheet(s);
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            out = Some(f(&ui.ctx().layer_painter(LayerId::background())));
        });
        full.textures_delta.clear();
        tr_render::sheet_fonts::install_pending(&ctx);
    }
    out.expect("painted")
}

#[derive(Debug)]
struct Scene {
    texts: Vec<String>,
    /// Bars in mil relative to the hot spot, turned back to orientation 0: x from, x to, y of the centre.
    bars: Vec<(f64, f64, f64)>,
    /// Stroke width in mil and colour of each bar, and the text's colour.
    pens: Vec<(f64, egui::Color32)>,
    ink: egui::Color32,
    /// Baseline of the first row above the hot spot, mil, turned back likewise.
    baseline: f64,
    counted: usize,
}

fn scene(s: &Sheet, px_per_mil: f64) -> Scene {
    let turn = s.objects[1].orientation;
    with_faces(s, |p| {
        let v = View {
            scale: px_per_mil / mil(1.0) as f64,
            center: (mil(HOT.0) as f64, mil(HOT.1) as f64),
            screen: Rect::from_min_max(Pos2::ZERO, Pos2::new(1800.0, 1200.0)),
        };
        let back = |q: Pos2| {
            let w = v.to_world(q);
            let (x, y) = (
                w.x as f64 / mil(1.0) as f64 - HOT.0,
                w.y as f64 / mil(1.0) as f64 - HOT.1,
            );
            match turn {
                0 => (x, y),
                1 => (y, -x),
                2 => (-x, -y),
                _ => (-y, x),
            }
        };
        let (shapes, stats) = sheet_shapes(p, &v, s);
        let mut out = Scene {
            texts: vec![],
            bars: vec![],
            pens: vec![],
            ink: egui::Color32::TRANSPARENT,
            baseline: 0.0,
            counted: stats.negation_bars,
        };
        for sh in &shapes {
            match sh {
                Shape::Text(t) => {
                    out.texts.push(t.galley.text().to_string());
                    out.ink = t.galley.job.sections[0].format.color;
                    let g = &t.galley.rows[0].row.glyphs[0];
                    let (x, y) = (g.pos.x, t.galley.rows[0].pos.y + g.pos.y);
                    let (sn, cs) = t.angle.sin_cos();
                    out.baseline = back(t.pos + egui::vec2(x * cs - y * sn, x * sn + y * cs)).1;
                }
                Shape::LineSegment { points, stroke } => {
                    let (a, b) = (back(points[0]), back(points[1]));
                    assert!((a.1 - b.1).abs() < 0.1, "the bar runs along the text");
                    out.bars.push((a.0, b.0, a.1));
                    out.pens
                        .push((stroke.width as f64 / px_per_mil, stroke.color));
                }
                _ => {}
            }
        }
        out
    })
}

fn near(what: &str, got: f64, want: f64, tol: f64) {
    assert!(
        (got - want).abs() <= tol,
        "{what}: {got:.1}, measured {want} (tolerance {tol:.1})"
    );
}

#[test]
fn the_bar_lies_where_it_was_measured_in_every_font_size() {
    let (times, arial) = ("Times New Roman", "Arial");
    // font, bar above the hot spot, bar above the baseline, end of the bar from the hot spot
    for (font, above_hot, above_base, end) in [
        ((times, 8, false), 76.4, 65.0, 182.7),
        ((times, 10, false), 96.6, 80.1, 228.4),
        ((times, 14, false), 136.9, 110.7, 319.9),
        ((times, 20, false), 197.2, 161.3, 457.0),
        ((times, 28, false), 277.6, 222.9, 639.9),
        ((arial, 10, false), 97.9, 78.9, 241.8),
        ((arial, 20, false), 198.2, 160.4, 483.7),
        ((times, 20, true), 198.5, 160.1, 475.2),
    ] {
        let s = scene(&sheet(font, r"N\R\S\T\", 0), 1.0);
        assert_eq!(s.texts, ["NRST"], "{font:?}");
        assert_eq!((s.bars.len(), s.counted), (1, 1), "{font:?}: {s:?}");
        let (x0, x1, y) = s.bars[0];
        near(&format!("{font:?} start"), x0, 0.0, 0.5);
        near(&format!("{font:?} above hot spot"), y, above_hot, 3.5);
        near(
            &format!("{font:?} above baseline"),
            y - s.baseline,
            above_base,
            3.0,
        );
        // the reference sets glyphs on its device grid: up to 1.1 % shorter than the plain advances
        near(
            &format!("{font:?} end"),
            x1,
            end,
            f64::max(3.0, end * 0.011),
        );
        near(&format!("{font:?} pen"), s.pens[0].0, 9.1, 0.1);
        assert_eq!(
            s.pens[0].1, s.ink,
            "{font:?}: the bar has the text's colour"
        );
    }
}

#[test]
fn only_the_characters_before_a_backslash_get_a_bar() {
    let times10 = ("Times New Roman", 10, false);
    for (stored, shown, want) in [
        (r"N\R\ST", "NRST", Some((0.0, 125.5))),
        (r"WR\D\", "WRD", Some((85.1, 207.2))),
        (r"D\0\", "D0", Some((0.0, 107.2))),
        (r"A\", "A", Some((0.0, 64.1))),
        // a leading backslash is hidden and negates nothing
        (r"\RESET", "RESET", None),
        ("RESET", "RESET", None),
    ] {
        let s = scene(&sheet(times10, stored, 0), 1.0);
        assert_eq!(s.texts, [shown], "{stored}");
        assert_eq!(s.bars.len(), usize::from(want.is_some()), "{stored}");
        if let Some((from, to)) = want {
            near(&format!("{stored} from"), s.bars[0].0, from, 3.0);
            near(&format!("{stored} to"), s.bars[0].1, to, 3.0);
        }
    }
}

#[test]
fn the_bar_turns_with_the_text_and_stays_on_its_top_side() {
    for turn in 1..4 {
        let s = scene(
            &sheet(("Times New Roman", 20, false), r"N\R\S\T\", turn),
            1.0,
        );
        let (x0, x1, y) = s.bars[0];
        near(&format!("turn {turn} start"), x0, 0.0, 0.5);
        near(&format!("turn {turn} end"), x1, 457.0, 5.1);
        near(&format!("turn {turn} height"), y - s.baseline, 160.0, 3.0);
    }
}

#[test]
fn the_bar_fits_the_text_at_every_zoom_and_goes_with_it_when_too_small() {
    let sh = sheet(("Times New Roman", 10, false), r"WR\D\", 0);
    for zoom in [0.2, 0.5, 2.0, 4.0] {
        let s = scene(&sh, zoom);
        // at most a pixel of the glyph grid
        let tol = 3.0 + 1.0 / zoom;
        near(&format!("zoom {zoom} from"), s.bars[0].0, 85.1, tol);
        near(&format!("zoom {zoom} to"), s.bars[0].1, 207.2, tol);
        near(&format!("zoom {zoom} height"), s.bars[0].2, 96.6, 3.5);
    }
    let s = scene(&sh, 0.01);
    assert!(s.texts.is_empty() && s.bars.is_empty(), "{s:?}");
}

#[test]
fn negation_marks_split_into_shown_text_and_runs() {
    let of = |s: &str| {
        let t = NetLabelText::of(s);
        (t.text, t.negated)
    };
    let one = |a: usize, b: usize| std::iter::once(a..b).collect::<Vec<_>>();
    assert_eq!(of("CLK"), ("CLK".into(), vec![]));
    assert_eq!(of(r"Č\S\_1"), ("ČS_1".into(), one(0, 2)));
    assert_eq!(of(r"A\BC\D"), ("ABCD".into(), vec![0..1, 2..3]));
    assert_eq!(of(r"A\\B"), ("AB".into(), one(0, 1)));
    assert_eq!(of(r"A~1\B\"), ("A\nB".into(), one(2, 3)));
    // nothing to show without the marks: the stored text stays visible
    assert_eq!(of(r"\"), (r"\".into(), vec![]));
    assert_eq!(of(""), (String::new(), vec![]));
}

#[test]
fn a_bar_on_the_second_line_lies_over_the_second_line() {
    let s = scene(&sheet(("Times New Roman", 10, false), r"AB~1WR\D\", 0), 1.0);
    assert_eq!(s.bars.len(), 1);
    near("from", s.bars[0].0, 85.1, 3.0);
    near("height", s.bars[0].2, 96.6, 3.5);
}

#[test]
fn the_pick_box_follows_the_shown_text_and_holds_the_bar() {
    let times28 = ("Times New Roman", 28, false);
    for turn in 0..4 {
        let sh = sheet(times28, r"W\W\W\", turn);
        let plain = sheet(times28, "WWW", turn);
        let (r, p) = (
            extent(&sh, &sh.objects[1]),
            extent(&plain, &plain.objects[1]),
        );
        // both ends of the bar with half its pen
        let (x1, top) = {
            let b = scene(&sh, 1.0).bars[0];
            (mil(b.1 - 2.0), mil(b.2 + 4.0))
        };
        for x in [0, x1] {
            let q = match turn {
                0 => Point::new(x, top),
                1 => Point::new(-top, x),
                2 => Point::new(-x, -top),
                _ => Point::new(top, -x),
            };
            assert!(r.contains(sh.objects[1].location + q), "turn {turn}: {r:?}");
        }
        assert!(r.contains(p.min) && r.contains(p.max));
        // the marks take no room: far less than the box of six characters
        let long = |r: &tr_model::units::Rect| (r.max.x - r.min.x).max(r.max.y - r.min.y);
        assert!(long(&r) < long(&p) * 3 / 2, "{r:?} {p:?}");
    }
}

#[test]
fn the_pdf_page_draws_the_bar() {
    let bars = |text: &str| {
        let s = sheet(("Times New Roman", 10, false), text, 0);
        let pg = with_faces(&s, |p| tr_render::sheet_pdf::sheet_page(p, &s));
        let lines: Vec<&str> = pg.content.lines().collect();
        // a stroke of the bar's pen (mm), then its path
        let pen = format!("{} w", (9.1 * 0.0254 * 1000.0_f64).round() / 1000.0);
        let paths: Vec<Vec<f64>> = lines
            .windows(2)
            .filter(|w| w[0] == pen)
            .map(|w| {
                w[1].split_whitespace()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .map(|mm| mm / 0.0254)
                    .collect()
            })
            .collect();
        (paths, pg.stats.negation_bars)
    };
    let (paths, counted) = bars(r"N\R\ST");
    assert_eq!((paths.len(), counted), (1, 1));
    let p = &paths[0];
    near("from", p[0] - HOT.0, 0.0, 0.5);
    near("to", p[2] - HOT.0, 125.5, 3.0);
    near("height", p[1] - HOT.1, 96.6, 3.5);
    assert_eq!(bars("NRST").0.len(), 0);
}
