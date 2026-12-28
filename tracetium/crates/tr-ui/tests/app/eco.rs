//! QUEUE Q-044 (P-sch-pcb-0001, P-sch-pcb-0054, P-sch-pcb-0122 forward half): Design › Update PCB Document – the
//! Engineering Change Order window on the sample project: the in-sync project says "no differences"; a part added to
//! the sheet gives an Add Component + Add Pin row; Enable / Space / dependants, Validate Changes, Execute Changes
//! (ONE undo step of the board), Only Show Errors, Report Changes, cross probe, save, reopen → in sync again; a
//! footprint no library has fails Validate with the libraries searched (KB-0061) and leaves no undo step.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchId;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    harness_at(std::env::temp_dir().join(format!("tr-ui-eco-{tag}-{}", std::process::id())))
}

fn harness_at(dir: std::path::PathBuf) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    harness_sized(dir, egui::vec2(1500.0, 950.0))
}

fn harness_sized(
    dir: std::path::PathBuf,
    size: egui::Vec2,
) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    let mut h = Harness::builder()
        .with_size(size)
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// A second resistor on the child sheet: a copy of R1 (with its footprint model) named `des`, moved so that the end
/// of its pin 2 sits on the end of the SIG wire at the port (5000, 2000) mil; pin 1 touches nothing.
pub(super) fn add_part(app: &mut TracetiumApp, des: &str, footprint: Option<&str>) -> SchId {
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    // R1 is the first object after the sheet record
    let r1 = ed
        .sheet
        .of_kind(tr_model::sch::SchKind::Component)
        .next()
        .unwrap()
        .id;
    let mut clip = ed.copy(&[r1]);
    tr_io_refeda::schdoc::fresh_unique_ids(&mut clip);
    let new = ed.paste(
        &clip,
        tr_model::Point::new(tr_model::mil(2000.0), tr_model::mil(-600.0)),
        "Paste",
    );
    let id = new[0];
    let children: Vec<(SchId, tr_model::sch::SchKind, Option<SchId>)> = ed
        .sheet
        .objects
        .iter()
        .filter(|o| !o.deleted)
        .map(|o| (o.id, o.kind, o.owner))
        .collect();
    for (cid, kind, owner) in &children {
        if *owner == Some(id) && *kind == tr_model::sch::SchKind::Designator {
            ed.modify(*cid, "Edit Text", |o| o.text = des.to_string());
        }
    }
    if let Some(fp) = footprint {
        // the model sits under the part's implementation list
        let lists: Vec<SchId> = children
            .iter()
            .filter(|(_, k, o)| *o == Some(id) && *k == tr_model::sch::SchKind::ImplementationList)
            .map(|(i, _, _)| *i)
            .collect();
        for (cid, kind, owner) in &children {
            if *kind == tr_model::sch::SchKind::Implementation
                && owner.is_some_and(|o| lists.contains(&o))
            {
                ed.modify(*cid, "Edit Model", |o| o.props.set("ModelName", fp));
            }
        }
    }
    id
}

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Update PCB Document Demo.PcbDoc").click();
    h.run();
}

fn info(h: &Harness<'static, TracetiumApp>) -> String {
    h.state()
        .eco
        .as_ref()
        .and_then(|w| w.info.clone())
        .unwrap_or_default()
}

fn undo_depth(h: &Harness<'static, TracetiumApp>) -> usize {
    let p = h.state().project.as_ref().unwrap();
    p.boards
        .get(BOARD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .ed
        .undo_depth()
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards
        .get(BOARD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .board()
        .clone()
}

#[test]
fn the_sample_project_is_in_sync_with_its_board() {
    let (mut h, dir) = harness("sync");
    open_window(&mut h);
    assert!(h.state().eco.is_none(), "no empty window");
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Update PCB Document Demo.PcbDoc: no differences")),
        "{:?}",
        h.state().messages
    );
    assert!(h
        .state()
        .toast
        .as_ref()
        .is_some_and(|t| t.text.contains("no differences")));
    // the key chord and the command palette entry reach the same command
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0));
    assert!(tr_ui::palette::PaletteCmd::ALL
        .iter()
        .any(|c| c.label() == "Design › Update PCB Document" && c.keys() == "D, U"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_part_is_listed_validated_executed_in_one_undo_step_saved_and_in_sync_again() {
    let (mut h, dir) = harness("flow");
    add_part(h.state_mut(), "R2", None);
    h.run();
    open_window(&mut h);
    let w = h.state().eco.as_ref().expect("the window is open");
    let rows: Vec<String> = w
        .list
        .changes
        .iter()
        .map(|c| format!("{} {}", c.kind.action(), c.kind.object()))
        .collect();
    // Q-054: the part also joins the component class of its sheet
    assert_eq!(
        rows,
        ["Add R2 (R0603)", "Add R2-2 to SIG", "Add R2 to Child"]
    );
    assert!(
        w.list.changes.iter().all(|c| c.enabled),
        "all enabled on open"
    );
    // grouped by kind with counts; the columns
    h.get_by_label("Add Components (1)");
    h.get_by_label("Add Pins To Nets (1)");
    h.get_by_label("Add Component Class Members (1)");
    for col in [
        "Enable",
        "Action",
        "Affected Object",
        "Affected Document",
        "Check",
        "Done",
        "Message",
    ] {
        h.get_by_label(col);
    }
    h.get_by_label("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled");
    let depth = undo_depth(&h);

    // select the component row, Space disables it: its pin row waits for it
    h.get_by_label("R2 (R0603)").click();
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    {
        let w = h.state().eco.as_ref().unwrap();
        assert!(!w.list.changes[0].enabled);
        assert_eq!(w.message(&w.list.changes[1]), "needs change #1");
    }
    h.get_by_label("3 changes: 0 will be executed, 2 wait for a disabled change, 1 disabled");
    // the pin row and the class member row both wait for the component row
    assert_eq!(h.query_all_by_label("needs change #1").count(), 2);
    // Validate with the row disabled: nothing to check
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(
        info(&h),
        "Validate Changes: 0 passed, 0 failed, 2 waiting for a disabled change, 1 disabled"
    );
    // the group's box enables every row of the kind again
    h.get_by_label("Add Components (1)").click();
    h.run();
    assert!(h.state().eco.as_ref().unwrap().list.changes[0].enabled);

    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 3 passed, 0 failed");
    assert_eq!(undo_depth(&h), depth, "Validate never changes the board");
    assert!(board(&h).component_by_designator("R2").is_none());

    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 3 done, 0 failed");
    assert_eq!(undo_depth(&h), depth + 1, "ONE undo step");
    let b = board(&h);
    let r2 = b.component_by_designator("R2").expect("R2 is on the board");
    assert_eq!(
        b.component_classes_of("R2").collect::<Vec<_>>(),
        ["Child"],
        "in the component class of its sheet (Q-054)"
    );
    assert_eq!(r2.footprint, "R0603");
    assert_eq!(r2.library, "Sample.PcbLib", "from the project's library");
    assert!(b.footprint_records(r2.id).is_some());
    let sig = b.net_by_name("SIG").unwrap().id;
    let pads: Vec<(String, Option<tr_model::NetId>)> =
        b.pads_of(r2.id).map(|p| (p.name.clone(), p.net)).collect();
    assert_eq!(
        pads,
        [("1".to_string(), None), ("2".to_string(), Some(sig))]
    );
    let outline = b.outline().bbox();
    assert!(
        b.pads_of(r2.id).all(|p| p.position.x > outline.max.x),
        "right of the board"
    );
    // the placed part is selected on the board; Messages has the summary
    {
        let p = h.state().project.as_ref().unwrap();
        assert_eq!(
            p.board_selection.get(BOARD).cloned().unwrap_or_default(),
            vec![tr_model::ObjectId::from(r2.id)]
        );
        assert!(h
            .state()
            .messages
            .iter()
            .any(|m| m.starts_with("Update PCB Document Demo.PcbDoc: 3 of 3 changes done")));
    }
    // executed rows cannot run again; Only Show Errors hides rows without an error
    assert!(h.state().eco.as_ref().unwrap().executed);
    h.get_by_label("Only Show Errors").click();
    h.run();
    assert!(h.state().eco.as_ref().unwrap().lines().is_empty());
    h.get_by_label("Only Show Errors").click();
    h.run();

    // Report Changes… lists every row
    h.get_by_label("Report Changes…").click();
    h.run();
    let report = dir
        .join("Project Outputs for Demo")
        .join("Change Order Report - Demo.html");
    let html = std::fs::read_to_string(&report).expect("report written");
    assert!(
        html.contains("R2 (R0603)") && html.contains("R2-2 to SIG"),
        "{html}"
    );
    assert!(html.contains("Done: 3 done, 0 failed"), "{html}");
    assert!(html.contains("R2 to Child"), "{html}");

    // cross probe: the component row goes to the part on the sheet
    assert!(h.state_mut().eco_probe(1));
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(CHILD));

    // Close: the board comes to the front
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().eco.is_none());
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));

    // undo removes everything at once, redo brings it back
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().undo());
    }
    h.run();
    assert!(board(&h).component_by_designator("R2").is_none());
    assert!(board(&h).pads().iter().all(|p| p.component.is_none()
        || p.component == board(&h).component_by_designator("R1").map(|c| c.id)));
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().redo());
    }
    h.run();
    assert!(board(&h).component_by_designator("R2").is_some());

    // save sheet and board, open the project again: in sync
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    let b = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
    let r2 = b.component_by_designator("R2").unwrap();
    assert_eq!(b.pads_of(r2.id).count(), 2);
    assert!(r2
        .source
        .as_ref()
        .is_some_and(|s| s.unique_id.starts_with("\\CHILDSHT\\")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_no_library_has_fails_validation_and_nothing_is_executed() {
    let (mut h, dir) = harness("nofp");
    add_part(h.state_mut(), "R2", Some("NOPE"));
    h.run();
    open_window(&mut h);
    let depth = undo_depth(&h);
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 0 passed, 3 failed");
    {
        let w = h.state().eco.as_ref().unwrap();
        // KB-0061: the message names the footprint and where it was looked for
        assert_eq!(
            w.message(&w.list.changes[0]),
            "footprint NOPE not found (looked in: Sample.PcbLib, Sample.IntLib, the board)"
        );
        // the pin of a component that cannot be placed says what it needs
        assert_eq!(w.message(&w.list.changes[1]), "needs change #1");
    }
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 0 done, 3 failed");
    assert_eq!(undo_depth(&h), depth, "nothing done: no undo step");
    assert!(board(&h).component_by_designator("R2").is_none());
    // Only Show Errors keeps all three rows
    h.get_by_label("Only Show Errors").click();
    h.run();
    assert_eq!(
        h.state().eco.as_ref().unwrap().lines().len(),
        6,
        "3 groups + 3 rows"
    );
    // Esc closes the window
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().eco.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_blocks_a_transfer_is_said_in_one_sentence() {
    let (mut h, dir) = harness("pre");
    // a part that is not annotated
    add_part(h.state_mut(), "R?", None);
    h.run();
    assert_eq!(h.state_mut().open_eco(BOARD), None);
    assert!(
        h.state()
            .messages
            .last()
            .is_some_and(|m| m.contains("1 part(s) are not annotated")),
        "{:?}",
        h.state().messages
    );
    assert!(h.state().eco.is_none());
    // a designator used twice
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().undo();
        p.editor(CHILD).unwrap().undo();
    }
    add_part(h.state_mut(), "R1", None);
    h.run();
    assert_eq!(h.state_mut().open_eco(BOARD), None);
    assert!(
        h.state()
            .messages
            .last()
            .is_some_and(|m| m.contains("designator(s) used by more than one part: R1")),
        "{:?}",
        h.state().messages
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_edited_behind_the_window_makes_the_list_stale() {
    let (mut h, dir) = harness("stale");
    add_part(h.state_mut(), "R2", None);
    h.run();
    open_window(&mut h);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(BOARD).unwrap().edit_with("Test Edit", |b| {
            b.net("OTHER");
        });
    }
    h.run();
    h.get_by_label(
        "The board changed since this list was made – close the window and run Update PCB Document again.",
    );
    assert_eq!(h.state_mut().eco_execute(), 0);
    assert!(board(&h).component_by_designator("R2").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-054: directives on the sheet bring a net class, a differential pair and its class to the board – in the
/// same change order as the parts and nets they stand on; one undo step; saved, reopened: in sync.
#[test]
fn directives_bring_a_net_class_a_differential_pair_and_its_class_to_the_board() {
    use tr_model::units::{mil, Point};
    let (mut h, dir) = harness("classes");
    // R2: pin 2 on SIG, pin 1 ends at (5000, 2800); R3 two inches right of it: pin 1 ends at (7000, 2800)
    add_part(h.state_mut(), "R2", None);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let r2 = ed
            .sheet
            .of_kind(tr_model::sch::SchKind::Component)
            .last()
            .unwrap()
            .id;
        let mut clip = ed.copy(&[r2]);
        tr_io_refeda::schdoc::fresh_unique_ids(&mut clip);
        let new = ed.paste(&clip, Point::new(mil(2000.0), 0), "Paste");
        let des = ed
            .sheet
            .children(new[0])
            .find(|o| o.kind == tr_model::sch::SchKind::Designator)
            .unwrap()
            .id;
        ed.modify(des, "Edit Text", |o| o.text = "R3".into());
        // the two halves of pair D on the free pin ends, each with its directive; a net class on the SIG wire
        let (a, b) = (
            Point::new(mil(5000.0), mil(2800.0)),
            Point::new(mil(7000.0), mil(2800.0)),
        );
        tr_ui::place::net_label(ed, a, "D_P");
        tr_ui::place::net_label(ed, b, "D_N");
        tr_ui::place::directive(ed, a, true, 0, "", "Fast").unwrap();
        tr_ui::place::directive(ed, b, true, 0, "", "").unwrap();
        tr_ui::place::directive(
            ed,
            Point::new(mil(4000.0), mil(2000.0)),
            false,
            0,
            "Signals",
            "",
        )
        .unwrap();
    }
    h.run();
    open_window(&mut h);
    let rows: Vec<String> = h
        .state()
        .eco
        .as_ref()
        .expect("the window is open")
        .list
        .changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect();
    assert_eq!(
        rows,
        [
            "Add Components: R2 (R0603)",
            "Add Components: R3 (R0603)",
            "Add Nets: D_N",
            "Add Nets: D_P",
            "Add Pins To Nets: R2-1 to D_P",
            "Add Pins To Nets: R2-2 to SIG",
            "Add Pins To Nets: R3-1 to D_N",
            "Add Component Class Members: R2 to Child",
            "Add Component Class Members: R3 to Child",
            "Add Net Classes: Signals",
            "Add Net Class Members: SIG to Signals",
            "Add Differential Pairs: D (D_P, D_N)",
            "Add Differential Pair Classes: Fast",
            "Add Differential Pair Class Members: D to Fast",
        ]
    );
    // (the grid draws only the rows on screen; the first groups are)
    h.get_by_label("Add Components (2)");
    h.get_by_label("Add Nets (2)");
    let depth = undo_depth(&h);
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 14 passed, 0 failed");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 14 done, 0 failed");
    assert_eq!(undo_depth(&h), depth + 1, "ONE undo step");
    let check = |b: &tr_model::Board| {
        let name = |n| b.net(n).unwrap().name.clone();
        let nc = b
            .net_classes()
            .iter()
            .find(|c| c.name == "Signals")
            .unwrap();
        assert_eq!(
            nc.nets.iter().map(|n| name(*n)).collect::<Vec<_>>(),
            ["SIG"]
        );
        let d = b.diff_pairs().iter().find(|p| p.name == "D").unwrap();
        assert_eq!(
            (name(d.positive), name(d.negative)),
            ("D_P".into(), "D_N".into())
        );
        let fast = b
            .diff_pair_classes()
            .iter()
            .find(|c| c.name == "Fast")
            .unwrap();
        assert_eq!(fast.members, ["D"]);
        assert_eq!(
            b.component_classes()
                .iter()
                .find(|c| c.name == "Child")
                .unwrap()
                .members,
            ["R1", "R2", "R3"]
        );
        // the board's own pair and class are untouched
        assert!(b.diff_pairs().iter().any(|p| p.name == "DP"));
        assert!(b
            .component_classes()
            .iter()
            .any(|c| c.name == "Passives" && c.members == ["R1"]));
    };
    check(&board(&h));
    // a class row probes the directive on the sheet
    let class_row = h
        .state()
        .eco
        .as_ref()
        .unwrap()
        .list
        .changes
        .iter()
        .find(|c| c.kind.object() == "Signals")
        .unwrap()
        .id;
    assert!(h.state_mut().eco_probe(class_row));
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(CHILD));
    h.get_by_label("Close").click();
    h.run();
    // undo takes everything back at once, redo brings it again
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().undo());
    }
    h.run();
    let b = board(&h);
    assert!(b.net_classes().iter().all(|c| c.name != "Signals"));
    assert!(b.diff_pairs().iter().all(|p| p.name != "D"));
    assert!(b.diff_pair_classes().iter().all(|c| c.name != "Fast"));
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().redo());
    }
    h.run();
    check(&board(&h));
    // saved and reopened: the same classes and pairs, and nothing left to transfer
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    check(p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board());
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-054 (KB-0312): half a differential pair makes no row – Messages and the window say why.
#[test]
fn half_a_pair_is_said_in_messages_and_makes_no_row() {
    use tr_model::units::{mil, Point};
    let (mut h, dir) = harness("halfpair");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        tr_ui::place::directive(ed, Point::new(mil(4000.0), mil(2000.0)), true, 0, "", "").unwrap();
    }
    h.run();
    open_window(&mut h);
    assert!(h.state().eco.is_none(), "nothing to transfer");
    let m = &h.state().messages;
    assert!(
        m.iter().any(|x| x.starts_with(
            "[Warning] Update PCB Document Demo.PcbDoc: net SIG carries a differential pair directive but has no partner"
        )),
        "{m:?}"
    );
    assert!(m
        .iter()
        .any(|x| x.starts_with("Update PCB Document Demo.PcbDoc: no differences")));
    // with a part to add the window opens and shows the same sentence above the grid
    add_part(h.state_mut(), "R2", None);
    h.run();
    open_window(&mut h);
    let w = h.state().eco.as_ref().expect("the window is open");
    assert_eq!(w.notes.len(), 1);
    assert!(w.notes[0].contains("has no partner"), "{:?}", w.notes);
    let _ = std::fs::remove_dir_all(&dir);
}

/// R1 of the sample sheet.
fn r1(h: &mut Harness<'static, TracetiumApp>) -> SchId {
    let p = h.state_mut().project.as_mut().unwrap();
    p.editor(CHILD)
        .unwrap()
        .sheet
        .of_kind(tr_model::sch::SchKind::Component)
        .next()
        .unwrap()
        .id
}

fn eco_rows(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .eco
        .as_ref()
        .expect("the window is open")
        .list
        .changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect()
}

/// QUEUE Q-054 phase 6 (acceptance 4 and 6): a new, a changed and a removed parameter of a part each give ONE
/// Change Component Parameters row; after Execute the board component's list is the sheet's; saved and reopened
/// the project is in sync.
#[test]
fn parameters_of_a_part_come_to_the_board_component_as_one_row() {
    let (mut h, dir) = harness("params");
    let part = r1(&mut h);
    let params = |h: &Harness<'static, TracetiumApp>| {
        board(h)
            .component_by_designator("R1")
            .unwrap()
            .user_parameters
            .clone()
    };
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.load_board(BOARD).is_ok());
    }
    assert_eq!(
        params(&h),
        Some(Vec::new()),
        "the sample keeps an empty list"
    );
    let add = |h: &mut Harness<'static, TracetiumApp>, name: &str, text: &str| {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let at = ed.sheet.get(part).unwrap().location;
        ed.add(
            tr_io_refeda::schdoc::new::parameter(part, at, name, text),
            "Add Parameter",
        );
    };
    let run = |h: &mut Harness<'static, TracetiumApp>, row: &str| {
        h.run();
        open_window(h);
        assert_eq!(eco_rows(h), [row]);
        h.get_by_label("Change Component Parameters (1)");
        h.get_by_label("Execute Changes").click();
        h.run();
        assert_eq!(info(h), "Execute Changes: 1 done, 0 failed");
        h.get_by_label("Close").click();
        h.run();
    };
    // new
    add(&mut h, "Tolerance", "1%");
    add(&mut h, "Rating", "0.1W");
    let depth = undo_depth(&h);
    run(
        &mut h,
        "Change Component Parameters: R1: 2 new (Tolerance, Rating)",
    );
    assert_eq!(undo_depth(&h), depth + 1, "ONE undo step");
    let l = |v: &[(&str, &str)]| -> Option<Vec<(String, String)>> {
        Some(
            v.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        )
    };
    assert_eq!(params(&h), l(&[("Tolerance", "1%"), ("Rating", "0.1W")]));
    // changed + removed
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let find = |ed: &tr_edit::SheetEditor, name: &str| {
            ed.sheet
                .children(part)
                .find(|o| !o.deleted && o.name == name)
                .unwrap()
                .id
        };
        let tol = find(ed, "Tolerance");
        ed.modify(tol, "Change Tolerance", |o| o.text = "5%".into());
        let rating = find(ed, "Rating");
        ed.delete(&[rating], "Remove Parameter");
    }
    run(
        &mut h,
        "Change Component Parameters: R1: 1 changed (Tolerance), 1 removed (Rating)",
    );
    assert_eq!(params(&h), l(&[("Tolerance", "5%")]));
    // undo gives the list of before back
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().undo());
    }
    h.run();
    assert_eq!(params(&h), l(&[("Tolerance", "1%"), ("Rating", "0.1W")]));
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().redo());
    }
    h.run();
    // saved and reopened: the list is in the board file and nothing is left to transfer
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    let b = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
    assert_eq!(
        b.component_by_designator("R1").unwrap().user_parameters,
        l(&[("Tolerance", "5%")])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-054 phase 6: a part the update adds is saved with the parameters of its sheet part, and Show
/// Differences lists a parameter difference as its own type (both ways since Q-117).
#[test]
fn an_added_part_brings_its_parameters_and_the_differences_window_names_the_type() {
    let (mut h, dir) = harness("paramsadd");
    let part = r1(&mut h);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let at = ed.sheet.get(part).unwrap().location;
        ed.add(
            tr_io_refeda::schdoc::new::parameter(part, at, "Tolerance", "1%"),
            "Add Parameter",
        );
    }
    // R2 = a copy of R1 (with its new parameter)
    add_part(h.state_mut(), "R2", None);
    h.run();
    assert!(h.state_mut().open_differences(BOARD).is_some());
    let d = h.state().differences.as_ref().unwrap().diffs.clone();
    h.state_mut().differences = None;
    let types: Vec<&str> = d.items.iter().map(|i| i.ty.title()).collect();
    assert!(types.contains(&"Different Parameters"), "{types:?}");
    let p = d
        .items
        .iter()
        .find(|i| i.ty == tr_conn::compare::DiffType::DifferentParameters)
        .unwrap();
    assert_eq!(p.design.as_deref(), Some("R1: 1 new (Tolerance)"));
    // Q-117: the way back exists too – the sheet would lose the parameter the board does not have
    assert_eq!(
        p.to_design.as_ref().map(|c| c.object()).as_deref(),
        Some("R1: 1 removed (Tolerance)")
    );
    open_window(&mut h);
    h.get_by_label("Execute Changes").click();
    h.run();
    assert!(info(&h).ends_with("0 failed"), "{}", info(&h));
    h.get_by_label("Close").click();
    h.run();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    let b = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
    for des in ["R1", "R2"] {
        assert_eq!(
            b.component_by_designator(des).unwrap().user_parameters,
            Some(vec![("Tolerance".to_string(), "1%".to_string())]),
            "{des}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-054 phase 7 (acceptance 8): Project › Project Options… – a sheet's Component Classes switched off gives
/// no class row, switched on again gives it; the project's own differential pair suffix is stored; Cancel and Esc
/// change nothing.
#[test]
fn project_options_switch_class_generation_and_store_pair_suffixes() {
    let (mut h, dir) = harness("projopts");
    let prj = dir.join("Demo.PrjPcb");
    let before = std::fs::read(&prj).unwrap();
    add_part(h.state_mut(), "R2", None);
    h.run();
    let open = |h: &mut Harness<'static, TracetiumApp>| {
        h.get_by_label("Project").click();
        h.run();
        h.get_by_label("Project Options…").click();
        h.run();
        assert!(h.state().project_options.is_some());
    };
    open(&mut h);
    h.get_by_label("Project Options – Demo.PrjPcb");
    h.get_by_label("No option changed");
    // the options this version does not act on are shown and cannot be switched (Q-117: the per-component net
    // classes are generated now and can be switched)
    assert!(!egui_kittest::kittest::NodeT::accesskit_node(
        &h.get_by_label("Generate Net Classes for Components")
    )
    .is_disabled());
    for (name, off) in [
        ("Generate Separate Net Classes for Bus Sections", false),
        ("Generate Net Classes for Named Signal Harnesses", false),
        ("Generate Rooms for Component Classes", true),
    ] {
        let node = h.get_by_label(name);
        let node = egui_kittest::kittest::NodeT::accesskit_node(&node);
        assert_eq!(node.is_disabled(), off, "{name}");
    }
    // two sheets (Top, Child): the second row is Child.SchDoc
    let boxes: Vec<_> = h.get_all_by_label("Component Classes").collect();
    assert_eq!(boxes.len(), 2);
    boxes[1].click();
    h.run();
    h.get_by_label("1 option changed – OK writes the project file");
    // Cancel: nothing is written
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().project_options.is_none());
    assert_eq!(std::fs::read(&prj).unwrap(), before);
    // again, with OK
    open(&mut h);
    let boxes: Vec<_> = h.get_all_by_label("Component Classes").collect();
    boxes[1].click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().project_options.is_none());
    assert_eq!(
        h.state().messages.last().map(String::as_str),
        Some("Project Options: stored in Demo.PrjPcb – Component Classes of Child.SchDoc off")
    );
    let text = String::from_utf8(std::fs::read(&prj).unwrap()).unwrap();
    assert!(
        text.contains("DocumentPath=Child.SchDoc\r\nClassGenCCAutoEnabled=0\r\n"),
        "{text}"
    );
    open_window(&mut h);
    assert_eq!(
        eco_rows(&h),
        [
            "Add Components: R2 (R0603)",
            "Add Pins To Nets: R2-2 to SIG"
        ],
        "no member row of the sheet's class"
    );
    h.get_by_label("Close").click();
    h.run();
    // switched on again, and a suffix pair on the Options tab
    open(&mut h);
    let boxes: Vec<_> = h.get_all_by_label("Component Classes").collect();
    boxes[1].click();
    h.run();
    h.get_by_label("Options").click();
    h.run();
    h.get_by_label("built in");
    {
        let w = h.state_mut().project_options.as_mut().unwrap();
        w.positive = "H".into();
        w.negative = "L".into();
    }
    h.run();
    h.get_by_label("Add Suffix Pair").click();
    h.run();
    h.get_by_label("_H");
    h.get_by_label("_L");
    h.get_by_label("2 options changed – OK writes the project file");
    h.get_by_label("OK").click();
    h.run();
    let text = String::from_utf8(std::fs::read(&prj).unwrap()).unwrap();
    assert!(
        text.contains("DocumentPath=Child.SchDoc\r\nClassGenCCAutoEnabled=1\r\n"),
        "{text}"
    );
    assert!(
        text.contains("[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n"),
        "{text}"
    );
    open_window(&mut h);
    assert_eq!(
        eco_rows(&h),
        [
            "Add Components: R2 (R0603)",
            "Add Pins To Nets: R2-2 to SIG",
            "Add Component Class Members: R2 to Child",
        ]
    );
    h.get_by_label("Close").click();
    h.run();
    // Esc closes the window without writing
    let stored = std::fs::read(&prj).unwrap();
    open(&mut h);
    h.get_by_label("Generate Net Classes").click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().project_options.is_none());
    assert_eq!(std::fs::read(&prj).unwrap(), stored);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------------------------
// QUEUE Q-096: Remove Component, Remove Net and Change Component Footprint are saved (PcbDoc writer v9); tests of
// the window's right-click menu, the Shift range and the cross probe to the board
// ---------------------------------------------------------------------------------------------------------------

/// Sheet objects of `kind` on the child sheet.
fn sheet_ids(app: &mut TracetiumApp, kind: tr_model::sch::SchKind) -> Vec<SchId> {
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    ed.sheet.of_kind(kind).map(|o| o.id).collect()
}

/// The footprint model of sheet part `part` becomes `fp` of library file `lib`.
fn set_footprint(app: &mut TracetiumApp, part: SchId, fp: &str, lib: &str) {
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let all: Vec<(SchId, tr_model::sch::SchKind, Option<SchId>)> = ed
        .sheet
        .objects
        .iter()
        .filter(|o| !o.deleted)
        .map(|o| (o.id, o.kind, o.owner))
        .collect();
    let lists: Vec<SchId> = all
        .iter()
        .filter(|(_, k, o)| *o == Some(part) && *k == tr_model::sch::SchKind::ImplementationList)
        .map(|(i, _, _)| *i)
        .collect();
    for (cid, kind, owner) in &all {
        if *kind == tr_model::sch::SchKind::Implementation
            && owner.is_some_and(|o| lists.contains(&o))
        {
            ed.modify(*cid, "Edit Model", |o| {
                o.props.set("ModelName", fp);
                o.props.set("ModelDatafileEntity0", lib);
            });
        }
    }
}

fn streams_of(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut c = cfb::open(path).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut v = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut v).unwrap();
            (n, v)
        })
        .collect()
}

/// The sample with a second part R2 transferred to the board and both documents saved.
fn with_r2(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf, SchId) {
    let (mut h, dir) = harness(tag);
    let r2 = add_part(h.state_mut(), "R2", None);
    h.run();
    open_window(&mut h);
    h.get_by_label("Execute Changes").click();
    h.run();
    h.get_by_label("Close").click();
    h.run();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap();
    }
    h.state_mut().open_document(CHILD);
    h.run();
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0), "in sync with R2");
    (h, dir, r2)
}

fn eco_state(h: &Harness<'static, TracetiumApp>) -> Vec<(String, bool, Option<bool>)> {
    h.state()
        .eco
        .as_ref()
        .expect("the window is open")
        .list
        .changes
        .iter()
        .map(|c| {
            (
                c.kind.object(),
                c.enabled,
                c.check.as_ref().map(|r| r.is_ok()),
            )
        })
        .collect()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(BOARD)
        .cloned()
        .unwrap_or_default()
}

/// Acceptance 1–5 of Q-096 in the window: a part deleted on the sheet, a net that lost its last pin and a changed
/// footprint model pass Validate, Execute is ONE undo step, a board saved after Undo has the streams it had, after
/// Redo it is saved and the reopened project is in sync.
#[test]
fn a_removed_part_a_net_without_pins_and_a_changed_footprint_are_executed_saved_and_in_sync() {
    let (mut h, dir, r2) = with_r2("q096flow");
    let file = dir.join(BOARD);
    let saved = streams_of(&file);
    let before = board(&h);
    let wires = sheet_ids(h.state_mut(), tr_model::sch::SchKind::Wire);
    let r1 = r1(&mut h);
    set_footprint(h.state_mut(), r1, "R0805", "Sample0805.PcbLib");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        ed.delete(&[r2], "Delete");
        ed.delete(&wires, "Delete");
    }
    h.run();
    open_window(&mut h);
    assert_eq!(
        eco_rows(&h),
        [
            "Change Component Footprints: R1: R0603 -> R0805",
            "Remove Pins From Nets: R1-1 from GND",
            "Remove Pins From Nets: R1-2 from SIG",
            "Remove Pins From Nets: R2-2 from SIG",
            "Remove Component Class Members: R2 from Child",
            "Remove Nets: SIG (2 free primitives lose their net)",
            "Remove Components: R2",
        ]
    );
    let depth = undo_depth(&h);
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 7 passed, 0 failed");
    assert_eq!(undo_depth(&h), depth);
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 7 done, 0 failed");
    assert_eq!(undo_depth(&h), depth + 1, "ONE undo step");
    let b = board(&h);
    assert!(b.component_by_designator("R2").is_none());
    assert!(b.net_by_name("SIG").is_none());
    let new = b.component_by_designator("R1").unwrap().clone();
    let old = before.component_by_designator("R1").unwrap().clone();
    assert_eq!(new.footprint, "R0805");
    assert_eq!(
        (new.position, new.rotation, new.side, &new.comment),
        (old.position, old.rotation, old.side, &old.comment)
    );
    // the copper of the removed net stays, without a net
    assert_eq!(b.tracks().len(), before.tracks().len());
    assert_eq!(b.vias().len(), before.vias().len());
    assert!(b.vias().iter().all(|v| v.net.is_none()));
    h.get_by_label("Close").click();
    h.run();

    // Undo takes all of it back in one step; the board saved then has every stream it had
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().undo());
        p.save_board(BOARD).unwrap();
    }
    h.run();
    assert_eq!(streams_of(&file), saved, "stream-identical after Undo");
    assert!(board(&h).component_by_designator("R2").is_some());
    // Redo, save sheet and board, open the project again: in sync
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(BOARD).unwrap().redo());
        let m = p.save_board(BOARD).unwrap();
        assert!(m.contains("deleted"), "{m}");
        p.save(CHILD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    let b = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
    assert!(b.component_by_designator("R2").is_none());
    assert!(b.net_by_name("SIG").is_none());
    let r1b = b.component_by_designator("R1").unwrap();
    assert_eq!(r1b.footprint, "R0805");
    assert_eq!(r1b.library, "Sample0805.PcbLib");
    assert_eq!(b.pads_of(r1b.id).count(), 2);
    assert_eq!(b.components().len(), before.components().len() - 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A board file with a stream the removal pass does not know: the rows that remove fail Validate by the NAME of
/// that stream; rows that only add still pass.
#[test]
fn a_board_file_that_cannot_lose_records_fails_validate_by_the_name_of_its_stream() {
    use std::io::Write;
    let (mut h, dir, r2) = with_r2("q096refuse");
    {
        let mut c = cfb::open_rw(dir.join(BOARD)).unwrap();
        c.create_storage("/Mystery6").unwrap();
        c.create_stream("/Mystery6/Data")
            .unwrap()
            .write_all(&[1, 2, 3])
            .unwrap();
        c.flush().unwrap();
    }
    add_part(h.state_mut(), "R3", None);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().delete(&[r2], "Delete");
    }
    h.run();
    open_window(&mut h);
    h.get_by_label("Validate Changes").click();
    h.run();
    let w = h.state().eco.as_ref().unwrap();
    let mut failed = 0;
    for c in &w.list.changes {
        let removes = matches!(c.kind, tr_conn::sync::ChangeKind::RemoveComponent { .. });
        match (&c.check, removes) {
            (Some(Err(m)), true) => {
                failed += 1;
                assert!(
                    m.contains("cannot be saved in this version")
                        && m.contains("stream Mystery6 is not known")
                        && m.contains("nothing can be removed from this file yet"),
                    "{m}"
                );
            }
            (Some(Ok(())), false) => {}
            other => panic!("{:?}: {other:?}", c.kind.object()),
        }
    }
    assert_eq!(failed, 1);
    assert!(
        w.list.changes.iter().any(|c| matches!(
            c.kind,
            tr_conn::sync::ChangeKind::AddComponent { .. }
        ) && c.check == Some(Ok(()))),
        "a row that only adds passes"
    );
    assert!(info(&h).ends_with("1 failed"), "{}", info(&h));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec Q-096 §3.6: every entry of the right-click menu of a row once.
#[test]
fn the_right_click_menu_of_a_row_does_what_its_entries_say() {
    let (mut h, dir, r2) = with_r2("q096menu");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().delete(&[r2], "Delete");
    }
    h.run();
    open_window(&mut h);
    assert_eq!(
        eco_rows(&h),
        [
            "Remove Pins From Nets: R2-2 from SIG",
            "Remove Component Class Members: R2 from Child",
            "Remove Components: R2",
        ]
    );
    let enabled = |h: &Harness<'static, TracetiumApp>| -> Vec<bool> {
        eco_state(h).iter().map(|r| r.1).collect()
    };
    let menu = |h: &mut Harness<'static, TracetiumApp>, row: &str, entry: &str| {
        h.get_by_label(row).click_secondary();
        h.run();
        // (the window has buttons with the names of two entries: the menu's is the later one)
        h.get_all_by_label(entry).last().unwrap().click();
        h.run();
    };
    menu(&mut h, "R2", "Disable All");
    assert_eq!(enabled(&h), [false, false, false]);
    menu(&mut h, "R2", "Enable All");
    assert_eq!(enabled(&h), [true, true, true]);
    // a row that is not in the selection: the entry means that row
    menu(&mut h, "R2 from Child", "Disable Selected");
    assert_eq!(enabled(&h), [true, false, true]);
    menu(&mut h, "R2 from Child", "Enable Selected");
    assert_eq!(enabled(&h), [true, true, true]);
    // a row of the selection: the entry means the selection
    h.get_by_label("R2-2 from SIG").click();
    h.run();
    h.get_by_label("R2 from Child")
        .click_modifiers(egui::Modifiers::COMMAND);
    h.run();
    menu(&mut h, "R2-2 from SIG", "Disable Selected");
    assert_eq!(enabled(&h), [false, false, true]);
    menu(&mut h, "R2-2 from SIG", "Enable Selected");
    menu(&mut h, "R2-2 from SIG", "Disable All of Same Kind");
    assert_eq!(enabled(&h), [false, true, true]);
    menu(&mut h, "R2-2 from SIG", "Enable All of Same Kind");
    assert_eq!(enabled(&h), [true, true, true]);
    // Invert Selection: rows 1 and 2 were selected → row 3 is
    menu(&mut h, "R2", "Invert Selection");
    let ids: Vec<u32> = h
        .state()
        .eco
        .as_ref()
        .unwrap()
        .list
        .changes
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(
        h.state()
            .eco
            .as_ref()
            .unwrap()
            .selected
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [ids[2]]
    );
    // Contract All hides every row, Expand All shows them again
    menu(&mut h, "R2", "Contract All");
    {
        let w = h.state().eco.as_ref().unwrap();
        assert_eq!(w.lines().len(), 3);
        assert!(w
            .lines()
            .iter()
            .all(|l| matches!(l, tr_ui::eco::EcoLine::Group(_))));
    }
    assert!(h.query_by_label("R2 from Child").is_none());
    {
        let w = h.state_mut().eco.as_mut().unwrap();
        let g = w.list.changes[2].kind.group();
        w.collapsed.remove(&g);
    }
    h.run();
    assert!(h.query_by_label("R2 from Child").is_none());
    menu(&mut h, "R2", "Expand All");
    assert!(h.state().eco.as_ref().unwrap().collapsed.is_empty());
    h.get_by_label("R2 from Child");
    // Validate, Create Report, Cross Probe, Execute
    menu(&mut h, "R2", "Validate Changes");
    assert_eq!(info(&h), "Validate Changes: 3 passed, 0 failed");
    menu(&mut h, "R2", "Create Report");
    let report = dir
        .join("Project Outputs for Demo")
        .join("Change Order Report - Demo.html");
    assert!(std::fs::read_to_string(&report)
        .unwrap()
        .contains("R2-2 from SIG"));
    let cid = board(&h).component_by_designator("R2").unwrap().id;
    menu(&mut h, "R2", "Cross Probe");
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cid)]);
    let depth = undo_depth(&h);
    menu(&mut h, "R2", "Execute Changes");
    assert_eq!(info(&h), "Execute Changes: 3 done, 0 failed");
    assert_eq!(undo_depth(&h), depth + 1);
    assert!(board(&h).component_by_designator("R2").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec Q-096 §3.6: click a row, Shift+click another one in another group – every row between them is selected;
/// Space switches them all.
#[test]
fn shift_click_selects_the_range_across_groups_and_space_switches_it() {
    let (mut h, dir, r2) = with_r2("q096shift");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().delete(&[r2], "Delete");
    }
    h.run();
    open_window(&mut h);
    let ids: Vec<u32> = h
        .state()
        .eco
        .as_ref()
        .unwrap()
        .list
        .changes
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids.len(), 3);
    let selected = |h: &Harness<'static, TracetiumApp>| -> Vec<u32> {
        h.state()
            .eco
            .as_ref()
            .unwrap()
            .selected
            .iter()
            .copied()
            .collect()
    };
    h.get_by_label("R2-2 from SIG").click();
    h.run();
    assert_eq!(selected(&h), [ids[0]]);
    h.get_by_label("R2").click_modifiers(egui::Modifiers::SHIFT);
    h.run();
    assert_eq!(selected(&h), ids, "three rows of three groups");
    h.key_press(egui::Key::Space);
    h.run();
    assert!(eco_state(&h).iter().all(|r| !r.1), "{:?}", eco_state(&h));
    h.key_press(egui::Key::Space);
    h.run();
    assert!(eco_state(&h).iter().all(|r| r.1));
    // from the last row back to the middle one
    h.get_by_label("R2").click();
    h.run();
    h.get_by_label("R2 from Child")
        .click_modifiers(egui::Modifiers::SHIFT);
    h.run();
    assert_eq!(selected(&h), [ids[1], ids[2]]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec Q-096 §3.6: a double-click on a Remove Component row selects the component on the board, one on a Remove
/// Net row the copper of the net; the board comes to the front.
#[test]
fn a_double_click_probes_the_board_component_and_the_copper_of_a_net() {
    let (mut h, dir, r2) = with_r2("q096probe");
    let wires = sheet_ids(h.state_mut(), tr_model::sch::SchKind::Wire);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        ed.delete(&[r2], "Delete");
        ed.delete(&wires, "Delete");
    }
    h.run();
    open_window(&mut h);
    let b = board(&h);
    let cid = b.component_by_designator("R2").unwrap().id;
    let sig = b.net_by_name("SIG").unwrap().id;
    assert_eq!(h.state().active_doc.as_deref(), Some(CHILD));
    let double = |h: &mut Harness<'static, TracetiumApp>, row: &str| {
        // (no earlier click may count: more than the double-click time passes first)
        h.run_steps(200);
        h.get_by_label(row).click();
        h.step();
        h.get_by_label(row).click();
        h.run();
    };
    double(&mut h, "R2");
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cid)]);
    // the window stays open over the board; the net row selects what the net has on the board
    h.state_mut().open_document(CHILD);
    h.run();
    double(&mut h, "SIG (2 free primitives lose their net)");
    assert_eq!(h.state().active_doc.as_deref(), Some(BOARD));
    let sel = selection(&h);
    let via = b.vias().iter().find(|v| v.net == Some(sig)).unwrap().id;
    let track = b
        .tracks()
        .iter()
        .find(|t| t.net == Some(sig) && t.component.is_none())
        .unwrap()
        .id;
    assert!(sel.contains(&tr_model::ObjectId::from(via)), "{sel:?}");
    assert!(sel.contains(&tr_model::ObjectId::from(track)), "{sel:?}");
    // nothing of another net is selected
    let of_sig = |o: &tr_model::ObjectId| {
        b.pads().iter().any(|p| {
            p.net == Some(sig)
                && (tr_model::ObjectId::from(p.id) == *o
                    || p.component.map(tr_model::ObjectId::from) == Some(*o))
        }) || b
            .tracks()
            .iter()
            .any(|t| t.net == Some(sig) && tr_model::ObjectId::from(t.id) == *o)
            || b.vias()
                .iter()
                .any(|v| v.net == Some(sig) && tr_model::ObjectId::from(v.id) == *o)
    };
    assert!(sel.iter().all(of_sig), "{sel:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Acceptance 6 of Q-096 (phase 5): a footprint placed from a library has its via and its 3D bodies on the board –
/// before the save (the 3D view draws them, the STEP model from the library records kept with the part) and after
/// save and reopen (the model is embedded in the board file); the window says nothing was left out. A body the
/// library keeps in the older record form is not placed, and the window and Messages say how many.
#[test]
fn a_footprint_placed_from_a_library_has_its_via_and_3d_bodies_on_the_board() {
    let (mut h, dir) = harness("q096bodies");
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0), "in sync");
    let before = board(&h);
    assert!(before.bodies().is_empty() && before.embedded_models().is_empty());
    let r1 = r1(&mut h);
    let change = |h: &mut Harness<'static, TracetiumApp>, from: &str, to: &str| {
        set_footprint(h.state_mut(), r1, to, "SampleBody.PcbLib");
        h.run();
        open_window(h);
        assert_eq!(
            eco_rows(h),
            [format!("Change Component Footprints: R1: {from} -> {to}")]
        );
        h.get_by_label("Validate Changes").click();
        h.run();
        assert_eq!(info(h), "Validate Changes: 1 passed, 0 failed");
        h.get_by_label("Execute Changes").click();
        h.run();
        assert_eq!(info(h), "Execute Changes: 1 done, 0 failed");
        let notes = h.state().eco.as_ref().unwrap().notes.clone();
        h.get_by_label("Close").click();
        h.run();
        notes
    };
    let parts = |b: &tr_model::Board| {
        let c = b.component_by_designator("R1").unwrap();
        (c.clone(), b.component_parts(c.id))
    };
    // --- a via, an extruded body and a cylinder ---
    let notes = change(&mut h, "R0603", "R0603B");
    assert!(
        !notes.iter().any(|n| n.contains("not placed")),
        "nothing is left out: {notes:?}"
    );
    let b = board(&h);
    let (c, p) = parts(&b);
    assert_eq!((p.vias.len(), p.bodies.len()), (1, 2));
    assert_eq!(p.vias[0].component, Some(c.id));
    assert_eq!(b.vias().len(), before.vias().len() + 1);
    // the part is picked as a whole: a click on its via selects the component, and Delete does not take the via
    let via = tr_model::ObjectId::from(p.vias[0].id);
    {
        let pr = h.state_mut().project.as_mut().unwrap();
        let ed = pr.board_editor(BOARD).unwrap();
        assert!(ed.deletable(&[via]).is_empty());
        assert_eq!(ed.delete(&[via], "Delete"), 0);
    }
    let scene = tr_ui::view3d::build_scene(&b, Some(&dir.join(BOARD)));
    assert_eq!(scene.bodies, 2, "both bodies are drawn before the save");
    {
        let pr = h.state_mut().project.as_mut().unwrap();
        pr.save(CHILD).unwrap();
        pr.save_board(BOARD).unwrap();
    }
    h.run();
    let b = board(&h);
    let (c, p) = parts(&b);
    assert_eq!((p.vias.len(), p.bodies.len()), (1, 2));
    assert_eq!(
        p.vias[0].position,
        c.position + tr_model::Point::new(0, tr_model::mil(45.0))
    );
    // --- a STEP model: drawn from the library records before the save, from the board file after it ---
    let notes = change(&mut h, "R0603B", "C0603M");
    assert!(!notes.iter().any(|n| n.contains("not placed")), "{notes:?}");
    let b = board(&h);
    let (_, p) = parts(&b);
    assert_eq!((p.vias.len(), p.bodies.len()), (0, 1));
    assert_eq!(
        b.vias().len(),
        before.vias().len(),
        "the via went with its footprint"
    );
    assert!(b.embedded_models().is_empty(), "not in the file yet");
    let scene = tr_ui::view3d::build_scene(&b, Some(&dir.join(BOARD)));
    assert_eq!(
        (scene.bodies, scene.models_ok, scene.models_failed),
        (1, 1, 0)
    );
    {
        let pr = h.state_mut().project.as_mut().unwrap();
        pr.save(CHILD).unwrap();
        pr.save_board(BOARD).unwrap();
    }
    h.run();
    let b = board(&h);
    assert_eq!(
        b.embedded_models().len(),
        1,
        "the model is in the saved file"
    );
    let scene = tr_ui::view3d::build_scene(&b, Some(&dir.join(BOARD)));
    assert_eq!(
        (scene.bodies, scene.models_ok, scene.models_failed),
        (1, 1, 0)
    );
    // reopened: in sync, the body and its model are there
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    {
        let pr = again.project.as_ref().unwrap();
        let b = pr.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
        let (c, p) = parts(b);
        assert_eq!(
            (c.footprint.as_str(), c.library.as_str()),
            ("C0603M", "SampleBody.PcbLib")
        );
        assert_eq!((p.bodies.len(), b.embedded_models().len()), (1, 1));
    }
    // --- a straight-edged body in the older record form is placed in the board form (Q-154 part 1): no note ---
    let notes = change(&mut h, "C0603M", "R0603V");
    let want = "footprint R0603V: 1 3D body object(s) of the library footprint were not placed";
    assert!(!notes.iter().any(|n| n.starts_with(want)), "{notes:?}");
    assert!(
        !h.state()
            .messages
            .iter()
            .any(|m| m.starts_with(&format!("[Warning] {want}"))),
        "{:?}",
        h.state().messages
    );
    let (_, p) = parts(&board(&h));
    assert_eq!(p.bodies.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-117 (Q-054 leftover): Project Options › Generate Net Classes for Components – on, Update PCB Document adds
/// one net class per component named `<Designator>_Nets` with the nets on its pins; executed, saved and reopened the
/// project is in sync; off again, the class is not proposed (the reference tool never removes a class by itself).
#[test]
fn net_classes_for_components_come_to_the_board() {
    let (mut h, dir) = harness("compnets");
    assert_eq!(
        h.state_mut().open_eco(BOARD),
        Some(0),
        "{:?}",
        h.state().messages
    );
    h.state_mut().open_project_options();
    let mut w = h.state_mut().project_options.take().unwrap();
    assert!(!w.now.net_component);
    w.now.net_component = true;
    assert_eq!(h.state_mut().project_options_apply(&w), 1);
    let n = h.state_mut().open_eco(BOARD).unwrap();
    let rows: Vec<String> = h
        .state()
        .eco
        .as_ref()
        .unwrap()
        .list
        .changes
        .iter()
        .map(|c| format!("{} | {}", c.kind.group().title(), c.kind.object()))
        .collect();
    assert_eq!(n, 3, "{rows:?}");
    assert_eq!(
        rows,
        [
            "Add Net Classes | R1_Nets",
            "Add Net Class Members | GND to R1_Nets",
            "Add Net Class Members | SIG to R1_Nets"
        ]
    );
    open_window(&mut h);
    h.get_by_label("Execute Changes").click();
    h.run();
    assert!(info(&h).ends_with("0 failed"), "{}", info(&h));
    h.get_by_label("Close").click();
    h.run();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(BOARD).unwrap();
    }
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let p = again.project.as_ref().unwrap();
    let b = p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board();
    let c = b
        .net_classes()
        .iter()
        .find(|c| c.name == "R1_Nets")
        .expect("the class is on the saved board");
    assert!(!c.nets.is_empty(), "{c:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-211: in a long project folder (Windows profile temp folders are long) the info line of Report Changes…
/// once wrapped and pushed the button row below the window, so Close could not be clicked. The info line stays one
/// line and the rows make room for the footer: Close still closes the window.
#[test]
fn close_still_works_after_report_changes_in_a_long_project_folder() {
    let root = std::env::temp_dir().join(format!("tr-ui-eco-long-{}", std::process::id()));
    let dir = root.join("long-project-folder-".repeat(6));
    let (mut h, _) = harness_at(dir);
    add_part(h.state_mut(), "R2", None);
    h.run();
    open_window(&mut h);
    assert!(h.state().eco.is_some(), "the window opens");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert!(h.state().eco.as_ref().unwrap().executed);
    h.get_by_label("Report Changes…").click();
    h.run();
    assert!(info(&h).len() > 150, "{}", info(&h));
    // cross probe of the component row, as in the full flow above
    assert!(h.state_mut().eco_probe(1));
    h.run();
    // the button row lies inside the window
    let close = h.get_by_label("Close").rect();
    let window = h
        .get_all_by_role(egui::accesskit::Role::Window)
        .map(|n| n.rect())
        .find(|r| r.contains_rect(close))
        .is_some();
    assert!(window, "Close {close:?} lies outside every window");
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().eco.is_none(), "Close closes the window");
    let _ = std::fs::remove_dir_all(&root);
}

/// The buttons of the change order stay inside its window and inside the main window on a low screen, at a large
/// scaling (1366×768 at 100 to 200 %, in points) and below a long list of warnings, before and after the changes ran.
#[test]
fn the_buttons_stay_visible_in_a_low_window_and_below_many_notes() {
    let screens = [
        (1920.0, 1080.0),
        (1366.0, 768.0),
        (1093.0, 614.0),
        (911.0, 512.0),
        (683.0, 384.0),
    ];
    for (i, (w, high)) in screens.into_iter().enumerate() {
        for notes in [0, 1, 40] {
            let dir = std::env::temp_dir()
                .join(format!("tr-ui-eco-low-{i}-{notes}-{}", std::process::id()));
            let (mut h, dir) = harness_sized(dir, egui::vec2(w, high));
            add_part(h.state_mut(), "R2", None);
            h.run();
            // (the menu bar of the narrowest screen has no room for every menu)
            h.state_mut().open_eco(BOARD);
            h.state_mut().eco.as_mut().unwrap().notes =
                (1..=notes).map(|n| format!("warning {n}")).collect();
            let what = format!("{w}x{high}, {notes} notes");
            h.run();
            buttons_visible(&h, egui::vec2(w, high), &what);
            h.get_by_label("Execute Changes").click();
            h.run();
            assert!(h.state().eco.as_ref().unwrap().executed, "{what}");
            h.get_by_label("Report Changes…").click();
            h.run();
            buttons_visible(&h, egui::vec2(w, high), &format!("{what}, executed"));
            // the notice of the written report lies over the lower right corner of the main window for a moment
            h.state_mut().toast = None;
            h.run();
            h.get_by_label("Close").click();
            h.run();
            assert!(h.state().eco.is_none(), "{what}: Close closes the window");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Every button of the change order lies inside one window and on the screen, and the list
/// above them still shows a row.
fn buttons_visible(h: &Harness<'static, TracetiumApp>, screen: egui::Vec2, what: &str) {
    for b in [
        "Validate Changes",
        "Execute Changes",
        "Report Changes…",
        "Only Show Errors",
        "Close",
    ] {
        let r = h.get_by_label(b).rect();
        assert!(
            r.max.x <= screen.x && r.max.y <= screen.y,
            "{what}: {b} at {r:?} is off the screen"
        );
        let inside = h
            .get_all_by_role(egui::accesskit::Role::Window)
            .any(|n| n.rect().contains_rect(r));
        assert!(inside, "{what}: {b} at {r:?} lies outside every window");
    }
    assert!(
        h.query_by_label("Add Components (1)").is_some(),
        "{what}: no row is shown"
    );
}

/// A part turned by 45° takes another footprint: its pads come to lie between the units of the board file, which the
/// save refuses. Update PCB Document puts them on the units.
#[test]
fn a_changed_footprint_of_a_part_under_an_angle_is_saved() {
    for (tag, bottom) in [("turned", false), ("turnedbottom", true)] {
        let (mut h, dir) = harness(tag);
        h.state_mut().open_document(BOARD);
        {
            let p = h.state_mut().project.as_mut().unwrap();
            let ed = p.board_editor(BOARD).unwrap();
            ed.edit_with("Turn", |b| {
                let c = b.board().component_by_designator("R1").unwrap().clone();
                if bottom {
                    b.flip_component(c.id, c.position.x);
                }
                b.rotate_component(c.id, c.position, 45.0);
                tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, c.id);
            });
            p.save_board(BOARD).unwrap();
        }
        let part = r1(&mut h);
        set_footprint(h.state_mut(), part, "R0805", "Sample0805.PcbLib");
        assert_eq!(h.state_mut().open_eco(BOARD), Some(1));
        assert_eq!(h.state_mut().eco_execute(), 1);
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(CHILD).unwrap();
        p.save_board(BOARD).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let mut again = TracetiumApp::new();
        again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
        assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
