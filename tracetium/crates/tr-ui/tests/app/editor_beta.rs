//! QUEUE Q-236 (D-129): the "beta, for testers" warning of the editors – once per project session, a non-modal
//! overlay strip that neither shifts the canvas nor blocks clicks. Moved out of ui.rs (G23 size ceiling).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

use crate::ui::{click, synthetic_project};

/// Q-236 (D-129): opening an editable schematic or PCB tab (`.SchDoc`, `.PcbDoc`, `Lib.SchLib|Sym`, `Lib.PcbLib|Fp`)
/// emits `[Warning] {EDITOR_BETA_WARNING}` once per project session and draws a non-modal dismissible overlay strip
/// that does not shift the canvas `rect` or block clicks under the notice text; non-editor tabs (`.OutJob`, `.IntLib`,
/// library browser tabs, `.TrHlib`) do not emit it; `message_jump` preserves the jump row and selection; opening a new
/// project resets the flags.
#[test]
fn editor_beta_warning_emits_once_per_session_and_overlay_does_not_shift_or_block_canvas() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let dir = prj.parent().unwrap();
    let beta_row = format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    assert!(app.messages.is_empty());
    // non-editor tabs and headless loads never emit the beta warning
    app.open_document("Demo.OutJob");
    app.open_document("Sample.IntLib");
    app.open_document("Sample.SchLib");
    app.open_document("Sample.PcbLib");
    app.open_harness(&dir.join("Check.TrHlib")).err();
    let _ = app.new_harness(dir, "Check").unwrap();
    app.project.as_mut().unwrap().load("Top.SchDoc").unwrap();
    app.project
        .as_mut()
        .unwrap()
        .load_board("Demo.PcbDoc")
        .as_ref()
        .unwrap();
    assert!(
        app.messages.is_empty() && !app.project.as_ref().unwrap().editor_beta_warned,
        "{:?}",
        app.messages
    );

    // opening a symbol editor tab (`Sample.SchLib|RES`) triggers the warning once; opening a footprint editor tab or
    // another sheet/board in the same session does not emit a second copy
    let mut app_lib = TracetiumApp::new();
    app_lib.open_project(&prj).unwrap();
    app_lib.open_document("Sample.SchLib|RES");
    assert_eq!(app_lib.messages, [beta_row.as_str()]);
    app_lib.open_document("Sample.PcbLib|R0603");
    assert_eq!(app_lib.messages, [beta_row.as_str()]);

    // message_jump opening an unopened sheet appends the beta warning at the end without shifting the jump line or
    // losing the selected object (S3-4)
    let mut app_jump = TracetiumApp::new();
    app_jump.open_project(&prj).unwrap();
    {
        let p = app_jump.project.as_mut().unwrap();
        p.load("Child.SchDoc").unwrap();
        let ed = p.sheets.get_mut("Child.SchDoc").unwrap().as_mut().unwrap();
        let r1 = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        ed.move_by(&[r1], Point::new(mil(3.0), 0), "Move");
    }
    app_jump.validate();
    assert!(!app_jump.project.as_ref().unwrap().editor_beta_warned);
    let jump_idx = (0..app_jump.messages.len())
        .find(|&i| {
            app_jump.messages[i].contains("Off-grid object")
                && app_jump
                    .message_target(i)
                    .is_some_and(|t| t.doc() == "Child.SchDoc")
        })
        .expect("off-grid row");
    let jump_line = app_jump.messages[jump_idx].clone();
    let mut h_jump = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app_jump);
    h_jump.run();
    assert!(h_jump.state_mut().message_jump(jump_idx));
    h_jump.run();
    h_jump.run();
    assert_eq!(h_jump.state().messages[jump_idx], jump_line);
    assert_eq!(h_jump.state().messages.last().unwrap(), &beta_row);
    assert_eq!(tr_ui::messages::state(&h_jump.ctx).selected, Some(jump_idx));
    assert_eq!(
        h_jump.state().project.as_ref().unwrap().selection["Child.SchDoc"].len(),
        1
    );

    // canvas overlay strip: zero layout shift on show and Dismiss, and clicks under the notice text reach the canvas (S3-2)
    app.messages.clear();
    app.open_document("Top.SchDoc");
    assert_eq!(app.messages, [beta_row.as_str()]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h.get_by_label("Dismiss");
    let view_before = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    // click under the banner text area while the banner is shown: wire placement starts at that canvas point
    let notice = tr_ui::overlay::last(&h.ctx)
        .into_iter()
        .find(|o| o.name == "beta notice" && o.doc == "Top.SchDoc")
        .expect("beta notice drawn");
    let banner_label_center = notice.content.left_center() + egui::vec2(40.0, 0.0);
    assert!(notice.rect.contains(banner_label_center));
    h.state_mut().tool = Some(tr_ui::Tool::Wire(Vec::new()));
    h.run();
    click(&mut h, banner_label_center, egui::PointerButton::Primary);
    assert!(
        matches!(&h.state().tool, Some(tr_ui::Tool::Wire(pts)) if !pts.is_empty()),
        "click under the notice text still reaches the canvas"
    );
    h.state_mut().tool = None;
    h.get_by_label("Dismiss").click();
    h.run();
    h.run();
    assert!(
        h.state()
            .project
            .as_ref()
            .unwrap()
            .editor_beta_banner_dismissed
    );
    assert!(h.query_by_label("Dismiss").is_none());
    let view_after = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    assert_eq!(view_before.screen, view_after.screen);
    assert_eq!(view_before.scale, view_after.scale);
    // opening another editable document in the same project session emits no second warning and keeps the banner dismissed
    h.state_mut().open_document("Demo.PcbDoc");
    h.run();
    h.run();
    assert_eq!(h.state().messages, [beta_row.as_str()]);
    assert!(h.query_by_label("Dismiss").is_none());
    // opening a project anew resets both flags
    h.state_mut().open_project(&prj).unwrap();
    let p2 = h.state().project.as_ref().unwrap();
    assert!(!p2.editor_beta_warned && !p2.editor_beta_banner_dismissed);
}

/// D-049: nothing is checked until the user asks; Project › Validate PCB Project compiles and fills Messages.
#[test]
fn validate_runs_only_on_demand() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let beta = format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(h.state().messages, [beta.as_str()], "no automatic checks");
    h.get_by_label(&beta);
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label("Validate PCB Project").click();
    h.run();
    let m = &h.state().messages;
    assert!(m[0].starts_with("Validate Demo: 2 sheets"), "{m:?}");
}
