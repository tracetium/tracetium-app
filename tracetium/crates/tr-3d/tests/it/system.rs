//! Several boards in one STEP file (`from_model::export_system_step`): the product tree, the names, the place of
//! every part, what is shared and what is reported.
use std::collections::{BTreeMap, HashMap};
use tr_3d::assembly::{SystemInstance, SystemReport};
use tr_3d::from_model::{
    export_board_step_bodies, export_system_step, ModelExportOptions, SystemBoardModel,
};
use tr_3d::geom::{v3, Transform};
use tr_3d::p21::{self, Param, StepFile};
use tr_3d::{check, scene, synth};

fn catalog() -> BTreeMap<String, StepFile> {
    synth::catalog()
        .into_iter()
        .map(|(k, f)| (k.to_string(), f))
        .collect()
}

fn board(name: &str, models: BTreeMap<String, StepFile>) -> SystemBoardModel {
    SystemBoardModel {
        name: name.into(),
        board: synth::model_board_with_bodies(),
        models,
    }
}

fn at(name: &str, board: usize, transform: Transform) -> SystemInstance {
    SystemInstance {
        name: name.into(),
        board,
        transform,
    }
}

fn export(boards: Vec<SystemBoardModel>, inst: &[SystemInstance]) -> (StepFile, SystemReport) {
    let (text, rep) = export_system_step(
        "Stack",
        boards,
        inst,
        &ModelExportOptions::default(),
        "stack.step",
        "2026-01-01T00:00:00",
        None,
    )
    .unwrap();
    let syntax = check::check_syntax(&text);
    assert!(syntax.ok(), "{syntax:?}");
    (p21::parse(&text).unwrap(), rep)
}

fn text(p: &Param) -> String {
    match p {
        Param::Str(s) => s.clone(),
        other => panic!("{other:?}"),
    }
}

/// Name of the product of a PRODUCT_DEFINITION.
fn product(f: &StepFile, pd: u64) -> String {
    let follow = |id: u64, ty: &str, i: usize| {
        f.get(id).unwrap().part(ty).unwrap().params[i]
            .as_ref_id()
            .unwrap()
    };
    let pdf = follow(pd, "PRODUCT_DEFINITION", 2);
    let p = follow(pdf, "PRODUCT_DEFINITION_FORMATION", 2);
    text(&f.get(p).unwrap().part("PRODUCT").unwrap().params[1])
}

/// Parent product → (instance name, child product) in file order.
fn tree(f: &StepFile) -> HashMap<String, Vec<(String, String)>> {
    let mut out: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for id in f.ids_of("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
        let r = f.get(id).unwrap();
        let p = &r.part("NEXT_ASSEMBLY_USAGE_OCCURRENCE").unwrap().params;
        let end = |i: usize| product(f, p[i].as_ref_id().unwrap());
        out.entry(end(3)).or_default().push((text(&p[1]), end(4)));
    }
    out
}

/// Where the parts of the one-board export are, in the board frame.
fn single(models: &BTreeMap<String, StepFile>) -> Vec<Transform> {
    let (text, _) = export_board_step_bodies(
        &synth::model_board_with_bodies(),
        models,
        &ModelExportOptions::default(),
        "b.step",
        "t",
    )
    .unwrap();
    scene::bodies(&p21::parse(&text).unwrap())
        .iter()
        .map(|b| b.transform)
        .collect()
}

#[test]
fn every_board_is_a_named_sub_assembly_with_its_named_parts() {
    let id = Transform::IDENTITY;
    let (f, rep) = export(
        vec![board("Carrier", catalog()), board("Cpu", catalog())],
        &[at("MB1", 0, id), at("MB2", 1, id), at("MB3", 1, id)],
    );
    let t = tree(&f);
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        t["Stack"],
        [
            pair("MB1", "Carrier"),
            pair("MB2", "Cpu"),
            pair("MB3", "Cpu")
        ]
    );
    for b in ["Carrier", "Cpu"] {
        let names: Vec<&str> = t[b].iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names[0], format!("{b} PCB"));
        for part in ["U1", "U2", "J1"] {
            assert!(names.contains(&part), "{b}: {part} in {names:?}");
        }
    }
    assert_eq!(rep.placed, 3);
    // X1's model is in no catalogue: named for both boards
    for b in &rep.boards {
        assert_eq!(b.as_ref().unwrap().skipped, ["X1"]);
    }
}

/// Each part is at (placement of the board) · (its place in the board's own export).
#[test]
fn parts_are_where_the_board_placement_puts_them() {
    let place = Transform::translation(v3(5.0, -7.0, 20.0)).then_after(&Transform::rot_x(180.0));
    let turned = Transform::translation(v3(0.0, 0.0, 40.0)).then_after(&Transform::rot_z(90.0));
    let (f, _) = export(
        vec![board("A", catalog())],
        &[at("MB1", 0, place), at("MB2", 0, turned)],
    );
    let one = single(&catalog());
    let got: Vec<Transform> = scene::bodies(&f).iter().map(|b| b.transform).collect();
    assert_eq!(got.len(), 2 * one.len());
    for p in [place, turned] {
        for t in &one {
            let want = p.then_after(t);
            assert!(got.iter().any(|g| g.approx_eq(&want, 1e-6)), "{want:?}");
        }
    }
    // by hand: the board's own solid lies upside down, its bottom face (z = 0) at 20 mm, its Y axis reversed
    let p = got[0].apply(v3(10.0, 3.0, 0.0));
    assert!((p - v3(15.0, -10.0, 20.0)).len() < 1e-9, "{p:?}");
    // a board used twice is in the file once
    let solids = |f: &StepFile| f.ids_of("MANIFOLD_SOLID_BREP").count();
    let (once, _) = export(
        vec![board("A", catalog())],
        &[at("MB1", 0, Transform::IDENTITY)],
    );
    assert_eq!(solids(&f), solids(&once));
}

/// Two boards that use one model id for different models keep their own; equal models are written once.
#[test]
fn model_ids_belong_to_their_board() {
    let mut other = catalog();
    other.insert("soic8".into(), catalog()["qfn16"].clone());
    let id = Transform::IDENTITY;
    let (f, rep) = export(
        vec![board("A", catalog()), board("B", other)],
        &[at("MB1", 0, id), at("MB2", 1, id)],
    );
    let t = tree(&f);
    let model = |b: &str, part: &str| t[b].iter().find(|(n, _)| n == part).unwrap().1.clone();
    assert_ne!(model("A", "U1"), model("B", "U1"));
    assert_eq!(model("A", "U2"), model("B", "U1"));
    assert_eq!(rep.boards[0].as_ref().unwrap().models_merged, 3); // + the extruded body
    assert_eq!(rep.boards[1].as_ref().unwrap().models_merged, 0);
    // a model only the other board has is missing here, not borrowed
    let mut none = catalog();
    none.remove("soic8");
    let (f, rep) = export(
        vec![board("A", catalog()), board("B", none)],
        &[at("MB1", 0, id), at("MB2", 1, id)],
    );
    assert!(tree(&f)["B"].iter().all(|(n, _)| n != "U1"));
    let skipped = &rep.boards[1].as_ref().unwrap().skipped;
    assert!(skipped.contains(&"U1".to_string()), "{skipped:?}");
}

#[test]
fn equal_board_names_are_told_apart_and_a_board_without_outline_is_reported() {
    let id = Transform::IDENTITY;
    let mut bare = board("Main", catalog());
    bare.board = tr_model::Board::builder(2, 0).build();
    let (f, rep) = export(
        vec![board("Main", catalog()), board("Main", catalog()), bare],
        &[at("MB1", 0, id), at("MB2", 1, id), at("MB3", 2, id)],
    );
    let t = tree(&f);
    let roots: Vec<_> = t["Stack"].iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(roots, ["Main", "Main (2)"]);
    assert!(rep.boards[2].is_err(), "{:?}", rep.boards[2]);
    assert_eq!(rep.placed, 2);
    let none = export_system_step(
        "S",
        vec![],
        &[],
        &ModelExportOptions::default(),
        "s.step",
        "t",
        None,
    );
    assert!(none.is_err());
}
