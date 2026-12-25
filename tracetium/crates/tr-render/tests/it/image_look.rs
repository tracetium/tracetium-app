//! QUEUE Q-228: an embedded sheet image as measured in the reference (RefEDA "Kind 9", 2026-11-22): drawn exactly in
//! its Location / Corner box, in record order (an object after it covers it, one before it is covered), and in the
//! vector output as an image XObject at its source resolution with the alpha as a soft mask. Synthetic objects only.
use egui::{Context, LayerId, Pos2, Rect, Shape, TextureId};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{register_image, register_image_pixels, sheet_shapes};
use tr_render::view::View;

/// A rectangle (solid) and an image in the box 2050..2950 x 4300..4900 mil; `image_first` puts the image record
/// before the rectangle.
fn sheet(file: &str, image_first: bool) -> Sheet {
    let mut img = SchObject::new(SchId(1), SchKind::Image);
    img.location = Point::new(mil(2050.0), mil(4300.0));
    img.corner = Some(Point::new(mil(2950.0), mil(4900.0)));
    img.props.set("FileName", file);
    img.props.set("EmbedImage", "T");
    let mut rect = SchObject::new(SchId(2), SchKind::Rectangle);
    rect.location = Point::new(mil(2000.0), mil(4000.0));
    rect.corner = Some(Point::new(mil(3600.0), mil(5200.0)));
    rect.solid = true;
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    if image_first {
        objects.extend([img, rect]);
    } else {
        objects.extend([rect, img]);
    }
    Sheet {
        file_name: "Image.SchDoc".into(),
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

fn painted(s: &Sheet) -> (Vec<Shape>, usize, View) {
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
        out = Some((shapes, stats.images, v));
    });
    full.textures_delta.clear();
    out.unwrap()
}

/// Flattened top-level shapes: (index, texture of a mesh or None).
fn meshes(shapes: &[Shape]) -> Vec<(usize, TextureId, Rect)> {
    let mut v = Vec::new();
    for (i, s) in shapes.iter().enumerate() {
        if let Shape::Mesh(m) = s {
            let r = Rect::from_points(&m.vertices.iter().map(|x| x.pos).collect::<Vec<_>>());
            v.push((i, m.texture_id, r));
        }
    }
    v
}

/// Index of the solid rectangle 2000..3600 x 4000..5200 mil (the paper is a filled shape too).
fn filled_rect_index(shapes: &[Shape], v: &View) -> Option<usize> {
    let ml = |c: i64| (c as f64 / mil(1.0) as f64).round() as i64;
    shapes.iter().position(|s| {
        let filled = match s {
            Shape::Path(p) => p.closed && p.fill.a() > 0 && p.points.len() == 4,
            Shape::Rect(r) => r.fill.a() > 0,
            _ => false,
        };
        let b = s.visual_bounding_rect();
        let (lo, hi) = (v.to_world(b.left_bottom()), v.to_world(b.right_top()));
        filled
            && (ml(lo.x) - 2000).abs() <= 3
            && (ml(lo.y) - 4000).abs() <= 3
            && (ml(hi.x) - 3600).abs() <= 3
            && (ml(hi.y) - 5200).abs() <= 3
    })
}

#[test]
fn image_is_drawn_in_its_box_and_in_record_order() {
    let tex = TextureId::User(4242);
    register_image("C:\\pics\\look_order.PNG", tex);
    for image_first in [false, true] {
        let s = sheet("c:\\pics\\look_order.png", image_first);
        let (shapes, images, v) = painted(&s);
        assert_eq!(
            images, 1,
            "registered texture is used (FileName case-insensitive)"
        );
        let m = meshes(&shapes);
        assert_eq!(m.len(), 1);
        let (mi, t, r) = m[0];
        assert_eq!(t, tex);
        let lo = v.to_world(r.left_bottom());
        let hi = v.to_world(r.right_top());
        let ml = |c: i64| (c as f64 / mil(1.0) as f64).round() as i64;
        assert!(
            (ml(lo.x) - 2050).abs() <= 2 && (ml(lo.y) - 4300).abs() <= 2,
            "{lo:?}"
        );
        assert!(
            (ml(hi.x) - 2950).abs() <= 2 && (ml(hi.y) - 4900).abs() <= 2,
            "{hi:?}"
        );
        let ri = filled_rect_index(&shapes, &v).expect("solid rectangle painted");
        assert_eq!(mi < ri, image_first, "draw order = record order");
    }
}

#[test]
fn pdf_page_embeds_the_image_with_its_alpha() {
    // 2 x 1 picture: left pixel red at alpha 128, right pixel opaque blue
    register_image_pixels(
        "C:\\pics\\look_pdf.png",
        2,
        1,
        vec![255, 0, 0, 128, 0, 0, 255, 255],
    );
    // a wrong size registers nothing
    register_image_pixels("C:\\pics\\look_bad.png", 2, 2, vec![0; 4]);
    let s = sheet("C:\\pics\\look_pdf.png", false);
    let ctx = Context::default();
    let mut page = None;
    let mut bad = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
        bad = Some(tr_render::sheet_pdf::sheet_page(
            &painter,
            &sheet("C:\\pics\\look_bad.png", false),
        ));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    assert_eq!(page.stats.images, 1);
    assert_eq!(page.images.len(), 1);
    assert_eq!(page.images[0].rgb, vec![255, 0, 0, 0, 0, 255]);
    assert_eq!(page.images[0].alpha, vec![128, 255]);
    // box 900 x 600 mil at (2050, 4300) mil = 22.86 x 15.24 mm at (52.07, 109.22) mm
    let line = page
        .content
        .lines()
        .find(|l| l.ends_with("cm /I1 Do Q"))
        .unwrap_or_else(|| panic!("{}", page.content));
    let n: Vec<f64> = line
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    let want = [22.86, 0.0, 0.0, 15.24, 52.07, 109.22];
    assert_eq!(n.len(), 6, "{line}");
    for (a, b) in n.iter().zip(want) {
        assert!((a - b).abs() < 0.02, "{line}");
    }
    // without registered pixels the output keeps the frame only (no XObject)
    let bad = bad.unwrap();
    assert!(bad.images.is_empty());
    assert!(!bad.content.contains(" Do Q"));
    // the whole file: image + soft mask objects
    let pdf = tr_out::pdf::write_pdf_resources(
        &[tr_out::pdf::Page {
            w_mm: page.w_mm,
            h_mm: page.h_mm,
            content: page.content.clone(),
        }],
        "image",
        &page.fonts,
        &page.images,
    );
    let txt = String::from_utf8_lossy(&pdf);
    assert!(txt.contains("/ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask"));
    assert!(txt.contains("/ColorSpace /DeviceGray /BitsPerComponent 8"));
}

/// A component whose Designator, Comment and another parameter come BEFORE its image and body rectangle in the file.
fn component_sheet(file: &str) -> Sheet {
    let mut s = sheet(file, true);
    let mut comp = SchObject::new(SchId(1), SchKind::Component);
    comp.location = Point::new(mil(2000.0), mil(4000.0));
    let text = |id: u32, kind: SchKind, name: &str, shown: &str| {
        let mut t = SchObject::new(SchId(id), kind);
        t.owner = Some(SchId(1));
        t.name = name.into();
        t.text = shown.into();
        t.font_id = 1;
        t.location = Point::new(mil(2500.0), mil(4600.0));
        t
    };
    let des = text(2, SchKind::Designator, "Designator", "U1");
    let other = text(3, SchKind::Parameter, "Value", "10k");
    let comment = text(4, SchKind::Parameter, "Comment", "LABEL");
    let mut img = s.objects[1].clone();
    img.id = SchId(5);
    img.owner = Some(SchId(1));
    let mut rect = s.objects[2].clone();
    rect.id = SchId(6);
    rect.owner = Some(SchId(1));
    let mut free = SchObject::new(SchId(7), SchKind::Rectangle);
    free.location = Point::new(mil(100.0), mil(100.0));
    free.corner = Some(Point::new(mil(200.0), mil(200.0)));
    s.objects = vec![
        SchObject::new(SchId(0), SchKind::Sheet),
        comp,
        des,
        other,
        comment,
        img,
        rect,
        free,
    ];
    s
}

#[test]
fn designator_and_comment_are_drawn_after_all_children_of_their_part() {
    // RefEDA "Kind 9": Designator + Comment come after every child of their component (here: image + body); other
    // children (the Value parameter included) keep their record order, and objects after the part stay after it
    let s = component_sheet(r"C:\pics\look_texts.png");
    assert_eq!(
        tr_render::sheet::draw_order(&s),
        vec![0, 1, 3, 5, 6, 2, 4, 7]
    );
    // the plain sheet keeps the record order
    let plain = sheet(r"C:\pics\look_texts.png", true);
    assert_eq!(tr_render::sheet::draw_order(&plain), vec![0, 1, 2]);
    // painted: both texts after the image mesh and the solid body
    register_image(r"C:\pics\look_texts.png", TextureId::User(4343));
    let (shapes, images, v) = painted(&s);
    assert_eq!(images, 1);
    let mi = meshes(&shapes)[0].0;
    let ri = filled_rect_index(&shapes, &v).expect("solid body painted");
    let texts: Vec<usize> = shapes
        .iter()
        .enumerate()
        .filter(|(_, sh)| matches!(sh, Shape::Text(_)))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(texts.len(), 3, "U1, 10k, LABEL");
    assert!(
        texts[0] < mi,
        "Value stays in record order (before the image)"
    );
    assert!(
        texts[1] > ri && texts[2] > ri,
        "Designator + Comment on top"
    );
}

/// The texts drawn, each with the sheet position (mil) of its upper left corner.
fn drawn_texts(shapes: &[Shape], v: &View) -> Vec<(String, f64, f64)> {
    let mil_of = |c: i64| c as f64 / mil(1.0) as f64;
    let texts = shapes.iter().filter_map(|s| match s {
        Shape::Text(t) => Some(t),
        _ => None,
    });
    texts
        .map(|t| {
            let at = v.to_world(t.pos);
            (t.galley.text().to_string(), mil_of(at.x), mil_of(at.y))
        })
        .collect()
}

/// Measured in the reference tool: a picture that is not there is a text in its frame, without an outline; lines that
/// do not fit into the height of the frame are left out.
#[test]
fn a_picture_that_cannot_be_shown_is_a_text_in_its_frame() {
    use tr_render::sheet_picture::{with_picture_faults, PictureFault};
    // a texture of that name from another sheet must not appear
    register_image("gone.png", TextureId::User(4343));
    let faults = |f: PictureFault| vec![("GONE.png".to_string(), f)].into();
    let draw = |s: &Sheet, f: PictureFault| with_picture_faults(faults(f), || painted(s));
    let mut s = sheet("gone.png", false);
    s.objects.remove(1);
    let (frame_only, _, _) = painted(&sheet_without_pictures());
    let (shapes, images, v) = draw(&s, PictureFault::Missing);
    assert_eq!(images, 0);
    let texts = drawn_texts(&shapes, &v);
    let all: Vec<&str> = texts.iter().map(|t| t.0.as_str()).collect();
    let words = all.join(" ");
    assert_eq!(words, "Cannot open file gone.png. File does not exist.");
    assert!(texts.len() > 1, "wrapped at 900 mil: {texts:?}");
    assert!((texts[0].1 - 2050.0).abs() < 5.0, "{texts:?}");
    assert!((texts[0].2 - 4900.0).abs() < 30.0, "{texts:?}");
    assert_eq!(
        shapes.len(),
        frame_only.len() + texts.len(),
        "no outline of the frame"
    );
    let (shapes, _, v) = draw(&s, PictureFault::Unsupported(".tif".into()));
    let lines: Vec<String> = drawn_texts(&shapes, &v).into_iter().map(|t| t.0).collect();
    assert_eq!(lines.join(" "), "Unsupported image format .tif");
    // the measured frame of 300 x 200 mil
    s.objects[1].corner = Some(Point::new(mil(2350.0), mil(4500.0)));
    let (shapes, _, v) = draw(&s, PictureFault::Missing);
    let shown: Vec<String> = drawn_texts(&shapes, &v).into_iter().map(|t| t.0).collect();
    assert_eq!(shown, ["Cannot", "open"]);
}

fn sheet_without_pictures() -> Sheet {
    let mut s = sheet("", false);
    s.objects.truncate(1);
    s
}
