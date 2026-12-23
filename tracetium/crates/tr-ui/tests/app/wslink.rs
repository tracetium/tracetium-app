//! QUEUE Q-163 (D-080): a project linked to a Workspace of the reference tool (non-empty ManagedProjectGUID /
//! VaultGUID in the project file's [Design] section) – the warning window on open (Continue) and before the first save
//! of the session (Save Anyway / Cancel), the same sentence in Messages; nothing is refused. Synthetic sample files.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::wslink::{PendingSave, WsAsk, TITLE, WARNING};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str, mark: bool) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-wslink-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Linked.PrjPcb");
    let guid = if mark {
        "ManagedProjectGUID={0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0}\r\nVaultGUID={11111111-2222-4333-8444-555555555555}\r\n"
    } else {
        "ManagedProjectGUID=\r\nVaultGUID=\r\n"
    };
    std::fs::write(
        &prj,
        format!("[Design]\r\nVersion=1.0\r\n{guid}[Document1]\r\nDocumentPath={DOC}\r\n"),
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    (h, dir.join(DOC))
}

fn modify(h: &mut Harness<'static, TracetiumApp>) {
    let ed = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap();
    ed.edit_with("Place Fill", |b| {
        b.add_fill(
            tr_model::Layer::Copper(0),
            Point::new(mil(100.0), mil(100.0)),
            Point::new(mil(200.0), mil(150.0)),
            0.0,
            None,
        );
    });
    h.run();
}

#[test]
fn a_linked_project_warns_on_open_and_before_the_first_save_only() {
    let (mut h, file) = harness("linked", true);
    h.run();
    h.run();
    // on open: the window with Continue and the Messages line; the tools are not blocked by it
    assert!(h.state().workspace_linked());
    assert_eq!(h.state().ws_ask, Some(WsAsk::Open));
    assert!(h.query_by_label(TITLE).is_some());
    assert!(h.query_by_label(WARNING).is_some());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| *m == format!("[Warning] {WARNING}")));
    h.get_by_label("Continue").click();
    h.run();
    h.run();
    assert_eq!(h.state().ws_ask, None);
    assert!(h.query_by_label(TITLE).is_none());

    // the first save asks; Cancel saves nothing
    let before = std::fs::read(&file).unwrap();
    modify(&mut h);
    h.state_mut().save_interactive(DOC);
    assert_eq!(
        h.state().ws_ask,
        Some(WsAsk::Save(PendingSave::One(DOC.to_string())))
    );
    h.run();
    h.run();
    assert!(h.query_by_label("Save Anyway").is_some());
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert_eq!(h.state().ws_ask, None);
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "Cancel saved nothing"
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Not saved – the project is linked to a Workspace")));
    assert_eq!(h.state().dirty_documents(), vec![DOC.to_string()]);

    // Save All asks too (still the first save); Save Anyway saves
    assert!(h.state_mut().save_all().is_empty());
    assert_eq!(h.state().ws_ask, Some(WsAsk::Save(PendingSave::All)));
    h.run();
    h.run();
    h.get_by_label("Save Anyway").click();
    h.run();
    h.run();
    assert_eq!(h.state().ws_ask, None);
    assert_ne!(std::fs::read(&file).unwrap(), before, "Save Anyway saved");
    assert!(h.state().dirty_documents().is_empty());

    // the next save of the session goes ahead
    modify(&mut h);
    h.state_mut().save_interactive(DOC);
    assert_eq!(h.state().ws_ask, None);
    assert!(h.state().dirty_documents().is_empty());
}

#[test]
fn an_empty_mark_is_not_linked_and_saves_without_asking() {
    let (mut h, _file) = harness("plain", false);
    h.run();
    assert!(!h.state().workspace_linked());
    assert_eq!(h.state().ws_ask, None);
    assert!(h.query_by_label(TITLE).is_none());
    modify(&mut h);
    h.state_mut().save_interactive(DOC);
    assert_eq!(h.state().ws_ask, None);
    assert!(h.state().dirty_documents().is_empty());
}
