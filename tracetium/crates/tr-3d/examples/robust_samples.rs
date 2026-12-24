//! Writes the robustness samples for the external black boxes:
//! `cargo run --release --example robust_samples -- <dir>`.
//! dangling.step (model with a reference to a missing entity, written as `$`),
//! openings.step (board whose invalid openings were dropped), degenerate_<n>.step
//! (random degenerate boards that exported), mutated_<n>.step (assemblies with
//! mutated component models that still exported), pruned.step (models with
//! damaged records outside the shape, removed before merging).
use std::collections::BTreeMap;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::fuzz::{corpus, mutate, Rng, ALL};
use tr_3d::geom::Transform;
use tr_3d::{brep, p21, synth};

fn main() {
    let dir = std::env::args().nth(1).expect("output dir");
    std::fs::create_dir_all(&dir).unwrap();
    let ts = "2026-10-31T00:00:00";
    let place = |r: &str, m: &str, x: f64, side: Side| Placement {
        refdes: r.into(),
        model: m.into(),
        x,
        y: 10.0,
        rotation_deg: 30.0,
        side,
        model_offset: Transform::IDENTITY,
    };
    let board = BoardSpec {
        name: "B".into(),
        outline: brep::rect(0.0, 0.0, 40.0, 30.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: Some([0.1, 0.4, 0.1]),
    };
    // dangling reference
    let mut m = synth::chip_0603();
    let style = m.ids_of("STYLED_ITEM").next().unwrap();
    if let Some(p) = m
        .entities
        .get_mut(&style)
        .and_then(|r| r.part_mut("STYLED_ITEM"))
    {
        p.params[2] = p21::Param::Ref(999_999);
    }
    let mut models = BTreeMap::new();
    models.insert("m".to_string(), m);
    let (t, _) = export_assembly(
        &board,
        &models,
        &[place("R1", "m", 10.0, Side::Top)],
        "dangling.step",
        ts,
    )
    .unwrap();
    std::fs::write(format!("{dir}/dangling.step"), t).unwrap();
    // dropped openings
    let mut b = board.clone();
    b.holes = vec![
        (5.0, 5.0, 2.0),
        (6.0, 5.0, 2.0),
        (9.0, 5.0, 2.0),
        (11.0, 5.0, 2.0),
        (50.0, 5.0, 1.0),
        (39.8, 15.0, 1.0),
        (30.0, 15.0, 1.0),
    ];
    b.cutouts = vec![
        brep::rect(25.0, 10.0, 35.0, 20.0),
        brep::polygon(&[[20.0, 0.0], [22.0, 3.0], [18.0, 3.0]]),
    ];
    b.slots = vec![(5.0, 25.0, 15.0, 25.0, 1.0), (24.0, 15.0, 36.0, 15.0, 1.0)];
    let (t, rep) = export_assembly(&b, &BTreeMap::new(), &[], "openings.step", ts).unwrap();
    eprintln!("openings: {} warnings", rep.warnings.len());
    std::fs::write(format!("{dir}/openings.step"), t).unwrap();
    // damage outside the shape: removed before merging (vet::prune)
    let mut base_m = synth::chip_0603();
    // a damaged colour that one solid uses: only that styled item goes
    let col = base_m.ids_of("COLOUR_RGB").next().unwrap();
    if let Some(p) = base_m
        .entities
        .get_mut(&col)
        .and_then(|r| r.part_mut("COLOUR_RGB"))
    {
        p.params[1] = p21::Param::Real(1e305);
    }
    let base = base_m.entities.keys().max().unwrap() + 100;
    let extra = [
        format!("#{base}=CARTESIAN_POINT('',(1.E301,0.,0.));"),
        format!("#{}=PROPERTY_DEFINITION('p','',#{});", base + 1, base + 50),
        format!("#{}=COLOUR_RGB('',1.E305,0.,0.);", base + 2),
        format!("#{}=FILL_AREA_STYLE_COLOUR('',#{});", base + 3, base + 2),
    ];
    let t = base_m.to_string().replacen(
        "ENDSEC;\nEND-ISO",
        &format!("{}\nENDSEC;\nEND-ISO", extra.join("\n")),
        1,
    );
    let mut models = BTreeMap::new();
    models.insert("m".to_string(), p21::parse(&t).unwrap());
    let pls = [
        place("R1", "m", 10.0, Side::Top),
        place("R2", "m", 20.0, Side::Bottom),
    ];
    let (t, rep) = export_assembly(&board, &models, &pls, "pruned.step", ts).unwrap();
    assert_eq!((rep.models_pruned, rep.instances), (1, 2));
    std::fs::write(format!("{dir}/pruned.step"), t).unwrap();
    // mutated component models that still export
    let mut n = 0;
    let mut pruned = 0;
    for (name, text) in corpus().into_iter().take(10) {
        for (k, mk) in ALL.iter().enumerate().skip(2) {
            let t = mutate(&text, *mk, &mut Rng::new(k as u64 * 31 + name.len() as u64));
            let Ok(f) = p21::parse(&t) else { continue };
            let mut models = BTreeMap::new();
            models.insert("m".to_string(), f);
            if let Ok((out, rep)) = export_assembly(
                &board,
                &models,
                &[place("U1", "m", 10.0, Side::Bottom)],
                "m.step",
                ts,
            ) {
                if n < 40 {
                    pruned += rep.models_pruned;
                    std::fs::write(format!("{dir}/mutated_{n:02}_{name}_{mk:?}.step"), out)
                        .unwrap();
                    n += 1;
                }
            }
        }
    }
    eprintln!("{n} mutated assemblies, {pruned} with a pruned model");
}
