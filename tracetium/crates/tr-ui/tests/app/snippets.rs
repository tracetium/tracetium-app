//! Q-496, snippets: Edit › Snippet › Save Selection as Snippet… on a sheet and a board, the Snippets panel, inserting a
//! file twice (new unique ids, one undo step each, the board can be saved), the question before a file goes to the
//! recycle bin, files that cannot be read, and the reasons of greyed commands. Synthetic project.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};
use tr_ui::snippets::{Cmd, DELETE_BUTTON, DELETE_TITLE, INSERT_LABEL, SAVE_LABEL};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const SHEET: &str = "Child.SchDoc";
const BOARD: &str = "Demo.PcbDoc";

/// The sample project with `doc` open and an empty snippets folder.
fn harness(tag: &str, doc: &str) -> (H, PathBuf) {
    let d = std::env::temp_dir().join(format!("tr-ui-snippets-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let folder = d.join("snippets");
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = TracetiumApp::new();
    app.set_snippets_folder(folder.clone());
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h.run_steps(4);
    h.state_mut().messages.clear();
    (h, folder)
}

/// Frames until `done`: the folder is read on another thread.
fn until(h: &mut H, what: &str, done: impl Fn(&H) -> bool) {
    for _ in 0..500 {
        if done(h) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.step();
    }
    panic!("never: {what}; {:?}", h.state().messages);
}

fn click(h: &mut H, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run_steps(4);
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(4);
}

fn sheet(h: &H) -> &tr_edit::SheetEditor {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[SHEET].as_ref().unwrap()
}

/// The objects of the sheet without the record of the sheet itself.
fn live(s: &Sheet) -> impl Iterator<Item = &SchObject> {
    (s.objects.iter()).filter(|o| !o.deleted && o.kind != SchKind::Sheet)
}

fn board(h: &H) -> &tr_edit::BoardEditor {
    let p = h.state().project.as_ref().unwrap();
    &p.boards[BOARD].as_ref().unwrap().ed
}

fn at(h: &H, doc: &str, x: f64, y: f64) -> egui::Pos2 {
    let v = h.state().project.as_ref().unwrap().views[doc];
    v.to_screen(Point::new(mil(x), mil(y)))
}

fn select_everything(h: &mut H, doc: &str) {
    let p = h.state_mut().project.as_mut().unwrap();
    if doc == SHEET {
        let s = &p.sheets[SHEET].as_ref().unwrap().sheet;
        let ids = live(s).map(|o| o.id).collect();
        p.selection.insert(doc.into(), ids);
    } else {
        let b = p.boards[BOARD].as_ref().unwrap().board();
        let mut ids: Vec<tr_model::ObjectId> = b.components().iter().map(|c| c.id.into()).collect();
        let free = b.tracks().iter().filter(|t| t.component.is_none());
        ids.extend(free.map(|t| tr_model::ObjectId::from(t.id)));
        p.board_selection.insert(doc.into(), ids);
    }
    h.run_steps(4);
}

/// Edit › Snippet › Save Selection as Snippet…, the name and the folder typed, Save Snippet.
fn save(h: &mut H, name: &str, folder: &str) {
    h.get_by_label("Edit").click();
    h.run_steps(4);
    h.get_by_label("Snippet ⏵").click();
    h.run_steps(4);
    // the panel has a button of the same name
    h.get_all_by_label(SAVE_LABEL).last().unwrap().click();
    h.run_steps(4);
    // the name has the focus
    h.event(egui::Event::Text(name.into()));
    h.run_steps(4);
    if !folder.is_empty() {
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Folder")
            .focus();
        h.run_steps(4);
        h.event(egui::Event::Text(folder.into()));
        h.run_steps(4);
    }
    h.get_by_label("Save Snippet").click();
    h.run_steps(4);
}

fn uids(h: &H) -> Vec<String> {
    let all = live(&sheet(h).sheet);
    all.filter_map(|o| o.props.get("UniqueID").map(str::to_string))
        .collect()
}

fn text(h: &H, kind: SchKind) -> usize {
    sheet(h).sheet.of_kind(kind).count()
}

#[test]
fn a_piece_of_a_sheet_is_saved_and_inserted_twice() {
    let (mut h, folder) = harness("sheet", SHEET);
    let (parts, ids) = (text(&h, SchKind::Component), uids(&h).len());
    assert!(parts > 0);
    select_everything(&mut h, SHEET);
    save(&mut h, "Filter", "Power/Input");
    let file = folder.join("Power").join("Input").join("Filter.SchDoc");
    assert!(file.is_file(), "{:?}", h.state().messages);
    // the panel shows it below its folder
    until(&mut h, "the row", |h| h.query_by_label("Filter").is_some());
    assert!(h.query_by_label("Power/Input (1)").is_some());
    until(&mut h, "the picture", |h| {
        h.state().snippets.shown(&file).is_some_and(Result::is_ok)
    });
    let depth = sheet(&h).undo_depth();
    for n in 1..=2usize {
        h.state_mut().snippet_command(Cmd::Insert(file.clone()));
        h.run_steps(4);
        let to = at(&h, SHEET, 2000.0 + 1500.0 * n as f64, 3000.0);
        click(&mut h, to);
        assert_eq!(text(&h, SchKind::Component), parts * (n + 1), "copy {n}");
        assert_eq!(sheet(&h).undo_depth(), depth + n, "one step for copy {n}");
    }
    let after = uids(&h);
    let unique: BTreeSet<&String> = after.iter().collect();
    assert_eq!(after.len(), 3 * ids);
    assert_eq!(unique.len(), after.len(), "every unique id is new");
    for n in (0..2).rev() {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.sheets.get_mut(SHEET).unwrap().as_mut().unwrap().undo());
        h.run_steps(4);
        assert_eq!(text(&h, SchKind::Component), parts * (n + 1));
    }
}

#[test]
fn a_piece_of_a_board_is_saved_inserted_twice_and_the_board_is_saved() {
    let (mut h, folder) = harness("board", BOARD);
    let parts = board(&h).board.components().iter().count();
    assert!(parts > 0);
    select_everything(&mut h, BOARD);
    save(&mut h, "Cell", "");
    let file = folder.join("Cell.PcbDoc");
    assert!(file.is_file(), "{:?}", h.state().messages);
    let depth = board(&h).undo_depth();
    for n in 1..=2usize {
        h.state_mut().snippet_command(Cmd::Insert(file.clone()));
        h.run_steps(4);
        assert!(board(&h).dragging(), "copy {n} is on the cursor");
        let to = at(&h, BOARD, 700.0 * n as f64, 900.0);
        click(&mut h, to);
        assert!(!board(&h).dragging());
        let now = board(&h);
        assert_eq!(now.board.components().iter().count(), parts * (n + 1));
        assert_eq!(now.undo_depth(), depth + n, "one step for copy {n}");
    }
    let names: Vec<String> = (board(&h).board.components().iter())
        .map(|c| c.designator.clone())
        .collect();
    let unique: BTreeSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
    h.state_mut().save_interactive(BOARD);
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(BOARD), "{:?}", h.state().messages);
    let path = p.resolve(BOARD);
    let saved = std::fs::read(path).unwrap();
    let (saved, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &saved).unwrap();
    assert_eq!(saved.components().iter().count(), names.len());
}

#[test]
fn nets_the_board_does_not_have_are_reported() {
    let (mut h, folder) = harness("nets", BOARD);
    let file = folder.join("Nets.PcbDoc");
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes_of((1000.0, 1000.0), &[], &[]).unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Nets", &blank).unwrap();
    let mut b = tr_model::BoardBuilder::from_board(b);
    let net = b.net("ONLY_HERE");
    let (p, q) = (
        Point::new(mil(100.0), mil(100.0)),
        Point::new(mil(300.0), mil(100.0)),
    );
    b.add_track(tr_model::Layer::Copper(0), p, q, mil(10.0), Some(net));
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &blank, &file).unwrap();
    h.state_mut().snippet_command(Cmd::Insert(file));
    h.run_steps(4);
    let to = at(&h, BOARD, 700.0, 900.0);
    click(&mut h, to);
    let said = h.state().messages.join("\n");
    assert!(said.contains("ONLY_HERE"), "{said}");
}

fn bin(path: &Path) -> Result<(), String> {
    let to = path.with_extension("binned");
    std::fs::rename(path, to).map_err(|e| e.to_string())
}

#[test]
fn a_file_goes_to_the_recycle_bin_only_after_the_question() {
    let (mut h, folder) = harness("delete", SHEET);
    h.state_mut().snippets.recycler = Some(bin);
    select_everything(&mut h, SHEET);
    save(&mut h, "Old", "");
    let file = folder.join("Old.SchDoc");
    until(&mut h, "the row", |h| h.query_by_label("Old").is_some());
    h.get_by_label("Old").click();
    h.run_steps(4);
    for cancel in [true, false] {
        h.get_by_label("Delete…").click();
        h.run_steps(4);
        assert!(h.query_by_label(DELETE_TITLE).is_some());
        assert!(file.is_file(), "only asked");
        h.get_by_label(if cancel { "Cancel" } else { DELETE_BUTTON })
            .click();
        h.run_steps(4);
        assert!(h.query_by_label(DELETE_BUTTON).is_none());
        assert_eq!(file.is_file(), cancel);
    }
    assert!(folder.join("Old.binned").is_file(), "moved, not removed");
    until(&mut h, "no row", |h| h.query_by_label("Old").is_none());
}

#[test]
fn damaged_files_are_rows_and_nothing_else_happens() {
    let (mut h, folder) = harness("damaged", SHEET);
    let good = std::fs::read(folder.parent().unwrap().join(SHEET)).unwrap();
    std::fs::write(folder.join("Whole.SchDoc"), &good).unwrap();
    std::fs::write(folder.join("Cut.SchDoc"), &good[..good.len() / 3]).unwrap();
    std::fs::write(folder.join("Empty.PcbDoc"), b"").unwrap();
    std::fs::write(
        folder.join("Noise.PcbDoc"),
        [0xd0u8, 0xcf, 0x11, 0xe0].repeat(900),
    )
    .unwrap();
    h.state_mut().snippet_command(Cmd::Show);
    for name in ["Whole.SchDoc", "Cut.SchDoc", "Empty.PcbDoc", "Noise.PcbDoc"] {
        let file = folder.join(name);
        until(&mut h, name, |h| h.state().snippets.shown(&file).is_some());
        let read = h.state().snippets.shown(&file).unwrap().is_ok();
        assert_eq!(read, name.starts_with("Whole"), "{name}");
        assert!(h.query_by_label(name.split('.').next().unwrap()).is_some());
    }
    let before = live(&sheet(&h).sheet).count();
    h.state_mut().messages.clear();
    let cut = folder.join("Cut.SchDoc");
    h.state_mut().snippet_command(Cmd::Insert(cut));
    h.run_steps(4);
    let said = h.state().messages.join("\n");
    assert!(said.contains("Snippet not inserted – Cut.SchDoc"), "{said}");
    assert_eq!(live(&sheet(&h).sheet).count(), before);
}

#[test]
fn what_cannot_be_done_is_greyed_or_said() {
    let (mut h, folder) = harness("refused", SHEET);
    // nothing selected: Save is grey, Insert opens the panel
    h.get_by_label("Edit").click();
    h.run_steps(4);
    h.get_by_label("Snippet ⏵").click();
    h.run_steps(4);
    assert!(h.get_by_label(SAVE_LABEL).accesskit_node().is_disabled());
    h.get_by_label(INSERT_LABEL).click();
    h.run_steps(4);
    until(&mut h, "the empty folder", |h| {
        h.state().snippets.listing().is_some()
    });
    // a board goes onto a board only
    let file = folder.join("Board.PcbDoc");
    std::fs::copy(folder.parent().unwrap().join(BOARD), &file).unwrap();
    h.state_mut().snippet_command(Cmd::Insert(file));
    h.run_steps(4);
    let said = h.state().messages.join("\n");
    assert!(said.contains("goes onto a board: open one first"), "{said}");
    // the name of a file that is there, and one no system takes
    select_everything(&mut h, SHEET);
    save(&mut h, "Twice", "");
    save(&mut h, "Twice", "");
    assert!(h.state().snippets.save.is_some(), "the window stays open");
    assert!(h
        .get_by_label("Save Snippet")
        .accesskit_node()
        .is_disabled());
}

#[test]
fn a_snippet_opens_as_a_document_and_is_saved_there() {
    let (mut h, folder) = harness("open", SHEET);
    select_everything(&mut h, SHEET);
    save(&mut h, "Doc", "");
    let file = folder.join("Doc.SchDoc");
    let before = std::fs::read(&file).unwrap();
    h.state_mut().snippet_command(Cmd::Open(file.clone()));
    h.run_steps(4);
    let doc = h.state().active_doc.clone().unwrap();
    assert_eq!(Path::new(&doc), file);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(&doc).unwrap().as_mut().unwrap();
    let id = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
    ed.move_by(&[id], Point::new(mil(100.0), 0), "Move");
    h.state_mut().save_interactive(&doc);
    assert_ne!(std::fs::read(&file).unwrap(), before);
    // its own tab: the question does not delete an open document
    h.state_mut().snippets.recycler = Some(bin);
    h.state_mut().snippet_command(Cmd::Delete(file));
    h.run_steps(4);
    assert!(h.get_by_label(DELETE_BUTTON).accesskit_node().is_disabled());
}
