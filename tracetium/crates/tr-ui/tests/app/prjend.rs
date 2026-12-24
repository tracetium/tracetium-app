//! Q-442: a project file that ends with a sheet – the warning on open and Repair Project File in the Messages panel;
//! nothing for other projects, nothing written without the click. Synthetic files.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::prjend::REPAIR;
use tr_ui::TracetiumApp;

const HEAD: &str = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Demo.PcbDoc\r\n";
const SHEET_LAST: &str = "[Document2]\r\nDocumentPath=Top.SchDoc\r\n";
const TAIL: &str = "[Configuration1]\r\nName=\r\n";

fn open(tag: &str, text: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-prjend-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Old.PrjPcb");
    std::fs::write(&prj, text).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.3)
        .with_max_steps(64)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(3);
    (h, prj)
}

fn warned(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state()
        .messages
        .iter()
        .any(|m| m.starts_with("[Warning] Old.PrjPcb ends with the sheet Top.SchDoc"))
}

fn text(prj: &std::path::Path) -> String {
    std::fs::read_to_string(prj).unwrap()
}

#[test]
fn a_project_ending_with_a_sheet_is_repaired_by_one_click_only() {
    let old = format!("{HEAD}{SHEET_LAST}");
    let (mut h, prj) = open("old", &old);
    assert!(warned(&h), "{:?}", h.state().messages);
    // the offer does not depend on the Messages lines a later check replaces
    h.state_mut().messages.clear();
    h.run_steps(8);
    assert_eq!(text(&prj), old, "nothing is written without the click");
    h.get_by_label(REPAIR).click();
    h.run_steps(3);
    assert_eq!(text(&prj), format!("{old}{TAIL}"));
    assert!(h.query_by_label(REPAIR).is_none());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Repaired ")));
    // opened again: in order
    h.state_mut().open_project(&prj).unwrap();
    h.run_steps(3);
    assert!(!warned(&h) && h.query_by_label(REPAIR).is_none());
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

/// Review of Q-442: a file of the user named like the temporary file survives the repair.
#[test]
fn a_repair_keeps_a_file_named_like_the_temporary_file() {
    let old = format!("{HEAD}{SHEET_LAST}");
    let (mut h, prj) = open("tmpfile", &old);
    let other = prj.with_extension("PrjPcb.tmp");
    std::fs::write(&other, "not ours").unwrap();
    h.get_by_label(REPAIR).click();
    h.run_steps(3);
    assert_eq!(text(&prj), format!("{old}{TAIL}"));
    assert_eq!(text(&other), "not ours");
    assert!(!prj.with_extension("PrjPcb.2.tmp").exists());
    assert!(h.query_by_label(REPAIR).is_none());
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

/// Review of Q-442: while the project file cannot be read the offer stays and names path and reason; it goes on
/// when the file is back.
#[test]
fn the_offer_stays_while_the_file_cannot_be_read() {
    let old = format!("{HEAD}{SHEET_LAST}");
    let (mut h, prj) = open("unreadable", &old);
    let away = prj.with_extension("away");
    std::fs::rename(&prj, &away).unwrap();
    h.run_steps(8);
    let why = format!("The project file cannot be read now – {}: ", prj.display());
    assert!(h.query_by_label(REPAIR).is_some());
    assert!(h.query_by_label_contains(&why).is_some());
    h.get_by_label(REPAIR).click();
    h.run_steps(3);
    assert!(h.query_by_label(REPAIR).is_some());
    assert!(!prj.exists(), "nothing is written");
    let failed = format!(
        "[Error] The project file was not repaired – {}: ",
        prj.display()
    );
    assert!(h.state().messages.iter().any(|m| m.starts_with(&failed)));
    std::fs::rename(&away, &prj).unwrap();
    h.run_steps(8);
    assert!(h.query_by_label_contains(&why).is_none());
    h.get_by_label(REPAIR).click();
    h.run_steps(3);
    assert_eq!(text(&prj), format!("{old}{TAIL}"));
    assert!(h.query_by_label(REPAIR).is_none());
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

#[test]
fn other_projects_get_no_offer() {
    let board_last = "[Design]\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n[Document2]\r\nDocumentPath=Demo.PcbDoc\r\n";
    for (tag, t) in [
        ("closed", format!("{HEAD}{SHEET_LAST}{TAIL}")),
        (
            "param",
            format!("{HEAD}{SHEET_LAST}[Parameter1]\r\nName=A\r\nValue=B\r\n"),
        ),
        ("board", board_last.to_string()),
        ("empty", "[Design]\r\nVersion=1.0\r\n".to_string()),
    ] {
        let (h, prj) = open(tag, &t);
        assert!(!warned(&h) && h.query_by_label(REPAIR).is_none(), "{tag}");
        assert_eq!(text(&prj), t, "{tag}");
        let _ = std::fs::remove_dir_all(prj.parent().unwrap());
    }
}

#[test]
fn the_offer_ends_when_the_file_is_in_order_and_stays_when_it_cannot_be_written() {
    let old = format!("{HEAD}{SHEET_LAST}");
    let (mut h, prj) = open("other", &old);
    // the file is replaced through Old.PrjPcb.tmp: a folder of that name makes the repair fail
    let blocker = prj.with_extension("PrjPcb.tmp");
    std::fs::create_dir(&blocker).unwrap();
    h.get_by_label(REPAIR).click();
    h.run_steps(3);
    assert_eq!(text(&prj), old);
    assert!(h.query_by_label(REPAIR).is_some());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("[Error] The project file was not repaired")));
    std::fs::remove_dir(&blocker).unwrap();
    // another program (or another change of the project) puts it in order
    std::fs::write(&prj, format!("{old}{TAIL}")).unwrap();
    h.run_steps(8);
    assert!(h.query_by_label(REPAIR).is_none());
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}
