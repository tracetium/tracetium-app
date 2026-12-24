//! Owner 2026-11-07 (Nightly 5c88e54 drew the schematic dark): the sheet keeps the document's own colours – the
//! sheet area colour, the border and every object's colour from the records; only the area around the paper takes
//! the brand canvas grey. The border shows the reference zones (column numbers 1…n along top / bottom, row letters
//! A…n along left / right). Synthetic sheets, no private data.
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

/// RefEDA colours are BGR integers.
fn bgr(r: u8, g: u8, b: u8) -> u32 {
    (b as u32) << 16 | (g as u32) << 8 | r as u32
}

/// A sheet like the reference tool writes it: record 31 header props in `objects[0]`, size in mil.
fn sheet(w10: i64, h10: i64, header: &[(&str, &str)]) -> Sheet {
    let mut hdr = SchObject::new(SchId(0), SchKind::Sheet);
    for (k, v) in header {
        hdr.props.set(k, v.to_string());
    }
    let mut wire = SchObject::new(SchId(1), SchKind::Wire);
    wire.points = vec![
        Point::new(mil(1000.0), mil(1000.0)),
        Point::new(mil(3000.0), mil(1000.0)),
    ];
    wire.color = bgr(0, 0, 128); // dark blue
    Sheet {
        file_name: "Z.SchDoc".into(),
        width: mil(10.0 * w10 as f64),
        height: mil(10.0 * h10 as f64),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 16317695, // the reference default sheet colour (255, 252, 248)
        border: true,
        objects: vec![hdr, wire],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

struct Drawn {
    fills: Vec<(Rect, Color32)>,
    lines: Vec<Color32>,
    texts: Vec<(String, Pos2, Color32)>,
    screen_sheet: Rect,
    zone_labels: usize,
    /// Straight lines (screen) and unfilled rectangles: zone ticks, title block, frames.
    segments: Vec<[Pos2; 2]>,
    frames: Vec<Rect>,
}

fn draw(sh: &Sheet) -> Drawn {
    let ctx = Context::default();
    let mut d = Drawn {
        fills: vec![],
        lines: vec![],
        texts: vec![],
        screen_sheet: Rect::NOTHING,
        zone_labels: 0,
        segments: vec![],
        frames: vec![],
    };
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut v = View::new(screen);
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(sh.width, sh.height)),
            0.02,
        );
        d.screen_sheet = Rect::from_two_pos(
            v.to_screen(Point::ORIGIN),
            v.to_screen(Point::new(sh.width, sh.height)),
        );
        let (shapes, st) = sheet_shapes(&painter, &v, sh);
        d.zone_labels = st.zone_labels;
        for s in shapes {
            match s {
                Shape::Rect(r) => {
                    d.fills.push((r.rect, r.fill));
                    if r.fill == Color32::TRANSPARENT {
                        d.frames.push(r.rect);
                    }
                }
                Shape::Path(p) => {
                    if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                        d.lines.push(c)
                    }
                }
                Shape::LineSegment { points, stroke } => {
                    d.lines.push(stroke.color);
                    d.segments.push(points);
                }
                Shape::Text(t) => {
                    let c = t.galley.job.sections.first().map(|x| x.format.color);
                    d.texts.push((
                        t.galley.job.text.clone(),
                        t.pos + t.galley.rect.center().to_vec2(),
                        c.unwrap_or(t.fallback_color),
                    ));
                }
                _ => {}
            }
        }
    });
    full.textures_delta.clear();
    d
}

#[test]
fn the_sheet_keeps_the_documents_colours() {
    let sh = sheet(1150, 760, &[("BorderOn", "T")]);
    let d = draw(&sh);
    // the paper: the record's sheet colour, not the dark brand sheet
    let paper = d
        .fills
        .iter()
        .find(|(r, _)| (r.width() - d.screen_sheet.width()).abs() < 1.0)
        .expect("sheet area drawn");
    assert_eq!(paper.1, Color32::from_rgb(255, 252, 248), "sheet colour");
    // around the paper: the brand canvas grey
    assert_eq!(
        d.fills[0].1,
        tr_render::palette::SCH_BG,
        "area around the sheet"
    );
    assert!(d.fills[0].0.width() >= 1600.0);
    // the wire in its record colour (dark blue), the border black
    assert!(
        d.lines.contains(&Color32::from_rgb(128, 0, 0))
            || d.lines.contains(&Color32::from_rgb(0, 0, 128)),
        "wire colour from the record: {:?}",
        d.lines
    );
    assert_ne!(paper.1, tr_render::palette::SCH_SHEET);
}

#[test]
fn a4_border_has_reference_zones_1_to_4_and_a_to_d_on_both_sides() {
    let sh = sheet(1150, 760, &[("BorderOn", "T")]);
    let d = draw(&sh);
    assert_eq!(sh.reference_zones(), Some((4, 4, mil(200.0))));
    assert_eq!(d.zone_labels, 16);
    let r = d.screen_sheet;
    let near = |name: &str, p: Pos2| {
        d.texts
            .iter()
            .any(|(t, q, c)| t == name && q.distance(p) < 6.0 && *c == Color32::BLACK)
    };
    let band = r.height() * 100.0 / 7600.0; // half the 200 mil margin, on screen
    for i in 0..4 {
        let x = r.left() + r.width() * (2 * i + 1) as f32 / 8.0;
        let n = (i + 1).to_string();
        assert!(
            near(&n, Pos2::new(x, r.top() + band)),
            "{n} at the top: {:?}",
            d.texts
        );
        assert!(
            near(&n, Pos2::new(x, r.bottom() - band)),
            "{n} at the bottom"
        );
    }
    for (j, l) in ["A", "B", "C", "D"].iter().enumerate() {
        // A = top row
        let y = r.top() + r.height() * (2 * j + 1) as f32 / 8.0;
        assert!(
            near(l, Pos2::new(r.left() + band, y)),
            "{l} on the left: {:?}",
            d.texts
        );
        assert!(near(l, Pos2::new(r.right() - band, y)), "{l} on the right");
    }
}

#[test]
fn a2_has_eight_columns_custom_sheets_take_their_zone_counts_no_border_no_zones() {
    let a2 = sheet(2230, 1570, &[("BorderOn", "T"), ("SheetStyle", "2")]);
    // measured in RefEDA (Q-030, Item 6k): A2 has a 300 mil margin
    assert_eq!(a2.reference_zones(), Some((8, 4, mil(300.0))));
    assert_eq!(draw(&a2).zone_labels, 24);
    let custom = sheet(
        1500,
        950,
        &[
            ("BorderOn", "T"),
            ("UseCustomSheet", "T"),
            ("CustomXZones", "6"),
            ("CustomYZones", "4"),
            ("CustomMarginWidth", "20"),
        ],
    );
    assert_eq!(custom.reference_zones(), Some((6, 4, mil(200.0))));
    assert_eq!(draw(&custom).zone_labels, 20);
    let mut off = sheet(1150, 760, &[]);
    off.border = false;
    assert_eq!(off.reference_zones(), None);
    assert_eq!(draw(&off).zone_labels, 0);
}

/// Title block (owner 2026-11-07 screenshot showed `=Customer`, `=Project`, `=Rev`): `=Name` falls back to the
/// project parameters (PrjPcb `[ParameterN]`) when the sheet has no document parameter of that name; a document
/// parameter wins; an unknown name stays as typed.
#[test]
fn special_strings_fall_back_to_project_parameters() {
    let mut sh = sheet(1150, 760, &[("BorderOn", "T")]);
    let mut title = SchObject::new(SchId(2), SchKind::Parameter);
    title.name = "Title".into();
    title.text = "Sheet title".into();
    sh.objects.push(title);
    tr_render::sheet::set_project_parameters(vec![
        ("Customer".into(), "Example customer".into()),
        ("Title".into(), "Project title".into()),
    ]);
    use tr_render::sheet::special_string;
    assert_eq!(special_string(&sh, "=Customer"), "Example customer");
    assert_eq!(special_string(&sh, "=customer"), "Example customer");
    assert_eq!(
        special_string(&sh, "=Title"),
        "Sheet title",
        "document parameter wins"
    );
    assert_eq!(special_string(&sh, "=Unknown"), "=Unknown");
    // Q-383, measured: a system value wins over the parameter of its name, of the project and of the sheet; an ordinary
    // parameter is the sheet's, then the project's
    tr_render::sheet::set_project_parameters(vec![
        ("ProjectName".into(), "Motor controller".into()),
        ("Own".into(), "PrjOwn".into()),
    ]);
    let value = |t| (t == tr_render::sheet::SystemText::ProjectName).then(|| "PX.PrjPcb".into());
    let values: tr_render::sheet::SystemValues = std::rc::Rc::new(value);
    for (of_sheet, own) in [(None, "PrjOwn"), (Some("SheetOwn"), "SheetOwn")] {
        let mut s = sheet(1150, 760, &[]);
        for name in ["ProjectName", "Own"] {
            let Some(text) = of_sheet else { continue };
            let mut o = SchObject::new(SchId(s.objects.len() as u32), SchKind::Parameter);
            (o.name, o.text) = (name.into(), text.into());
            s.objects.push(o);
        }
        tr_render::sheet::with_system_texts(Some(values.clone()), || {
            assert_eq!(special_string(&s, "=ProjectName"), "PX.PrjPcb");
            assert_eq!(
                special_string(&s, "=projectname+Own"),
                format!("PX.PrjPcb{own}")
            );
        });
    }
    tr_render::sheet::set_project_parameters(Vec::new());
    assert_eq!(special_string(&sh, "=Customer"), "=Customer");
}

/// Tester issue #6 (sheet symbols drawn black / unfilled in the brand palette): with the document colours a sheet
/// symbol is filled with its record AreaColor when IsSolid (the corpus symbols: 8454016 = light green, IsSolid T);
/// IsSolid F leaves it unfilled.
#[test]
fn sheet_symbol_is_filled_with_its_area_colour() {
    let fills = |solid: bool| {
        let mut sh = sheet(1150, 760, &[("BorderOn", "T")]);
        let mut sym = SchObject::new(SchId(2), SchKind::SheetSymbol);
        sym.location = Point::new(mil(2000.0), mil(5000.0));
        sym.corner = Some(Point::new(mil(4000.0), mil(3000.0)));
        sym.color = 128;
        sym.area_color = 8454016;
        sym.solid = solid;
        sh.objects.push(sym);
        let ctx = Context::default();
        let mut out = Vec::new();
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
            let mut v = View::new(screen);
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(sh.width, sh.height)),
                0.02,
            );
            let (shapes, _) = sheet_shapes(&painter, &v, &sh);
            for s in shapes {
                if let Shape::Path(p) = s {
                    if p.closed && p.fill != Color32::TRANSPARENT {
                        out.push(p.fill);
                    }
                }
            }
        });
        full.textures_delta.clear();
        out
    };
    let green = Color32::from_rgb(128, 255, 128);
    assert!(fills(true).contains(&green), "{:?}", fills(true));
    assert!(!fills(false).contains(&green));
}

/// UX baseline gap 3: a solid ellipse (record 8, Place › Drawing Tools › Ellipse) is filled with its AreaColor.
#[test]
fn solid_ellipse_is_filled() {
    let mut sh = sheet(1150, 760, &[("BorderOn", "T")]);
    let mut e = SchObject::new(SchId(2), SchKind::Ellipse);
    e.location = Point::new(mil(3000.0), mil(3000.0));
    e.radius = mil(500.0);
    e.radius2 = mil(300.0);
    e.color = 128;
    e.area_color = 11599871;
    e.solid = true;
    sh.objects.push(e);
    let ctx = Context::default();
    let mut fills = Vec::new();
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut v = View::new(screen);
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(sh.width, sh.height)),
            0.02,
        );
        let (shapes, _) = sheet_shapes(&painter, &v, &sh);
        for s in shapes {
            if let Shape::Path(p) = s {
                if p.closed && p.fill != Color32::TRANSPARENT {
                    fills.push(p.fill);
                }
            }
        }
    });
    full.textures_delta.clear();
    // the record colour is B << 16 | G << 8 | R
    let want = Color32::from_rgb(
        (11599871 & 0xff) as u8,
        ((11599871 >> 8) & 0xff) as u8,
        ((11599871 >> 16) & 0xff) as u8,
    );
    assert!(fills.contains(&want), "{fills:?}");
}

/// Every standard sheet style gets the zones and margin measured in RefEDA (Q-030, refeda-session Item 6k), e.g. A3
/// 8 × 4, A1 12 × 4 with 300 mil, B 6 × 4, OrCAD E 16 × 4 with 400 mil; a portrait (unknown) size keeps the estimate.
#[test]
fn standard_sheet_styles_take_the_measured_reference_zones() {
    let want = [
        (1150, 760, 4, 200.0),
        (1550, 1110, 8, 200.0),
        (2230, 1570, 8, 300.0),
        (3150, 2230, 12, 300.0),
        (4460, 3150, 16, 400.0),
        (950, 750, 4, 200.0),
        (1500, 950, 6, 200.0),
        (2000, 1500, 6, 300.0),
        (3200, 2000, 8, 300.0),
        (4200, 3200, 16, 400.0),
        (1100, 850, 4, 200.0),
        (1400, 850, 4, 200.0),
        (1700, 1100, 6, 200.0),
        (990, 790, 4, 200.0),
        (1540, 990, 6, 200.0),
        (2060, 1560, 6, 300.0),
        (3260, 2060, 8, 300.0),
        (4280, 3280, 16, 400.0),
    ];
    for (w, h, cols, m) in want {
        let sh = sheet(w, h, &[("BorderOn", "T")]);
        assert_eq!(
            sh.reference_zones(),
            Some((cols, 4, mil(m))),
            "sheet {w} x {h}"
        );
        assert_eq!(
            draw(&sh).zone_labels,
            2 * (cols as usize + 4),
            "labels {w} x {h}"
        );
    }
    let portrait = sheet(760, 1150, &[("BorderOn", "T")]);
    assert_eq!(portrait.reference_zones(), Some((3, 4, mil(200.0))));
}

/// Everything drawn, for "looks exactly the same" comparisons.
fn same_drawing(a: &Sheet, b: &Sheet) -> bool {
    let key = |d: Drawn| {
        format!(
            "{:?}",
            (
                d.fills,
                d.lines,
                d.texts,
                d.zone_labels,
                d.segments,
                d.frames
            )
        )
    };
    key(draw(a)) == key(draw(b))
}

/// Left, right, bottom and top of the A4 title block in sheet mil: the box around the lines longer than a zone tick.
fn block_box(sh: &Sheet) -> [f64; 4] {
    let d = draw(sh);
    let r = d.screen_sheet;
    let k = 11500.0 / r.width() as f64;
    let mut b = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
    for s in d
        .segments
        .iter()
        .filter(|s| s[0].distance(s[1]) as f64 * k > 210.0)
    {
        for p in s {
            let (x, y) = ((p.x - r.left()) as f64 * k, (r.bottom() - p.y) as f64 * k);
            b = [b[0].min(x), b[1].max(x), b[2].min(y), b[3].max(y)];
        }
    }
    b
}

/// Q-428: `ReferenceZonesOn` means the opposite of its name (measured in RefEDA 26.10.1): `T` draws no inner frame,
/// no ticks and no labels, only the sheet edge; `F` looks exactly like a sheet without the key.
#[test]
fn reference_zones_on_t_switches_the_zones_off() {
    let plain = sheet(1150, 760, &[("BorderOn", "T")]);
    let f = sheet(1150, 760, &[("BorderOn", "T"), ("ReferenceZonesOn", "F")]);
    let t = sheet(1150, 760, &[("BorderOn", "T"), ("ReferenceZonesOn", "T")]);
    assert_eq!(plain.reference_zones(), Some((4, 4, mil(200.0))));
    assert_eq!(f.reference_zones(), plain.reference_zones());
    assert_eq!(t.reference_zones(), None);
    assert!(same_drawing(&plain, &f));
    let (dp, dt) = (draw(&plain), draw(&t));
    assert_eq!((dp.zone_labels, dt.zone_labels), (16, 0));
    assert_eq!((dp.texts.len(), dt.texts.len()), (16, 0));
    // 2 x (3 + 3) ticks; sheet edge + inner frame, or the sheet edge alone
    assert_eq!((dp.segments.len(), dt.segments.len()), (12, 0));
    assert_eq!((dp.frames.len(), dt.frames.len()), (2, 1));
    assert_eq!(dt.frames[0], dt.screen_sheet);
}

/// Q-428: the Standard title block of an A4 sheet as measured: x 7800..11300, y 200..1000 with the zones shown (no
/// key or `F`), x 8000..11500, y 0..800 with `ReferenceZonesOn=T`.
#[test]
fn title_block_moves_into_the_sheet_corner_when_the_zones_are_off() {
    let near = |got: [f64; 4], want: [f64; 4]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1.0),
            "{got:?} instead of {want:?}"
        );
    };
    let on = [("BorderOn", "T"), ("TitleBlockOn", "T")];
    let with = |v: &'static str| [on[0], on[1], ("ReferenceZonesOn", v)];
    let shown = [7800.0, 11300.0, 200.0, 1000.0];
    near(block_box(&sheet(1150, 760, &on)), shown);
    near(block_box(&sheet(1150, 760, &with("F"))), shown);
    near(
        block_box(&sheet(1150, 760, &with("T"))),
        [8000.0, 11500.0, 0.0, 800.0],
    );
}

/// Q-306: every line of both title blocks at its measured place (RefEDA 26.10.1), the same on every sheet size: from
/// the frame corner, x to the left. The numbers are the measured ones, not taken from the drawing code.
#[test]
fn title_blocks_are_drawn_as_measured() {
    // [x0, y0, x1, y1] from the lower right corner of the frame
    let standard = [
        [-3500, 0, -3500, 800],
        [-3500, 100, 0, 100],
        [-3500, 200, 0, 200],
        [-3500, 500, 0, 500],
        [-3500, 800, 0, 800],
        [-3000, 200, -3000, 500],
        [-1500, 0, -1500, 200],
        [-1000, 200, -1000, 500],
    ];
    let ansi = [
        [-4250, 0, -4250, 1750],
        [-4250, 250, 0, 250],
        [-4250, 630, 0, 630],
        [-4250, 1250, 0, 1250],
        [-3870, 250, -3870, 630],
        [-3250, 0, -3250, 250],
        [-2760, 250, -2760, 630],
        [-1750, 0, -1750, 250],
        [-360, 250, -360, 630],
    ];
    // the block's lines: those of the drawing with the block that the drawing without it does not have
    let block = |w10: i64, h10: i64, keys: &[(&str, &str)], corner: (f64, f64)| {
        let page = |keys: &[(&str, &str)]| {
            let mut sh = sheet(w10, h10, keys);
            sh.header.set("HEADER", "Schematic");
            sh.border = keys.contains(&("BorderOn", "T"));
            draw(&sh)
        };
        let d = page(keys);
        let r = d.screen_sheet;
        let k = w10 as f64 * 10.0 / r.width() as f64;
        let without: Vec<_> = keys
            .iter()
            .copied()
            .filter(|(k, _)| *k != "TitleBlockOn")
            .collect();
        let plain = page(&without);
        let mut got: Vec<[i64; 4]> = d
            .segments
            .iter()
            .filter(|s| !plain.segments.contains(s))
            .map(|s| {
                let at = |p: egui::Pos2| {
                    let x = (p.x - r.left()) as f64 * k - corner.0;
                    let y = (r.bottom() - p.y) as f64 * k - corner.1;
                    // the measurement is good to 5 mil and its values are whole tens
                    (
                        (x / 10.0).round() as i64 * 10,
                        (y / 10.0).round() as i64 * 10,
                    )
                };
                let (mut a, mut b) = (at(s[0]), at(s[1]));
                if b < a {
                    std::mem::swap(&mut a, &mut b);
                }
                [a.0, a.1, b.0, b.1]
            })
            .collect();
        got.sort_unstable();
        got
    };
    let on = [("BorderOn", "T"), ("TitleBlockOn", "T")];
    let with = |more: &[(&'static str, &'static str)]| [&on[..], more].concat();
    const ANSI: (&str, &str) = ("DocumentBorderStyle", "1");
    let custom = [
        ("UseCustomSheet", "T"),
        ("CustomXZones", "5"),
        ("CustomYZones", "3"),
        ("CustomMarginWidth", "25"),
    ];
    // width, height (10 mil), SheetStyle, zone margin (mil), measured
    let sizes: [(i64, i64, &str, f64, bool); 16] = [
        (1150, 760, "0", 200.0, true),
        (1550, 1110, "1", 200.0, true),
        (2230, 1570, "2", 300.0, true),
        (3150, 2230, "3", 300.0, true),
        (4460, 3150, "4", 400.0, true),
        (950, 750, "5", 200.0, true),
        (2000, 1500, "7", 300.0, true),
        (4200, 3200, "9", 400.0, true),
        (1100, 850, "10", 200.0, true),
        (1700, 1100, "12", 200.0, true),
        (990, 790, "13", 200.0, true),
        (1540, 990, "14", 200.0, true),
        (2060, 1560, "15", 300.0, true),
        (3260, 2060, "16", 300.0, true),
        (4280, 3280, "17", 400.0, true),
        (1150, 760, "18", 200.0, false),
    ];
    for (w, h, style, m, measured) in sizes {
        let corner = (w as f64 * 10.0 - m, m);
        let want = |lines: &[[i64; 4]]| if measured { lines.to_vec() } else { vec![] };
        let keys = with(&[("SheetStyle", style)]);
        assert_eq!(block(w, h, &keys, corner), want(&standard), "{style}");
        let keys = with(&[("SheetStyle", style), ANSI]);
        assert_eq!(block(w, h, &keys, corner), want(&ansi), "ANSI {style}");
    }
    let c = (12750.0, 250.0);
    assert_eq!(block(1300, 900, &with(&custom), c), standard);
    let keys = with(&[&custom[..], &[ANSI]].concat());
    assert_eq!(block(1300, 900, &keys, c), ansi);
    // border off: the block stays; border on without the zones: the sheet corner
    let off = [("TitleBlockOn", "T"), ("SheetStyle", "1")];
    assert_eq!(block(1550, 1110, &off, (15300.0, 200.0)), standard);
    let keys = with(&[("SheetStyle", "1"), ("ReferenceZonesOn", "T")]);
    assert_eq!(block(1550, 1110, &keys, (15500.0, 0.0)), standard);
    let off = [off[0], off[1], ("ReferenceZonesOn", "T")];
    assert_eq!(block(1550, 1110, &off, (15500.0, 0.0)), standard);
    // a sheet that stores no page options has zones only with its border: without them the sheet corner
    let mut plain = sheet(1550, 1110, &on);
    let corner = |s: &Sheet| tr_render::sheet::standard_block_origin(s).unwrap();
    assert_eq!(corner(&plain), Point::mil(11800.0, 200.0));
    plain.border = false;
    assert_eq!(corner(&plain), Point::mil(12000.0, 0.0));
}

/// Q-306: switching the border off takes both frames away; the zone ticks and labels stay where they were.
#[test]
fn the_zones_stay_when_the_border_is_off() {
    let mut on = sheet(1550, 1110, &[("SheetStyle", "1"), ("BorderOn", "T")]);
    on.header.set("HEADER", "Schematic");
    let mut off = on.clone();
    off.objects[0].props.remove("BorderOn");
    off.border = false;
    let (a, b) = (draw(&on), draw(&off));
    assert_eq!((a.frames.len(), b.frames.len()), (2, 0));
    assert_eq!(b.zone_labels, 24);
    assert_eq!(a.segments, b.segments);
    assert_eq!(a.texts, b.texts);
    // a sheet that stores no page options (a library symbol) stays plain
    off.header.remove("HEADER");
    let c = draw(&off);
    assert_eq!((c.zone_labels, c.segments.len()), (0, 0));
}

/// Q-306: the size field shows the name of the sheet style, "A4" on a custom sheet; the ANSI block has its own captions
/// and no date or file.
#[test]
fn title_blocks_name_the_sheet_size() {
    let texts = |keys: &[(&str, &str)]| -> Vec<String> {
        let mut all = keys.to_vec();
        all.extend([
            ("BorderOn", "T"),
            ("ReferenceZonesOn", "T"),
            ("TitleBlockOn", "T"),
        ]);
        let d = draw(&sheet(1700, 1100, &all));
        d.texts.into_iter().map(|t| t.0).collect()
    };
    for (style, name) in [
        ("0", "A4"),
        ("3", "A1"),
        ("5", "A"),
        ("6", "B"),
        ("10", "Letter"),
        ("12", "Tabloid"),
        ("14", "Orcad B"),
        ("16", "Orcad D"),
        ("17", "Orcad E"),
    ] {
        let t = texts(&[("SheetStyle", style)]);
        assert!(t.iter().any(|s| s == name), "{name}: {t:?}");
        assert!(t.iter().any(|s| s == "Z.SchDoc"), "{t:?}");
    }
    let mut t = texts(&[("UseCustomSheet", "T"), ("DocumentBorderStyle", "1")]);
    t.sort();
    let want = ["A4", "DWG No.", "FCSM No.", "Rev", "Scale", "Sheet", "Size"];
    assert_eq!(t, want);
}

/// G12: a damaged custom page with absurd numbers is drawn without an overflow, whatever is switched on; the size and
/// the margin stay within bounds, a sane page keeps its numbers.
#[test]
fn a_custom_page_with_absurd_numbers_is_drawn_without_an_overflow() {
    let limit = mil(1_000_000.0);
    let (max, min) = (i64::MAX.to_string(), i64::MIN.to_string());
    let absurd = [max.as_str(), min.as_str(), "99999999999999", "0"];
    let page = |size: &str, margin: &str, more: [(&str, &str); 3]| {
        let mut keys = vec![
            ("UseCustomSheet", "T"),
            ("TitleBlockOn", "T"),
            ("CustomX", size),
            ("CustomY", size),
            ("CustomMarginWidth", margin),
        ];
        keys.extend(more);
        let mut sh = sheet(0, 0, &keys);
        sh.header.set("HEADER", "Schematic");
        sh.refresh_page();
        sh
    };
    for border in ["T", "F"] {
        for zones in ["T", "F"] {
            for style in ["0", "1"] {
                let more = [
                    ("BorderOn", border),
                    ("ReferenceZonesOn", zones),
                    ("DocumentBorderStyle", style),
                ];
                for v in absurd {
                    for sh in [page(v, "20", more), page("1000", v, more), page(v, v, more)] {
                        assert!(sh.width.abs() <= limit && sh.height.abs() <= limit, "{v}");
                        assert!((0..=limit).contains(&sh.zone_layout().2), "{v}");
                        draw(&sh);
                    }
                }
                let sane = page("1300", "25", more);
                assert_eq!(
                    (sane.width, sane.zone_layout().2),
                    (mil(13000.0), mil(250.0))
                );
            }
        }
    }
}

/// Q-428: the form of real sheets: a custom size, no `SheetStyle`, no title block and no `ReferenceZonesOn` – inner
/// frame, ticks and labels stay where they were (custom zone counts and margin, zones shown).
#[test]
fn custom_sheet_without_the_zones_key_and_without_a_title_block_keeps_its_zones() {
    let keys = [
        ("BorderOn", "T"),
        ("UseCustomSheet", "T"),
        ("CustomXZones", "5"),
        ("CustomYZones", "3"),
        ("CustomMarginWidth", "30"),
    ];
    let sh = sheet(1654, 1169, &keys);
    assert_eq!(sh.reference_zones(), Some((5, 3, mil(300.0))));
    let d = draw(&sh);
    assert_eq!(d.zone_labels, 16);
    assert_eq!(d.texts.len(), 16, "labels only, no title block");
    assert_eq!(d.segments.len(), 2 * (4 + 2), "ticks only, no title block");
    let k = d.screen_sheet.width() / 16540.0;
    assert_eq!(d.frames.len(), 2);
    let inner = d.screen_sheet.shrink(300.0 * k);
    assert!(
        d.frames[1].min.distance(inner.min) < 0.1 && d.frames[1].max.distance(inner.max) < 0.1,
        "inner frame {:?} instead of {inner:?}",
        d.frames[1]
    );
    let mut off = keys.to_vec();
    off.push(("ReferenceZonesOn", "T"));
    assert_eq!(sheet(1654, 1169, &off).reference_zones(), None);
}
