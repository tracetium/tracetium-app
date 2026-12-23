//! Run 14: hostile reference graphs in the product structure / representation
//! walks (FanOut-style: many references to one record, diamonds, cliques).
//! Every walk must stay linear-ish in the file size, not in the number of
//! paths through it.
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tr_3d::fuzz::pipeline;
use tr_3d::mesh::MeshOptions;
use tr_3d::{assembly, p21, synth};

fn with_records(f: &p21::StepFile, recs: &[String]) -> p21::StepFile {
    let text = f.to_string();
    let add: String = recs.iter().map(|r| format!("{r}\n")).collect();
    p21::parse(&text.replacen("ENDSEC;\nEND-ISO", &format!("{add}ENDSEC;\nEND-ISO"), 1)).unwrap()
}

fn run_case(text: String, limit: Duration) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let o = MeshOptions {
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    };
    std::thread::spawn(move || {
        let _ = tx.send(std::panic::catch_unwind(|| pipeline(&text, &o)));
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(Ok(_))) => Ok(()),
        Ok(Ok(Err(e))) => Err(e),
        Ok(Err(_)) => Err("panic".into()),
        Err(_) => Err(format!("not finished after {limit:?}")),
    }
}

/// A box part plus `n` extra shape representations (same context as the
/// root) wired by `rels(i, j)` relationships; the root rep is rep 0.
struct Fixture {
    f: p21::StepFile,
    root: u64,
    ctx: u64,
    base: u64,
    shift_odd: bool,
    /// the last extra representation also lists the root's items
    body_at_leaf: bool,
}

fn fixture() -> Fixture {
    let f = synth::box_part(2.0, 2.0, 1.0);
    let root = assembly::find_roots(&f)[0].rep;
    let ctx = match f.get(root).unwrap() {
        p21::Record::Simple(p) => p.params[2].as_ref_id().unwrap(),
        r => r.part("REPRESENTATION").unwrap().params[2]
            .as_ref_id()
            .unwrap(),
    };
    let base = f.entities.keys().max().unwrap() + 100;
    Fixture {
        f,
        root,
        ctx,
        base,
        shift_odd: false,
        body_at_leaf: false,
    }
}

impl Fixture {
    fn rep(&self, i: u64) -> u64 {
        if i == 0 {
            self.root
        } else {
            self.base + i
        }
    }
    fn root_items(&self) -> String {
        let r = self.f.get(self.root).unwrap();
        let p = match r {
            p21::Record::Simple(p) => p,
            r => r.part("REPRESENTATION").unwrap(),
        };
        match &p.params[1] {
            p21::Param::List(l) => l
                .iter()
                .filter_map(|x| x.as_ref_id())
                .map(|i| format!("#{i}"))
                .collect::<Vec<_>>()
                .join(","),
            _ => String::new(),
        }
    }
    /// `edges`: (i, j, transformed) – each one relationship record.
    fn build(&self, n: u64, edges: &[(u64, u64, bool)]) -> p21::StepFile {
        let mut recs = vec![];
        for i in 1..=n {
            let items = if self.body_at_leaf && i == n {
                self.root_items()
            } else {
                String::new()
            };
            recs.push(format!(
                "#{}=SHAPE_REPRESENTATION('',({items}),#{});",
                self.rep(i),
                self.ctx
            ));
        }
        let mut id = self.base + 10_000;
        let ax = id;
        recs.push(format!("#{ax}=AXIS2_PLACEMENT_3D('',#{},$,$);", id + 1));
        recs.push(format!("#{}=CARTESIAN_POINT('',(0.,0.,0.));", id + 1));
        id += 2;
        for (k, &(i, j, tr)) in edges.iter().enumerate() {
            let (a, b) = (self.rep(i), self.rep(j));
            if tr {
                // shift_odd: every second relationship moves by 2^(k/2) along
                // x – every subset of shifts sums to a distinct placement
                let to = if self.shift_odd && k % 2 == 1 {
                    recs.push(format!("#{id}=AXIS2_PLACEMENT_3D('',#{},$,$);", id + 1));
                    recs.push(format!(
                        "#{}=CARTESIAN_POINT('',({:.1},0.,0.));",
                        id + 1,
                        (1u64 << (k / 2).min(50)) as f64
                    ));
                    id += 2;
                    id - 2
                } else {
                    ax
                };
                recs.push(format!(
                    "#{id}=ITEM_DEFINED_TRANSFORMATION('','',#{ax},#{to});"
                ));
                recs.push(format!(
                    "#{}=(REPRESENTATION_RELATIONSHIP('','',#{a},#{b})REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{id})SHAPE_REPRESENTATION_RELATIONSHIP());",
                    id + 1
                ));
                id += 2;
            } else {
                recs.push(format!(
                    "#{id}=SHAPE_REPRESENTATION_RELATIONSHIP('','',#{a},#{b});"
                ));
                id += 1;
            }
        }
        with_records(&self.f, &recs)
    }
}

fn check(name: &str, g: &p21::StepFile, n0: usize) {
    let t = Instant::now();
    let bodies = tr_3d::scene::bodies(g);
    let dt = t.elapsed();
    eprintln!("{name}: scene walk {dt:?}, {} bodies", bodies.len());
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(500)),
        "{name}: scene walk {dt:?}"
    );
    assert!(
        bodies.len() >= n0,
        "{name}: original body still found ({} < {n0})",
        bodies.len()
    );
    run_case(g.to_string(), Duration::from_secs(3)).unwrap_or_else(|e| panic!("{name}: {e}"));
}

/// Representation diamonds (rep i related to rep i+1 twice, 60 deep) and a
/// 12-rep clique, with and without transformations: 2^60 / 12! paths.
#[test]
fn timing_representation_diamonds_and_cliques_are_fast() {
    let fx = fixture();
    let n0 = tr_3d::scene::bodies(&fx.f).len();
    assert!(n0 >= 1);
    for tr in [false, true] {
        let mut d = vec![];
        for i in 0..60u64 {
            d.push((i + 1, i, tr));
            d.push((i + 1, i, tr));
        }
        check(&format!("diamond tr={tr}"), &fx.build(60, &d), n0);
        let mut c = vec![];
        for i in 0..12u64 {
            for j in 0..12u64 {
                if i != j {
                    c.push((i, j, tr));
                }
            }
        }
        check(&format!("clique tr={tr}"), &fx.build(11, &c), n0);
    }
}

/// A diamond whose two relationships per level differ by a translation:
/// 2^60 distinct placements of the body (each a real instance as far as the
/// file says). The walk stops at its work / body bounds within the budget.
#[test]
fn timing_distinct_placement_diamond_is_bounded() {
    let mut fx = fixture();
    fx.shift_odd = true;
    let n0 = tr_3d::scene::bodies(&fx.f).len();
    let mut d = vec![];
    for i in 0..60u64 {
        d.push((i + 1, i, true));
        d.push((i + 1, i, true));
    }
    check("shifted diamond", &fx.build(60, &d), n0);
    // the same with the body at the bottom: every placement is a body
    fx.body_at_leaf = true;
    check("shifted diamond, body at the leaf", &fx.build(60, &d), n0);
}

/// Repeated bodies are meshed once and copied: a 3-level shifted diamond
/// gives 8 placements of the box (x shifts 0..7), 7 of them shared; the mesh
/// is 8 boxes (volume, extent) – same as meshing each body.
#[test]
fn repeated_bodies_are_meshed_once() {
    let mut fx = fixture();
    fx.shift_odd = true;
    fx.body_at_leaf = true;
    let mut d = vec![];
    for i in 0..3u64 {
        d.push((i + 1, i, true));
        d.push((i + 1, i, true));
    }
    let f = fx.build(3, &d);
    let (one, c1) =
        tr_3d::mesh::tessellate_parsed(&fx.f.to_string(), &fx.f, &MeshOptions::default()).unwrap();
    let (m, c) =
        tr_3d::mesh::tessellate_parsed(&f.to_string(), &f, &MeshOptions::default()).unwrap();
    // 8 at the leaf; the root's own body is the leaf one at shift 0 (same
    // item, same placement: walked once)
    assert_eq!(c.bodies, 8, "{}", c.report());
    assert_eq!(c.bodies_shared, 7, "{}", c.report());
    assert_eq!(c.bodies_meshed, 8);
    assert_eq!(m.triangles(), 8 * one.triangles());
    assert!(
        (m.volume() - 8.0 * one.volume()).abs() < 1e-3 * one.volume().abs() * 8.0,
        "{} vs {}",
        m.volume(),
        one.volume()
    );
    let (lo, hi) = m.bbox().unwrap();
    let (lo1, hi1) = one.bbox().unwrap();
    assert!(
        (lo[0] - lo1[0]).abs() < 1e-5 && (hi[0] - (hi1[0] + 7.0)).abs() < 1e-5,
        "{lo:?} {hi:?}"
    );
    assert_eq!(c1.bodies_shared, 0);
}

/// Bodies that fail to mesh are boxed from the leader's box (one walk of
/// the shell), not once per placement: 50 k placements of a box with a
/// zero-length line direction (refused before truck), own mesher off.
#[test]
fn timing_repeated_failing_bodies_are_boxed_fast() {
    let mut fx = fixture();
    let vec_dir =
        fx.f.ids_of("VECTOR")
            .next()
            .and_then(|v| fx.f.get(v).unwrap().part("VECTOR").unwrap().params[1].as_ref_id())
            .unwrap();
    let text = fx.f.to_string();
    let rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{vec_dir}=")))
        .unwrap()
        .to_string();
    fx.f = p21::parse(&text.replacen(&rec, &format!("#{vec_dir}=DIRECTION('',(0.,0.,0.));"), 1))
        .unwrap();
    fx.shift_odd = true;
    fx.body_at_leaf = true;
    let mut d = vec![];
    for i in 0..60u64 {
        d.push((i + 1, i, true));
        d.push((i + 1, i, true));
    }
    let f = fx.build(60, &d);
    let o = MeshOptions {
        own_faces: false,
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    };
    let t = Instant::now();
    let (_, c) = tr_3d::mesh::tessellate_parsed(&f.to_string(), &f, &o).unwrap();
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(1500)),
        "{dt:?}"
    );
    assert_eq!(c.bodies, tr_3d::scene::MAX_BODIES);
    assert_eq!(c.bodies_boxed, c.bodies, "{}", c.report());
    // one error for the shell, one for the body bound
    assert!(
        c.errors.len() <= 3,
        "{:?}",
        c.errors.iter().take(4).collect::<Vec<_>>()
    );
}

/// The V2 corpus carries an assembly; it and CloneRecord pass the pipeline.
#[test]
fn assembly_seed_and_clone_record() {
    use tr_3d::fuzz::{corpus_v2, mutate, Mutation, Rng};
    let (_, text) = corpus_v2()
        .into_iter()
        .find(|(n, _)| n == "assembly")
        .expect("assembly seed");
    let f = p21::parse(&text).unwrap();
    assert!(f.ids_of("NEXT_ASSEMBLY_USAGE_OCCURRENCE").count() >= 3);
    run_case(text.clone(), Duration::from_secs(5)).unwrap();
    for seed in 0..24 {
        let mut rng = Rng::new(seed);
        let t = mutate(&text, Mutation::CloneRecord, &mut rng);
        assert!(t.len() > text.len());
        run_case(t, Duration::from_secs(5)).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
}

/// Many styled items sharing a style that leads into the solid (no colour
/// there): each colour search must not walk the solid again.
#[test]
fn timing_shared_colourless_style_is_searched_once() {
    let f = synth::qfn(5.0, 8, 0.5);
    let solid = f.ids_of("MANIFOLD_SOLID_BREP").next().unwrap();
    let faces: Vec<u64> = f.ids_of("ADVANCED_FACE").collect();
    let base = f.entities.keys().max().unwrap() + 100;
    let mut recs = vec![format!(
        "#{base}=PRESENTATION_STYLE_ASSIGNMENT((#{solid}));"
    )];
    for i in 0..20_000u64 {
        recs.push(format!(
            "#{}=STYLED_ITEM('',(#{base}),#{});",
            base + 1 + i,
            faces[i as usize % faces.len()]
        ));
    }
    // the same with one style assignment per styled item (no shared top record)
    let base2 = base + 30_000;
    let mut recs2 = vec![];
    for i in 0..10_000u64 {
        recs2.push(format!(
            "#{}=PRESENTATION_STYLE_ASSIGNMENT((#{solid}));",
            base2 + 2 * i
        ));
        recs2.push(format!(
            "#{}=STYLED_ITEM('',(#{}),#{});",
            base2 + 2 * i + 1,
            base2 + 2 * i,
            faces[i as usize % faces.len()]
        ));
    }
    let n0 = tr_3d::style::item_colours(&f);
    for (name, g) in [
        ("shared", with_records(&f, &recs)),
        ("distinct", with_records(&f, &recs2)),
    ] {
        let t = Instant::now();
        let c = tr_3d::style::item_colours(&g);
        let dt = t.elapsed();
        eprintln!(
            "{name}: item_colours {dt:?}, {} records, {} colours",
            g.entities.len(),
            c.len()
        );
        assert!(
            dt < tr_3d::perf::budget(Duration::from_millis(300)),
            "{name}: {dt:?}"
        );
        // the original colours are kept
        for (k, v) in &n0 {
            assert_eq!(c.get(k), Some(v), "{name}: item #{k}");
        }
    }
}

/// `n` copies of the first solid record of `f`, all listed by its root
/// representation (text of the new file).
fn clone_solids(f: &p21::StepFile, n: u64) -> String {
    let root = assembly::find_roots(f)[0].rep;
    let solid = f.ids_of("MANIFOLD_SOLID_BREP").next().unwrap();
    let text = f.to_string();
    let rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{solid}=")))
        .unwrap()
        .to_string();
    let body = &rec[rec.find('=').unwrap()..];
    let base = f.entities.keys().max().unwrap() + 1000;
    let mut add = String::new();
    let mut list = vec![];
    for i in 0..n {
        add.push_str(&format!("#{}{body}\n", base + i));
        list.push(format!("#{}", base + i));
    }
    let root_rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{root}=")))
        .unwrap()
        .to_string();
    let new_root = root_rec.replacen(
        &format!("#{solid}"),
        &format!("#{solid},{}", list.join(",")),
        1,
    );
    assert_ne!(new_root, root_rec, "root representation lists the solid");
    text.replacen(&root_rec, &new_root, 1).replacen(
        "ENDSEC;\nEND-ISO",
        &format!("{add}ENDSEC;\nEND-ISO"),
        1,
    )
}

/// 20 000 solid records sharing one shell (all listed by the root
/// representation): the shell is meshed and checked once, not per solid
/// record (box: 2.0 s, cut short by the budgets; QFN check: per solid).
#[test]
fn timing_solids_sharing_a_shell_mesh_it_once() {
    let o = MeshOptions {
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    };
    for (name, f) in [
        ("box", synth::box_part(2.0, 2.0, 1.0)),
        ("qfn", synth::qfn(5.0, 8, 0.5)),
    ] {
        let n0 = tr_3d::scene::bodies(&f).len();
        let t2 = clone_solids(&f, 20_000);
        let g = p21::parse(&t2).unwrap();
        let t = Instant::now();
        let (m, c) = tr_3d::mesh::tessellate_parsed(&t2, &g, &o).unwrap();
        let dt = t.elapsed();
        eprintln!(
            "{name}: 20 k solids on one shell: {dt:?}, {}",
            c.report().lines().next().unwrap()
        );
        assert!(
            dt < tr_3d::perf::budget(Duration::from_millis(1500)),
            "{name}: {dt:?}"
        );
        assert_eq!(c.bodies, 20_000 + n0);
        assert_eq!(c.bodies_shared, 20_000);
        assert_eq!(c.bodies_meshed, 20_000 + n0);
        assert!(m.triangles() >= 20_000 * 12);
        let t = Instant::now();
        let ch = tr_3d::check::check_solids(&g);
        let dt = t.elapsed();
        eprintln!("{name}: check_solids {dt:?}");
        assert!(
            dt < tr_3d::perf::budget(Duration::from_millis(500)),
            "{name}: {dt:?}"
        );
        assert_eq!(ch.len(), 20_000 + n0);
        assert!(ch.iter().all(|c| c.errors.is_empty()));
        let t = Instant::now();
        run_case(t2, Duration::from_secs(3)).unwrap();
        eprintln!("{name}: pipeline {:?}", t.elapsed());
    }
}

/// `n` copies of the first CLOSED_SHELL of `f`, each with its own
/// MANIFOLD_SOLID_BREP, all listed by the root representation.
fn clone_shells(f: &p21::StepFile, n: u64) -> String {
    let root = assembly::find_roots(f)[0].rep;
    let solid = f.ids_of("MANIFOLD_SOLID_BREP").next().unwrap();
    let shell = f.ids_of("CLOSED_SHELL").next().unwrap();
    let text = f.to_string();
    let rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{shell}=")))
        .unwrap()
        .to_string();
    let body = &rec[rec.find('=').unwrap()..];
    let base = f.entities.keys().max().unwrap() + 1000;
    let mut add = String::new();
    let mut list = vec![];
    for i in 0..n {
        add.push_str(&format!("#{}{body}\n", base + 2 * i));
        add.push_str(&format!(
            "#{}=MANIFOLD_SOLID_BREP('c{i}',#{});\n",
            base + 2 * i + 1,
            base + 2 * i
        ));
        list.push(format!("#{}", base + 2 * i + 1));
    }
    let root_rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{root}=")))
        .unwrap()
        .to_string();
    let new_root = root_rec.replacen(
        &format!("#{solid}"),
        &format!("#{solid},{}", list.join(",")),
        1,
    );
    assert_ne!(new_root, root_rec, "root representation lists the solid");
    text.replacen(&root_rec, &new_root, 1).replacen(
        "ENDSEC;\nEND-ISO",
        &format!("{add}ENDSEC;\nEND-ISO"),
        1,
    )
}

/// Run 15: distinct shell records listing the same faces (a cloned shell)
/// are meshed once, like solids sharing one shell record.
#[test]
fn timing_shells_listing_the_same_faces_mesh_them_once() {
    let o = MeshOptions {
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    };
    for (name, f) in [
        ("box", synth::box_part(2.0, 2.0, 1.0)),
        ("qfn", synth::qfn(5.0, 8, 0.5)),
    ] {
        let n0 = tr_3d::scene::bodies(&f).len();
        let (m0, _) = tr_3d::mesh::tessellate_parsed(&f.to_string(), &f, &o).unwrap();
        let t2 = clone_shells(&f, 5_000);
        let g = p21::parse(&t2).unwrap();
        let t = Instant::now();
        let (m, c) = tr_3d::mesh::tessellate_parsed(&t2, &g, &o).unwrap();
        let dt = t.elapsed();
        eprintln!(
            "{name}: 5 k cloned shells: {dt:?}, {}",
            c.report().lines().next().unwrap()
        );
        assert!(
            dt < tr_3d::perf::budget(Duration::from_millis(1500)),
            "{name}: {dt:?}"
        );
        assert_eq!(c.bodies, 5_000 + n0);
        assert_eq!(c.bodies_shared, 5_000);
        assert_eq!(c.bodies_meshed, 5_000 + n0);
        assert_eq!(c.faces_cut, 0, "{name}: nothing cut short");
        let ch = tr_3d::check::check_solids(&g);
        assert_eq!(ch.len(), 5_000 + n0);
        assert!(ch.iter().all(|c| c.errors.is_empty()));
        // the first shell's mesh (the only one with n0 = 1) repeated
        if n0 == 1 {
            assert_eq!(m.triangles(), 5_001 * m0.triangles());
        }
    }
}
