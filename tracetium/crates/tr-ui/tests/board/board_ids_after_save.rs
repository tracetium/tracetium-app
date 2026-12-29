//! A save that adds or deletes objects reads the board again, and every object gets the id the file gives it. What the
//! window keeps by id has to follow: the pours that wait for Repour Modified, a masked filter result, the objects of
//! the last rule check. Reported: a pour without copper was not offered by Repour Modified after the save.
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_model::{Contour, Layer, ObjectId, PolygonId, RegionKind, Shape};
use tr_ui::find_similar::{Filtering, ResultFilter};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type App = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> App {
    let dir = std::env::temp_dir().join(format!("tr-ui-new-ids-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    app.board_defaults.no_auto_repour = true;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(3);
    h
}

fn board(h: &App) -> &tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board()
}

fn edit<R>(h: &mut App, f: impl FnOnce(&mut tr_model::BoardBuilder) -> R) -> R {
    let p = h.state_mut().project.as_mut().unwrap();
    let r = p.board_editor(DOC).unwrap().edit_with("Edit", f);
    h.run_steps(3);
    r
}

fn save(h: &mut App) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.save_board(DOC).unwrap();
    h.run_steps(3);
}

fn square(x: f64, y: f64, side: f64) -> Contour {
    let at = |dx: f64, dy: f64| Point::new(mil(x + dx), mil(y + dy));
    Contour::from_points([at(0., 0.), at(side, 0.), at(side, side), at(0., side)])
}

fn add_pour(h: &mut App, name: &str, x: f64) -> PolygonId {
    edit(h, |b| {
        let net = b.net("GND");
        let settings = tr_model::PourSettings {
            remove_dead_copper: false,
            ..Default::default()
        };
        let outline = square(x, 900.0, 200.0);
        b.add_polygon(name, Layer::Copper(0), outline, Some(net), settings)
    })
}

/// Takes out the first free track: everything behind it in the file moves up by one.
fn delete_a_track(h: &mut App) {
    let free = |t: &&tr_model::Track| t.component.is_none() && t.pour.is_none();
    let id = board(h).tracks().iter().find(free).unwrap().id;
    edit(h, |b| b.remove(id)).unwrap();
}

fn waiting(h: &App) -> Vec<String> {
    let ids = h.state().modified_polygons(DOC);
    let name = |id: &PolygonId| board(h).polygon(*id).unwrap().name.clone();
    ids.iter().map(name).collect()
}

#[test]
fn repour_modified_offers_the_same_pours_after_the_save() {
    let mut h = harness("pours");
    add_pour(&mut h, "Other", 900.0);
    let id = add_pour(&mut h, "Waits", 1200.0);
    let p = h.state_mut().project.as_mut().unwrap();
    let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
    lb.modified_pours.insert(id);
    delete_a_track(&mut h);
    save(&mut h);
    let now = |h: &App| {
        let pours = board(h).polygons();
        pours.iter().find(|p| p.name == "Waits").unwrap().clone()
    };
    assert_ne!(now(&h).id, id, "the save moved the id");
    assert_eq!(waiting(&h), ["Waits"]);
    assert!(now(&h).fill.is_none());
    h.state_mut().repour_modified(DOC);
    assert!(now(&h).fill.is_some_and(|f| !f.is_empty()));
    assert!(waiting(&h).is_empty());
}

#[test]
fn an_untouched_cutout_does_not_mark_its_pour_after_the_save() {
    let mut h = harness("cutout");
    add_pour(&mut h, "Cut", 900.0);
    h.state_mut().repour_all(DOC);
    h.run_steps(3);
    edit(&mut h, |b| {
        let hole = Shape::new(square(950.0, 950.0, 50.0));
        b.add_region(Layer::Copper(0), hole, RegionKind::PolygonCutout, None)
    });
    assert_eq!(waiting(&h), ["Cut"]);
    h.state_mut().repour_modified(DOC);
    delete_a_track(&mut h);
    save(&mut h);
    assert!(waiting(&h).is_empty(), "{:?}", waiting(&h));
    // an edit elsewhere is not a change of the cutout either
    let at = |x: f64| Point::new(mil(x), mil(60.0));
    edit(&mut h, |b| {
        b.add_track(Layer::Copper(1), at(20.0), at(60.0), mil(10.0), None)
    });
    assert!(waiting(&h).is_empty(), "{:?}", waiting(&h));
}

#[test]
fn a_masked_result_and_the_rule_check_name_the_same_objects_after_the_save() {
    let mut h = harness("filter");
    // two crossing tracks of different nets: a short the rule check lists
    let at = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let pair = edit(&mut h, |b| {
        let (n1, n2) = (b.net("X1"), b.net("X2"));
        let top = Layer::Copper(0);
        [
            b.add_track(top, at(900., 60.), at(1000., 60.), mil(10.0), Some(n1)),
            b.add_track(top, at(950., 20.), at(950., 100.), mil(10.0), Some(n2)),
        ]
    });
    save(&mut h);
    let ends = |h: &App, id: ObjectId| {
        let t = board(h).track(tr_model::TrackId(id.0));
        t.map(|t| (t.start, t.end))
    };
    let of_pair = |h: &App| -> Vec<ObjectId> {
        let t = board(h).tracks().iter();
        let ours = |t: &&tr_model::Track| t.start.x >= mil(900.0) && t.end.y <= mil(100.0);
        t.filter(ours).map(|t| t.id.into()).collect()
    };
    let before = of_pair(&h);
    assert_eq!(before.len(), pair.len());
    assert!(h.state_mut().drc_start(DOC) && h.state_mut().drc_wait());
    let shorts = |h: &App| -> Vec<Vec<ObjectId>> {
        let p = h.state().project.as_ref().unwrap();
        let v = p.drc[DOC].result.violations.iter();
        let named = |o: &Vec<ObjectId>| o.iter().any(|id| of_pair(h).contains(id));
        v.map(|v| v.objects.clone()).filter(named).collect()
    };
    let listed = shorts(&h);
    assert!(listed
        .iter()
        .any(|o| before.iter().all(|id| o.contains(id))));
    let gone = {
        let free = |t: &&tr_model::Track| t.component.is_none() && t.pour.is_none();
        board(&h).tracks().iter().find(free).unwrap().id
    };
    let ids = before.iter().map(|id| id.0).chain([gone.0]).collect();
    let mode = Filtering::Mask;
    let p = h.state_mut().project.as_mut().unwrap();
    p.result_filter
        .insert(DOC.into(), ResultFilter { mode, ids });
    let places: Vec<_> = before.iter().map(|id| ends(&h, *id)).collect();
    delete_a_track(&mut h);
    save(&mut h);
    let after = of_pair(&h);
    assert_ne!(before, after, "the save moved the ids");
    let p = h.state().project.as_ref().unwrap();
    let kept: Vec<ObjectId> = p.result_filter[DOC]
        .ids
        .iter()
        .map(|i| ObjectId(*i))
        .collect();
    assert_eq!(kept, after, "the deleted track is no longer in the result");
    let now: Vec<_> = after.iter().map(|id| ends(&h, *id)).collect();
    assert_eq!(now, places);
    assert_eq!(shorts(&h).len(), listed.len());
}

/// The same for a KiCad board: a deleted track moves every id behind it.
#[test]
fn a_kicad_board_keeps_its_waiting_zone_and_its_filter_after_the_save() {
    const KDOC: &str = "demo.kicad_pcb";
    let dir = std::env::temp_dir().join(format!("tr-ui-new-ids-kicad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let copy = |from: &str, to: &str| std::fs::copy(src.join(from), dir.join(to)).unwrap();
    copy("demo7/demo.kicad_sch", "demo.kicad_sch");
    copy("demo7/load.kicad_sch", "load.kicad_sch");
    copy("board7/board.kicad_pcb", KDOC);
    let prj = dir.join("demo.kicad_pro");
    let text = r#"{"meta": {"filename": "demo.kicad_pro", "version": 1}}"#;
    std::fs::write(&prj, text).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(KDOC);
    let p = app.project.as_mut().unwrap();
    let lb = p.boards.get_mut(KDOC).unwrap().as_mut().unwrap();
    let zone = lb.board().polygons().iter().next().unwrap().clone();
    let free = |t: &&tr_model::Track| t.component.is_none() && t.pour.is_none();
    let tracks: Vec<_> = (lb.board().tracks().iter().filter(free).cloned()).collect();
    let (first, last) = (&tracks[0], tracks.last().unwrap());
    lb.modified_pours.insert(zone.id);
    let filter = ResultFilter {
        mode: Filtering::Mask,
        ids: [first.id.0, last.id.0, zone.id.0].into(),
    };
    p.result_filter.insert(KDOC.into(), filter);
    let ed = p.board_editor(KDOC).unwrap();
    ed.edit_with("Delete", |b| b.remove(first.id)).unwrap();
    p.save_board(KDOC).unwrap();
    let lb = p.boards[KDOC].as_ref().unwrap();
    let b = lb.board();
    let zone_now = b.polygons().iter().next().unwrap();
    assert_ne!(zone_now.id, zone.id, "the save moved the id");
    assert_eq!(zone_now.outline, zone.outline);
    assert!(lb.modified_pours.iter().eq([&zone_now.id]));
    let same = |t: &&tr_model::Track| (t.start, t.end) == (last.start, last.end);
    let track_now = b.tracks().iter().find(same).unwrap();
    let ids = &p.result_filter[KDOC].ids;
    assert_eq!(*ids, [track_now.id.0, zone_now.id.0].into());
    let _ = std::fs::remove_dir_all(dir);
}

/// Two crossing tracks of different nets (a short the rule check lists), saved. Returns their ids too.
fn short_circuit(h: &mut App) -> Vec<ObjectId> {
    let at = |x: f64, y: f64| Point::new(mil(x), mil(y));
    edit(h, |b| {
        let (n1, n2) = (b.net("X1"), b.net("X2"));
        let top = Layer::Copper(0);
        b.add_track(top, at(900., 60.), at(1000., 60.), mil(10.0), Some(n1));
        b.add_track(top, at(950., 20.), at(950., 100.), mil(10.0), Some(n2));
    });
    save(h);
    the_short(h)
}

fn the_short(h: &App) -> Vec<ObjectId> {
    let t = board(h).tracks().iter();
    let ours = |t: &&tr_model::Track| t.start.x >= mil(900.0) && t.end.y <= mil(100.0);
    t.filter(ours).map(|t| t.id.into()).collect()
}

/// Line of Messages that points at all of `objects`.
fn line_of(h: &App, objects: &[ObjectId]) -> Option<usize> {
    use tr_ui::messages::Target::Board;
    let mut lines = 0..h.state().messages.len();
    lines.find(|i| match h.state().message_target(*i) {
        Some(Board { objects: o, .. }) => objects.iter().all(|id| o.contains(id)),
        _ => false,
    })
}

fn selected(h: &App) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection[DOC].clone()
}

/// Save All leaves the rows of the last check in Messages; a double-click or F3 has to select what the row names.
#[test]
fn a_messages_row_selects_the_same_objects_after_save_all() {
    let mut h = harness("messages");
    let old = short_circuit(&mut h);
    assert!(h.state_mut().drc_start(DOC) && h.state_mut().drc_wait());
    let row = line_of(&h, &old).expect("the row of the short");
    assert!(h.state_mut().message_jump(row));
    assert_eq!(selected(&h), old);
    delete_a_track(&mut h);
    h.state_mut().save_all();
    // before the next frame too
    let now = the_short(&h);
    assert_ne!(now, old, "the save moved the ids");
    assert!(h.state_mut().message_jump(row));
    assert_eq!(selected(&h), now);
}

/// Both checks work on a copy of the board made when they start; the board is saved while they run.
#[test]
fn a_check_that_runs_during_the_save_names_the_present_objects() {
    let mut h = harness("running");
    let old = short_circuit(&mut h);
    delete_a_track(&mut h);
    assert!(h.state_mut().drc_start(DOC));
    let p = h.state_mut().project.as_mut().unwrap();
    p.save_board(DOC).unwrap();
    assert!(h.state_mut().drc_wait());
    let now = the_short(&h);
    assert_ne!(now, old, "the save moved the ids");
    let p = h.state().project.as_ref().unwrap();
    let mut found = p.drc[DOC].result.violations.iter();
    assert!(found.any(|v| now.iter().all(|id| v.objects.contains(id))));
    let row = line_of(&h, &now).expect("the row of the short");
    assert!(h.state_mut().message_jump(row));
    assert_eq!(selected(&h), now);

    // the finished DFM check follows the next save, a check that runs during it as well
    let profile = h.state().dfm_profiles().0[0].id.clone();
    let places = |h: &App| -> Vec<(String, Vec<tr_model::Rect>)> {
        let p = h.state().project.as_ref().unwrap();
        let v = p.dfm[DOC].result.findings.iter().map(|f| &f.violation);
        let bx = |id: &ObjectId| tr_render::board_pick::object_box(board(h), *id);
        v.map(|v| (v.message.clone(), v.objects.iter().map(bx).collect()))
            .collect()
    };
    h.state_mut().dfm_start(DOC, &profile).unwrap();
    assert!(h.state_mut().dfm_wait());
    let before = places(&h);
    assert!(before.iter().any(|(_, b)| !b.is_empty()));
    let at = |x: f64| Point::new(mil(x), mil(60.0));
    edit(&mut h, |b| {
        b.add_track(Layer::Copper(1), at(20.0), at(60.0), mil(10.0), None)
    });
    save(&mut h);
    assert_eq!(places(&h), before, "after the save");
    let old = the_short(&h);
    delete_a_track(&mut h);
    h.state_mut().dfm_start(DOC, &profile).unwrap();
    let p = h.state_mut().project.as_mut().unwrap();
    p.save_board(DOC).unwrap();
    assert!(h.state_mut().dfm_wait());
    assert_ne!(the_short(&h), old);
    let gone = places(&h);
    // (the deleted track may have had findings of its own)
    assert!(
        !gone.is_empty() && gone.iter().all(|f| before.contains(f)),
        "{gone:?}"
    );
}

/// Polygon Pour Manager with a change that waits for Apply, a pour deleted on the board, a save: the change stays with
/// its pour.
#[test]
fn a_change_waiting_in_the_pour_manager_stays_with_its_pour_after_the_save() {
    let mut h = harness("manager");
    for (n, x) in [("A", 900.0), ("B", 1200.0), ("C", 1500.0)] {
        add_pour(&mut h, n, x);
    }
    save(&mut h);
    let id = |h: &App, n: &str| {
        let pours = board(h).polygons();
        pours.iter().find(|p| p.name == n).unwrap().id
    };
    h.state_mut().open_pour_manager(DOC);
    let (a, b) = (id(&h, "A"), id(&h, "B"));
    let m = h.state_mut().pour_manager.as_mut().unwrap();
    m.rename(b, "B2");
    m.selected = vec![a, b];
    edit(&mut h, |x| x.remove(a)).unwrap();
    save(&mut h);
    let mut m = h.state_mut().pour_manager.take().unwrap();
    assert!(m.pending());
    assert_eq!(m.selected, [id(&h, "B")]);
    assert_eq!(h.state_mut().apply_pour_manager(&mut m), 1);
    let names = board(&h).polygons().iter().map(|p| p.name.clone());
    let names: Vec<_> = names.filter(|n| n.len() < 3).collect();
    assert_eq!(names, ["B2", "C"]);
}

/// The Edit Net window and Assign Net… stay open over a save.
#[test]
fn edit_net_and_assign_net_keep_their_net_and_pour_after_the_save() {
    let mut h = harness("net");
    add_pour(&mut h, "P", 900.0);
    save(&mut h);
    let net = board(&h).nets().iter().last().unwrap().clone();
    assert!(h.state_mut().open_edit_net(DOC, net.id));
    let old = board(&h)
        .polygons()
        .iter()
        .find(|p| p.name == "P")
        .unwrap()
        .id;
    h.state_mut().pour_net_pick = Some((DOC.into(), vec![old]));
    delete_a_track(&mut h);
    save(&mut h);
    let w = h.state().edit_net.clone().expect("the window stays");
    assert_eq!(board(&h).net(w.net).unwrap().name, net.name);
    let now = board(&h)
        .polygons()
        .iter()
        .find(|p| p.name == "P")
        .unwrap()
        .id;
    assert_ne!(now, old, "the save moved the id");
    assert_eq!(h.state().pour_net_pick, Some((DOC.into(), vec![now])));
}

/// An edit that waits in the rules editor goes to its rule, not to the one that has its old id now.
#[test]
fn an_edit_waiting_in_the_rules_editor_stays_with_its_rule_after_the_save() {
    let mut h = harness("rules");
    save(&mut h);
    h.state_mut().open_rules_editor(DOC);
    let names = |h: &App| -> Vec<(String, String)> {
        let r = board(h).rules().iter().filter(|r| !r.is_derived());
        let comment = |r: &tr_model::Rule| {
            let found = r.raw.iter().find(|(k, _)| k == "COMMENT");
            found.map_or(String::new(), |(_, v)| v.clone())
        };
        r.map(|r| (r.name.clone(), comment(r))).collect()
    };
    let before = names(&h);
    assert!(before.len() > 1);
    let w = h.state_mut().rules_editor.as_mut().unwrap();
    let rule = w.rules.iter_mut().find(|r| r.name() == before[0].0);
    let rule = rule.unwrap();
    rule.raw.retain(|(k, _)| k != "COMMENT");
    rule.raw.push(("COMMENT".into(), "edited".into()));
    let old = rule.id;
    delete_a_track(&mut h);
    save(&mut h);
    let w = h.state().rules_editor.as_ref().expect("the window stays");
    let rule = w.rules.iter().find(|r| r.name() == before[0].0).unwrap();
    assert_ne!(rule.id, old, "the save moved the id");
    assert!(w.pending() && !w.stale(board(&h)));
    assert!(h.state_mut().rules_apply(true, true));
    let mut want = before;
    want[0].1 = "edited".into();
    assert_eq!(names(&h), want);
}

fn record(name: &str, kind: &str, priority: u32, more: &[(&str, &str)]) -> Vec<(String, String)> {
    let priority = priority.to_string();
    let head = [
        ("NAME", name),
        ("RULEKIND", kind),
        ("PRIORITY", priority.as_str()),
        ("ENABLED", "TRUE"),
    ];
    let scopes = [("SCOPE1EXPRESSION", "All"), ("SCOPE2EXPRESSION", "All")];
    let all = head.iter().chain(&scopes).chain(more);
    all.map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The rule `name` of the window: its edit still waits, and it is the rule of that name on the present board.
fn waits_on(h: &App, name: &str, comment: &str) {
    let w = h.state().rules_editor.as_ref().expect("the window stays");
    let rule = w.rules.iter().find(|r| r.name() == name);
    let rule = rule.unwrap_or_else(|| panic!("the rule {name} left the window"));
    let on_board = board(h)
        .rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == name);
    assert_eq!(rule.id, on_board.map(|r| r.id), "{name} names its own rule");
    let found = rule.raw.iter().find(|(k, _)| k == "COMMENT");
    assert_eq!(found.map(|(_, v)| v.as_str()), Some(comment));
    assert!(w.pending() && !w.stale(board(h)));
}

/// Apply makes the extra view rules of a changed rule again, behind all the others; the file has them next to their
/// rule. The rules behind it keep their place in the window, with the edit that waits.
#[test]
fn an_applied_rule_with_extra_views_does_not_take_the_others_out_of_the_rules_editor() {
    let mut h = harness("rules-views");
    let width = [
        ("MINLIMIT", "10mil"),
        ("PREFWIDTH", "10mil"),
        ("MAXLIMIT", "100mil"),
    ];
    edit(&mut h, |b| {
        b.add_rule_record(
            Some(10),
            record("Spokes", "PolygonConnect", 1, &[("CONNECTSTYLE", "Relief")]),
        );
        b.add_rule_record(Some(1), record("LaterWidth", "Width", 3, &width));
    });
    save(&mut h);
    h.state_mut().open_rules_editor(DOC);
    let w = h.state_mut().rules_editor.as_mut().unwrap();
    let key = w.rules.iter().find(|r| r.name() == "Spokes").unwrap().key;
    assert!(w.set_param(key, "COMMENT", "applied"));
    assert!(h.state_mut().rules_apply(true, false));
    let last = board(&h).rules().iter().last().unwrap();
    assert!(
        last.is_derived(),
        "a view rule is the last one, not {}",
        last.name
    );
    let w = h.state_mut().rules_editor.as_mut().unwrap();
    let key = w
        .rules
        .iter()
        .find(|r| r.name() == "LaterWidth")
        .unwrap()
        .key;
    assert!(w.set_param(key, "COMMENT", "waits"));
    delete_a_track(&mut h);
    save(&mut h);
    waits_on(&h, "LaterWidth", "waits");
    assert!(h.state_mut().rules_apply(true, true));
    let rule = board(&h)
        .rules()
        .iter()
        .find(|r| r.name == "LaterWidth")
        .unwrap();
    assert_eq!(rule.param("COMMENT"), Some("waits"));
    let spokes = board(&h)
        .rules()
        .iter()
        .find(|r| r.name == "Spokes" && !r.is_derived());
    assert_eq!(spokes.unwrap().param("COMMENT"), Some("applied"));
}

/// A new room rule is written in front of the rules the file had; they keep their place in the window.
#[test]
fn a_new_rule_written_in_front_does_not_take_the_others_out_of_the_rules_editor() {
    let mut h = harness("rules-front");
    h.state_mut().open_rules_editor(DOC);
    let room = record(
        "Room1",
        "RoomDefinition",
        1,
        &[("DEFINEDBYLOGICALDOCUMENT", "TRUE")],
    );
    edit(&mut h, |b| b.add_rule_record(Some(14), room));
    let w = h.state_mut().rules_editor.as_mut().unwrap();
    let rule = w
        .rules
        .iter()
        .find(|r| r.ty == tr_model::RuleType::Clearance)
        .unwrap();
    let (key, name) = (rule.key, rule.name().to_string());
    assert!(w.set_param(key, "COMMENT", "waits"));
    let last = |h: &App| board(h).rules().iter().last().map(|r| r.name.clone());
    assert_eq!(last(&h).as_deref(), Some("Room1"));
    save(&mut h);
    assert_ne!(
        last(&h).as_deref(),
        Some("Room1"),
        "the file has the new rule further up"
    );
    let w = h.state().rules_editor.as_ref().expect("the window stays");
    let rule = w
        .rules
        .iter()
        .find(|r| r.name() == name)
        .expect("the rule stays in the window");
    let on_board = board(&h)
        .rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == name);
    assert_eq!(rule.id, on_board.map(|r| r.id));
    let found = rule.raw.iter().find(|(k, _)| k == "COMMENT");
    assert_eq!(found.map(|(_, v)| v.as_str()), Some("waits"));
    assert!(w.pending());
}
