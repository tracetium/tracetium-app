//! QUEUE Q-228: a No ERC marker is drawn as measured in the reference – the glyph of its stored `Symbol` (Thin / Thick
//! / Small Cross, Checkbox, Triangle; `tr_render::noerc`), on screen and in the vector output. The layout of the
//! reference scratch sheet: the five markers at x = 1000 + 400·i mil, y = 1000 mil, Orientation 1. Synthetic objects
//! only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

const SYMBOLS: [&str; 5] = [
    "Thin Cross",
    "Thick Cross",
    "Small Cross",
    "Checkbox",
    "Triangle",
];

fn sheet() -> Sheet {
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    for (i, s) in SYMBOLS.iter().enumerate() {
        let mut o = SchObject::new(SchId(i as u32 + 1), SchKind::NoErc);
        o.location = Point::new(mil(1000.0 + 400.0 * i as f64), mil(1000.0));
        o.orientation = 1;
        o.color = 255;
        o.props.set("Symbol", *s);
        objects.push(o);
    }
    Sheet {
        file_name: "NoErc.SchDoc".into(),
        width: mil(11500.0),
        height: mil(7600.0),
        fonts: vec![SchFont {
            name: "Times New Roman".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn painted(s: &Sheet) -> (Vec<Shape>, PaintStats, View) {
    let ctx = Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let mut v = View::new(Rect::from_min_size(Pos2::ZERO, egui::vec2(1150.0, 760.0)));
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
            0.0,
        );
        let (shapes, stats) = sheet_shapes(&painter, &v, s);
        out = Some((shapes, stats, v));
    });
    full.textures_delta.clear();
    out.unwrap()
}

/// A drawn path: corners (sheet mils), closed, filled, pen width.
type Drawn = (Vec<(i64, i64)>, bool, bool, f32);

fn mils(v: &View, q: Pos2) -> (i64, i64) {
    let w = v.to_world(q);
    (
        (w.x as f64 / mil(1.0) as f64).round() as i64,
        (w.y as f64 / mil(1.0) as f64).round() as i64,
    )
}

fn near(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2
}

#[test]
fn each_symbol_draws_its_measured_glyph() {
    let s = sheet();
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.no_erc_symbols, [1, 1, 1, 1, 1], "{stats:?}");
    let paths: Vec<Drawn> = shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Path(p) => Some((
                p.points.iter().map(|q| mils(&v, *q)).collect(),
                p.closed,
                p.fill != egui::Color32::TRANSPARENT,
                match &p.stroke.color {
                    egui::epaint::ColorMode::Solid(_) => p.stroke.width,
                    _ => 0.0,
                },
            )),
            _ => None,
        })
        .collect();
    let has = |want: &[(i64, i64)], closed: bool, filled: bool| {
        paths.iter().any(|(pts, c, f, _)| {
            *c == closed
                && *f == filled
                && pts.len() == want.len()
                && pts.iter().zip(want).all(|(a, b)| near(*a, *b))
        })
    };
    // Thin Cross ±40 and Small Cross ±20 diagonals
    assert!(has(&[(960, 960), (1040, 1040)], false, false));
    assert!(has(&[(1780, 1020), (1820, 980)], false, false));
    // Checkbox: hairline diagonal to the hot spot, the square and the check mark
    assert!(has(&[(2200, 1000), (2180, 1020)], false, false));
    assert!(has(
        &[(2140, 1060), (2180, 1060), (2180, 1020), (2140, 1020)],
        true,
        false
    ));
    assert!(has(
        &[(2145, 1043), (2155, 1033), (2175, 1053)],
        false,
        false
    ));
    // Triangle: filled, apex on the hot spot
    assert!(
        has(&[(2600, 1000), (2627, 1046), (2573, 1046)], false, true)
            || has(&[(2600, 1000), (2627, 1046), (2573, 1046)], true, true)
    );
}

#[test]
fn a_click_on_the_checkbox_square_picks_the_marker() {
    let s = sheet();
    let hit = tr_render::pick::extent_box(&s, s.get(SchId(4)).unwrap()).expect("box");
    assert!(hit.contains(Point::new(mil(2150.0), mil(1050.0))));
    assert!(!hit.contains(Point::new(mil(2230.0), mil(1030.0))));
}

/// The vector page has the same glyphs: the Triangle as one filled 3-corner path with its apex on the hot spot
/// (66.04, 25.4) mm, the Checkbox square as a closed outline 20..60 mil up-left of (55.88, 25.4) mm, the thick pen.
#[test]
fn the_pdf_page_has_the_glyphs() {
    let s = sheet();
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.no_erc_symbols, [1, 1, 1, 1, 1]);
    let found = |want: &[(f64, f64)], end: &str| {
        page.content.lines().any(|l| {
            let n: Vec<f64> = l
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            n.len() == 2 * want.len()
                && l.ends_with(end)
                && want.iter().all(|w| {
                    (0..want.len())
                        .any(|k| (n[2 * k] - w.0).abs() < 0.01 && (n[2 * k + 1] - w.1).abs() < 0.01)
                })
        })
    };
    assert!(
        found(
            &[(66.04, 25.4), (66.7174, 26.5733), (65.3626, 26.5733)],
            " h f"
        ),
        "{}",
        page.content
    );
    assert!(
        found(
            &[
                (54.356, 26.924),
                (55.372, 26.924),
                (55.372, 25.908),
                (54.356, 25.908)
            ],
            " h S"
        ),
        "{}",
        page.content
    );
}
