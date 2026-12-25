//! The STEP model of a library footprint.
use tr_io_refeda::pcblib::{footprint_model_raw, read_pcblib_bytes, LibFootprint};
use tr_io_refeda::pcblib_model::{
    footprint_model_bytes, write_footprint_model, ModelPlace, StepModel,
};
use tr_io_refeda::sample::SAMPLE_MODEL_STEP;
use tr_model::units::{mm, Coord};
use tr_model::BodyModel;

/// The sample library: R0603B with a box and a cylinder, C0603M with a STEP model, R0603V and R0603A with older bodies.
fn sample() -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("tr_fpmodel_{}.PcbLib", unique()));
    tr_io_refeda::sample::write_sample_body_pcblib(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    bytes
}

fn unique() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// Another model: the sample box with another width.
fn other_step() -> String {
    let s = SAMPLE_MODEL_STEP.replace("0.45", "0.55");
    assert_ne!(s, SAMPLE_MODEL_STEP);
    s
}

fn place() -> ModelPlace {
    ModelPlace {
        offset: [mm(0.25), mm(-0.5), mm(0.1)],
        rotation: [90.0, 0.0, 270.0],
    }
}

fn model(step: &str) -> StepModel<'_> {
    StepModel {
        step: step.as_bytes(),
        file_name: "part.step",
        place: place(),
        outline: (mm(-0.8), mm(-0.4), mm(0.8), mm(0.4)),
        height: mm(0.9),
    }
}

fn footprint(lib: &[u8], name: &str) -> LibFootprint {
    let all = read_pcblib_bytes(lib).unwrap();
    all.into_iter().find(|f| f.name == name).unwrap()
}

/// The unpacked STEP text of the only 3D body.
fn step_of(f: &LibFootprint) -> String {
    let bodies: Vec<_> = f.board.bodies().iter().collect();
    assert_eq!(bodies.len(), 1);
    let BodyModel::Step { model_id } = &bodies[0].model else {
        panic!("{:?}", bodies[0].model)
    };
    let packed = footprint_model_raw(&f.placed("").records, model_id).unwrap();
    String::from_utf8(miniz_oxide::inflate::decompress_to_vec_zlib(&packed).unwrap()).unwrap()
}

/// The streams of a compound file by name.
fn streams(lib: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(lib)).unwrap();
    let names: Vec<_> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect()
}

#[test]
fn an_attached_model_replaces_the_bodies_of_the_footprint() {
    let step = other_step();
    let lib = footprint_model_bytes(&sample(), "R0603B", Some(&model(&step))).unwrap();
    let f = footprint(&lib, "R0603B");
    assert_eq!(step_of(&f), step);
    let b = f.board.bodies().iter().next().unwrap();
    // on the length grid of the file
    let near = |a: i64, b: i64| (a - b).abs() <= 127;
    assert!(near(b.position.x, mm(0.25)) && near(b.position.y, mm(-0.5)) && near(b.dz, mm(0.1)));
    assert_eq!(b.rotation, [90.0, 0.0, 270.0]);
    let old = footprint(&sample(), "R0603B");
    assert_eq!(f.board.pads().len(), old.board.pads().len());
    assert_eq!(f.board.vias().len(), old.board.vias().len());
    // the body can go on a board
    assert_eq!(f.placed("Sample").parts.bodies.len(), 1);
    assert_eq!(f.placed("Sample").left_out, 0);
}

#[test]
fn everything_else_in_the_library_stays_byte_for_byte() {
    let before = streams(&sample());
    let step = other_step();
    let after = streams(&footprint_model_bytes(&sample(), "R0603B", Some(&model(&step))).unwrap());
    let changed: Vec<&str> = after
        .iter()
        .filter(|(n, d)| before.get(*n) != Some(d))
        .map(|(n, _)| n.as_str())
        .collect();
    let expected = [
        "/Library/Models/1",
        "/Library/Models/Data",
        "/Library/Models/Header",
        "/R0603B/Data",
        "/R0603B/Header",
    ];
    assert_eq!(changed, expected);
    assert!(before.keys().all(|n| after.contains_key(n)));
}

#[test]
fn footprints_with_the_same_model_share_it() {
    let step = other_step();
    let one = footprint_model_bytes(&sample(), "R0603B", Some(&model(&step))).unwrap();
    let two = footprint_model_bytes(&one, "R0603V", Some(&model(&step))).unwrap();
    assert!(!streams(&two).contains_key("/Library/Models/2"));
    // and keep it when one of them loses it
    let left = footprint_model_bytes(&two, "R0603B", None).unwrap();
    assert_eq!(footprint(&left, "R0603B").board.bodies().len(), 0);
    assert_eq!(step_of(&footprint(&left, "R0603V")), step);
}

#[test]
fn a_model_no_footprint_uses_any_more_leaves_the_library() {
    let step = other_step();
    let both = footprint_model_bytes(&sample(), "R0603B", Some(&model(&step))).unwrap();
    let one = footprint_model_bytes(&both, "C0603M", None).unwrap();
    let s = streams(&one);
    assert_eq!(s["/Library/Models/Header"], 1u32.to_le_bytes());
    assert!(!s.contains_key("/Library/Models/1"));
    assert_eq!(step_of(&footprint(&one, "R0603B")), step);
    let none = footprint_model_bytes(&one, "R0603B", None).unwrap();
    assert!(!streams(&none)
        .keys()
        .any(|n| n.starts_with("/Library/Models/")));
}

#[test]
fn a_library_without_models_takes_its_first_one() {
    let path = std::env::temp_dir().join(format!("tr_fpmodel_{}.PcbLib", unique()));
    let new = tr_io_refeda::pcblib::new_pcblib_bytes("LED").unwrap();
    std::fs::write(&path, new).unwrap();
    write_footprint_model(&path, "LED", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
    let lib = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(step_of(&footprint(&lib, "LED")), SAMPLE_MODEL_STEP);
}

#[test]
fn what_is_no_model_is_refused() {
    let lib = sample();
    let text = |m: StepModel| {
        footprint_model_bytes(&lib, "R0603B", Some(&m))
            .unwrap_err()
            .to_string()
    };
    assert!(text(model("solid stl")).contains("not a STEP file"));
    let mut flat = model(SAMPLE_MODEL_STEP);
    flat.outline.2 = flat.outline.0;
    assert!(text(flat).contains("outline"));
    let mut turn = model(SAMPLE_MODEL_STEP);
    turn.place.rotation[1] = f64::NAN;
    assert!(text(turn).contains("not a number"));
    for far in [mm(5001.0), Coord::MAX, Coord::MIN] {
        let mut wide = model(SAMPLE_MODEL_STEP);
        if far > 0 {
            wide.outline.2 = far;
        } else {
            wide.outline.0 = far;
        }
        assert!(text(wide).contains("5000 mm"), "{far}");
        let mut away = model(SAMPLE_MODEL_STEP);
        away.place.offset[2] = far;
        assert!(text(away).contains("5000 mm"), "{far}");
        let mut high = model(SAMPLE_MODEL_STEP);
        high.height = far;
        assert!(text(high).contains("height"), "{far}");
    }
    assert!(footprint_model_bytes(&lib, "NONE", None).is_err());
}

#[test]
fn a_damaged_model_list_is_an_error_not_a_loss() {
    let lib = sample();
    let s: Vec<(String, Vec<u8>)> = streams(&lib)
        .into_iter()
        .map(|(n, mut d)| {
            if n == "/Library/Models/Data" {
                d[..4].copy_from_slice(&u32::MAX.to_le_bytes());
            }
            (n, d)
        })
        .collect();
    let bad = tr_io_refeda::records::compound_like_bytes(Some(&lib), &s).unwrap();
    let e = footprint_model_bytes(&bad, "R0603B", None).unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
}

#[test]
fn the_body_has_the_height_of_the_model() {
    let out = footprint_model_bytes(&sample(), "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
    let f = footprint(&out, "R0603B");
    let body = f.board.bodies().iter().next().unwrap();
    assert!((body.overall - mm(0.9)).abs() <= 127, "{}", body.overall);
    let mut m = model(SAMPLE_MODEL_STEP);
    m.height = -1;
    assert!(footprint_model_bytes(&sample(), "R0603B", Some(&m)).is_err());
}

/// The records of the library's model list.
fn model_list(lib: &[u8]) -> Vec<String> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(lib)).unwrap();
    let mut d = Vec::new();
    let mut s = c.open_stream("/Library/Models/Data").unwrap();
    s.read_to_end(&mut d).unwrap();
    let text = String::from_utf8_lossy(&d);
    let records = text.split('\0').filter(|r| r.contains("|CHECKSUM="));
    records.map(|r| r[r.find('|').unwrap()..].into()).collect()
}

#[test]
fn a_wrong_checksum_in_the_model_list_is_put_right() {
    let m = other_step();
    let once = footprint_model_bytes(&sample(), "R0603B", Some(&model(&m))).unwrap();
    let list = model_list(&once);
    let ours = list.iter().find(|r| r.contains("part.step")).unwrap();
    // another last digit, in the list record only
    let end = ours.find("|NAME=").unwrap();
    let digit = if ours.as_bytes()[end - 1] == b'1' {
        "2"
    } else {
        "1"
    };
    let bad = format!("{}{digit}{}", &ours[..end - 1], &ours[end..]);
    let at = once
        .windows(ours.len())
        .position(|w| w == ours.as_bytes())
        .unwrap();
    let mut wrong = once.clone();
    wrong[at..at + bad.len()].copy_from_slice(bad.as_bytes());
    assert!(model_list(&wrong).contains(&bad));
    let again = footprint_model_bytes(&wrong, "R0603B", Some(&model(&m))).unwrap();
    assert_eq!(model_list(&again), list);
}
