//! QUEUE Q-104 on the sample project: Project Options › Comparator / ECO Generation at work, a pin swap and a
//! missing footprint model taken back from the board, board-level designators of the annotation file, Advanced
//! Mode, Show Physical Differences, the net Match windows, the Projects-panel right-click and Enter = the default
//! button.
use egui_kittest::Harness;
use tr_conn::compare::{Decision, DiffType, SheetProp};
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-syncopts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(app: &TracetiumApp) -> tr_model::Board {
    let p = app.project.as_ref().unwrap();
    p.boards
        .get(BOARD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .board()
        .clone()
}

fn with_board<R>(app: &mut TracetiumApp, f: impl FnOnce(&mut tr_model::BoardBuilder) -> R) -> R {
    let p = app.project.as_mut().unwrap();
    p.board_editor(BOARD).unwrap().edit_with("Edit", f)
}

fn sheet(app: &TracetiumApp) -> tr_model::sch::Sheet {
    let p = app.project.as_ref().unwrap();
    p.sheets
        .get(CHILD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .sheet
        .clone()
}

fn prj_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("Demo.PrjPcb")).unwrap()
}

#[test]
fn comparator_and_eco_generation_options_are_written_and_obeyed() {
    let (mut h, dir) = harness("levels");
    let before = prj_text(&dir);
    h.state_mut().open_project_options();
    let mut w = h.state().project_options.clone().unwrap();
    w.now.sync.levels.diff.insert(16, 0); // Different Comments: Ignore Differences
    w.now.sync.levels.eco.insert(9, 0); // Change Component Footprints: Ignore Differences
    assert_eq!(h.state_mut().project_options_apply(&w), 2);
    let after = prj_text(&dir);
    assert!(
        after.contains("[Difference Levels]\r\nType16=0\r\n"),
        "{after}"
    );
    assert!(
        after.contains("[Modification Levels]\r\nType9=0\r\n"),
        "{after}"
    );
    // every other line unchanged
    assert!(after.starts_with(before.trim_end_matches("\r\n")));
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    with_board(h.state_mut(), |b| {
        let c = b.component_mut(id).unwrap();
        c.comment = "4k7".into();
        c.footprint = "R0805".into();
    });
    // Show Differences: the footprint is listed (greyed on both sides), the comment is not
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    let w = h.state().differences.as_ref().unwrap();
    assert_eq!(w.diffs.items[0].ty, DiffType::DifferentFootprint);
    let e = w.diffs.can(1, Decision::UpdateBoard).unwrap_err();
    assert!(
        e.contains("ECO Generation ignores Change Component Footprints"),
        "{e}"
    );
    // Update PCB Document: neither a footprint nor a comment row – nothing to do
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pin_swap_on_the_board_goes_back_to_the_sheet_pins() {
    let (mut h, dir) = harness("pinswap");
    let b = board(h.state());
    let r1 = b.component_by_designator("R1").unwrap().id;
    let pads: Vec<(tr_model::PadId, String, Option<tr_model::NetId>)> = b
        .pads_of(r1)
        .map(|p| (p.id, p.name.clone(), p.net))
        .collect();
    let n1 = pads.iter().find(|p| p.1 == "1").unwrap().2;
    let n2 = pads.iter().find(|p| p.1 == "2").unwrap().2;
    with_board(h.state_mut(), |b| {
        for (id, name, _) in &pads {
            b.pad_mut(*id).unwrap().net = if name == "1" { n2 } else { n1 };
        }
    });
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    let w = h.state().eco.as_ref().unwrap();
    assert_eq!(w.sheet[0].change.kind, SheetProp::SwapPins);
    assert_eq!(h.state_mut().eco_execute(), 1);
    let sh = sheet(h.state());
    let c = sh.of_kind(SchKind::Component).next().unwrap();
    let pins: Vec<(String, String)> = sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::Pin)
        .map(|o| (o.name.clone(), o.text.clone()))
        .collect();
    assert_eq!(
        pins,
        [
            ("1".to_string(), "2".to_string()),
            ("2".to_string(), "1".to_string())
        ]
    );
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kb_0371_a_part_without_a_footprint_model_gets_the_board_footprint() {
    let (mut h, dir) = harness("addmodel");
    let sh = sheet(h.state());
    let models: Vec<tr_model::sch::SchId> = sh
        .objects
        .iter()
        .filter(|o| {
            matches!(
                o.kind,
                SchKind::Implementation | SchKind::ImplementationList
            ) && !o.deleted
        })
        .map(|o| o.id)
        .collect();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().delete(&models, "Delete");
    }
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    assert_eq!(h.state_mut().eco_execute(), 1);
    let sh = sheet(h.state());
    let m: Vec<(String, String)> = sh
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Implementation && !o.deleted)
        .map(|o| {
            (
                o.props.get("ModelName").unwrap_or("").to_string(),
                o.props.get("IsCurrent").unwrap_or("").to_string(),
            )
        })
        .collect();
    assert_eq!(m, [("R0603".to_string(), "T".to_string())]);
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    // the added records survive save + reopen
    h.state_mut().save_all();
    let reread = tr_io_refeda::schdoc::read_schdoc(&dir.join(CHILD)).unwrap();
    assert!(reread
        .objects
        .iter()
        .any(|o| o.kind == SchKind::Implementation && o.props.get("ModelName") == Some("R0603")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn board_level_designators_of_the_annotation_file_are_compiled() {
    let (mut h, dir) = harness("annot");
    let uid = board(h.state())
        .component_by_designator("R1")
        .unwrap()
        .source
        .as_ref()
        .unwrap()
        .unique_id
        .clone();
    assert_eq!(
        h.state_mut().store_board_designators(&[(uid, "R9".into())]),
        Ok(1)
    );
    assert!(tr_ui::syncopts::annotation_file_of(&dir.join("Demo.PrjPcb")).exists());
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    let d = &h.state().differences.as_ref().unwrap().diffs.items[0];
    assert_eq!(d.ty, DiffType::DifferentDesignator);
    assert_eq!(d.design.as_deref(), Some("R9"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn advanced_mode_compares_the_board_with_a_file_and_greys_every_decision() {
    let (mut h, dir) = harness("advanced");
    std::fs::copy(dir.join(BOARD), dir.join("Other.PcbDoc")).unwrap();
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    with_board(h.state_mut(), |b| {
        b.component_mut(id).unwrap().footprint = "R0805".into()
    });
    // right-click on the board in the Projects panel: Advanced Mode with the board on the left
    h.state_mut().show_differences_of(BOARD);
    let c = h.state().differences_choose.as_ref().unwrap();
    assert!(c.advanced);
    assert_eq!(c.docs[c.left], BOARD);
    h.state_mut().differences_choose = None;
    assert_eq!(
        h.state_mut()
            .compare_documents(BOARD, "", "", "Other.PcbDoc"),
        Ok(1)
    );
    let w = h.state().differences.as_ref().unwrap();
    assert_eq!(w.board_name(), "Other.PcbDoc");
    assert_eq!(w.diffs.items[0].ty, DiffType::DifferentFootprint);
    assert!(w
        .diffs
        .can(1, Decision::UpdateBoard)
        .unwrap_err()
        .contains("Advanced Mode"));
    assert!(w.diffs.can(1, Decision::UpdateDesign).is_err());
    // the project against its board is the ordinary comparison with decisions
    h.state_mut().differences = None;
    assert_eq!(h.state_mut().compare_documents("", "", BOARD, ""), Ok(1));
    assert!(h.state().differences.as_ref().unwrap().advanced.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn physical_differences_of_the_board_and_the_sheet() {
    let (mut h, dir) = harness("physical");
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    with_board(h.state_mut(), |b| {
        let c = b.component_mut(id).unwrap();
        c.position = tr_model::Point::new(c.position.x + tr_model::mm(2.0), c.position.y);
    });
    let n = h.state_mut().physical_compare(BOARD, "").unwrap();
    assert!(n >= 1);
    let pd = h.state().physical_panel.as_ref().unwrap();
    assert!(
        pd.items
            .iter()
            .any(|d| d.summary().starts_with("R1 moved 2.000 mm")),
        "{:?}",
        pd.items
    );
    let i = pd
        .items
        .iter()
        .position(|d| d.summary().starts_with("R1 moved"))
        .unwrap();
    assert!(h.state_mut().physical_probe(i));
    // a wire deleted on the sheet: an extra object of the saved file
    let wire = sheet(h.state()).of_kind(SchKind::Wire).next().map(|o| o.id);
    if let Some(wid) = wire {
        let p = h.state_mut().project.as_mut().unwrap();
        p.editor(CHILD).unwrap().delete(&[wid], "Delete");
        h.state_mut().physical_compare(CHILD, "").unwrap();
        let pd = h.state().physical_panel.as_ref().unwrap();
        assert!(
            pd.items
                .iter()
                .any(|d| d.change == tr_edit::versions::Change::Removed
                    && d.summary().starts_with("Wire")),
            "{:?}",
            pd.items
        );
    }
    h.run();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unmatched_nets_ask_match_manually_and_continue_runs_the_update() {
    let (mut h, dir) = harness("match");
    let prj = dir.join("Demo.PrjPcb");
    let mut t = prj_text(&dir);
    t.push_str("[Comparison Options]\r\nComparisonOptions0=Kind=Net|MinPercent=75|MinMatch=3|ShowMatch=-1|UseName=0|InclAllRules=0\r\n");
    std::fs::write(&prj, t).unwrap();
    h.state_mut().open_eco(BOARD);
    let m = h.state().net_match.as_ref().expect("Match Manually? opens");
    assert!(m.asking && !m.design.is_empty() && !m.board.is_empty());
    let pairs: Vec<(String, String)> = m
        .design
        .iter()
        .filter(|d| m.board.contains(d))
        .map(|d| (d.clone(), d.clone()))
        .collect();
    assert!(!pairs.is_empty());
    h.state_mut().net_match_continue(pairs);
    assert!(h.state().net_match.is_none());
    // the pairs match the nets of the same name: no Add Net row for them
    let eco = h.state().eco.as_ref();
    assert!(eco.is_none_or(|w| w
        .list
        .changes
        .iter()
        .all(|c| !matches!(c.kind, tr_conn::sync::ChangeKind::AddNet { .. }))));
    h.run();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enter_is_the_default_button_of_the_differences_window() {
    let (mut h, dir) = harness("enter");
    let id = board(h.state()).component_by_designator("R1").unwrap().id;
    with_board(h.state_mut(), |b| {
        b.component_mut(id).unwrap().comment = "4k7".into()
    });
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    h.run();
    // every decision No Updates and no focused row: Enter = Close
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().differences.is_none());
    // a decision made: Enter = Create Engineering Change Order
    assert_eq!(h.state_mut().open_differences(BOARD), Some(1));
    h.state_mut()
        .differences
        .as_mut()
        .unwrap()
        .decide(&[1], Decision::UpdateBoard);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().differences.is_none());
    assert!(h.state().eco.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-134: Project Options › Options with only Adding / Removing Net-Labels allowed – the power port and the port
/// of the child sheet replaced by net labels of the same names (each pin's net named by one label of its own), R1's
/// pads swapped on the board: Update Schematics offers ONE row "Swap Pins By Net Labels", Execute exchanges the two
/// labels' texts (pins and symbol unchanged), the project is in sync again.
#[test]
fn a_pin_swap_goes_back_by_net_labels() {
    let (mut h, dir) = harness("labelswap");
    let mut w = {
        h.state_mut().open_project_options();
        h.state().project_options.clone().unwrap()
    };
    w.now.sync.pin_swap_by_pin = false;
    w.now.sync.pin_swap_by_label = true;
    h.state_mut().project_options_apply(&w);
    // power port GND (300,400) and port SIG (500,200) → net labels GND / SIG at the same points
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let olds: Vec<(tr_model::sch::SchId, tr_model::Point, String)> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| !o.deleted && matches!(o.kind, SchKind::PowerPort | SchKind::Port))
            .map(|o| {
                let t = if o.kind == SchKind::Port {
                    o.name.clone()
                } else {
                    o.text.clone()
                };
                (o.id, o.location, t)
            })
            .collect();
        assert_eq!(olds.len(), 2, "{olds:?}");
        let ids: Vec<tr_model::sch::SchId> = olds.iter().map(|x| x.0).collect();
        ed.delete(&ids, "Delete");
        for (_, at, t) in &olds {
            let mut o = tr_model::sch::SchObject::new(tr_model::sch::SchId(0), SchKind::NetLabel);
            o.location = *at;
            o.text = t.clone();
            o.props.set("Text", t.clone());
            ed.add(o, "Place Net Label");
        }
    }
    let b = board(h.state());
    let r1 = b.component_by_designator("R1").unwrap().id;
    let pads: Vec<(tr_model::PadId, String, Option<tr_model::NetId>)> = b
        .pads_of(r1)
        .map(|p| (p.id, p.name.clone(), p.net))
        .collect();
    let n1 = pads.iter().find(|p| p.1 == "1").unwrap().2;
    let n2 = pads.iter().find(|p| p.1 == "2").unwrap().2;
    with_board(h.state_mut(), |b| {
        for (id, name, _) in &pads {
            b.pad_mut(*id).unwrap().net = if name == "1" { n2 } else { n1 };
        }
    });
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(1));
    let w = h.state().eco.as_ref().unwrap();
    assert_eq!(w.sheet[0].change.kind, SheetProp::SwapLabels);
    assert_eq!(h.state_mut().eco_execute(), 1);
    let sh = sheet(h.state());
    let labels: Vec<(tr_model::Point, String)> = sh
        .of_kind(SchKind::NetLabel)
        .map(|o| (o.location, o.text.clone()))
        .collect();
    let at = |x: f64, y: f64| tr_model::Point::mil(x * 10.0, y * 10.0);
    assert!(
        labels.contains(&(at(300.0, 400.0), "SIG".to_string()))
            && labels.contains(&(at(500.0, 200.0), "GND".to_string())),
        "{labels:?}"
    );
    // the pins keep their designators
    let c = sh.of_kind(SchKind::Component).next().unwrap();
    let pins: Vec<String> = sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::Pin)
        .map(|o| o.text.clone())
        .collect();
    assert_eq!(pins, ["1", "2"]);
    assert_eq!(h.state_mut().open_update_schematics(BOARD), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}
