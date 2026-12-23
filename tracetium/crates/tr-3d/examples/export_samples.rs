//! Write the synthetic models, a sample board and a sample assembly to a
//! directory (argument 1) for black-box checks with external readers, plus
//! the 3D view outputs (.glb per model and the instanced board scene).
use std::collections::BTreeMap;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::from_model::{board_spec, export_board_step, ModelExportOptions, ModelRef};
use tr_3d::glb::write_glb;
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::view::board_scene;
use tr_3d::{brep, geom::Transform, p21, synth};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output dir"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut models = BTreeMap::new();
    for (n, f) in synth::catalog() {
        std::fs::write(dir.join(format!("{n}.step")), f.to_string()).unwrap();
        models.insert(n.to_string(), p21::parse(&f.to_string()).unwrap());
    }
    let board = BoardSpec {
        name: "BOARD".into(),
        outline: brep::rounded_rect(0.0, 0.0, 50.0, 40.0, 3.0),
        cutouts: vec![brep::rounded_rect(20.0, 15.0, 30.0, 18.0, 1.5)],
        holes: vec![
            (4.0, 4.0, 3.2),
            (46.0, 4.0, 3.2),
            (46.0, 36.0, 3.2),
            (4.0, 36.0, 3.2),
        ],
        slots: vec![(30.0, 30.0, 36.0, 33.0, 1.2)],
        thickness: 1.6,
        color: Some([0.05, 0.35, 0.1]),
    };
    let mk = |r: &str, m: &str, x, y, rot, side| Placement {
        refdes: r.into(),
        model: m.into(),
        x,
        y,
        rotation_deg: rot,
        side,
        model_offset: Transform::IDENTITY,
    };
    let pls = vec![
        mk("U1", "qfn16", 15.0, 10.0, 0.0, Side::Top),
        mk("U2", "soic8", 35.0, 10.0, 90.0, Side::Top),
        mk("U3", "soic8", 35.0, 25.0, 45.0, Side::Bottom),
        mk("C1", "c0603", 10.0, 30.0, 0.0, Side::Top),
        mk("C2", "c0603", 13.0, 30.0, 0.0, Side::Bottom),
        mk("J1", "conn4", 25.0, 5.0, 180.0, Side::Top),
        mk("X1", "bspline", 5.0, 12.0, 0.0, Side::Top),
        mk("M1", "nested", 40.0, 33.0, 30.0, Side::Bottom),
    ];
    let (b, _) = export_assembly(
        &board,
        &BTreeMap::new(),
        &[],
        "board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("board.step"), b).unwrap();
    let (a, rep) = export_assembly(
        &board,
        &models,
        &pls,
        "assembly.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("assembly.step"), a).unwrap();
    eprintln!("{rep:?}");
    // 3D view outputs: per-model cached-style .glb and the instanced board scene
    let opts = MeshOptions::default();
    let mut meshes = BTreeMap::new();
    for (n, f) in &models {
        let (m, _) = tessellate(&f.to_string(), &opts).unwrap();
        std::fs::write(dir.join(format!("{n}.glb")), write_glb(&m)).unwrap();
        meshes.insert(n.clone(), m);
    }
    let (g, srep) = board_scene(&board, &pls, &meshes, 0.01);
    std::fs::write(dir.join("scene.glb"), g).unwrap();
    eprintln!("{srep:?}");
    // board from the shared document model (tr-model)
    let mb = synth::model_board();
    let resolve = |c: &tr_model::Component| {
        let key = match c.footprint.as_str() {
            "SOIC8" => "soic8",
            "QFN16" => "qfn16",
            "HDR4" => "conn4",
            _ => return None,
        };
        Some(ModelRef {
            key: key.into(),
            offset: Transform::IDENTITY,
        })
    };
    let opts = ModelExportOptions::default();
    let (t, mrep) = export_board_step(
        &mb,
        &models,
        resolve,
        &opts,
        "model_board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("model_board.step"), t).unwrap();
    eprintln!("{mrep:?}");
    let (spec, _) = board_spec(&mb, &opts);
    let (pls, _) = tr_3d::from_model::placements(&mb, resolve);
    let (g, _) = board_scene(&spec, &pls, &meshes, 0.01);
    std::fs::write(dir.join("model_scene.glb"), g).unwrap();
    // tr-model 0.3.0 3D bodies (STEP + extruded)
    let bb = synth::model_board_with_bodies();
    let (t, brep_) = tr_3d::from_model::export_board_step_bodies(
        &bb,
        &models,
        &opts,
        "bodies_board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("bodies_board.step"), t).unwrap();
    eprintln!("{brep_:?}");
    let (g, _) = tr_3d::from_model::bodies_scene(&bb, &meshes, &opts, 0.01);
    std::fs::write(dir.join("bodies_scene.glb"), g).unwrap();
    // outer-layer artwork (copper incl. exposed / masked colours, silkscreen)
    let ((g, _), _) = tr_3d::from_model::bodies_scene_layers(
        &bb,
        &meshes,
        &opts,
        Some(&tr_3d::layers::LayerArtOptions::default()),
        0.01,
    );
    std::fs::write(dir.join("bodies_scene_layers.glb"), g).unwrap();
    let ((g, _), _) = tr_3d::from_model::bodies_scene_layers(
        &synth::artwork_board(),
        &BTreeMap::new(),
        &opts,
        Some(&tr_3d::layers::LayerArtOptions::default()),
        0.01,
    );
    std::fs::write(dir.join("artwork_scene.glb"), g).unwrap();
    let lopts = tr_3d::from_model::ModelExportOptions {
        layers: Some(tr_3d::layers::LayerArtOptions::default()),
        ..opts.clone()
    };
    let (t, _) = tr_3d::from_model::export_board_step_bodies(
        &synth::artwork_board(),
        &BTreeMap::new(),
        &lopts,
        "artwork_board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("artwork_board.step"), t).unwrap();
    // solder mask (tr-geom booleans) + merged copper
    let mo = tr_3d::layers::LayerArtOptions {
        mask: Some(Default::default()),
        ..Default::default()
    };
    let ((g, _), _) = tr_3d::from_model::bodies_scene_layers(
        &synth::artwork_board(),
        &BTreeMap::new(),
        &opts,
        Some(&mo),
        0.01,
    );
    std::fs::write(dir.join("artwork_mask_scene.glb"), g).unwrap();
    let mopts = tr_3d::from_model::ModelExportOptions {
        layers: Some(mo),
        ..opts.clone()
    };
    let (t, _) = tr_3d::from_model::export_board_step_bodies(
        &synth::artwork_board(),
        &BTreeMap::new(),
        &mopts,
        "artwork_mask.step",
        "2026-10-31T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("artwork_mask.step"), t).unwrap();
    // tr-model 0.10 texts: TrueType (stroke font) and inverted (box minus strokes), turned and mirrored
    {
        let mut b = tr_model::Board::builder(2, tr_model::mm(1.6));
        b.outline(tr_model::Contour::rect(tr_model::Rect::new(
            tr_model::Point::mm(0.0, 0.0),
            tr_model::Point::mm(30.0, 20.0),
        )));
        let specs = [
            (
                tr_model::Layer::Overlay(tr_model::Side::Top),
                3.0,
                3.0,
                "INV 42",
                0.0,
                false,
                true,
                false,
            ),
            (
                tr_model::Layer::Overlay(tr_model::Side::Bottom),
                25.0,
                5.0,
                "MIRROR",
                30.0,
                true,
                true,
                false,
            ),
            (
                tr_model::Layer::Overlay(tr_model::Side::Top),
                3.0,
                12.0,
                "TrueType 10uF",
                0.0,
                false,
                false,
                true,
            ),
            (
                tr_model::Layer::Copper(0),
                15.0,
                15.0,
                "CU",
                90.0,
                false,
                true,
                true,
            ),
        ];
        for (layer, x, y, txt, rot, mir, inv, tt) in specs {
            let id = b.add_text(layer, tr_model::Point::mm(x, y), tr_model::mm(1.5), txt);
            let t = b.text_mut(id).unwrap();
            t.stroke_width = tr_model::mm(0.2);
            t.rotation = rot;
            t.mirrored = mir;
            t.inverted = inv.then(|| (tr_model::mm(0.3), tr_model::mm(0.3)));
            if tt {
                t.font = tr_model::Font::TrueType {
                    name: "Arial".into(),
                    bold: false,
                    italic: false,
                };
            }
        }
        let (t, _) = tr_3d::from_model::export_board_step_bodies(
            &b.build(),
            &BTreeMap::new(),
            &mopts,
            "texts_inverted.step",
            "2026-11-02T00:00:00",
        )
        .unwrap();
        std::fs::write(dir.join("texts_inverted.step"), t).unwrap();
    }
    // own-mesher paths with kept T-junction slivers / boundary-preserving
    // fallback refinement: cut-out touching the board edge (untangled caps),
    // forced ear-clip fallback, torus periodic in u and v
    let touch = BoardSpec {
        name: "TOUCH".into(),
        outline: brep::polygon(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]),
        cutouts: vec![brep::polygon(&[
            [5.0, 0.0],
            [7.0, 2.0],
            [5.0, 4.0],
            [3.0, 2.0],
        ])],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let (t, _) = export_assembly(
        &touch,
        &BTreeMap::new(),
        &[],
        "touch.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    std::fs::write(dir.join("touch_board.step"), &t).unwrap();
    let (m, _) = tessellate(
        &t,
        &MeshOptions {
            own_only: true,
            ..MeshOptions::default()
        },
    )
    .unwrap();
    std::fs::write(dir.join("touch_board.glb"), write_glb(&m)).unwrap();
    let (m, _) = tessellate(
        &synth::filleted_box(4.0, 3.0, 1.0, 0.5).to_string(),
        &MeshOptions {
            own_only: true,
            force_fallback: true,
            ..MeshOptions::default()
        },
    )
    .unwrap();
    std::fs::write(dir.join("fillet_fallback.glb"), write_glb(&m)).unwrap();
    let rt = synth::revolved_torus(3.0, 1.0, true).to_string();
    std::fs::write(dir.join("revolved_torus.step"), &rt).unwrap();
    let (m, _) = tessellate(&rt, &MeshOptions::default()).unwrap();
    std::fs::write(dir.join("revolved_torus.glb"), write_glb(&m)).unwrap();
}
