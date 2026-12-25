//! Pictures of a sheet that are painted outside the window – the enlarged picture of `get_image` and the tiles of
//! `--export-design` – show what the window shows: the names of mentioned objects and the embedded images. The
//! painter's names and images are process-wide, so the tests have their own binary and run one after the other.

use egui_kittest::Harness;
use image::{ImageEncoder, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tr_io_refeda::sample::{write_sample_project, write_schdoc_records_with_images};
use tr_io_refeda::storage::EmbeddedImage;
use tr_mcp::session::{image_finish, ImageJob};
use tr_mcp::tiles::TileRenderer;
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const TOP: &str = "Top.SchDoc";
const LOGO: &str = "four-colours.png";
/// The image's colours: top left, top right, bottom left, bottom right.
const COLOURS: [[u8; 3]; 4] = [[200, 0, 0], [0, 150, 0], [0, 0, 220], [220, 180, 0]];
const GREY: [u8; 3] = [120, 120, 120];
/// Centres of the image's quarters on the sheet in mil, in the order of [`COLOURS`].
const QUARTERS: [(f64, f64); 4] = [
    (3500.0, 5500.0),
    (4500.0, 5500.0),
    (3500.0, 4500.0),
    (4500.0, 4500.0),
];

/// The wire SIG and the part R1 of the child sheet, mentioned as the file stores it; `TYPED` is the same as plain text.
const MENTIONED: &str = "@{\"Id\":\"TOPSHEET\\WIRESIGA\",\"ObjectType\":1} via @{\"Id\":\"CHILDSHT\\ABCDEFGH\",\"ObjectType\":2} end";
const TYPED: &str = "SIG via R1 end";

fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&COLOURS.concat(), 2, 2, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// An image of one colour under the name of the top sheet's image, on the child sheet.
fn child_with_grey_image(prj: &Path) {
    let mut grey = Vec::new();
    image::codecs::png::PngEncoder::new(&mut grey)
        .write_image(&GREY, 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    child_with_image(prj, grey);
}

fn child_with_image(prj: &Path, bytes: Vec<u8>) {
    let child = prj.with_file_name("Child.SchDoc");
    std::fs::remove_file(&child).unwrap();
    let image = format!("|RECORD=30|Location.X=300|Location.Y=400|Corner.X=500|Corner.Y=600|EmbedImage=T|FileName={LOGO}");
    let logo = EmbeddedImage {
        file_name: LOGO.into(),
        bytes,
    };
    write_schdoc_records_with_images(&child, &[image.as_str()], &[logo]).unwrap();
}

/// The sample project with a top sheet of a sheet symbol, the wire SIG, a note with `text` and the image.
fn project(tag: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-picture-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = write_sample_project(&dir).unwrap();
    let top = dir.join(TOP);
    std::fs::remove_file(&top).unwrap();
    let note = format!("|RECORD=28|Location.X=600|Location.Y=200|Corner.X=900|Corner.Y=300|Text={text}|ShowBorder=T|IsSolid=T|AreaColor=16777215|TextColor=0|FontID=1|WordWrap=T|Color=128");
    let image = format!("|RECORD=30|Location.X=300|Location.Y=400|Corner.X=500|Corner.Y=600|EmbedImage=T|FileName={LOGO}");
    let records = [
        "|RECORD=15|Location.X=50|Location.Y=700|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=CHILDSHT",
        "|RECORD=32|OwnerIndex=1|Location.X=50|Location.Y=710|Text=Child",
        "|RECORD=33|OwnerIndex=1|Location.X=50|Location.Y=590|Text=Child.SchDoc",
        "|RECORD=27|LocationCount=2|X1=600|Y1=650|X2=800|Y2=650|Color=8388608|UniqueID=WIRESIGA",
        "|RECORD=25|Location.X=700|Location.Y=650|Text=SIG|Color=8388608",
        note.as_str(),
        image.as_str(),
    ];
    let logo = EmbeddedImage {
        file_name: LOGO.into(),
        bytes: png(),
    };
    write_schdoc_records_with_images(&top, &records, &[logo]).unwrap();
    prj
}

type Window = Harness<'static, TracetiumApp>;

fn window(prj: &Path) -> Window {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(TOP);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// The picture `get_image` makes of the window's view when it is asked for more pixels than the window has.
fn enlarged(h: &Window) -> (RgbImage, tr_render::View) {
    enlarged_of(h, TOP)
}

fn enlarged_of(h: &Window, doc: &str) -> (RgbImage, tr_render::View) {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().unwrap().sheet;
    let mut renderer = TileRenderer::new();
    let (png, _, view) = h
        .state()
        .with_images_of(doc, || renderer.sheet_picture(sheet, &p.views[doc], 2000))
        .unwrap();
    (image::load_from_memory(&png).unwrap().to_rgb8(), view)
}

fn differing(a: &RgbImage, b: &RgbImage) -> usize {
    assert_eq!(a.dimensions(), b.dimensions());
    a.pixels().zip(b.pixels()).filter(|(x, y)| x != y).count()
}

#[test]
fn an_enlarged_picture_shows_mentioned_names_and_images_and_changes_nothing() {
    let _serial = serial();
    let typed = enlarged(&window(&project("typed", TYPED))).0;
    let empty = enlarged(&window(&project("empty", " via  end"))).0;
    let mut h = window(&project("mentioned", MENTIONED));
    let shown = tr_render::sheet::image_texture(LOGO);
    let (first, view) = enlarged(&h);
    assert_eq!(differing(&first, &typed), 0, "as the typed text");
    assert!(differing(&typed, &empty) > 100, "the names are visible");
    for ((x, y), colour) in QUARTERS.into_iter().zip(COLOURS) {
        let at = view.to_screen(Point::mil(x, y));
        assert_eq!(first.get_pixel(at.x as u32, at.y as u32).0, colour);
    }
    // the window goes on with its own texture, and the next picture is the same
    assert!(shown.is_some());
    assert_eq!(tr_render::sheet::image_texture(LOGO), shown);
    h.run();
    assert_eq!(differing(&enlarged(&h).0, &first), 0);
}

/// The tile of the sheet `doc` that shows (`x`, `y`) mil, and the pixel there.
fn tile_pixel(out: &Path, doc: &str, x: f64, y: f64) -> [u8; 3] {
    let text = std::fs::read_to_string(out.join("design.json")).unwrap();
    let d: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut sheets = d["sheets"].as_array().unwrap().iter();
    let sheet = sheets.find(|s| s["document"] == doc).unwrap();
    let mil = |t: &serde_json::Value, k: &str| t[k].as_f64().unwrap();
    let mut tiles = sheet["tiles"].as_array().unwrap().iter();
    let t = tiles
        .find(|t| {
            (mil(t, "left_mil")..mil(t, "right_mil")).contains(&x)
                && (mil(t, "bottom_mil")..mil(t, "top_mil")).contains(&y)
        })
        .unwrap();
    let img = image::open(out.join(t["file"].as_str().unwrap())).unwrap();
    let px = |v: f64| (v * tr_mcp::tiles::TILE_DPI / 1000.0) as u32;
    let (px_x, px_y) = (px(x - mil(t, "left_mil")), px(mil(t, "top_mil") - y));
    img.to_rgb8().get_pixel(px_x, px_y).0
}

/// Every sheet tile of an export with its bytes, in name order.
fn tiles(out: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(out.join("sheets"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read(&p).unwrap())
        })
        .collect();
    all.sort();
    all
}

#[test]
fn exported_tiles_show_mentioned_names_and_images_without_a_window() {
    let _serial = serial();
    let export = |tag: &str, text: &str| {
        // as in a new process: no window has decoded the image
        tr_render::sheet::register_image_pixels(LOGO, 1, 1, vec![9, 9, 9, 255]);
        let prj = project(tag, text);
        let out = prj.with_file_name("export");
        tr_mcp::export::export_design(prj.to_str().unwrap(), &out).unwrap();
        out
    };
    let mentioned = export("tiles-mentioned", MENTIONED);
    let shown = tiles(&mentioned);
    assert!(shown == tiles(&export("tiles-typed", TYPED)), "as typed");
    assert!(shown != tiles(&export("tiles-empty", " via  end")));
    for ((x, y), colour) in QUARTERS.into_iter().zip(COLOURS) {
        assert_eq!(tile_pixel(&mentioned, TOP, x, y), colour, "at {x}, {y} mil");
    }
    // the export's names were its own: the painter resolves the mention to nothing again
    let text = tr_render::sheet::mention_text(MENTIONED);
    assert_eq!(text.trim(), "via  end");
}

/// The images of the sheets are kept by file name: each sheet still shows its own, in every export.
#[test]
fn exported_sheets_with_images_of_one_name_show_their_own() {
    let _serial = serial();
    let prj = project("tiles-one-name", TYPED);
    child_with_grey_image(&prj);
    let out = prj.with_file_name("export");
    for _ in 0..6 {
        tr_mcp::export::export_design(prj.to_str().unwrap(), &out).unwrap();
        for ((x, y), colour) in QUARTERS.into_iter().zip(COLOURS) {
            assert_eq!(tile_pixel(&out, TOP, x, y), colour);
            assert_eq!(tile_pixel(&out, "Child.SchDoc", x, y), GREY);
        }
    }
}

/// The MCP server goes on after a tool that panicked: what the picture had set for the thread is gone then.
#[test]
fn a_panic_while_painting_leaves_the_window_s_images_and_names() {
    use tr_render::sheet::{
        image_texture, mention_text, with_image_pixels, with_images, with_mentions,
    };
    let _serial = serial();
    let h = window(&project("panic", MENTIONED));
    let before = (image_texture(LOGO), mention_text(MENTIONED).to_string());
    assert!(before.0.is_some());
    let painting = std::panic::AssertUnwindSafe(|| {
        with_mentions(Default::default(), || {
            with_images(Vec::new(), || {
                with_image_pixels(|| {
                    assert_eq!(image_texture(LOGO), None);
                    panic!("in the painter");
                })
            })
        })
    });
    assert!(std::panic::catch_unwind(painting).is_err());
    let after = (image_texture(LOGO), mention_text(MENTIONED).to_string());
    assert_eq!(after, before);
    drop(h);
}

/// Width in pixels of the image the window has just drawn (the only one with a texture of a sheet).
fn drawn_width(h: &Window) -> Vec<usize> {
    fn walk(s: &egui::Shape, out: &mut Vec<egui::TextureId>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Mesh(m) => out.push(m.texture_id),
            egui::Shape::Rect(r) => out.extend(r.brush.as_ref().map(|b| b.fill_texture_id)),
            _ => {}
        }
    }
    let mut ids = Vec::new();
    for s in &h.output().shapes {
        walk(&s.shape, &mut ids);
    }
    let textures = h.ctx.tex_manager();
    let textures = textures.read();
    let metas = ids.iter().filter_map(|id| textures.meta(*id));
    let sheet_images = metas.filter(|m| m.name.starts_with("sheet-image:"));
    sheet_images.map(|m| m.size[0]).collect()
}

/// The window and the enlarged picture of a sheet show the sheet's own image, whichever sheet was opened last.
#[test]
fn the_window_and_its_enlarged_picture_show_the_image_of_their_own_sheet() {
    let _serial = serial();
    let prj = project("window-one-name", TYPED);
    child_with_grey_image(&prj);
    let mut h = window(&prj);
    for (doc, width, colours) in [
        ("Child.SchDoc", 1, [GREY; 4]),
        (TOP, 2, COLOURS),
        ("Child.SchDoc", 1, [GREY; 4]),
    ] {
        h.state_mut().open_document(doc);
        h.run();
        assert_eq!(drawn_width(&h), [width], "{doc} in the window");
        let (picture, view) = enlarged_of(&h, doc);
        for ((x, y), colour) in QUARTERS.into_iter().zip(colours) {
            let at = view.to_screen(Point::mil(x, y));
            let shown = picture.get_pixel(at.x as u32, at.y as u32).0;
            assert_eq!(shown, colour, "{doc} enlarged");
        }
        // the tool get_image asks for the same picture
        let job = ImageJob {
            doc: doc.into(),
            board: false,
            region: None,
            width: 2000,
            frames: 0,
        };
        let (_, png) = image_finish(h.state(), &job, &egui::ColorImage::default(), 1.0).unwrap();
        let answered = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(differing(&answered, &picture), 0, "{doc} by get_image");
    }
}

/// Smart PDF puts both images into the file, in the order of the sheets.
#[test]
fn smart_pdf_shows_the_image_of_each_sheet() {
    let _serial = serial();
    let prj = project("pdf-one-name", TYPED);
    child_with_grey_image(&prj);
    let mut h = window(&prj);
    let pdf = h.state_mut().smart_pdf_now().expect("written");
    let bytes = std::fs::read(pdf).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    let widths: Vec<&str> = text
        .split("/Subtype /Image /Width ")
        .skip(1)
        .filter(|s| s.lines().next().is_some_and(|l| l.contains("/DeviceRGB")))
        .map(|s| s.split(' ').next().unwrap())
        .collect();
    assert_eq!(widths, ["2", "1"]);
}

/// An image the program cannot decode is a frame, not the image of that name from another sheet. The sheet read again
/// from a changed file shows the new image.
#[test]
fn an_unreadable_image_stays_a_frame_and_a_sheet_read_again_shows_its_new_image() {
    let _serial = serial();
    let child = "Child.SchDoc";
    let prj = project("window-unreadable", TYPED);
    child_with_image(&prj, b"no picture".to_vec());
    let mut h = window(&prj);
    assert_eq!(drawn_width(&h), [2], "the top sheet has its image");
    h.state_mut().open_document(child);
    h.run();
    assert!(drawn_width(&h).is_empty(), "a frame in the window");
    h.state().with_images_of(child, || {
        let texture = tr_render::sheet::with_image_pixels(|| tr_render::sheet::image_texture(LOGO));
        assert_eq!(texture, None, "a frame in outputs");
    });

    h.state_mut().open_document(TOP);
    let p = h.state_mut().project.as_mut().unwrap();
    p.sheets.remove(child);
    child_with_grey_image(&prj);
    h.run();
    h.state_mut().open_document(child);
    h.run();
    h.run();
    assert_eq!(drawn_width(&h), [1], "the image of the changed file");
}

/// The child sheet with `records` and no embedded image.
fn child_with_records(prj: &Path, records: &[&str]) {
    let child = prj.with_file_name("Child.SchDoc");
    std::fs::remove_file(&child).unwrap();
    write_schdoc_records_with_images(&child, records, &[]).unwrap();
}

/// A picture beside the sheet that the sheet only names is drawn, and with Keep Aspect its frame takes the picture's
/// proportions (measured: 600 x 600 mil becomes 900 x 600 for a 3 : 2 picture). Opening changes nothing on disk and
/// marks nothing as changed; the next save writes the new corner.
#[test]
fn a_picture_beside_the_sheet_is_drawn_and_its_frame_keeps_the_aspect() {
    let _serial = serial();
    let child = "Child.SchDoc";
    let prj = project("linked", TYPED);
    let dir = prj.parent().unwrap();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let picture = RgbImage::from_pixel(3, 2, image::Rgb(GREY));
    picture.save(dir.join("grey.png")).unwrap();
    // a GIF of 1 x 1 white pixel
    let gif = b"GIF89a\x01\0\x01\0\x80\0\0\xff\xff\xff\0\0\0!\xf9\x04\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    std::fs::write(dir.join("sub").join("dot.gif"), gif).unwrap();
    child_with_records(
        &prj,
        &[
            "|RECORD=30|Location.X=300|Location.Y=400|Corner.X=360|Corner.Y=460|KeepAspect=T|FileName=grey.png",
            "|RECORD=30|Location.X=500|Location.Y=400|Corner.X=560|Corner.Y=430|FileName=sub\\dot.gif",
        ],
    );
    let on_disk = std::fs::read(dir.join(child)).unwrap();
    let mut h = window(&prj);
    h.state_mut().open_document(child);
    h.run();
    assert_eq!(drawn_width(&h), [3, 1]);
    // in the frame of the file the point at 3 850 mil has no picture
    let (picture, view) = enlarged_of(&h, child);
    let at = view.to_screen(Point::mil(3850.0, 4300.0));
    assert_eq!(picture.get_pixel(at.x as u32, at.y as u32).0, GREY);
    let out = dir.join("export");
    tr_mcp::export::export_design(prj.to_str().unwrap(), &out).unwrap();
    assert_eq!(tile_pixel(&out, child, 3850.0, 4300.0), GREY);

    let p = h.state_mut().project.as_mut().unwrap();
    assert!(!p.is_dirty(child));
    let corners = |s: &tr_model::sch::Sheet| -> Vec<Point> {
        s.objects.iter().filter_map(|o| o.corner).collect()
    };
    let want = [Point::mil(3900.0, 4600.0), Point::mil(5600.0, 4300.0)];
    assert_eq!(corners(&p.sheets[child].as_ref().unwrap().sheet), want);
    assert_eq!(std::fs::read(dir.join(child)).unwrap(), on_disk);
    p.save(child).unwrap();
    let saved = tr_io_refeda::schdoc::read_schdoc(&dir.join(child)).unwrap();
    assert_eq!(corners(&saved), want);
}

/// A picture that is not there and a TIFF are a text in the window, in outputs and in tiles; a damaged one is a frame
/// and is named in Messages.
#[test]
fn a_missing_picture_and_a_tiff_are_texts_everywhere() {
    let _serial = serial();
    let child = "Child.SchDoc";
    let prj = project("missing", TYPED);
    std::fs::write(prj.with_file_name("scan.tif"), b"II*\0").unwrap();
    std::fs::write(prj.with_file_name("broken.png"), b"no picture").unwrap();
    child_with_records(
        &prj,
        &[
            "|RECORD=30|Location.X=100|Location.Y=100|Corner.X=500|Corner.Y=200|EmbedImage=T|KeepAspect=T|FileName=none.png",
            "|RECORD=30|Location.X=100|Location.Y=300|Corner.X=500|Corner.Y=400|FileName=scan.tif",
            "|RECORD=30|Location.X=100|Location.Y=500|Corner.X=500|Corner.Y=600|FileName=broken.png",
        ],
    );
    let mut h = window(&prj);
    h.state_mut().open_document(child);
    h.run();
    let mut texts = Vec::new();
    for s in &h.output().shapes {
        if let egui::Shape::Text(t) = &s.shape {
            texts.push(t.galley.text().to_string());
        }
    }
    for want in [
        "Cannot open file none.png. File does not exist.",
        "Unsupported image format .tif",
    ] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    let messages = h.state().messages.join("\n");
    assert!(
        messages.contains("broken.png: the picture cannot be read"),
        "{messages}"
    );
    assert!(!messages.contains("none.png"), "{messages}");
    // a tile of the export has ink where the text stands: the first line of a frame 1 000 mil high at y 1 000 mil
    let out = prj.with_file_name("export");
    tr_mcp::export::export_design(prj.to_str().unwrap(), &out).unwrap();
    let dark = |y: f64| {
        let row = (0..200).map(|i| tile_pixel(&out, child, 1000.0 + 10.0 * i as f64, y));
        row.filter(|p| p.iter().all(|c| *c < 128)).count()
    };
    assert!(dark(1950.0) > 5, "the text of the missing picture");
    assert_eq!(dark(1500.0), 0, "nothing below it");
}
