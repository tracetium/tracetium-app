//! Several boards in one STEP file (`from_model::export_system_step`): the product tree, the names, the place of
//! every part, what is shared and what is reported.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tr_3d::assembly::{SystemInstance, SystemReport};
use tr_3d::from_model::{
    export_board_step_bodies, export_system_step, ModelExportOptions, SystemBoardModel,
    SystemPartModel,
};
use tr_3d::geom::{v3, Transform};
use tr_3d::p21::{self, Param, StepFile};
use tr_3d::{check, scene, style, synth};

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
    export_with(boards, inst, vec![])
}

fn export_with(
    boards: Vec<SystemBoardModel>,
    inst: &[SystemInstance],
    parts: Vec<SystemPartModel>,
) -> (StepFile, SystemReport) {
    let (text, rep) = export_system_step(
        "Stack",
        boards,
        inst,
        parts,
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

fn part(name: &str, file: &str, model: &StepFile, transform: Transform) -> SystemPartModel {
    SystemPartModel {
        name: name.into(),
        file: file.into(),
        model: Arc::new(model.clone()),
        colour: None,
        transform,
    }
}

/// The model without the styles that colour its bodies.
fn uncoloured(mut f: StepFile) -> StepFile {
    let styles = "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION";
    f.entities
        .retain(|_, r| !r.is("STYLED_ITEM") && !r.is(styles));
    assert!(style::item_colours(&f).is_empty());
    f
}

/// `a` and `b` side by side in one file, each a root product of its own.
fn two_roots(a: &StepFile, b: &StepFile) -> StepFile {
    let mut f = a.clone();
    let by = a.max_id();
    for (id, r) in &b.entities {
        let mut r = r.clone();
        r.map_refs(&|id| id + by);
        f.entities.insert(id + by, r);
    }
    f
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
        vec![],
        &ModelExportOptions::default(),
        "s.step",
        "t",
        None,
    );
    assert!(none.is_err());
}

/// Mechanical parts stand beside the boards under their designators, where their placement puts them.
#[test]
fn mechanical_parts_are_placed_beside_the_boards_and_one_file_is_written_once() {
    let wheel = synth::cylinder_part(4.0, 2.0);
    let left = Transform::translation(v3(1.0, 2.0, 3.0)).then_after(&Transform::rot_x(90.0));
    let right = Transform::translation(v3(50.0, 2.0, 3.0));
    let (f, rep) = export_with(
        vec![board("A", catalog())],
        &[at("MB1", 0, Transform::IDENTITY)],
        vec![
            part("Left", "wheel.step", &wheel, left),
            part("Right", "wheel.step", &wheel, right),
        ],
    );
    assert_eq!(rep.parts, [Ok(vec![]), Ok(vec![])]);
    let t = tree(&f);
    let names: Vec<&str> = t["Stack"].iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["MB1", "Left", "Right"]);
    let bodies = scene::bodies(&f);
    let two = &bodies[bodies.len() - 2..];
    assert_eq!(two[0].item, two[1].item);
    // by hand: (1, 0, 2) stands up about X to (1, -2, 0)
    let p = two[0].transform.apply(v3(1.0, 0.0, 2.0));
    assert!((p - v3(2.0, 0.0, 3.0)).len() < 1e-9, "{p:?}");
    assert!(two[1].transform.approx_eq(&right, 1e-9));
}

#[test]
fn every_root_product_of_a_mechanical_part_is_in_the_file() {
    let both = two_roots(
        &synth::box_part(10.0, 5.0, 2.0),
        &synth::cylinder_part(1.0, 8.0),
    );
    let place = Transform::translation(v3(0.0, 0.0, 9.0));
    // an assembly of mechanical parts alone is written too
    let (f, _) = export_with(vec![], &[], vec![part("Case", "case.step", &both, place)]);
    let names: Vec<String> = tree(&f)["Stack"].iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, ["Case", "Case (2)"]);
    let bodies = scene::bodies(&f);
    assert_eq!(bodies.len(), 2);
    assert_ne!(bodies[0].item, bodies[1].item);
    assert!(bodies.iter().all(|b| b.transform.approx_eq(&place, 1e-9)));
}

/// The colour of the assembly replaces those of the file, also where the file has none.
#[test]
fn a_part_has_the_colour_the_assembly_gives_it() {
    let red = [1.0, 0.25, 0.0];
    for (what, model) in [
        (
            "without colours",
            uncoloured(synth::box_part(10.0, 5.0, 2.0)),
        ),
        ("with colours", synth::chip_0603()),
    ] {
        let id = Transform::IDENTITY;
        let mut painted = part("Red", "x.step", &model, id);
        painted.colour = Some(red);
        let (f, _) = export_with(
            vec![],
            &[],
            vec![part("Plain", "x.step", &model, id), painted],
        );
        let was = style::item_colours(&model);
        let is = style::item_colours(&f);
        let bodies = scene::bodies(&f);
        let n = bodies.len() / 2;
        assert!(n > 0 && bodies.len() == 2 * n);
        let of = |b: &scene::Body| is.get(&b.item).copied();
        for (i, b) in bodies[n..].iter().enumerate() {
            assert_eq!(of(b), Some(red.map(|v| v as f32)), "{what}, body {i}");
        }
        let plain: Vec<_> = bodies[..n].iter().map(of).collect();
        let source: Vec<_> = scene::bodies(&model)
            .iter()
            .map(|b| was.get(&b.item).copied())
            .collect();
        assert_eq!(plain, source, "{what}");
    }
}

#[test]
fn a_mechanical_part_without_a_shape_is_reported_and_the_rest_is_written() {
    let id = Transform::IDENTITY;
    let empty = StepFile::default();
    let good = synth::box_part(1.0, 1.0, 1.0);
    let parts = vec![
        part("Bad", "bad.step", &empty, id),
        part("Good", "good.step", &good, id),
    ];
    let (f, rep) = export_with(vec![], &[], parts);
    assert!(
        rep.parts[0].is_err() && rep.parts[1].is_ok(),
        "{:?}",
        rep.parts
    );
    assert_eq!(scene::bodies(&f).len(), 1);
}

/// Nothing but parts without a shape: an error that names each, so no empty file takes the place of an older one.
#[test]
fn an_export_with_nothing_in_it_is_an_error() {
    let empty = StepFile::default();
    let mut bare = board("Main", catalog());
    bare.board = tr_model::Board::builder(2, 0).build();
    for (boards, inst) in [
        (vec![], vec![]),
        (vec![bare], vec![at("MB1", 0, Transform::IDENTITY)]),
    ] {
        let why = export_system_step(
            "S",
            boards,
            &inst,
            vec![part("Case", "case.step", &empty, Transform::IDENTITY)],
            &ModelExportOptions::default(),
            "s.step",
            "t",
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(why.starts_with("nothing to export – "), "{why}");
        assert!(why.contains("Case: "), "{why}");
    }
}

#[test]
fn a_further_root_product_never_takes_the_name_of_another_part() {
    let small = synth::box_part(1.0, 1.0, 1.0);
    let both = two_roots(&small, &synth::cylinder_part(1.0, 8.0));
    let id = Transform::IDENTITY;
    let parts = vec![
        part("Case", "case.step", &both, id),
        part("Case (2)", "small.step", &small, id),
    ];
    let (f, _) = export_with(vec![], &[], parts);
    let names: Vec<String> = tree(&f)["Stack"].iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, ["Case", "Case (3)", "Case (2)"]);
}

/// A file may use the highest record number there is.
#[test]
fn a_model_with_the_highest_record_number_is_recoloured() {
    let mut model = synth::box_part(1.0, 1.0, 1.0);
    let point = model.ids_of("CARTESIAN_POINT").next().unwrap();
    let last = model.get(point).unwrap().clone();
    model.entities.insert(u64::MAX, last);
    let mut p = part("Red", "x.step", &model, Transform::IDENTITY);
    p.colour = Some([1.0, 0.0, 0.0]);
    let (f, _) = export_with(vec![], &[], vec![p]);
    let body = &scene::bodies(&f)[0];
    let colours = style::item_colours(&f);
    assert_eq!(colours.get(&body.item), Some(&[1.0, 0.0, 0.0]));
}

/// A colour does not hide damage: with any one record missing, the painted part is taken or refused as the plain one.
#[test]
fn a_damaged_part_is_refused_with_a_colour_as_without() {
    let whole = uncoloured(synth::box_part(1.0, 1.0, 1.0));
    let id = Transform::IDENTITY;
    let good = synth::cylinder_part(1.0, 1.0);
    let mut refused = 0;
    for gone in whole.entities.keys() {
        let mut model = whole.clone();
        model.entities.remove(gone);
        let mut painted = part("Red", "x.step", &model, id);
        painted.colour = Some([1.0, 0.0, 0.0]);
        let parts = vec![
            part("Plain", "x.step", &model, id),
            painted,
            part("Good", "good.step", &good, id),
        ];
        let (_, rep) = export_with(vec![], &[], parts);
        let ok: Vec<bool> = rep.parts.iter().map(|p| p.is_ok()).collect();
        assert_eq!(ok[0], ok[1], "without #{gone}: {:?}", rep.parts);
        refused += usize::from(!ok[0]);
    }
    assert!(refused > 30, "{refused} of {}", whole.entities.len());
}
