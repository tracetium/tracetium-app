//! Q-460 (data loss): a window with waiting changes stayed open while another project was opened and wrote them into the
//! document of the same name there. Every window closes with its project; changes nobody applied are asked about first.
//! Two copies of the synthetic sample project, so every document name exists in both.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tr_model::{DrcFlag, Point};
use tr_ui::project_windows::Gone;
use tr_ui::{closecmd::CloseScope, grids::GridMenuCmd, AppRequest, TracetiumApp};

const BOARD: &str = "Demo.PcbDoc";
const SHEET: &str = "Child.SchDoc";

/// The first project open with its board and a sheet; returns the project files of both.
fn two_projects(tag: &str) -> (TracetiumApp, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-prjwin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let first = tr_io_refeda::sample::write_sample_project(&dir.join("first")).unwrap();
    let second = tr_io_refeda::sample::write_sample_project(&dir.join("second")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&first).unwrap();
    app.open_document(SHEET);
    app.open_document(BOARD);
    (app, first, second)
}

/// Every file of the project folder, byte for byte.
fn files(project: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(project.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect()
}

fn board(app: &TracetiumApp) -> &tr_model::Board {
    app.project.as_ref().unwrap().boards[BOARD]
        .as_ref()
        .unwrap()
        .board()
}

fn open_file(app: &TracetiumApp) -> PathBuf {
    app.project.as_ref().unwrap().file.clone()
}

/// (title in the question, open the window and change something in it, is it open).
type Window = (
    &'static str,
    fn(&mut TracetiumApp),
    fn(&TracetiumApp) -> bool,
);

fn windows_with_changes() -> Vec<Window> {
    vec![
        (
            "PCB Rules and Constraints Editor",
            |a| {
                a.open_rules_editor(BOARD);
                let w = a.rules_editor.as_mut().unwrap();
                let key = w.rules[0].key;
                assert_eq!(w.delete(&[key]), 1);
            },
            |a| a.rules_editor.is_some(),
        ),
        (
            "Design Rule Checker",
            |a| {
                a.open_drc_dialog(BOARD);
                let w = a.drc_dialog.as_mut().unwrap();
                let on = w.options.flag(DrcFlag::CreateReportFile);
                w.options.set_flag(DrcFlag::CreateReportFile, !on);
                w.necks = !w.necks;
            },
            |a| a.drc_dialog.is_some(),
        ),
        (
            "Polygon Manager",
            |a| {
                a.open_pour_manager(BOARD);
                a.pour_manager.as_mut().unwrap().rows.clear();
            },
            |a| a.pour_manager.is_some(),
        ),
        (
            "Edit Net",
            |a| {
                let net = board(a).nets().iter().next().unwrap().id;
                assert!(a.open_edit_net(BOARD, net));
                a.edit_net.as_mut().unwrap().color = Some(0x123456);
            },
            |a| a.edit_net.is_some(),
        ),
        (
            "Grid Editor",
            |a| {
                a.grid_menu_cmd(BOARD, GridMenuCmd::Properties, None);
                a.grid_editor.as_mut().unwrap().grid.step_x += 1000;
            },
            |a| a.grid_editor.is_some(),
        ),
        (
            "Component Links",
            |a| {
                assert!(a.open_component_links(BOARD));
                assert!(a.links_unpair(true));
            },
            |a| a.complinks.is_some(),
        ),
        (
            "IPC Compliant Footprint Wizard",
            |a| {
                let mut w = tr_ui::fpwizard::FpWizard::new("Sample.PcbLib");
                w.name = "MINE".into();
                a.fp_wizard = Some(w);
            },
            |a| a.fp_wizard.is_some(),
        ),
        (
            "Annotate",
            |a| {
                a.open_annotate();
                a.annotate.as_mut().unwrap().reset_all();
            },
            |a| a.annotate.is_some(),
        ),
        (
            "Engineering Change Order (Annotate)",
            |a| {
                a.open_annotate();
                a.annotate.as_mut().unwrap().reset_all();
                a.annotate_close(true);
            },
            |a| a.annotate_eco.is_some(),
        ),
        (
            "Sheet Numbering For Project",
            |a| {
                a.open_sheet_numbering();
                a.sheet_numbering.as_mut().unwrap().rows[0].sheet_number = "77".into();
            },
            |a| a.sheet_numbering.is_some(),
        ),
        (
            "Project Options",
            |a| {
                a.open_project_options();
                let w = a.project_options.as_mut().unwrap();
                w.now.suffixes.push(("_A".into(), "_B".into()));
            },
            |a| a.project_options.is_some(),
        ),
        (
            "Match Nets",
            |a| {
                a.net_match = Some(tr_ui::syncopts::NetMatch {
                    purpose: tr_ui::syncopts::MatchPurpose::UpdatePcb(BOARD.into()),
                    asking: false,
                    design: Vec::new(),
                    board: Vec::new(),
                    pairs: vec![("A".into(), "B".into())],
                    pick_design: None,
                    pick_board: None,
                    pick_pair: None,
                });
            },
            |a| a.net_match.is_some(),
        ),
    ]
}

/// Cancel keeps the window and the project, Discard opens the other project without the window and without a change.
#[test]
fn unapplied_changes_of_a_window_are_asked_about_and_never_reach_the_next_project() {
    for (i, (title, open, is_open)) in windows_with_changes().into_iter().enumerate() {
        let (mut app, first, second) = two_projects(&format!("ask{i}"));
        let before = files(&second);
        open(&mut app);
        assert!(is_open(&app), "{title}: the window opened");
        assert_eq!(app.unapplied_windows(Gone::Project), [title]);

        app.open_input(second.to_str().unwrap()).unwrap();
        assert_eq!(
            open_file(&app),
            first,
            "{title}: nothing opens before the answer"
        );
        assert_eq!(app.unapplied_ask.as_ref().unwrap().windows, [title]);
        app.answer_unapplied(false);
        assert!(is_open(&app), "{title}: Cancel keeps the window");
        assert_eq!(app.unapplied_windows(Gone::Project), [title]);

        app.open_input(second.to_str().unwrap()).unwrap();
        app.answer_unapplied(true);
        assert_eq!(
            open_file(&app),
            second,
            "{title}: Discard opens the project"
        );
        assert!(!is_open(&app), "{title}: the window went with its project");
        app.open_document(SHEET);
        app.open_document(BOARD);
        assert!(app.dirty_documents().is_empty(), "{title}");
        assert_eq!(
            files(&second),
            before,
            "{title}: the second project's files"
        );
    }
}

/// Close Project and Exit ask as well; without a change in the window nobody is asked.
#[test]
fn closing_the_project_and_exit_ask_only_for_changed_windows() {
    let (mut app, first, _) = two_projects("close");
    app.open_rules_editor(BOARD);
    app.open_annotate();
    app.open_project_options();
    app.open_drc_dialog(BOARD);
    assert!(app.unapplied_windows(Gone::Project).is_empty());
    let w = app.rules_editor.as_mut().unwrap();
    let key = w.rules[0].key;
    w.delete(&[key]);
    app.close_scope(CloseScope::Project);
    assert_eq!(open_file(&app), first);
    app.answer_unapplied(false);
    app.request_exit();
    assert!(app.requests.is_empty(), "no exit before the answer");
    app.answer_unapplied(true);
    assert!(app.requests.contains(&AppRequest::Exit));

    app.rules_editor = None;
    app.close_scope(CloseScope::Project);
    assert!(app.project.is_none(), "unchanged windows do not ask");
    assert!(app.annotate.is_none() && app.project_options.is_none() && app.drc_dialog.is_none());
}

/// Windows that hold the input of one command, questions and sessions close without a question.
#[test]
fn windows_without_changes_of_their_own_close_with_the_project() {
    let (mut app, _, second) = two_projects("silent");
    app.grid_menu_cmd(BOARD, GridMenuCmd::SnapDialog, None);
    app.prims_dialog = Some(tr_ui::boardops::PrimDialog::new(BOARD));
    app.layer_stack = Some(BOARD.into());
    app.paste_special = Some(BOARD.into());
    app.open_matched_lengths(BOARD);
    app.dim_delete_ask = Some(tr_ui::dim_edit::DeleteAsk {
        doc: BOARD.into(),
        objects: Vec::new(),
        dims: Vec::new(),
        referencing: Vec::new(),
        cut: false,
    });
    app.slice_pending = Some(tr_ui::polyops::SlicePending {
        doc: BOARD.into(),
        layer: tr_model::Layer::Copper(0),
        path: vec![Point::mil(0.0, 0.0), Point::mil(100.0, 0.0)],
        width: 1000,
        question: String::new(),
    });
    app.variant = Some("Lite".into());
    assert!(app.open_eco(BOARD).is_some());
    app.open_input(second.to_str().unwrap()).unwrap();
    assert_eq!(open_file(&app), second, "no question");
    assert!(app.snap_grid_dialog.is_none() && app.prims_dialog.is_none());
    assert!(app.layer_stack.is_none() && app.paste_special.is_none() && app.matched.is_none());
    assert!(app.dim_delete_ask.is_none() && app.slice_pending.is_none() && app.eco.is_none());
    assert_eq!(app.variant, None, "a variant belongs to its project");
}

/// A check started on the first board must not report on the second one.
#[test]
fn a_running_check_ends_with_its_project() {
    let (mut app, _, second) = two_projects("run");
    app.drc_start(BOARD);
    assert!(app.drc_run.is_some());
    app.open_input(second.to_str().unwrap()).unwrap();
    assert!(app.drc_run.is_none());
    assert!(!app.drc_wait(), "no result arrives later");
}

/// Don't Save drops the edits of ONE document: its windows close, those of the other documents stay.
#[test]
fn dont_save_closes_the_windows_of_that_document_only() {
    let (mut app, _, _) = two_projects("doc");
    let ed = app.project.as_mut().unwrap().board_editor(BOARD).unwrap();
    let net = ed.board.nets().iter().next().unwrap().id;
    ed.edit_with("Test", |b| b.net_mut(net).unwrap().color = Some(1));
    app.grid_menu_cmd(BOARD, GridMenuCmd::Properties, None);
    app.grid_editor.as_mut().unwrap().grid.step_x += 1000;
    app.open_sheet_numbering();
    app.close_documents(vec![BOARD.into()], tr_ui::closecmd::CloseThen::Nothing);
    assert_eq!(
        app.unapplied_windows(Gone::Document(BOARD)),
        ["Grid Editor"]
    );
    app.answer_close_prompt(Some(false));
    assert!(app.grid_editor.is_none());
    assert!(app.sheet_numbering.is_some());
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h
}

/// The question as the user sees it: the window's title, Cancel, Discard Changes.
#[test]
fn the_question_names_the_window_and_its_buttons_work() {
    let (mut app, first, second) = two_projects("ui");
    app.open_sheet_numbering();
    app.sheet_numbering.as_mut().unwrap().rows[0].sheet_number = "77".into();
    let mut h = harness(app);
    h.state_mut().open_input(second.to_str().unwrap()).unwrap();
    h.run_steps(4);
    h.get_by_label("• Sheet Numbering For Project");
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert!(h.state().unapplied_ask.is_none());
    assert_eq!(open_file(h.state()), first, "Esc = Cancel");
    if h.state().sheet_numbering.is_none() {
        panic!("Esc of the question closed the window behind it");
    }
    h.state_mut().open_input(second.to_str().unwrap()).unwrap();
    h.run_steps(4);
    h.get_by_label("Discard Changes").click();
    h.run_steps(4);
    assert_eq!(open_file(h.state()), second);
    assert!(h.state().sheet_numbering.is_none());
}

/// An undo behind the grid editor: OK changes the grid it was opened for or says why not, never another one.
#[test]
fn ok_of_the_grid_editor_after_an_undo_never_changes_another_grid() {
    let (mut app, _, _) = two_projects("undo");
    app.grid_menu_cmd(BOARD, GridMenuCmd::Properties, None);
    let w = app.grid_editor.as_mut().unwrap();
    w.grid.step_x += 1000;
    let mut h = harness(app);
    // the board's grid changes behind the window
    let metric = board(h.state()).grids_or_default()[0].metric;
    let step = GridMenuCmd::Step(Some(77_000), Some(77_000), metric);
    h.state_mut().grid_menu_cmd(BOARD, step, None);
    let grids = board(h.state()).grids_or_default();
    h.run_steps(2);
    h.get_by_label("OK").click();
    h.run_steps(4);
    assert_eq!(board(h.state()).grids_or_default(), grids);
    let w = h
        .state()
        .grid_editor
        .as_ref()
        .expect("the editor stays open");
    assert!(w.error.as_ref().unwrap().contains("changed or removed"));
}

/// The decisions of the Differences window are asked about; a comparison without a decision is not.
#[test]
fn decisions_of_the_differences_window_are_asked_about() {
    let (mut app, _, _) = two_projects("diff");
    app.open_differences(BOARD);
    assert!(app.unapplied_windows(Gone::Project).is_empty());
    let p = app.project.as_mut().unwrap();
    let ed = p.sheets.get_mut(SHEET).unwrap().as_mut().unwrap();
    let mut parts = ed.sheet.of_kind(tr_model::sch::SchKind::Component);
    let part = parts.next().unwrap().id;
    drop(parts);
    ed.delete(&[part], "Delete");
    app.open_differences(BOARD);
    assert!(app.unapplied_windows(Gone::Project).is_empty());
    let w = app.differences.as_mut().unwrap();
    let ids: Vec<u32> = w.diffs.items.iter().map(|d| d.id).collect();
    assert!(!ids.is_empty());
    w.decide(&ids, tr_conn::compare::Decision::UpdateBoard);
    assert_eq!(app.unapplied_windows(Gone::Project), ["Differences"]);
}
