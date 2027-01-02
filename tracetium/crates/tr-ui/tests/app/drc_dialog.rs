//! Q-041 phase 5 (spec §4.2, §4.4): the Design Rule Checker window – Report Options and Rules To Check on a working
//! copy of the board's options, OK / Cancel / Run, the check on its worker thread, the kept result with violation
//! markers, the report file, Messages › Run again and Tools › Reset Error Markers. Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::{DrcFlag, DrcList, RuleType};
use tr_ui::drc_dialog::Page;
use tr_ui::{violations, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-drcdlg-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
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

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Design Rule Check…").click();
    h.run();
    h.run();
    assert!(h.state().drc_dialog.is_some());
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    // a page switch resizes the window's content over a few frames
    h.run_steps(6);
}

/// Sort the grid by rule name, descending: Width, Vias Under SMD, Un-Routed Net … are the first rows (in view).
fn un_routed_net_into_view(h: &mut Harness<'static, TracetiumApp>) {
    click(h, "Rule");
    click(h, "Rule ⏶");
}

fn run_and_wait(h: &mut Harness<'static, TracetiumApp>) -> Vec<String> {
    click(h, "Run Design Rule Check");
    h.state_mut().drc_wait();
    h.run();
    h.run();
    assert!(h.state().drc_run.is_none());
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

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

fn report_path(prj: &std::path::Path) -> std::path::PathBuf {
    let name = prj.file_stem().unwrap().to_string_lossy().to_string();
    prj.parent()
        .unwrap()
        .join(format!("Project Outputs for {name}"))
        .join("Design Rule Check - Demo.html")
}

fn rows(m: &[String]) -> usize {
    m.iter()
        .filter(|l| l.starts_with("[Un-Routed Net]"))
        .count()
}

/// The window works on a copy: ticks and options reach the board only by OK (one undo step, no run) – Cancel and
/// Esc leave the board as it was.
#[test]
fn window_edits_a_copy_cancel_drops_it_ok_is_one_undo_step() {
    let (mut h, _prj) = harness("a");
    let before = options(&h);
    assert_eq!(
        before.ticked(DrcList::Batch, &RuleType::UnRoutedNet),
        Some(true)
    );
    open_window(&mut h);
    assert_eq!(
        h.state().drc_dialog.as_ref().unwrap().page,
        Page::RulesToCheck
    );
    assert!(h
        .query_by_label("Design Rule Checker – Demo.PcbDoc")
        .is_some());
    un_routed_net_into_view(&mut h);
    click(&mut h, "Batch Un-Routed Net");
    let w = h.state().drc_dialog.as_ref().unwrap();
    assert_eq!(
        w.options.ticked(DrcList::Batch, &RuleType::UnRoutedNet),
        Some(false)
    );
    assert_eq!(
        options(&h),
        before,
        "the board is untouched while the window is open"
    );
    click(&mut h, "Cancel");
    assert!(h.state().drc_dialog.is_none());
    assert_eq!(options(&h), before);
    assert!(!dirty(&h));
    let beta = format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(h.state().messages, [beta.as_str()]);

    // Esc closes like Cancel
    open_window(&mut h);
    un_routed_net_into_view(&mut h);
    click(&mut h, "Batch Un-Routed Net");
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().drc_dialog.is_none());
    assert_eq!(options(&h), before);

    // OK keeps the options: one undo step, document modified, nothing runs
    open_window(&mut h);
    un_routed_net_into_view(&mut h);
    click(&mut h, "Batch Un-Routed Net");
    click(&mut h, "Report Options");
    assert_eq!(
        h.state().drc_dialog.as_ref().unwrap().page,
        Page::ReportOptions
    );
    click(&mut h, "Sub-Net Details");
    click(&mut h, "OK");
    assert!(h.state().drc_dialog.is_none());
    let after = options(&h);
    assert_eq!(
        after.ticked(DrcList::Batch, &RuleType::UnRoutedNet),
        Some(false)
    );
    assert_eq!(
        after.flag(DrcFlag::SubNetDetails),
        !before.flag(DrcFlag::SubNetDetails)
    );
    assert!(dirty(&h));
    assert_eq!(
        h.state().messages,
        [beta.as_str()],
        "OK does not run the check"
    );
    assert!(h.state().drc_run.is_none());
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        assert_eq!(lb.ed.undo_label(), Some("Design Rule Checker Options"));
        assert!(lb.ed.undo());
    }
    assert_eq!(options(&h), before, "ONE undo step takes both changes back");
}

/// Run: Messages rows, one marker per listed violation on the board, the report file names every rule type; Run
/// again repeats the check; Reset Error Markers forgets the result.
#[test]
fn run_keeps_the_result_draws_markers_writes_the_report_and_reset_forgets_it() {
    let (mut h, prj) = harness("b");
    let report = report_path(&prj);
    assert!(!report.exists());
    assert_eq!(violations::painted(&h.ctx, DOC), 0);
    open_window(&mut h);
    let m = run_and_wait(&mut h);
    assert!(h.state().drc_dialog.is_none(), "Run closes the window");
    assert!(m[0].starts_with("Design Rule Check Demo.PcbDoc:"), "{m:#?}");
    assert!(m[1].contains("Un-Routed Net 3"), "{}", m[1]);
    assert_eq!(rows(&m), 3);
    assert!(!dirty(&h), "a run with unchanged options edits nothing");
    // the result is kept and drawn
    {
        let p = h.state().project.as_ref().unwrap();
        let last = p.drc.get(DOC).expect("kept result");
        assert_eq!(last.result.total, 3);
        assert!(last.markers);
        assert_eq!(last.report.as_deref(), Some(report.as_path()));
        assert!(
            !last.options.polygon_necks,
            "polygon necks are off by default"
        );
    }
    assert_eq!(violations::painted(&h.ctx, DOC), 3);
    assert_eq!(h.state().drc_messages_doc().as_deref(), Some(DOC));
    // the report: last line of Messages names the file; the page names the rule types and every violation
    let last_line = m.last().unwrap();
    assert_eq!(last_line, &format!("[Info] Report: {}", report.display()));
    let page = std::fs::read_to_string(&report).unwrap();
    assert!(page.contains("<h1>Design Rule Check - Demo.PcbDoc</h1>"));
    assert!(page.contains("<h3>Un-Routed Net (3)</h3>"));
    assert!(page.contains("<td>Clearance</td>"));
    assert_eq!(
        page.matches("href=\"tracetium://Demo.PcbDoc?at=").count(),
        3
    );
    for l in m.iter().filter(|l| l.starts_with("[Un-Routed Net] ")) {
        let text = l.trim_start_matches("[Un-Routed Net] ");
        let text = &text[..text.rfind(" at (").unwrap()];
        assert!(page.contains(text), "{text}");
    }

    // Run again (Messages panel) repeats it; the markers are replaced, not added (KB-0087)
    std::fs::remove_file(&report).unwrap();
    click(&mut h, "Run again");
    assert!(h.state_mut().drc_wait() || h.state().drc_run.is_none());
    h.run();
    h.run();
    assert_eq!(rows(&h.state().messages), 3);
    assert!(report.exists(), "Run again writes the report again");
    assert_eq!(violations::painted(&h.ctx, DOC), 3);

    // Tools › Reset Error Markers
    h.get_by_label("Tools").click();
    h.run();
    click(&mut h, "Reset Error Markers");
    assert!(h.state().project.as_ref().unwrap().drc.is_empty());
    assert!(h.state().messages.is_empty());
    assert_eq!(violations::painted(&h.ctx, DOC), 0);
    assert_eq!(h.state().drc_messages_doc(), None);
    assert!(h.query_by_label("Run again").is_none());
    assert!(
        !h.state_mut().reset_error_markers(DOC),
        "nothing left to reset"
    );
}

/// Create Violations off: counted, not listed, not marked. Create Report File off: no file.
#[test]
fn report_options_are_honoured() {
    let (mut h, prj) = harness("c");
    let report = report_path(&prj);
    open_window(&mut h);
    click(&mut h, "Report Options");
    click(&mut h, "Create Report File");
    click(&mut h, "Create Violations");
    let m = run_and_wait(&mut h);
    assert!(dirty(&h), "Run keeps the changed options on the board");
    let o = options(&h);
    assert!(!o.flag(DrcFlag::CreateReportFile) && !o.flag(DrcFlag::CreateViolations));
    assert!(m[1].contains("Un-Routed Net 3"), "{}", m[1]);
    assert_eq!(rows(&m), 0);
    assert!(
        m.iter()
            .any(|l| l.starts_with("[Info] Create Violations is off")),
        "{m:#?}"
    );
    assert!(m.iter().all(|l| !l.starts_with("[Info] Report:")));
    assert!(!report.exists());
    assert_eq!(violations::painted(&h.ctx, DOC), 0);
    assert!((0..m.len()).all(|i| h.state().message_target(i).is_none()));
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.drc[DOC].result.total, 3, "still counted");
    assert!(!p.drc[DOC].markers);
}

/// A dropped run shows nothing: Cancel and Esc take the run away before its result is looked at, and the previous
/// result stays.
#[test]
fn cancel_and_esc_drop_the_run_and_keep_the_previous_result() {
    let (mut h, _prj) = harness("d");
    h.state_mut().design_rule_check(DOC);
    h.run();
    h.run();
    assert_eq!(violations::painted(&h.ctx, DOC), 3);
    assert!(h.state_mut().drc_start(DOC));
    assert!(h.state().drc_run.is_some());
    assert!(h.state_mut().drc_cancel());
    assert!(h.state().drc_run.is_none());
    assert_eq!(
        h.state().messages,
        ["Design Rule Check Demo.PcbDoc: cancelled – no result (the previous result, if any, is unchanged)"]
    );
    assert!(!h.state_mut().drc_wait(), "nothing left to wait for");
    h.run();
    assert_eq!(violations::painted(&h.ctx, DOC), 3, "previous markers stay");
    // Esc at the start of a frame cancels before the result is taken
    assert!(h.state_mut().drc_start(DOC));
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().drc_run.is_none());
    assert!(h.state().messages[0].contains("cancelled"));
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().drc[DOC].result.total, 3);
    // a hidden layer hides its markers; un-routed nets have no layer and stay
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(violations::marker_points(&p.drc[DOC], &|_| false).len(), 3);
}

/// Polygon necks is an Tracetium option of the window (not in the board file): off unless ticked.
#[test]
fn polygon_necks_option_reaches_the_run() {
    let (mut h, _prj) = harness("e");
    open_window(&mut h);
    click(&mut h, "Report Options");
    click(
        &mut h,
        "Polygon necks – pour copper thinner than the polygon's minimum width",
    );
    run_and_wait(&mut h);
    assert!(h.state().drc_necks);
    assert!(!dirty(&h), "not a board option");
    let p = h.state().project.as_ref().unwrap();
    assert!(p.drc[DOC].options.polygon_necks);
}

/// Acceptance 3 on the violations board of the sample folder (`Violations/Violations.PrjPcb`, a project of its own): Enter in
/// the window is its default button Run Design Rule Check; with Polygon necks ticked the Messages list holds a row of
/// every check kind, the starved thermal (the file's Report Starved Thermal Connections flag, counted on a fresh
/// pour) included; unticking that flag takes exactly its row away and the board's stored copper is never changed.
#[test]
fn violations_board_lists_every_check_kind_and_the_starved_thermal_flag_acts() {
    const V: &str = "Violations.PcbDoc";
    let dir = std::env::temp_dir().join(format!("tr-ui-drcdlg-{}-viol", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    assert!(
        prj.is_file(),
        "written in a subfolder of the sample project"
    );
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(V);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    let fills = |h: &Harness<'static, TracetiumApp>| -> Vec<Option<usize>> {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards.get(V).unwrap().as_ref().unwrap().board();
        b.polygons()
            .iter()
            .map(|x| x.fill.as_ref().map(|f| f.len()))
            .collect()
    };
    let stored = fills(&h);
    assert_eq!(stored, [Some(1), Some(1), None]);
    open_window(&mut h);
    click(&mut h, "Report Options");
    click(
        &mut h,
        "Polygon necks – pour copper thinner than the polygon's minimum width",
    );
    // Enter = the default button
    h.key_press(egui::Key::Enter);
    h.step();
    h.step();
    assert!(h.state().drc_dialog.is_none(), "Enter ran the check");
    h.state_mut().drc_wait();
    h.run();
    h.run();
    let m = h.state().messages.clone();
    let count = |m: &[String], prefix: &str| m.iter().filter(|l| l.starts_with(prefix)).count();
    for (prefix, n) in [
        ("[Short-Circuit] ", 1),
        ("[Clearance] ", 4),
        ("[Clearance] Keep-out clearance: ", 2),
        ("[Board Outline Clearance] ", 1),
        ("[Un-Routed Net] ", 2),
        ("[Un-Connected Pin] ", 1),
        ("[Modified Polygon] ", 1),
        ("[Width] ", 1),
        ("[Routing Layers] ", 1),
        ("[Routing Via Style] ", 1),
        ("[Hole Size] ", 1),
        ("[Hole To Hole Clearance] ", 1),
        ("[Minimum Annular Ring] ", 2),
        ("[Height] ", 1),
        ("[Polygon neck] ", 1),
        ("[Starved thermal] ", 1),
    ] {
        assert_eq!(count(&m, prefix), n, "{prefix} in {m:#?}");
    }
    assert!(
        m.iter().any(|l| l.starts_with(
            "[Starved thermal] 1 of 4 spokes connect Pad T1 (GND) to Polygon GND_THERMAL (GND) when it is poured \
             on Top Layer"
        )),
        "{m:#?}"
    );
    assert_eq!(
        fills(&h),
        stored,
        "the pour for the spokes was made on a copy"
    );
    assert!(!h.state().project.as_ref().unwrap().is_dirty(V));
    // the report names the option and the row
    let report = dir
        .join("Violations")
        .join("Project Outputs for Violations")
        .join("Design Rule Check - Violations.html");
    let page = std::fs::read_to_string(&report).unwrap();
    assert!(
        page.contains("starved thermals on (below 50 % of the spokes"),
        "{page}"
    );
    assert!(page.contains("Starved thermal: 1 of 4 spokes"));
    // flag off → the row is gone, everything else stays
    open_window(&mut h);
    click(&mut h, "Report Options");
    click(&mut h, DrcFlag::ReportStarvedThermals.label());
    click(&mut h, "Run Design Rule Check");
    h.state_mut().drc_wait();
    h.run();
    h.run();
    let m2 = h.state().messages.clone();
    assert_eq!(count(&m2, "[Starved thermal] "), 0, "{m2:#?}");
    assert_eq!(count(&m2, "[Polygon neck] "), 1);
    assert_eq!(count(&m2, "[Un-Routed Net] "), 2);
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.drc[V].options.starved_thermals, None);
    let page = std::fs::read_to_string(&report).unwrap();
    assert!(page.contains("starved thermals off"), "{page}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-431: Acute Angle and SMD Neck-Down rules made in the rules editor can be ticked for the batch check (Online says
/// "batch check only") and the run finds what breaks them, also after save and reopen.
#[test]
fn acute_angle_and_smd_neck_down_rules_can_be_ticked_and_are_checked() {
    let (mut h, prj) = harness("q431");
    h.state_mut().open_rules_editor(DOC);
    h.run_steps(6);
    let ed = h.state_mut().rules_editor.as_mut().unwrap();
    ed.new_rule(&RuleType::AcuteAngle).expect("New Rule");
    let neck = ed.new_rule(&RuleType::SmdNeckDown).expect("New Rule");
    ed.set_param(neck, "PERCENT", "5.000");
    click(&mut h, "OK");
    assert!(h.state().rules_editor.is_none());
    open_window(&mut h);
    let ticked = |h: &Harness<'static, TracetiumApp>, list: DrcList, ty: &RuleType| {
        let w = h.state().drc_dialog.as_ref().unwrap();
        w.options.ticked(list, ty)
    };
    // ascending by rule name: Acute Angle is the first row
    click(&mut h, "Rule");
    for ty in [RuleType::AcuteAngle, RuleType::SmdNeckDown] {
        let w = h.state().drc_dialog.as_ref().unwrap();
        let state = |list| tr_ui::drc_dialog::tick_state(&w.options, list, &ty);
        assert_eq!(state(DrcList::Batch), Ok(()), "{ty:?}");
        assert_eq!(state(DrcList::Online), Err("batch check only"), "{ty:?}");
        // the sample board ticks every type, as a board of the reference tool does
        assert_eq!(ticked(&h, DrcList::Batch, &ty), Some(true), "{ty:?}");
    }
    for want in [false, true] {
        click(&mut h, "Batch Acute Angle");
        assert_eq!(
            ticked(&h, DrcList::Batch, &RuleType::AcuteAngle),
            Some(want)
        );
    }
    let online = ticked(&h, DrcList::Online, &RuleType::AcuteAngle);
    click(&mut h, "Online Acute Angle");
    assert_eq!(
        ticked(&h, DrcList::Online, &RuleType::AcuteAngle),
        online,
        "a greyed tick does not change"
    );
    let m = run_and_wait(&mut h);
    let rows = |m: &[String], p: &str| m.iter().filter(|l| l.starts_with(p)).count();
    println!("{m:#?}");
    let necks = rows(&m, "[SMD Neck-Down] ");
    assert!(necks >= 1, "{m:#?}");
    // saved and read back: the board asks for the same check and gets the same rows
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save(DOC)
        .expect("the board saves");
    let file = prj.parent().unwrap().join(DOC);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let r = tr_check::run_batch(
        &b,
        &tr_check::BatchOptions::for_board(&b),
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    let row = |ty| r.summary.iter().find(|s| s.ty == ty).unwrap();
    assert_eq!(row(RuleType::SmdNeckDown).count, necks);
    for ty in [RuleType::AcuteAngle, RuleType::SmdNeckDown] {
        assert_eq!(row(ty.clone()).state, tr_check::TypeState::Checked);
        assert_eq!(row(ty).rules, 1);
    }
}

/// Q-052 phase 6 (spec §8): on the sample board of the nine checks the Design Rule Checker ticks work for the
/// nine types (the three heavy ones say "batch check only" in the Online column), the run lists one row per type,
/// and a jump from a silkscreen row makes Top Overlay the current layer and selects the two culprits.
#[test]
fn more_violations_board_ticks_rows_and_the_jump_layer() {
    use tr_ui::drc_dialog::tick_state;
    const V: &str = "MoreViolations.PcbDoc";
    let dir = std::env::temp_dir().join(format!("tr-ui-drcdlg-{}-more", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("MoreViolations").join("MoreViolations.PrjPcb");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(V);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    open_window(&mut h);
    let nine = [
        (RuleType::SmdToCorner, true),
        (RuleType::ComponentClearance, true),
        (RuleType::SmdToPlane, false),
        (RuleType::DiffPairsRouting, false),
        (RuleType::MinimumSolderMaskSliver, false),
        (RuleType::SilkToSolderMaskClearance, true),
        (RuleType::SilkToSilkClearance, true),
        (RuleType::NetAntennae, true),
        (RuleType::SmdEntry, true),
    ];
    {
        let w = h.state().drc_dialog.as_ref().unwrap();
        for (ty, online) in &nine {
            assert_eq!(tick_state(&w.options, DrcList::Batch, ty), Ok(()), "{ty:?}");
            assert_eq!(
                tick_state(&w.options, DrcList::Online, ty),
                if *online {
                    Ok(())
                } else {
                    Err("batch check only")
                },
                "{ty:?}"
            );
        }
    }
    // a tick of one of them is a real tick: Batch Component Clearance off and on again (ascending by name: the
    // row is among the first)
    click(&mut h, "Rule");
    let before = h
        .state()
        .drc_dialog
        .as_ref()
        .unwrap()
        .options
        .ticked(DrcList::Batch, &RuleType::ComponentClearance);
    assert_eq!(before, Some(true));
    click(&mut h, "Batch Component Clearance");
    assert_eq!(
        h.state()
            .drc_dialog
            .as_ref()
            .unwrap()
            .options
            .ticked(DrcList::Batch, &RuleType::ComponentClearance),
        Some(false)
    );
    click(&mut h, "Batch Component Clearance");
    let m = run_and_wait(&mut h);
    let count = |prefix: &str| m.iter().filter(|l| l.starts_with(prefix)).count();
    for prefix in [
        "[SMD To Corner] ",
        "[Component Clearance] ",
        "[SMD To Plane] ",
        "[Differential Pairs Routing] net D_P",
        "[Minimum Solder Mask Sliver] ",
        "[Silk To Solder Mask Clearance] ",
        "[Silk To Silk Clearance] ",
        "[Net Antennae] ",
        "[SMD Entry] ",
    ] {
        assert_eq!(count(prefix), 1, "{prefix} in {m:#?}");
    }
    // the jump from the Silk To Silk row
    let line = m
        .iter()
        .position(|l| l.starts_with("[Silk To Silk Clearance] "))
        .unwrap();
    let current = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.layers.get(V).and_then(|l| l.current)
    };
    assert_ne!(
        current(&h),
        Some(tr_model::Layer::Overlay(tr_model::Side::Top))
    );
    assert!(h.state_mut().message_jump(line));
    h.run();
    assert_eq!(
        current(&h),
        Some(tr_model::Layer::Overlay(tr_model::Side::Top))
    );
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(
        p.board_selection.get(V).map(|s| s.len()),
        Some(2),
        "the text and the line"
    );
    // and from a copper row back to the top layer
    let line = m
        .iter()
        .position(|l| l.starts_with("[Net Antennae] "))
        .unwrap();
    assert!(h.state_mut().message_jump(line));
    h.run();
    assert_eq!(current(&h), Some(tr_model::Layer::Copper(0)));
}
