//! QUEUE Q-069 (M1 step 15): File › Save All writes every modified document of the project (two sheets here) and is
//! disabled when nothing is modified. Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const CHILD: &str = "Child.SchDoc";
const TOP: &str = "Top.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-saveall-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    for d in [TOP, CHILD] {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// Move the first object of `kind` on `doc` 100 mil right; returns its new location.
fn nudge(
    h: &mut Harness<'static, TracetiumApp>,
    doc: &str,
    kind: SchKind,
) -> (tr_model::sch::SchId, Point) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(doc).unwrap().as_mut().unwrap();
    let o = ed.sheet.of_kind(kind).next().unwrap().clone();
    ed.move_by(&[o.id], Point::new(mil(100.0), 0), "Move");
    h.run();
    (o.id, o.location + Point::new(mil(100.0), 0))
}

fn on_disk(dir: &std::path::Path, doc: &str, kind: SchKind, n: usize) -> Point {
    tr_io_refeda::schdoc::read_schdoc(&dir.join(doc))
        .unwrap()
        .of_kind(kind)
        .nth(n)
        .unwrap()
        .location
}

fn index_of(
    h: &Harness<'static, TracetiumApp>,
    doc: &str,
    kind: SchKind,
    id: tr_model::sch::SchId,
) -> usize {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets.get(doc).unwrap().as_ref().unwrap();
    ed.sheet.of_kind(kind).position(|o| o.id == id).unwrap()
}

fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).is_disabled()
}

fn file_menu(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
}

#[test]
fn save_all_writes_every_modified_sheet_and_is_disabled_afterwards() {
    let (mut h, dir) = harness("two");
    file_menu(&mut h);
    assert!(
        disabled(&h, "Save All"),
        "nothing modified: Save All is disabled"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    let (cid, child_at) = nudge(&mut h, CHILD, SchKind::TextFrame);
    let (tid, top_at) = nudge(&mut h, TOP, SchKind::SheetSymbol);
    assert_eq!(
        h.state().dirty_documents(),
        vec![CHILD.to_string(), TOP.to_string()]
    );
    file_menu(&mut h);
    h.get_by_label("Save All").click();
    h.run();
    h.run();
    assert!(h.state().dirty_documents().is_empty(), "both sheets saved");
    let ci = index_of(&h, CHILD, SchKind::TextFrame, cid);
    let ti = index_of(&h, TOP, SchKind::SheetSymbol, tid);
    assert_eq!(on_disk(&dir, CHILD, SchKind::TextFrame, ci), child_at);
    assert_eq!(on_disk(&dir, TOP, SchKind::SheetSymbol, ti), top_at);
    let msgs = h.state().messages.join("\n");
    assert!(
        msgs.contains("Saved ") && msgs.contains(CHILD) && msgs.contains(TOP),
        "{msgs}"
    );
    file_menu(&mut h);
    assert!(disabled(&h, "Save All"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_all_asks_for_a_name_for_a_document_never_saved() {
    let (mut h, dir) = harness("new");
    let (_, child_at) = nudge(&mut h, CHILD, SchKind::TextFrame);
    let new = h
        .state_mut()
        .add_new_document(tr_ui::adddoc::NewDocKind::Schematic)
        .unwrap();
    h.run();
    assert!(
        h.state().dirty_documents().contains(&new),
        "{new} counts as modified"
    );
    let written = h.state_mut().save_all();
    h.run();
    assert_eq!(written, vec![CHILD.to_string()]);
    assert_eq!(on_disk(&dir, CHILD, SchKind::TextFrame, 0), child_at);
    h.get_by_label("Save As");
    let _ = std::fs::remove_dir_all(&dir);
}
