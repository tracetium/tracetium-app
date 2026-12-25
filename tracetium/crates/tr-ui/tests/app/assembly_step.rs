//! Assembly › Export STEP: the whole multi-board assembly as one STEP file – one named sub-assembly per board entry,
//! placed as Properties › Placement and the 3D view have it; what is missing in the file is named in Messages; the
//! assembly, its boards and an older file stay as they are when nothing can be written. Synthetic board files only.
use super::assembly_connect::{harness, temp};
use super::assembly_parts::{with_case, BOX};
use super::assembly_props::{two_boards, type_into};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_3d::geom::v3;
use tr_3d::p21::{Param, StepFile};
use tr_ui::assembly_parts::Field;
use tr_ui::TracetiumApp;

/// Runs frames until the export of `k` has finished.
pub(super) fn wait_done(h: &mut Harness<'static, TracetiumApp>, k: &str) {
    for _ in 0..600 {
        h.run_steps(2);
        if h.state().assembly_docs[k].export_job.is_none() {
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

/// KiCad boards name their models as files: the parts with a file are in the export, exactly where the 3D view of
/// the assembly draws them (one board tilted), the others are named with the reason.
#[test]
fn parts_of_kicad_boards_are_where_the_3d_view_draws_them() {
    use tr_model::assembly::{Axis, Transform};
    let f = super::kicad_models::Folder::new("asm-step");
    super::kicad_models::write_box(&f.0.join("body.step"));
    let project = super::kicad_models::write_project(&f.0);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&f.0, "Sys").unwrap();
    app.assembly_add_board(&k, &project, None).unwrap();
    app.assembly_add_board(&k, &project, None).unwrap();
    let mm = tr_model::units::UNITS_PER_MM;
    let tilted = Transform {
        origin: [7 * mm, -3 * mm, 25 * mm],
        ..Transform::IDENTITY
    }
    .quarter_turned(Axis::X, 1)
    .quarter_turned(Axis::Z, 1);
    let d = app.assembly_docs.get_mut(&k).unwrap();
    let id = d.board_by_designator("MB2").unwrap();
    d.ed.set_origin(id, tilted.origin).unwrap();
    d.ed.turn_board(id, Axis::X, 1).unwrap();
    d.ed.turn_board(id, Axis::Z, 1).unwrap();
    assert_eq!(d.assembly().board(id).unwrap().transform, tilted);
    let mut h = harness(app);
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    let text = std::fs::read_to_string(out_file(&h, &k)).unwrap();
    // one board document: its parts are in the file once, placed twice
    assert_eq!(
        instances(&tr_3d::p21::parse(&text).unwrap()),
        ["m PCB", "U1", "U2", "MB1", "MB2"]
    );
    let (mesh, _) = tr_3d::mesh::tessellate(&text, &Default::default()).unwrap();
    let scene = tr_ui::assembly_3d::board_scene(&project, "m.kicad_pcb").unwrap();
    let view = tr_ui::assembly_3d::place(&[(Transform::IDENTITY, &scene), (tilted, &scene)]);
    for i in 0..3 {
        let v = mesh.positions.iter().map(|p| p[i]);
        let (lo, hi) = (
            v.clone().fold(f32::MAX, f32::min),
            v.fold(f32::MIN, f32::max),
        );
        assert!((lo - view.min[i]).abs() < 1e-3, "{i}: {lo} {}", view.min[i]);
        assert!((hi - view.max[i]).abs() < 1e-3, "{i}: {hi} {}", view.max[i]);
    }
    let m = &h.state().messages;
    for d in ["MB1", "MB2"] {
        let line = format!("[Warning] {d}: no 3D model for 3 parts: C1, R1, U10");
        assert!(m.contains(&line), "{m:?}");
        let why = format!("[Warning] {d}: U10: ");
        assert!(m.iter().any(|l| l.starts_with(&why)), "{m:?}");
    }
}

/// A hole over the board edge or over another hole cannot be in the board solid: the file has the others, and Messages
/// names each one that is not there, for every board entry.
#[test]
fn holes_that_are_not_in_the_file_are_named() {
    let f = super::kicad_models::Folder::new("asm-step-holes");
    super::kicad_models::write_box(&f.0.join("body.step"));
    let project = super::kicad_models::write_project(&f.0);
    let add_holes = |holes: &[(&str, f64, f64)]| {
        let file = f.0.join("m.kicad_pcb");
        let board = std::fs::read_to_string(&file).unwrap();
        let mut board = board.trim_end().strip_suffix(')').unwrap().to_string();
        for (name, x, y) in holes {
            board += &format!(
                "(footprint \"t:H\" (layer \"F.Cu\") (at {x} {y})
                  (fp_text reference \"{name}\" (at 0 0) (layer \"F.SilkS\"))
                  (pad \"1\" thru_hole circle (at 0 0) (size 3.4 3.4) (drill 3.2) (layers \"*.Cu\")))\n"
            );
        }
        std::fs::write(&file, board + ")\n").unwrap();
    };
    // H1 is fine, H2 crosses the edge at y = 30, H3 lies half over H1
    add_holes(&[("H1", 5.0, 25.0), ("H2", 20.0, 29.5), ("H3", 6.0, 25.0)]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&f.0, "Sys").unwrap();
    app.assembly_add_board(&k, &project, None).unwrap();
    app.assembly_add_board(&k, &project, None).unwrap();
    let mut h = harness(app);
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    let round = |h: &Harness<'static, TracetiumApp>| {
        let text = std::fs::read_to_string(out_file(h, &k)).unwrap();
        let f = tr_3d::p21::parse(&text).unwrap();
        let radius = |id| {
            let r = f.get(id).unwrap();
            r.part("CYLINDRICAL_SURFACE").unwrap().params[2].clone()
        };
        f.ids_of("CYLINDRICAL_SURFACE")
            .filter(|id| matches!(radius(*id), Param::Real(r) if (r - 1.6).abs() < 1e-9))
            .count()
    };
    let one_hole = round(&h);
    assert!(one_hole > 0);
    let m = &h.state().messages;
    for d in ["MB1", "MB2"] {
        for (pad, why) in [
            ("H2-1", " crosses the board edge or a cut-out – skipped"),
            ("H3-1", " overlaps pad H1-1 at "),
        ] {
            let start = format!("[Warning] {d}: pad {pad} at (");
            let n = m
                .iter()
                .filter(|l| l.starts_with(&start) && l.contains(why));
            assert_eq!(n.count(), 1, "{start}…{why} in {m:?}");
        }
    }
    // the hole that is there is no warning, a missing model is said once
    assert!(!m.iter().any(|l| l.contains(": pad H1-1 at")), "{m:?}");
    assert!(!m.iter().any(|l| l.contains("not provided")), "{m:?}");
    let toast = &h.state().toast.as_ref().unwrap().text;
    assert!(toast.ends_with(" · 4 warnings in Messages"), "{toast}");

    // many of them: the first five by name, the others counted; the file still has the one good hole
    add_holes(&[
        ("H4", 24.0, 29.5),
        ("H5", 28.0, 29.5),
        ("H6", 32.0, 29.5),
        ("H7", 36.0, 29.5),
    ]);
    h.state_mut().messages.clear();
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    assert_eq!(round(&h), one_hole);
    let m = &h.state().messages;
    let named = m.iter().filter(|l| l.starts_with("[Warning] MB1: pad H"));
    assert_eq!(named.count(), 5, "{m:?}");
    let more = "[Warning] MB1: 1 more warning about the board and its models";
    assert!(m.iter().any(|l| l == more), "{m:?}");
}

/// Runs frames for as long as `until` says no, at most 10 s.
fn wait_for(h: &mut Harness<'static, TracetiumApp>, until: impl Fn(&TracetiumApp) -> bool) {
    for _ in 0..500 {
        h.run_steps(1);
        if until(h.state()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("waited too long; Messages: {:?}", h.state().messages);
}

/// Update on Save: the file follows a saved placement and a board that another program wrote; unsaved changes wait.
#[test]
fn the_step_file_follows_every_save() {
    let (mut app, k, b1, b2) = two_boards("step-live");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    d.save().unwrap();
    d.select_board(b2);
    let board = d.project_path(&d.assembly().board(b1).unwrap().project);
    let board = board.with_extension("kicad_pcb");
    let mut h = harness(app);
    let file = out_file(&h, &k);
    let text = || std::fs::read_to_string(&file).unwrap_or_default();

    // switched on, the file is there without a further command
    h.get_by_label("Update on Save").click();
    wait_for(&mut h, |_| file.exists());
    wait_done(&mut h, &k);
    let first = text();
    assert_eq!(
        h.state().toast.as_ref().unwrap().text,
        "Assembly STEP updated · 2 new warnings in Messages",
        "nobody has seen them yet"
    );

    type_into(&mut h, "Placement Z", "20");
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_millis(1500) {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(text(), first, "not saved yet");
    let lines = h.state().messages.len();
    assert!(h.state_mut().save_assembly(&k));
    wait_for(&mut h, |_| text() != first);
    wait_done(&mut h, &k);
    let second = text();
    let f = tr_3d::p21::parse(&second).unwrap();
    let up = tr_3d::scene::bodies(&f)[1]
        .transform
        .apply(v3(0.0, 0.0, 0.0));
    assert!((up - v3(0.0, 0.0, 20.0)).len() < 1e-6, "{up:?}");
    let new = &h.state().messages[lines..];
    assert!(
        matches!(new, [l] if l.starts_with("STEP export of Sys: 2 boards → ")),
        "{new:?}"
    );

    // a board saved by its own project or another program
    let pcb = std::fs::read_to_string(&board).unwrap();
    std::fs::write(&board, pcb.replace("(thickness 1.6)", "(thickness 1.0)")).unwrap();
    wait_for(&mut h, |_| text() != second);
    wait_done(&mut h, &k);

    // off again: nothing follows
    let third = text();
    h.get_by_label("Update on Save").click();
    h.run_steps(2);
    std::fs::write(&board, &pcb).unwrap();
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_millis(1500) {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(text(), third);
}

/// Update on Save when something is wrong: a board that is gone and new warnings are named, a file that could not be
/// written is tried again.
#[test]
fn the_step_file_that_follows_says_what_is_wrong() {
    let (mut app, k, b1, b2) = two_boards("step-live-wrong");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    d.save().unwrap();
    d.select_board(b2);
    let board = d.project_path(&d.assembly().board(b1).unwrap().project);
    let board = board.with_extension("kicad_pcb");
    let mut h = harness(app);
    let file = out_file(&h, &k);
    let text = || std::fs::read_to_string(&file).unwrap_or_default();
    let toast = |a: &TracetiumApp| a.toast.as_ref().map_or(String::new(), |t| t.text.clone());
    h.get_by_label("Update on Save").click();
    wait_for(&mut h, |_| file.exists());
    wait_done(&mut h, &k);

    // a hole off the board: said once
    let pcb = std::fs::read_to_string(&board).unwrap();
    let hole = "(footprint \"t:H\" (layer \"F.Cu\") (at 0 0) (fp_text reference \"H9\" (at 0 0) (layer \"F.SilkS\")) \
                (pad \"1\" thru_hole circle (at 0 0) (size 3 3) (drill 2) (layers \"*.Cu\"))))\n";
    let with_hole = pcb.trim_end().strip_suffix(')').unwrap().to_string() + hole;
    std::fs::write(&board, &with_hole).unwrap();
    let named = |a: &TracetiumApp| a.messages.iter().filter(|l| l.contains("pad H9-1")).count();
    wait_for(&mut h, |a| named(a) == 1);
    assert!(
        toast(h.state()).contains(" in Messages"),
        "{}",
        toast(h.state())
    );
    let before = text();
    let thinner = with_hole.replace("(thickness 1.6)", "(thickness 1.0)");
    std::fs::write(&board, thinner).unwrap();
    wait_for(&mut h, |_| text() != before);
    wait_done(&mut h, &k);
    assert_eq!(named(h.state()), 1);
    assert_eq!(toast(h.state()), "Assembly STEP updated");

    // the file cannot be written for a moment
    let dir = file.parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, "x").unwrap();
    std::fs::write(&board, &pcb).unwrap();
    wait_for(&mut h, |a| toast(a) == "Assembly STEP not updated");
    std::fs::remove_file(&dir).unwrap();
    wait_for(&mut h, |_| file.exists());
    wait_done(&mut h, &k);

    // a board is gone: the others are written and it is named
    std::fs::remove_file(&board).unwrap();
    wait_for(&mut h, |a| toast(a).ends_with(" · 1 board left out"));
    let named = |l: &String| l.starts_with("[Error] MB1: board left out – ");
    assert_eq!(h.state().messages.iter().filter(|l| named(l)).count(), 1);
    let f = tr_3d::p21::parse(&text()).unwrap();
    assert_eq!(tr_3d::scene::bodies(&f).len(), 1);
}

/// Update on Save switched off while the file is written: the export stops and leaves nothing. On again, it is written.
#[test]
fn a_running_update_stops_when_it_is_switched_off() {
    let (mut app, k, _, _) = two_boards("step-live-off");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    d.save().unwrap();
    let doc = d.path.clone();
    let mut h = harness(app);
    let file = out_file(&h, &k);
    let running = |a: &TracetiumApp| a.assembly_docs[&k].export_job.is_some();
    let stopped = |a: &TracetiumApp| {
        let line = |l: &String| l.contains("cancelled, no file written");
        a.messages.iter().any(line)
    };
    // on a busy computer the file may be finished before the switch: then once more
    for _ in 0..20 {
        h.state_mut().toast = None;
        h.state_mut().set_step_live(&doc, true);
        wait_for(&mut h, running);
        h.state_mut().set_step_live(&doc, false);
        wait_done(&mut h, &k);
        h.run_steps(3);
        if stopped(h.state()) {
            break;
        }
        let _ = std::fs::remove_file(&file);
    }
    let m = &h.state().messages;
    assert!(stopped(h.state()) && !file.exists(), "{m:?}");
    assert!(h.state().toast.is_none());
    let left = std::fs::read_dir(file.parent().unwrap()).map_or(0, |d| d.count());
    assert_eq!(left, 0);

    // on, off and on again while it runs: the last choice counts
    h.state_mut().set_step_live(&doc, true);
    wait_for(&mut h, running);
    h.state_mut().set_step_live(&doc, false);
    h.state_mut().set_step_live(&doc, true);
    wait_for(&mut h, |_| file.exists());
    wait_done(&mut h, &k);
}

/// Two parts of one file, one painted, one with a file that is gone.
#[test]
fn mechanical_parts_are_in_the_file_and_what_is_left_out_is_named() {
    let (mut app, k, _, dir) = with_case("step-parts");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    std::fs::copy(dir.join("parts/Case.step"), dir.join("parts/Lid.step")).unwrap();
    let case = doc.add_part_file(&dir.join("parts/Case.step")).unwrap();
    let place = [150, 80, 40].map(|mm| mm * tr_model::units::UNITS_PER_MM);
    doc.ed.set_origin(case, place).unwrap();
    doc.set_part_text(case, Field::Colour, "#ff0000").unwrap();
    doc.add_part_file(&dir.join("parts/Lid.step")).unwrap();
    std::fs::remove_file(dir.join("parts/Lid.step")).unwrap();
    let mut h = harness(app);
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    let f = tr_3d::p21::parse(&std::fs::read_to_string(out_file(&h, &k)).unwrap()).unwrap();
    assert_eq!(instances(&f), ["Main PCB", "Psu PCB", "MB1", "MB2", "Case"]);
    let bodies = tr_3d::scene::bodies(&f);
    let body = bodies.last().unwrap();
    // the placement is the one of the file's own origin, without the thickness of a board
    let own = tr_3d::p21::parse(std::str::from_utf8(BOX).unwrap()).unwrap();
    let own = tr_3d::scene::bodies(&own)[0].transform;
    let p = v3(0.1, 0.2, 0.3);
    let want = own.apply(p) + v3(150.0, 80.0, 40.0);
    assert!((body.transform.apply(p) - want).len() < 1e-6);
    let colours = tr_3d::style::item_colours(&f);
    assert_eq!(colours.get(&body.item), Some(&[1.0, 0.0, 0.0]));
    let app = h.state();
    let m = &app.messages;
    let has = |start: &str| m.iter().any(|l| l.starts_with(start));
    assert!(
        has("STEP export of Sys: 2 boards, 1 mechanical part → "),
        "{m:?}"
    );
    assert!(has("[Error] Lid: mechanical part left out – "), "{m:?}");
    let toast = &app.toast.as_ref().unwrap().text;
    assert!(toast.contains(" · 1 mechanical part left out"), "{toast}");
}

#[test]
fn a_part_without_a_shape_does_not_replace_the_older_file_with_an_empty_one() {
    let dir = temp("step-empty");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let case = doc.dir().join("Case.step");
    std::fs::write(&case, BOX).unwrap();
    doc.add_part_file(&case).unwrap();
    let mut h = harness(app);
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    let first = std::fs::read(out_file(&h, &k)).unwrap();

    let text = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;\n";
    std::fs::write(&case, text).unwrap();
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    assert_eq!(std::fs::read(out_file(&h, &k)).unwrap(), first);
    let folder = out_file(&h, &k).parent().unwrap().to_path_buf();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    let app = h.state();
    let toast = &app.toast.as_ref().unwrap().text;
    assert_eq!(toast, "Assembly STEP: nothing written");
    let m = app.messages.join("\n");
    assert!(m.contains("nothing to export – Case: "), "{m}");
}

/// Update on Save writes the mechanical parts of the saved assembly too, and says which one is gone.
#[test]
fn the_step_file_that_follows_has_the_mechanical_parts() {
    let (mut app, k, _, dir) = with_case("step-live-parts");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let file = dir.join("parts/Case.step");
    doc.add_part_file(&file).unwrap();
    doc.save().unwrap();
    let mut h = harness(app);
    let step = out_file(&h, &k);
    h.get_by_label("Update on Save").click();
    wait_for(&mut h, |_| step.exists());
    wait_done(&mut h, &k);
    let f = tr_3d::p21::parse(&std::fs::read_to_string(&step).unwrap()).unwrap();
    assert_eq!(instances(&f), ["Main PCB", "Psu PCB", "MB1", "MB2", "Case"]);

    std::fs::remove_file(&file).unwrap();
    type_into(&mut h, "Placement Z", "20");
    assert!(h.state_mut().save_assembly(&k));
    let said = "Assembly STEP updated · 1 mechanical part left out";
    wait_for(&mut h, |a| a.toast.as_ref().is_some_and(|t| t.text == said));
}
