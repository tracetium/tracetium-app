//! QUEUE Q-483: a coloured net on the sheet – its lines, label and port frame have a colour that can be read on light and
//! on dark paper, with a pale band under the lines; without net colours and in an output nothing changes.
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};
use std::rc::Rc;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::net_colours::{contrast, with_sheet, SheetColours};
use tr_render::sheet::{paper_colour, sheet_shapes};
use tr_render::view::View;

const DOCUMENT: Color32 = Color32::from_rgb(0, 0, 128);

/// A wire, a bus, a bus entry, a junction, a net label and a port, all in the usual dark blue.
fn sheet(paper: u32) -> Sheet {
    let at = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    let kinds = [
        SchKind::Wire,
        SchKind::Bus,
        SchKind::BusEntry,
        SchKind::Junction,
        SchKind::NetLabel,
        SchKind::Port,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let y = 1000.0 + 800.0 * i as f64;
        let mut o = SchObject::new(SchId(i as u32 + 1), kind);
        o.location = at(1000.0, y);
        o.color = 0x80_0000;
        o.area_color = 0xff_ffff;
        o.points = vec![at(1000.0, y), at(3000.0, y)];
        o.corner = Some(at(1100.0, y + 100.0));
        o.text = "SIG".into();
        o.name = "SIG".into();
        o.radius = mil(600.0);
        o.radius2 = mil(100.0);
        o.font_id = 1;
        objects.push(o);
    }
    Sheet {
        file_name: "Nets.SchDoc".into(),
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
        area_color: paper,
        border: false,
        objects,
        additional: Vec::new(),
        header: Default::default(),
        raw_header: None,
    }
}

fn shapes(sheet: &Sheet, colours: Option<Rc<SheetColours>>) -> Vec<Shape> {
    let ctx = Context::default();
    let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0));
    let mut out = Vec::new();
    for _ in 0..2 {
        let mut full = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            },
            |ui| {
                let p = ui.ctx().layer_painter(LayerId::background());
                let all = WRect::new(Point::new(0, 0), Point::new(sheet.width, sheet.height));
                let mut view = View::new(area);
                view.fit(all, 0.0);
                let paper = paper_colour(sheet);
                out = with_sheet(colours.clone(), paper, || sheet_shapes(&p, &view, sheet).0);
            },
        );
        full.textures_delta.clear();
    }
    out
}

fn lines(shapes: &[Shape]) -> Vec<(Color32, f32)> {
    let mut v = Vec::new();
    for s in shapes {
        match s {
            Shape::LineSegment { stroke, .. } => v.push((stroke.color, stroke.width)),
            Shape::Path(p) => {
                if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                    if p.stroke.width > 0.0 {
                        v.push((c, p.stroke.width));
                    }
                }
            }
            _ => {}
        }
    }
    v
}

fn fill_colours(shapes: &[Shape]) -> Vec<Color32> {
    let mut v = Vec::new();
    for s in shapes {
        if let Shape::Circle(c) = s {
            v.push(c.fill);
        }
        if let Shape::Text(t) = s {
            let own = t.galley.job.sections.iter().map(|s| s.format.color);
            v.extend(t.override_text_color.into_iter().chain(own));
        }
    }
    v
}

#[test]
fn a_coloured_net_is_readable_on_light_and_dark_paper() {
    for paper in [0xf8_fcff_u32, 0x1f_1c1b] {
        for colour in [
            Color32::from_rgb(255, 220, 0),
            Color32::from_rgb(0, 0, 255),
            Color32::from_rgb(255, 0, 0),
        ] {
            let s = sheet(paper);
            let map: SheetColours = (1..=6).map(|i| (SchId(i), colour)).collect();
            let got = shapes(&s, Some(Rc::new(map)));
            let plain = shapes(&s, None);
            let paper = paper_colour(&s);
            assert!(lines(&plain).iter().any(|l| l.0 == DOCUMENT));
            assert!(
                !lines(&got).iter().any(|l| l.0 == DOCUMENT),
                "nothing of the net keeps the document's colour"
            );
            assert!(!fill_colours(&got).contains(&DOCUMENT));
            // the three bands lie before everything else and are wider than their lines
            let bands: Vec<_> = lines(&got).into_iter().filter(|l| l.1 >= 5.0).collect();
            assert_eq!(bands.len(), 3, "wire, bus and bus entry: {bands:?}");
            let first = got.iter().position(|x| {
                lines(std::slice::from_ref(x))
                    .iter()
                    .any(|l| l.0 == bands[0].0)
            });
            let line = lines(&got).into_iter().filter(|l| {
                l.1 < 5.0 && l.0 != bands[0].0 && !lines(&plain).iter().any(|p| p.0 == l.0)
            });
            let line: Vec<_> = line.collect();
            assert!(line.len() >= 4, "wire, bus, entry and port frame: {line:?}");
            for (c, _) in &line {
                assert!(contrast(*c, paper) >= 3.0, "{c:?} on {paper:?}");
                assert!(
                    contrast(*c, bands[0].0) >= 1.5,
                    "the line is seen on its band: {c:?} on {:?}",
                    bands[0].0
                );
            }
            let own = got.iter().position(|x| {
                lines(std::slice::from_ref(x))
                    .iter()
                    .any(|l| l.0 == line[0].0)
            });
            assert!(first < own, "the band is below the line");
        }
    }
}

/// Smart PDF and print draw the sheet without the thread's net colours: the caller hands none over.
#[test]
fn without_colours_nothing_changes() {
    let s = sheet(0);
    let none = shapes(&s, Some(Rc::new(SheetColours::new())));
    assert_eq!(lines(&none), lines(&shapes(&s, None)));
    assert_eq!(fill_colours(&none), fill_colours(&shapes(&s, None)));
}
