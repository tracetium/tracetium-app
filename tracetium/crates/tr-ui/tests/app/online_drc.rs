//! Q-041 phase 7 (spec §4.3): the online design rule check behind Tools › PCB Preferences › Online DRC.
//! Off by default – nothing is checked by itself (D-049). On: a committed board edit that makes a violation adds one
//! `[Online DRC]` row to Messages and one marker to the board, undo removes both; the batch check's rows and the
//! online rows live side by side; only the types ticked Online are looked at; the "slow" offer switches it off.
//! Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{DrcList, RuleType};
use tr_ui::online_drc::TAG;
use tr_ui::{violations, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-online-drc-{tag}-{}-{:?}",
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
    h.run();
    h
}

fn online_rows(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .messages
        .iter()
        .filter(|m| m.starts_with(TAG))
        .cloned()
        .collect()
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

/// The sample board's one free track (net SIG).
fn track(h: &mut Harness<'static, TracetiumApp>) -> tr_model::ObjectId {
    editor(h).board.tracks().iter().next().unwrap().id.into()
}

/// The move that puts the track's end 0.094 mm beside the pad P1 of net DP_P (clearance rule 0.254 mm).
fn into_violation() -> Point {
    Point::new(mm(-9.0), mm(-7.0))
}

fn switch_on(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("PCB Preferences ⏵").click();
    h.run();
    h.get_by_label("Online DRC").click();
    // From here a big board's first check may still be running on the worker; its spinner keeps repainting, so these
    // frames must not demand a quiet UI (the worker test waits for the job itself). Windows CI 45927056883 hit it.
    let _ = h.try_run();
    h.key_press(egui::Key::Escape);
    let _ = h.try_run();
    h.key_press(egui::Key::Escape);
    let _ = h.try_run();
    let _ = h.try_run();
}

#[test]
fn off_by_default_nothing_is_checked() {
    let mut h = harness("off");
    assert!(
        !h.state().online_drc(),
        "the switch is off unless the user ticks it"
    );
    let t = track(&mut h);
    editor(&mut h).move_by(&[t], into_violation(), "Move");
    h.run();
    h.run();
    assert!(h.state().online_board(DOC).is_none(), "no online state");
    assert!(online_rows(&h).is_empty(), "{:?}", h.state().messages);
    assert_eq!(violations::painted(&h.ctx, DOC), 0, "no marker");
    assert!(
        h.query_by_label_contains("Online DRC:").is_none(),
        "nothing in the status bar"
    );
}

/// Q-434: an object outside the coordinate range is not checked, and a row says so as long as it is there.
#[test]
fn an_object_outside_the_coordinate_range_is_said() {
    let mut h = harness("range");
    switch_on(&mut h);
    assert!(online_rows(&h).is_empty());
    let t = track(&mut h);
    editor(&mut h).move_by(&[t], Point::new(mm(10_000.0), 0), "Move");
    h.run();
    h.run();
    let said = "[Online DRC] Demo.PcbDoc: 1 track(s) left out – a place, size or angle is outside the coordinate range";
    assert_eq!(online_rows(&h), [said]);
    editor(&mut h).undo();
    h.run();
    h.run();
    assert!(online_rows(&h).is_empty());
}

#[test]
fn a_move_into_a_violation_adds_one_row_and_one_marker_and_undo_removes_both() {
    let mut h = harness("on");
    switch_on(&mut h);
    assert!(
        h.state().online_drc(),
        "Tools › PCB Preferences › Online DRC ticks the switch"
    );
    let ob = h
        .state()
        .online_board(DOC)
        .expect("the loaded board is checked");
    assert_eq!(ob.state.len(), 0, "the sample board keeps its online rules");
    assert!(
        !ob.state.types().contains(&RuleType::UnRoutedNet),
        "Un-Routed Net is a batch check"
    );
    assert!(online_rows(&h).is_empty());
    h.get_by_label("Online DRC: no violations");

    // the committed edit: one row, one marker
    let t = track(&mut h);
    let lines_before = h.state().messages.len();
    editor(&mut h).move_by(&[t], into_violation(), "Move");
    h.run();
    h.run();
    let rows = online_rows(&h);
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert!(
        rows[0].starts_with("[Online DRC] [Clearance] 0.094 mm < 0.254 mm between Track (SIG) and Pad P1 (DP_P) on Top Layer at ("),
        "{}",
        rows[0]
    );
    assert_eq!(
        h.state().messages.len(),
        lines_before + 1,
        "nothing else was written"
    );
    assert_eq!(violations::painted(&h.ctx, DOC), 1, "one marker");
    h.get_by_label("Online DRC: 1 violation");
    {
        let ob = h.state().online_board(DOC).unwrap();
        assert!(
            ob.last_rebuild.is_none(),
            "a move is an update, not a rebuild"
        );
        assert_eq!(ob.listed.len(), 1);
    }
    // the row jumps like a batch row
    let line = h
        .state()
        .messages
        .iter()
        .position(|m| m.starts_with(TAG))
        .unwrap();
    assert!(h.state().message_target(line).is_some());
    assert!(h.state_mut().message_jump(line));
    h.run();
    let f = tr_ui::messages::focus(&h.ctx).expect("jump focus");
    assert_eq!(f.doc, DOC);
    tr_ui::messages::set_focus(&h.ctx, None);

    // undo removes both, redo brings both back
    assert!(editor(&mut h).undo());
    h.run();
    h.run();
    assert!(online_rows(&h).is_empty(), "{:?}", online_rows(&h));
    assert_eq!(violations::painted(&h.ctx, DOC), 0);
    h.get_by_label("Online DRC: no violations");
    assert!(editor(&mut h).redo());
    h.run();
    h.run();
    assert_eq!(online_rows(&h).len(), 1);
    assert_eq!(violations::painted(&h.ctx, DOC), 1);

    // the batch check rewrites Messages: its rows come first, the online row is back at the end; a place both
    // lists name has one marker
    h.state_mut().design_rule_check(DOC);
    h.run();
    h.run();
    let m = h.state().messages.clone();
    assert!(
        m[0].starts_with("Design Rule Check Demo.PcbDoc: 1 clearance"),
        "{}",
        m[0]
    );
    assert_eq!(online_rows(&h).len(), 1);
    assert!(m.last().unwrap().starts_with(TAG), "{m:#?}");
    let batch_rows = m
        .iter()
        .filter(|l| {
            l.starts_with('[')
                && !l.starts_with(TAG)
                && !l.starts_with("[Info]")
                && !l.starts_with("[Warning]")
        })
        .count();
    {
        // (the jump above zoomed in, so not every marker is inside the view: count the marker points)
        let p = h.state().project.as_ref().unwrap();
        let pts = violations::all_marker_points(
            p.drc.get(DOC),
            p.online.get(DOC).map(|o| o.listed.as_slice()),
            &|_| true,
        );
        assert_eq!(
            pts.len(),
            batch_rows,
            "the clearance place is marked once: {m:#?}"
        );
        assert_eq!(batch_rows, 5);
    }
    assert!(h.state_mut().reset_error_markers(DOC));
    h.run();
    h.run();
    assert_eq!(
        online_rows(&h).len(),
        1,
        "the online row stays: it is the board's state now"
    );
    assert_eq!(h.state().messages.len(), 1, "{:?}", h.state().messages);
    assert_eq!(violations::painted(&h.ctx, DOC), 1);

    // Clearance unticked in the Online column (one undo step of the board): the row leaves
    let mut o = editor(&mut h).board.drc_options().clone();
    assert_eq!(o.ticked(DrcList::Online, &RuleType::Clearance), Some(true));
    assert!(o.set_ticked(DrcList::Online, &RuleType::Clearance, false));
    assert!(h.state_mut().set_drc_options(DOC, o));
    h.run();
    h.run();
    assert!(online_rows(&h).is_empty());
    assert!(!h
        .state()
        .online_board(DOC)
        .unwrap()
        .state
        .types()
        .contains(&RuleType::Clearance));
    assert!(editor(&mut h).undo());
    h.run();
    h.run();
    assert_eq!(online_rows(&h).len(), 1);

    // switched off: rows, markers and the state are gone; the placement defaults carry the switch
    h.state_mut().set_online_drc(false);
    h.run();
    h.run();
    assert!(online_rows(&h).is_empty());
    assert_eq!(violations::painted(&h.ctx, DOC), 0);
    assert!(h.state().online_board(DOC).is_none());
    assert!(!h.state().place_defaults().board.online_drc);
    h.state_mut().set_online_drc(true);
    assert!(
        h.state().place_defaults().board.online_drc,
        "stored with the placement defaults"
    );
}

#[test]
fn slow_updates_offer_to_switch_off() {
    let mut h = harness("slow");
    h.state_mut().set_online_drc(true);
    h.run();
    h.run();
    assert!(h
        .query_by_label("Online DRC is slow – switch off")
        .is_none());
    // three updates in a row above 50 ms (set here: the sample board updates in microseconds)
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .online
        .get_mut(DOC)
        .unwrap()
        .slow = tr_ui::online_drc::SLOW_RUNS;
    h.run();
    h.get_by_label("Online DRC is slow – switch off").click();
    h.run();
    h.run();
    assert!(!h.state().online_drc());
    assert!(h.state().online_board(DOC).is_none());
    assert!(h
        .query_by_label("Online DRC is slow – switch off")
        .is_none());
    // a fast update resets the count
    h.state_mut().set_online_drc(true);
    h.run();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .online
        .get_mut(DOC)
        .unwrap()
        .slow = 2;
    let t = track(&mut h);
    editor(&mut h).move_by(&[t], Point::new(mm(0.1), 0), "Move");
    h.run();
    assert_eq!(h.state().online_board(DOC).unwrap().slow, 0);
}

/// Q-074: on a large board the first check and every rebuild run on a worker thread (here forced on the sample
/// board with `online_worker_min = 0`): the list arrives a few frames later, an ordinary move is still an update
/// on the UI thread, a pour edit (a rebuild) goes to the worker and its result equals a fresh check.
#[test]
fn large_boards_are_checked_on_a_worker_thread() {
    let mut h = harness("worker");
    h.state_mut().project.as_mut().unwrap().online_worker_min = 0;
    switch_on(&mut h);
    let wait = |h: &mut Harness<'static, TracetiumApp>| {
        for _ in 0..400 {
            if h.state().project.as_ref().unwrap().online_jobs.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.step();
        }
        h.run();
        assert!(
            h.state().project.as_ref().unwrap().online_jobs.is_empty(),
            "the worker finished"
        );
    };
    wait(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().online_jobs_started,
        1,
        "the first check ran on the worker"
    );
    let ob = h.state().online_board(DOC).expect("the result arrived");
    assert_eq!(ob.state.len(), 0);
    assert!(ob.last_rebuild.is_none());
    h.get_by_label("Online DRC: no violations");

    // an ordinary move: an update on the UI thread, no worker
    let t = track(&mut h);
    editor(&mut h).move_by(&[t], into_violation(), "Move");
    h.run();
    h.run();
    assert_eq!(online_rows(&h).len(), 1, "{:?}", online_rows(&h));
    assert_eq!(h.state().project.as_ref().unwrap().online_jobs_started, 1);

    // a pour edit needs the whole board: the worker rebuilds, the result equals a fresh check
    let poly: tr_model::ObjectId = editor(&mut h)
        .board
        .polygons()
        .iter()
        .next()
        .expect("the sample has a pour")
        .id
        .into();
    editor(&mut h).move_by(&[poly], Point::new(mm(0.01), 0), "Move");
    h.step();
    wait(&mut h);
    assert_eq!(h.state().project.as_ref().unwrap().online_jobs_started, 2);
    let board = editor(&mut h).board.clone();
    let types = tr_check::online_types_of(&board);
    let fresh = tr_check::OnlineState::new(&board, &types).len();
    let ob = h.state().online_board(DOC).unwrap();
    assert_eq!(ob.last_rebuild, Some("a polygon pour changed"));
    assert_eq!(ob.state.len(), fresh);
    assert_eq!(
        ob.revision,
        h.state()
            .project
            .as_ref()
            .unwrap()
            .boards
            .get(DOC)
            .unwrap()
            .as_ref()
            .unwrap()
            .ed
            .revision
    );
}
