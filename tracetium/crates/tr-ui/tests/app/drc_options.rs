//! Q-041 phase 5 (first step): the board's own Design Rule Checker options decide what Tools › Design Rule Check
//! looks at; changing them is an undoable edit of the board that File › Save writes into the PcbDoc.
//! Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::{DrcList, RuleType};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-drcopt-{}-{tag}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    (h, prj)
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> Vec<String> {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Design Rule Check…").click();
    h.run();
    // the Design Rule Checker window opens; Run starts the check on its worker thread
    h.get_by_label("Run Design Rule Check").click();
    h.step();
    h.state_mut().drc_wait();
    h.run();
    h.state().messages.clone()
}

fn options(h: &Harness<'static, TracetiumApp>) -> tr_model::DrcOptions {
    let p = h.state().project.as_ref().unwrap();
    p.boards
        .get(DOC)
        .unwrap()
        .as_ref()
        .unwrap()
        .board()
        .drc_options()
        .clone()
}

#[test]
fn unticked_type_is_not_run_undo_brings_it_back_and_save_keeps_it() {
    let (mut h, prj) = harness("a");
    let m = drc(&mut h);
    assert!(m[1].contains("Un-Routed Net 3"), "{}", m[1]);
    assert_eq!(
        m.iter()
            .filter(|l| l.starts_with("[Un-Routed Net]"))
            .count(),
        3
    );
    // untick Un-Routed Net for Batch and list at most 1 violation
    let mut o = options(&h);
    assert_eq!(o.ticked(DrcList::Batch, &RuleType::UnRoutedNet), Some(true));
    assert!(o.set_ticked(DrcList::Batch, &RuleType::UnRoutedNet, false));
    assert!(h.state_mut().set_drc_options(DOC, o.clone()));
    assert!(
        !h.state_mut().set_drc_options(DOC, o.clone()),
        "same options = no step"
    );
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
    let m = drc(&mut h);
    assert!(!m[1].contains("Un-Routed Net"), "{}", m[1]);
    assert!(
        m.iter().all(|l| !l.starts_with("[Un-Routed Net]")),
        "{m:#?}"
    );
    // the sample board has no Un-Routed Net rule of its own, so there is nothing to warn about; nothing jumps
    assert!((0..m.len()).all(|i| h.state().message_target(i).is_none()));
    // one undo step restores the options and the check
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        assert_eq!(lb.ed.undo_label(), Some("Design Rule Checker Options"));
        assert!(lb.ed.undo());
    }
    assert_eq!(
        options(&h).ticked(DrcList::Batch, &RuleType::UnRoutedNet),
        Some(true)
    );
    let m = drc(&mut h);
    assert!(m[1].contains("Un-Routed Net 3"), "{}", m[1]);
    // the board's listing limit is the run's listing limit: every violation is still counted
    let mut o = options(&h);
    assert!(o.set_stop_after(1));
    assert!(h.state_mut().set_drc_options(DOC, o));
    let m = drc(&mut h);
    assert!(m[1].contains("Un-Routed Net 3"), "{}", m[1]);
    assert!(m[1].contains("3 violations, listed 1 of them"), "{}", m[1]);
    assert_eq!(
        m.iter()
            .filter(|l| l.starts_with("[Un-Routed Net]"))
            .count(),
        1
    );
    // save, reopen: the options come back from the file
    let mut o = options(&h);
    assert!(o.set_ticked(DrcList::Online, &RuleType::UnRoutedNet, true));
    assert!(h.state_mut().set_drc_options(DOC, o.clone()));
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let p = app.project.as_ref().unwrap();
    let back = p
        .boards
        .get(DOC)
        .unwrap()
        .as_ref()
        .unwrap()
        .board()
        .drc_options();
    assert_eq!(back, &o);
    assert_eq!(back.stop_after(), 1);
    assert_eq!(
        back.ticked(DrcList::Online, &RuleType::UnRoutedNet),
        Some(true)
    );
    assert_eq!(
        back.unknown(DrcList::Batch),
        [64, 67],
        "unknown numbers kept"
    );
}
