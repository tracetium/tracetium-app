//! QUEUE Q-228 phase 3: a sheet entry is drawn as measured in the reference – body inside its sheet symbol from the
//! edge, shape by I/O type and arrow kind, harness type in its own colours, name 50 mil after the body
//! (`tr_render::sheet_entry`), on screen and in the vector output. Synthetic objects only.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::view::View;

fn entry(id: u32, side: i32, dist: f64, io: u8, kind: Option<&str>, name: &str) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::SheetEntry);
    o.owner = Some(SchId(1));
    o.style = side;
    o.radius = mil(dist);
    o.name = name.into();
    o.color = 128;
    o.area_color = 8454143;
    o.props.set("TextColor", "128");
    o.props.set("TextFontID", "1");
    if io != 0 {
        o.props.set("IOType", io.to_string());
    }
    o.props
        .set("ArrowKind", kind.unwrap_or("Block & Triangle").to_string());
    o
}

/// The sample's sheet symbol (top-left (1000, 5000) mil, 2000 × 1000) with IN_POS (left, output, 800 mil down),
/// LIN_TX (right, input, Arrow, 200 mil down), a harness-type input on the left, a Triangle input on the top and an
/// unspecified entry on the bottom.
fn sheet() -> Sheet {
    let mut sym = SchObject::new(SchId(1), SchKind::SheetSymbol);
    sym.location = Point::new(mil(1000.0), mil(5000.0));
    sym.corner = Some(Point::new(mil(3000.0), mil(4000.0)));
    sym.solid = true;
    sym.color = 128;
    sym.area_color = 8454016;
    let mut harn = entry(4, 0, 500.0, 2, None, "HARN");
    harn.props.set("HarnessType", "HT1");
    Sheet {
        file_name: "Entries.SchDoc".into(),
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
            sym,
            entry(2, 0, 800.0, 1, None, "IN_POS"),
            entry(3, 1, 200.0, 2, Some("Arrow"), "LIN_TX"),
            harn,
            entry(5, 2, 1000.0, 2, Some("Triangle"), "TOP_T"),
            entry(6, 3, 1500.0, 0, None, "BOT_U"),
        ],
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

/// Corner sets (sheet mils) of the filled convex paths and of the closed outlines.
fn paths(shapes: &[Shape], v: &View, filled: bool) -> Vec<Vec<(i64, i64)>> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) if p.closed && (p.fill != egui::Color32::TRANSPARENT) == filled => {
                let mut c: Vec<(i64, i64)> = p
                    .points
                    .iter()
                    .map(|q| {
                        let w = v.to_world(*q);
                        (
                            (w.x as f64 / mil(1.0) as f64).round() as i64,
                            (w.y as f64 / mil(1.0) as f64).round() as i64,
                        )
                    })
                    .collect();
                c.sort();
                Some(c)
            }
            _ => None,
        })
        .collect()
}

fn has(set: &[Vec<(i64, i64)>], want: &[(i64, i64)]) -> bool {
    let mut w = want.to_vec();
    w.sort();
    set.iter().any(|p| {
        p.len() == w.len()
            && p.iter()
                .zip(&w)
                .all(|(a, b)| (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1)
    })
}

#[test]
fn entries_take_their_shape_from_io_type_and_arrow_kind() {
    let s = sheet();
    let (shapes, stats, v) = painted(&s);
    assert_eq!(stats.sheet_entries, 5, "{stats:?}");
    // IN_POS 1 (outer), LIN_TX 1 (inner), HARN 2, TOP_T 1, BOT_U 0
    assert_eq!(stats.sheet_entry_tips, 5, "{stats:?}");
    assert_eq!(stats.sheet_entry_kinds, [3, 1, 1, 0], "{stats:?}");
    assert_eq!(stats.harness_entries, 1, "{stats:?}");
    let fills = paths(&shapes, &v, true);
    let lines = paths(&shapes, &v, false);
    // output on the left: the tip on the edge, the body 150 mil inside
    let in_pos = [
        (1000, 4200),
        (1040, 4240),
        (1150, 4240),
        (1150, 4160),
        (1040, 4160),
    ];
    assert!(has(&fills, &in_pos) && has(&lines, &in_pos), "{fills:?}");
    // Arrow input on the right: the head's middle piece ends in the tip 120 mil inside
    assert!(
        has(&fills, &[(2918, 4810), (2880, 4800), (2918, 4790)]),
        "{fills:?}"
    );
    // ... and its shaft runs from the edge
    assert!(
        has(
            &fills,
            &[(3000, 4810), (2918, 4810), (2918, 4790), (3000, 4790)]
        ),
        "{fills:?}"
    );
    // the harness entry: hexagon and its shadow (+5, −10)
    let hex = [
        (1000, 4500),
        (1040, 4540),
        (1110, 4540),
        (1150, 4500),
        (1110, 4460),
        (1040, 4460),
    ];
    assert!(has(&fills, &hex), "{fills:?}");
    let shadow: Vec<(i64, i64)> = hex.iter().map(|(x, y)| (x + 5, y - 10)).collect();
    assert!(has(&fills, &shadow), "{fills:?}");
    // Triangle input on the top edge: base on the edge, tip 40 mil down
    assert!(
        has(&fills, &[(1960, 5000), (2040, 5000), (2000, 4960)]),
        "{fills:?}"
    );
    // unspecified on the bottom: the 80 × 150 rectangle standing on the edge
    assert!(
        has(
            &fills,
            &[(2460, 4000), (2540, 4000), (2540, 4150), (2460, 4150)]
        ),
        "{fills:?}"
    );
}

/// The harness entry is drawn in its own colours, the shadow first; the others in their record colours.
#[test]
fn harness_colours_and_order() {
    let s = sheet();
    let (shapes, _, _) = painted(&s);
    let fills: Vec<egui::Color32> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) if p.closed && p.fill != egui::Color32::TRANSPARENT => Some(p.fill),
            _ => None,
        })
        .collect();
    let shadow = egui::Color32::from_rgb(0xBA, 0xC0, 0xCA);
    let body = egui::Color32::from_rgb(0xD5, 0xE4, 0xFF);
    let a = fills
        .iter()
        .position(|c| *c == shadow)
        .expect("shadow fill");
    let b = fills.iter().position(|c| *c == body).expect("harness fill");
    assert!(a < b);
    // the record's AreaColor 8454143 (BGR) = #FFFF80 for the others
    assert!(fills.contains(&egui::Color32::from_rgb(0xFF, 0xFF, 0x80)));
}

/// Names start 50 mil after the body: 200 mil (Block & Triangle), 170 (Arrow), 130 (Triangle); right side
/// right-aligned; top / bottom turned to read upwards.
#[test]
fn names_sit_after_the_body() {
    let s = sheet();
    let (shapes, _, v) = painted(&s);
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
                turned.push((t.galley.text().to_string(), m(t.pos), size));
            }
        }
    }
    let find = |name: &str| {
        flat.iter()
            .find(|f| f.0 == name)
            .unwrap_or_else(|| panic!("{name} not drawn flat: {flat:?}"))
            .clone()
    };
    let (_, x0, _, y) = find("IN_POS");
    assert!(
        (x0 - 1200.0).abs() < 1.5 && (y - 4200.0).abs() < 1.5,
        "{x0} {y}"
    );
    let (_, _, x1, y) = find("LIN_TX");
    assert!(
        (x1 - 2830.0).abs() < 1.5 && (y - 4800.0).abs() < 1.5,
        "{x1} {y}"
    );
    let (_, x0, _, _) = find("HARN");
    assert!((x0 - 1200.0).abs() < 1.5, "{x0}");
    // TOP_T reads upwards and ends 130 mil below the top edge (its box's top-left = the text start, upper side)
    let per_mil = v.len(mil(1.0)) as f64;
    let (_, (_, py), size) = turned
        .iter()
        .find(|t| t.0 == "TOP_T")
        .unwrap_or_else(|| panic!("TOP_T not turned: {turned:?}"))
        .clone();
    let len = size.x as f64 / per_mil;
    assert!((py + len - 4870.0).abs() < 1.5, "{py} {len}");
    assert!(turned.iter().any(|t| t.0 == "BOT_U"));
}

/// The vector page has the same bodies: IN_POS as one filled 5-corner path, the tip on the edge at (25.4, 106.68) mm.
#[test]
fn the_pdf_page_has_the_entry_bodies() {
    let s = sheet();
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.sheet_entries, 5);
    let want = [
        (25.4, 106.68),
        (26.416, 107.696),
        (29.21, 107.696),
        (29.21, 105.664),
        (26.416, 105.664),
    ];
    let hit = page.content.lines().any(|l| {
        let n: Vec<f64> = l
            .split_whitespace()
            .filter_map(|t| t.parse::<f64>().ok())
            .collect();
        n.len() == 10
            && l.ends_with(" h f")
            && want.iter().all(|w| {
                (0..5).any(|k| (n[2 * k] - w.0).abs() < 0.01 && (n[2 * k + 1] - w.1).abs() < 0.01)
            })
    });
    assert!(hit, "{}", page.content);
}
