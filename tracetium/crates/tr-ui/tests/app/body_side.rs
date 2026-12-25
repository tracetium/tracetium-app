//! QUEUE Q-493 – Tools › Component Placement › 3D Bodies to Component Side…: a board of an earlier version opens, the
//! Design Rule Check names the components, the window changes the ticked ones as one undo step, and the saved file
//! holds the side.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::Board;
use tr_ui::TracetiumApp;

const BOARD: &str = "OldSides.PcbDoc";

fn opened(tag: &str) -> (std::path::PathBuf, Harness<'static, TracetiumApp>) {
    let dir = std::env::temp_dir().join(format!("tr-ui-body-side-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let file = dir.join(BOARD);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let doc = p.add_existing(&file).unwrap();
    app.open_document(&doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (file, h)
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    // fixed steps: the window repaints while the check runs
    h.run_steps(6);
}

fn command(h: &mut Harness<'static, TracetiumApp>) {
    click(h, "Tools");
    click(h, "Component Placement ⏵");
}

fn board(app: &TracetiumApp) -> &Board {
    &app.project.as_ref().unwrap().boards[BOARD]
        .as_ref()
        .unwrap()
        .ed
        .board
}

/// Designators of the components with a body on the other side.
fn wrong(b: &Board) -> Vec<String> {
    let bodies = b.bodies().iter().filter(|x| x.on_other_side());
    bodies
        .map(|x| {
            b.component(x.component.unwrap())
                .unwrap()
                .designator
                .clone()
        })
        .collect()
}

#[test]
fn the_ticked_components_get_their_side_in_one_undo_step() {
    let (file, mut h) = opened("ticked");
    assert_eq!(wrong(board(h.state())), ["B1", "B2"]);
    click(&mut h, "Tools");
    click(&mut h, "Design Rule Check…");
    click(&mut h, "Run Design Rule Check");
    h.state_mut().drc_wait();
    h.run();
    let listed = |name: &str| {
        let text = format!(
            "{name} is on the bottom side, the board file puts its 3D body on the top side"
        );
        h.state().messages.iter().any(|m| m.contains(&text))
    };
    assert_eq!(["T1", "B1", "B2"].map(listed), [false, true, true]);
    command(&mut h);
    click(&mut h, "3D Bodies to Component Side…");
    click(&mut h, "B2 (bottom side)");
    click(&mut h, "Change Side");
    assert!(h.state().body_side.is_none());
    assert_eq!(wrong(board(h.state())), ["B2"]);
    let said = format!("3D Bodies to Component Side: 1 3D body changed on {BOARD} – save the board to write it to the file");
    assert_eq!(h.state().messages.last(), Some(&said));

    // one undo step back and forth
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    ed.undo();
    assert_eq!(wrong(&ed.board), ["B1", "B2"]);
    ed.redo();
    p.save(BOARD).unwrap();
    let read = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(BOARD, &std::fs::read(&file).unwrap());
    assert_eq!(wrong(&read.unwrap().0), ["B2"]);

    // Cancel changes nothing; then the last one
    h.run();
    command(&mut h);
    click(&mut h, "3D Bodies to Component Side…");
    click(&mut h, "Cancel");
    assert_eq!(wrong(board(h.state())), ["B2"]);
    command(&mut h);
    click(&mut h, "3D Bodies to Component Side…");
    click(&mut h, "Change Side");
    assert!(wrong(board(h.state())).is_empty());

    // nothing is left: the entry is grey
    command(&mut h);
    click(&mut h, "3D Bodies to Component Side…");
    assert!(h.state().body_side.is_none());
}

/// Saving with the window open reads the board again and gives the components new ids: the one that was unticked stays
/// as it is.
#[test]
fn an_unticked_component_stays_unticked_after_a_save() {
    let (_, mut h) = opened("save");
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    let id = |b: &Board, name: &str| {
        b.components()
            .iter()
            .find(|c| c.designator == name)
            .unwrap()
            .id
    };
    let (t1, b1) = (id(&ed.board, "T1"), id(&ed.board, "B1"));
    ed.edit_with("Remove T1", |b| b.remove(t1));
    h.run_steps(6);
    command(&mut h);
    click(&mut h, "3D Bodies to Component Side…");
    click(&mut h, "B2 (bottom side)");
    h.state_mut().project.as_mut().unwrap().save(BOARD).unwrap();
    assert_ne!(id(board(h.state()), "B1"), b1, "the save gave new ids");
    h.run_steps(6);
    click(&mut h, "Change Side");
    assert_eq!(wrong(board(h.state())), ["B2"]);
}
