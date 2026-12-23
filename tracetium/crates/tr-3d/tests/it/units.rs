//! Per-representation length units: inch models alone, inside assemblies
//! (translations converted too) and merged into a millimetre board assembly.
use std::collections::BTreeMap;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::geom::{v3, Transform};
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::{brep, synth, units};

fn bbox(text: &str) -> ([f32; 3], [f32; 3]) {
    let (m, cov) = tessellate(text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 0);
    m.bbox().unwrap()
}

fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= eps)
}

#[test]
fn inch_unit_detected() {
    let f = synth::to_inch(&synth::box_part(1.0, 2.0, 3.0));
    assert_eq!(units::file_unit_mm(&f), Some(25.4));
    assert_eq!(
        units::file_unit_mm(&synth::box_part(1.0, 2.0, 3.0)),
        Some(1.0)
    );
}

#[test]
fn inch_models_scale_with_their_placements() {
    for (name, f) in [
        ("box", synth::box_part(1.0, 2.0, 3.0)),
        ("nested", synth::nested_assembly()),
        ("soic", synth::soic(8)),
    ] {
        let (lo, hi) = bbox(&f.to_string());
        let (li, hi_i) = bbox(&synth::to_inch(&f).to_string());
        let s = |p: [f32; 3]| p.map(|x| x * 25.4);
        assert!(
            close(li, s(lo), 1e-3) && close(hi_i, s(hi), 1e-3),
            "{name}: inch {li:?}..{hi_i:?} vs mm×25.4 {:?}..{:?}",
            s(lo),
            s(hi)
        );
    }
}

#[test]
fn inch_model_in_mm_board_assembly() {
    let board = BoardSpec {
        name: "B".into(),
        outline: brep::rect(0.0, 0.0, 100.0, 80.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let mut models = BTreeMap::new();
    models.insert(
        "inch_box".to_string(),
        synth::to_inch(&synth::box_part(1.0, 0.5, 0.25)),
    );
    models.insert(
        "inch_pair".to_string(),
        synth::to_inch(&synth::nested_assembly()),
    );
    let pls = vec![
        Placement {
            refdes: "A".into(),
            model: "inch_box".into(),
            x: 50.0,
            y: 40.0,
            rotation_deg: 0.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "B".into(),
            model: "inch_pair".into(),
            x: 60.0,
            y: 10.0,
            rotation_deg: 0.0,
            side: Side::Bottom,
            model_offset: Transform::translation(v3(0.0, 0.0, 0.0)),
        },
    ];
    let (text, rep) = export_assembly(&board, &models, &pls, "mix", "t").unwrap();
    assert!(
        rep.warnings.iter().any(|w| w.contains("25.4")),
        "{:?}",
        rep.warnings
    );
    let (lo, hi) = bbox(&text);
    // box: 25.4 × 12.7 × 6.35 mm centred on (50, 40) on top
    assert!((hi[2] - (1.6 + 6.35)).abs() < 1e-3, "top {hi:?}");
    // pair on the bottom: bricks 2 × 1 × 0.5 in, second lifted 0.5 in → 1 in = 25.4 mm below the board
    assert!((lo[2] + 25.4).abs() < 1e-3, "bottom {lo:?}");
    assert!(lo[0] >= -1e-3 && hi[0] <= 100.0 + 1e-3);
}
