//! Tessellated (AP242) geometry: own triangle copy, all index conventions,
//! placement inside a board assembly, coverage classification.
use std::collections::BTreeMap;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::geom::Transform;
use tr_3d::mesh::{tessellate, MeshOptions, Support};
use tr_3d::{brep, synth};

#[test]
fn tessellated_box_meshes_exactly() {
    let f = synth::tessellated_box(2.0, 1.0, 0.5, 1.2);
    let text = f.to_string();
    assert!(check_syntax(&text).ok());
    assert!(text.contains("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"));
    let (m, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.bodies, 2, "{}", cov.report());
    assert_eq!((cov.faces, cov.faces_failed), (7, 0), "{}", cov.report());
    assert_eq!(m.triangles(), 12 + 4);
    let exact = 2.0 * 1.0 * 0.5 + 1.2f64.powi(3) / 6.0;
    assert!(
        (m.volume() - exact).abs() / exact < 1e-6,
        "volume {} vs {exact}",
        m.volume()
    ); // also proves outward orientation
    assert!(cov.unsupported().is_empty(), "{:?}", cov.unsupported());
    assert_eq!(
        cov.entities.get("TRIANGULATED_FACE").and_then(|e| e.1),
        Some(Support::Structure)
    );
    // given normals are used and point outwards (back face: +Y, right face: +X)
    assert!(m.normals.contains(&[0.0, 1.0, 0.0]) && m.normals.contains(&[1.0, 0.0, 0.0]));
}

#[test]
fn malformed_tessellation_reported() {
    let text = synth::tessellated_box(1.0, 1.0, 1.0, 1.0)
        .to_string()
        .replace("((1,2,6),(1,6,5))", "((1,2,6),(1,6,99))");
    let (_, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 1, "{}", cov.report());
}

#[test]
fn tessellated_model_in_assembly() {
    let board = BoardSpec {
        name: "B".into(),
        outline: brep::rect(0.0, 0.0, 20.0, 20.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let mut models = BTreeMap::new();
    models.insert("t".to_string(), synth::tessellated_box(2.0, 1.0, 0.5, 1.0));
    let pls = vec![
        Placement {
            refdes: "T1".into(),
            model: "t".into(),
            x: 5.0,
            y: 5.0,
            rotation_deg: 90.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "T2".into(),
            model: "t".into(),
            x: 15.0,
            y: 15.0,
            rotation_deg: 0.0,
            side: Side::Bottom,
            model_offset: Transform::IDENTITY,
        },
    ];
    let (text, rep) = export_assembly(&board, &models, &pls, "t", "t").unwrap();
    assert_eq!(rep.instances, 2);
    assert!(check_syntax(&text).ok());
    let f = tr_3d::p21::parse(&text).unwrap();
    assert!(check_solids(&f).iter().all(|s| s.errors.is_empty()));
    let (m, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 0);
    let exact = 20.0 * 20.0 * 1.6 + 2.0 * (1.0 + 1.0 / 6.0);
    assert!(
        (m.volume() - exact).abs() / exact < 1e-6,
        "{} vs {exact}",
        m.volume()
    );
    let (lo, hi) = m.bbox().unwrap();
    assert!(
        (lo[2] + 1.0).abs() < 1e-5 && (hi[2] - 2.6).abs() < 1e-5,
        "{lo:?} {hi:?}"
    ); // tet height 1 on both sides
}

/// FACETED_BREP "picture frame" (4×4 square with a 2×2 through hole, height
/// 1): top and bottom faces have an outer and an inner POLY_LOOP.
#[test]
fn faceted_faces_with_holes() {
    let mut ents: Vec<String> = vec![];
    let mut id = 0usize;
    let mut add = |s: String, ents: &mut Vec<String>| {
        id += 1;
        ents.push(format!("#{id}={s};"));
        id
    };
    let sq = |a: f64, b: f64| [[a, a], [b, a], [b, b], [a, b]];
    let (o, i) = (sq(0.0, 4.0), sq(1.0, 3.0));
    let mut pid = |p: [f64; 2], z: f64, ents: &mut Vec<String>| {
        add(
            format!("CARTESIAN_POINT('',({:.1},{:.1},{z:.1}))", p[0], p[1]),
            ents,
        )
    };
    let ob: Vec<usize> = o.iter().map(|&p| pid(p, 0.0, &mut ents)).collect();
    let ot: Vec<usize> = o.iter().map(|&p| pid(p, 1.0, &mut ents)).collect();
    let ib: Vec<usize> = i.iter().map(|&p| pid(p, 0.0, &mut ents)).collect();
    let it: Vec<usize> = i.iter().map(|&p| pid(p, 1.0, &mut ents)).collect();
    let mut faces = vec![];
    let lst = |v: &[usize]| {
        v.iter()
            .map(|x| format!("#{x}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut face =
        |loops: Vec<(Vec<usize>, bool)>, ents: &mut Vec<String>, faces: &mut Vec<usize>| {
            let mut bs = vec![];
            for (k, (l, _)) in loops.iter().enumerate() {
                let pl = add(format!("POLY_LOOP('',({}))", lst(l)), ents);
                let kind = if k == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                bs.push(add(format!("{kind}('',#{pl},.T.)"), ents));
            }
            faces.push(add(format!("FACE('',({}))", lst(&bs)), ents));
        };
    let rev = |v: &[usize]| v.iter().rev().copied().collect::<Vec<_>>();
    // top: outer CCW, hole CW (seen from +Z); bottom: reversed
    face(
        vec![(ot.clone(), true), (rev(&it), true)],
        &mut ents,
        &mut faces,
    );
    face(
        vec![(rev(&ob), true), (ib.clone(), true)],
        &mut ents,
        &mut faces,
    );
    for k in 0..4 {
        let j = (k + 1) % 4;
        face(
            vec![(vec![ob[k], ob[j], ot[j], ot[k]], true)],
            &mut ents,
            &mut faces,
        ); // outer walls face out
        face(
            vec![(vec![ib[j], ib[k], it[k], it[j]], true)],
            &mut ents,
            &mut faces,
        ); // inner walls face the hole
    }
    let sh = add(format!("CLOSED_SHELL('',({}))", lst(&faces)), &mut ents);
    add(format!("FACETED_BREP('frame',#{sh})"), &mut ents);
    let text = format!("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('f','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n", ents.join("\n"));
    let (m, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!((cov.faces, cov.faces_failed), (10, 0), "{}", cov.report());
    assert!((m.volume() - 12.0).abs() < 1e-5, "volume {}", m.volume());
}

/// Run 18: faces cloned under new ids (a hostile or broken writer listing a
/// copy of every face) are meshed once per content, the copies reused –
/// identical triangles, counted in `faces_shared`, and no N-fold time.
#[test]
fn cloned_faces_are_meshed_once() {
    use tr_3d::p21::{Param, Record};
    let text = tr_3d::synth::revolved_torus(3.0, 1.0, true).to_string();
    let o = tr_3d::mesh::MeshOptions {
        own_only: true,
        // Q-226 nominal work clock: on the wall clock the 4 s own budget cut one copy's refinement on the busy
        // build machine (desktop run 50460779559: 665310 triangles vs 5 x 129452), so the counts below were load-
        // dependent; the nominal clock ends a budget after the same work at every load
        nominal_clock: Some(100),
        ..tr_3d::mesh::MeshOptions::with_tolerance(1e-4, 2e-3)
    };
    let (m1, c1) = tr_3d::mesh::tessellate(&text, &o).unwrap();
    assert_eq!(c1.faces_shared, 0);
    // every face of every shell listed with 4 more clones (name changed too)
    let mut f = tr_3d::p21::parse(&text).unwrap();
    let shells: Vec<u64> = f.ids_of("CLOSED_SHELL").collect();
    let mut next = f.max_id() + 1;
    let mut n_faces = 0;
    for sid in shells {
        let faces: Vec<u64> = f.get(sid).unwrap().params()[1]
            .as_list()
            .unwrap()
            .iter()
            .filter_map(|p| p.as_ref_id())
            .collect();
        n_faces += faces.len();
        let mut list: Vec<Param> = faces.iter().map(|&i| Param::Ref(i)).collect();
        for &fid in &faces {
            for k in 0..4 {
                let mut r: Record = f.get(fid).unwrap().clone();
                if let Record::Simple(p) = &mut r {
                    p.params[0] = Param::text(&format!("clone {k}"));
                }
                f.entities.insert(next, r);
                list.push(Param::Ref(next));
                next += 1;
            }
        }
        if let Record::Simple(p) = f.entities.get_mut(&sid).unwrap() {
            p.params[1] = Param::List(list);
        }
    }
    let t = std::time::Instant::now();
    let (m5, c5) = tr_3d::mesh::tessellate(&f.to_step(), &o).unwrap();
    eprintln!(
        "cloned faces: {} ms, {}",
        t.elapsed().as_millis(),
        c5.report()
    );
    assert_eq!(c5.faces_shared, 4 * n_faces);
    assert_eq!(c5.faces, 5 * n_faces);
    assert_eq!(m5.triangles(), 5 * m1.triangles());
}
