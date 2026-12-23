//! QUEUE Q-372 (parity P-pcb-0004): Edit › Select › Physical Connection and Physical Connection Single Layer.
//! A click on a track, arc or via selects the tracks, arcs and vias that route its connection from pad to pad –
//! the pads are not selected and the routing that leaves a pad on its other side is another connection; Single
//! Layer stops at the layer change (a via) too. The walk is checked on a hand-made board with known answers, the
//! commands (menu, clicks, Esc, right-click entry, disabled on a sheet) on the synthetic sample board.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_model::{Layer, ObjectId, PadShape};
use tr_ui::connections::BoardConnections;
use tr_ui::{PickCmd, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";
const ITEM: &str = "Physical Connection";
const ITEM_1L: &str = "Physical Connection Single Layer";
const PHYS: PickCmd = PickCmd::SelectPhysicalConnection {
    single_layer: false,
};
const PHYS_1L: PickCmd = PickCmd::SelectPhysicalConnection { single_layer: true };

fn ids<const N: usize>(x: [u64; N]) -> Vec<ObjectId> {
    let mut v: Vec<ObjectId> = x.into_iter().map(ObjectId).collect();
    v.sort();
    v
}

/// Pad A – t1 (top) – via 1 – t2 (bottom) – via 2 – t3 (top) – pad B – t4 (top) – pad C, and a stub t5 (top) that
/// leaves t1 in its middle and ends in the open.
#[test]
fn the_walk_goes_from_pad_to_pad_and_single_layer_stops_at_a_via() {
    let mut bb = tr_model::BoardBuilder::new(2, 0);
    let (top, bot) = (Layer::Copper(0), Layer::Copper(1));
    let p = |x: f64, y: f64| Point::mil(x, y);
    let sq = || PadShape::rect(mil(40.0), mil(40.0));
    let w = mil(10.0);
    let pad_a = bb.add_smd_pad(None, "A", p(100.0, 100.0), top, sq(), None);
    let pad_b = bb.add_smd_pad(None, "B", p(700.0, 100.0), top, sq(), None);
    let pad_c = bb.add_smd_pad(None, "C", p(900.0, 100.0), top, sq(), None);
    let t1 = bb.add_track(top, p(100.0, 100.0), p(300.0, 100.0), w, None);
    let v1 = bb.add_via(p(300.0, 100.0), mil(24.0), mil(12.0), None);
    let t2 = bb.add_track(bot, p(300.0, 100.0), p(500.0, 100.0), w, None);
    let v2 = bb.add_via(p(500.0, 100.0), mil(24.0), mil(12.0), None);
    let t3 = bb.add_track(top, p(500.0, 100.0), p(700.0, 100.0), w, None);
    let t4 = bb.add_track(top, p(700.0, 100.0), p(900.0, 100.0), w, None);
    let t5 = bb.add_track(top, p(200.0, 100.0), p(200.0, 300.0), w, None);
    let ed = tr_edit::BoardEditor::new(bb.build());
    let bc = BoardConnections::new(&ed);
    let b = &ed.board;
    let phys = |seed: u64, one: bool| bc.physical_connection(b, ObjectId(seed), one);

    let a_to_b = ids([t1.0, v1.0, t2.0, v2.0, t3.0, t5.0]);
    assert_eq!(phys(t1.0, false), a_to_b, "from the first track");
    assert_eq!(phys(t2.0, false), a_to_b, "from the track on the bottom");
    assert_eq!(phys(v2.0, false), a_to_b, "from a via");
    assert_eq!(
        phys(t3.0, false),
        a_to_b,
        "from the track that ends in pad B"
    );
    assert_eq!(
        phys(t4.0, false),
        ids([t4.0]),
        "pad B ends the connection: the routing B – C is another one"
    );
    for pad in [pad_a, pad_b, pad_c] {
        assert!(!a_to_b.contains(&ObjectId(pad.0)), "pads are not selected");
        assert!(phys(pad.0, false).is_empty(), "a pad is no start");
        assert!(phys(pad.0, true).is_empty());
    }
    // one layer: up to the via (layer change) or the pad
    assert_eq!(phys(t1.0, true), ids([t1.0, t5.0]));
    assert_eq!(phys(t5.0, true), ids([t1.0, t5.0]));
    assert_eq!(phys(t2.0, true), ids([t2.0]));
    assert_eq!(
        phys(t3.0, true),
        ids([t3.0]),
        "via 2 on one side, pad B on the other"
    );
    assert!(
        phys(v1.0, true).is_empty(),
        "a via is on no single layer – not a start of the single-layer command"
    );
    // the right-click entry: the selection grows by the connection of each selected object, once
    let (got, msg) = bc.grow(PHYS, b, &ids([t2.0, t3.0]), &|_| true);
    let mut sorted = got.clone();
    sorted.sort();
    assert_eq!(sorted, a_to_b);
    assert_eq!(
        msg,
        "Select Physical Connection: 4 object(s) added to the selection"
    );
}

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-selphys-{tag}-{}-{:?}",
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
    let mut v = h
        .state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default();
    v.sort();
    v
}

fn start_from_menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label_contains("Select ⏵").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn said(h: &Harness<'static, TracetiumApp>, start: &str) -> bool {
    h.state().messages.iter().any(|m| m.starts_with(start))
}

/// The sample board: one free track (630, 600) – (1000, 600) mil on the top layer, from the pad of R1 to a free
/// via at its other end.
#[test]
fn menu_commands_select_the_routing_under_each_click_until_esc() {
    let mut h = harness("pcb", DOC);
    let (track, via) = {
        let b = h.state().project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap()
            .board();
        let free_t: Vec<_> = b
            .tracks()
            .iter()
            .filter(|t| t.component.is_none() && t.pour.is_none())
            .collect();
        let free_v: Vec<_> = b.vias().iter().filter(|v| v.component.is_none()).collect();
        assert_eq!(
            (free_t.len(), free_v.len()),
            (1, 1),
            "the sample board has one free track and one free via"
        );
        assert_eq!(
            free_t[0].end, free_v[0].position,
            "the track ends in the via"
        );
        (ObjectId(free_t[0].id.0), ObjectId(free_v[0].id.0))
    };
    let on_track = Point::mil(815.0, 600.0);
    let beside = Point::new(mil(40.0), mil(40.0));

    start_from_menu(&mut h, ITEM);
    assert_eq!(h.state().pick_cmd, Some(PHYS));
    assert!(
        said(&h, "Select Physical Connection: click a track, arc or via"),
        "the prompt is in Messages: {:?}",
        h.state().messages
    );
    // a click beside all routing: nothing selected, the reason in Messages, the command keeps waiting
    click(&mut h, beside);
    assert!(selection(&h).is_empty());
    assert_eq!(h.state().pick_cmd, Some(PHYS));
    assert!(said(
        &h,
        "Select Physical Connection: no track, arc or via under the click"
    ));
    click(&mut h, on_track);
    let mut both = vec![track, via];
    both.sort();
    assert_eq!(
        selection(&h),
        both,
        "the track and its via – not the pad of R1"
    );
    assert_eq!(h.state().pick_cmd, Some(PHYS), "waits for the next click");
    assert!(
        said(&h, "Select Physical Connection: 2 object(s) selected"),
        "{:?}",
        h.state().messages
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert_eq!(selection(&h), both, "Esc keeps the selection");

    // Single Layer: the via is the layer change – the track alone
    start_from_menu(&mut h, ITEM_1L);
    assert_eq!(h.state().pick_cmd, Some(PHYS_1L));
    assert!(said(
        &h,
        "Select Physical Connection Single Layer: click a track or arc"
    ));
    click(&mut h, on_track);
    assert_eq!(selection(&h), vec![track]);
    assert!(said(
        &h,
        "Select Physical Connection Single Layer: 1 object(s) selected"
    ));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert_eq!(selection(&h), vec![track]);

    // right-click on the selected track › Select Physical Connection: the via joins at once
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(on_track);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.get_by_label("Select Physical Connection").click();
    h.run();
    assert_eq!(selection(&h), both);
    assert_eq!(h.state().pick_cmd, None, "the menu entry acts at once");
}

#[test]
fn on_a_sheet_both_commands_are_listed_disabled_and_say_why() {
    let mut h = harness("sch", SCH);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label_contains("Select ⏵").click();
    h.run();
    for item in [ITEM, ITEM_1L] {
        assert!(
            egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(item)).is_disabled(),
            "{item}: disabled without a board in front"
        );
    }
    // the command itself refuses with the reason (palette / scripted callers)
    assert!(!h.state_mut().start_copper_select(PHYS_1L));
    assert_eq!(h.state().pick_cmd, None);
    assert!(said(
        &h,
        "Select Physical Connection Single Layer: open a board document first"
    ));
}
