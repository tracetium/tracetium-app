//! QUEUE Q-050 (P-sch-pcb-0002, P-sch-pcb-0004, P-sch-pcb-0096, P-sch-pcb-0111): PCB → schematic on the sample
//! project. Design › Update Schematics lists the designator / comment / footprint differences as change rows for the
//! sheets in the Engineering Change Order window – ONE undo step per sheet, in sync after save + reopen. Project ›
//! Show Differences… lists every difference by comparison type with a decision per difference (impossible
//! directions greyed), builds ONE change order for both documents, writes a report and hands the tree to the
//! Differences panel, where a click on an object shows it in its document.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_conn::compare::{Decision, DiffType};
use tr_model::sch::{SchId, SchKind};
use tr_ui::differences::Side;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";
const UPDATE: &str = "Update Schematics in Demo.PrjPcb";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-back-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(app: &TracetiumApp) -> tr_model::Board {
    let p = app.project.as_ref().unwrap();
    p.boards
        .get(BOARD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .board()
        .clone()
}

/// Change the board component `des`: designator and comment the way its Properties do (one undo step each), the
/// footprint name directly.
fn edit_board(
    app: &mut TracetiumApp,
    des: &str,
    designator: Option<&str>,
    comment: Option<&str>,
    footprint: Option<&str>,
) {
    let id = board(app).component_by_designator(des).unwrap().id;
    let p = app.project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    if let Some(d) = designator {
        ed.set_component_text(id, tr_model::TextRole::Designator, d, "Change Designator");
    }
    if let Some(c) = comment {
        ed.set_component_text(id, tr_model::TextRole::Comment, c, "Change Comment");
    }
    if let Some(f) = footprint {
        ed.edit_with("Edit", |b| {
            b.component_mut(id).unwrap().footprint = f.to_string()
        });
    }
}

/// (designator, comment, footprint) of the sample's part R1 on Child.SchDoc as the sheet holds them.
fn sheet_r1(app: &TracetiumApp) -> (String, String, String) {
    let p = app.project.as_ref().unwrap();
    let sh = &p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap().sheet;
    let c = sh.of_kind(SchKind::Component).next().unwrap();
    let des = sh
        .children(c.id)
        .find(|o| o.kind == SchKind::Designator)
        .unwrap()
        .text
        .clone();
    let com = sh
        .children(c.id)
        .find(|o| o.kind == SchKind::Parameter && o.name == "Comment")
        .unwrap()
        .text
        .clone();
    let fp = sh
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Implementation && !o.deleted)
        .and_then(|o| o.props.get("ModelName"))
        .unwrap_or("")
        .to_string();
    (des, com, fp)
}

/// The sample part's objects: (component, footprint model).
fn r1_ids(app: &TracetiumApp) -> (SchId, SchId) {
    let p = app.project.as_ref().unwrap();
    let sh = &p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap().sheet;
    (
        sh.of_kind(SchKind::Component).next().unwrap().id,
        sh.of_kind(SchKind::Implementation).next().unwrap().id,
    )
}

fn sheet_depth(app: &TracetiumApp) -> usize {
    let p = app.project.as_ref().unwrap();
    p.sheets
        .get(CHILD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .undo_depth()
}

fn info(h: &Harness<'static, TracetiumApp>) -> String {
    h.state()
        .eco
        .as_ref()
        .and_then(|w| w.info.clone())
        .unwrap_or_default()
}

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn has_message(app: &TracetiumApp, start: &str) -> bool {
    app.messages.iter().any(|m| m.starts_with(start))
}

#[test]
fn an_in_sync_project_says_so_for_both_commands_and_opens_no_window() {
    let (mut h, dir) = harness("sync");
    menu(&mut h, "Design", UPDATE);
    assert!(h.state().eco.is_none() && h.state().differences.is_none());
    assert!(
        has_message(
            h.state(),
            "Update Schematics in Demo.PrjPcb: no differences (1 components, "
        ),
        "{:?}",
        h.state().messages
    );
    assert!(h
        .state()
        .toast
        .as_ref()
        .is_some_and(|t| t.text == "Update Schematics in Demo.PrjPcb: no differences"));
    menu(&mut h, "Project", "Show Differences…");
    assert!(h.state().eco.is_none() && h.state().differences.is_none());
    assert!(has_message(
        h.state(),
        "Show Differences: Demo.PrjPcb and Demo.PcbDoc have no differences"
    ));
    assert!(h
        .state()
        .toast
        .as_ref()
        .is_some_and(|t| t.text.ends_with("have no differences")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn update_schematics_takes_designator_comment_and_footprint_in_one_undo_step_and_is_in_sync_after_reopen(
) {
    let (mut h, dir) = harness("flow");
    edit_board(h.state_mut(), "R1", Some("R7"), Some("4k7"), Some("R0805"));
    h.run();
    assert_eq!(
        sheet_r1(h.state()),
        ("R1".into(), "10k".into(), "R0603".into())
    );
    let depth = sheet_depth(h.state());
    menu(&mut h, "Design", UPDATE);
    {
        let w = h.state().eco.as_ref().expect("the change order is open");
        assert_eq!(w.mode, tr_ui::eco::EcoMode::UpdateSchematics);
        assert!(w.list.is_empty(), "no board rows");
        let rows: Vec<String> = w
            .sheet
            .iter()
            .map(|r| format!("{}: {}", r.change.kind.title(), r.change.object()))
            .collect();
        assert_eq!(
            rows,
            [
                "Change Component Footprints: R1: R0603 -> R0805",
                "Change Component Designators: R1 -> R7",
                "Change Component Comments: R1: 10k -> 4k7",
            ]
        );
        assert_eq!(w.one_way, 0);
    }
    // the same window: title with the project, groups with counts, the sheet as the affected document
    h.get_by_label("Engineering Change Order – Demo.PrjPcb");
    for g in [
        "Change Component Footprints (1)",
        "Change Component Designators (1)",
        "Change Component Comments (1)",
    ] {
        h.get_by_label(g);
    }
    assert!(h.get_all_by_label("Child.SchDoc").count() >= 3);
    h.get_by_label("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled");
    // Enable: the designator row is switched off and on again with Space
    h.get_by_label("R1 -> R7").click();
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    h.get_by_label("3 changes: 2 will be executed, 0 wait for a disabled change, 1 disabled");
    h.key_press(egui::Key::Space);
    h.run();
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 3 passed, 0 failed");
    assert_eq!(sheet_depth(h.state()), depth, "Validate changes nothing");
    let board_depth = {
        let p = h.state().project.as_ref().unwrap();
        p.boards
            .get(BOARD)
            .unwrap()
            .as_ref()
            .ok()
            .unwrap()
            .ed
            .undo_depth()
    };
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 3 done, 0 failed");
    assert_eq!(
        sheet_r1(h.state()),
        ("R7".into(), "4k7".into(), "R0805".into())
    );
    assert_eq!(sheet_depth(h.state()), depth + 1, "ONE undo step");
    {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap();
        assert_eq!(ed.undo_label(), Some("Update Schematics"));
        assert!(ed.is_dirty());
        let lb = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap();
        assert_eq!(lb.ed.undo_depth(), board_depth, "the board is not touched");
    }
    assert!(
        has_message(
            h.state(),
            "Update Schematics in Demo.PrjPcb: 3 of 3 changes done; 1 sheet changed (Child.SchDoc)"
        ),
        "{:?}",
        h.state().messages
    );
    assert!(!h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("does not hold")));
    h.get_by_label("1 sheet changed – one undo step on that sheet");
    // the report lists the sheet rows with their document
    h.get_by_label("Report Changes…").click();
    h.run();
    let html = std::fs::read_to_string(
        dir.join("Project Outputs for Demo")
            .join("Change Order Report - Demo.html"),
    )
    .unwrap();
    assert!(
        html.contains("Change Component Designators (1)")
            && html.contains("R1 -&gt; R7")
            && html.contains("<td>Child.SchDoc</td>"),
        "{html}"
    );
    // cross probe of a sheet row: the part on its sheet
    let first = h.state().eco.as_ref().unwrap().sheet[0].id;
    assert!(h.state_mut().eco_probe(first));
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(CHILD));
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().eco.is_none());
    // a second comparison finds nothing, both ways
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0));
    // Undo on the sheet restores all three, Redo brings them back
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(CHILD).unwrap().undo());
    }
    assert_eq!(
        sheet_r1(h.state()),
        ("R1".into(), "10k".into(), "R0603".into())
    );
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(CHILD).unwrap().redo());
    }
    assert_eq!(
        sheet_r1(h.state()),
        ("R7".into(), "4k7".into(), "R0805".into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn designator_and_comment_taken_back_are_in_sync_after_save_and_reopen() {
    let (mut h, dir) = harness("reopen");
    edit_board(h.state_mut(), "R1", Some("R7"), Some("4k7"), None);
    h.run();
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(2));
    assert_eq!(h.state_mut().eco_execute(), 2);
    h.state_mut().eco_close();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(
        again.open_update_schematics(BOARD),
        Some(0),
        "{:?}",
        again.messages
    );
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    assert_eq!(again.open_differences(BOARD), Some(0));
    assert_eq!(sheet_r1(&again).0, "R7");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rows_that_cannot_be_done_say_why_and_one_way_differences_lead_to_the_differences_window() {
    let (mut h, dir) = harness("refuse");
    // the part's designator is locked; its comment shows another parameter
    {
        let (c, _) = r1_ids(h.state());
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        ed.modify(c, "Lock", |o| o.props.set("DesignatorLocked", "T"));
    }
    edit_board(h.state_mut(), "R1", Some("R7"), None, Some("R0805"));
    // … and one pad of the board lost its net: a difference the schematic cannot take
    {
        let b = board(h.state());
        let r = b.component_by_designator("R7").unwrap().id;
        let pad = b.pads_of(r).find(|p| p.net.is_some()).unwrap().id;
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(BOARD)
            .unwrap()
            .edit_with("Edit", |b| b.pad_mut(pad).unwrap().net = None);
    }
    h.run();
    menu(&mut h, "Design", UPDATE);
    assert_eq!(h.state().eco.as_ref().unwrap().one_way, 1);
    h.get_by_label("1 difference(s) cannot be changed in the schematic –");
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 1 passed, 1 failed");
    h.get_by_label("the designator of R1 is locked");
    let depth = sheet_depth(h.state());
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 1 done, 1 failed");
    assert_eq!(sheet_r1(h.state()).2, "R0805");
    assert_eq!(sheet_r1(h.state()).0, "R1", "the locked designator stays");
    assert_eq!(sheet_depth(h.state()), depth + 1);
    assert!(has_message(
        h.state(),
        "[Error] Change Component Designators R1 -> R7 (Child.SchDoc): the designator of R1 is locked"
    ));
    // Show Differences… from the change order: the window closes, the differences are listed
    h.get_by_label("Show Differences…").click();
    h.run();
    assert!(h.state().eco.is_none());
    let types: Vec<DiffType> = h
        .state()
        .differences
        .as_ref()
        .expect("the Differences window")
        .diffs
        .items
        .iter()
        .map(|d| d.ty)
        .collect();
    assert_eq!(
        types,
        [DiffType::DifferentDesignator, DiffType::ExtraPinInNet]
    );
    h.state_mut().differences = None;
    // only the pin difference left: Update Schematics has no row to offer and shows the differences instead
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let (c, _) = r1_ids_of(p);
        p.editor(CHILD)
            .unwrap()
            .modify(c, "Unlock", |o| o.props.remove("DesignatorLocked"));
    }
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    assert_eq!(h.state_mut().eco_execute(), 1);
    h.state_mut().eco_close();
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    assert!(h.state().eco.is_none());
    assert_eq!(
        h.state().differences.as_ref().unwrap().diffs.items.len(),
        1,
        "the Differences window opens directly"
    );
    assert!(has_message(
        h.state(),
        "Update Schematics in Demo.PrjPcb: 1 difference(s), none of them can be changed in the schematic"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

fn r1_ids_of(p: &tr_ui::project::OpenProject) -> (SchId, SchId) {
    let sh = &p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap().sheet;
    (
        sh.of_kind(SchKind::Component).next().unwrap().id,
        sh.of_kind(SchKind::Implementation).next().unwrap().id,
    )
}

#[test]
fn a_change_order_goes_stale_when_a_sheet_is_edited_behind_it() {
    let (mut h, dir) = harness("stale");
    edit_board(h.state_mut(), "R1", None, Some("4k7"), None);
    h.run();
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    h.run();
    {
        let (c, _) = r1_ids(h.state());
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().move_by(
            &[c],
            tr_model::Point::new(tr_model::mil(100.0), 0),
            "Move",
        );
    }
    h.run();
    h.get_by_label(
        "A document changed since this list was made – close the window and run Update Schematics again.",
    );
    assert_eq!(
        h.state_mut().eco_execute(),
        0,
        "a stale list is not executed"
    );
    assert_eq!(sheet_r1(h.state()).1, "10k");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board says comment 4k7; the sheet says footprint R0805 (the board: R0603).
fn two_differences(h: &mut Harness<'static, TracetiumApp>) {
    edit_board(h.state_mut(), "R1", None, Some("4k7"), None);
    let (_, m) = r1_ids(h.state());
    let p = h.state_mut().project.as_mut().unwrap();
    p.editor(CHILD)
        .unwrap()
        .modify(m, "Change Footprint", |o| o.props.set("ModelName", "R0805"));
    h.run();
}

#[test]
fn show_differences_decisions_in_opposite_directions_execute_from_one_change_order() {
    let (mut h, dir) = harness("diff");
    two_differences(&mut h);
    menu(&mut h, "Project", "Show Differences…");
    h.get_by_label("Differences between Top.SchDoc and Demo.PcbDoc");
    h.get_by_label("Different Footprints (1)");
    h.get_by_label("Different Comments (1)");
    h.get_by_label("2 differences: 0 update Demo.PcbDoc, 0 update Top.SchDoc, 2 no updates");
    {
        let w = h.state().differences.as_ref().unwrap();
        assert!(w
            .diffs
            .items
            .iter()
            .all(|d| d.decision == Decision::NoChange));
        assert_eq!(w.lines().len(), 4);
    }
    // nothing decided: no change order
    assert_eq!(h.state_mut().differences_create_eco(), 0);
    assert!(h.state().eco.is_none());
    // the decision of the footprint difference: its ECO Decision window, the schematic is updated
    assert_eq!(h.get_all_by_label("No Updates").count(), 2);
    h.get_all_by_label("No Updates").next().unwrap().click();
    h.run();
    h.get_by_label("ECO Decision");
    h.get_by_label("← update Top.SchDoc").click();
    h.run();
    assert!(h.state().differences.as_ref().unwrap().deciding.is_none());
    // the comment goes to the board (Enter on the focused row opens the same window)
    h.get_by_label("R1: 4k7").click();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("ECO Decision");
    h.get_by_label("→ update Demo.PcbDoc").click();
    h.run();
    h.get_by_label("2 differences: 1 update Demo.PcbDoc, 1 update Top.SchDoc, 0 no updates");
    {
        let w = h.state().differences.as_ref().unwrap();
        let d: Vec<(DiffType, Decision)> =
            w.diffs.items.iter().map(|d| (d.ty, d.decision)).collect();
        assert_eq!(
            d,
            [
                (DiffType::DifferentFootprint, Decision::UpdateDesign),
                (DiffType::DifferentComment, Decision::UpdateBoard)
            ]
        );
        // the change-order columns follow the decisions
        assert_eq!(
            w.diffs.action(1),
            ("Modify", "R1: R0805 -> R0603".to_string(), Some(false))
        );
        assert_eq!(
            w.diffs.action(2),
            ("Modify", "R1: 4k7 -> 10k".to_string(), Some(true))
        );
    }
    h.get_by_label("Create Engineering Change Order…").click();
    h.run();
    assert!(h.state().differences.is_none(), "the window hands over");
    {
        let w = h.state().eco.as_ref().expect("the change order");
        assert_eq!(w.mode, tr_ui::eco::EcoMode::Mixed);
        assert_eq!((w.list.changes.len(), w.sheet.len()), (1, 1));
    }
    h.get_by_label("Engineering Change Order – Demo.PrjPcb");
    h.get_by_label("Change Component Comments (1)");
    h.get_by_label("Change Component Footprints (1)");
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 2 passed, 0 failed");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 2 done, 0 failed");
    assert_eq!(
        sheet_r1(h.state()).2,
        "R0603",
        "the sheet took the footprint"
    );
    assert_eq!(
        board(h.state())
            .component_by_designator("R1")
            .unwrap()
            .comment,
        "10k",
        "the board took the comment"
    );
    assert!(has_message(
        h.state(),
        "Update PCB Document Demo.PcbDoc: 1 of 1 changes done"
    ));
    assert!(has_message(
        h.state(),
        "Update Schematics in Demo.PrjPcb: 1 of 1 changes done"
    ));
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(h.state_mut().open_differences(BOARD), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn impossible_directions_are_greyed_and_bulk_commands_skip_them() {
    let (mut h, dir) = harness("grey");
    two_differences(&mut h);
    // a pad without its net: only the board can be changed
    {
        let b = board(h.state());
        let r = b.component_by_designator("R1").unwrap().id;
        let pad = b.pads_of(r).find(|p| p.net.is_some()).unwrap().id;
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(BOARD)
            .unwrap()
            .edit_with("Edit", |b| b.pad_mut(pad).unwrap().net = None);
    }
    h.run();
    assert_eq!(h.state_mut().open_differences(BOARD), Some(3));
    h.run();
    h.get_by_label("Extra Pins In Nets (1)");
    let pin = {
        let w = h.state().differences.as_ref().unwrap();
        let d = w
            .diffs
            .items
            .iter()
            .find(|d| d.ty == DiffType::ExtraPinInNet)
            .unwrap();
        assert!(w.diffs.can(d.id, Decision::UpdateDesign).is_err());
        d.id
    };
    // its ECO Decision window: the schematic direction is disabled and says why
    h.state_mut().differences.as_mut().unwrap().deciding = Some(pin);
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("← update Top.SchDoc"))
            .is_disabled()
    );
    h.get_by_label_contains("only the board can be changed");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().differences.as_ref().unwrap().deciding.is_none());
    assert!(
        h.state().differences.is_some(),
        "Esc closed the small window only"
    );
    // bulk: all to the schematic – the pin difference is skipped and counted
    {
        let w = h.state_mut().differences.as_mut().unwrap();
        let all: Vec<u32> = w.diffs.items.iter().map(|d| d.id).collect();
        w.decide(&all, Decision::UpdateDesign);
        assert_eq!(
            w.info.as_deref(),
            Some("2 difference(s): ← update Top.SchDoc; 1 skipped – that direction is not possible for them")
        );
        assert_eq!(w.diffs.counts(), (0, 2, 1));
        // reverse: everything that was decided goes to the board
        w.reverse(&all);
        assert_eq!(w.diffs.counts(), (2, 0, 1));
        // same kind / selection
        w.click(pin, false, false);
        let sel: Vec<u32> = w.selected.iter().copied().collect();
        w.decide(&sel, Decision::UpdateBoard);
        assert_eq!(w.diffs.counts(), (3, 0, 0));
        w.decide(&all, Decision::NoChange);
        assert_eq!(w.diffs.counts(), (0, 0, 3));
    }
    h.run();
    // the right-click menu of a row carries the bulk commands
    h.get_by_label("R1: 4k7").click_secondary();
    h.run();
    for item in [
        "Create Change Order",
        "Generate Report",
        "Update All in >> Demo.PcbDoc",
        "Update All in << Top.SchDoc",
        "Reverse Direction For All",
        "Set No Action For All",
        "Update Same Kind in >> Demo.PcbDoc",
        "Update Selected in << Top.SchDoc",
        "Invert Selection",
        "Expand All",
        "Contract All",
        "Cross Probe",
    ] {
        h.get_by_label(item);
    }
    h.get_by_label("Update All in >> Demo.PcbDoc").click();
    h.run();
    assert_eq!(
        h.state().differences.as_ref().unwrap().diffs.counts(),
        (3, 0, 0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kb_0289_the_report_is_written_with_markup_characters_escaped() {
    let (mut h, dir) = harness("report");
    edit_board(h.state_mut(), "R1", None, Some("<1k & \"x\">"), None);
    h.run();
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    h.run();
    h.get_by_label("Report Differences…").click();
    h.run();
    let path = dir
        .join("Project Outputs for Demo")
        .join("Differences Report - Demo.html");
    let html = std::fs::read_to_string(&path).expect("report written");
    assert!(
        html.contains("R1: &lt;1k &amp; &quot;x&quot;&gt;") && !html.contains("<1k"),
        "{html}"
    );
    assert!(html.contains("Different Comments (1)") && html.contains("No Updates"));
    assert!(has_message(h.state(), "Differences Report → "));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explore_differences_fills_the_panel_and_a_click_shows_the_object() {
    let (mut h, dir) = harness("panel");
    // without a comparison the panel says what to do
    menu(&mut h, "View", "Panels › Differences");
    h.get_by_label("No comparison yet – Project › Show Differences…");
    two_differences(&mut h);
    assert_eq!(h.state_mut().open_differences(BOARD), Some(2));
    h.run();
    h.get_by_label("Explore Differences").click();
    h.run();
    assert!(h.state().differences.is_none(), "the window closes");
    h.get_by_label("Differences between Top.SchDoc and Demo.PcbDoc (2)");
    h.get_by_label("Different Footprints (1)");
    h.get_by_label("Different Comments (1)");
    h.get_by_label("Top.SchDoc: R1: R0805");
    // a click on the board object of the comment difference: the board in front, the component selected
    h.state_mut().open_document(CHILD);
    h.run();
    h.get_by_label("Demo.PcbDoc: R1: 4k7").click();
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    let r1 = board(h.state()).component_by_designator("R1").unwrap().id;
    {
        let p = h.state().project.as_ref().unwrap();
        assert_eq!(
            p.board_selection.get(BOARD).cloned().unwrap_or_default(),
            vec![tr_model::ObjectId::from(r1)]
        );
        assert_eq!(
            h.state().differences_panel.as_ref().unwrap().selected,
            Some((2, Side::Board))
        );
    }
    // … and on the schematic object: the sheet in front, the part selected
    h.get_by_label("Top.SchDoc: R1: 10k").click();
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(CHILD));
    {
        let (c, _) = r1_ids(h.state());
        let p = h.state().project.as_ref().unwrap();
        assert_eq!(p.selection.get(CHILD).cloned().unwrap_or_default(), vec![c]);
    }
    // an edit of a compared document: the panel says its comparison is stale
    edit_board(h.state_mut(), "R1", None, Some("1k"), None);
    h.run();
    h.get_by_label("stale – a compared document was edited since this comparison");
    // a change order executed for this board refreshes the panel
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(2));
    assert_eq!(h.state_mut().eco_execute(), 2);
    h.state_mut().eco_close();
    h.run();
    h.get_by_label("Differences between Top.SchDoc and Demo.PcbDoc (0)");
    h.get_by_label("No differences.");
    // a new comparison clears the panel; so does closing the project
    edit_board(h.state_mut(), "R1", None, Some("2k"), None);
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    assert!(h.state().differences_panel.is_none());
    h.run();
    h.get_by_label("No comparison yet – Project › Show Differences…");
    h.state_mut().differences_explore();
    assert!(h.state().differences_panel.is_some());
    h.state_mut().close_project_now();
    assert!(h.state().differences_panel.is_none() && h.state().differences.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_two_boards_the_board_is_chosen_first() {
    let (mut h, dir) = harness("choose");
    h.state_mut()
        .add_new_document(tr_ui::adddoc::NewDocKind::Pcb)
        .unwrap();
    h.run();
    assert_eq!(h.state().pcb_docs().len(), 2);
    edit_board(h.state_mut(), "R1", None, Some("4k7"), None);
    menu(&mut h, "Project", "Show Differences…");
    h.get_by_label("Choose Documents to Compare");
    assert!(h.state().differences.is_none());
    let c = h.state().differences_choose.as_ref().unwrap();
    assert_eq!(c.boards.len(), 2);
    let demo = c.boards.iter().position(|b| b == BOARD).unwrap();
    let other = 1 - demo;
    h.state_mut().differences_choose.as_mut().unwrap().pick = other;
    h.run();
    // (the board is also a tab title: the row of the window is the last node of that name)
    h.get_all_by_label("Demo.PcbDoc").last().unwrap().click();
    h.run();
    assert_eq!(h.state().differences_choose.as_ref().unwrap().pick, demo);
    h.get_by_label("OK").click();
    h.run();
    assert!(
        h.state().differences_choose.is_none(),
        "{:?}",
        h.state().messages
    );
    assert_eq!(h.state().differences.as_ref().unwrap().board, BOARD);
    // Esc closes the chooser without a comparison
    h.state_mut().differences = None;
    h.state_mut().show_differences_command();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().differences_choose.is_none() && h.state().differences.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_part_properties_show_and_change_the_footprint() {
    let (mut h, dir) = harness("prop");
    h.state_mut().open_document(CHILD);
    {
        let (c, _) = r1_ids(h.state());
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.insert(CHILD.to_string(), vec![c]);
    }
    h.run();
    h.get_by_label("Footprint");
    {
        let f = h
            .query_all(by().role(Role::TextInput))
            .find(|n| n.value().as_deref() == Some("R0603"))
            .expect("the Footprint field");
        f.focus();
    }
    h.run();
    h.key_press(egui::Key::End);
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text("X");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let fp = sheet_r1(h.state()).2;
    assert_eq!(fp, "R0603X");
    {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap();
        assert_eq!(ed.undo_label(), Some("Change Footprint"));
    }
    // … and the board comparison sees it
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_part_properties_give_a_footprint_to_a_part_without_one() {
    let (mut h, dir) = harness("propadd");
    h.state_mut().open_document(CHILD);
    let (c, model) = r1_ids(h.state());
    {
        let ed = h.state_mut().project.as_mut().unwrap();
        let ed = ed.editor(CHILD).unwrap();
        let list = ed.sheet.get(model).unwrap().owner.unwrap();
        ed.delete(&[model, list], "Delete");
        assert!(tr_ui::place::current_footprint(&ed.sheet, c).is_none());
    }
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(CHILD.to_string(), vec![c]);
    h.run();
    let row = h.get_by_label("Footprint").rect().center().y;
    h.query_all(by().role(Role::TextInput))
        .find(|n| (n.rect().center().y - row).abs() < 6.0)
        .expect("the Footprint field")
        .focus();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text("R0805");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    assert_eq!(ed.undo_label(), Some("Add Footprint"));
    // the saved sheet has the footprint
    p.save(CHILD).unwrap();
    let mut again = TracetiumApp::new();
    let prj = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| Some(e.ok()?.path()))
        .find(|p| p.extension().is_some_and(|x| x == "PrjPcb"))
        .expect("the project file");
    again.open_project(&prj).unwrap();
    again.open_document(CHILD);
    let sheet = &again.project.as_mut().unwrap().editor(CHILD).unwrap().sheet;
    let names: Vec<String> = sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Component)
        .filter_map(|o| Some(tr_ui::place::current_footprint(sheet, o.id)?.1))
        .collect();
    assert!(names.contains(&"R0805".to_string()), "{names:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Take the link of the board component `des` away (a board that was pasted or placed by hand).
fn unlink(app: &mut TracetiumApp, des: &str) {
    let id = board(app).component_by_designator(des).unwrap().id;
    let p = app.project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap().edit_with("Edit", |b| {
        b.component_mut(id)
            .unwrap()
            .source
            .as_mut()
            .unwrap()
            .unique_id
            .clear()
    });
}

fn link_of(app: &TracetiumApp, des: &str) -> String {
    board(app)
        .component_by_designator(des)
        .and_then(|c| c.source.clone())
        .map(|s| s.unique_id)
        .unwrap_or_default()
}

#[test]
fn component_links_pairs_by_designator_and_writes_the_link_in_one_undo_step() {
    let (mut h, dir) = harness("links");
    // in sync: one matched pair, nothing to write
    menu(&mut h, "Project", "Component Links…");
    h.get_by_label("Edit Component Links – Demo.PcbDoc");
    h.get_by_label("Un-Matched Components – schematic (0)");
    h.get_by_label("Un-Matched Components – board (0)");
    h.get_by_label("Matched Components (1)");
    h.get_by_label("R1 ↔ R1  ·  R0603");
    h.get_by_label("Perform Update will write 0 link(s) and remove 0");
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Perform Update"))
            .is_disabled()
    );
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().complinks.is_none());

    // KB-0354 / KB-0078: the board component lost its link – 1 + 1 unmatched
    unlink(h.state_mut(), "R1");
    h.run();
    let depth = {
        let p = h.state().project.as_ref().unwrap();
        p.boards
            .get(BOARD)
            .unwrap()
            .as_ref()
            .ok()
            .unwrap()
            .ed
            .undo_depth()
    };
    menu(&mut h, "Project", "Component Links…");
    h.get_by_label("Un-Matched Components – schematic (1)");
    h.get_by_label("Un-Matched Components – board (1)");
    h.get_by_label("Matched Components (0)");
    h.get_by_label("R1  ·  10k  ·  R0603  ·  Child.SchDoc");
    h.get_by_label("R1  ·  10k  ·  R0603");
    // Add Pairs Matched By Designator (the default)
    {
        let w = h.state().complinks.as_ref().unwrap();
        assert!(w.by.designator && !w.by.comment && !w.by.footprint);
    }
    h.get_by_label("Add Pairs").click();
    h.run();
    h.get_by_label("1 pairs added");
    h.get_by_label("Matched Components (1)");
    h.get_by_label("R1 ↔ R1  ·  R0603  (not written yet)");
    h.get_by_label("Perform Update will write 1 link(s) and remove 0");
    assert_eq!(
        link_of(h.state(), "R1"),
        "",
        "nothing is written before Perform Update"
    );
    h.get_by_label("Perform Update").click();
    h.run();
    // the summary window; Messages has the same lines
    h.get_by_label("Component Links – Update");
    assert!(
        h.get_all_by_label("Link Modified: 1 · Link Removed: 0")
            .count()
            >= 1
    );
    h.get_by_label("Link Modified: R1 → \\CHILDSHT\\ABCDEFGH");
    assert!(has_message(
        h.state(),
        "Component Links Demo.PcbDoc: Link Modified: 1 · Link Removed: 0"
    ));
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().complinks.as_ref().unwrap().summary.is_none());
    assert_eq!(link_of(h.state(), "R1"), "\\CHILDSHT\\ABCDEFGH");
    {
        let p = h.state().project.as_ref().unwrap();
        let ed = &p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().ed;
        assert_eq!(ed.undo_depth(), depth + 1, "ONE undo step");
        assert_eq!(ed.undo_label(), Some("Component Links"));
    }
    h.get_by_label("R1 ↔ R1  ·  R0603");
    h.get_by_label("Close").click();
    h.run();
    // Update PCB Document proposes nothing for the component (no add / remove / link row)
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0));
    // saved and opened again: the file has the link
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    again.open_document(BOARD);
    assert_eq!(link_of(&again, "R1"), "\\CHILDSHT\\ABCDEFGH");
    assert_eq!(again.open_eco(BOARD), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn component_links_match_and_unmatch_by_hand_and_a_removed_link_is_asked_about() {
    let (mut h, dir) = harness("linkhand");
    assert!(h.state_mut().open_component_links(BOARD));
    h.run();
    // unmatch the pair: `<` needs a selection
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("<")).is_disabled());
    h.get_by_label("R1 ↔ R1  ·  R0603").click();
    h.run();
    h.get_by_label("<").click();
    h.run();
    h.get_by_label("1 pair unmatched");
    h.get_by_label("Matched Components (0)");
    h.get_by_label("Perform Update will write 0 link(s) and remove 1");
    // Perform Update asks before a link is removed; Cancel writes nothing
    h.get_by_label("Perform Update").click();
    h.run();
    h.get_by_label("1 existing link(s) will be removed. Continue?");
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(link_of(h.state(), "R1"), "\\CHILDSHT\\ABCDEFGH");
    h.get_by_label("Perform Update: cancelled – nothing was written");
    // match it again by hand: one of each list, then `>`
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(">")).is_disabled());
    h.get_by_label("R1  ·  10k  ·  R0603  ·  Child.SchDoc")
        .click();
    h.run();
    h.get_by_label("R1  ·  10k  ·  R0603").click();
    h.run();
    h.get_by_label(">").click();
    h.run();
    h.get_by_label("1 pair matched");
    h.get_by_label("R1 ↔ R1  ·  R0603");
    h.get_by_label("Perform Update will write 0 link(s) and remove 0");
    // `<<` unmatches all; Continue removes the link (one undo step), the summary says so
    h.get_by_label("<<").click();
    h.run();
    h.get_by_label("Perform Update").click();
    h.run();
    h.get_by_label("Continue").click();
    h.run();
    h.get_by_label("Component Links – Update");
    h.get_by_label("Link Removed: R1");
    assert_eq!(link_of(h.state(), "R1"), "");
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().complinks.as_ref().unwrap().summary.is_none());
    h.get_by_label("Un-Matched Components – board (1)");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().undo());
    }
    assert_eq!(link_of(h.state(), "R1"), "\\CHILDSHT\\ABCDEFGH");
    h.run();
    h.get_by_label(
        "A document changed since these lists were made – close the window and open Component Links again.",
    );
    assert!(
        h.state_mut().links_perform_update(true).is_none(),
        "stale lists write nothing"
    );
    // on a sheet the command says to make the board active
    h.state_mut().complinks = None;
    h.state_mut().open_document(CHILD);
    h.run();
    h.state_mut().component_links_command();
    assert!(h.state().complinks.is_none());
    assert!(has_message(
        h.state(),
        "[Error] Component Links: make the board active first"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removed_link_is_stored_by_the_board_file() {
    let (mut h, dir) = harness("linkfile");
    assert!(h.state_mut().open_component_links(BOARD));
    assert!(h.state_mut().links_unpair(true));
    assert_eq!(h.state_mut().links_perform_update(true), Some((0, 1)));
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    again.open_document(BOARD);
    assert_eq!(link_of(&again, "R1"), "", "read back as no link");
    // 1 + 1 unmatched; Add Pairs + Perform Update link it again
    assert!(again.open_component_links(BOARD));
    {
        let w = again.complinks.as_ref().unwrap();
        assert_eq!(
            (
                w.state.unmatched_design.len(),
                w.state.unmatched_board.len()
            ),
            (1, 1)
        );
    }
    assert_eq!(again.links_add_pairs(), (1, 0));
    assert_eq!(again.links_perform_update(false), Some((1, 0)));
    assert_eq!(link_of(&again, "R1"), "\\CHILDSHT\\ABCDEFGH");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_window_of_the_item_closes_by_esc() {
    let (mut h, dir) = harness("esc");
    edit_board(h.state_mut(), "R1", None, Some("4k7"), None);
    h.run();
    // the change order with sheet rows
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    h.run();
    h.get_by_label("Engineering Change Order – Demo.PrjPcb");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().eco.is_none());
    assert_eq!(sheet_r1(h.state()).1, "10k", "closing executes nothing");
    // the Differences window
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().differences.is_none());
    // Edit Component Links
    assert!(h.state_mut().open_component_links(BOARD));
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().complinks.is_none());
    // the commands are in the command palette
    for (label, keys) in [
        ("Design › Update Schematics", ""),
        ("Project › Show Differences…", ""),
        ("Project › Component Links…", ""),
    ] {
        assert!(tr_ui::palette::PaletteCmd::ALL
            .iter()
            .any(|c| c.label() == label && c.keys() == keys));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn d_u_on_a_board_is_update_schematics_and_on_a_sheet_update_pcb_document() {
    let (mut h, dir) = harness("chord");
    edit_board(h.state_mut(), "R1", None, Some("4k7"), None);
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    h.key_press(egui::Key::D);
    h.run();
    h.key_press(egui::Key::U);
    h.run();
    assert_eq!(
        h.state().eco.as_ref().map(|w| w.mode),
        Some(tr_ui::eco::EcoMode::UpdateSchematics)
    );
    h.state_mut().eco = None;
    h.state_mut().open_document(CHILD);
    h.run();
    h.key_press(egui::Key::D);
    h.run();
    h.key_press(egui::Key::U);
    h.run();
    assert_eq!(
        h.state().eco.as_ref().map(|w| w.mode),
        Some(tr_ui::eco::EcoMode::UpdatePcb)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// KB-0145: project variants name their components by designator (the `[ProjectVariant]` sections of the project
/// file). A designator taken back from the board renames the sheet part and (Q-104) the variant rows follow it.
#[test]
fn kb_0145_variant_rows_follow_a_designator_taken_back_from_the_board() {
    let (mut h, dir) = harness("variant");
    {
        let prj = dir.join("Demo.PrjPcb");
        let mut text = std::fs::read_to_string(&prj).unwrap();
        text.push_str("[ProjectVariant1]\r\nDescription=Lite\r\nVariationCount=1\r\nVariation1=Designator=R1|UniqueId=\\CHILDSHT\\ABCDEFGH|Kind=1|AlternatePart=\r\n");
        std::fs::write(&prj, text).unwrap();
        let p = h.state().project.as_ref().unwrap();
        assert!(p.variants()[0].not_fitted.contains("R1"));
    }
    edit_board(h.state_mut(), "R1", Some("R7"), None, None);
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    assert_eq!(h.state_mut().eco_execute(), 1);
    let p = h.state().project.as_ref().unwrap();
    assert!(
        p.variants()[0].not_fitted.contains("R7"),
        "{:?}",
        p.variants()[0].not_fitted
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sample part's parameters on Child.SchDoc (name, text), Comment left out, in sheet order.
fn sheet_params(app: &TracetiumApp) -> Vec<(String, String)> {
    let p = app.project.as_ref().unwrap();
    let sh = &p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap().sheet;
    let c = sh.of_kind(SchKind::Component).next().unwrap();
    sh.children(c.id)
        .filter(|o| o.kind == SchKind::Parameter && o.name != "Comment" && !o.deleted)
        .map(|o| (o.name.clone(), o.text.clone()))
        .collect()
}

/// QUEUE Q-117 (Q-054 leftover): a parameter difference goes back to the sheet. The board's list of R1 (a changed
/// value, a parameter only the board has, a sheet parameter the board lacks) is taken by Design › Update Schematics
/// as ONE row of the group Change Component Parameters; the sheet then holds the board's list (the new parameter
/// hidden), Undo / Redo is one step, and after save + reopen neither direction finds a difference.
#[test]
fn a_parameter_difference_goes_back_to_the_sheet() {
    let (mut h, dir) = harness("params");
    {
        let st = h.state_mut();
        let p = st.project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let part = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        let at = ed.sheet.get(part).unwrap().location;
        for (n, v) in [("Tolerance", "5%"), ("Old", "x")] {
            ed.add(
                tr_io_refeda::schdoc::new::parameter(part, at, n, v),
                "Add Parameter",
            );
        }
    }
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(BOARD).unwrap();
        ed.edit_with("Edit", |b| {
            b.component_mut(id).unwrap().user_parameters = Some(vec![
                ("Tolerance".to_string(), "1%".to_string()),
                ("Rating".to_string(), "0.1W".to_string()),
            ])
        });
    }
    h.run();
    // Show Differences: the parameter difference can go either way now
    assert!(h.state_mut().open_differences(BOARD).is_some());
    let d = h.state().differences.as_ref().unwrap().diffs.clone();
    h.state_mut().differences = None;
    let p = d
        .items
        .iter()
        .find(|i| i.ty == DiffType::DifferentParameters)
        .unwrap();
    let back = p.to_design.as_ref().expect("the way back exists");
    assert_eq!(back.kind, tr_conn::compare::SheetProp::Parameters);
    assert_eq!(
        back.object(),
        "R1: 1 changed (Tolerance), 1 new (Rating), 1 removed (Old)"
    );
    assert!(d.can(p.id, Decision::UpdateDesign).is_ok());
    // Design › Update Schematics: ONE row
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    h.run();
    h.get_by_label("Change Component Parameters (1)");
    assert_eq!(h.state_mut().eco_execute(), 1);
    h.state_mut().eco_close();
    assert_eq!(
        sheet_params(h.state()),
        vec![
            ("Tolerance".to_string(), "1%".to_string()),
            ("Rating".to_string(), "0.1W".to_string()),
        ]
    );
    {
        let p = h.state().project.as_ref().unwrap();
        let sh = &p.sheets.get(CHILD).unwrap().as_ref().ok().unwrap().sheet;
        let rating = sh
            .of_kind(SchKind::Parameter)
            .find(|o| o.name == "Rating" && !o.deleted)
            .unwrap();
        assert!(rating.hidden, "a parameter the update adds is hidden");
    }
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0));
    // ONE undo step on the sheet
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(CHILD).unwrap().undo());
    }
    assert_eq!(
        sheet_params(h.state()),
        vec![
            ("Tolerance".to_string(), "5%".to_string()),
            ("Old".to_string(), "x".to_string()),
        ]
    );
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(CHILD).unwrap().redo());
    }
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(
        again.open_update_schematics(BOARD),
        Some(0),
        "{:?}",
        again.messages
    );
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    assert_eq!(
        sheet_params(&again),
        vec![
            ("Tolerance".to_string(), "1%".to_string()),
            ("Rating".to_string(), "0.1W".to_string()),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-117: a parameter whose sheet text shows another parameter (`=Value`) is not overwritten – the
/// difference goes to the board only and says which parameter to change.
#[test]
fn a_parameter_that_shows_another_one_does_not_go_back() {
    let (mut h, dir) = harness("paramref");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let part = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        let at = ed.sheet.get(part).unwrap().location;
        ed.add(
            tr_io_refeda::schdoc::new::parameter(part, at, "Title", "=Comment"),
            "Add Parameter",
        );
    }
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(BOARD).unwrap();
        ed.edit_with("Edit", |b| {
            b.component_mut(id).unwrap().user_parameters =
                Some(vec![("Title".to_string(), "other".to_string())])
        });
    }
    h.run();
    assert!(h.state_mut().open_differences(BOARD).is_some());
    let d = h.state().differences.as_ref().unwrap().diffs.clone();
    h.state_mut().differences = None;
    let p = d
        .items
        .iter()
        .find(|i| i.ty == DiffType::DifferentParameters)
        .unwrap();
    assert!(p.to_design.is_none());
    assert_eq!(
        d.can(p.id, Decision::UpdateDesign),
        Err("parameter Title shows =Comment; change that parameter".to_string())
    );
    let _ = std::fs::remove_dir_all(&dir);
}
