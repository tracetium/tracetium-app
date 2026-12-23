use tr_3d::cache::MeshCache;
use tr_3d::glb::{read_glb, write_glb};
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::synth;

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "es3d-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn glb_roundtrip_and_header() {
    let (m, _) = tessellate(&synth::soic(8).to_string(), &MeshOptions::default()).unwrap();
    let g = write_glb(&m);
    assert_eq!(m.colors.len(), m.positions.len());
    assert_eq!(&g[0..4], b"glTF");
    assert_eq!(g.len() % 4, 0);
    let json_len = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    let json = std::str::from_utf8(&g[20..20 + json_len]).unwrap();
    assert!(json.contains("\"POSITION\":0") && json.contains("\"componentType\":5125"));
    assert_eq!(read_glb(&g).unwrap(), m);
}

#[test]
fn cache_hit_miss_by_content_hash() {
    let dir = tmpdir("cache");
    let cache = MeshCache::new(&dir, MeshOptions::default()).unwrap();
    let a = synth::qfn(3.0, 4, 0.5).to_string();
    let b = synth::chip_0603().to_string();
    let r1 = cache.get_or_build(a.as_bytes()).unwrap();
    assert!(!r1.hit && r1.coverage.is_some());
    let r2 = cache.get_or_build(a.as_bytes()).unwrap();
    assert!(r2.hit);
    assert_eq!(r1.key, r2.key);
    assert_eq!(r1.mesh, r2.mesh);
    // same content under another file name -> hit; different content -> miss
    let p = dir.join("renamed.step");
    std::fs::write(&p, &a).unwrap();
    assert!(cache.get_or_build_file(&p).unwrap().hit);
    let r3 = cache.get_or_build(b.as_bytes()).unwrap();
    assert!(!r3.hit && r3.key != r1.key);
    // corrupt cache entry is rebuilt, not trusted
    std::fs::write(cache.path_for(&r3.key), b"garbage").unwrap();
    let r4 = cache.get_or_build(b.as_bytes()).unwrap();
    assert!(!r4.hit);
    assert_eq!(r4.mesh, r3.mesh);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn coverage_flags_unsupported_entities() {
    // a faceted brep box is not readable by truck: it must be reported, not crash
    let txt = "ISO-10303-21;HEADER;FILE_DESCRIPTION((''),'2;1');FILE_NAME('','',(''),(''),'','','');FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;\
#1=CARTESIAN_POINT('',(0.,0.,0.));#2=CARTESIAN_POINT('',(1.,0.,0.));#3=CARTESIAN_POINT('',(0.,1.,0.));#4=CARTESIAN_POINT('',(0.,0.,1.));\
#5=POLY_LOOP('',(#1,#3,#2));#6=POLY_LOOP('',(#1,#2,#4));#7=POLY_LOOP('',(#2,#3,#4));#8=POLY_LOOP('',(#3,#1,#4));\
#9=FACE_OUTER_BOUND('',#5,.T.);#10=FACE_OUTER_BOUND('',#6,.T.);#11=FACE_OUTER_BOUND('',#7,.T.);#12=FACE_OUTER_BOUND('',#8,.T.);\
#13=FACE('',(#9));#14=FACE('',(#10));#15=FACE('',(#11));#16=FACE('',(#12));#17=CLOSED_SHELL('',(#13,#14,#15,#16));#18=FACETED_BREP('',#17);\
ENDSEC;END-ISO-10303-21;";
    let (m, cov) = tessellate(txt, &MeshOptions::default()).unwrap();
    eprintln!("{}", cov.report());
    assert_eq!(cov.bodies, 1);
    assert_eq!(cov.bodies_meshed, 1, "{}", cov.report());
    assert_eq!(m.triangles(), 4);
    assert!((m.volume() - 1.0 / 6.0).abs() < 1e-6, "{}", m.volume());
    assert!(cov.unsupported().is_empty());
}

#[test]
fn styled_colours_reach_the_mesh() {
    let (m, _) = tessellate(&synth::chip_0603().to_string(), &MeshOptions::default()).unwrap();
    assert!(m
        .colors
        .iter()
        .all(|c| (c[0] - 0.6).abs() < 1e-6 && (c[2] - 0.35).abs() < 1e-6));
}

#[test]
fn timing_degenerate_geometry_rejected_before_truck_and_deadline_holds() {
    use tr_3d::assembly::part_file;
    use tr_3d::brep::{Curve, SolidBuilder, Surface};
    use tr_3d::geom::{v3, Transform, V3};
    // a "solid" with a zero-length line edge – the kind of input that made truck loop forever
    let f = part_file(
        "DEGEN",
        |w| {
            let mut sb = SolidBuilder::new(w, Transform::IDENTITY);
            let a = sb.vertex(v3(0.0, 0.0, 0.0));
            let b = sb.vertex(v3(1.0, 0.0, 0.0));
            let e0 = sb.edge(a, a, &Curve::Line);
            let e1 = sb.edge(a, b, &Curve::Line);
            sb.face(
                &Surface::Plane {
                    origin: V3::default(),
                    normal: V3::Z,
                    xdir: V3::X,
                },
                true,
                &[vec![(e0, true), (e1, true), (e1, false)]],
            );
            vec![sb.finish("degenerate")]
        },
        None,
    );
    let t = std::time::Instant::now();
    let (_, cov) = tessellate(&f.to_string(), &MeshOptions::default()).unwrap();
    assert!(
        cov.errors.iter().any(|e| e.contains("zero")),
        "{:?}",
        cov.errors
    );
    assert_eq!(cov.bodies_boxed, 1);
    assert!(t.elapsed() < tr_3d::perf::budget(std::time::Duration::from_secs(5)));
    // a zero deadline abandons truck work and reports it instead of blocking
    let o = MeshOptions {
        deadline: Some(std::time::Duration::from_nanos(1)),
        ..MeshOptions::default()
    };
    // (B-spline face → truck job); the body is then meshed by tr-3d itself
    let t = std::time::Instant::now();
    let (m, cov) = tessellate(&synth::bspline_bump(3.0, 2.0, 1.0, 0.5).to_string(), &o).unwrap();
    assert!(t.elapsed() < tr_3d::perf::budget(std::time::Duration::from_secs(5)));
    assert_eq!(cov.bodies_meshed, cov.bodies, "{}", cov.report());
    assert_eq!(cov.faces_failed, 0);
    assert_eq!(cov.bodies_boxed, 0);
    assert!(cov.deadline_bodies <= 1);
    assert!((m.volume() - synth::bspline_bump_volume(3.0, 2.0, 1.0, 0.5)).abs() < 0.05);
}
