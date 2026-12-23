//! QUEUE Q-228 phase 1: sheet lines and polylines are drawn in their stored line style – on screen and in the vector
//! output (the looks and their measurements: `tr_render::linestyle`). Synthetic objects only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

/// A 1600 mil line per style (Small, as stored by the reference) and a dash-dot polyline with two 45° legs, plus one
/// solid line.
fn sheet() -> Sheet {
    let line = |id: u32, y: f64, keys: &[(&str, &str)]| {
        let mut o = SchObject::new(SchId(id), SchKind::Line);
        o.location = Point::new(mil(1500.0), mil(y));
        o.corner = Some(Point::new(mil(3100.0), mil(y)));
        o.line_width = 1;
        o.color = 0xFF0000;
        for (k, v) in keys {
            o.props.set(k, *v);
        }
        o
    };
    let mut poly = SchObject::new(SchId(5), SchKind::Polyline);
    poly.points = vec![
        Point::new(mil(7500.0), mil(1500.0)),
        Point::new(mil(8300.0), mil(2300.0)),
        Point::new(mil(9100.0), mil(1500.0)),
    ];
    poly.line_width = 1;
    poly.props.set("LineStyleExt", "3");
    Sheet {
        file_name: "Lines.SchDoc".into(),
        width: mil(11500.0),
        height: mil(7600.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            line(1, 6000.0, &[]),
            line(2, 5000.0, &[("LineStyle", "1"), ("LineStyleExt", "1")]),
            line(3, 4000.0, &[("LineStyle", "2"), ("LineStyleExt", "2")]),
            line(4, 3000.0, &[("LineStyleExt", "3")]),
            poly,
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn with_painter<R>(f: impl Fn(&egui::Painter) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        out = Some(f(&ui.ctx().layer_painter(LayerId::background())));
    });
    full.textures_delta.clear();
    out.unwrap()
}

/// The shapes of the sheet at `px_per_mil`, the whole sheet in view.
fn on_screen(px_per_mil: f32) -> (Vec<Shape>, PaintStats) {
    let s = sheet();
    with_painter(|painter| {
        let mut v = View::new(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(11500.0 * px_per_mil, 7600.0 * px_per_mil),
        ));
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
            0.0,
        );
        sheet_shapes(painter, &v, &s)
    })
}

fn segments(shapes: &[Shape]) -> Vec<(Pos2, Pos2, f32)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::LineSegment { points, stroke } => Some((points[0], points[1], stroke.width)),
            _ => None,
        })
        .collect()
}

#[test]
fn styled_lines_are_dashes_on_screen_and_the_solid_one_is_not() {
    // 0.4 px per mil: the Small pen (10 mil) is 4 px wide – dashes 12 px, gaps 4 px, like the reference capture
    let (shapes, stats) = on_screen(0.4);
    assert_eq!(stats.styled_lines, 4, "{stats:?}");
    let seg = segments(&shapes);
    assert_eq!(stats.style_marks, seg.len());
    let row = |y_mil: f32| -> Vec<(f32, f32)> {
        let y = (7600.0 - y_mil) * 0.4;
        seg.iter()
            .filter(|(a, b, _)| (a.y - y).abs() < 0.5 && (b.y - y).abs() < 0.5)
            .map(|(a, b, _)| (a.x, b.x))
            .collect()
    };
    // the solid line is one path, not segments
    assert!(row(6000.0).is_empty());
    let (dashed, dotted, dashdot) = (row(5000.0), row(4000.0), row(3000.0));
    // 1600 mil = 640 px: 40 dashes (period 16), 80 dots (period 8), 26.7 dash-dot periods (24) = 27 dashes + 26 dots
    assert_eq!((dashed.len(), dotted.len(), dashdot.len()), (40, 80, 53));
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    assert!(dashed.iter().all(|d| near(d.1 - d.0, 12.0)), "{dashed:?}");
    assert!(near(dashed[1].0 - dashed[0].1, 4.0));
    assert!(dotted.iter().all(|d| near(d.1 - d.0, 4.0)));
    assert!(near(dotted[1].0 - dotted[0].1, 4.0));
    assert!(near(dashdot[0].1 - dashdot[0].0, 12.0) && near(dashdot[1].1 - dashdot[1].0, 4.0));
    // the pattern starts at the line start
    assert!(near(dashed[0].0, 1500.0 * 0.4) && near(dotted[0].0, 1500.0 * 0.4));
    // every piece has the line's pen
    assert!(seg.iter().all(|s| near(s.2, 4.0)));
    // the polyline is dash-dot too: pieces off the three rows
    assert!(seg.len() > 40 + 80 + 53);
}

/// The Smallest width is a one-pixel pen at every zoom level: its pattern does not grow with the zoom.
#[test]
fn the_smallest_width_keeps_its_pixel_pattern() {
    let mut l = SchObject::new(SchId(1), SchKind::Line);
    l.location = Point::new(mil(1000.0), mil(1000.0));
    l.corner = Some(Point::new(mil(2000.0), mil(1000.0)));
    l.props.set("LineStyle", "1");
    let mut s = sheet();
    s.objects.truncate(1);
    s.objects.push(l);
    for scale in [0.05f32, 0.2, 1.0] {
        let seg = with_painter(|painter| {
            let mut v = View::new(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(11500.0 * scale, 7600.0 * scale),
            ));
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
                0.0,
            );
            segments(&sheet_shapes(painter, &v, &s).0)
        });
        assert!(seg.len() >= 2, "scale {scale}");
        assert!(
            (seg[0].1.x - seg[0].0.x - 3.0).abs() < 0.05,
            "scale {scale}"
        );
        assert!(
            (seg[1].0.x - seg[0].1.x - 1.0).abs() < 0.05,
            "scale {scale}"
        );
    }
}

/// The vector page: the dashed 1600 mil Small line is 32 strokes of 31.25 mil, the dotted one 80 discs, the dash-dot
/// one 22 strokes + 22 discs; the polyline 2 × 16 of each; the solid line one stroke.
#[test]
fn the_pdf_page_carries_the_fitted_patterns() {
    let s = sheet();
    let page = with_painter(|painter| tr_render::sheet_pdf::sheet_page(painter, &s));
    assert_eq!(page.stats.styled_lines, 4);
    assert_eq!(page.stats.style_marks, 32 + 80 + 44 + 64);
    // strokes: `x y m x y l S`; discs: filled 24-gons `… h f`
    let strokes: Vec<Vec<f64>> = page
        .content
        .lines()
        .filter(|l| l.ends_with("l S"))
        .map(|l| {
            l.split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect()
        })
        .filter(|v: &Vec<f64>| v.len() == 4)
        .collect();
    let mm = |mils: f64| mils * 0.0254;
    let on_row = |y_mil: f64| -> Vec<&Vec<f64>> {
        strokes
            .iter()
            .filter(|v| (v[1] - mm(y_mil)).abs() < 0.01 && (v[3] - mm(y_mil)).abs() < 0.01)
            .collect()
    };
    assert_eq!(on_row(6000.0).len(), 1, "the solid line");
    let dashed = on_row(5000.0);
    assert_eq!(dashed.len(), 32);
    assert!(dashed
        .iter()
        .all(|v| ((v[2] - v[0]) - mm(31.25)).abs() < 0.01));
    assert!(((dashed[1][0] - dashed[0][2]) - mm(18.75)).abs() < 0.01);
    assert!(on_row(4000.0).is_empty(), "dots are discs, not strokes");
    assert_eq!(on_row(3000.0).len(), 22);
    // (a disc is a filled 24-gon; the paper is a filled rectangle)
    let discs = page
        .content
        .lines()
        .filter(|l| l.ends_with("h f") && l.matches(" l ").count() == 23)
        .count();
    assert_eq!(discs, 80 + 22 + 32);
}
