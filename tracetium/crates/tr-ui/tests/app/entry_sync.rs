//! QUEUE Q-399 – the window of Synchronize Sheet Entries and Ports: a pair whose types differ is linked by hand,
//! Break Link takes a pair apart without changing the sheets, Undo in a sheet shows in the open window at once.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

#[test]
fn a_pair_is_linked_broken_and_the_undo_is_seen_in_the_open_window() {
    let dir = std::env::temp_dir().join(format!("tr-ui-entry-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    app.open_entry_sync(None);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Child · Top.SchDoc\n3 unmatched");
    click(&mut h, "LIN_TX");
    click(&mut h, "SIG");
    click(&mut h, "← Name Using Port");
    h.get_by_label("The sheet entry in Top.SchDoc is now SIG");
    h.get_by_label("Links (1)");
    let top = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.sheets["Top.SchDoc"].as_ref().unwrap().revision
    };
    // Break Link shows the pair as unmatched again and leaves the sheets alone
    let before = top(&h);
    click(&mut h, "SIG – Bidirectional");
    click(&mut h, "Break Link");
    h.get_by_label("Links (0)");
    h.get_by_label("Child · Top.SchDoc\n3 unmatched");
    assert_eq!(top(&h), before);
    let p = h.state_mut().project.as_mut().unwrap();
    p.editor("Top.SchDoc").unwrap().undo();
    h.run();
    h.get_by_label("LIN_TX");
    click(&mut h, "Close");
    assert!(h.state().entry_sync.is_none());
}
