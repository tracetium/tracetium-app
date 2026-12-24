//! QUEUE Q-371 (parity P-pcb-0003): Edit › Select › Connected Copper (Ctrl+H) on the synthetic sample board. The
//! command waits for clicks: a click on a copper object selects the board objects of its copper piece (everything
//! reached through touching copper – checked here against a fresh `tr_geom::conn::Connectivity` of the board), the
//! next click starts again (not cumulative), a click beside copper changes nothing, Esc ends the command and keeps
//! the selection. Copper a component owns connects the piece but is not selected. On a sheet the command is
//! disabled in the menu and Ctrl+H does nothing.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::collections::BTreeSet;
use tr_model::units::{mil, Point};
use tr_model::ObjectId;
use tr_ui::{PickCmd, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";
const ITEM: &str = "Connected Copper  Ctrl+H";

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-selconn-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn board<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
}

fn click(h: &mut Harness<'static, TracetiumApp>, w: Point) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(w);
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

/// Ids of the copper primitives no component owns (pours included).
fn free_copper(b: &tr_model::Board) -> BTreeSet<u64> {
    let mut s = BTreeSet::new();
    s.extend(
        b.tracks()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(
        b.arcs()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(
        b.vias()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(
        b.pads()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(
        b.fills()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(
        b.regions()
            .iter()
            .filter(|x| x.component.is_none())
            .map(|x| x.id.0),
    );
    s.extend(b.polygons().iter().map(|x| x.id.0));
    s
}

/// The copper pieces of the board from a fresh build: (all members, the free board objects among them).
fn pieces(b: &tr_model::Board) -> Vec<(Vec<u64>, Vec<ObjectId>)> {
    let (g, _) = tr_geom::model::from_model_planes(b, tr_geom::plane::PlaneOpts::default());
    let free = free_copper(b);
    tr_geom::conn::Connectivity::build(&g)
        .components
        .iter()
        .map(|c| {
            (
                c.objs.clone(),
                c.objs
                    .iter()
                    .filter(|o| free.contains(o))
                    .map(|o| ObjectId(*o))
                    .collect(),
            )
        })
        .collect()
}

fn mid(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

fn start_from_menu(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label_contains("Select ⏵").click();
    h.run();
    h.get_by_label(ITEM).click();
    h.run();
}

#[test]
fn clicks_select_the_copper_piece_under_them_until_esc() {
    let mut h = harness("pcb", DOC);
    let all = pieces(board(&h));
    // the free tracks of the board, each with its piece; the first one is clicked
    let tracks: Vec<(Point, usize)> = board(&h)
        .tracks()
        .iter()
        .filter(|t| t.component.is_none())
        .map(|t| {
            let k = all.iter().position(|(m, _)| m.contains(&t.id.0)).unwrap();
            (mid(t.start, t.end), k)
        })
        .collect();
    let (p1, k1) = tracks[0];
    // a free pad of another copper piece is the second click
    let (p2, k2) = board(&h)
        .pads()
        .iter()
        .filter(|p| p.component.is_none())
        .find_map(|p| {
            let k = all.iter().position(|(m, _)| m.contains(&p.id.0))?;
            (k != k1).then_some((p.position, k))
        })
        .expect("the sample board has a free pad outside the copper piece of its first free track");
    assert!(
        all[k1].1.len() >= 2,
        "piece 1 holds more than the clicked track: {:?}",
        all[k1]
    );

    start_from_menu(&mut h);
    assert_eq!(h.state().pick_cmd, Some(PickCmd::SelectConnectedCopper));
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Select Connected Copper: click a track, pad, via or pour")),
        "the prompt is in Messages: {:?}",
        h.state().messages
    );
    // a click beside all copper: nothing selected, the reason in Messages, the command keeps waiting
    click(&mut h, Point::new(mil(40.0), mil(40.0)));
    assert!(selection(&h).is_empty());
    assert_eq!(h.state().pick_cmd, Some(PickCmd::SelectConnectedCopper));
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Select Connected Copper: no copper under the click")));

    click(&mut h, p1);
    assert_eq!(selection(&h), all[k1].1, "piece of the first track");
    assert_eq!(
        h.state().pick_cmd,
        Some(PickCmd::SelectConnectedCopper),
        "waits for the next click"
    );
    let line = format!(
        "Select Connected Copper: {} object(s) selected",
        all[k1].1.len()
    );
    assert!(
        h.state().messages.iter().any(|m| m.starts_with(&line)),
        "{line}: {:?}",
        h.state().messages
    );
    // the next click starts again: only the second piece
    click(&mut h, p2);
    assert_eq!(selection(&h), all[k2].1, "piece of the second track");
    assert!(selection(&h).iter().all(|id| !all[k1].1.contains(id)));

    // Esc ends the command, the selection stays; a click then selects one object as always
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert_eq!(selection(&h), all[k2].1);
    click(&mut h, p1);
    assert_eq!(selection(&h).len(), 1, "a plain click again");
    // right-click on the selected track › Select Connected Copper: its piece joins the selection
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(p1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.get_by_label("Select Connected Copper").click();
    h.run();
    let mut got = selection(&h);
    got.sort();
    assert_eq!(got, all[k1].1, "the piece of the selected track");
    assert_eq!(h.state().pick_cmd, None, "the menu entry acts at once");
}

#[test]
fn ctrl_h_starts_it_and_a_pad_of_a_part_carries_the_connection_without_being_selected() {
    let mut h = harness("pad", DOC);
    let all = pieces(board(&h));
    // a pad of a component whose piece also holds free copper
    let free = free_copper(board(&h));
    let (at, k) = board(&h)
        .pads()
        .iter()
        .filter(|p| p.component.is_some())
        .find_map(|p| {
            let k = all.iter().position(|(m, _)| m.contains(&p.id.0))?;
            (!all[k].1.is_empty()).then_some((p.position, k))
        })
        .expect("a component pad connected to free copper");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(at));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::H);
    h.run();
    assert_eq!(h.state().pick_cmd, Some(PickCmd::SelectConnectedCopper));
    assert_eq!(h.state().last_shortcut.as_deref(), Some("Ctrl+H"));
    click(&mut h, at);
    let sel = selection(&h);
    assert_eq!(sel, all[k].1);
    assert!(
        sel.iter().all(|id| free.contains(&id.0)),
        "no pad of a part, no component: {sel:?}"
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("of components connect them and are not selected")),
        "{:?}",
        h.state().messages
    );
    // right-click ends the command too
    let pos = view.to_screen(Point::new(mil(40.0), mil(40.0)));
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert_eq!(selection(&h), all[k].1, "the selection stays");
}

#[test]
fn on_a_sheet_the_command_is_disabled_and_says_why() {
    let mut h = harness("sch", SCH);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::H);
    h.run();
    assert_eq!(h.state().pick_cmd, None, "Ctrl+H does nothing on a sheet");
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label_contains("Select ⏵").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(ITEM)).is_disabled(),
        "disabled without a board in front"
    );
    // the command itself refuses with the reason (palette / scripted callers)
    assert!(!h.state_mut().start_select_connected_copper());
    assert_eq!(h.state().pick_cmd, None);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Select Connected Copper: open a board document first")));
}

const IDLE: &str = "Select · drag moves · Space rotates · L flips while dragging";
const WAIT: &str =
    "Select Connected Copper · click a track, pad, via or pour · Esc / right-click ends";
const ADD_OFF: &str = "Add to the selection: off  (Space)";
const ADD_ON: &str = "Add to the selection: on  (Space)";

fn sorted(mut v: Vec<ObjectId>) -> Vec<ObjectId> {
    v.sort();
    v
}

/// QUEUE Q-394: while the command waits the status bar says so (name, what to click, how it ends) instead of the
/// idle hint, with the switch "Add to the selection: off  (Space)" next to it; Space or a click on the switch
/// makes the clicks add to the selection (shown on the switch and in Messages), again makes each click start a
/// new selection; a new start of the command is not adding. The click points are
/// the ones of the ui-script selcopper: the free track at (815, 600) mil and the free pad P1.
#[test]
fn the_status_bar_says_what_the_command_waits_for_and_space_makes_the_clicks_add() {
    let mut h = harness("q394", DOC);
    let all = pieces(board(&h));
    let p1 = Point::new(mil(815.0), mil(600.0));
    let p2 = Point::new(mil(251.9685), mil(322.8346));
    let piece_at = |h: &Harness<'static, TracetiumApp>, at: Point, track: bool| -> usize {
        let b = board(h);
        let near = |q: Point| (q.x - at.x).abs() <= mil(1.0) && (q.y - at.y).abs() <= mil(1.0);
        let id = if track {
            b.tracks()
                .iter()
                .find(|t| t.component.is_none() && near(Point::new(at.x, t.start.y)))
                .map(|t| t.id.0)
        } else {
            b.pads().iter().find(|p| near(p.position)).map(|p| p.id.0)
        }
        .expect("the sample board has the object of the ui-script");
        all.iter().position(|(m, _)| m.contains(&id)).unwrap()
    };
    let (k1, k2) = (piece_at(&h, p1, true), piece_at(&h, p2, false));
    assert_ne!(k1, k2, "two copper pieces");
    let both: Vec<ObjectId> = sorted(all[k1].1.iter().chain(&all[k2].1).copied().collect());
    assert_eq!(both.len(), 3, "the ui-script waits for 2 + 1 object(s)");

    assert!(h.query_by_label(IDLE).is_some(), "idle hint");
    start_from_menu(&mut h);
    h.run();
    assert!(
        h.query_by_label(WAIT).is_some(),
        "the status bar says what the command waits for"
    );
    assert!(h.query_by_label(ADD_OFF).is_some(), "with the switch");
    assert!(h.query_by_label(IDLE).is_none(), "instead of the idle hint");
    assert!(!h.state().pick_add);
    click(&mut h, p1);
    assert_eq!(selection(&h), all[k1].1);

    h.key_press(egui::Key::Space);
    h.run();
    h.run();
    assert!(h.state().pick_add, "Space: the clicks add");
    assert_eq!(h.state().last_shortcut.as_deref(), Some("Space"));
    assert_eq!(
        selection(&h),
        all[k1].1,
        "Space itself changes nothing on the board"
    );
    assert!(
        h.query_by_label(ADD_ON).is_some(),
        "the status bar shows the switch"
    );
    assert!(h.query_by_label(WAIT).is_some());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m == "Select Connected Copper: the next clicks add to the selection (Space again: each click starts a new selection)"));
    click(&mut h, p2);
    assert_eq!(
        sorted(selection(&h)),
        both,
        "the second piece joined the first"
    );
    let line = "; added – 3 object(s) in the selection now (click again, Esc ends)";
    assert!(
        h.state().messages.iter().any(|m| m.ends_with(line)),
        "{:?}",
        h.state().messages
    );
    click(&mut h, p2);
    assert_eq!(sorted(selection(&h)), both, "nothing is selected twice");
    // a click beside copper keeps the selection
    click(&mut h, Point::new(mil(40.0), mil(40.0)));
    assert_eq!(sorted(selection(&h)), both);

    h.key_press(egui::Key::Space);
    h.run();
    h.run();
    assert!(!h.state().pick_add);
    assert!(h.query_by_label(ADD_OFF).is_some());
    click(&mut h, p2);
    assert_eq!(
        selection(&h),
        all[k2].1,
        "each click starts a new selection again"
    );
    // the switch in the status bar does the same as Space (never a key alone)
    h.get_by_label(ADD_OFF).click();
    h.run();
    h.run();
    assert!(h.state().pick_add, "a click on the switch");
    assert_eq!(h.state().pick_cmd, Some(PickCmd::SelectConnectedCopper));
    assert_eq!(selection(&h), all[k2].1);
    click(&mut h, p1);
    assert_eq!(sorted(selection(&h)), both);
    h.get_by_label(ADD_ON).click();
    h.run();
    h.run();
    assert!(!h.state().pick_add);

    // a new start of the command never adds
    h.key_press(egui::Key::Space);
    h.run();
    assert!(h.state().pick_add);
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert!(h.query_by_label(IDLE).is_some(), "the idle hint is back");
    assert!(h.query_by_label(ADD_ON).is_none() && h.query_by_label(ADD_OFF).is_none());
    assert!(h.state_mut().start_select_connected_copper());
    h.run();
    assert!(!h.state().pick_add);
    assert!(h.query_by_label(ADD_OFF).is_some());
    // Space without a waiting copper selection command is not taken
    h.key_press(egui::Key::Escape);
    h.run();
    h.state_mut().last_shortcut = None; // the Space presses above are still noted there
    h.key_press(egui::Key::Space);
    h.run();
    assert!(!h.state().pick_add);
    assert_ne!(h.state().last_shortcut.as_deref(), Some("Space"));
}

/// QUEUE Q-394: the other commands that wait for a click say it in the status bar too – Find Similar Objects on a
/// board and on a sheet, the drawing-order commands of Edit › Move (a polygon pour on a board), Physical Connection.
#[test]
fn every_command_that_waits_for_a_click_says_so_in_the_status_bar() {
    let mut h = harness("q394b", DOC);
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mil(40.0), mil(40.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    h.run();
    assert_eq!(h.state().pick_cmd, Some(PickCmd::FindSimilar));
    let find = "Find Similar Objects · click the reference object · Esc / right-click cancels";
    assert!(h.query_by_label(find).is_some(), "Find Similar on a board");
    // Space is not taken by a command that selects nothing by itself, and it has no switch
    h.key_press(egui::Key::Space);
    h.run();
    assert!(!h.state().pick_add);
    assert!(h.query_by_label(ADD_OFF).is_none());
    for (cmd, text) in [
        (
            PickCmd::BringToFront,
            "Bring To Front · click the object – a polygon pour · Esc / right-click cancels",
        ),
        (
            PickCmd::SelectPhysicalConnection {
                single_layer: false,
            },
            "Select Physical Connection · click a track, arc or via · Esc / right-click ends",
        ),
    ] {
        assert!(h.state_mut().start_pick(cmd));
        h.run();
        h.run();
        assert!(h.query_by_label(text).is_some(), "{text}");
    }
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label(IDLE).is_some());

    let mut h = harness("q394c", SCH);
    for (cmd, text) in [
        (PickCmd::FindSimilar, find),
        (
            PickCmd::SendToBack,
            "Send To Back · click the object · Esc / right-click cancels",
        ),
    ] {
        assert!(h.state_mut().start_pick(cmd));
        h.run();
        h.run();
        assert!(h.query_by_label(text).is_some(), "{text}");
    }
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h
        .query_by_label("Select · drag moves · Space rotates · X / Y mirror")
        .is_some());
}
