//! The designator string of a component on a KiCad board: it can be selected, but it moves only with its component,
//! because the writer refuses the whole board when one was moved on its own.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::Path;
use tr_model::{ObjectId, TextRole};
use tr_ui::TracetiumApp;

const BOARD: &str = "demo.kicad_pcb";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-kicad-own-text-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/board7/board.kicad_pcb");
    std::fs::copy(src, dir.join(BOARD)).unwrap();
    let project = dir.join("demo.kicad_pro");
    std::fs::write(
        &project,
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// The designator string of R1: its id and place.
fn string(h: &Harness<'static, TracetiumApp>) -> (ObjectId, tr_model::units::Point) {
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards[BOARD].as_ref().unwrap().board();
    let r1 = b.component_by_designator("R1").unwrap().id;
    let own = |t: &&tr_model::Text| t.component == Some(r1) && t.role == TextRole::Designator;
    let t = b.texts().iter().find(own).unwrap();
    (t.id.into(), t.position)
}

fn press(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, down: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

#[test]
fn a_string_dragged_alone_stays_and_the_board_can_be_saved() {
    let mut h = harness();
    let (id, at) = string(&h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(BOARD.into(), vec![id]);
    h.run();
    assert!(h
        .query_by_label_contains("It moves and turns with its component")
        .is_some());
    assert!(h.query_by_label("Rotation").is_none());

    let view = h.state().project.as_ref().unwrap().views[BOARD];
    let from = view.to_screen(at);
    h.hover_at(from);
    h.run_steps(150);
    press(&mut h, from, true);
    h.run();
    for k in 1..=5 {
        h.hover_at(from + egui::vec2(12.0 * k as f32, 0.0));
        h.run();
    }
    press(&mut h, from + egui::vec2(60.0, 0.0), false);
    h.run();
    assert_eq!(string(&h), (id, at));
    let said = h.state().messages.join("\n");
    assert!(
        said.contains("1 text(s) of components not moved") && said.contains("KiCad file"),
        "{said}"
    );
    let p = h.state_mut().project.as_mut().unwrap();
    p.save_board(BOARD).unwrap();
}
