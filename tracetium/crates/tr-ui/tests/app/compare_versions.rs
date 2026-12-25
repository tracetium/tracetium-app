//! QUEUE Q-505: Project › Compare Versions… on the sample project – the choice of the two versions, the list, the way
//! from difference to difference, the fade, the report, and that comparing leaves files and documents as they are.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_edit::versions::Change;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-compare-{tag}-{}", std::process::id()));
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

/// R1 two millimetres to the right.
fn move_r1(app: &mut TracetiumApp) {
    let p = app.project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    let c = ed.board.component_by_designator("R1").unwrap();
    let id = c.id;
    let by = tr_model::Point::new(tr_model::mm(2.0), 0);
    ed.edit_with("Move", |b| b.translate(id, by));
}

/// Take the finished comparison and draw a few frames.
fn finish(h: &mut Harness<'_, TracetiumApp>) {
    h.state_mut().compare_versions_take(true);
    h.run_steps(4);
}

fn rows(h: &Harness<'_, TracetiumApp>) -> Vec<(Change, String)> {
    let w = h.state().compare_versions.window.as_ref();
    let w = w.unwrap_or_else(|| panic!("{:?}", h.state().compare_versions.choose));
    let rows = w.comparison.rows.iter();
    rows.map(|r| (r.diff.change, r.diff.summary())).collect()
}

fn files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn the_edited_board_against_its_saved_file_is_one_change_and_nothing_is_saved() {
    let (mut h, dir) = harness("board");
    move_r1(h.state_mut());
    let before = files(&dir);
    let revision = |h: &Harness<'_, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        let ed = &p.boards[BOARD].as_ref().ok().unwrap().ed;
        (ed.revision, ed.is_dirty())
    };
    let was = revision(&h);
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label("Compare Versions…").click();
    h.run();
    // the open board against its saved file is offered: one click is enough
    h.get_by_label("Demo.PcbDoc as it is in the editor");
    h.get_by_label("Compare").click();
    h.run_steps(2);
    finish(&mut h);
    let list = rows(&h);
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].0, Change::Changed);
    assert!(list[0].1.starts_with("R1 moved 2.000 mm"), "{list:?}");
    h.get_by_label("Next").click();
    h.run_steps(3);
    let w = h.state().compare_versions.window.as_ref().unwrap();
    assert_eq!(w.selected, Some(0));
    assert!(w.comparison.rows[0].old_box != w.comparison.rows[0].new_box);
    assert_eq!(files(&dir), before);
    assert_eq!(revision(&h), was);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_itself_has_no_difference() {
    let (mut h, dir) = harness("same");
    for doc in [BOARD, CHILD] {
        h.state_mut().compare_versions_command();
        let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
        (c.new_open, c.old_saved) = (false, false);
        c.old_path = doc.to_string();
        c.new_path = dir.join(doc).display().to_string();
        h.state_mut().compare_versions_start().unwrap();
        finish(&mut h);
        assert_eq!(rows(&h), [], "{doc}");
        h.get_by_label("No differences. The two versions are the same.");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_open_sheet_shows_a_removed_a_changed_and_an_added_object() {
    let (mut h, dir) = harness("sheet");
    h.state_mut().open_document(CHILD);
    h.run();
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let wires: Vec<_> = ed.sheet.of_kind(SchKind::Wire).map(|o| o.id).collect();
    let part = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
    let copy = ed.copy(&wires[..1]);
    ed.delete(&wires[..1], "Delete");
    ed.move_by(
        &[part],
        tr_model::Point::new(tr_model::mil(300.0), 0),
        "Move",
    );
    let away = tr_model::Point::new(0, tr_model::mil(2000.0));
    ed.paste(&copy, away, "Paste");
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    let list = rows(&h);
    let is = |k: Change, s: &str| list.iter().filter(|r| r.0 == k && r.1.contains(s)).count();
    assert_eq!(is(Change::Removed, "Wire"), 1, "{list:?}");
    assert_eq!(is(Change::Added, "Wire"), 1, "{list:?}");
    // the part is one change, not one taken away and one added
    assert_eq!(is(Change::Changed, "R1 moved"), 1, "{list:?}");
    // and so is the wire that follows it
    assert_eq!(is(Change::Changed, "Wire"), 1, "{list:?}");
    assert_eq!(list.len(), 4, "{list:?}");
    // the picture at both ends of the fade and between them
    for fade in [0.0, 0.3, 1.0] {
        let w = h.state_mut().compare_versions.window.as_mut().unwrap();
        w.look.fade = fade;
        h.run_steps(2);
    }
    // a jump to an object the shown version does not have brings both versions back
    let i = list.iter().position(|r| r.0 == Change::Removed).unwrap();
    let w = h.state_mut().compare_versions.window.as_mut().unwrap();
    assert!(w.go(i));
    assert_eq!(w.look.fade, 0.5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sheet_and_a_board_are_refused_with_the_reason() {
    let (mut h, dir) = harness("kinds");
    h.state_mut().compare_versions_command();
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_saved = false;
    // nothing typed: Compare is off and says why
    h.run();
    h.get_by_label("Choose the file of the old version");
    assert!(h.state_mut().compare_versions_start().is_err());
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_path = CHILD.to_string();
    let e = h.state_mut().compare_versions_start().unwrap_err();
    assert_eq!(
        e,
        "Child.SchDoc is a schematic sheet, Demo.PcbDoc is a board. Only two documents of one kind can be compared."
    );
    // a file that is not there comes back to the choice with the reason
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_path = "Gone.PcbDoc".to_string();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    let c = h.state().compare_versions.choose.as_ref().unwrap();
    assert!(c.error.is_some() && c.old_path == "Gone.PcbDoc");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_file_is_reported_not_a_crash() {
    let (mut h, dir) = harness("damaged");
    let good = std::fs::read(dir.join(BOARD)).unwrap();
    for (name, bytes) in [
        ("Cut.PcbDoc", good[..good.len() / 2].to_vec()),
        ("Text.PcbDoc", b"no board".to_vec()),
    ] {
        std::fs::write(dir.join(name), bytes).unwrap();
        h.state_mut().compare_versions_command();
        let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
        c.old_saved = false;
        c.old_path = name.to_string();
        h.state_mut().compare_versions_start().unwrap();
        finish(&mut h);
        let app = &h.state().compare_versions;
        let said = app.choose.as_ref().and_then(|c| c.error.clone());
        assert!(said.is_some_and(|e| e.contains(name)), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_report_holds_the_picture_and_a_row_for_each_difference() {
    let (mut h, dir) = harness("report");
    move_r1(h.state_mut());
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    h.get_by_label("Export Report…").click();
    h.run_steps(3);
    let app = h.state();
    let w = app.compare_versions.window.as_ref().unwrap();
    let path = app.compare_report_path(w);
    assert!(path.ends_with("Project Outputs for Demo/Version Comparison - Demo.html"));
    let html = std::fs::read_to_string(&path).unwrap();
    for part in [
        "<b>Old:</b> Demo.PcbDoc (saved)",
        "<b>New:</b> Demo.PcbDoc (in the editor)",
        "<td>1</td><td>≠ Changed</td><td>Component R1</td><td>moved 2.000 mm",
        "src=\"data:image/png;base64,iVBOR",
    ] {
        assert!(html.contains(part), "{part}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_the_project_closes_the_comparison() {
    let (mut h, dir) = harness("close");
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    assert!(h.state().compare_versions.window.is_some());
    h.state_mut().close_project_now();
    h.run();
    assert!(h.state().compare_versions.window.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_physical_differences_open_as_a_picture() {
    let (mut h, dir) = harness("panel");
    move_r1(h.state_mut());
    assert_eq!(h.state_mut().physical_compare(BOARD, ""), Ok(1));
    h.run();
    h.get_by_label("Show in a Picture…").click();
    h.run_steps(2);
    finish(&mut h);
    assert_eq!(rows(&h).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
