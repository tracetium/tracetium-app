//! Brand item 4 (BRAND.md §5): toasts with an action after a user command – check finished (Show → Messages panel),
//! output files written (Open folder). Synthetic sample project; nothing runs by itself (D-049).
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness(doc: Option<&str>) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-toast-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    if let Some(d) = doc {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn has(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(By::new().label_contains(t)).next().is_some()
}

#[test]
fn no_toast_until_a_command_ran() {
    let h = harness(None);
    assert!(h.state().toast.is_none());
    assert!(!has(&h, "Toast: "));
}

#[test]
fn validate_toast_show_brings_the_messages_tab() {
    let mut h = harness(None);
    // the user had the Compile log tab and the Errors chip on
    let mut st = tr_ui::messages::state(&h.ctx);
    st.tab = tr_ui::messages::PanelTab::CompileLog;
    st.filter = tr_ui::messages::Filter::Only(tr_ui::messages::Severity::Error);
    tr_ui::messages::set_state(&h.ctx, st);
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label("Validate PCB Project").click();
    h.run();
    h.run();
    h.get_by_label("Toast: ERC finished · no violations");
    h.get_by_label("Toast › Show").click();
    h.run();
    h.run();
    assert!(h.state().toast.is_none(), "the action closes the toast");
    let st = tr_ui::messages::state(&h.ctx);
    assert_eq!(st.tab, tr_ui::messages::PanelTab::Messages);
    assert_eq!(st.filter, tr_ui::messages::Filter::All);
}

#[test]
fn gerber_toast_open_folder_and_close() {
    let mut h = harness(Some("Demo.PcbDoc"));
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Fabrication Outputs").click();
    h.run();
    h.get_by_label("Gerber Files + NC Drill").click();
    h.run();
    h.run();
    let t = h.state().toast.clone().expect("toast after Gerber");
    assert!(
        t.text.starts_with("Gerber Files + NC Drill written · "),
        "{}",
        t.text
    );
    let Some((label, tr_ui::toast::ToastAction::OpenFolder(dir))) = t.action.clone() else {
        panic!("{t:?}")
    };
    assert_eq!(label, "Open folder");
    assert!(dir.is_dir(), "{}", dir.display());
    h.get_by_label("Toast › Open folder").click();
    h.run();
    assert!(h.state().toast.is_none());
    // a second toast closes with the cross
    h.state_mut().toast = Some(tr_ui::toast::Toast::new("x", tr_ui::toast::ToastKind::Ok));
    h.run();
    h.get_by_label("Close toast").click();
    h.run();
    h.run();
    assert!(h.state().toast.is_none());
}

static OPENED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

fn fake_opener(dir: &std::path::Path) -> Result<(), String> {
    OPENED.lock().unwrap().push(dir.to_path_buf());
    Ok(())
}

fn refusing_opener(_dir: &std::path::Path) -> Result<(), String> {
    Err("no xdg desktop portal (test)".into())
}

/// Audit F-E08: Open folder goes to the host's folder hook (the binary's Explorer / xdg portal call), never through
/// the window's open-URL path (a no-op without eframe's "links" feature); the result is named in Messages.
#[test]
fn open_folder_calls_the_host_hook_and_names_the_folder() {
    let mut h = harness(Some("Demo.PcbDoc"));
    h.state_mut().folder_opener = Some(fake_opener);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Fabrication Outputs").click();
    h.run();
    h.get_by_label("Gerber Files + NC Drill").click();
    h.run();
    h.run();
    let Some((_, tr_ui::toast::ToastAction::OpenFolder(dir))) =
        h.state().toast.clone().and_then(|t| t.action)
    else {
        panic!("no Open folder toast")
    };
    h.get_by_label("Toast › Open folder").click();
    h.run();
    h.run();
    assert_eq!(
        OPENED.lock().unwrap().as_slice(),
        std::slice::from_ref(&dir)
    );
    let line = format!("Open folder: {}", dir.display());
    assert!(
        h.state().messages.iter().any(|m| m == &line),
        "{:?}",
        h.state().messages
    );
    // a host without a file manager: the reason and the folder in Messages
    h.state_mut().folder_opener = Some(refusing_opener);
    let ctx = h.ctx.clone();
    h.state_mut()
        .toast_action(&ctx, tr_ui::toast::ToastAction::OpenFolder(dir.clone()));
    let want = format!(
        "Cannot open the folder {}: no xdg desktop portal (test)",
        dir.display()
    );
    assert!(
        h.state().messages.iter().any(|m| m == &want),
        "{:?}",
        h.state().messages
    );
}

#[test]
fn a_toast_goes_away_by_itself() {
    let mut h = harness(None);
    h.state_mut().toast = Some(tr_ui::toast::Toast::new("x", tr_ui::toast::ToastKind::Ok));
    h.run();
    assert!(h.state().toast.is_some());
    // step_dt 5 ms: run past the lifetime (pointer not on the toast)
    for _ in 0..((tr_ui::toast::LIFETIME_S / 0.005) as usize / 50 + 2) {
        h.run_steps(50);
    }
    assert!(h.state().toast.is_none());
}
