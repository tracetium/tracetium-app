//! Assembly › Export STEP: the whole multi-board assembly as one STEP file – one named sub-assembly per board entry,
//! placed as Properties › Placement and the 3D view have it; what is missing in the file is named in Messages; the
//! assembly, its boards and an older file stay as they are when nothing can be written. Synthetic board files only.
use super::assembly_connect::harness;
use super::assembly_props::{two_boards, type_into};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_3d::geom::v3;
use tr_3d::p21::{Param, StepFile};
use tr_ui::TracetiumApp;

/// Runs frames until the export of `k` has finished.
fn wait_done(h: &mut Harness<'static, TracetiumApp>, k: &str) {
    for _ in 0..600 {
        h.run_steps(2);
        if h.state().assembly_docs[k].step_job.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the export is still running");
}

fn out_file(h: &Harness<'static, TracetiumApp>, k: &str) -> PathBuf {
    let dir = h.state().assembly_docs[k].dir();
    dir.join("Project Outputs for Sys/STEP/Sys.step")
}

/// The instance names of the file, in file order.
fn instances(f: &StepFile) -> Vec<String> {
    f.ids_of("NEXT_ASSEMBLY_USAGE_OCCURRENCE")
        .map(|id| {
            let r = f.get(id).unwrap();
            match &r.part("NEXT_ASSEMBLY_USAGE_OCCURRENCE").unwrap().params[1] {
                Param::Str(s) => s.clone(),
                other => panic!("{other:?}"),
            }
        })
        .collect()
}

#[test]
fn the_tab_button_writes_both_boards_where_their_placement_puts_them() {
    let (app, k, _, b2) = two_boards("step-both");
    let mut h = harness(app);
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .select_board(b2);
    h.run_steps(5);
    type_into(&mut h, "Placement Z", "20");
    h.get_by_label("Rotate +90° about X").click();
    h.run_steps(5);
    let undo = h.state().assembly_docs[&k].undo_label().map(str::to_string);

    h.get_by_label("Export STEP").click();
    wait_done(&mut h, &k);
    let file = out_file(&h, &k);
    let f = tr_3d::p21::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(instances(&f), ["Main PCB", "Psu PCB", "MB1", "MB2"]);
    // two solids: MB1 as its file has it, MB2 a quarter turn about X through its origin, 20 mm up
    let solids = tr_3d::scene::bodies(&f);
    assert_eq!(solids.len(), 2);
    let p = v3(3.0, 4.0, 1.0);
    assert!((solids[0].transform.apply(p) - p).len() < 1e-6);
    let q = solids[1].transform.apply(p);
    assert!((q - v3(3.0, -1.0, 24.0)).len() < 1e-6, "{q:?}");
    // only the finished file is in the folder
    let n = std::fs::read_dir(file.parent().unwrap()).unwrap().count();
    assert_eq!(n, 1);

    let app = h.state();
    let m = &app.messages;
    assert!(m
        .iter()
        .any(|l| l.starts_with("STEP export of Sys: 2 boards → ")));
    for line in [
        "[Warning] MB1: no 3D model for 1 part: J1",
        "[Warning] MB2: no 3D model for 1 part: J2",
    ] {
        assert!(m.iter().any(|l| l == line), "{line} in {m:?}");
    }
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(
        toast.text,
        "Assembly STEP written · 2 parts without a 3D model (see Messages)"
    );
    assert_eq!(toast.action.as_ref().unwrap().0, "Open folder");
    // the export is no edit
    assert_eq!(app.assembly_docs[&k].undo_label().map(str::to_string), undo);
}

#[test]
fn a_board_that_cannot_be_read_is_named_and_without_any_board_the_old_file_stays() {
    let (mut app, k, b1, b2) = two_boards("step-missing");
    let project = |app: &TracetiumApp, id| {
        let d = &app.assembly_docs[&k];
        d.project_path(&d.assembly().board(id).unwrap().project)
    };
    let (main, psu) = (project(&app, b1), project(&app, b2));
    std::fs::remove_file(psu.with_extension("kicad_pcb")).unwrap();
    app.assembly_reload(&k);
    let mut h = harness(app);
    assert!(h.state_mut().assembly_export_step(&k));
    assert!(
        !h.state_mut().assembly_export_step(&k),
        "one export at a time"
    );
    wait_done(&mut h, &k);
    let file = out_file(&h, &k);
    let first = std::fs::read(&file).unwrap();
    let f = tr_3d::p21::parse(std::str::from_utf8(&first).unwrap()).unwrap();
    assert_eq!(instances(&f), ["Main PCB", "MB1"]);
    let left_out = |h: &Harness<'static, TracetiumApp>, d: &str| {
        let start = format!("[Error] {d}: board left out – ");
        h.state().messages.iter().any(|l| l.starts_with(&start))
    };
    assert!(left_out(&h, "MB2") && !left_out(&h, "MB1"));
    assert!(h
        .state()
        .toast
        .as_ref()
        .unwrap()
        .text
        .contains("1 board left out"));

    // the last board goes while the assembly is open (read before, gone now): nothing is written
    std::fs::remove_file(main.with_extension("kicad_pcb")).unwrap();
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    assert!(left_out(&h, "MB1"));
    assert_eq!(std::fs::read(&file).unwrap(), first);
    assert_eq!(
        h.state().toast.as_ref().unwrap().text,
        "Assembly STEP: nothing written"
    );
}

#[test]
fn the_export_is_in_the_file_menu_too_and_greyed_without_an_assembly() {
    let open = |h: &mut Harness<'static, TracetiumApp>| {
        h.get_by_label("File").click();
        h.run_steps(10);
        h.get_by_label_contains("Export").click();
        h.run_steps(10);
    };
    let mut h = harness(TracetiumApp::new());
    open(&mut h);
    assert!(h
        .get_by_label("Assembly STEP")
        .accesskit_node()
        .is_disabled());

    let (app, k, _, _) = two_boards("step-menu");
    let mut h = harness(app);
    // the tab's Export STEP button is there as well
    h.get_by_label("File").click();
    h.run_steps(10);
    h.get_by(|n| {
        n.label()
            .is_some_and(|l| l.starts_with("Export") && l != "Export STEP")
    })
    .click();
    h.run_steps(10);
    h.get_by_label("Assembly STEP").click();
    wait_done(&mut h, &k);
    assert!(out_file(&h, &k).is_file());
}
