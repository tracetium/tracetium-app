//! SchLib reader: every component of the library files in the oracle folder reads; pins decode to plausible values.
use tr_model::sch::SchKind;

#[test]
fn reference_libraries_read() {
    let Ok(p) = std::env::var("TR_SCHLIB") else {
        eprintln!("TR_SCHLIB unset – skipped");
        return;
    };
    let lib = tr_io_refeda::schlib::read_schlib(std::path::Path::new(&p)).unwrap();
    let pins: usize = lib
        .iter()
        .map(|c| c.objects.iter().filter(|o| o.kind == SchKind::Pin).count())
        .sum();
    eprintln!("{} components, {pins} pins", lib.len());
    assert!(lib.len() > 10);
    for c in &lib {
        assert!(!c.name.is_empty());
        for o in &c.objects[1..] {
            assert_eq!(o.owner, Some(tr_model::sch::SchId(0)));
        }
        for pin in c.objects.iter().filter(|o| o.kind == SchKind::Pin) {
            assert!(!pin.text.is_empty(), "{}: pin designator", c.name);
            assert!(pin.pin_length > 0, "{}: pin length", c.name);
            assert!(pin.location.x.abs() < tr_model::units::mil(20000.0));
        }
    }
    // a placed copy written to a sheet reads back with its pins
    let cap = lib
        .iter()
        .find(|c| c.objects.iter().any(|o| o.kind == SchKind::Pin))
        .unwrap();
    let mut objs = cap.objects.clone();
    for o in &mut objs {
        o.touch();
    }
    let dir = std::env::temp_dir().join(format!("tr-schlib-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let top = prj.parent().unwrap().join("Top.SchDoc");
    let mut sheet = tr_io_refeda::schdoc::read_schdoc(&top).unwrap();
    let base = sheet.objects.len() as u32;
    for (k, mut o) in objs.into_iter().enumerate() {
        o.id = tr_model::sch::SchId(base + k as u32);
        o.owner = o.owner.map(|w| tr_model::sch::SchId(base + w.0));
        sheet.objects.push(o);
    }
    let bytes = std::fs::read(&top).unwrap();
    tr_io_refeda::schdoc::write_schdoc(&sheet, Some(&bytes), &top).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&top).unwrap();
    let c = back.of_kind(SchKind::Component).last().unwrap();
    let n = back
        .children(c.id)
        .filter(|o| o.kind == SchKind::Pin)
        .count();
    assert_eq!(
        n,
        cap.objects
            .iter()
            .filter(|o| o.kind == SchKind::Pin)
            .count()
    );
}

#[test]
fn sample_library_reads() {
    let dir = std::env::temp_dir().join(format!("tr-schlib-s-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let lib = tr_io_refeda::schlib::read_schlib(&p).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].name, "RES");
    let pins: Vec<_> = lib[0]
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Pin)
        .collect();
    assert_eq!(pins.len(), 2);
    assert_eq!(
        pins[0].pin_end(),
        tr_model::units::Point::mil(-200.0, 0.0),
        "pin 1 points left (orientation 2)"
    );
    assert_eq!(pins[1].pin_end(), tr_model::units::Point::mil(200.0, 0.0));
    assert_eq!(
        lib[0].objects[0].props.get("LibReference"),
        Some("RES"),
        "keys in SchDoc casing"
    );
}

fn read_streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut out = Vec::new();
    for n in names {
        let mut d = Vec::new();
        c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
        out.push((n, d));
    }
    out.sort();
    out
}

fn edits(
    c: &tr_io_refeda::schlib::LibComponent,
    untouched: bool,
) -> Vec<tr_io_refeda::schlib::LibEdit> {
    c.objects
        .iter()
        .enumerate()
        .map(|(k, o)| tr_io_refeda::schlib::LibEdit {
            props: o.props.clone(),
            record: Some(k),
            untouched,
        })
        .collect()
}

/// SchLib writer v0 (R5) on every library: an unchanged component is written stream-identical; every record
/// re-encoded from its properties (as after an edit) gives the same pin bytes and text records that read back equal;
/// a moved pin with a new designator reads back so and nothing else changes.
fn writer_checks(lib_bytes: &[u8], dir: &std::path::Path) -> usize {
    let lib = tr_io_refeda::schlib::read_schlib_bytes(lib_bytes).unwrap();
    let path = dir.join("t.SchLib");
    let orig = read_streams(lib_bytes);
    let mut checked = 0;
    for c in &lib {
        if c.undecoded > 0 {
            continue;
        }
        tr_io_refeda::schlib::write_schlib_component(lib_bytes, c, &edits(c, true), &path).unwrap();
        assert_eq!(
            read_streams(&std::fs::read(&path).unwrap()),
            orig,
            "{} untouched",
            c.name
        );
        tr_io_refeda::schlib::write_schlib_component(lib_bytes, c, &edits(c, false), &path)
            .unwrap_or_else(|e| panic!("{}: {e}", c.name));
        let back = read_streams(&std::fs::read(&path).unwrap());
        let data = format!("{}/Data", c.storage);
        let (a, b) = (
            &orig.iter().find(|x| x.0 == data).unwrap().1,
            &back.iter().find(|x| x.0 == data).unwrap().1,
        );
        let ra = tr_io_refeda::records::split_raw(a).unwrap();
        let rb = tr_io_refeda::records::split_raw(b).unwrap();
        assert_eq!(ra.len(), rb.len(), "{}", c.name);
        for (x, y) in ra.iter().zip(&rb) {
            if x.0 != 0 {
                assert_eq!(x.1, y.1, "{}: pin re-encoded byte for byte", c.name);
            }
        }
        for ((n, d), (m, e)) in orig.iter().zip(&back) {
            assert_eq!(n, m);
            if n != &data {
                assert!(d == e, "{}: stream {n} changed", c.name);
            }
        }
        // edit: first pin 100 mil right, designator "X9"
        if let Some(k) = c.objects.iter().position(|o| o.kind == SchKind::Pin) {
            let mut ed = edits(c, true);
            ed[k].untouched = false;
            let x = ed[k].props.get_i64("Location.X").unwrap_or(0) + 10;
            ed[k].props.set("Location.X", x.to_string());
            ed[k].props.set("Designator", "X9");
            tr_io_refeda::schlib::write_schlib_component(lib_bytes, c, &ed, &path).unwrap();
            let l2 = tr_io_refeda::schlib::read_schlib(&path).unwrap();
            let c2 = l2.iter().find(|x| x.storage == c.storage).unwrap();
            assert_eq!(c2.objects[k].props.get("Designator"), Some("X9"));
            // a new pin: one more record, FileHeader Weight follows
            let mut ed3 = edits(c, true);
            let mut np = tr_io_refeda::schdoc::new::pin(
                tr_model::units::Point::new(0, 0),
                "N",
                "99",
                tr_model::units::mil(300.0),
                0,
            );
            tr_io_refeda::schdoc::sync_props(&mut np);
            ed3.push(tr_io_refeda::schlib::LibEdit {
                props: np.props.clone(),
                record: None,
                untouched: false,
            });
            let w = |b: &[u8]| {
                let fh = read_streams(b)
                    .into_iter()
                    .find(|x| x.0 == "/FileHeader")
                    .unwrap()
                    .1;
                tr_io_refeda::records::parse_props(&fh[4..]).get_i64("Weight")
            };
            tr_io_refeda::schlib::write_schlib_component(lib_bytes, c, &ed3, &path).unwrap();
            let after = std::fs::read(&path).unwrap();
            assert_eq!(w(&after), w(lib_bytes).map(|x| x + 1), "{} Weight", c.name);
            // RefEDA cannot read a component Data stream that ends with a binary pin (oracle R20261102T2207):
            // the appended pin moves behind the last pin run
            let d3 = read_streams(&after)
                .into_iter()
                .find(|x| x.0 == data)
                .unwrap()
                .1;
            let r3 = tr_io_refeda::records::split_raw(&d3).unwrap();
            assert!(
                r3.last().map(|x| x.0) == Some(0) || r3.iter().all(|x| x.0 != 0),
                "{}: Data ends with a binary pin",
                c.name
            );
            let l3 = tr_io_refeda::schlib::read_schlib_bytes(&after).unwrap();
            let c3 = l3.iter().find(|x| x.storage == c.storage).unwrap();
            assert_eq!(c3.objects.len(), c.objects.len() + 1);
            assert_eq!(
                c2.objects[k].location.x,
                c.objects[k].location.x + tr_model::units::mil(100.0)
            );
            for (j, (o, p)) in c.objects.iter().zip(&c2.objects).enumerate() {
                if j != k {
                    assert_eq!(o.props, p.props, "{} object {j}", c.name);
                }
            }
        }
        checked += 1;
    }
    checked
}

#[test]
fn schlib_writer_sample() {
    let dir = std::env::temp_dir().join(format!("tr_schlib_w_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let n = writer_checks(&std::fs::read(&p).unwrap(), &dir);
    assert_eq!(n, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Object index of the footprint model (record 45) and of its owner after reading `path`.
fn model_owner(path: &std::path::Path) -> (usize, Option<u32>, usize) {
    let lib = tr_io_refeda::schlib::read_schlib(path).unwrap();
    let c = &lib[0];
    let k = |r: &str| {
        c.objects
            .iter()
            .position(|o| o.props.get("RECORD") == Some(r))
            .unwrap()
    };
    let m = k("45");
    (m, c.objects[m].owner.map(|o| o.0), k("44"))
}

#[test]
fn a_pin_added_or_a_record_removed_keeps_the_model_under_its_implementation_list() {
    let dir = std::env::temp_dir().join(format!("tr_schlib_own_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let lib = tr_io_refeda::schlib::read_schlib_bytes(&bytes).unwrap();
    let c = &lib[0];
    let (_, owner, list) = model_owner(&p);
    assert_eq!(owner, Some(list as u32), "sample: model under record 44");
    // a new pin appended (it moves in front of the graphics – every later record shifts by one)
    let mut ed = edits(c, true);
    let mut np = tr_io_refeda::schdoc::new::pin(
        tr_model::units::Point::new(0, 0),
        "N",
        "3",
        tr_model::units::mil(300.0),
        0,
    );
    tr_io_refeda::schdoc::sync_props(&mut np);
    ed.push(tr_io_refeda::schlib::LibEdit {
        props: np.props.clone(),
        record: None,
        untouched: false,
    });
    let out = dir.join("pin.SchLib");
    tr_io_refeda::schlib::write_schlib_component(&bytes, c, &ed, &out).unwrap();
    let (_, owner, list) = model_owner(&out);
    assert_eq!(owner, Some(list as u32), "added pin: model under record 44");
    // the rectangle removed (every later record shifts back by one)
    let ed: Vec<_> = edits(c, true)
        .into_iter()
        .filter(|e| e.props.get("RECORD") != Some("14"))
        .collect();
    let out = dir.join("del.SchLib");
    tr_io_refeda::schlib::write_schlib_component(&bytes, c, &ed, &out).unwrap();
    let (_, owner, list) = model_owner(&out);
    assert_eq!(
        owner,
        Some(list as u32),
        "removed rectangle: model under 44"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schlib_add_and_remove_components() {
    let dir = std::env::temp_dir().join(format!("tr_schlib_ar_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let sample = std::fs::read(&p).unwrap();
    // the sample has one component: add only
    let path = dir.join("ar.SchLib");
    tr_io_refeda::schlib::add_schlib_component(&sample, "NEW_PART", &path).unwrap();
    assert_eq!(tr_io_refeda::schlib::read_schlib(&path).unwrap().len(), 2);
    tr_io_refeda::schlib::remove_schlib_component(
        &std::fs::read(&path).unwrap(),
        "NEW_PART",
        &path,
    )
    .unwrap();
    assert_eq!(tr_io_refeda::schlib::read_schlib(&path).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-228: the four IEEE symbols of a library pin are read as the properties a sheet's pin has, so a part placed
/// from the library keeps them; a changed pin writes them back into their bytes (inner edge, outer edge, inside,
/// outside), and an untouched pin stays byte for byte.
#[test]
fn ieee_symbols_of_a_library_pin_are_read_and_written() {
    let dir = std::env::temp_dir().join(format!("tr_schlib_ieee_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let lib = tr_io_refeda::schlib::read_schlib_bytes(&bytes).unwrap();
    let keys = [
        ("Symbol_InnerEdge", "3"),
        ("Symbol_OuterEdge", "1"),
        ("Symbol_Inner", "13"),
        ("Symbol_Outer", "33"),
    ];
    let pin = |c: &tr_io_refeda::schlib::LibComponent| {
        let is_pin = |o: &tr_model::sch::SchObject| o.kind == SchKind::Pin;
        c.objects.iter().position(is_pin).unwrap()
    };
    let at = pin(&lib[0]);
    let read = |c: &tr_io_refeda::schlib::LibComponent| {
        keys.map(|(k, _)| c.objects[at].props.get(k).map(str::to_string))
    };
    assert_eq!(read(&lib[0]), [None, None, None, None]);
    let mut ed = edits(&lib[0], true);
    for (k, v) in keys {
        ed[at].props.set(k, v);
    }
    ed[at].untouched = false;
    let out = dir.join("ieee.SchLib");
    tr_io_refeda::schlib::write_schlib_component(&bytes, &lib[0], &ed, &out).unwrap();
    let marked = std::fs::read(&out).unwrap();
    let back = tr_io_refeda::schlib::read_schlib_bytes(&marked).unwrap();
    assert_eq!(read(&back[0]), keys.map(|(_, v)| Some(v.to_string())));
    let raw = |c: &tr_io_refeda::schlib::LibComponent| c.records[at].clone();
    assert_eq!(raw(&back[0])[12..16], [3, 1, 13, 33]);

    // another field of the pin changed: the symbols stay; one set to 0 goes; an untouched pin keeps its bytes
    let mut ed = edits(&back[0], true);
    ed[at].props.set("Name", "RENAMED");
    ed[at].props.set("Symbol_Outer", "0");
    ed[at].untouched = false;
    tr_io_refeda::schlib::write_schlib_component(&marked, &back[0], &ed, &out).unwrap();
    let again = tr_io_refeda::schlib::read_schlib(&out).unwrap();
    assert_eq!(raw(&again[0])[12..16], [3, 1, 13, 0]);
    let ed = edits(&back[0], true);
    tr_io_refeda::schlib::write_schlib_component(&marked, &back[0], &ed, &out).unwrap();
    let same = tr_io_refeda::schlib::read_schlib(&out).unwrap();
    assert_eq!(raw(&same[0]), raw(&back[0]));

    // a value that does not fit the byte is refused, nothing is written over
    let mut ed = edits(&back[0], true);
    ed[at].props.set("Symbol_Outer", "256");
    ed[at].untouched = false;
    let refused = tr_io_refeda::schlib::write_schlib_component(&marked, &back[0], &ed, &out);
    assert!(refused.unwrap_err().to_string().contains("Symbol_Outer"));
    let _ = std::fs::remove_dir_all(&dir);
}
