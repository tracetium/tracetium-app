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

/// The library with `HEIGHT` of the footprint `name` as given (`None`: without the key).
fn with_height_key(lib: &[u8], name: &str, value: Option<&str>) -> Vec<u8> {
    use std::io::Write;
    let stream = format!("/{name}/Parameters");
    let old = streams(lib)[&stream].clone();
    let text = String::from_utf8(old[4..].to_vec()).unwrap();
    assert_eq!(text.matches("|HEIGHT=20mil").count(), 1);
    let key = value.map(|v| format!("|HEIGHT={v}")).unwrap_or_default();
    let text = text.replace("|HEIGHT=20mil", &key);
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(lib.to_vec())).unwrap();
    let mut s = c.create_stream(&stream).unwrap();
    s.write_all(&(text.len() as u32).to_le_bytes()).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    drop(s);
    c.into_inner().into_inner()
}

/// The text of the `Parameters` stream; its length field must fit.
fn parameters(lib: &[u8], name: &str) -> String {
    let d = streams(lib).remove(&format!("/{name}/Parameters")).unwrap();
    assert_eq!(d[..4], (d.len() as u32 - 4).to_le_bytes());
    String::from_utf8(d[4..].to_vec()).unwrap()
}

#[test]
fn a_footprint_without_a_height_gets_the_one_of_its_model() {
    let near = |a: Coord, b: Coord| (a - b).abs() <= 127;
    for none in [Some("0mil"), None] {
        let lib = with_height_key(&sample(), "R0603B", none);
        let before = parameters(&lib, "R0603B");
        let one = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        assert!(near(footprint(&one, "R0603B").height, mm(0.9)));
        // only the value of the key is other than before: 0.9 mm = 35.4331 mil
        let after = parameters(&one, "R0603B");
        assert_eq!(after.matches("|HEIGHT=35.4331mil").count(), 1, "{after}");
        let without = |t: &str| {
            t.replace("|HEIGHT=35.4331mil", "")
                .replace("|HEIGHT=0mil", "")
        };
        assert_eq!(without(&after), without(&before));
        // another model with another height: the height came from the model, so it follows
        let mut tall = model(SAMPLE_MODEL_STEP);
        tall.height = mm(2.0);
        let two = footprint_model_bytes(&one, "R0603B", Some(&tall)).unwrap();
        assert!(near(footprint(&two, "R0603B").height, mm(2.0)));
        // the part is as high as before when its model goes away, and the other footprints stay
        let gone = footprint_model_bytes(&two, "R0603B", None).unwrap();
        assert!(near(footprint(&gone, "R0603B").height, mm(2.0)));
        assert_eq!(parameters(&gone, "C0603M"), parameters(&lib, "C0603M"));
    }
}

#[test]
fn a_height_from_elsewhere_stays() {
    // 20 mil is neither 0 nor what a model of the footprint reaches
    for name in ["R0603B", "C0603M"] {
        let lib = footprint_model_bytes(&sample(), name, Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        assert_eq!(parameters(&lib, name), parameters(&sample(), name));
    }
    // a model with nothing above the board says no height
    let lib = with_height_key(&sample(), "R0603B", Some("0mil"));
    let mut low = model(SAMPLE_MODEL_STEP);
    low.height = 0;
    let lib = footprint_model_bytes(&lib, "R0603B", Some(&low)).unwrap();
    assert_eq!(footprint(&lib, "R0603B").height, 0);
}

#[test]
fn damaged_parameters_are_an_error_not_a_loss() {
    use std::io::Write;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(sample())).unwrap();
    let mut s = c.create_stream("/R0603B/Parameters").unwrap();
    s.write_all(&u32::MAX.to_le_bytes()).unwrap();
    s.write_all(b"|PATTERN=R0603B").unwrap();
    drop(s);
    let lib = c.into_inner().into_inner();
    let e = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap_err();
    assert!(e.to_string().contains("parameters"), "{e}");
}

const SUMMARY: &str = "/Library/ComponentParamsTOC/Data";

/// The library with the summary the reference tool adds when it saves, `text` as its lines.
fn with_summary(lib: &[u8], text: &str) -> Vec<u8> {
    let mut data = (text.len() as u32 + 1).to_le_bytes().to_vec();
    data.extend(text.as_bytes());
    data.push(0);
    with_summary_bytes(lib, &data)
}

fn with_summary_bytes(lib: &[u8], data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(lib.to_vec())).unwrap();
    c.create_storage("/Library/ComponentParamsTOC").unwrap();
    let mut s = c.create_stream(SUMMARY).unwrap();
    s.write_all(data).unwrap();
    drop(s);
    let mut s = c
        .create_stream("/Library/ComponentParamsTOC/Header")
        .unwrap();
    s.write_all(&1u32.to_le_bytes()).unwrap();
    drop(s);
    c.into_inner().into_inner()
}

#[test]
fn the_summary_of_the_library_says_the_new_height_too() {
    // the lines as the reference tool wrote them; a description may look like another field
    let text = "Name=C0603M|Pad Count=2|Height=20|Description=Name=R0603B|Height=0\r\n\
                Name=R0603B|Pad Count=2|Height=0|Description=a|Height=0\r\n\
                Name=R0603B2|Pad Count=2|Height=0|Description=\r\n";
    let lib = with_summary(&with_height_key(&sample(), "R0603B", Some("0mil")), text);
    let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
    let new = "Name=C0603M|Pad Count=2|Height=20|Description=Name=R0603B|Height=0\r\n\
               Name=R0603B|Pad Count=2|Height=35.4331|Description=a|Height=0\r\n\
               Name=R0603B2|Pad Count=2|Height=0|Description=\r\n\0";
    let d = &streams(&out)[SUMMARY];
    assert_eq!(d[..4], (new.len() as u32).to_le_bytes());
    assert_eq!(std::str::from_utf8(&d[4..]).unwrap(), new);
    // a height that stays in the parameters stays here
    let kept = footprint_model_bytes(&lib, "C0603M", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
    assert_eq!(streams(&kept)[SUMMARY], streams(&lib)[SUMMARY]);
}

#[test]
fn a_summary_that_is_not_clear_stays_and_the_height_is_written() {
    let zero = with_height_key(&sample(), "R0603B", Some("0mil"));
    let line = "Name=R0603B|Pad Count=2|Height=0|Description=\r\n";
    let mut long = u32::MAX.to_le_bytes().to_vec();
    long.extend(line.as_bytes());
    for lib in [
        with_summary(&zero, &line.repeat(2)),
        with_summary(&zero, "Name=OTHER|Pad Count=2|Height=0|Description=\r\n"),
        with_summary(&zero, "Name=R0603B|Pad Count=2|Description=Height=0\r\n"),
        with_summary(&zero, ""),
        with_summary_bytes(&zero, &long),
        with_summary_bytes(&zero, &[1, 0]),
        with_summary_bytes(&zero, &[]),
    ] {
        let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        assert_eq!(streams(&out)[SUMMARY], streams(&lib)[SUMMARY]);
        assert!(parameters(&out, "R0603B").contains("|HEIGHT=35.4331mil"));
    }
}

/// The sample with `keys` in the place of the height of R0603B.
fn with_height_keys(keys: &str) -> Vec<u8> {
    let lib = with_height_key(&sample(), "R0603B", Some("@"));
    let text = parameters(&lib, "R0603B").replace("|HEIGHT=@", keys);
    with_parameters(&lib, &text)
}

fn with_parameters(lib: &[u8], text: &str) -> Vec<u8> {
    use std::io::Write;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(lib.to_vec())).unwrap();
    let mut s = c.create_stream("/R0603B/Parameters").unwrap();
    s.write_all(&(text.len() as u32).to_le_bytes()).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    drop(s);
    c.into_inner().into_inner()
}

#[test]
fn a_height_the_reader_does_not_know_stays_and_is_reported() {
    for value in ["20MIL", "1.5MM", "0.05in", "0,5mm", "high", "NaNmil"] {
        let lib = with_height_keys(&format!("|HEIGHT={value}"));
        let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        assert_eq!(parameters(&out, "R0603B"), parameters(&lib, "R0603B"));
        let (_, notes) = tr_io_refeda::pcblib::read_pcblib_reported(&out).unwrap();
        let about: Vec<_> = notes.iter().filter(|n| n.contains("height")).collect();
        assert_eq!(about.len(), 1, "{value}: {notes:?}");
        assert!(about[0].starts_with("/R0603B: ") && about[0].ends_with(&format!("({value})")));
        assert!(tr_io_refeda::pcblib::is_limit(about[0]));
    }
    // character codes that are none
    let lib = with_height_keys("|UNICODE=EXISTS|HEIGHT=0mil|UNICODE__HEIGHT=x|UNICODE=EXISTS");
    let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
    assert_eq!(parameters(&out, "R0603B"), parameters(&lib, "R0603B"));
    let (_, notes) = tr_io_refeda::pcblib::read_pcblib_reported(&sample()).unwrap();
    assert!(!notes.iter().any(|n| n.contains("height")), "{notes:?}");
}

#[test]
fn a_zero_height_is_replaced_in_every_form_the_parameters_hold() {
    // "0mil" and "35.4331mil" as character codes
    let (zero, new) = ("48,109,105,108", "51,53,46,52,51,51,49,109,105,108");
    let codes = |shown: &str, c: &str| {
        format!("|UNICODE=EXISTS|HEIGHT={shown}|UNICODE__HEIGHT={c}|UNICODE=EXISTS")
    };
    let v = "35.4331mil";
    for (keys, expected) in [
        (
            "|HEIGHT=0mil|%UTF8%HEIGHT=0mil".into(),
            format!("|HEIGHT={v}|%UTF8%HEIGHT={v}"),
        ),
        ("|height=0mil".into(), format!("|height={v}")),
        (
            "|Height=0mil|%utf8%Height=0mil".into(),
            format!("|Height={v}|%utf8%Height={v}"),
        ),
        ("|HEIGHT=0MIL".into(), format!("|HEIGHT={v}")),
        ("|HEIGHT=0in".into(), format!("|HEIGHT={v}")),
        ("|HEIGHT=".into(), format!("|HEIGHT={v}")),
        (codes("0mil", zero), codes(v, new)),
    ] {
        let lib = with_height_keys(&keys);
        let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP)))
            .unwrap_or_else(|e| panic!("{keys}: {e}"));
        let text = parameters(&lib, "R0603B").replace(&keys, &expected);
        assert_eq!(parameters(&out, "R0603B"), text);
        assert!((footprint(&out, "R0603B").height - mm(0.9)).abs() <= 127);
    }
}

#[test]
fn a_height_in_a_copy_of_the_key_is_read_and_stays() {
    // "20mil" as character codes
    for keys in [
        "|UNICODE=EXISTS|HEIGHT=0mil|UNICODE__HEIGHT=50,48,109,105,108|UNICODE=EXISTS",
        "|HEIGHT=0mil|%UTF8%HEIGHT=20mil",
        "|HEIGHT=0mil|height=20mil",
    ] {
        let lib = with_height_keys(keys);
        assert_eq!(footprint(&lib, "R0603B").height, mm(0.508), "{keys}");
        let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        assert_eq!(parameters(&out, "R0603B"), parameters(&lib, "R0603B"));
    }
}

#[test]
fn a_height_at_the_end_of_its_summary_line_keeps_the_line_end() {
    let zero = with_height_key(&sample(), "R0603B", Some("0mil"));
    let (next, line) = (
        "Name=C0603M|Pad Count=2|Height=20",
        "Name=R0603B|Pad Count=2|Height=",
    );
    for (text, new) in [
        (
            format!("{line}0\r\n{next}\r\n"),
            format!("{line}35.4331\r\n{next}\r\n\0"),
        ),
        (
            format!("{line}0\n{next}\n"),
            format!("{line}35.4331\n{next}\n\0"),
        ),
        // the last line, closed by the NUL only
        (
            format!("{next}\r\n{line}0"),
            format!("{next}\r\n{line}35.4331\0"),
        ),
        (
            format!("{next}\r\n{line}"),
            format!("{next}\r\n{line}35.4331\0"),
        ),
    ] {
        let lib = with_summary(&zero, &text);
        let out = footprint_model_bytes(&lib, "R0603B", Some(&model(SAMPLE_MODEL_STEP))).unwrap();
        let d = &streams(&out)[SUMMARY];
        assert_eq!(d[..4], (new.len() as u32).to_le_bytes());
        assert_eq!(std::str::from_utf8(&d[4..]).unwrap(), new);
    }
}
