//! Q-041 phase 4 (spec §4.6, P-schematic-0110): a Messages row takes the user to its finding – Design Rule Check rows
//! to the violation on the board (tab, layer, selection, zoom, dim), Validate rows to the objects on their sheet;
//! double-click / Enter / right-click › Cross Probe / F3 / Shift+F3; a click on empty space or Shift+C ends the dim.
//! Synthetic sample project; D-049: the checks run only from their commands.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_ui::messages::{self, Target};
use tr_ui::TracetiumApp;

fn harness(open: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-msgjump-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(open);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    h.run();
}

/// Lines that have a target, with the target.
fn targets(h: &Harness<'static, TracetiumApp>) -> Vec<(usize, Target)> {
    let app = h.state();
    (0..app.messages.len())
        .filter_map(|i| app.message_target(i).map(|t| (i, t.clone())))
        .collect()
}

fn view_of(h: &Harness<'static, TracetiumApp>, doc: &str) -> tr_render::View {
    *h.state().project.as_ref().unwrap().views.get(doc).unwrap()
}

/// The jump's contract on the view: the marker point is at the centre and the shown box fills about a third of the
/// canvas in its tighter direction.
fn assert_zoomed_on(h: &Harness<'static, TracetiumApp>, doc: &str) {
    let f = messages::focus(&h.ctx).expect("jump focus");
    assert_eq!(f.doc, doc);
    let v = view_of(h, doc);
    let c = f.bbox.center();
    let s = v.to_screen(c);
    let mid = v.screen.center();
    assert!(
        (s.x - mid.x).abs() < 2.0 && (s.y - mid.y).abs() < 2.0,
        "finding at {s:?}, canvas centre {mid:?}"
    );
    let fx = v.len(f.bbox.width()) / v.screen.width();
    let fy = v.len(f.bbox.height()) / v.screen.height();
    let fill = fx.max(fy);
    assert!(
        (0.28..=0.36).contains(&fill),
        "the finding fills {fill:.3} of the view (want 1/3)"
    );
}

fn double_click_at(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    // let > 0.6 s pass so earlier clicks do not turn this into a triple click
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
    h.run();
}

fn row_pos(h: &Harness<'static, TracetiumApp>, line: &str) -> egui::Pos2 {
    h.get_by_label(line).rect().center()
}

fn board_selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get("Demo.PcbDoc")
        .cloned()
        .unwrap_or_default()
}

fn sheet_selection(h: &Harness<'static, TracetiumApp>, doc: &str) -> Vec<tr_model::sch::SchId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .selection
        .get(doc)
        .cloned()
        .unwrap_or_default()
}

/// Design Rule Check on the sample board lists three un-routed nets. A double-click on a row brings the board tab to
/// the front, selects the components whose pads the row names, centres the view on the violation with the violation
/// filling a third of it and dims the rest; F3 / Shift+F3 walk the rows; a click on empty board space or Shift+C ends
/// the dim; a row without a location does nothing on a double-click.
#[test]
fn drc_rows_jump_to_the_violation() {
    let mut h = harness("Demo.PcbDoc");
    menu(&mut h, "Tools", "Design Rule Check…");
    // the Design Rule Checker window opens; Run starts the check on its worker thread
    h.get_by_label("Run Design Rule Check").click();
    h.step();
    h.state_mut().drc_wait();
    h.run();
    // the "DRC finished" toast sits over the lower Messages rows for a few seconds: close it
    h.state_mut().toast = None;
    h.run();
    let m = h.state().messages.clone();
    let t = targets(&h);
    assert_eq!(t.len(), 3, "{m:#?}");
    assert!(t.iter().all(|(i, _)| m[*i].starts_with("[Un-Routed Net] ")));
    assert!(h.state().message_target(0).is_none(), "the summary line");
    assert!(h.state().message_target(1).is_none(), "the [Info] line");
    assert!(messages::focus(&h.ctx).is_none(), "nothing jumps by itself");
    // another document in front: the jump must bring the board back
    h.state_mut().open_document("Top.SchDoc");
    h.run();
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
    let (line, target) = t[1].clone();
    let Target::Board { at, objects, .. } = &target else {
        panic!("{target:?}")
    };
    assert!(!objects.is_empty());
    let pos = row_pos(&h, &m[line]);
    double_click_at(&mut h, pos);
    assert_eq!(h.state().active_doc.as_deref(), Some("Demo.PcbDoc"));
    let f = messages::focus(&h.ctx).expect("focus after the jump");
    assert_eq!((f.line, f.at), (line, *at));
    assert_eq!(messages::state(&h.ctx).selected, Some(line));
    assert_zoomed_on(&h, "Demo.PcbDoc");
    // the row's pads belong to components: the components are selected (what a click on them selects)
    let sel = board_selection(&h);
    assert!(!sel.is_empty());
    {
        let p = h.state().project.as_ref().unwrap();
        let b = p
            .boards
            .get("Demo.PcbDoc")
            .unwrap()
            .as_ref()
            .unwrap()
            .board();
        for id in &sel {
            assert!(
                matches!(
                    b.kind_of(*id),
                    Some(tr_model::ObjKind::Component)
                        | Some(tr_model::ObjKind::Via)
                        | Some(tr_model::ObjKind::Track)
                        | Some(tr_model::ObjKind::Arc)
                        | Some(tr_model::ObjKind::Pad)
                ),
                "{id:?}"
            );
            if b.kind_of(*id) == Some(tr_model::ObjKind::Pad) {
                let pad = b.pad(tr_model::PadId(id.0)).unwrap();
                assert!(
                    pad.component.is_none(),
                    "a component pad selects its component"
                );
            }
        }
    }
    // F3 = next row with a location, Shift+F3 = previous, both wrap around
    h.key_press(egui::Key::F3);
    h.run();
    h.run();
    assert_eq!(messages::focus(&h.ctx).unwrap().line, t[2].0);
    assert_eq!(h.state().last_shortcut.as_deref(), Some("F3"));
    assert_zoomed_on(&h, "Demo.PcbDoc");
    h.key_press(egui::Key::F3);
    h.run();
    h.run();
    assert_eq!(messages::focus(&h.ctx).unwrap().line, t[0].0, "wraps");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F3);
    h.run();
    h.run();
    assert_eq!(messages::focus(&h.ctx).unwrap().line, t[2].0, "wraps back");
    assert_eq!(messages::state(&h.ctx).selected, Some(t[2].0));
    assert_zoomed_on(&h, "Demo.PcbDoc");
    // Shift+C ends the dim; the selection stays
    let sel = board_selection(&h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::C);
    h.run();
    h.run();
    assert!(messages::focus(&h.ctx).is_none(), "Shift+C clears the dim");
    assert_eq!(board_selection(&h), sel);
    // a row without a location: double-click only selects the row
    let pos = row_pos(&h, &m[1]);
    double_click_at(&mut h, pos);
    assert!(messages::focus(&h.ctx).is_none());
    assert_eq!(messages::state(&h.ctx).selected, Some(1));
    // right-click › Cross Probe jumps too
    h.get_by_label(m[t[0].0].as_str()).click_secondary();
    h.run();
    h.get_by_label("Cross Probe").click();
    h.run();
    h.run();
    assert_eq!(messages::focus(&h.ctx).unwrap().line, t[0].0);
    // a click on empty board space ends the dim (and, as always, the selection)
    {
        // zoom out so the canvas corner lies outside the board
        let p = h.state_mut().project.as_mut().unwrap();
        let bb = p
            .boards
            .get("Demo.PcbDoc")
            .unwrap()
            .as_ref()
            .unwrap()
            .board()
            .bbox();
        p.views
            .get_mut("Demo.PcbDoc")
            .unwrap()
            .fit(bb.inflate(tr_model::units::mm(30.0)), 0.0);
    }
    h.run();
    assert!(messages::focus(&h.ctx).is_some(), "zooming keeps the dim");
    let v = view_of(&h, "Demo.PcbDoc");
    let empty = v.screen.left_top() + egui::vec2(6.0, 6.0);
    h.hover_at(empty);
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: empty,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.run();
    assert!(board_selection(&h).is_empty());
    assert!(
        messages::focus(&h.ctx).is_none(),
        "empty click clears the dim"
    );
}

/// A violation with a layer makes that layer the current one when it is shown – and leaves the current layer alone
/// when it is hidden; objects that no longer exist are not selected; a whole-board box jumps to the marker point; a
/// rewritten Messages list forgets the old targets (a row never jumps to an unrelated place).
#[test]
fn board_jump_layer_stale_objects_and_stale_lines() {
    use tr_model::units::{mm, Point, Rect};
    let mut h = harness("Demo.PcbDoc");
    let (bbox, top, bottom, track) = {
        let p = h.state().project.as_ref().unwrap();
        let b = p
            .boards
            .get("Demo.PcbDoc")
            .unwrap()
            .as_ref()
            .unwrap()
            .board();
        let n = b.copper_count();
        (
            b.bbox(),
            tr_model::Layer::Copper(0),
            tr_model::Layer::Copper(n - 1),
            b.tracks().iter().next().map(|t| (t.id, t.bbox())),
        )
    };
    let (track, tbox) = track.expect("the sample board has a track");
    let at = tbox.center();
    let msg = |text: &str, layer, objects: Vec<tr_model::ObjectId>, bbox: Rect| {
        messages::Message::at(
            text,
            Target::Board {
                doc: "Demo.PcbDoc".into(),
                at,
                bbox,
                layer: Some(layer),
                objects,
            },
        )
    };
    h.state_mut().set_messages(vec![
        messages::Message::plain("Design Rule Check Demo.PcbDoc: test rows"),
        msg(
            "[Width] on the bottom layer at (1.000, 1.000) mm",
            bottom,
            vec![track.into()],
            tbox,
        ),
        msg(
            "[Width] on the top layer at (2.000, 2.000) mm",
            top,
            vec![tr_model::ObjectId(9_999_999)],
            tbox,
        ),
        msg(
            "[Clearance] whole board at (3.000, 3.000) mm",
            top,
            vec![],
            bbox,
        ),
    ]);
    h.run();
    let current = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().layers["Demo.PcbDoc"].current
    };
    assert!(h.state_mut().message_jump(1));
    h.run();
    h.run();
    assert_eq!(
        current(&h),
        Some(bottom),
        "the violation's layer is current"
    );
    assert_eq!(board_selection(&h), vec![track.into()]);
    assert_zoomed_on(&h, "Demo.PcbDoc");
    // hide the top layer: the jump leaves the current layer alone; the vanished object is not selected
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .get_mut("Demo.PcbDoc")
        .unwrap()
        .hidden
        .insert(top);
    assert!(h.state_mut().message_jump(2));
    h.run();
    h.run();
    assert_eq!(
        current(&h),
        Some(bottom),
        "a hidden layer does not become current"
    );
    assert!(board_selection(&h).is_empty());
    // whole-board box: the view goes to the marker point, not to the board (KB-0058)
    assert!(h.state_mut().message_jump(3));
    h.run();
    h.run();
    let f = messages::focus(&h.ctx).unwrap();
    assert!(f.bbox.width() <= mm(1.0) && f.bbox.contains(at), "{f:?}");
    assert_zoomed_on(&h, "Demo.PcbDoc");
    let _ = Point::ORIGIN;
    // another command rewrites the lines: the old targets are gone even where a line index is reused
    h.state_mut().messages = vec!["Saved x.PcbDoc".into(), "hello".into(), "again".into()];
    assert!(h.state().message_target(1).is_none());
    assert!(!h.state_mut().message_jump(1));
    assert!(h.state_mut().message_step(true).is_none());
}

/// Project › Validate rows carry their sheet objects: an off-grid part on the child sheet and an off-grid net label
/// on the top sheet give two rows; Enter on the focused row / F3 open the right sheet, select the object and zoom
/// onto it (P-schematic-0110).
#[test]
fn erc_rows_jump_to_the_objects_on_their_sheet() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let mut h = harness("Demo.PcbDoc");
    // make two findings: move R1 and the net label SIG 3 mil off the grid
    let (r1, label) = {
        let p = h.state_mut().project.as_mut().unwrap();
        p.load("Child.SchDoc").unwrap();
        p.load("Top.SchDoc").unwrap();
        let ed = p.sheets.get_mut("Child.SchDoc").unwrap().as_mut().unwrap();
        let r1 = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        ed.move_by(&[r1], Point::new(mil(3.0), 0), "Move");
        let ed = p.sheets.get_mut("Top.SchDoc").unwrap().as_mut().unwrap();
        let label = ed.sheet.of_kind(SchKind::NetLabel).next().unwrap().id;
        ed.move_by(&[label], Point::new(0, mil(3.0)), "Move");
        (r1, label)
    };
    menu(&mut h, "Project", "Validate PCB Project");
    let m = h.state().messages.clone();
    let t = targets(&h);
    let find = |doc: &str| {
        t.iter()
            .find(|(i, t)| t.doc() == doc && m[*i].contains("Off-grid object"))
            .unwrap_or_else(|| panic!("no off-grid row for {doc}: {m:#?}"))
            .clone()
    };
    let (child_line, child_t) = find("Child.SchDoc");
    let (top_line, top_t) = find("Top.SchDoc");
    assert!(matches!(&child_t, Target::Sheet { objects, .. } if objects == &vec![r1]));
    assert!(matches!(&top_t, Target::Sheet { objects, .. } if objects == &vec![label]));
    // click the row, then Enter with the pointer still over the panel jumps
    let pos = row_pos(&h, &m[child_line]);
    h.hover_at(pos);
    h.run();
    h.get_by_label(m[child_line].as_str()).click();
    h.run();
    assert!(
        messages::focus(&h.ctx).is_none(),
        "a single click only selects the row"
    );
    assert_eq!(messages::state(&h.ctx).selected, Some(child_line));
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    assert_eq!(sheet_selection(&h, "Child.SchDoc"), vec![r1]);
    assert_eq!(messages::focus(&h.ctx).unwrap().line, child_line);
    assert_zoomed_on(&h, "Child.SchDoc");
    // the part is inside the shown box
    {
        let f = messages::focus(&h.ctx).unwrap();
        let p = h.state().project.as_ref().unwrap();
        let sh = &p
            .sheets
            .get("Child.SchDoc")
            .unwrap()
            .as_ref()
            .unwrap()
            .sheet;
        assert!(f.bbox.contains(sh.get(r1).unwrap().location));
    }
    // double-click the other row: the top sheet comes to the front
    let pos = row_pos(&h, &m[top_line]);
    double_click_at(&mut h, pos);
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
    assert_eq!(sheet_selection(&h, "Top.SchDoc"), vec![label]);
    assert_zoomed_on(&h, "Top.SchDoc");
    // the object was deleted since the check: the jump still opens the sheet at the stored box, selects nothing
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut("Child.SchDoc").unwrap().as_mut().unwrap();
        ed.delete(&[r1], "Delete");
    }
    assert!(h.state_mut().message_jump(child_line));
    h.run();
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    assert!(sheet_selection(&h, "Child.SchDoc").is_empty());
    assert_zoomed_on(&h, "Child.SchDoc");
    let _ = By::new();
}
