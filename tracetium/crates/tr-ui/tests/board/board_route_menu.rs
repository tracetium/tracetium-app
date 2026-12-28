//! The Route menu: Un-Route and Fanout on the sample board, one undo step each, and what the check says afterwards.

use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions};
use tr_model::units::mil;
use tr_model::{Board, ObjectId, PolygonId, RuleType};
use tr_ui::route_cmds::{fanout, UnRoute};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type H = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (H, std::path::PathBuf) {
    let id = std::thread::current().id();
    let name = format!("tr-ui-route-{tag}-{}-{id:?}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn editor(h: &mut H) -> &mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap()
}

fn select(h: &mut H, ids: Vec<ObjectId>) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids);
    h.run();
}

fn r1(h: &mut H) -> ObjectId {
    let b = &editor(h).board;
    let c = b.components().iter().find(|c| c.designator == "R1");
    c.unwrap().id.into()
}

fn open(h: &mut H, labels: &[&str]) {
    for label in labels {
        if *label == "Un-Route" {
            h.get_by_label_contains(label).click();
        } else {
            item(h, label).click();
        }
        h.run();
    }
}

/// The menu item or button; the Properties panel has labels of the same text.
fn item<'h>(h: &'h H, label: &'h str) -> egui_kittest::Node<'h> {
    h.get_by_role_and_label(egui::accesskit::Role::Button, label)
}

fn disabled(h: &H, label: &str) -> bool {
    item(h, label).accesskit_node().is_disabled()
}

fn wait(h: &mut H, label: &str) {
    for _ in 0..400 {
        if h.query_by_label(label).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    panic!("no {label}");
}

/// Tracks, vias.
fn routing(h: &mut H) -> (usize, usize) {
    let b = &editor(h).board;
    let copper = b.tracks().iter().filter(|t| t.net.is_some()).count();
    (copper, b.vias().len())
}

fn last(h: &H) -> String {
    h.state().messages.last().unwrap().clone()
}

fn fill(b: &Board) -> Option<Vec<tr_model::shape::Shape>> {
    b.polygons().iter().next().unwrap().fill.clone()
}

/// What the check finds except the stubs' free ends, without the names of objects.
fn violations(b: &Board) -> BTreeSet<String> {
    let all = BatchOptions {
        stop_after: 0,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &all, &AtomicBool::new(false), &mut |_| ());
    let rows = r.violations.iter();
    rows.filter(|v| v.rule_type != Some(RuleType::NetAntennae))
        .map(|v| format!("{} {:?}", v.message, v.at))
        .collect()
}

#[test]
fn unroute_takes_the_connection_of_the_selected_part_in_one_step() {
    let (mut h, _dir) = harness("unroute");
    assert_eq!(routing(&mut h), (1, 1));
    // nothing is selected: only All can run
    open(&mut h, &["Route", "Un-Route"]);
    let off: Vec<bool> = UnRoute::ALL
        .iter()
        .map(|c| disabled(&h, c.label()))
        .collect();
    assert_eq!(off, [false, true, true, true]);
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    let part = r1(&mut h);
    select(&mut h, vec![part]);
    open(&mut h, &["Route", "Un-Route", "Component"]);
    assert_eq!(routing(&mut h), (0, 0));
    assert_eq!(last(&h), "Un-Route Component: 1 track and 1 via removed");
    assert_eq!(editor(&mut h).board.polygons().len(), 1);
    assert!(editor(&mut h).undo());
    assert_eq!(routing(&mut h), (1, 1));
    h.state_mut().unroute(UnRoute::Net);
    assert!(last(&h).contains("Select a track"), "{}", last(&h));
}

#[test]
fn locked_routing_stays_and_the_message_leads_to_it() {
    let (mut h, _dir) = harness("locked");
    let via = editor(&mut h).edit_with("Lock", |b| {
        let id = b.board().vias().iter().next().unwrap().id;
        b.via_mut(id).unwrap().flags.locked = true;
        id
    });
    select(&mut h, vec![via.into()]);
    h.state_mut().unroute(UnRoute::Net);
    let said = "Un-Route Net: 1 track removed; 1 via locked, not removed";
    assert_eq!(last(&h), said);
    assert_eq!(routing(&mut h), (0, 1));
    // nothing left that may go: no undo step
    let revision = editor(&mut h).revision;
    h.state_mut().unroute(UnRoute::All);
    let said = "Un-Route All: no routing to remove; 1 via locked, not removed";
    assert_eq!(last(&h), said);
    assert_eq!(editor(&mut h).revision, revision);
}

#[test]
fn fanout_previews_places_and_pours_again_in_one_step() {
    let (mut h, dir) = harness("fanout");
    open(&mut h, &["Route"]);
    assert!(disabled(&h, fanout::ITEM));
    h.key_press(egui::Key::Escape);
    h.run();
    let part = r1(&mut h);
    select(&mut h, vec![part]);
    open(&mut h, &["Route", "Un-Route", "Component"]);
    let (before, pour) = {
        let ed = editor(&mut h);
        ed.edit_with("Repour", |b| {
            let all: Vec<PolygonId> = b.board().polygons().iter().map(|p| p.id).collect();
            tr_ui::pour_edit::repour_in(b, &all);
        });
        (violations(&ed.board), fill(&ed.board))
    };
    open(&mut h, &["Route", fanout::ITEM]);
    wait(&mut h, "Fan Out 2 Pads");
    h.step();
    assert_eq!(fanout::previewed(&h.ctx, DOC), (2, 0));
    assert_eq!(routing(&mut h), (0, 0));
    // another direction is planned anew
    h.get_by_label("Alternate").click();
    h.step();
    wait(&mut h, "Fan Out 2 Pads");
    h.get_by_label("Out").click();
    h.step();
    wait(&mut h, "Fan Out 2 Pads");
    h.get_by_label("Fan Out 2 Pads").click();
    h.run();
    assert_eq!(fanout::previewed(&h.ctx, DOC), (0, 0));
    assert!(h.query_by_label("Longest stub").is_none());
    assert_eq!(routing(&mut h), (2, 2));
    assert_eq!(
        last(&h),
        "Fanout: 2 pads fanned out, 1 polygon poured again"
    );
    let ed = editor(&mut h);
    let xs: Vec<i64> = ed.board.vias().iter().map(|v| v.position.x).collect();
    assert!(xs[0] < mil(552.0) && xs[1] > mil(648.0), "outwards: {xs:?}");
    assert_ne!(fill(&ed.board), pour, "poured around the vias");
    let new: Vec<String> = violations(&ed.board).difference(&before).cloned().collect();
    assert_eq!(new, Vec::<String>::new());
    // one step
    assert!(ed.undo());
    assert_eq!(fill(&ed.board), pour);
    assert_eq!(routing(&mut h), (0, 0));
    assert!(editor(&mut h).redo());
    // both pads have a stub now: nothing more to do, and the window says so
    select(&mut h, vec![part]);
    open(&mut h, &["Route", fanout::ITEM]);
    wait(&mut h, "No pad gets a via. 2 pads already routed.");
    assert!(disabled(&h, "Fan Out"));
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().fanout.is_none());
    // saved and read again
    let app = h.state_mut();
    app.project.as_mut().unwrap().save_board(DOC).unwrap();
    app.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    app.open_document(DOC);
    h.run();
    assert_eq!(routing(&mut h), (2, 2));
}

#[test]
fn pads_without_a_place_are_listed_and_stale_pours_are_marked() {
    let (mut h, _dir) = harness("noplace");
    h.state_mut().board_defaults.no_auto_repour = true;
    let part = r1(&mut h);
    select(&mut h, vec![part]);
    h.state_mut().unroute(UnRoute::Component);
    // a wall of foreign copper around pad 1
    editor(&mut h).edit_with("Wall", |b| {
        let net = b.net("DP_P");
        let layer = tr_model::Layer::Copper(0);
        let p = |x: f64, y: f64| tr_model::Point::mil(x, y);
        b.add_track(layer, p(535.0, 565.0), p(535.0, 635.0), mil(8.0), Some(net));
        for y in [565.0, 635.0] {
            b.add_track(layer, p(535.0, y), p(600.0, y), mil(8.0), Some(net));
        }
    });
    open(&mut h, &["Route", fanout::ITEM]);
    wait(&mut h, "1 pad has no place:");
    h.step();
    assert_eq!(fanout::previewed(&h.ctx, DOC), (1, 1));
    h.get_by_label("Fan Out 1 Pad").click();
    h.run();
    let said: Vec<String> = h.state().messages.iter().rev().take(2).cloned().collect();
    assert!(
        said[0].starts_with("Fanout: R1-1 (GND): no free place"),
        "{said:?}"
    );
    assert!(said[1].contains("Repour Modified"), "{said:?}");
    assert!(said[1].ends_with("1 pad without a place"), "{said:?}");
    let p = h.state().project.as_ref().unwrap();
    let lb = p.boards[DOC].as_ref().unwrap();
    assert_eq!(lb.modified_pours.len(), 1);
}

/// A right-click on the board at (x, y) mil.
fn right_click(h: &mut H, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(tr_model::Point::mil(x, y));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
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

/// Right-click on R1 with `ids` selected, then the entries `path` of the menu.
fn from_menu(h: &mut H, ids: Vec<ObjectId>, path: &[&str]) {
    select(h, ids);
    right_click(h, 600.0, 600.0);
    for label in path {
        h.get_by_label(label).click();
        h.run();
    }
}

/// Review tracetium-app#242 r1-5: the commands for a part and for a piece of routing are in the right-click menu of the
/// selection too, and say why when they cannot work.
#[test]
fn the_right_click_menu_of_the_selection_has_un_route_and_fanout() {
    let (mut h, _dir) = harness("context");
    let part = r1(&mut h);
    let track: ObjectId = {
        let b = &editor(&mut h).board;
        let t = b.tracks().iter().find(|t| t.net.is_some());
        t.unwrap().id.into()
    };
    let pad: ObjectId = {
        let b = &editor(&mut h).board;
        let of_r1 = |p: &&tr_model::Pad| p.component.map(ObjectId::from) == Some(part);
        b.pads().iter().find(of_r1).unwrap().id.into()
    };
    let actions = "Component Actions ⏵";
    from_menu(&mut h, vec![part], &[actions, "Un-Route Component"]);
    assert_eq!(routing(&mut h), (0, 0));
    assert_eq!(last(&h), "Un-Route Component: 1 track and 1 via removed");
    assert!(editor(&mut h).undo());
    from_menu(&mut h, vec![part], &[actions, fanout::ITEM]);
    assert!(h.state().fanout.is_some(), "the Fanout window is open");
    h.state_mut().fanout = None;
    h.run();
    from_menu(&mut h, vec![track], &["Un-Route Connection"]);
    assert_eq!(routing(&mut h), (0, 0));
    assert_eq!(last(&h), "Un-Route Connection: 1 track and 1 via removed");
    assert!(editor(&mut h).undo());
    from_menu(&mut h, vec![track], &["Net Actions ⏵", "Un-Route Net"]);
    assert_eq!(routing(&mut h), (0, 0));
    assert_eq!(last(&h), "Un-Route Net: 1 track and 1 via removed");
    assert!(editor(&mut h).undo());
    // a pad has a net but is no routing: the entry is there and says what to select
    from_menu(&mut h, vec![pad], &[]);
    assert!(disabled(&h, "Un-Route Connection"));
    assert_eq!(routing(&mut h), (1, 1));
}
