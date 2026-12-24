//! QUEUE Q-233, step 2: Tools › Cross Probe – a click on a part, pin, net or pad shows the counterpart in the other
//! editor. A plain click stays in the document that was clicked, Ctrl + click goes to the counterpart; without a
//! counterpart nothing changes but the status line. Synthetic sample project, real pointer clicks on the canvases.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::Point;
use tr_model::{ObjKind, ObjectId};
use tr_ui::cross_probe::Picked;
use tr_ui::{messages, Tab, Tool, TracetiumApp};

pub(super) const BOARD: &str = "Demo.PcbDoc";
pub(super) const TOP: &str = "Top.SchDoc";
pub(super) const CHILD: &str = "Child.SchDoc";

pub(super) type H = Harness<'static, TracetiumApp>;

/// The sample project with `docs` open, the last one in front.
pub(super) fn harness(docs: &[&str]) -> H {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-crossprobe-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    for d in docs {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

pub(super) fn tab(doc: &str) -> Tab {
    Tab::Document(doc.into())
}

/// Put the tabs `docs` into their own part of the document area, right of the others, the last one in front.
pub(super) fn split(h: &mut H, docs: &[&str]) {
    let dock = h.state_mut().dock_mut();
    let mut tabs = Vec::new();
    for d in docs {
        let at = dock.find_tab(&tab(d)).unwrap();
        tabs.push(dock.remove_tab(at).unwrap());
    }
    let host = dock
        .iter_all_tabs()
        .find(|(_, t)| matches!(t, Tab::Document(_)))
        .map(|(p, _)| p.node)
        .unwrap();
    let [_, new] = dock.main_surface_mut().split_right(host, 0.5, tabs);
    let last = dock.find_tab(&tab(docs[docs.len() - 1])).unwrap();
    assert_eq!(last.node, new);
    dock.set_active_tab(last).unwrap();
    h.state_mut().project.as_mut().unwrap().views.clear();
    h.run();
    h.run();
}

pub(super) fn focus_tab(h: &mut H, doc: &str) {
    assert!(h.state_mut().activate_tab(&tab(doc)));
    h.state_mut().active_doc = Some(doc.into());
    h.run();
}

/// Title of the tab that has the keyboard.
pub(super) fn focused(h: &H) -> String {
    let dock = h.state().dock();
    let leaf = dock.focused_leaf().expect("a focused leaf");
    let leaf = dock.leaf(leaf).unwrap();
    leaf.tabs()[leaf.active.0].title().to_string()
}

/// `doc` is drawn: the front tab of its leaf.
fn in_front(h: &H, doc: &str) -> bool {
    let dock = h.state().dock();
    let at = dock.find_tab(&tab(doc)).unwrap();
    dock.leaf(at.node_path()).unwrap().active == at.tab
}

pub(super) fn click(h: &mut H, doc: &str, at: Point, ctrl: bool, button: egui::PointerButton) {
    let pos = h.state().project.as_ref().unwrap().views[doc].to_screen(at);
    let modifiers = if ctrl {
        egui::Modifiers::CTRL
    } else {
        egui::Modifiers::NONE
    };
    h.hover_at(pos);
    h.run();
    // apart from the click before, so that two of them are never a double click
    h.run_steps(150);
    for pressed in [true, false] {
        h.event_modifiers(
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            },
            modifiers,
        );
    }
    h.run();
    h.run();
}

fn probe(h: &mut H, doc: &str, at: Point) {
    click(h, doc, at, false, egui::PointerButton::Primary);
}

fn start(h: &mut H) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Cross Probe  T, C").click();
    h.run();
    assert_eq!(h.state().tool, Some(Tool::CrossProbe));
}

pub(super) fn board_sel(h: &H) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(BOARD).cloned().unwrap_or_default()
}

pub(super) fn sheet_sel(h: &H, doc: &str) -> Vec<SchId> {
    let p = h.state().project.as_ref().unwrap();
    p.selection.get(doc).cloned().unwrap_or_default()
}

pub(super) fn board(h: &H) -> &tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[BOARD].as_ref().ok().unwrap().board()
}

pub(super) fn comp(h: &H) -> tr_model::ComponentId {
    let b = board(h);
    let c = b.components().iter().find(|c| c.designator == "R1");
    c.unwrap().id
}

pub(super) fn part(h: &H) -> SchId {
    let p = h.state().project.as_ref().unwrap();
    let sh = &p.sheets[CHILD].as_ref().unwrap().sheet;
    let d = sh.of_kind(SchKind::Designator).find(|o| o.text == "R1");
    d.unwrap().owner.unwrap()
}

pub(super) fn pin(h: &H, name: &str) -> SchId {
    let p = h.state().project.as_ref().unwrap();
    let sh = &p.sheets[CHILD].as_ref().unwrap().sheet;
    let mut pins = sh.children(part(h)).filter(|o| o.kind == SchKind::Pin);
    pins.find(|o| o.text == name).unwrap().id
}

fn said(h: &H) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

pub(super) fn revisions(h: &H) -> Vec<u64> {
    let p = h.state().project.as_ref().unwrap();
    let mut v: Vec<u64> = [TOP, CHILD]
        .iter()
        .filter_map(|d| Some(p.sheets.get(*d)?.as_ref().ok()?.revision))
        .collect();
    v.push(p.boards[BOARD].as_ref().ok().unwrap().ed.revision);
    v
}

/// The middle of R1 (mil).
pub(super) fn r1_body() -> Point {
    mil(3000.0, 3000.0)
}

pub(super) fn mil(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

fn centred_on_focus(h: &H, doc: &str) {
    let f = messages::focus(&h.ctx).expect("the rest is dimmed");
    assert_eq!(f.doc, doc);
    let v = h.state().project.as_ref().unwrap().views[doc];
    let (s, mid) = (v.to_screen(f.bbox.center()), v.screen.center());
    assert!((s - mid).length() < 3.0, "{s:?} is not at {mid:?}");
}

#[test]
fn a_part_probed_from_the_sheet_is_shown_on_the_board_and_the_sheet_stays() {
    let mut h = harness(&[BOARD, CHILD]);
    start(&mut h);
    let before = revisions(&h);
    probe(&mut h, CHILD, r1_body());
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    assert_eq!(
        said(&h),
        "Cross Probe: Part R1 – shown in Demo.PcbDoc (Ctrl+click to go there)"
    );
    // in the status bar and as a row of Messages
    assert_eq!(h.get_all_by_label(&said(&h)).count(), 2);
    assert_eq!(focused(&h), CHILD);
    assert!(in_front(&h, CHILD), "both are tabs of one place");
    assert_eq!(h.state().tool, Some(Tool::CrossProbe), "ready for the next");
    assert!(sheet_sel(&h, CHILD).is_empty());
    // Ctrl + click goes there and ends the tool
    click(&mut h, CHILD, r1_body(), true, egui::PointerButton::Primary);
    assert_eq!(focused(&h), BOARD);
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    assert_eq!(h.state().tool, None);
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    centred_on_focus(&h, BOARD);
    assert_eq!(before, revisions(&h), "a probe edits nothing");
    assert!(!h.state().project.as_ref().unwrap().is_dirty(BOARD));
    assert!(!h.state().project.as_ref().unwrap().is_dirty(CHILD));
}

#[test]
fn side_by_side_a_pad_brings_the_hidden_sheet_to_the_front_and_the_board_keeps_the_keyboard() {
    let mut h = harness(&[BOARD, CHILD, TOP]);
    split(&mut h, &[CHILD, TOP]);
    focus_tab(&mut h, BOARD);
    assert!(!in_front(&h, CHILD));
    start(&mut h);
    let c = comp(&h);
    let pad = board(&h).pads_of(c).find(|p| p.name == "2").unwrap();
    let at = pad.position;
    probe(&mut h, BOARD, at);
    assert_eq!(sheet_sel(&h, CHILD), [pin(&h, "2")]);
    assert_eq!(said(&h), "Cross Probe: Pad R1-2 – shown in Child.SchDoc");
    assert!(in_front(&h, CHILD) && in_front(&h, BOARD));
    assert_eq!(focused(&h), BOARD);
    assert_eq!(h.state().tool, Some(Tool::CrossProbe));
    centred_on_focus(&h, CHILD);
    // the component between its pads
    let at = board(&h).component(c).unwrap().position;
    probe(&mut h, BOARD, at);
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
    centred_on_focus(&h, CHILD);
}

#[test]
fn a_wire_shows_the_copper_of_its_net_without_the_pours() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    start(&mut h);
    probe(&mut h, CHILD, mil(3000.0, 3700.0));
    assert!(said(&h).starts_with("Cross Probe: Net GND – shown in Demo.PcbDoc"));
    let b = board(&h);
    let gnd = b.nets().iter().find(|n| n.name == "GND").unwrap().id;
    let sel = board_sel(&h);
    let want = b.pads().iter().filter(|p| p.net == Some(gnd)).count()
        + b.vias().iter().filter(|p| p.net == Some(gnd)).count()
        + b.tracks().iter().filter(|p| p.net == Some(gnd)).count()
        + b.arcs().iter().filter(|p| p.net == Some(gnd)).count();
    assert!(want > 0);
    assert_eq!(sel.len(), want);
    assert!(b.polygons().iter().any(|p| p.net == Some(gnd)));
    assert!(sel
        .iter()
        .all(|id| b.kind_of(*id) != Some(ObjKind::Polygon)));
    // all of it is in the view
    let v = h.state().project.as_ref().unwrap().views[BOARD];
    for id in sel {
        let r = tr_render::board_pick::object_box(b, id);
        for p in [r.min, r.max] {
            assert!(v.screen.expand(1.0).contains(v.to_screen(p)), "{id:?}");
        }
    }
    // the pin wins over the wire that ends on it and over its part
    probe(&mut h, CHILD, mil(3000.0, 3400.0));
    assert!(
        said(&h).starts_with("Cross Probe: Pin R1-1 – "),
        "{}",
        said(&h)
    );
    let pad = board(&h).pads_of(comp(&h)).find(|p| p.name == "1").unwrap();
    assert_eq!(board_sel(&h), [ObjectId::from(pad.id)]);
}

#[test]
fn a_wire_of_a_net_with_nothing_but_a_polygon_shows_the_polygon() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    let b = board(&h);
    let gnd = b.nets().iter().find(|n| n.name == "GND").unwrap().id;
    let polygons: Vec<ObjectId> = (b.polygons().iter().filter(|p| p.net == Some(gnd)))
        .map(|p| p.id.into())
        .collect();
    assert!(!polygons.is_empty());
    let mut gone: Vec<ObjectId> = Vec::new();
    gone.extend(
        b.pads()
            .iter()
            .filter(|p| p.net == Some(gnd))
            .map(|p| ObjectId::from(p.id)),
    );
    gone.extend(
        b.vias()
            .iter()
            .filter(|p| p.net == Some(gnd))
            .map(|p| ObjectId::from(p.id)),
    );
    gone.extend(
        b.tracks()
            .iter()
            .filter(|p| p.net == Some(gnd))
            .map(|p| ObjectId::from(p.id)),
    );
    gone.extend(
        b.arcs()
            .iter()
            .filter(|p| p.net == Some(gnd))
            .map(|p| ObjectId::from(p.id)),
    );
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap().edit_with("test", |b| {
        for id in gone {
            b.remove(id);
        }
    });
    h.run();
    start(&mut h);
    probe(&mut h, CHILD, mil(3000.0, 3700.0));
    let line = said(&h);
    assert!(
        line.starts_with("Cross Probe: Net GND – shown in"),
        "{line}"
    );
    assert_eq!(board_sel(&h), polygons);
}

#[test]
fn a_net_of_several_sheets_shows_the_first_and_names_the_rest() {
    let mut h = harness(&[BOARD]);
    start(&mut h);
    let b = board(&h);
    let sig = b.nets().iter().find(|n| n.name == "SIG").unwrap().id;
    let track = b.tracks().iter().find(|t| t.net == Some(sig)).unwrap();
    let id = ObjectId::from(track.id);
    assert!(h.state_mut().cross_probe(BOARD, Picked::Board(id), false));
    assert_eq!(
        said(&h),
        "Cross Probe: Net SIG – shown in Top.SchDoc (+1 more sheet) (Ctrl+click to go there)"
    );
    assert!(!sheet_sel(&h, TOP).is_empty());
    assert!(sheet_sel(&h, CHILD).is_empty());
    let open = h.state().open_document_tabs();
    assert_eq!(open, [BOARD], "a plain click opens no tab");
}

#[test]
fn without_a_counterpart_nothing_changes_and_the_reason_is_shown() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    let c = comp(&h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap().edit_with("ECO", |b| {
        b.remove(ObjectId::from(c));
    });
    let other = p.boards[BOARD].as_ref().ok().unwrap().board();
    let keep = vec![ObjectId::from(other.vias().iter().next().unwrap().id)];
    p.board_selection.insert(BOARD.into(), keep.clone());
    h.run();
    start(&mut h);
    let view = h.state().project.as_ref().unwrap().views[BOARD];
    probe(&mut h, CHILD, r1_body());
    let line = "Cross Probe: Part R1 has no counterpart on Demo.PcbDoc";
    assert_eq!(said(&h), line);
    assert_eq!(h.state().toast.as_ref().unwrap().text, line);
    assert_eq!(board_sel(&h), keep);
    assert!(messages::focus(&h.ctx).is_none());
    assert_eq!(h.state().tool, Some(Tool::CrossProbe));
    // Ctrl + click does not leave either
    click(&mut h, CHILD, r1_body(), true, egui::PointerButton::Primary);
    assert_eq!(focused(&h), CHILD);
    let now = h.state().project.as_ref().unwrap().views[BOARD];
    assert_eq!(now.to_screen(Point::ORIGIN), view.to_screen(Point::ORIGIN));
    // an object that is no part of the netlist; empty paper says nothing
    let n = h.state().messages.len();
    probe(&mut h, CHILD, mil(7000.0, 3400.0));
    assert_eq!(
        said(&h),
        "Cross Probe: click a part, a pin, a wire or a net label"
    );
    probe(&mut h, CHILD, mil(5000.0, 5000.0));
    assert_eq!(h.state().messages.len(), n + 1);
}

#[test]
fn esc_and_right_click_end_the_tool_and_keep_the_selection() {
    let mut h = harness(&[BOARD, CHILD]);
    let r1 = part(&h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(CHILD.into(), vec![r1]);
    h.run();
    // T, C starts it
    h.key_press(egui::Key::T);
    h.run();
    h.key_press(egui::Key::C);
    h.run();
    assert_eq!(h.state().tool, Some(Tool::CrossProbe));
    h.get_by_label(tr_ui::cross_probe::HINT);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    assert_eq!(sheet_sel(&h, CHILD), [r1]);
    start(&mut h);
    let paper = mil(5000.0, 5000.0);
    click(&mut h, CHILD, paper, false, egui::PointerButton::Secondary);
    assert_eq!(h.state().tool, None);
    assert_eq!(sheet_sel(&h, CHILD), [r1]);
    assert!(h.query_by_label("Bring To Front").is_none(), "no menu");
    // the same on the board
    focus_tab(&mut h, BOARD);
    let c = ObjectId::from(comp(&h));
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(BOARD.into(), vec![c]);
    start(&mut h);
    let at = board(&h).component(comp(&h)).unwrap().position;
    click(&mut h, BOARD, at, false, egui::PointerButton::Secondary);
    assert_eq!(h.state().tool, None);
    assert_eq!(board_sel(&h), [c]);
}

#[test]
fn the_right_click_menu_of_one_object_goes_to_its_counterpart() {
    let mut h = harness(&[BOARD, CHILD]);
    click(
        &mut h,
        CHILD,
        r1_body(),
        false,
        egui::PointerButton::Secondary,
    );
    h.get_by_label("Cross Probe").click();
    h.run();
    h.run();
    assert_eq!(focused(&h), BOARD);
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    let at = board(&h).component(comp(&h)).unwrap().position;
    click(&mut h, BOARD, at, false, egui::PointerButton::Secondary);
    h.get_by_label("Cross Probe").click();
    h.run();
    h.run();
    assert_eq!(focused(&h), CHILD);
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
}

#[test]
fn the_menu_entry_is_off_where_nothing_can_be_probed() {
    let mut h = harness(&[CHILD, "Sample.SchLib"]);
    assert!(h.state().cross_probe_refusal().is_some());
    h.get_by_label("Tools").click();
    h.run();
    let entry = h.get_by_label("Cross Probe  T, C");
    assert!(entry.accesskit_node().is_disabled());
    h.state_mut().start_cross_probe();
    assert_eq!(h.state().tool, None);
    assert_eq!(
        said(&h),
        "Cross Probe: Open a schematic or a board of the project first"
    );
}

#[test]
fn a_damaged_sheet_is_said_once_and_named_as_the_reason() {
    let mut h = harness(&[CHILD, BOARD]);
    let part = part(&h);
    let c = comp(&h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap().edit_with("ECO", |b| {
        b.remove(ObjectId::from(c));
    });
    let ed = p.editor(CHILD).unwrap();
    let pins: Vec<SchId> = (ed.sheet.children(part))
        .filter(|o| o.kind == tr_model::sch::SchKind::Pin)
        .map(|o| o.id)
        .collect();
    for pin in pins {
        ed.modify(pin, "damage", |o| {
            o.location = Point::new(i64::MAX, i64::MAX)
        });
    }
    let damaged = |h: &H| {
        let said = |m: &&String| m.contains("the file is damaged");
        h.state().messages.iter().filter(said).count()
    };
    assert!(!h.state_mut().cross_probe(CHILD, Picked::Sheet(part), false));
    assert_eq!(
        said(&h),
        "Cross Probe: Part R1 has no counterpart on Demo.PcbDoc \
(a sheet is damaged and not everything on it connects, see Messages)"
    );
    let n = damaged(&h);
    assert!(n > 0);
    h.state_mut().cross_probe(CHILD, Picked::Sheet(part), false);
    assert_eq!(damaged(&h), n);
}
