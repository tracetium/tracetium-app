//! QUEUE Q-493 – Design › Make PCB Library: the library holds every different footprint of the board once, a footprint
//! placed from it where a component stands has the same copper, mask, paste and holes, an existing file is replaced
//! only by the button that says so, and the board stays as it is.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::{Board, Component, Point, Side};
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const LIBRARY: &str = "Demo.PcbLib";

fn project(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-make-pcblib-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn opened(prj: &std::path::Path) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(BOARD);
    app
}

fn window(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

fn board(app: &TracetiumApp) -> &Board {
    &app.project.as_ref().unwrap().boards[BOARD]
        .as_ref()
        .unwrap()
        .ed
        .board
}

/// Copper, mask, paste and hole of every pad of `c`, and its other copper and silk, without the nets.
fn seen(b: &Board, c: &Component) -> Vec<String> {
    let mut v: Vec<String> = (b.pads().iter())
        .filter(|p| p.component == Some(c.id))
        .map(|p| {
            let place = (p.position, p.rotation.rem_euclid(360.0));
            let openings = (p.solder_mask, p.paste_mask);
            format!(
                "{} {place:?} {:?} {:?} {openings:?}",
                p.name, p.stack, p.hole
            )
        })
        .collect();
    let tracks = b.tracks().iter().filter(|t| t.component == Some(c.id));
    v.extend(tracks.map(|t| {
        let mut ends = [t.start, t.end];
        ends.sort_by_key(|p| (p.x, p.y));
        format!("{ends:?} {} {:?}", t.width, t.layer)
    }));
    v.sort();
    v
}

#[test]
fn a_footprint_placed_from_the_new_library_is_the_one_of_the_board() {
    let prj = project("same");
    let file = prj.with_file_name(LIBRARY);
    let mut app = opened(&prj);
    // R1 on the bottom side and turned, not saved: the library is made of what the editor shows
    let p = app.project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    let r1 = (ed.board.components().iter())
        .find(|c| c.designator == "R1")
        .unwrap()
        .id;
    ed.flip_by(&[r1.into()], "Flip");
    ed.rotate_by(&[r1.into()], 90.0, "Rotate");
    let before = board(&app).clone();
    let on_disk = std::fs::read(prj.with_file_name(BOARD)).unwrap();

    let mut h = window(app);
    click(&mut h, "Design");
    click(&mut h, "Make PCB Library…");
    click(&mut h, "Make Library");
    let app = h.state_mut();
    assert!(app.make_pcblib.is_none());
    let said = format!(
        "Make PCB Library: 2 footprints from 2 components of {BOARD} in {}",
        file.display()
    );
    let lines = app
        .messages
        .iter()
        .filter(|m| m.contains("Make PCB Library"));
    assert_eq!(lines.collect::<Vec<_>>(), [&said]);
    assert_eq!(app.active_doc.as_deref(), Some(LIBRARY));
    let listed = String::from_utf8(std::fs::read(&prj).unwrap()).unwrap();
    assert!(listed.contains("DocumentPath=Demo.PcbLib"));
    // the board: neither the open one nor its file changed
    assert!(app.project.as_ref().unwrap().is_dirty(BOARD));
    assert_eq!(board(app), &before);
    assert_eq!(std::fs::read(prj.with_file_name(BOARD)).unwrap(), on_disk);

    // placed at the origin at 0° on the top side, turned over and turned to where R1 stands: the same objects
    let lib = tr_io_refeda::pcblib::read_pcblib(&file).unwrap();
    assert_eq!(lib.len(), 2);
    assert_eq!(before.component(r1).unwrap().side, Side::Bottom);
    for was in before.components().iter() {
        let f = lib.iter().find(|f| f.name == was.footprint).unwrap();
        let placed = f.placed(LIBRARY);
        let mut b = tr_model::BoardBuilder::from_board(before.clone());
        let id = b.add_component_copy(&placed.component, &placed.parts);
        if was.side == Side::Bottom {
            b.flip_component(id, 0);
        }
        let now = b.board().component(id).unwrap().rotation;
        b.rotate_component(id, Point::ORIGIN, was.rotation - now);
        b.translate(id, was.position);
        let b = b.build();
        let again = seen(&b, b.component(id).unwrap());
        assert_eq!(
            again.is_empty(),
            was.id != r1,
            "MH1 is a part without objects"
        );
        assert_eq!(again, seen(&before, was));
    }
}

#[test]
fn an_existing_library_is_replaced_only_after_the_question() {
    let prj = project("replace");
    let file = prj.with_file_name(LIBRARY);
    tr_io_refeda::sample::write_sample_0805_pcblib(&file).unwrap();
    let before = std::fs::read(&file).unwrap();
    let mut app = opened(&prj);
    let refused = app.make_pcblib(BOARD, LIBRARY, false).unwrap_err();
    assert!(refused.contains("already exists"));
    // the tab comes to the front with the first frame
    let mut h = window(app);
    h.state_mut().open_make_pcblib();
    h.run();
    h.get_by_label("This library already exists. Replace it with the footprints of the board?");
    click(&mut h, "Cancel");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    h.state_mut().open_make_pcblib();
    h.run();
    click(&mut h, "Replace");
    let names = |f: &std::path::Path| {
        let lib = tr_io_refeda::pcblib::read_pcblib(f).unwrap();
        lib.into_iter().map(|f| f.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&file), ["MH", "R0603"]);
    // made once more: the project lists the library once and reads the new file
    h.state_mut().make_pcblib(BOARD, "Demo", true).unwrap();
    let p = h.state().project.as_ref().unwrap();
    let docs = p.project.documents.iter();
    assert_eq!(docs.filter(|d| d.path == LIBRARY).count(), 1);
    // while one of its footprints is open for editing, it is not replaced under the editor
    h.state_mut().open_document("Demo.PcbLib|R0603");
    h.run();
    let refused = h.state_mut().make_pcblib(BOARD, LIBRARY, true).unwrap_err();
    assert!(refused.contains("is open for editing"), "{refused}");
}

#[test]
fn the_command_says_why_it_is_not_possible() {
    let mut app = TracetiumApp::new();
    app.open_make_pcblib();
    assert!(app.make_pcblib.is_none());
    let said = "Make PCB Library: Open a board document first";
    assert_eq!(app.messages.last().map(String::as_str), Some(said));
}

#[test]
fn a_board_with_nothing_on_it_has_no_library() {
    let prj = project("empty");
    let mut h = window(opened(&prj));
    let app = h.state_mut();
    let p = app.project.as_mut().unwrap();
    let new = p.add_new(tr_ui::adddoc::NewDocKind::Pcb).unwrap();
    app.open_document(&new);
    h.run();
    let app = h.state_mut();
    app.open_make_pcblib();
    assert!(app.make_pcblib.is_none());
    let said = "Make PCB Library: The board holds no component";
    assert_eq!(app.messages.last().map(String::as_str), Some(said));
}
