//! File › Import › DXF…: the menu and its reasons, the window, one undo step, the board shape, the saved file. The
//! reading and placing of a drawing is tested in `tr-io-dxf`; the drawings here are written by hand.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_io_dxf::{Place, Target};
use tr_model::units::{mm, to_mm, Point};
use tr_model::{Board, Layer, Side};
use tr_ui::import_dxf::LABEL;
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const BOARD: &str = "Demo.PcbDoc";
const SHEET: &str = "Child.SchDoc";

/// 50 × 40 mm with a hole of 6 mm, a line, a wide arc, a text and a block, in millimetres.
const DRAWING: &str = "0 SECTION|2 HEADER|9 $INSUNITS|70 4|0 ENDSEC|0 SECTION|2 ENTITIES|\
0 LWPOLYLINE|8 Outline|90 4|70 1|10 10|20 10|10 60|20 10|10 60|20 50|10 10|20 50|\
0 CIRCLE|8 Outline|10 20|20 20|40 3|\
0 LINE|8 DIM|10 10|20 5|11 60|21 5|\
0 LWPOLYLINE|8 Top Overlay|90 2|70 0|43 0.3|10 30|20 30|42 1|10 40|20 30|\
0 TEXT|8 DIM|10 30|20 2|40 1.5|1 50|\
0 INSERT|8 DIM|2 FRAME|10 0|20 0|\
0 ENDSEC|0 EOF";

fn write(dir: &Path, name: &str, drawing: &str) -> PathBuf {
    let text: String = drawing
        .split('|')
        .map(|p| {
            let (c, v) = p.split_once(' ').unwrap();
            format!("{c}\n{v}\n")
        })
        .collect();
    let f = dir.join(name);
    std::fs::write(&f, text).unwrap();
    f
}

fn harness(prj: &Path, doc: &str) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn sample(tag: &str, doc: &str) -> (H, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-dxf-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (harness(&prj, doc), dir)
}

fn board<'a>(h: &'a H, doc: &str) -> &'a Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[doc].as_ref().unwrap().board()
}

fn menu(h: &mut H) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Import ⏵").click();
    h.run();
}

/// The window with `file` read, from the menu on.
fn window(h: &mut H, file: &Path) {
    menu(h);
    h.get_by_label("DXF…").click();
    h.run();
    let label = "DXF file";
    let field = h
        .get_all_by_label(label)
        .find(|n| n.accesskit_node().is_text_input());
    field.unwrap().focus();
    h.run();
    field_text(h, &file.to_string_lossy());
    h.get_by_label("Read").click();
    h.run();
}

fn field_text(h: &mut H, text: &str) {
    h.event(egui::Event::Text(text.to_string()));
    h.run();
}

fn said(h: &H, part: &str) -> bool {
    h.state().messages.iter().any(|m| m.contains(part))
}

#[test]
fn the_menu_names_the_reason_where_no_board_is_in_front() {
    let (mut h, _) = sample("sheet", SHEET);
    menu(&mut h);
    assert!(h.get_by_label("DXF…").accesskit_node().is_disabled());
    let why = h.state().import_dxf_refused().unwrap();
    assert!(why.starts_with("Open a board document first"), "{why}");
    h.state_mut().import_dxf_open();
    assert!(h.state().import_dxf.window.is_none() && said(&h, why));
}

#[test]
fn a_drawing_comes_to_the_board_in_one_undo_step() {
    let (mut h, dir) = sample("import", BOARD);
    let before = board(&h, BOARD).clone();
    window(&mut h, &write(&dir, "drawing.dxf", DRAWING));
    let w = h.state().import_dxf.window.as_ref().unwrap();
    assert_eq!(w.error, None);
    // the outline by its name, the layer of the same name, the first mechanical layer for the rest
    let mechanical = before.stackup().mechanical.first().map_or(1, |m| m.0);
    assert_eq!(
        w.targets,
        [
            Target::BoardShape,
            Target::Layer(Layer::Mechanical(mechanical)),
            Target::Layer(Layer::Overlay(Side::Top)),
        ]
    );
    h.get_by_label("Size on the board: 50.00 × 48.00 mm");
    h.get_by_label("Imports the board shape with 1 board cutout, 1 line, 1 arc, 1 text.");
    h.get_by_label("Not imported: blocks: 1.");
    h.get_by_label("Import").click();
    h.run();
    assert!(h.state().import_dxf.window.is_none());

    let o = before.origin();
    let b = board(&h, BOARD);
    let near = |p: Point, x: f64, y: f64| (p - o - Point::mm(x, y)).len() < 600.0;
    let size = b.outline().bbox();
    assert!(near(size.min, 10.0, 10.0) && near(size.max, 60.0, 50.0));
    let cutouts: Vec<_> = b.board_cutouts().map(|(_, c)| c.bbox()).collect();
    assert_eq!(cutouts.len(), 1);
    let middle = cutouts[0].min + cutouts[0].max - o - o;
    assert!((middle - Point::mm(40.0, 40.0)).len() < mm(0.004) as f64);
    assert!((to_mm(cutouts[0].width()) - 6.0).abs() < 0.004);
    let t = b.tracks().iter().last().unwrap();
    assert!(near(t.start, 10.0, 5.0) && near(t.end, 60.0, 5.0));
    assert_eq!(t.width, tr_model::units::mil(10.0));
    let a = b.arcs().iter().last().unwrap();
    assert!(near(a.center, 35.0, 30.0) && a.layer == Layer::Overlay(Side::Top));
    assert!((a.width - mm(0.3)).abs() <= 254);
    assert_eq!(b.texts().iter().last().unwrap().text, "50");
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(
        p.board_selection[BOARD].len(),
        3,
        "the new objects are selected"
    );
    assert!(said(
        &h,
        "Import DXF: the board shape with 1 board cutout, 1 line, 1 arc, 1 text from drawing.dxf."
    ));
    assert!(said(&h, "Import DXF: not imported – blocks: 1."));

    let ed = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(BOARD)
        .unwrap();
    assert_eq!(ed.undo_label(), Some(LABEL));
    assert!(ed.undo());
    assert_eq!(ed.board.outline(), before.outline());
    assert_eq!(ed.board.tracks().len(), before.tracks().len());
    assert_eq!(
        ed.board.board_cutouts().count(),
        before.board_cutouts().count()
    );
    assert!(!ed.is_dirty(), "one step");
}

#[test]
fn an_imported_drawing_is_in_the_saved_board() {
    let (mut h, dir) = sample("save", BOARD);
    window(&mut h, &write(&dir, "drawing.dxf", DRAWING));
    // to every kind of layer that is offered, one after the other
    let layers = [
        Layer::Copper(0),
        Layer::Overlay(Side::Bottom),
        Layer::Paste(Side::Top),
        Layer::SolderMask(Side::Bottom),
    ];
    for (i, l) in layers.into_iter().enumerate() {
        if i > 0 {
            window(&mut h, &dir.join("drawing.dxf"));
        }
        let w = h.state_mut().import_dxf.window.as_mut().unwrap();
        w.targets[1] = Target::Layer(l);
        w.targets[2] = Target::Layer(l);
        h.run();
        h.get_by_label("Import").click();
        h.run();
    }
    let now = board(&h, BOARD).clone();
    // the shape came four times, its cutout stays one
    assert_eq!(now.board_cutouts().count(), 1);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(BOARD)
        .unwrap();
    let h = harness(&dir.join("Demo.PrjPcb"), BOARD);
    let read = board(&h, BOARD);
    assert_eq!(
        read.outline().normalised().ccw(),
        now.outline().normalised().ccw()
    );
    assert_eq!(read.board_cutouts().count(), 1);
    for l in layers {
        let on = |b: &Board| {
            let t: Vec<_> = b
                .tracks()
                .iter()
                .filter(|t| t.layer == l)
                .map(|t| (t.start, t.end, t.width))
                .collect();
            let a: Vec<_> = b
                .arcs()
                .iter()
                .filter(|a| a.layer == l)
                .map(|a| (a.center, a.radius, a.width))
                .collect();
            let x: Vec<_> = b
                .texts()
                .iter()
                .filter(|x| x.layer == l)
                .map(|x| (x.position, x.height, x.text.clone()))
                .collect();
            (t, a, x)
        };
        let (got, want) = (on(read), on(&now));
        assert!(!want.0.is_empty() && !want.1.is_empty());
        assert_eq!(got, want, "{l:?}");
    }
}

#[test]
fn unit_scale_and_place_are_typed_in_the_window() {
    let (mut h, dir) = sample("place", BOARD);
    // no unit in the file
    let bare = DRAWING.replace("|9 $INSUNITS|70 4", "");
    window(&mut h, &write(&dir, "bare.dxf", &bare));
    h.get_by_label("The file names no unit: compare the size below.");
    h.get_by_label("its lower left corner").click();
    h.run();
    let w = h.state_mut().import_dxf.window.as_mut().unwrap();
    assert_eq!(w.place, Place::LowerLeft);
    w.unit = tr_io_dxf::Unit::Inch;
    w.scale = "0,1".into();
    (w.x, w.y) = ("10mm".into(), "-5 mm".into());
    h.run();
    h.get_by_label("Size on the board: 127.00 × 121.92 mm");
    // a wrong value keeps the button off, with the reason
    h.state_mut().import_dxf.window.as_mut().unwrap().scale = "0".into();
    h.run();
    assert!(h.get_by_label("Import").accesskit_node().is_disabled());
    h.get_by_label("Scale: type a number above 0, e.g. 1 or 0.5");
    h.state_mut().import_dxf.window.as_mut().unwrap().scale = "0.1".into();
    h.run();
    h.get_by_label("Import").click();
    h.run();
    let b = board(&h, BOARD);
    let r = b.outline().bbox();
    let low = r.min - b.origin();
    // 0.2 inch · 0.1 · 25.4 … the text at 2 is above the lowest corner of the lines, the line at y = 5
    assert!((to_mm(low.x) - 10.0).abs() < 1e-4, "{low:?}");
    assert!((to_mm(low.y) - (-5.0 + 5.0 * 2.54)).abs() < 1e-4, "{low:?}");
    assert!((to_mm(r.width()) - 127.0).abs() < 1e-4);
}

#[test]
fn an_open_outline_and_a_wrong_file_say_what_is_wrong() {
    let (mut h, dir) = sample("wrong", BOARD);
    let open = "0 SECTION|2 ENTITIES|0 LINE|8 Outline|10 0|20 0|11 9|21 0|0 LINE|8 Outline|10 9|20 0|11 9|21 9|0 ENDSEC|0 EOF";
    window(&mut h, &write(&dir, "open.dxf", open));
    let w = h.state().import_dxf.window.as_ref().unwrap();
    assert_eq!(w.targets, [Target::BoardShape]);
    assert!(h.get_by_label("Import").accesskit_node().is_disabled());
    h.get_by_label_contains("The outline for the board shape is open");
    // nothing chosen
    h.state_mut().import_dxf.window.as_mut().unwrap().targets[0] = Target::None;
    h.run();
    h.get_by_label_contains("There is nothing to import");
    // no drawing: the window stays and says why
    std::fs::write(dir.join("no.dxf"), "AC1032").unwrap();
    h.state_mut().import_dxf_read(&dir.join("no.dxf"));
    h.run();
    h.get_by_label_contains("This is a DWG drawing");
    assert!(h.get_by_label("Import").accesskit_node().is_disabled());
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().import_dxf.window.is_none());
    assert!(!h.state().project.as_ref().unwrap().is_dirty(BOARD));
}

#[test]
fn the_window_goes_with_its_board() {
    let (mut h, dir) = sample("gone", BOARD);
    window(&mut h, &write(&dir, "drawing.dxf", DRAWING));
    let other = std::env::temp_dir().join(format!("tr-ui-dxf-other-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&other).unwrap();
    h.state_mut().open_project(&prj).unwrap();
    h.run();
    assert!(h.state().import_dxf.window.is_none());
}

/// On a board of the other format the drawing is saved too: its lines, arcs and texts as graphics of the file.
#[test]
fn a_kicad_board_keeps_an_imported_drawing() {
    const PCB: &str = "board.kicad_pcb";
    let dir = std::env::temp_dir().join(format!("tr-ui-dxf-kicad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/board7");
    let text = std::fs::read_to_string(src.join(PCB)).unwrap();
    std::fs::write(dir.join(PCB), text.replace("\r\n", "\n")).unwrap();
    let prj = dir.join("board.kicad_pro");
    std::fs::write(
        &prj,
        "{\n  \"meta\": {\n    \"filename\": \"board.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut h = harness(&prj, PCB);
    let before = board(&h, PCB).clone();
    window(&mut h, &write(&dir, "drawing.dxf", DRAWING));
    let w = h.state_mut().import_dxf.window.as_mut().unwrap();
    // the writer of this format leaves a changed board shape out, so it is not offered
    assert!(!w.targets.contains(&Target::BoardShape));
    w.targets = vec![Target::Layer(Layer::Overlay(Side::Top)); 3];
    h.run();
    h.get_by_label("Import").click();
    h.run();
    let now = board(&h, PCB).clone();
    assert_eq!(now.tracks().len(), before.tracks().len() + 5);
    assert_eq!(now.arcs().len(), before.arcs().len() + 2);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(PCB)
        .unwrap();
    let h = harness(&prj, PCB);
    let read = board(&h, PCB);
    assert_eq!(
        (read.tracks().len(), read.arcs().len(), read.texts().len()),
        (now.tracks().len(), now.arcs().len(), now.texts().len())
    );
}
