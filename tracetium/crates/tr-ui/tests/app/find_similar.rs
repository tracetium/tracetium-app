//! QUEUE Q-025 (UX baseline 16; parity P-env-0122 / P-env-0123 / P-env-0124 / P-env-0184 / P-schematic-0210): Edit ›
//! Find Similar Objects (Shift+F or the menu, then a click on the reference; Any / Same / Different per attribute,
//! wildcard patterns, Apply / OK, Select / Zoom / Clear Existing, honours the Selection Filter), the post-selection
//! filter at the top of Properties, Edit › Move › Bring To Front / Send To Back on sheets, and the Selection Filter
//! kept across restarts.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mil, Point};
use tr_ui::find_similar::Rule;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-findsim-{tag}-{}-{:?}",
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

fn board_sel(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(PCB).cloned().unwrap_or_default()
}

fn sheet_sel_kinds(h: &Harness<'static, TracetiumApp>) -> Vec<SchKind> {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    p.selection
        .get(SCH)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|id| ed.sheet.get(*id).map(|o| o.kind))
        .collect()
}

#[test]
fn board_find_similar_tracks_then_same_net_and_different_net() {
    let mut h = harness("pcb", PCB);
    let view = *h.state().project.as_ref().unwrap().views.get(PCB).unwrap();
    // Edit › Find Similar Objects… waits for the reference click
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Find Similar Objects…  Shift+F").click();
    h.run();
    assert_eq!(h.state().pick_cmd, Some(tr_ui::PickCmd::FindSimilar));
    // a click on empty space keeps waiting
    click(&mut h, view.to_screen(Point::new(mil(40.0), mil(40.0))));
    assert!(h.state().find_similar.is_none());
    assert!(h.state().pick_cmd.is_some());
    // the free track of net SIG at (680, 600) mil is the reference
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert!(h.state().pick_cmd.is_none());
    let fs = h.state().find_similar.clone().expect("window open");
    assert!(fs.board);
    assert_eq!(fs.attrs[0].name, "Object Kind");
    assert_eq!(fs.attrs[0].value, "Track");
    assert_eq!(fs.attrs[0].rule, Rule::Same, "Object Kind defaults to Same");
    assert!(fs.attrs[1..].iter().all(|a| a.rule == Rule::Any));
    let net = fs.attrs.iter().find(|a| a.name == "Net").unwrap();
    assert_eq!(net.value, "SIG");
    assert!(h.query_by_label("Find Similar Objects").is_some());
    // Apply: every free track (the reference included), window stays open
    h.get_by_label("Apply").click();
    h.run();
    let (tracks, sig_tracks) = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let all: Vec<tr_model::ObjectId> = b
            .tracks()
            .iter()
            .filter(|t| t.component.is_none())
            .map(|t| t.id.into())
            .collect();
        let sig: Vec<tr_model::ObjectId> = b
            .tracks()
            .iter()
            .filter(|t| t.component.is_none() && b.net_name(t.net) == Some("SIG"))
            .map(|t| t.id.into())
            .collect();
        (all, sig)
    };
    assert!(!sig_tracks.is_empty());
    let mut got = board_sel(&h);
    got.sort();
    let mut want = tracks.clone();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        h.state().find_similar.as_ref().unwrap().last,
        Some(tracks.len())
    );
    // Net = Same: only the SIG tracks
    h.state_mut()
        .find_similar
        .as_mut()
        .unwrap()
        .set_rule("Net", Rule::Same);
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    let mut got = board_sel(&h);
    got.sort();
    let mut want = sig_tracks.clone();
    want.sort();
    assert_eq!(got, want);
    // Net = Different with Clear Existing off: the other tracks are added to the selection → every track
    {
        let fs = h.state_mut().find_similar.as_mut().unwrap();
        fs.set_rule("Net", Rule::Different);
        fs.clear_existing = false;
    }
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().find_similar.is_none(), "OK closes the window");
    let mut got = board_sel(&h);
    got.sort();
    let mut want = tracks.clone();
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn board_find_similar_honours_the_selection_filter() {
    let mut h = harness("pcbsf", PCB);
    let view = *h.state().project.as_ref().unwrap().views.get(PCB).unwrap();
    // Shift+F, then the track
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    assert_eq!(h.state().pick_cmd, Some(tr_ui::PickCmd::FindSimilar));
    click(&mut h, view.to_screen(Point::new(mil(815.0), mil(600.0))));
    assert!(h.state().find_similar.is_some());
    // Tracks locked in the Selection Filter: nothing matches any more
    h.state_mut().sel_filter.set_board(2, false);
    assert_eq!(h.state_mut().find_similar_apply(), 0);
    assert!(board_sel(&h).is_empty());
    h.run();
    // Cancel closes; Esc cancels a waiting pick
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().find_similar.is_none());
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    assert!(h.state().pick_cmd.is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().pick_cmd.is_none());
}

#[test]
fn sheet_find_similar_wires_by_kind_and_pattern() {
    let mut h = harness("sch", SCH);
    let view = *h.state().project.as_ref().unwrap().views.get(SCH).unwrap();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    // the wire from (3000, 3400) to (3000, 4000) mil
    click(&mut h, view.to_screen(Point::new(mil(3000.0), mil(3700.0))));
    let fs = h.state().find_similar.clone().expect("window open");
    assert!(!fs.board);
    assert_eq!(fs.attrs[0].value, "Wire");
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(sheet_sel_kinds(&h), vec![SchKind::Wire, SchKind::Wire]);
    // Zoom Matching: the view now shows both wires (3000..5000 × 2000..4000 mil)
    h.run_steps(5);
    let v = *h.state().project.as_ref().unwrap().views.get(SCH).unwrap();
    for (x, y) in [(3000.0, 2000.0), (5000.0, 4000.0)] {
        let s = v.to_screen(Point::new(mil(x), mil(y)));
        assert!(
            v.screen.contains(s),
            "{x},{y} mil at {s:?} outside {:?}",
            v.screen
        );
    }
    // a part as the reference: Library Reference RES with a wildcard pattern
    h.run_steps(400);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    assert_eq!(h.state().pick_cmd, Some(tr_ui::PickCmd::FindSimilar));
    // OK zoomed onto the wires: the view changed
    let view = *h.state().project.as_ref().unwrap().views.get(SCH).unwrap();
    let at = view.to_screen(Point::new(mil(2950.0), mil(3000.0)));
    click(&mut h, at);
    let fs = h.state().find_similar.clone().unwrap_or_else(|| {
        panic!(
            "window open: at {at:?} view {:?} pick {:?}",
            view.screen,
            h.state().pick_cmd
        )
    });
    assert_eq!(fs.attrs[0].value, "Component");
    let lib = fs
        .attrs
        .iter()
        .find(|a| a.name == "Library Reference")
        .unwrap();
    assert_eq!(lib.value, "RES");
    let des = fs.attrs.iter().find(|a| a.name == "Designator").unwrap();
    assert_eq!(des.value, "R1");
    {
        let fs = h.state_mut().find_similar.as_mut().unwrap();
        fs.set_rule("Object Kind", Rule::Any);
        let a = fs
            .attrs
            .iter_mut()
            .find(|a| a.name == "Library Reference")
            .unwrap();
        a.pattern = "r*".into();
        a.rule = Rule::Same;
    }
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(sheet_sel_kinds(&h), vec![SchKind::Component]);
    assert_eq!(
        h.state()
            .find_similar
            .as_ref()
            .unwrap()
            .attrs
            .iter()
            .find(|a| a.name == "Library Reference")
            .unwrap()
            .value,
        "RES",
        "the reference value is unchanged"
    );
    // Different: everything but the part
    h.state_mut()
        .find_similar
        .as_mut()
        .unwrap()
        .set_rule("Library Reference", Rule::Different);
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    let kinds = sheet_sel_kinds(&h);
    assert!(!kinds.contains(&SchKind::Component), "{kinds:?}");
    assert!(kinds.contains(&SchKind::Wire), "{kinds:?}");
    // Enter = OK (applies and closes)
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().find_similar.is_none());
}

#[test]
fn post_selection_filter_narrows_and_restores_the_selection() {
    let mut h = harness("post", SCH);
    h.state_mut().select_all_active();
    h.run();
    let all = sheet_sel_kinds(&h);
    let wires = all.iter().filter(|k| **k == SchKind::Wire).count();
    assert_eq!(wires, 2);
    // Properties shows the kinds of the selection with counts; Wires off drops the wires
    h.get_by_label("Wires (2)").click();
    h.run();
    let now = sheet_sel_kinds(&h);
    assert_eq!(now.len(), all.len() - 2);
    assert!(!now.contains(&SchKind::Wire));
    // Components off too
    h.get_by_label("Components (1)").click();
    h.run();
    let now = sheet_sel_kinds(&h);
    assert_eq!(now.len(), all.len() - 3);
    // Wires on again brings them back
    h.get_by_label("Wires (2)").click();
    h.run();
    assert_eq!(sheet_sel_kinds(&h).len(), all.len() - 1);
    // the funnel button restores the whole selection
    h.get_by_label("⏷ Clear Filter").click();
    h.run();
    assert_eq!(sheet_sel_kinds(&h), all);
    assert!(h.state().post_filter.is_none());
    // board: Select All, Components off leaves the primitives
    let mut h = harness("postb", PCB);
    h.state_mut().select_all_active();
    h.run();
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards[PCB].as_ref().unwrap().board();
    let n_all = board_sel(&h).len();
    let n_comp = board_sel(&h)
        .iter()
        .filter(|id| b.kind_of(**id) == Some(tr_model::ObjKind::Component))
        .count();
    assert!(n_comp > 0);
    h.get_by_label(&format!("Components ({n_comp})")).click();
    h.run();
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards[PCB].as_ref().unwrap().board();
    let now = board_sel(&h);
    assert_eq!(now.len(), n_all - n_comp);
    assert!(now
        .iter()
        .all(|id| b.kind_of(*id) != Some(tr_model::ObjKind::Component)));
}

fn live_kinds(h: &Harness<'static, TracetiumApp>) -> Vec<SchKind> {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    ed.sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none())
        .map(|o| o.kind)
        .collect()
}

#[test]
fn bring_to_front_and_send_to_back_from_the_edit_menu() {
    let mut h = harness("order", SCH);
    let view = *h.state().project.as_ref().unwrap().views.get(SCH).unwrap();
    // a rectangle over the part, placed last = drawn on top
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(SCH).unwrap();
        let mut r = tr_model::sch::SchObject::new(SchId(0), SchKind::Rectangle);
        r.props.set("RECORD", "14");
        r.location = Point::new(mil(3050.0), mil(2500.0));
        r.corner = Some(Point::new(mil(3600.0), mil(3500.0)));
        ed.add(r, "Place Rectangle");
    }
    h.run();
    let before = live_kinds(&h);
    assert_eq!(before[1], SchKind::Component);
    assert_eq!(*before.last().unwrap(), SchKind::Rectangle);
    // Edit › Move › Bring To Front, then a click on the part body: the part is drawn last
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Move ⏵").click();
    h.run();
    h.get_by_label("Bring To Front").click();
    h.run();
    assert_eq!(h.state().pick_cmd, Some(tr_ui::PickCmd::BringToFront));
    click(&mut h, view.to_screen(Point::new(mil(2950.0), mil(3000.0))));
    assert!(h.state().pick_cmd.is_none());
    let now = live_kinds(&h);
    assert_eq!(*now.last().unwrap(), SchKind::Component, "{now:?}");
    assert_eq!(now.len(), before.len());
    {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets[SCH].as_ref().unwrap();
        let part = ed
            .sheet
            .objects
            .iter()
            .find(|o| !o.deleted && o.kind == SchKind::Component)
            .unwrap();
        assert_eq!(part.props.get("UniqueID"), Some("ABCDEFGH"), "same object");
        let kids = ed.sheet.children(part.id).count();
        assert_eq!(
            kids, 6,
            "rectangle, two pins, designator, comment, implementation list follow the part"
        );
        assert_eq!(ed.undo_label(), Some("Bring To Front"));
    }
    // undo puts it back
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .editor(SCH)
        .unwrap()
        .undo();
    h.run();
    assert_eq!(live_kinds(&h), before);
    // Send To Back on the rectangle (direct call of the command code used by menu + context menu)
    let msg = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(SCH).unwrap();
        let rect = ed
            .sheet
            .objects
            .iter()
            .rfind(|o| !o.deleted && o.kind == SchKind::Rectangle && o.owner.is_none())
            .unwrap()
            .id;
        let mut sel = vec![rect];
        let m = tr_ui::sheet_draw_order(ed, rect, false, &mut sel);
        assert_eq!(sel, vec![rect], "the rectangle keeps its record");
        m
    };
    // the part and the wire that leaves its lower pin overlap the rectangle and were drawn below it
    assert!(msg.contains("below 2 overlapping"), "{msg}");
    let now = live_kinds(&h);
    let ri = now.iter().rposition(|k| *k == SchKind::Rectangle).unwrap();
    assert_eq!(
        &now[ri..],
        [SchKind::Rectangle, SchKind::Component, SchKind::Wire],
        "{now:?}"
    );
    // nothing below overlaps any more
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(SCH).unwrap();
    let rect = ed
        .sheet
        .objects
        .iter()
        .rfind(|o| !o.deleted && o.kind == SchKind::Rectangle && o.owner.is_none())
        .unwrap()
        .id;
    let m = tr_ui::sheet_draw_order(ed, rect, false, &mut Vec::new());
    assert!(m.contains("nothing below"), "{m}");
}

#[test]
fn selection_filter_is_kept_across_restarts() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-selpersist-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut f = tr_render::selfilter::SelFilter::default();
    assert!(tr_ui::load_sel_filter(&dir).is_none());
    f.set_board(2, false);
    f.set_sheet(1, false);
    f.set_sheet(8, false);
    tr_ui::save_sel_filter(&dir, &f).unwrap();
    assert_eq!(tr_ui::load_sel_filter(&dir), Some(f));
    // an app with the config folder restores it and stores a change
    let mut app = TracetiumApp::new();
    app.config_dir = Some(dir.clone());
    assert!(app.restore_sel_filter());
    assert_eq!(app.sel_filter, f);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.state_mut().sel_filter.board_all(true);
    h.run();
    let back = tr_ui::load_sel_filter(&dir).unwrap();
    assert!(back.board_is_all());
    assert!(!back.sheet_on(1) && !back.sheet_on(8));
    // a broken file keeps All - On
    std::fs::write(dir.join(tr_ui::SEL_FILTER_FILE), "{").unwrap();
    assert!(tr_ui::load_sel_filter(&dir).is_none());
    let mut app = TracetiumApp::new();
    app.config_dir = Some(dir);
    assert!(!app.restore_sel_filter());
    assert!(app.sel_filter.board_is_all() && app.sel_filter.sheet_is_all());
}
