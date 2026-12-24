//! QUEUE Q-113 (P-pcb-0415 / P-pcb-0418) on the sample board Dimensions.PcbDoc (pads A1 (300,600) / A2 (800,600) mil,
//! a track (300,300)–(800,300) mil; dimension 0 = A1–A2 with its line at y = 750 mil, dimension 1 = the track's ends
//! with its line at y = 200 mil, both associative):
//! - the one selected linear dimension shows handles; a reference handle dropped on free space detaches that end, on
//!   a pad attaches it there (the dimension then follows that pad); the line handle moves the line; one undo step
//!   "Edit Dimension" each; Esc during the drag changes nothing;
//! - Delete of a referenced pad / track asks: No keeps the dimension with that reference detached, Yes deletes the
//!   dimension too, Cancel nothing (Yes / No one undo step with the delete);
//! - Tools › Convert › Explode Dimension to Free Primitives: the selected dimension becomes free tracks + a string
//!   (one undo step); with none selected the next click on a dimension explodes it; saved and read back.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Dimensions.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn scr(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(p(x, y))
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let pos = scr(h, x, y);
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

/// Press at `from`, move in steps to `to`; `esc` = Esc before the release; release.
fn drag(h: &mut Harness<'static, TracetiumApp>, from: (f64, f64), to: (f64, f64), esc: bool) {
    let (a, b) = (scr(h, from.0, from.1), scr(h, to.0, to.1));
    h.hover_at(a);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        h.run();
    }
    if esc {
        h.key_press(egui::Key::Escape);
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
}

fn value(b: &tr_model::Board, k: usize) -> String {
    b.dimensions()[k].text.as_ref().unwrap().text.clone()
}

fn rec_key(b: &tr_model::Board, k: usize, key: &str) -> Option<String> {
    tr_io_refeda::pcbdoc::dimension_record_now(b, k)?
        .into_iter()
        .find(|(a, _)| a == key)
        .map(|(_, v)| v)
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dimension-handles-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("Dimensions").join("Dimensions.PrjPcb"))
        .unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn last_message(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

#[test]
fn handles_detach_reattach_and_move_the_line() {
    let (mut h, _dir) = harness("handles");
    assert_eq!(value(&board(&h), 1), "12.70mm");
    // select dimension 1 by its line
    click(&mut h, 450.0, 200.0);
    let hd = tr_io_refeda::pcbdoc::linear_handles(&board(&h), 1).unwrap();
    assert_eq!(hd.attached, [true, true]);
    assert_eq!(hd.refs[1], p(800.0, 300.0));
    // reference 2 dragged off the track onto free space: detached, the value follows, one step
    let d0 = depth(&mut h);
    drag(&mut h, (800.0, 300.0), (900.0, 450.0), false);
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert!(
        last_message(&h).starts_with("Edit Dimension: reference 2 detached"),
        "{:?}",
        h.state().messages
    );
    let b = board(&h);
    let hd = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap();
    assert_eq!(hd.attached, [true, false]);
    assert!(
        b.dimension_is_associative(1),
        "reference 1 still on the track"
    );
    assert_ne!(value(&b, 1), "12.70mm");
    assert_eq!(
        rec_key(&b, 1, "REFERENCE1OBJECTSTRING").as_deref(),
        Some("NoObject")
    );
    // dropped on pad A2: attached there
    let free = hd.refs[1];
    let (fx, fy) = (
        free.x as f64 / mil(1.0) as f64,
        free.y as f64 / mil(1.0) as f64,
    );
    drag(&mut h, (fx, fy), (803.0, 597.0), false);
    assert!(
        last_message(&h).starts_with("Edit Dimension: reference 2 attached to pad A2"),
        "{:?}",
        h.state().messages
    );
    let b = board(&h);
    let hd = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap();
    assert_eq!(hd.attached, [true, true]);
    assert_eq!(hd.refs[1], p(800.0, 600.0), "on the pad's centre");
    assert_eq!(
        rec_key(&b, 1, "REFERENCE1OBJECTSTRING").as_deref(),
        Some("Pad")
    );
    assert_eq!(value(&b, 1), "12.70mm");
    // Esc during a drag: nothing changes
    let d1 = depth(&mut h);
    drag(&mut h, (800.0, 600.0), (950.0, 650.0), true);
    assert_eq!(depth(&mut h), d1, "Esc: nothing stored");
    // the line handle: the line goes to y = 100 mil (on the grid), one step
    let line = tr_io_refeda::pcbdoc::linear_handles(&board(&h), 1)
        .unwrap()
        .line;
    let (lx, ly) = (
        line.x as f64 / mil(1.0) as f64,
        line.y as f64 / mil(1.0) as f64,
    );
    drag(&mut h, (lx, ly), (lx, 100.0), false);
    assert_eq!(depth(&mut h), d1 + 1);
    assert_eq!(last_message(&h), "Edit Dimension: line moved");
    let l2 = tr_io_refeda::pcbdoc::linear_handles(&board(&h), 1)
        .unwrap()
        .line;
    assert!((l2.y - mil(100.0)).abs() <= mil(5.0), "{l2:?}");
    // now attached to A2: moving the pad 1 grid step right makes the dimension follow
    click(&mut h, 800.0, 600.0);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowRight);
    h.run();
    h.run();
    let b = board(&h);
    let a2 = b.pads().iter().find(|q| q.name == "A2").unwrap().position;
    assert!(a2.x > mil(800.0));
    assert_eq!(
        tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap().refs[1],
        a2,
        "the reattached end follows the pad"
    );
}

#[test]
fn delete_of_a_referenced_object_asks_first() {
    let (mut h, _dir) = harness("delete");
    let n0 = board(&h).dimensions().len();
    // pad A1, Delete: the question; No keeps dimension 0 with its first reference detached (one step)
    click(&mut h, 300.0, 600.0);
    let d0 = depth(&mut h);
    h.key_press(egui::Key::Delete);
    h.run();
    h.run();
    h.get_by_label_contains("1 dimension(s) reference the object(s) being deleted");
    h.get_by_label("No").click();
    h.run();
    h.run();
    let b = board(&h);
    assert!(
        b.pads().iter().all(|q| q.name != "A1"),
        "the pad is deleted"
    );
    assert_eq!(b.dimensions().len(), n0, "the dimension stays");
    assert_eq!(
        rec_key(&b, 0, "REFERENCE0OBJECTSTRING").as_deref(),
        Some("NoObject")
    );
    assert_eq!(
        rec_key(&b, 0, "REFERENCE1OBJECTSTRING").as_deref(),
        Some("Pad")
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert!(last_message(&h).contains("kept with their references detached"));
    // Undo brings the pad and the attached reference back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let b = board(&h);
    assert!(b.pads().iter().any(|q| q.name == "A1"));
    assert_eq!(
        rec_key(&b, 0, "REFERENCE0OBJECTSTRING").as_deref(),
        Some("Pad")
    );
    // pad A2, Delete, Cancel: nothing
    click(&mut h, 800.0, 600.0);
    let d1 = depth(&mut h);
    h.key_press(egui::Key::Delete);
    h.run();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(depth(&mut h), d1);
    assert!(board(&h).pads().iter().any(|q| q.name == "A2"));
    // the track, Delete, Yes: the track and dimension 1 go (one step)
    click(&mut h, 550.0, 300.0);
    h.key_press(egui::Key::Delete);
    h.run();
    h.run();
    h.get_by_label("Yes").click();
    h.run();
    h.run();
    let b = board(&h);
    assert!(b.tracks().is_empty(), "the track is deleted");
    assert_eq!(b.dimensions().len(), n0 - 1, "with its dimension");
    assert_eq!(depth(&mut h), d1 + 1);
}

#[test]
fn explode_dimension_to_free_primitives() {
    let (mut h, dir) = harness("explode");
    let b0 = board(&h);
    let (nt0, nx0, nd0) = (b0.tracks().len(), b0.texts().len(), b0.dimensions().len());
    let lines0 = b0.dimensions()[0].lines.len();
    // the selected dimension 0 by the menu: tracks + a string, one step
    click(&mut h, 450.0, 750.0);
    let d0 = depth(&mut h);
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Convert ⏵").click();
    h.run();
    h.get_by_label("Explode Dimension to Free Primitives")
        .click();
    h.run();
    h.run();
    let b = board(&h);
    assert_eq!(b.dimensions().len(), nd0 - 1);
    assert_eq!(b.tracks().len(), nt0 + lines0);
    assert_eq!(b.texts().len(), nx0 + 1);
    // Q-131: the string keeps the dimension's own font (the sample dimensions use TrueType Consolas)
    let dfont = b0.dimensions()[0].text.as_ref().unwrap().font.clone();
    assert!(matches!(dfont, tr_model::Font::TrueType { ref name, .. } if name == "Consolas"));
    assert!(b
        .texts()
        .iter()
        .any(|t| t.text == "12.70mm" && t.font == dfont));
    assert_eq!(depth(&mut h), d0 + 1);
    assert!(last_message(&h).starts_with("Explode Dimension: 1 dimension(s) →"));
    // nothing selected: the pick tool, a click on the other dimension explodes it, Esc leaves
    click(&mut h, 2000.0, 2000.0);
    h.state_mut().explode_dimensions_cmd(DOC);
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Explode Dimension")
    );
    click(&mut h, 450.0, 200.0);
    assert_eq!(board(&h).dimensions().len(), nd0 - 2);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    // saved and read back: the free tracks and strings are in the file
    let b = board(&h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("Dimensions").join(DOC)).unwrap();
    assert_eq!(back.dimensions().len(), nd0 - 2, "{:?}", h.state().messages);
    assert_eq!(back.tracks().len(), b.tracks().len());
    assert_eq!(back.texts().len(), b.texts().len());
    // Q-131: the exploded strings are written in that font too
    let n_tt = |bb: &tr_model::Board| {
        bb.texts()
            .iter()
            .filter(|t| t.text == "12.70mm" && t.font == dfont)
            .count()
    };
    assert_eq!(n_tt(&back), n_tt(&b));
    assert!(n_tt(&back) >= 2);
}

/// QUEUE Q-131: the text-only handle (Text Position Manual, the text then moves with the line), a free dimension
/// turned by its reference handles, the delete question also for Edit › Delete, Edit › Cut and Ctrl+X.
#[test]
fn q131_text_handle_turning_and_cut_delete_questions() {
    let (mut h, dir) = harness("q131");
    // dimension 1 (the track's ends, line at y = 200 mil) selected by its line
    click(&mut h, 450.0, 200.0);
    let hd = tr_io_refeda::pcbdoc::linear_handles(&board(&h), 1).unwrap();
    let t0 = hd.text.expect("a text handle");
    let pos0 = board(&h).dimensions()[1].text.as_ref().unwrap().position;
    // the text handle dragged 150 mil right, 50 mil up: Manual, the text moved by that, one step
    let d0 = depth(&mut h);
    let mm = |c: i64| c as f64 / mil(1.0) as f64;
    drag(
        &mut h,
        (mm(t0.x), mm(t0.y)),
        (mm(t0.x) + 150.0, mm(t0.y) + 50.0),
        false,
    );
    assert_eq!(depth(&mut h), d0 + 1, "{:?}", h.state().messages);
    assert_eq!(
        last_message(&h),
        "Edit Dimension: text moved (Text Position Manual)"
    );
    let b = board(&h);
    assert_eq!(rec_key(&b, 1, "TEXTPOSITION").as_deref(), Some("Manual"));
    let pos1 = b.dimensions()[1].text.as_ref().unwrap().position;
    let moved = (pos1.x - pos0.x, pos1.y - pos0.y);
    assert!(
        (moved.0 - mil(150.0)).abs() <= mil(10.0) && (moved.1 - mil(50.0)).abs() <= mil(10.0),
        "{moved:?}"
    );
    assert_eq!(value(&b, 1), "12.70mm", "the value stays");
    // the line handle then: the Manual text moves along with the line (same offset)
    let line = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap().line;
    drag(&mut h, (mm(line.x), mm(line.y)), (mm(line.x), 100.0), false);
    let b = board(&h);
    let pos2 = b.dimensions()[1].text.as_ref().unwrap().position;
    let l2 = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap().line;
    assert!(
        ((pos2.y - pos1.y) - (l2.y - line.y)).abs() <= mil(1.0),
        "{pos1:?} {pos2:?} {line:?} {l2:?}"
    );
    assert_eq!(pos2.x, pos1.x);
    assert_eq!(rec_key(&b, 1, "TEXTPOSITION").as_deref(), Some("Manual"));
    // free dimension: reference 2 off the track (reference 1 still attached – the direction stays)
    drag(&mut h, (800.0, 300.0), (800.0, 400.0), false);
    let b = board(&h);
    let a1 = rec_key(&b, 1, "ANGLE").unwrap();
    assert!(a1.trim().starts_with('0') || a1.contains("0.0000"), "{a1}");
    let hd = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap();
    assert_eq!(hd.attached, [true, false]);
    // reference 1 off as well, to (300, 100) mil: now free, the dimension turns to point at the dragged end
    drag(&mut h, (300.0, 300.0), (300.0, 100.0), false);
    assert!(
        last_message(&h).contains("the free dimension turned to"),
        "{:?}",
        h.state().messages
    );
    let b = board(&h);
    let hd = tr_io_refeda::pcbdoc::linear_handles(&b, 1).unwrap();
    assert_eq!(hd.attached, [false, false]);
    assert!(!b.dimension_is_associative(1));
    let (r0, r1) = (hd.refs[0], hd.refs[1]);
    let want = ((r0.y - r1.y) as f64)
        .atan2((r0.x - r1.x) as f64)
        .to_degrees();
    let diff = (hd.angle - want).rem_euclid(180.0);
    assert!(diff.min(180.0 - diff) < 0.01, "{} vs {want}", hd.angle);
    // the value is the full distance between the two points now
    let dist = ((r0.x - r1.x) as f64).hypot((r0.y - r1.y) as f64) / tr_model::units::mm(1.0) as f64;
    assert_eq!(value(&b, 1), format!("{dist:.2}mm"));
    // Edit › Delete of pad A1 (dimension 0 references it): the question; Cancel = nothing
    click(&mut h, 300.0, 600.0);
    let d1 = depth(&mut h);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Delete  Del").click();
    h.run();
    h.run();
    h.get_by_label_contains("1 dimension(s) reference the object(s) being deleted");
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(depth(&mut h), d1);
    assert!(board(&h).pads().iter().any(|q| q.name == "A1"));
    // Edit › Cut: the question; No = the pad is cut (on the clipboard), the dimension kept detached, one step
    click(&mut h, 300.0, 600.0);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Cut  Ctrl+X").click();
    h.run();
    h.run();
    h.get_by_label_contains("1 dimension(s) reference the object(s) being deleted");
    h.get_by_label("No").click();
    h.run();
    h.run();
    let b = board(&h);
    assert!(b.pads().iter().all(|q| q.name != "A1"), "the pad is cut");
    assert_eq!(
        rec_key(&b, 0, "REFERENCE0OBJECTSTRING").as_deref(),
        Some("NoObject")
    );
    assert_eq!(depth(&mut h), d1 + 1, "one undo step");
    assert!(
        last_message(&h).starts_with("Cut: 1 object(s)"),
        "{:?}",
        h.state().messages
    );
    assert!(
        !h.state().board_clipboard.is_empty(),
        "the pad is on the clipboard"
    );
    // Ctrl+X on pad A2 (dimension 0's other end): asks too; Yes = pad and dimension go
    let nd = board(&h).dimensions().len();
    click(&mut h, 800.0, 600.0);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::X);
    h.run();
    h.run();
    h.get_by_label_contains("1 dimension(s) reference the object(s) being deleted");
    h.get_by_label("Yes").click();
    h.run();
    h.run();
    let b = board(&h);
    assert!(b.pads().iter().all(|q| q.name != "A2"));
    assert_eq!(b.dimensions().len(), nd - 1);
    // saved and read back: the Manual text and the turned free dimension
    let b = board(&h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("Dimensions").join(DOC)).unwrap();
    assert_eq!(
        back.dimensions().len(),
        b.dimensions().len(),
        "{:?}",
        h.state().messages
    );
    let k = back.dimensions().len() - 1;
    assert_eq!(
        back.dimensions()[k].text.as_ref().map(|t| t.text.clone()),
        b.dimensions()[k].text.as_ref().map(|t| t.text.clone())
    );
    assert_eq!(
        back.dimensions()[k].text.as_ref().map(|t| t.position),
        b.dimensions()[k].text.as_ref().map(|t| t.position)
    );
}

/// QUEUE Q-479: Cut With Reference takes the point first and asks about the dimensions then; the cut copy keeps the
/// point. Cancel leaves the board and the clipboard alone.
#[test]
fn cut_with_reference_asks_after_the_click_and_keeps_the_point() {
    let (mut h, _dir) = harness("q479");
    let d0 = depth(&mut h);
    for answer in ["Cancel", "No"] {
        click(&mut h, 300.0, 600.0);
        h.get_by_label("Edit").click();
        h.run();
        h.get_by_label("Cut With Reference").click();
        h.run();
        assert!(h.state().dim_delete_ask.is_none(), "the click comes first");
        click(&mut h, 500.0, 500.0);
        h.run();
        h.get_by_label_contains("1 dimension(s) reference the object(s) being deleted");
        assert!(board(&h).pads().iter().any(|q| q.name == "A1"));
        h.get_by_label(answer).click();
        h.run();
        h.run();
        let cut = answer == "No";
        assert_eq!(board(&h).pads().iter().all(|q| q.name != "A1"), cut);
        assert_eq!(h.state().board_clipboard.is_empty(), !cut);
    }
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    let clip = &h.state().board_clipboard;
    let off = clip.anchor.unwrap() - p(500.0, 500.0);
    assert!(clip.picked && off.x.abs() <= mil(4.0) && off.y.abs() <= mil(4.0));
}
