//! Open Board Project: from a board of a multi-board assembly to its project, from every place that offers it.
use super::assembly_connect::{board_project, harness, temp, Fp};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

/// An assembly of the boards Main (MB1) and Psu (MB2); its tab is in front.
fn assembly(tag: &str) -> (H, String, PathBuf) {
    let dir = temp(tag);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    for name in ["Main", "Psu"] {
        let j1 = Fp {
            designator: "J1",
            key: Some("/a1"),
            system: false,
            pins: &[("1", "VIN"), ("2", "GND")],
        };
        let p = board_project(&dir.join("boards"), name, &[j1]);
        app.assembly_add_board(&k, &p, None).unwrap();
    }
    app.assembly_docs.get_mut(&k).unwrap().clear_selection();
    (harness(app), k, dir)
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(10);
}

fn right_click(h: &mut H, label: &str) {
    h.get_by_label(label).click_secondary();
    h.run_steps(10);
}

/// The open project and the document in front of it.
fn open(h: &H) -> (String, Option<String>) {
    let p = h.state().project.as_ref().expect("a project is open");
    let name = p.file.file_name().unwrap().to_string_lossy().into_owned();
    (name, h.state().active_doc.clone())
}

fn board(name: &str) -> (String, Option<String>) {
    (
        format!("{name}.kicad_pro"),
        Some(format!("{name}.kicad_pcb")),
    )
}

#[test]
fn every_place_opens_the_project_with_the_board_in_front() {
    let (mut h, k, dir) = assembly("openboard");
    // the project name in the Boards table
    click(&mut h, "Main.kicad_pro");
    assert_eq!(open(&h), board("Main"));
    assert!(h.state().assembly_docs.contains_key(&k), "still open");

    // the right-click menu of the row in Projects, with another project open
    let row = "MB2  Psu.kicad_pro › Psu.kicad_pcb";
    right_click(&mut h, row);
    click(&mut h, "Open Board Project");
    assert_eq!(open(&h), board("Psu"));

    // the Assembly menu works on the selected board, and the board stays in front of the assembly
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let mb1 = d.board_by_designator("MB1").unwrap();
    d.select_board(mb1);
    h.run_steps(5);
    click(&mut h, "Assembly");
    click(&mut h, "Open Board Project");
    assert_eq!(open(&h), board("Main"));
    assert_eq!(h.state().focused_assembly(), None);

    // the block of the block view
    click(&mut h, "Sys.TrMbd assembly");
    right_click(&mut h, "Block MB2");
    click(&mut h, "Open Board Project");
    assert_eq!(open(&h), board("Psu"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_that_is_open_stays_as_it_is_and_a_missing_one_is_told() {
    let (mut h, k, dir) = assembly("openboard2");
    let id = |h: &H, d: &str| {
        h.state().assembly_docs[&k]
            .board_by_designator(d)
            .expect("the board")
    };
    let (mb1, mb2) = (id(&h, "MB1"), id(&h, "MB2"));
    h.state_mut().assembly_open_board(&k, mb1);
    h.state_mut().messages.push("a line of this session".into());
    h.run_steps(5);
    h.state_mut().assembly_open_board(&k, mb1);
    h.run_steps(5);
    assert_eq!(open(&h), board("Main"));
    let kept = |h: &H| {
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("this session"))
    };
    assert!(kept(&h), "opened once, not read again");

    std::fs::remove_file(dir.join("boards").join("Psu.kicad_pro")).unwrap();
    std::fs::remove_file(dir.join("boards").join("Psu.kicad_pcb")).unwrap();
    h.state_mut().assembly_open_board(&k, mb2);
    h.run_steps(5);
    assert_eq!(open(&h), board("Main"), "the open project stays");
    assert!(
        h.state().messages.iter().any(|m| m.contains("Not found")),
        "{:?}",
        h.state().messages
    );
    let _ = std::fs::remove_dir_all(&dir);
}
