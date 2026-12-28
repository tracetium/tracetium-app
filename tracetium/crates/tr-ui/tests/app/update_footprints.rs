//! Tools › Update Footprints From Libraries…: a footprint changed in its library comes to the parts of the board.
use std::path::PathBuf;
use tr_conn::footprint_update::FootprintPart;
use tr_ui::footprint_model::{Model, ModelPlace};
use tr_ui::TracetiumApp;

const LIB: &str = "Sample.PcbLib";

/// The sample project and its board.
fn sample(tag: &str) -> (PathBuf, TracetiumApp, String) {
    let base = std::env::temp_dir().join(format!(
        "tr-ui-update-footprints-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let docs = &app.project.as_ref().unwrap().project.documents;
    let board = docs
        .iter()
        .map(|d| d.path.clone())
        .find(|d| d.to_ascii_lowercase().ends_with(".pcbdoc"))
        .unwrap();
    (base, app, board)
}

#[test]
fn a_new_library_model_comes_to_the_part_on_the_board() {
    let (base, mut app, board) = sample("model");
    let w = app.compare_footprints(&board).unwrap();
    let r = w.groups.iter().find(|g| g.footprint == "R0603").unwrap();
    assert!(!r.differences.contains(&FootprintPart::Model), "{r:?}");
    let (why, parts) = w.missing.iter().next().unwrap();
    assert!(
        why.contains("MH not found") && !why.contains("the board"),
        "{why}"
    );
    assert_eq!(parts, &["MH1"]);

    let step = base.join("box.step");
    std::fs::write(&step, tr_io_refeda::sample::SAMPLE_MODEL_STEP).unwrap();
    let model = Model::open(&step).unwrap();
    let p = app.project.as_mut().unwrap();
    p.set_footprint_model(LIB, "R0603", Some((&model, ModelPlace::default())))
        .unwrap();
    let w = app.compare_footprints(&board).unwrap();
    let r = w.groups.iter().find(|g| g.footprint == "R0603").unwrap();
    assert!(r.differences.contains(&FootprintPart::Model), "{r:?}");
    let place = |app: &mut TracetiumApp| {
        let ed = app.project.as_mut().unwrap().board_editor(&board).unwrap();
        let c = ed.board.components().iter().find(|c| c.designator == "R1");
        let c = c.unwrap();
        let nets: Vec<_> = ed
            .board
            .pads_of(c.id)
            .map(|p| (p.name.clone(), p.net))
            .collect();
        (
            c.position,
            c.rotation,
            c.side,
            nets,
            ed.board.bodies_of(c.id).count(),
        )
    };
    let before = place(&mut app);
    let m = app.apply_update_footprints(&w).unwrap();
    assert!(m.contains("1 part updated"), "{m}");
    let after = place(&mut app);
    assert_eq!(
        (&before.0, &before.1, &before.2, &before.3),
        (&after.0, &after.1, &after.2, &after.3)
    );
    assert_eq!((before.4, after.4), (0, 1));
    // the list is of the board before
    assert!(app
        .apply_update_footprints(&w)
        .unwrap_err()
        .contains("changed since"));
    assert!(app.compare_footprints(&board).unwrap().groups.is_empty());
    let ed = app.project.as_mut().unwrap().board_editor(&board).unwrap();
    assert!(ed.undo());
    assert_eq!(place(&mut app), before);
    let _ = std::fs::remove_dir_all(&base);
}

/// A part under an angle lies between the units of the board file: the exchange puts it on them, or the board could
/// not be saved.
#[test]
fn a_part_under_an_angle_is_saved_and_as_in_the_library_after_opening() {
    for (n, (deg, bottom)) in [(45.0, false), (45.0, true), (37.3, false), (22.5, true)]
        .into_iter()
        .enumerate()
    {
        let (base, mut app, board) = sample(&format!("turned{n}"));
        let prj = app.project.as_ref().unwrap().file.clone();
        app.open_document(&board);
        let p = app.project.as_mut().unwrap();
        let ed = p.board_editor(&board).unwrap();
        ed.edit_with("Turn", |b| {
            let c = b.board().component_by_designator("R1").unwrap().clone();
            if bottom {
                b.flip_component(c.id, c.position.x);
            }
            b.rotate_component(c.id, c.position, deg);
            tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, c.id);
        });
        p.save_board(&board).unwrap();
        let step = base.join("box.step");
        std::fs::write(&step, tr_io_refeda::sample::SAMPLE_MODEL_STEP).unwrap();
        let model = Model::open(&step).unwrap();
        p.set_footprint_model(LIB, "R0603", Some((&model, ModelPlace::default())))
            .unwrap();
        let w = app.compare_footprints(&board).unwrap();
        assert_eq!(w.groups[0].library, LIB);
        app.apply_update_footprints(&w).unwrap();
        let p = app.project.as_mut().unwrap();
        p.save_board(&board)
            .unwrap_or_else(|e| panic!("{deg} {bottom}: {e}"));
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        let w = app.compare_footprints(&board).unwrap();
        assert!(w.groups.is_empty(), "{deg} {bottom}: {:?}", w.groups);
        let _ = std::fs::remove_dir_all(&base);
    }
}
