//! QUEUE Q-215 ph4 step (b) (spec docs/features Q-215 §5.6, §5.7, §7d): Check Assembly of the multi-board assembly
//! document – on command only (the tab's button, Assembly › Check Assembly), one Messages row per finding whose
//! jump selects the row of the assembly the finding is about – and the System Nets list (View › System Nets, the
//! tab's tick box). Synthetic board files only; they are read, never written.
use super::assembly_connect::{board_project, disabled, harness, temp, Fp};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::assembly_check::Target as Row;
use tr_ui::messages::{self, Severity, Target};
use tr_ui::{AssemblyCommandKind, TracetiumApp};

/// Board "Main": connectors J1 (VIN, GND, SIG) and J2 (GND).
fn main_board(dir: &Path) -> PathBuf {
    board_project(
        dir,
        "Main",
        &[
            Fp {
                designator: "J1",
                key: Some("/a1"),
                system: true,
                pins: &[("1", "VIN"), ("2", "GND"), ("3", "SIG")],
            },
            Fp {
                designator: "J2",
                key: Some("/a2"),
                system: true,
                pins: &[("1", "GND")],
            },
        ],
    )
}

/// Board "Psu": connectors J3 (5V, 0V, SIG_IN) and J4 (0V).
fn psu_board(dir: &Path) -> PathBuf {
    board_project(
        dir,
        "Psu",
        &[
            Fp {
                designator: "J3",
                key: Some("/b3"),
                system: true,
                pins: &[("1", "5V"), ("2", "0V"), ("3", "SIG_IN")],
            },
            Fp {
                designator: "J4",
                key: Some("/b4"),
                system: true,
                pins: &[("1", "0V")],
            },
        ],
    )
}

/// An assembly "Sys" of Main (MB1) and Psu (MB2) with their four connectors imported. Returns the app, the key of
/// the assembly and the Psu project file.
fn two_boards(tag: &str) -> (TracetiumApp, String, PathBuf) {
    let dir = temp(tag);
    let main = main_board(&dir.join("boards"));
    let psu = psu_board(&dir.join("boards"));
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    assert_eq!(app.assembly_add_board(&k, &main, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &psu, None).unwrap(), "MB2");
    app.open_import_connectors(&k);
    assert_eq!(app.assembly_import_ticked().unwrap(), 4);
    (app, k, psu)
}

/// Connect Direct on the connectors shown as `a` and `b`.
fn connect(app: &mut TracetiumApp, k: &str, a: &str, b: &str) {
    let d = app.assembly_docs.get_mut(k).unwrap();
    let (ia, ib) = (
        d.connector_by_name(a).unwrap(),
        d.connector_by_name(b).unwrap(),
    );
    d.select_connector(ia, false);
    d.select_connector(ib, true);
    assert!(app.assembly_command(k, AssemblyCommandKind::ConnectDirect));
}

/// The Messages line index of the line with exactly this text.
fn line(app: &TracetiumApp, text: &str) -> usize {
    app.messages
        .iter()
        .position(|m| m == text)
        .unwrap_or_else(|| panic!("no Messages line {text:?} in {:#?}", app.messages))
}

#[test]
fn check_assembly_writes_one_messages_row_per_finding_and_each_row_selects_its_row() {
    let (mut app, k, _) = two_boards("check");
    connect(&mut app, &k, "MB1:J1", "MB2:J3");
    connect(&mut app, &k, "MB1:J2", "MB2:J4");
    let j1j3 = app.assembly_docs[&k]
        .connection_by_name("MB1:J1 – MB2:J3")
        .unwrap();
    // pin 2 of MB1:J1 goes to pin 1 of MB2:J3 too: that pin is in two pairs, and VIN meets GND
    app.assembly_docs
        .get_mut(&k)
        .unwrap()
        .set_pair(j1j3, "2", Some("2"), Some("1"))
        .unwrap();
    let mut h = harness(app);

    // nothing is checked by itself (D-049): no check line yet, the tab says so
    assert!(!h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Check Assembly")));
    assert!(h.state().assembly_docs[&k].last_check.is_none());
    assert!(h.query_by_label("Not checked yet").is_some());

    // the button of the tab
    h.get_by_label("Check Assembly").click();
    h.run_steps(10);
    assert_eq!(
        h.state().messages,
        vec![
            "Check Assembly Sys.TrMbd: 3 errors, 4 info – 2 boards, 2 connections, 2 system nets",
            "[Error] MB1:J1 – MB2:J3: pin 1 of MB2:J3 is in 2 pairs",
            "[Info] MB1:J1 – MB2:J3: pair 1-1: net names differ (VIN / 5V)",
            "[Info] MB1:J1 – MB2:J3: pair 2-1: net names differ (GND / 5V)",
            "[Info] MB1:J1 – MB2:J3: pair 3-3: net names differ (SIG / SIG_IN)",
            "[Info] MB1:J2 – MB2:J4: pair 1-1: net names differ (GND / 0V)",
            "[Error] system net MB1:GND joins GND and VIN of MB1",
            "[Error] system net MB1:GND joins 0V and 5V of MB2",
        ]
    );
    // the Messages columns: severity, a code of the check, its source and the assembly as the document
    let rows = messages::rows(&h.state().messages);
    assert_eq!(rows[0].source, "Assembly");
    assert_eq!(rows[0].document, "Sys.TrMbd");
    let seen: Vec<(Severity, &str, &str, &str)> = rows[1..]
        .iter()
        .map(|r| {
            (
                r.severity,
                r.code.as_str(),
                r.source.as_str(),
                r.document.as_str(),
            )
        })
        .collect();
    let row = |s, code| (s, code, "Assembly", "Sys.TrMbd");
    assert_eq!(
        seen,
        vec![
            row(Severity::Error, "ASM-001"),
            row(Severity::Info, "ASM-002"),
            row(Severity::Info, "ASM-003"),
            row(Severity::Info, "ASM-004"),
            row(Severity::Info, "ASM-005"),
            row(Severity::Error, "ASM-006"),
            row(Severity::Error, "ASM-007"),
        ]
    );
    // every finding row has a link into the assembly, the summary line has none
    assert!(h.state().message_target(0).is_none());
    for i in 1..8 {
        assert!(
            matches!(h.state().message_target(i), Some(Target::Assembly { key, .. }) if *key == k),
            "line {i}"
        );
    }
    // the tab shows the result where the user pressed the button
    assert!(h.query_by_label("Last check: 3 errors, 4 info").is_some());
    assert!(h.state().assembly_docs[&k].check_is_current());
    assert!(h.query_by_label_contains("check again").is_none());

    // the link of a connection finding selects the connection
    {
        let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
        let mb1 = d.board_by_designator("MB1").unwrap();
        d.select_board(mb1);
    }
    let i = line(
        h.state(),
        "[Error] MB1:J1 – MB2:J3: pin 1 of MB2:J3 is in 2 pairs",
    );
    assert!(h.state_mut().message_jump(i));
    h.run_steps(5);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.sel_connection, Some(j1j3));
        assert_eq!(d.selected, None);
        assert_eq!(d.sel_pair, None);
    }
    assert_eq!(messages::state(&h.ctx).selected, Some(i));

    // the link of a pair finding selects the connection and marks the pair in its pin map
    let i = line(
        h.state(),
        "[Info] MB1:J1 – MB2:J3: pair 2-1: net names differ (GND / 5V)",
    );
    assert!(h.state_mut().message_jump(i));
    h.run_steps(5);
    assert_eq!(
        h.state().assembly_docs[&k].sel_pair,
        Some((j1j3, "2".to_string(), "1".to_string()))
    );
    assert!(h.query_by_label("Pin map of MB1:J1 – MB2:J3").is_some());
    // another row selected: the mark is gone
    h.get_by_label("MB1:J2 – MB2:J4").click();
    h.run_steps(5);
    assert_eq!(h.state().assembly_docs[&k].sel_pair, None);

    // the link of a system net finding shows the System Nets list with that net selected
    assert!(!h.state().assembly_docs[&k].show_system_nets);
    assert!(h.query_by_label("System Nets (2)").is_none());
    let i = line(
        h.state(),
        "[Error] system net MB1:GND joins 0V and 5V of MB2",
    );
    assert!(h.state_mut().message_jump(i));
    h.run_steps(5);
    {
        let d = &h.state().assembly_docs[&k];
        assert!(d.show_system_nets);
        assert_eq!(d.sel_system_net.as_deref(), Some("MB1:GND"));
        assert_eq!(d.sel_connection, None);
    }
    assert!(h.query_by_label("System Nets (2)").is_some());
    assert!(h
        .query_by_label("MB1:GND, MB1:VIN, MB2:0V, MB2:5V")
        .is_some());
    assert!(h.query_by_label("MB1:SIG, MB2:SIG_IN").is_some());
    // a click on another system net selects it
    h.get_by_label("System net MB1:SIG").click();
    h.run_steps(5);
    assert_eq!(
        h.state().assembly_docs[&k].sel_system_net.as_deref(),
        Some("MB1:SIG")
    );

    // the check changed nothing in the assembly: the last undo step is still the pin map change
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Change Pin Map MB1:J1 – MB2:J3")
    );

    // an edit after the check: the result is marked as old, and it is NOT run again by itself
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(5);
    assert!(!h.state().assembly_docs[&k].check_is_current());
    assert!(h.query_by_label_contains("check again").is_some());
    assert!(h.query_by_label("Last check: 3 errors, 4 info").is_some());
    assert_eq!(h.state().messages.len(), 8);
    // the list of system nets follows the edit (it is a view of the model): VIN and GND are apart again
    assert!(h.query_by_label("System Nets (3)").is_some());
    assert!(h.query_by_label("MB1:GND, MB2:0V").is_some());
    assert!(h.query_by_label("MB1:VIN, MB2:5V").is_some());

    // Assembly › Check Assembly is listed in the menu too (the same command as the button); a new run replaces
    // the old result
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    assert_eq!(
        h.query_all_by_label("Check Assembly").count(),
        2,
        "the button of the tab and the menu entry"
    );
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    h.state_mut().assembly_check(&k);
    h.run_steps(10);
    assert_eq!(
        h.state().messages,
        vec![
            "Check Assembly Sys.TrMbd: 4 info – 2 boards, 2 connections, 3 system nets",
            "[Info] MB1:J1 – MB2:J3: pair 1-1: net names differ (VIN / 5V)",
            "[Info] MB1:J1 – MB2:J3: pair 2-2: net names differ (GND / 0V)",
            "[Info] MB1:J1 – MB2:J3: pair 3-3: net names differ (SIG / SIG_IN)",
            "[Info] MB1:J2 – MB2:J4: pair 1-1: net names differ (GND / 0V)",
        ]
    );
    assert!(h.query_by_label("Last check: 4 info").is_some());
}

#[test]
fn a_finding_whose_row_is_gone_says_so_and_a_missing_board_is_found() {
    let (mut app, k, psu) = two_boards("gone");
    connect(&mut app, &k, "MB1:J2", "MB2:J4");
    app.assembly_check(&k).expect("open");
    let i = line(
        &app,
        "[Info] MB1:J2 – MB2:J4: pair 1-1: net names differ (GND / 0V)",
    );
    // the connection is removed after the check: its row cannot be shown
    assert!(app.assembly_command(&k, AssemblyCommandKind::Disconnect));
    let before = app.messages.len();
    assert!(!app.message_jump(i));
    assert_eq!(app.messages.len(), before + 1);
    assert_eq!(
        app.messages[before],
        "Sys.TrMbd: the row of this finding is not in the assembly any more – run Check Assembly again"
    );

    // the Psu project file disappears; Reload Boards reads again, then the check names the board entry
    let hidden = psu.with_extension("away");
    std::fs::rename(&psu, &hidden).unwrap();
    app.assembly_reload(&k);
    let report = app.assembly_check(&k).expect("open");
    assert_eq!(
        app.messages,
        vec![
            "Check Assembly Sys.TrMbd: 1 error – 2 boards, 0 connections, 0 system nets",
            "[Error] MB2: board project missing: ../boards/Psu.kicad_pro",
        ]
    );
    let mb2 = app.assembly_docs[&k].board_by_designator("MB2").unwrap();
    assert_eq!(report.findings[0].target, Row::Board(mb2));
    assert!(app.message_jump(1));
    assert_eq!(app.assembly_docs[&k].selected, Some(mb2));
    std::fs::rename(&hidden, &psu).unwrap();
}

#[test]
fn system_nets_from_the_view_menu_and_the_empty_list_offers_the_connection() {
    // no assembly is the active document: View › System Nets is listed, greyed with the reason
    let mut h: Harness<'static, TracetiumApp> = harness(TracetiumApp::new());
    h.get_by_label("View").click();
    h.run_steps(10);
    assert!(disabled(&h, "System Nets"));
    h.get_by_label("View").click();
    h.run_steps(10);

    let (app, k, _) = two_boards("nets");
    let mut h = harness(app);
    assert!(h.query_by_label("System Nets (0)").is_none());
    // an assembly is the active document: the entry of the View menu is enabled – it and the tick box of the tab
    // carry the same name and do the same thing
    h.get_by_label("View").click();
    h.run_steps(10);
    let entries: Vec<bool> = h
        .query_all_by_label("System Nets")
        .map(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).is_disabled())
        .collect();
    assert_eq!(entries, vec![false, false]);
    h.get_by_label("View").click();
    h.run_steps(10);
    assert!(!h.state().assembly_docs[&k].show_system_nets);
    assert!(h.state_mut().assembly_toggle_system_nets(&k));
    h.run_steps(10);

    // no connection yet: the empty list carries the button that fills it, greyed until two connectors are selected
    assert!(h.query_by_label("System Nets (0)").is_some());
    assert!(disabled(&h, "Connect Selected Connectors"));
    h.get_by_label("MB1:J1").click();
    h.run_steps(5);
    h.get_by_label("MB2:J3")
        .click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(5);
    assert!(!disabled(&h, "Connect Selected Connectors"));
    h.get_by_label("Connect Selected Connectors").click();
    h.run_steps(10);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.undo_label(), Some("Connect MB1:J1 – MB2:J3"));
        assert_eq!(d.connection_rows().len(), 1);
    }
    assert!(h.query_by_label("System Nets (3)").is_some());
    assert!(h.query_by_label("MB1:GND, MB2:0V").is_some());
    assert!(h.query_by_label("MB1:SIG, MB2:SIG_IN").is_some());
    assert!(h.query_by_label("MB1:VIN, MB2:5V").is_some());
    // the tick box of the tab hides the list again
    h.get_by_label("System Nets").click();
    h.run_steps(5);
    assert!(!h.state().assembly_docs[&k].show_system_nets);
    assert!(h.query_by_label("System Nets (3)").is_none());

    // an assembly without a board: both ways to the check are greyed with the reason
    let dir = temp("nets-empty");
    let mut app = TracetiumApp::new();
    app.new_assembly(&dir, "Empty").unwrap();
    let h = harness(app);
    assert!(disabled(&h, "Check Assembly"));
}
