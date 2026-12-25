//! QUEUE Q-228: a pin carries the direction symbol of its electrical type as measured in the reference
//! (`tr_render::pinsym`): Input = one triangle pointing into the body, Output = one pointing away, I/O = both, every
//! other type the plain line; on screen and in the vector output. Synthetic objects only: one part, body edge at
//! x 2000 mil, pins to the left (Orientation 2) 200 mil apart, length 300 mil, one per type 0..7.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{PinElectrical, Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

fn sheet() -> Sheet {
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    let mut part = SchObject::new(SchId(1), SchKind::Component);
    part.location = Point::new(mil(2000.0), mil(1000.0));
    part.current_part = 1;
    part.part_count = 1;
    objects.push(part);
    for n in 0..8i64 {
        let mut p = SchObject::new(SchId(n as u32 + 2), SchKind::Pin);
        p.owner = Some(SchId(1));
        p.location = Point::new(mil(2000.0), mil(2400.0 - 200.0 * n as f64));
        p.orientation = 2;
        p.pin_length = mil(300.0);
        p.electrical = Some(PinElectrical::from_code(n));
        p.name = format!("P{n}");
        p.text = format!("{}", n + 1);
        objects.push(p);
    }
    // a passive pin on the top side of the body (Orientation 1): turned texts, no triangle
    let mut top = SchObject::new(SchId(20), SchKind::Pin);
    top.owner = Some(SchId(1));
    top.location = Point::new(mil(3000.0), mil(3000.0));
    top.orientation = 1;
    top.pin_length = mil(300.0);
    top.electrical = Some(PinElectrical::Passive);
    top.name = "TOP".into();
    top.text = "9".into();
    objects.push(top);
    Sheet {
        file_name: "Pins.SchDoc".into(),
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

/// Filled 3-corner shapes (sheet mils) of the painted list.
fn filled_triangles(shapes: &[Shape], v: &View) -> Vec<Vec<(i64, i64)>> {
    shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Path(p) if p.fill != egui::Color32::TRANSPARENT && p.points.len() == 3 => {
                Some(p.points.iter().map(|q| mils(v, *q)).collect())
            }
            _ => None,
        })
        .collect()
}

fn has(tris: &[Vec<(i64, i64)>], want: [(i64, i64); 3]) -> bool {
    tris.iter()
        .any(|t| want.iter().all(|w| t.iter().any(|p| near(*p, *w))))
}

#[test]
fn input_io_and_output_pins_draw_their_triangles_and_nothing_else_does() {
    let s = sheet();
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.pin_direction_symbols, [1, 1, 1], "{stats:?}");
    let tris = filled_triangles(&shapes, &v);
    assert_eq!(tris.len(), 4, "{tris:?}");
    // Input (y 2400): tip on the body edge, base 60 mil out
    assert!(has(&tris, [(2000, 2400), (1940, 2380), (1940, 2420)]));
    // I/O (y 2200): the Input triangle + the outer one, base 70, tip 130
    assert!(has(&tris, [(2000, 2200), (1940, 2180), (1940, 2220)]));
    assert!(has(&tris, [(1870, 2200), (1930, 2180), (1930, 2220)]));
    // Output (y 2000): base on the body edge, tip 60 mil out
    assert!(has(&tris, [(1940, 2000), (2000, 1980), (2000, 2020)]));
    // the outline is drawn over the fill: a closed 3-corner line for each triangle
    let outlines = shapes
        .iter()
        .filter(|sh| match sh {
            Shape::Path(p) => {
                p.closed && p.points.len() == 3 && p.fill == egui::Color32::TRANSPARENT
            }
            _ => false,
        })
        .count();
    assert_eq!(outlines, 4);
}

/// The vector page has the same triangles: each as a filled path followed by its hairline outline, the Input tip on
/// the body edge (50.8, 60.96) mm.
#[test]
fn the_pdf_page_has_the_triangles() {
    let s = sheet();
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.pin_direction_symbols, [1, 1, 1]);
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
    let input = [(50.8, 60.96), (49.276, 60.452), (49.276, 61.468)];
    assert!(found(&input, " h f"), "{}", page.content);
    assert!(found(&input, " h S"), "{}", page.content);
    let outer = [(47.498, 55.88), (49.022, 55.372), (49.022, 56.388)];
    assert!(found(&outer, " h f"), "{}", page.content);
}

/// Pin line and texts are black in the reference look, and the texts sit at the measured baseline offsets: name
/// 69.5 mil inside the body edge with its baseline 31 mil below the line, designator 80 mil outside with its baseline
/// 19 mil above; on a top pin both turned (designator 19 mil left of the line, name 31 mil right of it).
#[test]
fn pin_line_is_black_and_the_texts_sit_on_the_measured_baselines() {
    let s = sheet();
    let (shapes, _, _) = painted(&s);
    let navy = egui::Color32::from_rgb(0, 0, 128);
    let lines_navy = shapes.iter().any(|sh| match sh {
        Shape::LineSegment { stroke, .. } => stroke.color == navy,
        Shape::Path(p) => p.stroke.color == egui::epaint::ColorMode::Solid(navy),
        _ => false,
    });
    assert!(!lines_navy, "no navy pin line in the reference look");
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    // (text, a b c d x y) of every text line
    let texts: Vec<(String, Vec<f64>)> = page
        .content
        .lines()
        .filter(|l| l.contains(" Tm (") && l.ends_with(") Tj ET"))
        .map(|l| {
            let (head, rest) = l.split_once(" Tm (").unwrap();
            let n: Vec<f64> = head
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            let n = n[n.len() - 6..].to_vec();
            (rest.trim_end_matches(") Tj ET").to_string(), n)
        })
        .collect();
    let find = |t: &str| {
        texts
            .iter()
            .find(|(s, _)| s == t)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| panic!("{t} not in {texts:?}"))
    };
    let mm = |v: f64| v * 0.0254;
    let close = |a: f64, b: f64| (a - b).abs() < 0.02;
    // left pin P0 (body edge x 2000, line y 2400): name starts 69.5 inside, baseline 31 below
    let n = find("P0");
    assert!(close(n[4], mm(2069.5)) && close(n[5], mm(2369.0)), "{n:?}");
    // its designator "1" ends 80 mil outside (right-aligned), baseline 19 above
    let d = find("1");
    assert!(close(d[5], mm(2419.0)), "{d:?}");
    assert!(d[4] < mm(1920.0) && d[4] > mm(1850.0), "{d:?}");
    // top pin (line x 3000, body edge y 3000): turned texts
    let d = find("9");
    assert!(close(d[0], 0.0) && d[1] > 0.0, "turned 90° {d:?}");
    assert!(close(d[4], mm(2981.0)) && close(d[5], mm(3080.0)), "{d:?}");
    let n = find("TOP");
    assert!(close(n[4], mm(3031.0)), "{n:?}");
    assert!(n[5] < mm(2930.5) && n[5] > mm(2700.0), "{n:?}");
}

/// The IEEE symbols (`tr_render::pin_ieee`) on left pins, on screen and on the PDF page: an Input pin with the dot on
/// the outer edge has its arrow behind the dot, one with an outer symbol has no arrow, and the name of a pin with the
/// Schmitt trigger inside starts behind it, 230 mil from the body edge.
#[test]
fn ieee_symbols_are_drawn_on_the_screen_and_on_the_pdf_page() {
    let mut s = sheet();
    let set = |s: &mut Sheet, id: u32, key: &str, v: &str| {
        let pin = s.objects.iter_mut().find(|o| o.id == SchId(id)).unwrap();
        pin.props.set(key, v);
    };
    set(&mut s, 2, "Symbol_OuterEdge", "1"); // P0, Input, y 2400
    set(&mut s, 3, "Symbol_Outer", "33"); // P1, I/O, y 2200
    set(&mut s, 6, "Symbol_Inner", "13"); // P4, Passive, y 1600
    set(&mut s, 6, "SymBol_LineWidth", "2");
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.pin_ieee_symbols, 3);
    // the wide outline of the trigger only; the hairline is one pixel
    let widths = |corners: usize| -> Vec<f32> {
        let of = |sh: &Shape| match sh {
            Shape::Path(p) if p.closed && p.points.len() == corners && !p.stroke.is_empty() => {
                Some(p.stroke.width)
            }
            _ => None,
        };
        shapes.iter().filter_map(of).collect()
    };
    assert!(
        (widths(6)[0] - v.len(mil(30.0))).abs() < 0.01,
        "{:?}",
        widths(6)
    );
    assert_eq!(widths(3), [1.0; 3]);
    assert_eq!(stats.pin_direction_symbols, [1, 0, 1]);
    let tris = filled_triangles(&shapes, &v);
    let arrow = [(1940, 2400), (1880, 2380), (1880, 2420)];
    let flow = [(1940, 2200), (2000, 2180), (2000, 2220)];
    assert_eq!(tris.len(), 3, "{tris:?}"); // with the arrow of the Output pin
    assert!(has(&tris, arrow) && has(&tris, flow), "{tris:?}");

    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.pin_ieee_symbols, 3);
    let numbers = |l: &str| -> Vec<f64> {
        let n = l.split_whitespace().filter_map(|t| t.parse().ok());
        n.collect()
    };
    let mm = |v: f64| v * 0.0254;
    // the dot: a filled path all around (1970, 2400), 30 mil from it
    let dot = page.content.lines().any(|l| {
        let n = numbers(l);
        l.ends_with(" h f")
            && n.len() > 16
            && n.chunks(2).all(|p| {
                let r = (p[0] - mm(1970.0)).hypot(p[1] - mm(2400.0));
                (r - mm(30.0)).abs() < 0.03
            })
    });
    assert!(dot, "{}", page.content);
    // the Schmitt trigger: an outline of six corners, the innermost 180 mil in the body
    let schmitt = page.content.lines().any(|l| {
        let n = numbers(l);
        l.ends_with(" h S")
            && n.len() == 12
            && (n[0] - mm(2180.0)).abs() < 0.01
            && (n[1] - mm(1640.0)).abs() < 0.01
    });
    assert!(schmitt, "{}", page.content);
    let name = page.content.lines().find(|l| l.contains("(P4) Tj"));
    let head = name.unwrap().split(" Tm (").next().unwrap();
    let n = numbers(head);
    assert!((n[n.len() - 2] - mm(2230.0)).abs() < 0.02, "{n:?}");
}
