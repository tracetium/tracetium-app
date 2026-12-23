//! QUEUE Q-056 (P-schematic-0060): every power port draws the symbol of its Style – 11 styles (Circle, Arrow, Bar, Wave,
//! Power Ground, Signal Ground, Earth, GOST Arrow / Power Ground / Earth / Bar) – on the canvas and on the Smart PDF
//! page, and is hit on that symbol. Synthetic sheet, no private data. Glyph proportions are UNVERIFIED (no oracle).
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

fn port(id: u32, x: f64, style: i32, orientation: u8) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::PowerPort);
    o.location = Point::new(mil(x), mil(1500.0));
    o.text = format!("P{id}");
    o.font_id = 1;
    o.style = style;
    o.orientation = orientation;
    o
}

fn sheet(ports: Vec<SchObject>) -> Sheet {
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    objects.extend(ports);
    Sheet {
        file_name: "P.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: vec![SchFont {
            name: "Arial".into(),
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

fn with_painter<R>(f: impl Fn(&egui::Painter, &View) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1200.0));
            let mut v = View::new(screen);
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(mil(4000.0), mil(3000.0))),
                0.02,
            );
            out = Some(f(&painter, &v));
        });
        full.textures_delta.clear();
    }
    out.unwrap()
}

/// Line / polygon shapes drawn (texts left out).
fn strokes(shapes: &[Shape]) -> usize {
    shapes
        .iter()
        .filter(|s| matches!(s, Shape::Path(_) | Shape::LineSegment { .. }))
        .count()
}

#[test]
fn each_style_draws_its_own_symbol() {
    let all: Vec<SchObject> = (0..11)
        .map(|s| port(s as u32 + 1, 300.0 + 330.0 * s as f64, s, 1))
        .collect();
    let (_, st) = with_painter(|p, v| sheet_shapes(p, v, &sheet(all.clone())));
    assert_eq!(st.power_styles, [1; 11]);
    // one port at a time: the stroke counts differ between the bar family and the grounds, and the shapes of
    // two styles are never the same
    let mut seen: Vec<Vec<Shape>> = vec![];
    for s in 0..11 {
        let (shapes, st) =
            with_painter(|p, v| sheet_shapes(p, v, &sheet(vec![port(1, 2000.0, s, 1)])));
        assert_eq!(st.power_styles[s as usize], 1, "style {s}");
        assert!(strokes(&shapes) >= 2, "style {s}: stem + symbol");
        let lines: Vec<Shape> = shapes
            .into_iter()
            .filter(|x| !matches!(x, Shape::Text(_)))
            .collect();
        assert!(!seen.contains(&lines), "style {s} draws like another one");
        seen.push(lines);
    }
    // Power Ground (corpus GND) draws three bars more than Bar (corpus VCC)
    let n = |s: i32| {
        strokes(&with_painter(|p, v| sheet_shapes(p, v, &sheet(vec![port(1, 2000.0, s, 1)]))).0)
    };
    assert_eq!(n(4), n(2) + 2);
    // an unknown ordinal (Custom from an import) draws as Bar
    let (a, st) = with_painter(|p, v| sheet_shapes(p, v, &sheet(vec![port(1, 2000.0, 42, 1)])));
    assert_eq!(st.power_styles[2], 1);
    assert_eq!(strokes(&a), n(2));
}

#[test]
fn the_hit_box_covers_the_drawn_symbol() {
    // GND pointing down (orientation 3): the third bar sits 140 mil below the hot spot
    let sh = sheet(vec![port(1, 2000.0, 4, 3)]);
    let o = &sh.objects[1];
    let r = tr_render::pick::extent_box(&sh, o).unwrap();
    assert!(r.min.y <= mil(1500.0 - 140.0), "{r:?}");
    assert!(
        r.min.x <= mil(2000.0 - 50.0) && r.max.x >= mil(2000.0 + 50.0),
        "{r:?}"
    );
    // Bar pointing up: 100 mil above, ±50 wide
    let sh = sheet(vec![port(1, 2000.0, 2, 1)]);
    let r = tr_render::pick::extent_box(&sh, &sh.objects[1]).unwrap();
    assert!(r.max.y >= mil(1600.0) && r.min.y <= mil(1500.0), "{r:?}");
}

#[test]
fn smart_pdf_page_draws_the_style() {
    let gnd = with_painter(|p, _| {
        tr_render::sheet_pdf::sheet_page(p, &sheet(vec![port(1, 2000.0, 4, 3)]))
    });
    let bar = with_painter(|p, _| {
        tr_render::sheet_pdf::sheet_page(p, &sheet(vec![port(1, 2000.0, 2, 1)]))
    });
    // a path is stroked with " S" in the page content
    let paths = |c: &str| {
        c.lines()
            .filter(|l| l.trim_end().ends_with(" S") || l.trim() == "S")
            .count()
    };
    assert!(
        paths(&gnd.content) > paths(&bar.content),
        "GND {} vs bar {}",
        paths(&gnd.content),
        paths(&bar.content)
    );
}
