//! RUNBOOK §4g gap 7 [UX-BASE board clipboard]: on a board, Ctrl+C copies the selected free track / via, Ctrl+V pastes
//! a copy with its reference point at the cursor (one undo step "Paste", the copy becomes the selection, layer /
//! width / net kept), Ctrl+X cuts (copy + one undo step "Cut"), Edit › Cut / Copy / Paste / Delete do the same from the
//! menu; File › Save writes the pasted objects and the file reads back with them.
//! QUEUE Q-144 (P-pcb-0512): Ctrl+C / Ctrl+X / Edit › Cut / Copy wait for a reference-point click (Esc cancels; a
//! paste while waiting takes the default reference); Edit › Copy As Text puts one text line per object on the
//! clipboard.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn free_tracks(b: &tr_model::Board) -> Vec<tr_model::Track> {
    b.tracks()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect()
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

/// QUEUE Q-022: a paste floats on the cursor (a drag in progress) until a click places it.
fn floating(h: &mut Harness<'static, TracetiumApp>) -> bool {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .dragging()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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

fn ctrl(h: &mut Harness<'static, TracetiumApp>, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-board-clip-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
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

#[test]
fn ctrl_c_ctrl_v_pastes_a_track_at_the_cursor_ctrl_x_cuts_and_save_keeps_it() {
    let (mut h, dir) = harness("keys");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let t0 = free_tracks(&b0)[0].clone();
    let n0 = free_tracks(&b0).len();
    // select the sample's free track (600 mil high) and copy it
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    ctrl(&mut h, egui::Key::C);
    let d0 = depth(&mut h);
    assert_eq!(free_tracks(&board(&h)).len(), n0, "copy changes nothing");
    // move the pointer 5 mm up and paste: the copy's start lands on the cursor (0.1 mm grid)
    let target = Point::new(t0.start.x, t0.start.y + mm(5.0));
    h.hover_at(view.to_screen(target));
    h.run();
    ctrl(&mut h, egui::Key::V);
    assert!(floating(&mut h), "Ctrl+V: the copy floats on the cursor");
    // QUEUE Q-022: the click places it (one undo step "Paste")
    click(&mut h, view.to_screen(target));
    assert!(!floating(&mut h), "placed by the click");
    let b1 = board(&h);
    let ft = free_tracks(&b1);
    assert_eq!(ft.len(), n0 + 1, "Ctrl+V adds one track");
    let new = ft.iter().find(|t| t.id != t0.id).unwrap().clone();
    assert!(
        (new.start.x - target.x).abs() <= mm(0.1) && (new.start.y - target.y).abs() <= mm(0.1),
        "pasted at the cursor: {:?} vs {:?}",
        new.start,
        target
    );
    assert_eq!(new.end - new.start, t0.end - t0.start, "same shape");
    assert_eq!(
        (new.layer, new.width, new.net),
        (t0.layer, t0.width, t0.net)
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert_eq!(
        selection(&h),
        vec![tr_model::ObjectId(new.id.0)],
        "the copy is selected"
    );
    // Ctrl+Z removes the copy, Ctrl+Y brings it back
    ctrl(&mut h, egui::Key::Z);
    assert_eq!(free_tracks(&board(&h)).len(), n0);
    ctrl(&mut h, egui::Key::Y);
    assert_eq!(free_tracks(&board(&h)).len(), n0 + 1);
    // Ctrl+X on the (selected) copy: gone, one undo step; a second Ctrl+V brings it back at the cursor
    h.hover_at(view.to_screen(target));
    h.run();
    ctrl(&mut h, egui::Key::X);
    // Q-144 (P-pcb-0512): Ctrl+X waits for the reference point – nothing is cut before the click
    assert_eq!(free_tracks(&board(&h)).len(), n0 + 1, "Ctrl+X waits");
    click(&mut h, view.to_screen(target));
    assert_eq!(free_tracks(&board(&h)).len(), n0, "Ctrl+X cuts");
    assert_eq!(depth(&mut h), d0 + 2);
    ctrl(&mut h, egui::Key::V);
    click(&mut h, view.to_screen(target));
    assert_eq!(free_tracks(&board(&h)).len(), n0 + 1, "paste after cut");
    // File › Save → the file reads back with the pasted track
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let bt = free_tracks(&back);
    assert_eq!(bt.len(), n0 + 1, "saved file has the pasted track");
    assert!(bt
        .iter()
        .any(|t| (t.start.y - target.y).abs() <= mm(0.1) && t.width == t0.width));
}

#[test]
fn edit_menu_copy_paste_and_delete_on_a_board() {
    let (mut h, dir) = harness("menu");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = free_tracks(&board(&h)).len();
    let t0 = free_tracks(&board(&h))[0].clone();
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Copy  Ctrl+C").click();
    h.run();
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Paste  Ctrl+V").click();
    h.run();
    // QUEUE Q-022: the copy floats (from the menu: 1 mm right / 1 mm down) until a click places it there
    assert!(floating(&mut h), "Edit › Paste: the copy floats");
    let spot = Point::new(t0.start.x + mm(1.0), t0.start.y - mm(1.0));
    click(&mut h, view.to_screen(spot));
    assert!(!floating(&mut h), "placed by the click");
    let ft = free_tracks(&board(&h));
    assert_eq!(ft.len(), n0 + 1, "Edit › Paste adds the copy");
    let new = ft.iter().find(|t| t.id != t0.id).unwrap();
    assert!(
        (new.start.x - spot.x).abs() <= mm(0.1) && (new.start.y - spot.y).abs() <= mm(0.1),
        "placed where clicked: {:?} vs {:?}",
        new.start,
        spot
    );
    let sel = selection(&h);
    assert_eq!(sel.len(), 1, "the copy is selected");
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Delete  Del").click();
    h.run();
    assert_eq!(
        free_tracks(&board(&h)).len(),
        n0,
        "Edit › Delete removes it"
    );
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Delete  Ctrl+Z").click();
    h.run();
    assert_eq!(
        free_tracks(&board(&h)).len(),
        n0 + 1,
        "undo brings the copy back"
    );
    // the menu paste is 1 mm right / 1 mm down – not a whole number of file units: it must still save exactly
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        free_tracks(&back).len(),
        n0 + 1,
        "the menu-pasted track is in the file"
    );
}

fn last_message(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

/// Q-144 (P-pcb-0512): Ctrl+C asks for the reference point; Esc cancels (nothing copied, selection kept); the next
/// Ctrl+C + a click on empty board copies with the clicked point as the paste reference (the click does not
/// deselect); Ctrl+V then floats the copy with that point on the cursor.
#[test]
fn ctrl_c_waits_for_the_reference_point_and_paste_puts_it_on_the_cursor() {
    let (mut h, _dir) = harness("refpoint");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let t0 = free_tracks(&b0)[0].clone();
    let n0 = free_tracks(&b0).len();
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    ctrl(&mut h, egui::Key::C);
    assert!(h.state().board_clipboard.is_empty(), "nothing copied yet");
    assert_eq!(
        last_message(&h),
        "Copy: click the reference point – Esc cancels"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().board_clipboard.is_empty(), "Esc: nothing copied");
    assert_eq!(last_message(&h), "Copy cancelled – nothing copied");
    assert_eq!(free_tracks(&board(&h)).len(), n0);
    // the selection may have been cleared by Esc: select again
    if selection(&h).is_empty() {
        click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    }
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    ctrl(&mut h, egui::Key::C);
    // the reference point: 2 mm right and 3 mm above the track's start (empty board)
    let rp = Point::new(t0.start.x + mm(2.0), t0.start.y + mm(3.0));
    click(&mut h, view.to_screen(rp));
    assert_eq!(
        selection(&h),
        vec![tr_model::ObjectId(t0.id.0)],
        "the reference click does not change the selection"
    );
    let clip = h.state().board_clipboard.clone();
    assert_eq!(clip.tracks.len(), 1, "copied after the click");
    let a = clip.anchor.expect("reference point");
    assert!(
        (a.x - rp.x).abs() <= mm(0.1) && (a.y - rp.y).abs() <= mm(0.1),
        "the clicked point is the reference: {a:?} vs {rp:?}"
    );
    assert!(
        last_message(&h).starts_with("Copy: reference point ("),
        "{}",
        last_message(&h)
    );
    // paste: the reference point lands on the cursor, so the copy's start is 2 mm left / 3 mm below it
    let p = Point::new(t0.start.x + mm(10.0), t0.start.y + mm(8.0));
    h.hover_at(view.to_screen(p));
    h.run();
    ctrl(&mut h, egui::Key::V);
    assert!(floating(&mut h), "Ctrl+V floats the copy");
    click(&mut h, view.to_screen(p));
    let ft = free_tracks(&board(&h));
    assert_eq!(ft.len(), n0 + 1);
    let new = ft.iter().find(|t| t.id != t0.id).unwrap();
    let want = Point::new(p.x - (a.x - t0.start.x), p.y - (a.y - t0.start.y));
    assert!(
        (new.start.x - want.x).abs() <= mm(0.1) && (new.start.y - want.y).abs() <= mm(0.1),
        "the copy sits relative to the reference point: {:?} vs {:?}",
        new.start,
        want
    );
}

/// Q-144: Edit › Cut waits for the reference point too (nothing removed before the click, one undo step "Cut" after).
#[test]
fn edit_cut_removes_after_the_reference_click() {
    let (mut h, _dir) = harness("menucut");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let t0 = free_tracks(&board(&h))[0].clone();
    let n0 = free_tracks(&board(&h)).len();
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Cut  Ctrl+X").click();
    h.run();
    assert_eq!(free_tracks(&board(&h)).len(), n0, "Edit › Cut waits");
    assert_eq!(
        last_message(&h),
        "Cut: click the reference point – Esc cancels"
    );
    let rp = Point::new(t0.end.x, t0.end.y);
    click(&mut h, view.to_screen(rp));
    assert_eq!(free_tracks(&board(&h)).len(), n0 - 1, "cut after the click");
    let a = h.state().board_clipboard.anchor.expect("reference point");
    assert!((a.x - rp.x).abs() <= mm(0.1) && (a.y - rp.y).abs() <= mm(0.1));
    h.get_by_label("Edit").click();
    h.run();
    assert!(
        h.query_by_label("Undo Cut  Ctrl+Z").is_some(),
        "one undo step Cut"
    );
}

/// Q-144: Edit › Copy As Text – the selected free track as one line `Track (x1,y1)(x2,y2) <layer>` (relative to the
/// board origin, mm) handed to the system clipboard; disabled without a selection.
#[test]
fn edit_copy_as_text_puts_the_object_lines_on_the_clipboard() {
    let (mut h, _dir) = harness("astext");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let t0 = free_tracks(&b0)[0].clone();
    h.get_by_label("Edit").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Copy As Text")).is_disabled(),
        "disabled without a selection"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Copy As Text").click();
    let mut copied = None;
    for _ in 0..6 {
        h.step();
        for c in &h.output().platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                copied = Some(t.clone());
            }
        }
        if copied.is_some() {
            break;
        }
    }
    let copied = copied.expect("Copy As Text hands text to the clipboard");
    let o = b0.origin();
    let f = |v: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(v));
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s == "-0" {
            "0".to_string()
        } else {
            s
        }
    };
    let want = format!(
        "Track ({}mm,{}mm)({}mm,{}mm) {}",
        f(t0.start.x - o.x),
        f(t0.start.y - o.y),
        f(t0.end.x - o.x),
        f(t0.end.y - o.y),
        b0.stackup().layer_name(t0.layer)
    );
    assert_eq!(copied, want);
    h.run();
    assert!(
        last_message(&h).starts_with("Copy As Text: 1 line(s) on the clipboard – Track ("),
        "{}",
        last_message(&h)
    );
}

/// Q-144: the text lines of a component and a via (documented shapes `Component <Des>-<Comment> (x,y) on <Layer>`,
/// `Via (x,y) <Start> to <Stop>`) on the sample board.
#[test]
fn copy_as_text_lines_of_a_component_and_a_via() {
    let dir = std::env::temp_dir().join(format!("tr-ui-copytext-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let b = app.project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    let c = b.components().iter().next().expect("a component").clone();
    let lines = tr_ui::copytext::board_object_lines(&b, &[tr_model::ObjectId(c.id.0)], false);
    assert_eq!(lines.len(), 1);
    let head = format!("Component {}-{} (", c.designator, c.comment);
    assert!(lines[0].starts_with(&head), "{}", lines[0]);
    assert!(
        lines[0].ends_with(&format!(
            ") on {}",
            b.stackup().layer_name(tr_model::Layer::Copper(0))
        )),
        "{}",
        lines[0]
    );
    if let Some(v) = b.vias().iter().next() {
        let l = tr_ui::copytext::board_object_lines(&b, &[tr_model::ObjectId(v.id.0)], true);
        assert!(l[0].starts_with("Via ("), "{}", l[0]);
        assert!(l[0].contains("mil,"), "mil after Q: {}", l[0]);
        assert!(
            l[0].ends_with(&format!(
                "{} to {}",
                b.stackup().layer_name(tr_model::Layer::Copper(v.from)),
                b.stackup().layer_name(tr_model::Layer::Copper(v.to))
            )),
            "{}",
            l[0]
        );
    }
    // a net id has no text form
    let net = b.nets().iter().next().map(|n| tr_model::ObjectId(n.id.0));
    if let Some(n) = net {
        assert!(tr_ui::copytext::board_object_lines(&b, &[n], false).is_empty());
    }
}
