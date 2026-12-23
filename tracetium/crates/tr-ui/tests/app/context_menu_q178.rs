//! QUEUE Q-178 (regression test first): a right-click menu command acts on the document whose canvas the menu was
//! opened in – also when two documents are shown side by side and the other one is the document the app last drew
//! (the "active" one). Sheets: Delete and Copy in one sheet, Paste at the pointer in the other; board next to a sheet:
//! Net Actions › Edit Net… names the board, and nothing changes on the sheet.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{Tab, TracetiumApp};

const TOP: &str = "Top.SchDoc";
const CHILD: &str = "Child.SchDoc";
const PCB: &str = "Demo.PcbDoc";

fn harness(tag: &str, left: &str, right: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q178-ctx-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(left);
    app.open_document(right);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // `right` beside `left` in the document area: two canvases at once
    {
        let dock = h.state_mut().dock_mut();
        let is = |t: &Tab, d: &str| matches!(t, Tab::Document(x) if x.ends_with(d));
        let at = dock
            .iter_all_tabs()
            .find(|(_, t)| is(t, right))
            .map(|(p, _)| p)
            .expect("right document has a tab");
        let tab = dock.remove_tab(at).expect("tab removed");
        let host = dock
            .iter_all_tabs()
            .find(|(_, t)| is(t, left))
            .map(|(p, _)| p.node)
            .expect("left document has a tab");
        dock.main_surface_mut().split_right(host, 0.5, vec![tab]);
    }
    // both views fit their new canvases
    h.state_mut().project.as_mut().unwrap().views.clear();
    h.run();
    h.run();
    let n = h
        .state()
        .dock()
        .iter_leaves()
        .filter(|(_, l)| l.tabs().iter().any(Tab::is_document_area))
        .count();
    assert_eq!(n, 2, "two document leaves side by side");
    h
}

fn screen(h: &Harness<'static, TracetiumApp>, doc: &str, q: Point) -> egui::Pos2 {
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get(doc)
        .unwrap_or_else(|| panic!("{doc} has a view"));
    let s = view.to_screen(q);
    assert!(
        view.screen.contains(s),
        "{doc}: {q:?} is on its canvas {:?}",
        view.screen
    );
    s
}

fn right_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(20);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// (live top-level objects of the kind, undo depth) of a sheet.
fn count(h: &Harness<'static, TracetiumApp>, doc: &str, kind: SchKind) -> (usize, usize) {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[doc].as_ref().unwrap();
    (
        ed.sheet
            .objects
            .iter()
            .filter(|o| !o.deleted && o.owner.is_none() && o.kind == kind)
            .count(),
        ed.undo_depth(),
    )
}

/// The note (text frame) of each sheet: Top's at (950, 220)×10 mil, Child's at (700, 340)×10 mil.
fn note_of(doc: &str) -> Point {
    if doc == TOP {
        Point::new(mil(9500.0), mil(2200.0))
    } else {
        Point::new(mil(7000.0), mil(3400.0))
    }
}

/// An empty spot of each sheet.
fn empty_of(doc: &str) -> Point {
    if doc == TOP {
        Point::new(mil(7000.0), mil(6000.0))
    } else {
        Point::new(mil(4500.0), mil(6000.0))
    }
}

#[test]
fn delete_copy_and_paste_from_the_menu_act_on_the_sheet_the_menu_was_opened_in() {
    let mut h = harness("sheets", TOP, CHILD);
    // the document drawn last is the app's active one; the menu is opened in the OTHER sheet first
    let last = h.state().active_doc.clone().expect("an active document");
    let (first, second) = if last.ends_with(CHILD) {
        (TOP, CHILD)
    } else {
        (CHILD, TOP)
    };
    let f0 = count(&h, first, SchKind::TextFrame);
    let s0 = count(&h, second, SchKind::TextFrame);
    assert_eq!((f0.0, s0.0), (1, 1), "one note on each sheet");

    // Delete in the first sheet
    let p = screen(&h, first, note_of(first));
    right_click(&mut h, p);
    h.get_by_label("Delete  Del").click();
    h.run();
    assert_eq!(
        count(&h, first, SchKind::TextFrame),
        (0, f0.1 + 1),
        "{first}: deleted, one step"
    );
    assert_eq!(
        count(&h, second, SchKind::TextFrame),
        s0,
        "{second}: untouched"
    );

    // Copy the second sheet's note, Paste it into the first sheet at the pointer
    let p = screen(&h, second, note_of(second));
    right_click(&mut h, p);
    h.get_by_label("Copy  Ctrl+C").click();
    h.run();
    assert_eq!(
        count(&h, second, SchKind::TextFrame),
        s0,
        "{second}: Copy changes nothing"
    );
    let p = screen(&h, first, empty_of(first));
    right_click(&mut h, p);
    h.get_by_label("Paste  Ctrl+V").click();
    h.run();
    assert_eq!(
        count(&h, first, SchKind::TextFrame),
        (1, f0.1 + 2),
        "{first}: pasted here"
    );
    assert_eq!(
        count(&h, second, SchKind::TextFrame),
        s0,
        "{second}: nothing pasted there"
    );
    // the pasted note lies where the menu was opened (within a note's size)
    {
        let pr = h.state().project.as_ref().unwrap();
        let ed = pr.sheets[first].as_ref().unwrap();
        let n = ed
            .sheet
            .objects
            .iter()
            .find(|o| !o.deleted && o.owner.is_none() && o.kind == SchKind::TextFrame)
            .unwrap();
        let e = empty_of(first);
        assert!(
            (n.location.x - e.x).abs() <= mil(2000.0) && (n.location.y - e.y).abs() <= mil(1000.0),
            "{first}: pasted at {:?}, menu at {e:?}",
            n.location
        );
    }

    // and the same the other way round: Delete in the second sheet leaves the first alone
    let f1 = count(&h, first, SchKind::TextFrame);
    let p = screen(&h, second, note_of(second));
    right_click(&mut h, p);
    h.get_by_label("Delete  Del").click();
    h.run();
    assert_eq!(count(&h, second, SchKind::TextFrame), (0, s0.1 + 1));
    assert_eq!(count(&h, first, SchKind::TextFrame), f1);
}

#[test]
fn net_actions_of_a_board_beside_a_sheet_name_the_board() {
    for (tag, left, right) in [("pcb-left", PCB, CHILD), ("pcb-right", CHILD, PCB)] {
        let mut h = harness(tag, left, right);
        let sheet0 = count(&h, CHILD, SchKind::Wire);
        // a SIG track of the board selected, then right-click on it › Net Actions › Edit Net…
        let (track, mid) = {
            let p = h.state().project.as_ref().unwrap();
            let b = p.boards[PCB].as_ref().unwrap().board();
            let sig = b.net_by_name("SIG").map(|n| n.id);
            let t = b
                .tracks()
                .iter()
                .find(|t| t.net.is_some() && t.net == sig && t.component.is_none())
                .or_else(|| {
                    b.tracks()
                        .iter()
                        .find(|t| t.net.is_some() && t.component.is_none())
                })
                .expect("a free track with a net");
            (
                tr_model::ObjectId::from(t.id),
                Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2),
            )
        };
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_selection
            .insert(PCB.to_string(), vec![track]);
        h.run();
        let p = screen(&h, PCB, mid);
        right_click(&mut h, p);
        h.get_by_label("Net Actions ⏵").click();
        h.run();
        h.get_by_label("Edit Net…").click();
        h.run();
        let w = h
            .state()
            .edit_net
            .as_ref()
            .unwrap_or_else(|| panic!("{tag}: Edit Net open"));
        assert!(w.doc.ends_with(PCB), "{tag}: the window edits {}", w.doc);
        assert_eq!(
            count(&h, CHILD, SchKind::Wire),
            sheet0,
            "{tag}: the sheet is untouched"
        );
    }
}
