//! QUEUE Q-233, step 3: Tools › Cross Select Mode – what is selected in one editor is selected in the other, no view
//! moves and nothing is edited. Synthetic sample project, real pointer clicks and keys on the canvases.
use super::cross_probe::*;
use egui::{Key, Modifiers, PointerButton::Primary};
use egui_kittest::kittest::Queryable;
use tr_model::sch::SchId;
use tr_model::units::Point;
use tr_model::{ObjKind, ObjectId};
use tr_ui::messages;

const MODE: &str = "Cross Select Mode";

/// Tools › Cross Select Mode.
fn toggle(h: &mut H) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label(MODE).click();
    h.run();
    assert!(h.query_by_label(MODE).is_none(), "the menu has closed");
}

fn views(h: &H) -> Vec<(f64, (f64, f64))> {
    let v = &h.state().project.as_ref().unwrap().views;
    [CHILD, BOARD].map(|d| (v[d].scale, v[d].center)).to_vec()
}

fn select(h: &mut H, doc: &str, ids: &[SchId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(doc.into(), ids.to_vec());
    h.run();
}

/// An empty place of the sheet / of the board.
const NOWHERE: Point = Point {
    x: 25_400_000,
    y: 25_400_000,
};

#[test]
fn a_part_selected_on_the_sheet_is_selected_on_the_board_and_back() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    // off: the two sides are independent
    click(&mut h, CHILD, r1_body(), false, Primary);
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
    assert!(board_sel(&h).is_empty());
    // turning it on changes nothing yet
    toggle(&mut h);
    assert!(h.state().autosave.prefs.cross_select);
    assert!(board_sel(&h).is_empty());
    let (before, seen) = (revisions(&h), views(&h));
    click(&mut h, CHILD, NOWHERE, false, Primary);
    click(&mut h, CHILD, r1_body(), false, Primary);
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    assert_eq!(focused(&h), CHILD);
    click(&mut h, CHILD, NOWHERE, false, Primary);
    assert!(sheet_sel(&h, CHILD).is_empty() && board_sel(&h).is_empty());
    // from the board: the same mode, ticked there too
    focus_tab(&mut h, BOARD);
    let at = board(&h).component(comp(&h)).unwrap().position;
    click(&mut h, BOARD, at, false, Primary);
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
    assert_eq!(focused(&h), BOARD);
    // nothing moved, nothing is dimmed, nothing was edited
    assert_eq!(views(&h), seen);
    assert!(messages::focus(&h.ctx).is_none());
    assert_eq!(revisions(&h), before);
    // off again
    toggle(&mut h);
    click(&mut h, BOARD, Point::mil(700.0, -60.0), false, Primary);
    assert!(board_sel(&h).is_empty());
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
}

#[test]
fn select_all_carries_parts_and_nets_and_does_not_come_back() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    toggle(&mut h);
    click(&mut h, CHILD, NOWHERE, false, Primary);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    let all = sheet_sel(&h, CHILD);
    assert!(all.len() > 3, "{all:?}");
    let got = board_sel(&h);
    assert!(got.contains(&comp(&h).into()));
    let b = board(&h);
    let gnd = b.net_by_name("GND").unwrap().id;
    let copper: Vec<ObjectId> = (b.pads().iter().filter(|p| p.net == Some(gnd)))
        .map(|p| p.id.into())
        .chain((b.vias().iter().filter(|v| v.net == Some(gnd))).map(|v| v.id.into()))
        .collect();
    assert!(copper.len() > 1 && copper.iter().all(|id| got.contains(id)));
    assert!((got.iter()).all(|id| b.kind_of(*id) != Some(ObjKind::Polygon)));
    let mut unique = got.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), got.len(), "nothing twice");
    // the sheet keeps objects that stand for nothing on the board
    h.run_steps(5);
    assert_eq!((sheet_sel(&h, CHILD), board_sel(&h)), (all, got));
}

#[test]
fn pads_and_copper_give_pins_and_wires_in_the_order_of_the_selection() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    toggle(&mut h);
    let pads: Vec<ObjectId> = ["2", "1"]
        .map(|n| {
            board(&h)
                .pads_of(comp(&h))
                .find(|p| p.name == n)
                .unwrap()
                .id
        })
        .map(ObjectId::from)
        .to_vec();
    let set = |h: &mut H, ids: Vec<ObjectId>| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(BOARD.into(), ids);
        h.run();
    };
    set(&mut h, pads.clone());
    assert_eq!(sheet_sel(&h, CHILD), [pin(&h, "2"), pin(&h, "1")]);
    assert_eq!(board_sel(&h), pads, "not written back");
    // a track of the net of pad 2: everything on the net on the sheet
    let sig = board(&h).net_by_name("SIG").unwrap().id;
    let track = board(&h).tracks().iter().find(|t| t.net == Some(sig));
    let track = ObjectId::from(track.unwrap().id);
    set(&mut h, vec![track, track]);
    let sel = sheet_sel(&h, CHILD);
    assert!(sel.contains(&pin(&h, "2")) && sel.len() > 1, "{sel:?}");
    assert!(!sel.contains(&part(&h)) && !sel.contains(&pin(&h, "1")));
    let top = sheet_sel(&h, TOP);
    assert!(!top.is_empty(), "the net goes over two sheets");
    // a pin stands for its pad, not for the net; what the board had selected on the other sheet ends
    let one = pin(&h, "1");
    select(&mut h, CHILD, &[one]);
    assert_eq!(board_sel(&h), [pads[1]]);
    assert!(sheet_sel(&h, TOP).is_empty());
    // what the user selects on two sheets counts together, in the order of the project
    select(&mut h, TOP, &top);
    assert_eq!(sheet_sel(&h, CHILD), [one]);
    let both = board_sel(&h);
    assert!(both.contains(&track) && both.contains(&pads[1]), "{both:?}");
}

/// Nothing is loaded for a click; the selection is there when the board is opened.
#[test]
fn a_board_that_is_not_open_gets_the_selection_when_it_opens() {
    let mut h = harness(&[CHILD]);
    toggle(&mut h);
    click(&mut h, CHILD, r1_body(), false, Primary);
    let p = h.state().project.as_ref().unwrap();
    assert!(p.boards.is_empty() && p.board_selection.is_empty());
    h.state_mut().open_document(BOARD);
    h.run();
    h.run();
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    assert_eq!(sheet_sel(&h, CHILD), [part(&h)]);
}

/// Cross Probe shows a counterpart and leaves the clicked document alone, the mode on or off.
#[test]
fn a_probe_is_not_carried_back() {
    let mut h = harness(&[CHILD, BOARD]);
    split(&mut h, &[BOARD]);
    focus_tab(&mut h, CHILD);
    toggle(&mut h);
    h.state_mut().start_cross_probe();
    click(&mut h, CHILD, r1_body(), false, Primary);
    assert_eq!(board_sel(&h), [ObjectId::from(comp(&h))]);
    assert!(sheet_sel(&h, CHILD).is_empty());
}
