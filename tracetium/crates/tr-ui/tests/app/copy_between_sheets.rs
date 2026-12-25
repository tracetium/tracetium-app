//! Texts and images copied to another sheet keep their font and picture, on the screen and in the saved file; a font
//! set in a library symbol is saved, and a part placed from there brings it to the sheet. Synthetic project.
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const FROM: &str = "Top.SchDoc";
const TO: &str = "Child.SchDoc";
const SYMBOL: &str = "Sample.SchLib|RES";

fn harness(tag: &str) -> (H, PathBuf) {
    let d = std::env::temp_dir().join(format!("tr-ui-between-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(FROM);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, d)
}

fn show(h: &mut H, doc: &str) {
    h.state_mut().open_document(doc);
    h.run();
    h.run();
}

fn editor<'a>(h: &'a mut H, doc: &str) -> &'a mut tr_edit::SheetEditor {
    h.state_mut().project.as_mut().unwrap().editor(doc).unwrap()
}

fn first(sheet: &Sheet, kind: SchKind) -> SchId {
    sheet.of_kind(kind).next().unwrap().id
}

fn hover(h: &mut H, doc: &str, at: Point) -> egui::Pos2 {
    let pos = h.state().project.as_ref().unwrap().views[doc].to_screen(at);
    h.hover_at(pos);
    h.run();
    pos
}

/// Ctrl+C of `ids` on [`FROM`], then Ctrl+V on [`TO`].
fn copy_over(h: &mut H, ids: Vec<SchId>, at: Point) {
    show(h, FROM);
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(FROM.into(), ids);
    h.run();
    hover(h, FROM, Point::mil(3000.0, 3000.0));
    h.event(egui::Event::Copy);
    h.run();
    show(h, TO);
    hover(h, TO, at);
    h.event(egui::Event::Paste(String::new()));
    h.run();
}

fn big() -> SchFont {
    SchFont {
        name: "Arial".into(),
        size: 14,
        bold: true,
        italic: false,
        underline: false,
        rotation: 0,
    }
}

fn save(h: &mut H, doc: &str) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.save(doc).unwrap();
    h.run();
}

fn images(sheet: &Sheet) -> Vec<(String, SchObject)> {
    let of = |o: &SchObject| (o.props.get("FileName").unwrap().to_string(), o.clone());
    sheet.of_kind(SchKind::Image).map(of).collect()
}

/// A 2 × 2 picture of one colour, as an image object carries it.
fn plain(rgb: [u8; 3]) -> std::sync::Arc<[u8]> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(2, 2, image::Rgb(rgb))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let st = tr_io_refeda::storage::write_storage(&[tr_io_refeda::storage::EmbeddedImage {
        file_name: String::new(),
        bytes: png.into_inner(),
    }]);
    let head = u32::from_le_bytes(st[..4].try_into().unwrap()) as usize;
    st[4 + head + 4 + 2..].into()
}

#[test]
fn a_copy_on_another_sheet_keeps_font_and_picture() {
    let (mut h, dir) = harness("sheet");
    show(&mut h, TO);
    let own = editor(&mut h, TO).sheet.fonts.clone();
    show(&mut h, FROM);
    let ed = editor(&mut h, FROM);
    let (text, logo) = (
        first(&ed.sheet, SchKind::Label),
        first(&ed.sheet, SchKind::Image),
    );
    ed.set_font(&[text], &big(), "Font");
    let shown = ed.sheet.objects[text.0 as usize].text.clone();
    assert!(!own.contains(&big()));

    copy_over(&mut h, vec![text, logo], Point::mil(4000.0, 4000.0));
    let ed = editor(&mut h, TO);
    assert_eq!(ed.undo_depth(), 1);
    assert_eq!(ed.sheet.fonts.len(), own.len() + 1);
    // the same picture once more, and another one of the same name
    copy_over(&mut h, vec![logo], Point::mil(5000.0, 4000.0));
    let ed = editor(&mut h, FROM);
    let red = plain([255, 0, 0]);
    ed.sheet.objects[logo.0 as usize].picture = Some(red.clone());
    copy_over(&mut h, vec![logo], Point::mil(6000.0, 4000.0));

    let pasted = images(&editor(&mut h, TO).sheet);
    let names: Vec<&str> = pasted.iter().map(|i| i.0.as_str()).collect();
    let (name, new) = ("tracetium-logo.png", "tracetium-logo (2).png");
    assert_eq!(names, [name, name, new]);
    // each is drawn with its own picture
    let texture = |name: &str| {
        h.state()
            .with_images_of(TO, || tr_render::sheet::image_texture(name))
    };
    let (a, b) = (texture(name), texture(new));
    assert!(a.is_some() && b.is_some() && a != b, "{a:?} {b:?}");

    save(&mut h, TO);
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(TO)).unwrap();
    let copy = back.of_kind(SchKind::Label).find(|o| o.text == shown);
    assert_eq!(back.font(copy.unwrap().font_id), Some(&big()));
    let read = images(&back);
    assert_eq!(read.len(), 3);
    for (r, p) in read.iter().zip(&pasted) {
        assert_eq!((&r.0, &r.1.picture), (&p.0, &p.1.picture));
    }
    assert_eq!(read[2].1.picture, Some(red));

    // undone again, the sheet has its own font table and no image
    for _ in 0..3 {
        editor(&mut h, TO).undo();
    }
    save(&mut h, TO);
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(TO)).unwrap();
    assert_eq!(back.fonts, own);
    assert!(images(&back).is_empty());
}

#[test]
fn a_library_symbol_keeps_its_font_and_brings_it_to_a_sheet() {
    let (mut h, dir) = harness("library");
    show(&mut h, SYMBOL);
    let ed = editor(&mut h, SYMBOL);
    let text = first(&ed.sheet, SchKind::Designator);
    ed.set_font(&[text], &big(), "Font");
    // an image from a sheet
    let image = {
        show(&mut h, FROM);
        let sheet = &editor(&mut h, FROM).sheet;
        let id = first(sheet, SchKind::Image);
        editor(&mut h, FROM).copy(&[id])
    };
    editor(&mut h, SYMBOL).paste(&image, Point::ORIGIN, "Paste");
    show(&mut h, SYMBOL);
    save(&mut h, SYMBOL);
    let shown = &editor(&mut h, SYMBOL).sheet;
    let des = shown.of_kind(SchKind::Designator).next().unwrap();
    assert_eq!(shown.font(des.font_id), Some(&big()));
    assert_eq!(images(shown)[0].1.picture, image[0].picture);

    let app = h.state_mut();
    app.library_path = dir.join("Sample.SchLib").display().to_string();
    app.load_library();
    let part = app.library.iter().find(|c| c.name == "RES").unwrap();
    let clip = tr_ui::libclip::library_clip(part);
    show(&mut h, TO);
    h.state_mut().tool = Some(tr_ui::Tool::Part("RES".into(), clip));
    h.run();
    let pos = hover(&mut h, TO, Point::mil(6000.0, 5000.0));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    save(&mut h, TO);
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(TO)).unwrap();
    let des = back.of_kind(SchKind::Designator).last().unwrap();
    assert_eq!(back.font(des.font_id), Some(&big()));
    assert_eq!(images(&back)[0].1.picture, image[0].picture);
}

/// Two symbols of one library get different pictures with one file name, each saved on its own: both keep theirs.
#[test]
fn two_symbols_keep_pictures_of_one_name() {
    use tr_io_refeda::schlib;
    let (mut h, d) = harness("symbols");
    let path = d.join("Sample.SchLib");
    let parts = schlib::read_schlib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut copy = Vec::new();
    for o in &parts.iter().find(|p| p.name == "RES").unwrap().objects {
        let mut props = o.props.clone();
        if o.kind == SchKind::Component {
            props.set("LibReference", "RES2");
        }
        copy.push(schlib::LibEdit {
            props,
            record: None,
            untouched: false,
        });
    }
    schlib::add_schlib_component_with_objects(Some(&path), &path, "RES2", "", &copy).unwrap();
    let from = &editor(&mut h, FROM).sheet;
    let logo = from.get(first(from, SchKind::Image)).unwrap().clone();
    let mut other = logo.clone();
    // its length, then the packed data, which nothing unpacks here
    other.picture = Some([3, 0, 0, 0, 7, 8, 9].into());
    let wanted = [(SYMBOL, logo), ("Sample.SchLib|RES2", other)];
    for (doc, image) in &wanted {
        show(&mut h, doc);
        editor(&mut h, doc).paste(std::slice::from_ref(image), Point::ORIGIN, "Paste");
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(doc).unwrap();
    }
    let parts = schlib::read_schlib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    for (doc, image) in &wanted {
        let part = parts
            .iter()
            .find(|p| doc.ends_with(&format!("|{}", p.name)));
        let mut objects = part.unwrap().objects.iter();
        let kept = objects.find(|o| o.kind == SchKind::Image).unwrap();
        assert_eq!(kept.picture, image.picture, "{doc}");
    }
}
