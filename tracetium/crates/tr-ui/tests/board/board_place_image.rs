//! Place › Image… (Q-504) on a board: the window reads a picture, shows the regions, a click places them as one undo
//! step; the saved board and the Gerber file hold what the preview showed.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::units::{mil, mm, Point};
use tr_model::{Layer, RegionKind, Side};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
type App = Harness<'static, TracetiumApp>;

fn start(prj: &Path, doc: &str) -> App {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn folder(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "tr-ui-place-image-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn harness(tag: &str) -> (App, PathBuf) {
    let dir = folder(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (start(&prj, DOC), dir)
}

fn lb<'a>(h: &'a mut App, doc: &str) -> &'a mut tr_ui::project::LoadedBoard {
    match h.state_mut().project.as_mut().unwrap().boards.get_mut(doc) {
        Some(Ok(lb)) => lb,
        _ => panic!("board"),
    }
}

/// A picture without any symmetry: a ring with a dot in it at the upper left, a bar below it.
fn logo(path: &Path) {
    let img = image::GrayImage::from_fn(400, 200, |x, y| {
        let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let r = (x - 80.0).hypot(y - 80.0);
        let bar = (150.0..380.0).contains(&x) && (150.0..180.0).contains(&y);
        image::Luma([if r < 20.0 || (40.0..70.0).contains(&r) || bar {
            0
        } else {
            255
        }])
    });
    img.save(path).unwrap();
}

fn open_window(h: &mut App) {
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Image…").click();
    h.run();
}

fn open_picture(h: &mut App, path: &Path) {
    h.state_mut().place_image.as_mut().unwrap().path = path.to_string_lossy().into_owned();
    h.run();
    h.get_by_label("Open").click();
    h.run();
    h.run();
}

fn press_place(h: &mut App) {
    h.get_by_label("Place on Board").click();
    h.run();
}

fn click_at(h: &mut App, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.run();
}

fn click(h: &mut App, doc: &str, q: Point) {
    let view = *h.state().project.as_ref().unwrap().views.get(doc).unwrap();
    click_at(h, view.to_screen(q));
}

/// Choose `name` in the Layer list of the window.
fn choose_layer(h: &mut App, name: &str) {
    let at = h
        .query_all(by().role(Role::ComboBox))
        .filter(|n| n.value().is_some_and(|v| v.contains("Overlay")))
        .map(|n| n.rect().center())
        .next()
        .expect("the layer list of the window");
    click_at(h, at);
    let at = h
        .get_all_by_label(name)
        .map(|n| n.rect().center())
        .next_back()
        .unwrap();
    click_at(h, at);
}

/// Region statements of a Gerber file as rings in nm, read by a few lines of their own: `G36` … `G37` with straight
/// `D01` moves (4.6 format, mm). The bridge to a hole is drawn twice and so counts for nothing in an even-odd fill.
fn gerber_regions(text: &str) -> Vec<Vec<(f64, f64)>> {
    assert!(text.contains("%MOMM*%") && text.contains("%FSLAX46Y46*%"));
    assert!(!text.contains("%LPC*%"));
    let (mut out, mut ring, mut at) = (Vec::new(), None::<Vec<(f64, f64)>>, (0.0, 0.0));
    for line in text.lines() {
        match line {
            "G36*" => ring = Some(Vec::new()),
            "G37*" => out.extend(ring.take()),
            _ => {}
        }
        let Some(r) = ring
            .as_mut()
            .filter(|_| line.ends_with("D01*") || line.ends_with("D02*"))
        else {
            continue;
        };
        let body = &line[..line.len() - 4];
        let (x, y) = match body.split_once('Y') {
            Some((x, y)) => (x, Some(y)),
            None => (body, None),
        };
        if let Some(v) = x.strip_prefix('X').filter(|v| !v.is_empty()) {
            at.0 = v.parse().unwrap();
        }
        if let Some(v) = y {
            at.1 = v.parse().unwrap();
        }
        r.push(at);
    }
    out
}

fn inside(ring: &[(f64, f64)], p: (f64, f64)) -> bool {
    let mut odd = false;
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        if (a.1 > p.1) != (b.1 > p.1) {
            odd ^= p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
        }
    }
    odd
}

/// The whole command on the bottom overlay: mirrored from the start, one undo step, saved and read back equal, and the
/// Gerber file covers the pixels of the preview.
#[test]
fn a_picture_goes_to_the_bottom_overlay_as_the_preview_shows_it() {
    let (mut h, dir) = harness("bottom");
    logo(&dir.join("logo.png"));
    open_window(&mut h);
    let w = h.state().place_image.as_ref().unwrap();
    assert_eq!(
        w.layer,
        Layer::Overlay(Side::Top),
        "copper is current: its overlay"
    );
    assert!(!w.options.mirror);
    assert_eq!(w.blocked().as_deref(), Some("Open a picture first"));
    open_picture(&mut h, &dir.join("logo.png"));
    let _ = h.get_by_label_contains("3 regions, 1 hole, ");
    choose_layer(&mut h, "Bottom Overlay");
    let w = h.state().place_image.as_ref().unwrap();
    assert_eq!(w.layer, Layer::Overlay(Side::Bottom));
    assert!(w.options.mirror, "read from below");
    let art = w.art().unwrap().clone();
    assert_eq!((art.width, art.height), (mm(20.0), mm(10.0)));
    press_place(&mut h);
    assert!(h.state().place_image.is_none());
    assert!(matches!(h.state().tool, Some(Tool::BoardImage(_))));
    let before = lb(&mut h, DOC).board().clone();
    let depth = lb(&mut h, DOC).ed.undo_depth();

    let at = pt(1000.0, 800.0);
    click(&mut h, DOC, at);
    assert!(h.state().tool.is_none(), "one picture per command");
    assert_eq!(lb(&mut h, DOC).ed.undo_depth(), depth + 1);
    let after = lb(&mut h, DOC).board().clone();
    let new: Vec<_> = after
        .regions()
        .iter()
        .filter(|r| before.region(r.id).is_none())
        .collect();
    assert_eq!(new.len(), 3);
    assert!(new.iter().all(|r| {
        r.layer == Layer::Overlay(Side::Bottom) && r.kind == RegionKind::Copper && r.net.is_none()
    }));
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m == "Place Image: 3 regions on Bottom Overlay"),
        "{:?}",
        h.state().messages
    );

    // the Gerber file against the preview, pixel by pixel
    let (ink, paper) = (egui::Color32::BLACK, egui::Color32::WHITE);
    let seen = tr_ui::place_image::preview(&art, 509, ink, paper);
    assert_eq!(seen.size, [509, 255]);
    let mut img = tr_out::image::layer_image(&after, tr_out::image::OutLayer::Silk(Side::Bottom));
    let text = tr_out::gerber::write_gerber(&mut img, &after, &Default::default());
    let rings = gerber_regions(&String::from_utf8(text).unwrap());
    assert_eq!(rings.len(), 3);
    let middle = new_middle(&new, &art);
    let nm = |v: tr_model::Coord| v as f64 / tr_model::units::UNITS_PER_NM as f64;
    // a prime number of pixels: no edge of the picture runs along their middles
    let step = 20e6 / 509.0;
    let (mut black, mut wrong) = (0, 0);
    for y in 0..255 {
        for x in 0..509 {
            let p = (
                nm(middle.x) + (f64::from(x) + 0.5) * step - 10e6,
                nm(middle.y) + 5e6 - (f64::from(y) + 0.5) * step,
            );
            let there = rings.iter().any(|r| inside(r, p));
            let shown = seen.pixels[(y * 509 + x) as usize] == ink;
            black += usize::from(shown);
            wrong += usize::from(there != shown);
        }
    }
    assert!(black > 10_000, "{black}");
    assert!(wrong <= 1, "{wrong} pixels differ");

    let ed = &mut lb(&mut h, DOC).ed;
    assert_eq!(ed.undo_label(), Some("Place Image"));
    assert!(ed.undo());
    let undone = lb(&mut h, DOC).board().clone();
    assert!(
        undone.regions() == before.regions(),
        "undo takes all of them away"
    );
    assert!(lb(&mut h, DOC).ed.redo());

    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &after),
        None
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Where the middle of the picture is: from the box of the placed regions and the box of the areas.
fn new_middle(new: &[&tr_model::Region], art: &tr_ui::place_image::trace::Art) -> Point {
    let left = |p: &mut dyn Iterator<Item = Point>| {
        p.fold((i64::MAX, i64::MAX), |m, p| (m.0.min(p.x), m.1.min(p.y)))
    };
    let on_board = left(
        &mut new
            .iter()
            .flat_map(|r| r.shape.outer.vertices.iter().map(|v| v.p)),
    );
    let of_art = left(&mut art.rings().flatten().copied());
    Point::new(on_board.0 - of_art.0, on_board.1 - of_art.1)
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// Copper: the window says that the picture conducts and has no net, so does the message. Space turns by 90°.
#[test]
fn on_copper_the_window_warns_and_space_turns() {
    let (mut h, dir) = harness("copper");
    logo(&dir.join("logo.bmp"));
    open_window(&mut h);
    open_picture(&mut h, &dir.join("logo.bmp"));
    let warning = "conductive object without a net";
    assert!(h.query_by_label_contains(warning).is_none());
    choose_layer(&mut h, "Bottom Layer");
    let _ = h.get_by_label_contains(warning);
    assert!(h.state().place_image.as_ref().unwrap().options.mirror);
    press_place(&mut h);
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(pt(1000.0, 800.0)));
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    let n = lb(&mut h, DOC).board().regions().len();
    click(&mut h, DOC, pt(1000.0, 800.0));
    let b = lb(&mut h, DOC).board();
    assert_eq!(b.regions().len(), n + 3);
    let bar = b
        .regions()
        .iter()
        .filter(|r| r.layer == Layer::Copper(1) && r.net.is_none())
        .map(|r| r.shape.outer.bbox())
        .max_by_key(|r| r.height())
        .unwrap();
    assert!(bar.height() > 5 * bar.width(), "the bar stands: {bar:?}");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("conductive, without a net")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing is placed: Esc in the tool, a damaged file, a picture that has nothing left, one with too many regions.
#[test]
fn what_cannot_be_placed_is_said() {
    let (mut h, dir) = harness("refused");
    logo(&dir.join("logo.jpg"));
    let depth = lb(&mut h, DOC).ed.undo_depth();
    open_window(&mut h);
    open_picture(&mut h, &dir.join("missing.png"));
    let _ = h.get_by_label_contains("missing.png: ");
    let bytes = std::fs::read(dir.join("logo.jpg")).unwrap();
    std::fs::write(dir.join("cut.jpg"), &bytes[..60]).unwrap();
    open_picture(&mut h, &dir.join("cut.jpg"));
    let _ = h.get_by_label_contains("cut.jpg: the picture is damaged");
    assert!(h.state().place_image.as_ref().unwrap().blocked().is_some());

    open_picture(&mut h, &dir.join("logo.jpg"));
    let w = h.state_mut().place_image.as_mut().unwrap();
    assert_eq!(w.blocked(), None);
    w.options.min_line = mm(6.0);
    h.run();
    let _ = h.get_by_label_contains("Nothing is left of the picture");
    h.state_mut().place_image.as_mut().unwrap().options.width = mm(5_000.0);
    h.run();
    let why = h.state().place_image.as_ref().unwrap().blocked().unwrap();
    assert!(why.contains("Width and height"), "{why}");

    let dots = image::GrayImage::from_fn(300, 300, |x, y| {
        image::Luma([if x % 4 < 2 && y % 4 < 2 { 0 } else { 255 }])
    });
    dots.save(dir.join("dots.png")).unwrap();
    let w = h.state_mut().place_image.as_mut().unwrap();
    (w.options.min_line, w.options.width) = (0, mm(30.0));
    open_picture(&mut h, &dir.join("dots.png"));
    let _ = h.get_by_label_contains("5625 regions with ");

    open_picture(&mut h, &dir.join("logo.jpg"));
    press_place(&mut h);
    assert!(matches!(h.state().tool, Some(Tool::BoardImage(_))));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(pt(1000.0, 800.0)));
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    assert_eq!(lb(&mut h, DOC).ed.undo_depth(), depth);
    // without a board in front the command is off and says why
    h.state_mut().open_document("Top.SchDoc");
    h.run();
    h.get_by_label("Place").click();
    h.run();
    assert!(
        h.query_by_label("Image…").is_none()
            || h.get_by_label("Image…").accesskit_node().is_disabled()
    );
    assert_eq!(
        h.state().place_image_refused().as_deref(),
        Some("Open a board first")
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A KiCad board has no filled shape with holes: the ring comes in pieces, and the board is saved with them.
#[test]
fn a_kicad_board_gets_pieces_without_holes() {
    const KDOC: &str = "demo.kicad_pcb";
    let dir = folder("kicad");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::write(dir.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    std::fs::write(dir.join(KDOC), lf(src.join("board7/board.kicad_pcb"))).unwrap();
    let pro = dir.join("demo.kicad_pro");
    std::fs::write(
        &pro,
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut h = start(&pro, KDOC);
    logo(&dir.join("logo.png"));
    open_window(&mut h);
    open_picture(&mut h, &dir.join("logo.png"));
    let _ = h.get_by_label_contains(" regions, 0 holes, ");
    let n = h
        .state()
        .place_image
        .as_ref()
        .unwrap()
        .art()
        .unwrap()
        .areas
        .len();
    assert!(n > 3);
    press_place(&mut h);
    let middle = lb(&mut h, KDOC).board().outline().bbox().center();
    let regions = lb(&mut h, KDOC).board().regions().len();
    click(&mut h, KDOC, middle);
    assert_eq!(lb(&mut h, KDOC).board().regions().len(), regions + n);
    let text = h.state_mut().project.as_mut().unwrap().kicad_text(KDOC);
    let text = text.expect("the board can be written");
    assert!(text.0.matches("(gr_poly").count() >= n);
    let _ = std::fs::remove_dir_all(dir);
}
