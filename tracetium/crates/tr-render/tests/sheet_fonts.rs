//! QUEUE Q-055: sheet text in the document's own font. A font table naming "Times New Roman" / "Arial" /
//! "Courier New" is drawn with the installed family or – here forced with `TR_SHEET_FONTS=bundled` – the bundled
//! metric-compatible Tinos / Arimo / Cousine; the face is bound to the egui context one frame after the painter asks
//! for it; the Smart PDF page embeds the same face and sets the text with its advances, which equal the widths the
//! view laid out. Synthetic sheet, no private data.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, PaintStats};
use tr_render::sheet_fonts::{self, Generic, Source};
use tr_render::view::View;

fn bundled_only() {
    std::env::set_var("TR_SHEET_FONTS", "bundled");
}

fn font(name: &str, bold: bool, italic: bool) -> SchFont {
    SchFont {
        name: name.into(),
        size: 10,
        bold,
        italic,
        underline: false,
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
            font("Times New Roman", false, false),
            font("Arial", true, false),
            font("Courier New", false, true),
        ],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            label(1, 500.0, "Times text", 1),
            label(2, 1500.0, "ARIAL BOLD", 2),
            label(3, 2500.0, "mono_italic", 3),
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Frames of a context with egui's default fonts; every frame first binds the requested sheet faces (as the UI theme
/// does), then runs `f` with a painter. Returns the result of the last frame.
fn frames<R>(n: usize, mut f: impl FnMut(&egui::Painter, &View) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    for _ in 0..n {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            sheet_fonts::install_pending(ui.ctx());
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

/// The content line that shows `text` (embedded face: `/T<n> … <glyph ids> Tj`, decoded through that font's used
/// glyphs; base-14: `(text) Tj`).
fn written_row(pg: &tr_render::sheet_pdf::PdfPage, text: &str) -> Option<String> {
    pg.content
        .lines()
        .find(|l| {
            if l.contains(&format!("({text}) Tj")) {
                return true;
            }
            let (Some(n), Some(a), Some(b)) = (
                l.strip_prefix("BT /T")
                    .and_then(|r| r.split(' ').next())
                    .and_then(|n| n.parse::<usize>().ok()),
                l.rfind('<'),
                l.rfind("> Tj"),
            ) else {
                return false;
            };
            pg.fonts[n - 1].decode_text(&l[a..b]) == text
        })
        .map(str::to_string)
}

fn galley_of(shapes: &[Shape], text: &str) -> std::sync::Arc<egui::Galley> {
    shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t) if t.galley.job.text == text => Some(t.galley.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("text {text} drawn"))
}

#[test]
fn family_names_map_to_metric_compatible_substitutes() {
    assert_eq!(sheet_fonts::generic("Times New Roman"), Generic::Serif);
    assert_eq!(sheet_fonts::generic("Times"), Generic::Serif);
    assert_eq!(sheet_fonts::generic("Arial"), Generic::Sans);
    assert_eq!(sheet_fonts::generic("Helvetica"), Generic::Sans);
    assert_eq!(sheet_fonts::generic("Microsoft Sans Serif"), Generic::Sans);
    assert_eq!(sheet_fonts::generic("Courier New"), Generic::Mono);
    assert_eq!(sheet_fonts::generic("Consolas"), Generic::Mono);
    assert_eq!(sheet_fonts::bundled_family(Generic::Serif), "Tinos");
    assert_eq!(sheet_fonts::bundled_family(Generic::Sans), "Arimo");
    assert_eq!(sheet_fonts::bundled_family(Generic::Mono), "Cousine");
}

#[test]
fn bundled_faces_are_used_when_the_family_is_not_installed() {
    bundled_only();
    for (name, bold, fam, ps) in [
        ("Times New Roman", false, "Tinos", "Tinos"),
        ("Times New Roman", true, "Tinos", "Tinos-Bold"),
        ("Arial", false, "Arimo", "Arimo"),
        ("Arial", true, "Arimo", "Arimo-Bold"),
        ("Courier New", false, "Cousine", "Cousine"),
        ("Courier New", true, "Cousine", "Cousine-Bold"),
    ] {
        let f = sheet_fonts::face(name, bold);
        assert_eq!(f.source, Source::Bundled, "{name}");
        assert_eq!(f.family, fam);
        let pdf = f.pdf.as_ref().expect("bundled face embeddable");
        assert_eq!(pdf.base_name, ps);
        assert_eq!(pdf.bold, bold, "{ps} bold flag");
        // the mono face has one advance for every letter
        if fam == "Cousine" {
            assert_eq!(pdf.text_width("i"), pdf.text_width("W"));
        }
    }
    // Times New Roman metrics: digits are half an em (Tinos is metric-compatible) – UNVERIFIED against the original
    // font file itself (not installed here); the 500 / 1000 em digit width is the published Times metric
    let t = sheet_fonts::face("Times New Roman", false);
    assert_eq!(t.pdf.as_ref().unwrap().text_width("0123456789"), 5000.0);
    assert_eq!(
        sheet_fonts::describe("Times New Roman", false),
        "Times New Roman → Tinos (bundled)"
    );
}

#[test]
fn faces_are_bound_one_frame_after_the_painter_asks_and_widths_match_the_pdf() {
    bundled_only();
    let sh = sheet();
    // frame 1: not bound yet – drawn with the UI font, faces requested
    let (_, st1): (Vec<Shape>, PaintStats) = frames(1, |p, v| sheet_shapes(p, v, &sh));
    assert_eq!((st1.doc_font, st1.doc_font_pending), (0, 3));
    // later frames: every text drawn with its document face
    let (shapes, st, ok) = frames(4, |p, v| {
        let (s, st) = sheet_shapes(p, v, &sh);
        let ok = sheet_fonts::sheet_ready(p.ctx(), &sh);
        (s, st, ok)
    });
    assert!(ok, "every font of the table bound");
    assert_eq!((st.doc_font, st.doc_font_pending), (3, 0));
    for (text, name, bold) in [
        ("Times text", "Times New Roman", false),
        ("ARIAL BOLD", "Arial", true),
        ("mono_italic", "Courier New", false),
    ] {
        let g = galley_of(&shapes, text);
        let fmt = &g.job.sections[0].format;
        assert_eq!(
            fmt.font_id.family,
            sheet_fonts::family(name, bold),
            "{text}"
        );
        let pdf = sheet_fonts::face(name, bold).pdf.clone().unwrap();
        let want = pdf.text_width(text) as f32 * fmt.font_id.size / 1000.0;
        let got = g.size().x;
        assert!(
            (got - want).abs() <= want * 0.01 + 0.5,
            "{text}: view width {got} vs PDF width {want}"
        );
    }
}

#[test]
fn smart_pdf_page_embeds_the_drawn_face() {
    bundled_only();
    let sh = sheet();
    let pg = frames(4, |p, _| tr_render::sheet_pdf::sheet_page(p, &sh));
    let names: Vec<&str> = pg.fonts.iter().map(|f| f.base_name.as_str()).collect();
    assert_eq!(names, ["Tinos", "Arimo-Bold", "Cousine"]);
    let tj = |t: &str| written_row(&pg, t).unwrap_or_else(|| panic!("{t} written"));
    assert!(tj("Times text").starts_with("BT /T1 "));
    assert!(tj("ARIAL BOLD").starts_with("BT /T2 "));
    // italic: the upright face sheared like egui's slant (text matrix c = 0.25 × d at rotation 0)
    let mono = tj("mono_italic");
    assert!(mono.starts_with("BT /T3 "));
    let nums: Vec<f64> = mono
        .split(" Tf ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .take(4)
        .map(|v| v.parse().unwrap())
        .collect();
    assert!((nums[2] - 0.25 * nums[3]).abs() < 1e-3, "shear {nums:?}");
    let pages = [tr_out::pdf::Page {
        w_mm: pg.w_mm,
        h_mm: pg.h_mm,
        content: pg.content.clone(),
    }];
    let pdf = tr_out::pdf::write_pdf_fonts(&pages, "fonts", &pg.fonts);
    let txt = String::from_utf8_lossy(&pdf);
    assert_eq!(txt.matches("/Subtype /Type0").count(), 3);
    assert_eq!(txt.matches("/Subtype /CIDFontType2").count(), 3);
    assert_eq!(txt.matches("/FontFile2 ").count(), 3);
    assert_eq!(txt.matches("/ToUnicode ").count(), 3);
    assert!(txt.contains("/BaseFont /Tinos /Encoding /Identity-H"));
    assert!(txt.contains("/T1 ") && txt.contains("/T3 "));
}

/// QUEUE Q-379 (owner, Smart PDF of a sheet with a Czech text frame): č ř ě ů came out as `?` because the embedded face
/// was a WinAnsi simple font. Now every character the face has is written as its glyph id and the PDF's ToUnicode map
/// gives the same text back – read here from the written file the way a PDF reader extracts it.
#[test]
fn smart_pdf_keeps_czech_diacritics_in_an_embedded_face() {
    bundled_only();
    let czech = "Napájení č ř ě š ů ž Ď Ť Ň Ů";
    let mut sh = sheet();
    sh.objects.push(label(4, 500.0, czech, 1));
    let pg = frames(4, |p, _| tr_render::sheet_pdf::sheet_page(p, &sh));
    let row = written_row(&pg, czech).expect("Czech row written with its own glyphs");
    assert!(row.starts_with("BT /T1 "), "{row}");
    assert!(!row.contains("003F"), "no glyph written as ?: {row}");
    let pages = [tr_out::pdf::Page {
        w_mm: pg.w_mm,
        h_mm: pg.h_mm,
        content: pg.content.clone(),
    }];
    let pdf = tr_out::pdf::write_pdf_fonts(&pages, "czech", &pg.fonts);
    let txt = String::from_utf8_lossy(&pdf);
    // extraction: glyph id -> Unicode from the ToUnicode CMap of /T1 (the first font written)
    let cmap_start = txt.find("beginbfchar").expect("ToUnicode map");
    let cmap_end = txt[cmap_start..].find("endcmap").unwrap() + cmap_start;
    let mut map = std::collections::HashMap::new();
    for l in txt[cmap_start..cmap_end].lines() {
        let parts: Vec<&str> = l.split_whitespace().collect();
        if let [g, u] = parts[..] {
            if let (Some(g), Some(u)) = (g.strip_prefix('<'), u.strip_prefix('<')) {
                let g = u16::from_str_radix(g.trim_end_matches('>'), 16).unwrap();
                let u = u32::from_str_radix(u.trim_end_matches('>'), 16).unwrap();
                map.insert(g, char::from_u32(u).unwrap());
            }
        }
    }
    let hex = &row[row.rfind('<').unwrap() + 1..row.rfind("> Tj").unwrap()];
    let extracted: String = hex
        .as_bytes()
        .chunks(4)
        .map(|q| map[&u16::from_str_radix(std::str::from_utf8(q).unwrap(), 16).unwrap()])
        .collect();
    assert_eq!(extracted, czech);
    // the writer's own extraction helper reads the same text back
    assert!(tr_out::pdf::written_texts(&txt).iter().any(|t| t == czech));
    // the advances the PDF sets the row with are the face's own (= the width the view laid out)
    let w = pg.fonts[0].text_width(czech);
    assert!(
        w > 0.0
            && w == pg.fonts[0].text_width("Napájení ")
                + pg.fonts[0].text_width("č ř ě š ů ž Ď Ť Ň Ů")
    );
}
