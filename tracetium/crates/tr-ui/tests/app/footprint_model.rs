//! PCB Library › 3D Model…: a STEP file becomes the 3D model of a library footprint.
use std::path::PathBuf;
use tr_model::units::mm;
use tr_ui::footprint_model::{Model, ModelPlace};
use tr_ui::TracetiumApp;

/// The sample project with a STEP box of 1.6 × 0.8 × 0.45 mm beside it.
fn sample(tag: &str) -> (PathBuf, TracetiumApp, Model) {
    let base = std::env::temp_dir().join(format!(
        "tr-ui-footprint-model-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base).unwrap();
    let step = base.join("box.step");
    std::fs::write(&step, tr_io_refeda::sample::SAMPLE_MODEL_STEP).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let model = Model::open(&step).unwrap();
    (base, app, model)
}

const LIB: &str = "Sample.PcbLib";

#[test]
fn the_footprint_has_the_model_where_the_window_put_it() {
    let (base, mut app, model) = sample("place");
    let p = app.project.as_mut().unwrap();
    let place = ModelPlace {
        offset: [mm(1.0), mm(-2.0), mm(0.1)],
        rotation: [0.0, 0.0, 90.0],
    };
    let m = p
        .set_footprint_model(LIB, "R0603", Some((&model, place)))
        .unwrap();
    assert!(
        m.contains("3D model box.step (0.80 × 1.60 × 0.45 mm) attached (saved)"),
        "{m}"
    );
    let fp = p.load_fplib(LIB).as_ref().unwrap()[0].clone();
    let bodies: Vec<_> = fp.board.bodies().iter().collect();
    assert_eq!(bodies.len(), 1);
    // the outline is what is seen from above
    let b = bodies[0].outline.bbox();
    let near = |a: i64, b: f64| (a - mm(b)).abs() <= mm(0.001);
    assert!(near(b.min.x, 0.6) && near(b.max.x, 1.4), "{b:?}");
    assert!(near(b.min.y, -2.8) && near(b.max.y, -1.2), "{b:?}");
    // 0.45 mm of the box and 0.1 mm below it
    assert!(near(bodies[0].overall, 0.55), "{}", bodies[0].overall);
    // the sample says 20 mil: a height that is not from a model stays
    assert!(near(fp.height, 0.508), "{}", fp.height);
    let m = p.set_footprint_model(LIB, "R0603", None).unwrap();
    assert!(m.contains("1 3D body removed (saved)"), "{m}");
    assert!(p.set_footprint_model(LIB, "R0603", None).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

/// A footprint made in the panel has no height; its model gives it one, and the line for Messages says so.
#[test]
fn a_new_footprint_takes_the_height_of_its_model() {
    let (base, mut app, model) = sample("height");
    let p = app.project.as_mut().unwrap();
    p.add_footprint(LIB, "NEW").unwrap();
    let height = |p: &mut tr_ui::project::OpenProject| {
        let l = p.load_fplib(LIB).as_ref().unwrap();
        l.iter().find(|f| f.name == "NEW").unwrap().height
    };
    assert_eq!(height(p), 0);
    let mut put = |z: f64| {
        let place = ModelPlace {
            offset: [0, 0, mm(z)],
            ..Default::default()
        };
        let m = p
            .set_footprint_model(LIB, "NEW", Some((&model, place)))
            .unwrap();
        (m, height(p))
    };
    let (m, h) = put(0.0);
    assert!(
        m.ends_with("attached, height of the footprint 0.450 mm (saved)"),
        "{m}"
    );
    assert!((h - mm(0.45)).abs() <= mm(0.001));
    // placed anew 1 mm higher: the height follows
    let (m, h) = put(1.0);
    assert!(
        m.contains("1 3D body replaced, height of the footprint 1.450 mm"),
        "{m}"
    );
    assert!((h - mm(1.45)).abs() <= mm(0.001));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_model_that_cannot_be_used_leaves_the_library_as_it_was() {
    let (base, mut app, model) = sample("refused");
    let stl = base.join("part.step");
    std::fs::write(&stl, "solid part\nendsolid part\n").unwrap();
    let e = Model::open(&stl).err().unwrap();
    assert!(e.contains("part.step"), "{e}");
    assert!(Model::open(&base.join("none.step")).is_err());
    let p = app.project.as_mut().unwrap();
    let path = p.resolve(LIB);
    let before = std::fs::read(&path).unwrap();
    let far = ModelPlace {
        offset: [mm(900.0), 0, 0],
        rotation: [0.0; 3],
    };
    let mut refused = |name: &str, place| {
        p.set_footprint_model(LIB, name, Some((&model, place)))
            .unwrap_err()
    };
    assert!(refused("R0603", far).contains("at most 500 mm"));
    assert!(refused("NONE", ModelPlace::default()).contains("no footprint NONE"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_model_of_senseless_size_is_refused_and_the_library_stays() {
    let (base, mut app, _) = sample("huge");
    let p = app.project.as_mut().unwrap();
    let path = p.resolve(LIB);
    let before = std::fs::read(&path).unwrap();
    // the right side of the box far away: beyond the internal units, just over the limit, near the end of f32
    for far in ["9.3E10", "6000.", "3.E38"] {
        let text = tr_io_refeda::sample::SAMPLE_MODEL_STEP.replace("(0.8,", &format!("({far},"));
        assert_ne!(text, tr_io_refeda::sample::SAMPLE_MODEL_STEP);
        let step = base.join("huge.step");
        std::fs::write(&step, text).unwrap();
        let model = Model::open(&step).unwrap();
        let e = p
            .set_footprint_model(LIB, "R0603", Some((&model, ModelPlace::default())))
            .unwrap_err();
        assert!(e.contains("5000 mm"), "{far}: {e}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{far}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// A connector of the kind whose pads take a small corner of it: a preview fitted to the copper cut the outline off.
#[test]
fn the_preview_and_the_editor_show_the_whole_outline_not_only_the_pads() {
    use tr_model::{Layer, PadShape, Point, Side};
    let (base, mut app, model) = sample("outline");
    let path = app.project.as_ref().unwrap().resolve(LIB);
    let mut fp = tr_model::Board::builder(2, mm(1.6));
    for x in [-1.0, 1.0] {
        let at = Point::mm(x, 0.0);
        fp.add_smd_pad(
            None,
            "1",
            at,
            Layer::Copper(0),
            PadShape::round(mm(1.0)),
            None,
        );
    }
    let corners =
        [(-6.0, -2.0), (6.0, -2.0), (6.0, 9.0), (-6.0, 9.0)].map(|(x, y)| Point::mm(x, y));
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        fp.add_track(Layer::Overlay(Side::Top), a, b, mm(0.2), None);
    }
    let lib = std::fs::read(&path).unwrap();
    let fp = fp.build();
    tr_io_refeda::pcblib::add_pcblib_footprint_from(&lib, "CONN", "", 0, &fp, &path).unwrap();
    app.open_document(LIB);
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let p = h.state_mut().project.as_mut().unwrap();
    p.fplibs.remove(LIB);
    let names = p.load_fplib(LIB).as_ref().unwrap();
    let pick = names.iter().position(|f| f.name == "CONN").unwrap();
    p.lib_pick.insert(LIB.into(), pick);
    h.run();
    let seen = |h: &egui_kittest::Harness<'_, TracetiumApp>, key: &str, points: &[Point]| {
        let view = h.state().project.as_ref().unwrap().views[key];
        points
            .iter()
            .all(|p| view.screen.contains(view.to_screen(*p)))
    };
    assert!(seen(&h, "Sample.PcbLib#CONN", &corners), "preview");
    // a model that reaches over the outline is in the preview at once
    let place = ModelPlace {
        offset: [mm(30.0), 0, 0],
        ..Default::default()
    };
    let p = h.state_mut().project.as_mut().unwrap();
    p.set_footprint_model(LIB, "CONN", Some((&model, place)))
        .unwrap();
    h.run();
    let far = [corners[0], Point::mm(30.8, 0.4)];
    assert!(
        seen(&h, "Sample.PcbLib#CONN", &far),
        "preview with the model"
    );
    h.state_mut().open_document("Sample.PcbLib|CONN");
    h.run();
    assert!(seen(&h, "Sample.PcbLib|CONN", &far), "editor");
    let _ = std::fs::remove_dir_all(&base);
}
