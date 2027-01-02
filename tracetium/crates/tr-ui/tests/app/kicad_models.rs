//! The component models a KiCad board names are drawn in its 3D view and in the 3D view of an assembly; a model that
//! is not on this computer is named above the view.
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::board_models::{without_text, BoardModels};
use tr_ui::TracetiumApp;

pub(super) struct Folder(pub(super) PathBuf);
impl Folder {
    pub(super) fn new(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("tr-ui-kicad3d-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A box of 4 × 2 × 3 mm around the middle of its bottom face.
pub(super) fn write_box(path: &Path) {
    std::fs::write(path, tr_3d::synth::box_part(4.0, 2.0, 3.0).to_step()).unwrap();
}

/// A board of 40 × 30 mm: U1 on top and U2 below name `body.step`, U10 and R1 name files that are not there, C1 names
/// nothing.
pub(super) fn write_project(dir: &Path) -> PathBuf {
    let part = |name: &str, side: &str, x: f64, model: &str| {
        let model = match model {
            "" => String::new(),
            m => format!(
                "(model \"${{KIPRJMOD}}/{m}\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))"
            ),
        };
        format!(
            "(footprint \"t:{name}\" (layer \"{side}.Cu\") (at {x} 15)
              (fp_text reference \"{name}\" (at 0 0) (layer \"{side}.SilkS\"))
              (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"{side}.Cu\")) {model})\n"
        )
    };
    let parts = part("U1", "F", 5.0, "body.step")
        + &part("U2", "B", 12.0, "body.step")
        + &part("U10", "F", 19.0, "gone.step")
        + &part("R1", "F", 26.0, "other.step")
        + &part("C1", "F", 33.0, "");
    let board = format!(
        "(kicad_pcb (version 20221018) (generator pcbnew) (general (thickness 1.6)) (paper \"A4\")
          (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user) (37 \"F.SilkS\" user)
            (44 \"Edge.Cuts\" user))
          (setup (pad_to_mask_clearance 0)) (net 0 \"\")
          {parts}
          (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\")))\n"
    );
    std::fs::write(dir.join("m.kicad_pcb"), board).unwrap();
    let project = dir.join("m.kicad_pro");
    std::fs::write(&project, "{}\n").unwrap();
    project
}

fn label_with(h: &Harness<'static, TracetiumApp>, part: &str) -> Option<String> {
    h.query_all(By::new().label_contains(part))
        .next()
        .and_then(|n| n.accesskit_node().label())
}

fn wait_for(h: &mut Harness<'static, TracetiumApp>, part: &str) {
    for _ in 0..600 {
        h.run_steps(2);
        if label_with(h, part).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no {part:?}; 3D view: {:?}", label_with(h, "3D view · "));
}

#[test]
fn the_3d_view_draws_the_models_and_finds_one_that_arrives() {
    let dir = Folder::new("view");
    write_box(&dir.0.join("body.step"));
    let project = write_project(&dir.0);
    let before = std::fs::read(dir.0.join("m.kicad_pcb")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("m.kicad_pcb");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.01)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("3D").click();
    wait_for(&mut h, "· 2 bodies ·");
    let l = label_with(&h, "3D view · ").unwrap();
    assert!(l.ends_with("· 1 bottom bodies"), "{l}");
    assert!(h
        .query_by_label("3D models not shown for 2 parts: R1, U10")
        .is_some());

    // a file that is there and holds no model, as a repository keeps large files until they are fetched
    std::fs::write(
        dir.0.join("gone.step"),
        "version https://git-lfs.github.com/spec/v1\n",
    )
    .unwrap();
    h.get_by_label("Look Again").click();
    for _ in 0..50 {
        h.run_steps(2);
    }
    assert!(h
        .query_by_label("3D models not shown for 2 parts: R1, U10")
        .is_some());

    write_box(&dir.0.join("gone.step"));
    h.get_by_label("Look Again").click();
    wait_for(&mut h, "· 3 bodies ·");
    assert!(h
        .query_by_label("3D models not shown for 1 part: R1")
        .is_some());

    // the bodies are only shown: the board of the editor and the file have none
    let p = h.state().project.as_ref().unwrap();
    let Some(Ok(b)) = p.boards.get("m.kicad_pcb") else {
        panic!("the board is open");
    };
    assert_eq!(b.board().bodies().iter().count(), 0);
    assert!(!b.ed.is_dirty());
    assert_eq!(std::fs::read(dir.0.join("m.kicad_pcb")).unwrap(), before);
}

#[test]
fn an_assembly_draws_the_models_of_a_kicad_board() {
    let dir = Folder::new("assembly");
    write_box(&dir.0.join("body.step"));
    let project = write_project(&dir.0);
    let s = tr_ui::assembly_3d::board_scene(&project, "m.kicad_pcb").unwrap();
    assert_eq!((s.bodies, s.bottom_bodies, s.models_ok), (2, 1, 1));
    // the box stands 3 mm above the top side and hangs 3 mm below the bottom side
    assert!((s.max[2] - 4.6).abs() < 1e-3, "{:?}", s.max);
    assert!((s.min[2] + 3.0).abs() < 1e-3, "{:?}", s.min);
    assert_eq!(s.missing.len(), 2);

    std::fs::write(dir.0.join("gone.step"), "this is no STEP file").unwrap();
    let s = tr_ui::assembly_3d::board_scene(&project, "m.kicad_pcb").unwrap();
    assert_eq!((s.models_ok, s.models_failed), (1, 1));
    let u10 = s.missing.iter().find(|m| m.designators == ["U10"]).unwrap();
    assert!(u10.why.starts_with("cannot be read – "), "{}", u10.why);
    assert!(
        u10.why.ends_with("gone.step: not a STEP file"),
        "{}",
        u10.why
    );
}

#[test]
fn an_export_gets_the_model_files_and_the_parts_without_one() {
    let dir = Folder::new("export");
    write_box(&dir.0.join("body.step"));
    std::fs::write(dir.0.join("gone.step"), "this is no STEP file").unwrap();
    let project = write_project(&dir.0);
    let m = BoardModels::read(&project, "m.kicad_pcb").unwrap();
    let (files, notes) = m.step_files();
    assert_eq!(files.len(), 1);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("3D model of U10 could not be read: "),
        "{notes:?}"
    );
    let without = m.parts_without(&files);
    assert_eq!(
        without_text(&without).as_deref(),
        Some("no 3D model for 3 parts: C1, R1, U10")
    );
}

#[test]
fn the_step_export_of_a_board_has_the_models_and_names_the_parts_without_one() {
    let dir = Folder::new("step");
    write_box(&dir.0.join("body.step"));
    let project = write_project(&dir.0);
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("m.kicad_pcb");
    let written = app.generate_outputs("m.kicad_pcb", tr_ui::OutputKind::Step);
    assert_eq!(written.len(), 1, "{:?}", app.messages);
    assert!(written[0].ends_with("STEP/m.step"), "{written:?}");
    let text = std::fs::read_to_string(&written[0]).unwrap();
    // the board and one part of 4 × 2 × 3 mm, used twice
    for name in ["U1", "U2"] {
        assert!(text.contains(&format!("'{name}'")), "{name}");
    }
    assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 3);
    let line = |part: &str| app.messages.iter().filter(|m| m.contains(part)).count();
    assert_eq!(line("no 3D model for 3 parts: C1, R1, U10"), 1);
    assert_eq!(line("3D model of R1 not found: "), 1);
    assert_eq!(line("3D model of U10 not found: "), 1);
}

/// Q-530 (3): a model file that is there and cannot be used is not called "not found" in the STEP export.
#[test]
fn the_step_export_says_not_found_only_for_a_missing_file() {
    let dir = Folder::new("step-unusable");
    write_box(&dir.0.join("body.step"));
    let project = write_project(&dir.0);
    let board = dir.0.join("m.kicad_pcb");
    let text = std::fs::read_to_string(&board).unwrap();
    assert!(text.contains("other.step"));
    std::fs::write(&board, text.replace("other.step", "other.wrl")).unwrap();
    std::fs::write(dir.0.join("other.wrl"), "#VRML V2.0 utf8\n").unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("m.kicad_pcb");
    let written = app.generate_outputs("m.kicad_pcb", tr_ui::OutputKind::Step);
    assert_eq!(written.len(), 1, "{:?}", app.messages);
    let line = |part: &str| app.messages.iter().filter(|m| m.contains(part)).count();
    assert_eq!(line("3D model of R1 not found"), 0, "{:?}", app.messages);
    assert_eq!(
        line("3D model of R1 cannot be used: "),
        1,
        "{:?}",
        app.messages
    );
    assert_eq!(line("not a STEP file"), 1, "{:?}", app.messages);
    assert_eq!(line("3D model of U10 not found: "), 1, "{:?}", app.messages);
}

/// File › Export › Update STEP on Save for a board: written when switched on and again when the board file changes;
/// Messages keeps what it holds.
#[test]
fn the_step_file_of_a_board_follows_the_board() {
    let dir = Folder::new("live");
    write_box(&dir.0.join("body.step"));
    let project = write_project(&dir.0);
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("m.kicad_pcb");
    app.generate_outputs("m.kicad_pcb", tr_ui::OutputKind::Step);
    let board = dir.0.join("m.kicad_pcb");
    let file = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path().join("STEP/m.step"))
        .find(|f| f.exists())
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    app.messages = vec!["kept".into()];
    app.set_step_live(&board, true);
    let mut h = super::assembly_connect::harness(app);
    let mut written = |ok: &dyn Fn(&str) -> bool| {
        for _ in 0..500 {
            h.run_steps(1);
            if std::fs::read_to_string(&file).is_ok_and(|t| ok(&t)) {
                h.run_steps(5);
                return h.state().messages.clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("not written: {:?}", h.state().messages);
    };
    // the warnings are those of the command before it: one line
    let m = written(&|_| true);
    assert_eq!(m.len(), 2, "{m:?}");
    assert_eq!(m[0], "kept");
    // another program makes the board wider and thicker; the window still shows the older one
    let text = std::fs::read_to_string(&board).unwrap();
    let text = text.replace("(thickness 1.6)", "(thickness 3.2)");
    std::fs::write(&board, text.replace("(end 40 30)", "(end 60 30)")).unwrap();
    let size = |t: &str| {
        let m = tr_3d::mesh::tessellate(t, &Default::default()).ok()?.0;
        let span = |i: usize| {
            let v = m.positions.iter().map(|p| p[i]);
            v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
        };
        Some((span(0), span(2)))
    };
    let m = written(&|t| size(t).is_some_and(|(x, z)| (x - 60.0).abs() < 0.01 && z > 3.1));
    assert_eq!(m.len(), 3, "{m:?}");
}

/// A hole over the edge or over another hole cannot be in the board solid: Messages names each.
#[test]
fn the_step_export_says_which_holes_it_leaves_out() {
    let dir = Folder::new("holes");
    let project = write_project(&dir.0);
    let file = dir.0.join("m.kicad_pcb");
    let hole = |name: &str, x: f64| {
        format!(
            "(footprint \"t:H\" (layer \"F.Cu\") (at {x} 8)
              (fp_text reference \"{name}\" (at 0 0) (layer \"F.SilkS\"))
              (pad \"1\" thru_hole circle (at 0 0) (size 3 3) (drill 2) (layers \"*.Cu\")))\n"
        )
    };
    let holes = hole("H1", 20.0) + &hole("H2", 21.0) + &hole("H3", 0.5);
    let board = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, board.replacen("(gr_rect", &(holes + "(gr_rect"), 1)).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("m.kicad_pcb");
    let written = app.generate_outputs("m.kicad_pcb", tr_ui::OutputKind::Step);
    assert_eq!(written.len(), 1, "{:?}", app.messages);
    let line = |part: &str| app.messages.iter().filter(|m| m.contains(part)).count();
    assert_eq!(line("crosses the board edge or a cut-out"), 1);
    assert_eq!(line("overlaps pad "), 1);
    assert_eq!(line("not provided"), 0);
}
