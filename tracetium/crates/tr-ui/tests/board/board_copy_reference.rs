//! QUEUE Q-479: Copy With Reference / Cut With Reference on a board – from Edit and from the right-click menu, a click
//! on the snap grid is the reference point, Esc cancels, Cut removes only after the click. A paste puts the point
//! exactly on the snapped cursor; Space and L turn the floating copy as one group about it and the click places what
//! is shown; Paste Special uses the point too. Synthetic sample (R1 and one free track on Demo.PcbDoc).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::grid::{snap_point, BoardGrid};
use tr_model::units::{mil, mm, Point};
use tr_model::{Component, Layer, ObjectId, Side, Track};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type H = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (H, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-copyref-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(h: &H) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board().clone()
}

fn ed(h: &mut H) -> &mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap()
}

fn free_tracks(b: &tr_model::Board) -> Vec<Track> {
    let free = |t: &&Track| t.component.is_none();
    b.tracks().iter().filter(free).cloned().collect()
}

fn part(b: &tr_model::Board, skip: Option<tr_model::ComponentId>) -> Component {
    let mut own = b.components().iter().filter(|c| c.footprint == r1_name(b));
    own.find(|c| Some(c.id) != skip).unwrap().clone()
}

fn r1_name(b: &tr_model::Board) -> String {
    let r1 = b.components().iter().find(|c| c.designator == "R1");
    r1.unwrap().footprint.clone()
}

fn select(h: &mut H, ids: Vec<ObjectId>) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids);
    h.run();
}

fn selection(h: &H) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(DOC).cloned().unwrap_or_default()
}

fn set_grid(h: &mut H, step: i64) {
    ed(h).edit_with("Grid", |b| {
        b.set_grids(vec![BoardGrid::global(step)]);
    });
    h.run();
}

/// Where the snapped cursor is for a pointer at `p` (screen positions are rounded to f32).
fn snapped(h: &H, p: Point) -> Point {
    let v = h.state().project.as_ref().unwrap().views[DOC];
    snap_point(
        &board(h).grids_or_default(),
        v.to_world(v.to_screen(p)),
        false,
    )
}

fn hover(h: &mut H, p: Point) {
    let at = h.state().project.as_ref().unwrap().views[DOC].to_screen(p);
    h.hover_at(at);
    h.run();
}

fn click(h: &mut H, p: Point, button: egui::PointerButton) {
    hover(h, p);
    h.run_steps(150);
    let pos = h.state().project.as_ref().unwrap().views[DOC].to_screen(p);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn left(h: &mut H, p: Point) {
    click(h, p, egui::PointerButton::Primary);
}

fn edit(h: &mut H, item: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn paste_key(h: &mut H) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
}

fn save(h: &mut H) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {}",
        last(h)
    );
}

fn last(h: &H) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

/// `p` turned by 90° counter-clockwise about `from`, then moved so that `from` lands on `to`.
fn quarter(p: Point, from: Point, to: Point) -> Point {
    Point::new(to.x - (p.y - from.y), to.y + (p.x - from.x))
}

/// The grid changes between copy and paste: whole grid steps would miss the cursor, the picked point does not.
#[test]
fn copy_with_reference_puts_the_point_exactly_on_the_cursor() {
    let (mut h, _dir) = harness("exact");
    let t0 = free_tracks(&board(&h))[0].clone();
    set_grid(&mut h, mil(7.0));
    let d0 = ed(&mut h).undo_depth();
    select(&mut h, vec![t0.id.into()]);
    edit(&mut h, "Copy With Reference");
    assert_eq!(
        last(&h),
        "Copy With Reference: click the reference point – Esc cancels"
    );
    assert!(h.state().board_clipboard.is_empty(), "waits for the click");
    assert!(h
        .query_by_label("Copy With Reference · click the reference point · Esc cancel")
        .is_some());
    let at = t0.start + Point::mil(100.0, 140.0);
    let picked = snapped(&h, at);
    left(&mut h, at);
    assert_eq!(h.state().board_clipboard.anchor, Some(picked));
    assert_eq!(selection(&h), vec![t0.id.into()], "the selection stays");
    assert_eq!(ed(&mut h).undo_depth(), d0, "a copy is no undo step");
    set_grid(&mut h, mm(1.0));
    let d1 = ed(&mut h).undo_depth();
    let to = t0.start + Point::mil(300.0, 420.0);
    let cursor = snapped(&h, to);
    hover(&mut h, to);
    paste_key(&mut h);
    assert!(ed(&mut h).dragging(), "the copy floats");
    left(&mut h, to);
    let new = free_tracks(&board(&h)).pop().unwrap();
    assert_ne!(new.id, t0.id);
    assert_eq!(new.start - t0.start, cursor - picked, "exactly");
    assert_eq!(new.end - t0.end, cursor - picked);
    assert_eq!(ed(&mut h).undo_depth(), d1 + 1, "one undo step");
    // the plain Copy still moves by whole steps of the grid
    select(&mut h, vec![t0.id.into()]);
    edit(&mut h, "Copy  Ctrl+C");
    left(&mut h, at);
    assert!(!h.state().board_clipboard.picked);
    hover(&mut h, to);
    paste_key(&mut h);
    left(&mut h, to);
    let plain = free_tracks(&board(&h)).pop().unwrap();
    let d = plain.start - t0.start;
    let off = |v: i64| (v - (v as f64 / mm(1.0) as f64).round() as i64 * mm(1.0)).abs();
    assert!(off(d.x) <= 127 && off(d.y) <= 127, "whole steps: {d:?}");
}

#[test]
fn cut_with_reference_from_the_right_click_menu_removes_after_the_click() {
    let (mut h, _dir) = harness("cut");
    let t0 = free_tracks(&board(&h))[0].clone();
    let n0 = free_tracks(&board(&h)).len();
    let on = t0.start + Point::mil(185.0, 0.0);
    select(&mut h, vec![t0.id.into()]);
    for cancel in [true, false] {
        click(&mut h, on, egui::PointerButton::Secondary);
        h.get_by_label("Cut With Reference").click();
        h.run();
        assert_eq!(free_tracks(&board(&h)).len(), n0, "nothing removed yet");
        if cancel {
            hover(&mut h, on);
            h.key_press(egui::Key::Escape);
            h.run();
            assert_eq!(last(&h), "Cut With Reference cancelled – nothing copied");
            assert!(h.state().board_clipboard.is_empty());
            assert_eq!(free_tracks(&board(&h)).len(), n0);
            select(&mut h, vec![t0.id.into()]);
        }
    }
    let d0 = ed(&mut h).undo_depth();
    let picked = snapped(&h, t0.end);
    left(&mut h, t0.end);
    assert_eq!(free_tracks(&board(&h)).len(), n0 - 1, "cut by the click");
    assert_eq!(h.state().board_clipboard.anchor, Some(picked));
    assert_eq!(ed(&mut h).undo_depth(), d0 + 1);
    assert_eq!(ed(&mut h).undo_label(), Some("Cut"));
    ed(&mut h).undo();
    assert_eq!(free_tracks(&board(&h)).len(), n0);
}

#[test]
fn cut_and_copy_with_reference_are_off_without_a_selection() {
    let (mut h, _dir) = harness("off");
    let r1 = part(&board(&h), None);
    use egui_kittest::kittest::NodeT;
    for (sel, on) in [(vec![], false), (vec![r1.id.into()], true)] {
        select(&mut h, sel);
        h.get_by_label("Edit").click();
        h.run();
        let off = |l: &str| h.get_by_label(l).accesskit_node().is_disabled();
        assert_eq!(off("Cut With Reference"), !on);
        assert_eq!(off("Copy With Reference"), !on);
        h.key_press(egui::Key::Escape);
        h.run();
    }
}

/// A part can be cut with a reference point, as with the plain Cut: it goes with the click, comes back with the point
/// on the cursor, and the saved file holds the moved part with its pads and nets once.
#[test]
fn cut_with_reference_takes_a_part_and_the_paste_is_saved() {
    let (mut h, dir) = harness("cut_part");
    let b0 = board(&h);
    let r1 = part(&b0, None);
    let old = b0.component_parts(r1.id);
    let n0 = b0.components().iter().count();
    select(&mut h, vec![r1.id.into()]);
    edit(&mut h, "Cut With Reference");
    assert!(board(&h).component(r1.id).is_some(), "waits for the click");
    let picked = snapped(&h, r1.position);
    left(&mut h, r1.position);
    let gone = board(&h);
    assert!(gone.component(r1.id).is_none(), "cut by the click");
    assert_eq!(
        gone.pads()
            .iter()
            .filter(|p| p.component == Some(r1.id))
            .count(),
        0
    );
    let to = r1.position + Point::mil(300.0, 400.0);
    let cursor = snapped(&h, to);
    hover(&mut h, to);
    paste_key(&mut h);
    left(&mut h, to);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    for b in [board(&h), back] {
        assert_eq!(b.components().iter().count(), n0);
        let place = r1.position + (cursor - picked);
        let own = |c: &&Component| c.footprint == r1.footprint && c.position == place;
        let c = b.components().iter().find(own).unwrap();
        assert_eq!((c.rotation, c.side), (r1.rotation, r1.side));
        let pads = |b: &tr_model::Board, pads: &[tr_model::Pad], by: Point| -> Vec<_> {
            let one = |p: &tr_model::Pad| {
                let shape = format!("{:?} {:?}", p.stack, p.hole);
                (
                    p.name.clone(),
                    p.position + by,
                    shape,
                    b.net_name(p.net).map(str::to_string),
                )
            };
            pads.iter().map(one).collect()
        };
        assert!(!old.pads.is_empty());
        assert_eq!(
            pads(&b, &b.component_parts(c.id).pads, Point::ORIGIN),
            pads(&b0, &old.pads, cursor - picked)
        );
    }
}

/// R1 and the track turned by Space while they float: one rigid group about the point, kept by the click and the file.
#[test]
fn space_turns_the_floating_group_about_the_reference_point() {
    let (mut h, dir) = harness("turn");
    let b0 = board(&h);
    let (r1, t0) = (part(&b0, None), free_tracks(&b0)[0].clone());
    let d0 = ed(&mut h).undo_depth();
    select(&mut h, vec![r1.id.into(), t0.id.into()]);
    edit(&mut h, "Copy With Reference");
    let at = t0.start + Point::mil(50.0, 100.0);
    let picked = snapped(&h, at);
    left(&mut h, at);
    let to = t0.start + Point::mil(400.0, 500.0);
    let cursor = snapped(&h, to);
    hover(&mut h, to);
    paste_key(&mut h);
    h.key_press(egui::Key::Space);
    h.run();
    assert!(ed(&mut h).dragging(), "still floats");
    left(&mut h, to);
    let b = board(&h);
    let check = |b: &tr_model::Board| {
        let t = free_tracks(b);
        let want = (
            quarter(t0.start, picked, cursor),
            quarter(t0.end, picked, cursor),
        );
        assert!(t.iter().any(|t| (t.start, t.end) == want), "{want:?} {t:?}");
        let c = part(b, Some(r1.id));
        assert_eq!(c.position, quarter(r1.position, picked, cursor));
        assert_eq!(c.rotation, tr_model::units::norm_deg(r1.rotation + 90.0));
        let mut pads: Vec<Point> = b0
            .component_parts(r1.id)
            .pads
            .iter()
            .map(|p| p.position)
            .collect();
        for p in &mut pads {
            *p = quarter(*p, picked, cursor);
        }
        let now = b.component_parts(c.id).pads;
        assert_eq!(now.iter().map(|p| p.position).collect::<Vec<_>>(), pads);
        assert_eq!(
            now.iter().map(|p| b.net_name(p.net)).collect::<Vec<_>>(),
            b0.component_parts(r1.id)
                .pads
                .iter()
                .map(|p| b0.net_name(p.net))
                .collect::<Vec<_>>()
        );
    };
    check(&b);
    assert_eq!(
        ed(&mut h).undo_depth(),
        d0 + 1,
        "turn and paste are one step"
    );
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let c = back
        .components()
        .iter()
        .find(|c| c.id != r1.id && c.footprint == r1.footprint);
    assert_eq!(c.unwrap().position, quarter(r1.position, picked, cursor));
}

/// L on the floating copy: the other side, mirrored about the point. Shift+Space turns back what Space turned.
#[test]
fn l_flips_the_floating_group_to_the_bottom_side() {
    let (mut h, dir) = harness("flip");
    let b0 = board(&h);
    let (r1, t0) = (part(&b0, None), free_tracks(&b0)[0].clone());
    select(&mut h, vec![r1.id.into(), t0.id.into()]);
    edit(&mut h, "Copy With Reference");
    let at = t0.start + Point::mil(50.0, 100.0);
    let picked = snapped(&h, at);
    left(&mut h, at);
    let to = t0.start + Point::mil(400.0, 500.0);
    let cursor = snapped(&h, to);
    hover(&mut h, to);
    paste_key(&mut h);
    h.key_press(egui::Key::Space);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    h.key_press(egui::Key::X);
    h.run();
    assert!(last(&h).contains("X / Y do not mirror"), "{}", last(&h));
    h.key_press(egui::Key::L);
    h.run();
    left(&mut h, to);
    let mirror = |p: Point| Point::new(cursor.x - (p.x - picked.x), cursor.y + (p.y - picked.y));
    let bottom = Layer::Copper(b0.copper_count() - 1);
    assert_eq!(t0.layer, Layer::Copper(0));
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    for b in [board(&h), back] {
        let t = free_tracks(&b)
            .into_iter()
            .find(|t| t.layer == bottom)
            .unwrap();
        assert_eq!((t.start, t.end), (mirror(t0.start), mirror(t0.end)));
        let own = |c: &&Component| c.side == Side::Bottom && c.footprint == r1.footprint;
        let c = b.components().iter().find(own).unwrap();
        assert_eq!(c.position, mirror(r1.position));
        assert_eq!(c.rotation, tr_model::units::norm_deg(180.0 - r1.rotation));
    }
}

/// Review PR 189 r1-1: Alt+Insert (Paste on current layer, Top Layer current) and L – the free track goes to the
/// other side with the part instead of staying on the Top Layer.
#[test]
fn l_takes_a_paste_on_the_current_layer_to_the_other_side_whole() {
    let (mut h, dir) = harness("flip_layer");
    let b0 = board(&h);
    let (r1, t0) = (part(&b0, None), free_tracks(&b0)[0].clone());
    assert_eq!(t0.layer, Layer::Copper(0));
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(DOC.to_string())
        .or_default()
        .current = Some(Layer::Copper(0));
    h.run();
    select(&mut h, vec![r1.id.into(), t0.id.into()]);
    edit(&mut h, "Copy With Reference");
    left(&mut h, t0.start);
    let to = t0.start + Point::mil(400.0, 500.0);
    hover(&mut h, to);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Insert);
    h.run();
    h.key_press(egui::Key::L);
    h.run();
    left(&mut h, to);
    let bottom = Layer::Copper(b0.copper_count() - 1);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    for b in [board(&h), back] {
        let tracks = free_tracks(&b);
        assert_eq!(tracks.len(), 2, "{}", last(&h));
        assert_eq!(tracks.iter().filter(|t| t.layer == bottom).count(), 1);
        let own = |c: &&Component| c.side == Side::Bottom && c.footprint == r1.footprint;
        assert!(b.components().iter().any(|c| own(&c)));
    }
}

#[test]
fn paste_special_uses_the_new_point() {
    let (mut h, _dir) = harness("special");
    let t0 = free_tracks(&board(&h))[0].clone();
    select(&mut h, vec![t0.id.into()]);
    edit(&mut h, "Copy With Reference");
    let picked = snapped(&h, t0.end);
    left(&mut h, t0.end);
    edit(&mut h, "Paste Special…");
    h.get_by_label("Paste").click();
    h.run();
    let to = t0.start + Point::mil(200.0, 300.0);
    let cursor = snapped(&h, to);
    left(&mut h, to);
    let new = free_tracks(&board(&h)).pop().unwrap();
    assert_eq!(new.end - t0.end, cursor - picked);
}

/// Free pads turned and taken to the other side while they float are saved with the board.
#[test]
fn turned_and_flipped_pads_are_saved() {
    let (mut h, dir) = harness("pads");
    let free = |b: &tr_model::Board| -> Vec<tr_model::Pad> {
        let own = b.pads().iter().filter(|p| p.component.is_none());
        own.cloned().collect()
    };
    let b0 = board(&h);
    let old = free(&b0);
    assert!(!old.is_empty());
    select(&mut h, old.iter().map(|p| p.id.into()).collect());
    edit(&mut h, "Copy With Reference");
    let at = old[0].position;
    left(&mut h, at);
    let turns: [&[egui::Key]; 3] = [
        &[egui::Key::Space],
        &[egui::Key::L],
        &[egui::Key::Space, egui::Key::L],
    ];
    for (k, keys) in turns.into_iter().enumerate() {
        let to = at + Point::mil(200.0 * (k + 1) as f64, 200.0);
        hover(&mut h, to);
        paste_key(&mut h);
        for key in keys {
            h.key_press(*key);
            h.run();
        }
        left(&mut h, to);
        save(&mut h);
        let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
        let place = |b: &tr_model::Board| -> Vec<_> {
            let mut v: Vec<_> = free(b)
                .into_iter()
                .map(|p| {
                    (
                        p.position,
                        format!("{} {:?} {:?}", p.rotation, p.stack, p.hole),
                    )
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(
            free(&back).len(),
            old.len() * (k + 2),
            "{keys:?} {:?}",
            h.state().messages
        );
        assert_eq!(place(&back), place(&board(&h)), "{keys:?}");
    }
}
