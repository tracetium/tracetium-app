//! QUEUE Q-400 step 2: an Off Sheet Connector draws its own symbol (a stem and two chevrons) and its name in the
//! sheet's system font, on the canvas and on the Smart PDF page, and is hit on what it draws. Every expected number is
//! a point measured in the reference tool's output, written out here and not taken from the code under test.
//! Synthetic sheet.
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, to_mil, Point, Rect as WRect};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

/// The hot spot of the connector in sheet mil.
const HOT: (f64, f64) = (2000.0, 1500.0);

type Line = [(i32, i32); 2];

/// Measured, orientation 0, mil from the hot spot: stem, then the two arms of each chevron.
const LEFT: [Line; 5] = [
    [(0, 0), (20, 0)],
    [(20, 0), (70, 50)],
    [(20, 0), (70, -50)],
    [(70, 0), (120, 50)],
    [(70, 0), (120, -50)],
];
const RIGHT: [Line; 5] = [
    [(0, 0), (70, 0)],
    [(70, 0), (20, 50)],
    [(70, 0), (20, -50)],
    [(120, 0), (70, 50)],
    [(120, 0), (70, -50)],
];

fn connector(style: i32, orientation: u8) -> SchObject {
    let mut o = SchObject::new(SchId(1), SchKind::PowerPort);
    o.location = Point::new(mil(HOT.0), mil(HOT.1));
    o.text = "OS1".into();
    o.font_id = 2; // the 20 pt font: ignored
    o.style = style;
    o.orientation = orientation;
    o.color = 255;
    o.props.set("IsCrossSheetConnector", "T");
    o
}

fn font(size: u16) -> SchFont {
    SchFont {
        name: "Times New Roman".into(),
        size,
        bold: false,
        italic: false,
        underline: false,
        rotation: 0,
    }
}

fn sheet(o: SchObject) -> Sheet {
    Sheet {
        file_name: "O.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: vec![font(10), font(20)],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), o],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// What the painter drew, in mil from the hot spot.
#[derive(Debug, Default)]
struct Drawn {
    lines: Vec<Line>,
    pens: Vec<f64>,
    colours: Vec<Color32>,
    /// (text, left end, right end, baseline, row height) of each text.
    texts: Vec<(String, f64, f64, f64, f64)>,
    /// The bars over negated characters.
    bars: Vec<Line>,
    connectors: usize,
    power_symbols: usize,
}

fn drawn(s: &Sheet) -> Drawn {
    let ctx = Context::default();
    let mut out = Drawn::default();
    for _ in 0..3 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            // from the second frame on the name is drawn in the sheet's own font
            tr_render::sheet_fonts::install_pending(ui.ctx());
            let painter = ui.ctx().layer_painter(LayerId::background());
            let screen = Rect::from_min_max(Pos2::ZERO, Pos2::new(4000.0, 3000.0));
            let mut v = View::new(screen);
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
                0.0,
            );
            let rel = |p: Pos2| {
                let w = v.to_world(p);
                (to_mil(w.x) - HOT.0, to_mil(w.y) - HOT.1)
            };
            let whole = |p: Pos2| {
                let (x, y) = rel(p);
                (x.round() as i32, y.round() as i32)
            };
            let (shapes, stats) = sheet_shapes(&painter, &v, s);
            let mut d = Drawn {
                connectors: stats.off_sheet_connectors,
                power_symbols: stats.power_styles.iter().sum(),
                ..Drawn::default()
            };
            for sh in &shapes {
                match sh {
                    Shape::Path(p) => {
                        assert!(!p.closed && p.points.len() == 2, "a plain line: {p:?}");
                        d.lines.push([whole(p.points[0]), whole(p.points[1])]);
                        d.pens
                            .push(f64::from(p.stroke.width) / f64::from(v.len(mil(1.0))));
                        let egui::epaint::ColorMode::Solid(c) = p.stroke.color else {
                            panic!("one colour: {p:?}");
                        };
                        d.colours.push(c);
                    }
                    Shape::LineSegment { points, .. } => {
                        d.bars.push([whole(points[0]), whole(points[1])]);
                    }
                    Shape::Text(t) => {
                        assert_eq!(t.angle, 0.0, "the name is always horizontal");
                        let row = &t.galley.rows[0];
                        let g = row.row.glyphs[0].pos;
                        let base = rel(t.pos + egui::vec2(row.pos.x + g.x, row.pos.y + g.y));
                        let end = rel(t.pos + egui::vec2(t.galley.size().x, 0.0));
                        let top = rel(t.pos).1;
                        let bottom = rel(t.pos + egui::vec2(0.0, t.galley.size().y)).1;
                        let text = t.galley.text().to_string();
                        d.texts.push((text, base.0, end.0, base.1, top - bottom));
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

/// A measured point turned by `orientation` × 90° counter-clockwise, written out for the four cases.
fn turned((x, y): (i32, i32), orientation: u8) -> (i32, i32) {
    [(x, y), (-y, x), (-x, -y), (y, -x)][orientation as usize]
}

fn sorted(lines: impl IntoIterator<Item = Line>) -> Vec<Line> {
    let mut v: Vec<Line> = lines.into_iter().collect();
    for l in &mut v {
        l.sort_unstable();
    }
    v.sort_unstable();
    v
}

#[test]
fn both_styles_draw_the_measured_lines_in_every_orientation() {
    // 2 and 7 stored: the reference draws Left
    for (style, want) in [(0, LEFT), (1, RIGHT), (2, LEFT), (7, LEFT)] {
        for turn in 0..4 {
            let d = drawn(&sheet(connector(style, turn)));
            let want = want.map(|l| l.map(|p| turned(p, turn)));
            assert_eq!(sorted(d.lines), sorted(want), "style {style}, turn {turn}");
            assert!(
                d.pens.iter().all(|p| (9.0..=10.1).contains(p)),
                "{:?}",
                d.pens
            );
            assert!(d.colours.iter().all(|c| *c == Color32::from_rgb(255, 0, 0)));
            assert_eq!((d.connectors, d.power_symbols), (1, 0));
        }
    }
}

#[test]
fn the_name_stands_on_the_measured_points() {
    for style in [0, 1] {
        for (turn, want_x, want_y) in [
            (0, 140.0, -30.0),
            (1, 0.0, 140.0),
            (2, -140.0, -30.0),
            (3, 0.0, -199.0),
        ] {
            let d = drawn(&sheet(connector(style, turn)));
            let [(text, left, right, base, _)] = &d.texts[..] else {
                panic!("one name: {:?}", d.texts);
            };
            assert_eq!(text, "OS1");
            let x = match turn {
                0 => *left,
                2 => *right,
                _ => (left + right) / 2.0,
            };
            assert!(
                (x - want_x).abs() < 3.0,
                "turn {turn}: x {x}, measured {want_x}"
            );
            assert!(
                (base - want_y).abs() < 3.0,
                "turn {turn}: baseline {base}, measured {want_y}"
            );
        }
    }
}

#[test]
fn negated_characters_get_a_bar_instead_of_their_marks() {
    // measured: `A\\B\\C` shows ABC with a bar over A and B
    let mut o = connector(0, 0);
    o.text = "A\\B\\C".into();
    let sh = sheet(o);
    let d = drawn(&sh);
    let (text, left, right, base, _) = &d.texts[0];
    assert_eq!(text, "ABC");
    let [[(x0, y0), (x1, y1)]] = d.bars[..] else {
        panic!("one bar: {:?}", d.bars);
    };
    assert_eq!(y0, y1);
    // the ascent of Times New Roman 10, as measured for net labels: 80.1 mil above the baseline
    assert!((f64::from(y0) - base - 80.1).abs() < 3.0, "{d:?}");
    assert!((f64::from(x0) - left).abs() < 2.0, "{d:?}");
    // A, B and C are 722, 667 and 667 thousandths of an em wide
    let two_thirds = left + (right - left) * 1389.0 / 2056.0;
    assert!((f64::from(x1) - two_thirds).abs() < 4.0, "{d:?}");
    let r = tr_render::pick::extent_box(&sh, &sh.objects[1]).unwrap();
    assert!(to_mil(r.max.y) - HOT.1 >= f64::from(y0) + 4.0, "{r:?}"); // y0 is rounded
    assert!(drawn(&sheet(connector(0, 0))).bars.is_empty());
}

#[test]
fn the_name_uses_the_system_font_of_the_sheet() {
    let height = |s: &Sheet| drawn(s).texts[0].4;
    let ten = height(&sheet(connector(0, 0)));
    let mut own_font_one = connector(0, 0);
    own_font_one.font_id = 1;
    assert_eq!(height(&sheet(own_font_one)), ten, "FontID is ignored");
    // the sheet names its second font as the system font
    let mut s = sheet(connector(0, 0));
    s.objects[0].props.set("SystemFont", "2");
    assert!(
        (height(&s) / ten - 2.0).abs() < 0.05,
        "{} vs {ten}",
        height(&s)
    );
    // a key that names no font
    for bad in ["0", "9", "-1", "x"] {
        s.objects[0].props.set("SystemFont", bad);
        assert_eq!(height(&s), ten, "SystemFont={bad}");
    }
}

#[test]
fn a_real_power_port_keeps_its_symbol() {
    let mut o = connector(2, 1);
    o.props.remove("IsCrossSheetConnector");
    let d = drawn(&sheet(o));
    assert_eq!((d.connectors, d.power_symbols), (0, 1));
    assert_eq!(
        sorted(d.lines),
        sorted([[(0, 0), (0, 100)], [(-50, 100), (50, 100)]])
    );
}

#[test]
fn the_hit_box_covers_the_lines_and_the_name() {
    for turn in 0..4 {
        let sh = sheet(connector(0, turn));
        let r = tr_render::pick::extent_box(&sh, &sh.objects[1]).unwrap();
        let (x0, y0) = (to_mil(r.min.x) - HOT.0, to_mil(r.min.y) - HOT.1);
        let (x1, y1) = (to_mil(r.max.x) - HOT.0, to_mil(r.max.y) - HOT.1);
        for p in LEFT.iter().flatten().map(|p| turned(*p, turn)) {
            let (x, y) = (f64::from(p.0), f64::from(p.1));
            assert!(
                x0 <= x && x <= x1 && y0 <= y && y <= y1,
                "turn {turn}: {p:?} outside {r:?}"
            );
        }
        let d = drawn(&sh);
        let (_, left, right, base, _) = &d.texts[0];
        assert!(
            x0 <= left + 2.0 && *right <= x1 + 2.0 && y0 <= *base && base + 50.0 <= y1,
            "turn {turn}: {r:?} {d:?}"
        );
    }
    // no name: the lines alone
    let mut o = connector(0, 0);
    o.text.clear();
    let sh = sheet(o);
    let r = tr_render::pick::extent_box(&sh, &sh.objects[1]).unwrap();
    assert_eq!(
        (to_mil(r.max.x) - HOT.0, to_mil(r.max.y) - HOT.1),
        (120.0, 50.0)
    );
}

#[test]
fn a_location_at_the_end_of_the_range_is_no_panic() {
    for at in [i64::MAX, i64::MIN] {
        let mut o = connector(1, 0);
        o.location = Point::new(at, at);
        let sh = sheet(o);
        assert!(tr_render::off_sheet::name_place(&sh, &sh.objects[1]).is_some());
        tr_render::off_sheet::extent(&sh, &sh.objects[1]);
    }
}

#[test]
fn the_smart_pdf_page_draws_the_five_lines_and_the_name() {
    let page = |o: SchObject| {
        let ctx = Context::default();
        let mut content = String::new();
        for _ in 0..3 {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                let painter = ui.ctx().layer_painter(LayerId::background());
                content = tr_render::sheet_pdf::sheet_page(&painter, &sheet(o.clone())).content;
            });
            full.textures_delta.clear();
        }
        content
    };
    let strokes = |c: &str| {
        c.lines()
            .filter(|l| l.trim() == "S" || l.trim_end().ends_with(" S"))
            .count()
    };
    let mut empty = connector(1, 0);
    empty.hidden = true;
    empty.deleted = true;
    let with = page(connector(1, 0));
    assert_eq!(strokes(&with), strokes(&page(empty)) + 5);
}
