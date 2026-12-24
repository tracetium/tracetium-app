//! QUEUE Q-228 phase 2: a sheet port is drawn as measured in the reference – shape from its I/O type and the end a
//! wire touches, name placed by its Alignment (`tr_render::port`), on screen and in the vector output. Synthetic
//! objects only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

fn port(id: u32, x: f64, y: f64, width: f64, io: u8, alignment: u8, name: &str) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::Port);
    o.location = Point::new(mil(x), mil(y));
    o.radius = mil(width);
    o.radius2 = mil(100.0);
    o.justification = alignment;
    o.font_id = 1;
    o.name = name.into();
    o.color = 128;
    if io != 0 {
        o.props.set("IOType", io.to_string());
    }
    o
}

fn wire(id: u32, pts: &[(f64, f64)]) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::Wire);
    o.points = pts
        .iter()
        .map(|(x, y)| Point::new(mil(*x), mil(*y)))
        .collect();
    o
}

/// An input port with a wire on its Location end, an output port with a wire on its far end, an unconnected input,
/// an unspecified port on a bus, a bidirectional one, a vertical output – and an imported single-point port.
fn sheet() -> Sheet {
    let mut vertical = port(6, 9000.0, 1000.0, 1000.0, 1, 1, "UP");
    vertical.style = 4;
    let mut single = port(7, 9000.0, 5000.0, 0.0, 2, 0, "HIER");
    single.props.set("SinglePoint", "T");
    let mut bus = wire(13, &[(6000.0, 3000.0), (6500.0, 3000.0)]);
    bus.kind = SchKind::Bus;
    Sheet {
        file_name: "Ports.SchDoc".into(),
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
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            port(1, 1000.0, 6000.0, 1000.0, 2, 1, "IN_L"),
            port(2, 4000.0, 6000.0, 1000.0, 1, 1, "OUT_R"),
            port(3, 1000.0, 5000.0, 2000.0, 2, 2, "FREE"),
            port(4, 5000.0, 3000.0, 1000.0, 0, 0, "BUS[0..7]"),
            port(5, 1000.0, 3000.0, 1000.0, 3, 1, "BIDI"),
            vertical,
            single,
            wire(11, &[(500.0, 6000.0), (1000.0, 6000.0)]),
            wire(12, &[(5000.0, 6000.0), (5500.0, 6000.0), (5500.0, 6500.0)]),
            bus,
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Shapes at 0.1 px per mil with the whole sheet in view, and the view.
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

/// The filled bodies (convex polygons) in sheet mils, in paint order.
fn bodies(shapes: &[Shape], v: &View) -> Vec<Vec<(i64, i64)>> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) if p.closed && p.fill != egui::Color32::TRANSPARENT => Some(
                p.points
                    .iter()
                    .map(|q| {
                        let w = v.to_world(*q);
                        (
                            (w.x as f64 / mil(1.0) as f64).round() as i64,
                            (w.y as f64 / mil(1.0) as f64).round() as i64,
                        )
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

#[test]
fn ports_take_their_shape_from_io_type_and_wire() {
    let s = sheet();
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.ports, 6, "{stats:?}");
    // IN_L 1 (at the wire), OUT_R 1 (away from the wire), FREE 1, BUS 0, BIDI 2, UP 1
    assert_eq!(stats.port_tips, 6, "{stats:?}");
    let b = bodies(&shapes, &v);
    let has = |want: &[(i64, i64)]| {
        b.iter().any(|p| {
            p.len() == want.len()
                && p.iter()
                    .zip(want)
                    .all(|(a, w)| (a.0 - w.0).abs() <= 1 && (a.1 - w.1).abs() <= 1)
        })
    };
    // input, wire on the Location end: the tip is on that end
    assert!(
        has(&[
            (1050, 6050),
            (2000, 6050),
            (2000, 5950),
            (1050, 5950),
            (1000, 6000)
        ]),
        "{b:?}"
    );
    // output, wire on the far end: the tip is on the Location end
    assert!(
        has(&[
            (4050, 6050),
            (5000, 6050),
            (5000, 5950),
            (4050, 5950),
            (4000, 6000)
        ]),
        "{b:?}"
    );
    // input without a wire: tip on the far end
    assert!(
        has(&[
            (1000, 5050),
            (2950, 5050),
            (3000, 5000),
            (2950, 4950),
            (1000, 4950)
        ]),
        "{b:?}"
    );
    // unspecified on a bus: a plain rectangle
    assert!(
        has(&[(5000, 3050), (6000, 3050), (6000, 2950), (5000, 2950)]),
        "{b:?}"
    );
    // bidirectional: both tips
    assert!(
        has(&[
            (1050, 3050),
            (1950, 3050),
            (2000, 3000),
            (1950, 2950),
            (1050, 2950),
            (1000, 3000)
        ]),
        "{b:?}"
    );
    // vertical output without a wire: tip on the Location (bottom) end
    assert!(
        has(&[
            (8950, 1050),
            (8950, 2000),
            (9050, 2000),
            (9050, 1050),
            (9000, 1000)
        ]),
        "{b:?}"
    );
    // the imported single-point port keeps its plain box (500 mil default width)
    assert!(
        has(&[(9000, 5050), (9500, 5050), (9500, 4950), (9000, 4950)]),
        "{b:?}"
    );
}

/// The name: Alignment 1 starts 98 mil from Location, 2 ends 98 mil before the far end, 0 is centred; always on
/// the body's centre line. A vertical name is turned to read upwards and ends 98 mil below the top end.
#[test]
fn names_follow_the_alignment() {
    let s = sheet();
    let (shapes, _, v) = painted(&s);
    // (text, left x, right x, centre y) in mils of the unrotated texts; (text, pos, angle) of the rotated
    let mut flat = Vec::new();
    let mut turned = Vec::new();
    for sh in &shapes {
        if let Shape::Text(t) = sh {
            let m = |p: Pos2| {
                let w = v.to_world(p);
                (w.x as f64 / mil(1.0) as f64, w.y as f64 / mil(1.0) as f64)
            };
            let size = t.galley.size();
            if t.angle == 0.0 {
                let (x0, y0) = m(t.pos);
                let (x1, y1) = m(t.pos + size);
                flat.push((t.galley.text().to_string(), x0, x1, (y0 + y1) / 2.0));
            } else {
                turned.push((t.galley.text().to_string(), m(t.pos), t.angle, size));
            }
        }
    }
    let find = |name: &str| {
        flat.iter()
            .find(|f| f.0 == name)
            .unwrap_or_else(|| panic!("{name} not drawn flat: {flat:?}"))
            .clone()
    };
    let (_, x0, _, y) = find("IN_L");
    assert!(
        (x0 - 1098.0).abs() < 1.5 && (y - 6000.0).abs() < 1.5,
        "{x0} {y}"
    );
    let (_, _, x1, y) = find("FREE");
    assert!(
        (x1 - 2902.0).abs() < 1.5 && (y - 5000.0).abs() < 1.5,
        "{x1} {y}"
    );
    let (_, x0, x1, y) = find("BUS[0..7]");
    assert!(
        ((x0 + x1) / 2.0 - 5500.0).abs() < 1.5 && (y - 3000.0).abs() < 1.5,
        "{x0} {x1} {y}"
    );
    // UP: rotated a quarter turn counter-clockwise on screen; its box's top-left corner (the text's start, upper
    // side) lies half a row left of the centre line, one text length below the anchor 98 mil under the top end
    let (_, (px, py), angle, size) = turned
        .iter()
        .find(|t| t.0 == "UP")
        .unwrap_or_else(|| panic!("UP not turned: {turned:?}"))
        .clone();
    assert!(
        (angle + std::f32::consts::FRAC_PI_2).abs() < 1e-4,
        "{angle}"
    );
    let per_mil = v.len(mil(1.0)) as f64;
    let (len, row) = (size.x as f64 / per_mil, size.y as f64 / per_mil);
    assert!((px - (9000.0 - row / 2.0)).abs() < 1.5, "{px} {row}");
    assert!((py + len - 1902.0).abs() < 1.5, "{py} {len}");
}

/// The vector page draws the same bodies: the wired input port's outline is on the page as one filled path.
#[test]
fn the_pdf_page_has_the_port_outline() {
    let s = sheet();
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.ports, 6);
    // IN_L in mm (25.4 mm per 1000 mil), y up from the sheet's bottom: 5 corners, tip at (25.4, 152.4)
    let want = [
        (26.67, 153.67),
        (50.8, 153.67),
        (50.8, 151.13),
        (26.67, 151.13),
        (25.4, 152.4),
    ];
    let hit = page.content.lines().any(|l| {
        let n: Vec<f64> = l
            .split_whitespace()
            .filter_map(|t| t.parse::<f64>().ok())
            .collect();
        n.len() == 10
            && want
                .iter()
                .enumerate()
                .all(|(k, w)| (n[2 * k] - w.0).abs() < 0.01 && (n[2 * k + 1] - w.1).abs() < 0.01)
    });
    assert!(hit, "{}", page.content);
}

/// A port of Height 50 is drawn 100 mil high (Q-235) and is picked by that body; an imported single-point port keeps
/// its own plain box and its stored height.
#[test]
fn the_pick_box_has_the_drawn_height() {
    let mut s = sheet();
    for id in [1, 7] {
        s.objects[id].radius2 = mil(50.0);
    }
    let (shapes, _, v) = painted(&s);
    let drawn = bodies(&shapes, &v);
    for (id, half) in [(1, 50.0), (7, 25.0)] {
        let o = &s.objects[id];
        let r = tr_render::pick::extent_box(&s, o).expect("a port has a box");
        assert_eq!(
            (r.min.y, r.max.y),
            (o.location.y - mil(half), o.location.y + mil(half))
        );
        let top = (
            (o.location.y + mil(half)) / mil(1.0),
            o.location.x / mil(1.0),
        );
        let hit = drawn.iter().any(|b| {
            b.iter().any(|p| (p.0 - top.1).abs() <= 51 && p.1 == top.0)
                && b.iter().all(|p| p.1 <= top.0)
        });
        assert!(hit, "port {id}: {drawn:?}");
    }
}
