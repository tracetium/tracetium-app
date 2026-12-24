//! QUEUE Q-228: a directive (Parameter Set, record 43) is drawn as measured in the reference – Large (stem + circle +
//! "i" + label that never turns), Tiny (small hairline circle, no text) and the differential-pair directive (two
//! zig-zags with a pale shadow) – on screen and in the vector output (`tr_render::directive`). Layout of the reference
//! scratch sheet: Large at Orientation 0..3 on y 6000, Tiny on y 4500, the pairs at y 3000. Synthetic objects only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

fn sheet() -> Sheet {
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    let mut id = 1;
    let mut add =
        |objects: &mut Vec<SchObject>, x: f64, y: f64, style: i32, orient: u8, name: &str| {
            let mut o = SchObject::new(SchId(id), SchKind::ParameterSet);
            id += 1;
            o.location = Point::new(mil(x), mil(y));
            o.style = style;
            o.orientation = orient;
            o.color = 255;
            o.name = name.into();
            objects.push(o);
            SchId(id - 1)
        };
    for k in 0..4u8 {
        add(
            &mut objects,
            1500.0 + 2000.0 * k as f64,
            6000.0,
            0,
            k,
            &format!("PS_L{}", 90 * k as u32),
        );
        add(
            &mut objects,
            1500.0 + 2000.0 * k as f64,
            4500.0,
            1,
            k,
            &format!("PS_T{}", 90 * k as u32),
        );
    }
    for (x, style) in [(2000.0, 0), (5000.0, 1)] {
        let set = add(&mut objects, x, 3000.0, style, 0, "DP");
        let mut c = SchObject::new(SchId(objects.len() as u32), SchKind::Parameter);
        c.owner = Some(set);
        c.location = Point::new(mil(x), mil(3000.0));
        c.name = "DifferentialPair".into();
        c.text = "True".into();
        c.hidden = true;
        objects.push(c);
    }
    Sheet {
        file_name: "Directives.SchDoc".into(),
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
        let mut v = View::new(Rect::from_min_size(Pos2::ZERO, egui::vec2(2300.0, 1520.0)));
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

/// A drawn path: corners (sheet mils), closed, colour.
type Drawn = (Vec<(i64, i64)>, bool, egui::Color32);

fn paths(shapes: &[Shape], v: &View) -> Vec<Drawn> {
    shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Path(p) => Some((
                p.points.iter().map(|q| mils(v, *q)).collect(),
                p.closed,
                match &p.stroke.color {
                    egui::epaint::ColorMode::Solid(c) => *c,
                    _ => egui::Color32::TRANSPARENT,
                },
            )),
            _ => None,
        })
        .collect()
}

fn near(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 - b.0).abs() <= 3 && (a.1 - b.1).abs() <= 3
}

/// A closed path whose corners all lie on the circle (centre, radius) ± 3 mil.
fn has_circle(p: &[Drawn], c: (i64, i64), r: f64) -> bool {
    p.iter().any(|(pts, closed, _)| {
        *closed
            && pts.len() > 16
            && pts.iter().all(|q| {
                let d = (((q.0 - c.0).pow(2) + (q.1 - c.1).pow(2)) as f64).sqrt();
                (d - r).abs() <= 3.0
            })
    })
}

fn has_line(p: &[Drawn], want: &[(i64, i64)], col: egui::Color32) -> bool {
    p.iter().any(|(pts, closed, c)| {
        !*closed
            && *c == col
            && pts.len() == want.len()
            && pts.iter().zip(want).all(|(a, b)| near(*a, *b))
    })
}

#[test]
fn each_look_draws_its_measured_glyph() {
    let s = sheet();
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.directive_styles, [4, 4, 2], "{stats:?}");
    let p = paths(&shapes, &v);
    let red = egui::Color32::from_rgb(255, 0, 0);
    let pale = egui::Color32::from_rgb(0xD0, 0xA1, 0x9E);
    // Large: stem 60 + circle Ø120 turned by the orientation
    assert!(has_line(&p, &[(1500, 6000), (1560, 6000)], red));
    assert!(has_circle(&p, (1620, 6000), 60.0));
    assert!(has_line(&p, &[(3500, 6000), (3500, 6060)], red));
    assert!(has_circle(&p, (3500, 6120), 60.0));
    assert!(has_circle(&p, (5380, 6000), 60.0));
    assert!(has_circle(&p, (7500, 5880), 60.0));
    // Tiny: stem 20 + circle Ø40
    assert!(has_line(&p, &[(1500, 4500), (1520, 4500)], red));
    assert!(has_circle(&p, (1540, 4500), 20.0));
    assert!(has_circle(&p, (7500, 4460), 20.0));
    // differential pair: red P / N zig-zags, the leader, the pale shadow copy (+10, -10) drawn first
    let pz = [
        (2050, 3075),
        (2090, 3075),
        (2110, 3095),
        (2150, 3095),
        (2170, 3075),
        (2210, 3075),
    ];
    assert!(has_line(&p, &pz, red));
    assert!(has_line(
        &p,
        &[
            (2050, 3050),
            (2090, 3050),
            (2110, 3030),
            (2150, 3030),
            (2170, 3050),
            (2210, 3050)
        ],
        red
    ));
    assert!(has_line(&p, &[(2000, 3000), (2050, 3050)], red));
    let shadow: Vec<(i64, i64)> = pz.iter().map(|(x, y)| (x + 10, y - 10)).collect();
    assert!(has_line(&p, &shadow, pale));
    assert!(has_line(&p, &[(2000, 3000), (2060, 3040)], pale));
    let first = |want: &[(i64, i64)], col| {
        p.iter().position(|(pts, _, c)| {
            *c == col && pts.len() == want.len() && pts.iter().zip(want).all(|(a, b)| near(*a, *b))
        })
    };
    assert!(first(&shadow, pale) < first(&pz, red), "shadow first");
    // the Style of a pair is ignored: the Tiny one at x 5000 draws the same zig-zag, no circle
    assert!(has_line(
        &p,
        &[
            (5050, 3075),
            (5090, 3075),
            (5110, 3095),
            (5150, 3095),
            (5170, 3075),
            (5210, 3075)
        ],
        red
    ));
    assert!(!has_circle(&p, (5040, 3000), 20.0));
}

#[test]
fn only_large_sets_draw_the_i_and_the_label() {
    let s = sheet();
    let (shapes, _, v) = painted(&s);
    let texts: Vec<(String, egui::Rect, f32)> = shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.visual_bounding_rect(),
                t.angle,
            )),
            _ => None,
        })
        .collect();
    let labels: Vec<&str> = texts
        .iter()
        .map(|t| t.0.as_str())
        .filter(|t| t.starts_with("PS_") || *t == "i")
        .collect();
    assert_eq!(
        labels.iter().filter(|t| **t == "i").count(),
        4,
        "{labels:?}"
    );
    for k in 0..4 {
        assert!(
            labels.contains(&format!("PS_L{}", 90 * k).as_str()),
            "{labels:?}"
        );
        assert!(
            !labels.contains(&format!("PS_T{}", 90 * k).as_str()),
            "{labels:?}"
        );
    }
    assert!(!texts.iter().any(|t| t.0 == "DP" || t.0 == "True"));
    // the label never turns; 0°: starts after the circle (x ≥ 1680), 180°: ends before it (x ≤ 5320),
    // 90°: above the circle top (6180), 270°: below its bottom (5820), both centred on the location x
    let world = |name: &str| {
        let r = texts.iter().find(|t| t.0 == name).unwrap();
        assert_eq!(r.2, 0.0, "{name} turned");
        let a = mils(&v, r.1.left_bottom());
        let b = mils(&v, r.1.right_top());
        (a, b)
    };
    let (a, b) = world("PS_L0");
    assert!(
        a.0 >= 1680 && a.0 <= 1720 && a.1 < 6000 && b.1 > 6000,
        "{a:?} {b:?}"
    );
    let (a, b) = world("PS_L180");
    assert!(
        b.0 <= 5320 && b.0 >= 5280 && a.1 < 6000 && b.1 > 6000,
        "{a:?} {b:?}"
    );
    let (a, b) = world("PS_L90");
    assert!(
        a.1 >= 6180 && ((a.0 + b.0) / 2 - 3500).abs() <= 10,
        "{a:?} {b:?}"
    );
    let (a, b) = world("PS_L270");
    assert!(
        b.1 <= 5820 && ((a.0 + b.0) / 2 - 7500).abs() <= 10,
        "{a:?} {b:?}"
    );
}

#[test]
fn a_click_on_the_circle_or_the_label_picks_the_set() {
    let s = sheet();
    let large = s.get(SchId(1)).unwrap();
    let hit = tr_render::pick::extent_box(&s, large).expect("box");
    assert!(hit.contains(Point::new(mil(1650.0), mil(6040.0))));
    assert!(hit.contains(Point::new(mil(1800.0), mil(6000.0))), "label");
    assert!(!hit.contains(Point::new(mil(1450.0), mil(6000.0))));
}

/// The vector page has the same glyphs: the Large circle of PS_L0 as a closed outline around (41.148, 152.4) mm with
/// radius 1.524 mm, its stem, and the label text.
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
    assert_eq!(page.stats.directive_styles, [4, 4, 2]);
    let nums = |l: &str| -> Vec<f64> {
        l.split_whitespace()
            .filter_map(|t| t.parse::<f64>().ok())
            .collect()
    };
    let circle = page.content.lines().any(|l| {
        let n = nums(l);
        l.ends_with(" h S")
            && n.len() > 32
            && n.chunks(2)
                .all(|q| q.len() == 2 && ((q[0] - 41.148).hypot(q[1] - 152.4) - 1.524).abs() < 0.02)
    });
    assert!(circle, "{}", page.content);
    let stem = page.content.lines().any(|l| {
        let n = nums(l);
        l.ends_with(" l S")
            && n.len() == 4
            && (n[0] - 38.1).abs() < 0.01
            && (n[1] - 152.4).abs() < 0.01
            && (n[2] - 39.624).abs() < 0.01
            && (n[3] - 152.4).abs() < 0.01
    });
    assert!(stem, "{}", page.content);
}

/// [`tr_render::directive::REACH_MIL`] covers the strokes with half their pen and the start of the label.
#[test]
fn no_look_reaches_farther_than_the_culling_box() {
    let mut s = sheet();
    let sets: Vec<usize> = (0..s.objects.len())
        .filter(|i| s.objects[*i].kind == SchKind::ParameterSet)
        .collect();
    let mut farthest = 0;
    for orientation in 0..4 {
        for &i in &sets {
            s.objects[i].orientation = orientation;
            let at = s.objects[i].location;
            let l = tr_render::directive::look(&s, &s.objects[i]);
            let points = l.strokes.iter().flat_map(|k| k.pts.iter().copied());
            for p in points.chain(l.label.map(|x| x.0)) {
                farthest = farthest.max((p.x - at.x).abs()).max((p.y - at.y).abs());
            }
        }
    }
    let reach = mil(tr_render::directive::REACH_MIL);
    assert!(farthest + mil(5.0) <= reach, "{farthest}");
    assert!(farthest > mil(200.0), "the sheet holds the widest look");
}
