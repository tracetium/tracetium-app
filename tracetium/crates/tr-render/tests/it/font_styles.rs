//! QUEUE Q-020: bold / italic / underline sheet fonts (font table `Bold<n>` / `Italic<n>` / `Underline<n>`) are drawn –
//! bold with the bold family, italic as slanted glyphs, underline as a stroke under the row – and written to the
//! Smart PDF page as Helvetica-Bold / -Oblique / -BoldOblique plus an underline path. Synthetic sheet, no private data.
use egui::{Context, FontFamily, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats, BOLD_FAMILY};
use tr_render::view::View;

fn font(bold: bool, italic: bool, underline: bool) -> SchFont {
    SchFont {
        name: "Arial".into(),
        size: 10,
        bold,
        italic,
        underline,
        rotation: 0,
    }
}

fn label(id: u32, x: f64, text: &str, font_id: u16) -> SchObject {
    let mut o = SchObject::new(SchId(id), SchKind::Label);
    o.location = Point::new(mil(x), mil(1000.0));
    o.text = text.into();
    o.font_id = font_id;
    o
}

fn sheet() -> Sheet {
    Sheet {
        file_name: "F.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: vec![
            font(false, false, false),
            font(true, true, true),
            font(true, false, false),
            font(false, true, false),
        ],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            label(1, 500.0, "PLAIN", 1),
            label(2, 1500.0, "STYLED", 2),
            label(3, 2500.0, "BOLDONLY", 3),
            label(4, 3200.0, "ITALONLY", 4),
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Runs `f` with a painter whose fonts include the bold family (as the UI theme registers it) or not.
fn with_painter<R>(bold_family: bool, f: impl Fn(&egui::Painter, &View) -> R) -> R {
    let ctx = Context::default();
    if bold_family {
        let mut defs = egui::FontDefinitions::default();
        let prop = defs.families[&FontFamily::Proportional].clone();
        defs.families
            .insert(FontFamily::Name(BOLD_FAMILY.into()), prop);
        ctx.set_fonts(defs);
    }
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

fn format_of(shapes: &[Shape], text: &str) -> egui::TextFormat {
    shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t) if t.galley.job.text == text => {
                Some(t.galley.job.sections[0].format.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("text {text} drawn"))
}

#[test]
fn bold_italic_underline_fonts_are_drawn() {
    let sh = sheet();
    let (shapes, st): (Vec<Shape>, PaintStats) = with_painter(true, |p, v| sheet_shapes(p, v, &sh));
    assert_eq!((st.bold, st.italic, st.underline), (2, 2, 1));
    let plain = format_of(&shapes, "PLAIN");
    assert_eq!(plain.font_id.family, FontFamily::Proportional);
    assert!(!plain.italics && plain.underline.width == 0.0);
    let styled = format_of(&shapes, "STYLED");
    assert_eq!(styled.font_id.family, FontFamily::Name(BOLD_FAMILY.into()));
    assert!(styled.italics, "italic");
    assert!(styled.underline.width >= 1.0, "underline stroke");
    assert_eq!(styled.font_id.size, plain.font_id.size, "same size");
    let b = format_of(&shapes, "BOLDONLY");
    assert!(b.font_id.family == FontFamily::Name(BOLD_FAMILY.into()) && !b.italics);
    let i = format_of(&shapes, "ITALONLY");
    assert!(i.font_id.family == FontFamily::Proportional && i.italics && i.underline.width == 0.0);
}

#[test]
fn without_the_bold_family_italic_and_underline_still_draw() {
    let sh = sheet();
    let (shapes, _) = with_painter(false, |p, v| sheet_shapes(p, v, &sh));
    let styled = format_of(&shapes, "STYLED");
    assert_eq!(styled.font_id.family, FontFamily::Proportional);
    assert!(styled.italics && styled.underline.width >= 1.0);
}

#[test]
fn smart_pdf_page_uses_bold_oblique_fonts_and_underlines() {
    let sh = sheet();
    let pg = with_painter(true, |p, _| tr_render::sheet_pdf::sheet_page(p, &sh));
    let c = &pg.content;
    let tj = |t: &str| {
        c.lines()
            .find(|l| l.contains(&format!("({t}) Tj")))
            .unwrap_or_else(|| panic!("{t} written"))
            .to_string()
    };
    assert!(tj("PLAIN").starts_with("BT /F1 "));
    assert!(tj("STYLED").starts_with("BT /F4 "));
    assert!(tj("BOLDONLY").starts_with("BT /F2 "));
    assert!(tj("ITALONLY").starts_with("BT /F3 "));
    // exactly one underline path: right after the STYLED text, horizontal, as long as the row
    let lines: Vec<&str> = c.lines().collect();
    let k = lines
        .iter()
        .position(|l| l.contains("(STYLED) Tj"))
        .unwrap();
    let ul: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.ends_with(" l S"))
        .collect();
    assert_eq!(ul.len(), 1, "one underline: {ul:?}");
    assert!(lines[k + 1..k + 4].iter().any(|l| l.ends_with(" l S")));
    let n: Vec<f64> = ul[0]
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    assert_eq!(n.len(), 4);
    assert!((n[1] - n[3]).abs() < 1e-6, "horizontal: {n:?}");
    assert!(n[2] - n[0] > 3.0, "row length in mm: {n:?}");
}
