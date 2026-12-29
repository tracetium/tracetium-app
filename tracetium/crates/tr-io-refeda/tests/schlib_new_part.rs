//! A new SchLib component with its content in one write (R14: a part made over MCP): into a new library file or
//! appended to an existing one; owners, header list, `Weight` and the untouched streams checked on the written bytes.
use std::path::{Path, PathBuf};
use tr_io_refeda::records;
use tr_io_refeda::schlib::{self, LibEdit};
use tr_model::sch::{Props, SchKind};
use tr_model::units::{mil, Point};

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr_schlib_np_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn edit(props: Props) -> LibEdit {
    LibEdit {
        props,
        record: None,
        untouched: false,
    }
}

fn text(s: &str) -> Props {
    records::parse_props(s.as_bytes())
}

fn pin(x: f64, y: f64, name: &str, des: &str, orientation: u8) -> LibEdit {
    let mut p =
        tr_io_refeda::schdoc::new::pin(Point::mil(x, y), name, des, mil(300.0), orientation);
    tr_io_refeda::schdoc::sync_props(&mut p);
    edit(p.props)
}

/// LDO3: component, body rectangle, designator, implementation list (index 3) and its model, then three pins given
/// last (the writer moves them in front of the graphics).
fn ldo_objects() -> Vec<LibEdit> {
    let mut rect =
        tr_io_refeda::schdoc::new::lib_rect(Point::mil(-300.0, -200.0), Point::mil(300.0, 200.0));
    tr_io_refeda::schdoc::sync_props(&mut rect);
    vec![
        edit(text("|RECORD=1|PartCount=2|DisplayModeCount=1|OwnerPartId=-1|CurrentPartId=1|LibraryPath=*|AreaColor=11599871|Color=128")),
        edit(rect.props),
        edit(text("|RECORD=34|OwnerPartId=-1|Location.X=-30|Location.Y=22|Color=8388608|FontID=1|Text=U?|Name=Designator")),
        edit(text("|RECORD=44")),
        edit(text("|RECORD=45|OwnerIndex=3|ModelName=SOT23|ModelType=PCBLIB|DatafileCount=1|ModelDatafileEntity0=Lib.PcbLib|ModelDatafileKind0=PCBLib|IsCurrent=T")),
        pin(-600.0, 0.0, "VIN", "3", 0),
        pin(600.0, 0.0, "VOUT", "2", 2),
        pin(0.0, -500.0, "GND", "1", 1),
    ]
}

fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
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

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    streams(bytes).into_iter().find(|x| x.0 == name).unwrap().1
}

fn header(bytes: &[u8]) -> Props {
    records::parse_props(&stream(bytes, "/FileHeader")[4..])
}

fn sample(d: &Path) -> PathBuf {
    let p = d.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    p
}

/// The raw `OWNERINDEX` of the model record and the record index of the implementation list in a `Data` stream.
fn raw_model_owner(data: &[u8]) -> (Option<i64>, usize) {
    let recs = records::split_raw(data).unwrap();
    let props: Vec<Props> = recs
        .iter()
        .map(|(k, r)| {
            if *k == 0 {
                records::parse_props(&r[4..])
            } else {
                Props::default()
            }
        })
        .collect();
    let model = props
        .iter()
        .find(|p| p.get("RECORD") == Some("45"))
        .unwrap();
    let list = props
        .iter()
        .position(|p| p.get("RECORD") == Some("44"))
        .unwrap();
    (model.get_i64("OwnerIndex"), list)
}

#[test]
fn a_new_library_holds_the_new_part_with_its_pins_and_footprint_model() {
    let d = dir("new");
    let path = d.join("Proj.SchLib");
    schlib::add_schlib_component_with_objects(
        None,
        &path,
        "LDO3",
        "3.3 V regulator",
        &ldo_objects(),
    )
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let lib = schlib::read_schlib_bytes(&bytes).unwrap();
    assert_eq!(lib.len(), 1);
    let c = &lib[0];
    assert_eq!(
        (c.name.as_str(), c.description.as_str()),
        ("LDO3", "3.3 V regulator")
    );
    assert_eq!(c.storage, "/LDO3");
    let pins: Vec<_> = c
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Pin)
        .collect();
    let des: Vec<_> = pins
        .iter()
        .map(|p| p.props.get("Designator").unwrap())
        .collect();
    assert_eq!(des, ["3", "2", "1"]);
    assert_eq!(pins[0].props.get("Name"), Some("VIN"));
    assert_eq!(pins[0].location, Point::mil(-600.0, 0.0));
    assert_eq!(pins[2].location, Point::mil(0.0, -500.0));
    assert_eq!(pins[0].pin_length, mil(300.0));
    // the model stays under its implementation list
    let list = c
        .objects
        .iter()
        .position(|o| o.props.get("RECORD") == Some("44"))
        .unwrap();
    let model = c
        .objects
        .iter()
        .find(|o| o.props.get("RECORD") == Some("45"))
        .unwrap();
    assert_eq!(model.owner.map(|o| o.0 as usize), Some(list));
    assert_eq!(model.props.get("ModelName"), Some("SOT23"));
    // raw bytes: OWNERINDEX = record index of the list in the final order; pins in front, no pin last; keys upper case
    let data = stream(&bytes, "/LDO3/Data");
    let (owner, list_rec) = raw_model_owner(&data);
    assert_eq!(owner, Some(list_rec as i64));
    let recs = records::split_raw(&data).unwrap();
    let kinds: Vec<u8> = recs.iter().map(|r| r.0).collect();
    assert_eq!(kinds, [0, 1, 1, 1, 0, 0, 0, 0]);
    assert!(String::from_utf8_lossy(recs[0].1).contains("|LIBREFERENCE=LDO3|"));
    // header: the sample's keys, a fresh UniqueID, one component, Weight = record count
    let h = header(&bytes);
    assert_eq!(h.get("CompCount"), Some("1"));
    assert_eq!(h.get("LibRef0"), Some("LDO3"));
    assert_eq!(h.get("CompDescr0"), Some("3.3 V regulator"));
    assert_eq!(h.get("PartCount0"), Some("2"));
    assert_eq!(h.get_i64("Weight"), Some(recs.len() as i64));
    assert_eq!(h.get("FontName1"), Some("Times New Roman"));
    let uid = h.get("UniqueID").unwrap();
    assert!(uid != "ESSAMPLE" && uid.len() == 8 && uid.chars().all(|c| c.is_ascii_uppercase()));
    let names: Vec<String> = streams(&bytes).into_iter().map(|x| x.0).collect();
    assert_eq!(names, ["/FileHeader", "/LDO3/Data", "/Storage"]);
    // the compound-file version of the sample (the reference writes version 3)
    let sample_bytes = std::fs::read(sample(&d)).unwrap();
    let v = |b: &[u8]| {
        cfb::CompoundFile::open(std::io::Cursor::new(b.to_vec()))
            .unwrap()
            .version()
    };
    assert_eq!(v(&bytes), v(&sample_bytes));
    assert!(!d.join("Proj.SchLib.tmp").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// Corpus (not in CI): every decodable component of the library in `TR_SCHLIB`, rebuilt as a NEW part from its read
/// properties, reads back record for record with the same properties and owners.
#[test]
fn corpus_parts_rebuilt_as_new_parts_read_back_alike() {
    let Ok(src) = std::env::var("TR_SCHLIB") else {
        eprintln!("TR_SCHLIB unset – skipped");
        return;
    };
    let d = dir("corpus");
    let mut n = 0;
    for (k, c) in schlib::read_schlib(Path::new(&src))
        .unwrap()
        .iter()
        .enumerate()
    {
        if c.undecoded > 0 {
            continue;
        }
        let objs: Vec<LibEdit> = c.objects.iter().map(|o| edit(o.props.clone())).collect();
        let path = d.join(format!("c{k}.SchLib"));
        if let Err(e) =
            schlib::add_schlib_component_with_objects(None, &path, &c.name, &c.description, &objs)
        {
            assert!(e.to_string().contains("component name"), "{}: {e}", c.name);
            continue;
        }
        let back = schlib::read_schlib(&path).unwrap();
        let b = &back[0];
        let order = schlib::pins_not_last(&objs);
        assert_eq!(b.objects.len(), order.len(), "{}", c.name);
        for (o, w) in b.objects.iter().zip(&order) {
            for (key, v) in &w.props.0 {
                if key != "OwnerIndex" {
                    assert_eq!(o.props.get(key), Some(v.as_str()), "{}: {key}", c.name);
                }
            }
        }
        let kinds = |v: &[tr_model::sch::SchObject]| v.iter().map(|o| o.kind).collect::<Vec<_>>();
        if order.len() == c.objects.len() && kinds(&b.objects) == kinds(&c.objects) {
            let owners =
                |v: &[tr_model::sch::SchObject]| v.iter().map(|o| o.owner).collect::<Vec<_>>();
            assert_eq!(owners(&b.objects), owners(&c.objects), "{} owners", c.name);
        }
        n += 1;
    }
    eprintln!("{n} corpus parts rebuilt");
    assert!(n > 0);
    let _ = std::fs::remove_dir_all(&d);
}

/// The text records of a `Data` stream as `KEY=value` lists, a pin as an empty list.
fn raw_records(data: &[u8]) -> Vec<Vec<(String, String)>> {
    records::split_raw(data)
        .unwrap()
        .iter()
        .map(|(kind, r)| match kind {
            0 => records::parse_props(&r[4..])
                .0
                .into_iter()
                .map(|(k, v)| (k.to_ascii_uppercase(), v))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// The Comment record of a part with nothing drawn is, key for key, the measured one: comment set, a
/// text starting with `=`, and not set (`*`).
#[test]
fn the_comment_of_a_part_is_written_as_measured_right_after_the_designator() {
    let d = dir("comment");
    let p = sample(&d);
    let before = std::fs::read(&p).unwrap();
    for (name, comment, stored) in [
        ("C1", "Q329 comment", "Q329 comment"),
        ("C2", "=Value", "=Value"),
        ("C3", "", "*"),
        ("C4", " * ", "*"),
    ] {
        let objs = vec![
            ldo_objects().remove(0),
            ldo_objects().remove(2),
            schlib::comment_object(comment),
        ];
        schlib::add_schlib_component_with_objects(Some(&p), &p, name, "", &objs).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        let recs = raw_records(&stream(&bytes, &format!("/{name}/Data")));
        assert_eq!(recs.len(), 3, "{name}");
        assert_eq!(recs[1][0], ("RECORD".into(), "34".into()), "{name}");
        let mut want = vec![
            ("RECORD", "41"),
            ("INDEXINSHEET", "-1"),
            ("OWNERPARTID", "-1"),
            ("LOCATION.X", "-5"),
            ("LOCATION.Y", "-15"),
            ("COLOR", "8388608"),
            ("FONTID", "1"),
        ];
        want.extend([("TEXT", stored), ("NAME", "Comment")]);
        let (uid, rest) = recs[2].split_last().unwrap();
        let rest: Vec<(&str, &str)> = rest.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(rest, want, "{name}");
        assert_eq!(uid.0, "UNIQUEID");
        assert!(uid.1.len() == 8 && uid.1.chars().all(|c| c.is_ascii_uppercase()));
        // the part that was in the library keeps its bytes
        assert!(stream(&bytes, "/RES/Data") == stream(&before, "/RES/Data"));
        let lib = schlib::read_schlib_bytes(&bytes).unwrap();
        let c = lib.iter().find(|c| c.name == name).unwrap();
        let o = &c.objects[2];
        assert_eq!(
            (o.kind, o.name.as_str(), o.text.as_str(), o.hidden),
            (SchKind::Parameter, "Comment", stored, false)
        );
        assert_eq!(o.owner.map(|w| w.0), Some(0));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Editing another object of the part keeps the Comment record byte for byte, `IndexInSheet` included.
#[test]
fn an_unedited_comment_record_keeps_its_bytes_when_the_part_is_saved() {
    let d = dir("comment_keep");
    let p = d.join("Proj.SchLib");
    let mut objs = ldo_objects();
    objs.insert(3, schlib::comment_object("LDO 3.3V"));
    objs[5].props.set("OwnerIndex", "4");
    schlib::add_schlib_component_with_objects(None, &p, "LDO3", "", &objs).unwrap();
    let before = std::fs::read(&p).unwrap();
    let c = schlib::read_schlib_bytes(&before).unwrap().remove(0);
    let edits: Vec<LibEdit> = c
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let mut e = LibEdit {
                props: o.props.clone(),
                record: Some(i),
                untouched: o.kind != SchKind::Designator,
            };
            if o.kind == SchKind::Designator {
                e.props.set("Text", "IC?");
            }
            e
        })
        .collect();
    schlib::write_schlib_component(&before, &c, &edits, &p).unwrap();
    let after = std::fs::read(&p).unwrap();
    let comment = |bytes: &[u8]| -> Vec<u8> {
        let data = stream(bytes, "/LDO3/Data");
        let recs = records::split_raw(&data).unwrap();
        let r = recs
            .iter()
            .find(|(k, r)| *k == 0 && r[4..].starts_with(b"|RECORD=41|INDEXINSHEET=-1|"));
        r.expect("the comment record").1.to_vec()
    };
    assert!(comment(&before) == comment(&after));
    assert!(before != after);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_new_library_never_overwrites_an_existing_file() {
    let d = dir("exists");
    let path = d.join("Proj.SchLib");
    std::fs::write(&path, b"not a library").unwrap();
    let e = schlib::add_schlib_component_with_objects(None, &path, "LDO3", "", &ldo_objects())
        .unwrap_err();
    assert!(e.to_string().contains("exists"), "{e}");
    assert_eq!(std::fs::read(&path).unwrap(), b"not a library");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_part_appended_to_a_library_extends_its_header_and_leaves_the_rest_byte_identical() {
    let d = dir("append");
    let p = sample(&d);
    let before = std::fs::read(&p).unwrap();
    let objs = ldo_objects();
    schlib::add_schlib_component_with_objects(Some(&p), &p, "LDO3", "Regulator", &objs).unwrap();
    let after = std::fs::read(&p).unwrap();
    let lib = schlib::read_schlib_bytes(&after).unwrap();
    let names: Vec<_> = lib.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["LDO3", "RES"]);
    let (hb, ha) = (header(&before), header(&after));
    assert_eq!(ha.get("CompCount"), Some("2"));
    assert_eq!(ha.get("LibRef0"), Some("RES"));
    assert_eq!(ha.get("LibRef1"), Some("LDO3"));
    assert_eq!(ha.get("CompDescr1"), Some("Regulator"));
    assert_eq!(ha.get("PartCount1"), Some("2"));
    assert_eq!(ha.get("UniqueID"), hb.get("UniqueID"));
    assert_eq!(
        ha.get_i64("Weight"),
        hb.get_i64("Weight").map(|w| w + objs.len() as i64)
    );
    for (n, data) in streams(&before) {
        if n != "/FileHeader" {
            assert!(stream(&after, &n) == data, "{n} changed");
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn bad_names_and_owners_are_refused_and_write_nothing() {
    let d = dir("bad");
    let p = sample(&d);
    let before = std::fs::read(&p).unwrap();
    let out = d.join("out.SchLib");
    let objs = ldo_objects();
    for name in ["res", "A:B", "A/B", "A!B", "A\\B", "", &"X".repeat(32)] {
        assert!(
            schlib::add_schlib_component_with_objects(Some(&p), &out, name, "", &objs).is_err(),
            "{name:?}"
        );
        assert!(
            schlib::add_schlib_component_with_objects(None, &out, name, "", &objs).is_err()
                || name == "res"
        );
    }
    let _ = std::fs::remove_file(&out);
    // an owner that is not an earlier object (itself, or no object at all)
    for owner in ["4", "99"] {
        let mut bad = ldo_objects();
        bad[4].props.set("OwnerIndex", owner);
        assert!(
            schlib::add_schlib_component_with_objects(Some(&p), &out, "LDO3", "", &bad).is_err()
        );
    }
    // objects read from a file are not new
    let mut read = ldo_objects();
    read[1].record = Some(1);
    assert!(schlib::add_schlib_component_with_objects(Some(&p), &out, "LDO3", "", &read).is_err());
    // the component record first
    let mut first = ldo_objects();
    first.swap(0, 1);
    assert!(schlib::add_schlib_component_with_objects(Some(&p), &out, "LDO3", "", &first).is_err());
    assert!(!out.exists());
    assert_eq!(std::fs::read(&p).unwrap(), before);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_failed_self_check_leaves_the_library_as_it_was() {
    let d = dir("check");
    let p = sample(&d);
    let before = std::fs::read(&p).unwrap();
    // IndexInSheet is not a library property: the reader drops it, so the written part does not read back equal
    let mut objs = ldo_objects();
    objs[2].props.set("IndexInSheet", "3");
    let e = schlib::add_schlib_component_with_objects(Some(&p), &p, "LDO3", "", &objs).unwrap_err();
    assert!(e.to_string().contains("self-check"), "{e}");
    assert_eq!(std::fs::read(&p).unwrap(), before);
    assert!(!d.join("Sample.SchLib.tmp").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// Every body graphic of a new part says that it is one (Q-452), else a click on it selects the graphic, not the part.
#[test]
fn the_body_graphics_of_a_new_part_are_marked_as_its_body() {
    let d = dir("body");
    let path = d.join("Body.SchLib");
    let mut objects = ldo_objects();
    let mut line =
        tr_io_refeda::schdoc::new::lib_line(Point::mil(0.0, 0.0), Point::mil(100.0, 0.0));
    tr_io_refeda::schdoc::sync_props(&mut line);
    objects.insert(2, edit(line.props));
    // the implementation list moved by one record
    objects[5].props.set("OwnerIndex", "4");
    schlib::add_schlib_component_with_objects(None, &path, "LDO3", "", &objects).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let data = stream(&bytes, "/LDO3/Data");
    let raw = String::from_utf8_lossy(&data).into_owned();
    for start in ["|RECORD=14|", "|RECORD=13|"] {
        assert!(
            raw.contains(&format!("{start}ISNOTACCESIBLE=T|OWNERPARTID=1|")),
            "{raw}"
        );
    }

    // a pin, the designator and the models are no body
    assert_eq!(raw.matches("ISNOTACCESIBLE").count(), 2);
}

/// Q-488: a library of many parts: header list, `Weight` and fonts, read here record by record; a part that cannot be
/// stored is named and the others stay.
#[test]
fn a_library_of_many_parts_in_one_write() {
    use tr_io_refeda::schlib_build::{replace_library, schlib_of_parts, storable_name, NewPart};
    let part = |name: &str, objects: Vec<LibEdit>| NewPart {
        name: name.into(),
        description: format!("{name} text"),
        objects,
    };
    let mut off_grid = ldo_objects();
    for o in &mut off_grid {
        if o.props.get("RECORD") == Some("2") {
            o.props.set("Location.X_Frac", "5");
        }
    }
    let parts = [
        part("B1", ldo_objects()),
        part("OFF", off_grid),
        part("A2", ldo_objects()),
    ];
    let font = |name: &str, size: u16| tr_model::sch::SchFont {
        name: name.into(),
        size,
        bold: size == 14,
        italic: false,
        underline: false,
        rotation: 0,
    };
    let built = schlib_of_parts(&parts, &[font("Arial", 10), font("Courier New", 14)]).unwrap();
    let [(1, why)] = built.left_out.as_slice() else {
        panic!("{:?}", built.left_out)
    };
    assert!(why.contains("grid"), "{why}");

    let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(&built.bytes)).unwrap();
    let mut read = |name: &str| {
        let mut d = Vec::new();
        std::io::Read::read_to_end(&mut cf.open_stream(name).unwrap(), &mut d).unwrap();
        d
    };
    let header = records::parse_props(&read("/FileHeader")[4..]);
    let stored = ldo_objects().len();
    let expected = [
        ("CompCount", "2".to_string()),
        ("LibRef0", "B1".into()),
        ("LibRef1", "A2".into()),
        ("CompDescr1", "A2 text".into()),
        ("Weight", (2 * stored).to_string()),
        ("FontIdCount", "2".into()),
        ("FontName2", "Courier New".into()),
        ("Size2", "14".into()),
        ("Bold2", "T".into()),
    ];
    for (k, v) in expected {
        assert_eq!(header.get(k), Some(v.as_str()), "{k}");
    }
    assert_eq!(header.get("LibRef2"), None);
    for name in ["B1", "A2"] {
        let data = read(&format!("/{name}/Data"));
        assert_eq!(records::split_raw(&data).unwrap().len(), stored);
    }
    assert!(schlib_of_parts(&parts[1..2], &[]).is_err());

    // the same parts give the same streams again, and every part is stored as in a library of its own
    let fonts = [font("Arial", 10), font("Courier New", 14)];
    let streams = |bytes: &[u8]| {
        let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
        let of_file: Vec<_> = c.walk().filter(|e| e.is_stream()).collect();
        let mut all = std::collections::BTreeMap::new();
        for e in of_file {
            let mut d = Vec::new();
            std::io::Read::read_to_end(&mut c.open_stream(e.path()).unwrap(), &mut d).unwrap();
            all.insert(e.path().to_string_lossy().replace('\\', "/"), d);
        }
        all
    };
    // each write makes new unique ids
    let streams = |bytes: &[u8]| {
        let mut all = streams(bytes);
        for d in all.values_mut() {
            let key = b"|UniqueID=";
            let at: Vec<_> = (0..d.len()).filter(|i| d[*i..].starts_with(key)).collect();
            for i in at {
                d[i + key.len()..][..8].fill(b'?');
            }
        }
        all
    };
    let file = streams(&built.bytes);
    assert_eq!(
        streams(&schlib_of_parts(&parts, &fonts).unwrap().bytes),
        file
    );
    for p in [&parts[0], &parts[2]] {
        let one = schlib_of_parts(std::slice::from_ref(p), &fonts).unwrap();
        let stream = format!("/{}/Data", p.name);
        assert_eq!(streams(&one.bytes)[&stream], file[&stream], "{stream}");
    }

    // names: what a storage cannot be called, its length, and the streams a library has itself
    let taken = ["Res".to_string()];
    for (name, stored) in [
        ("RES", "RES_2"),
        ("a/b:c", "a_b_c"),
        ("storage", "storage_2"),
        ("  ", "Component"),
        ("..", "__"),
    ] {
        assert_eq!(storable_name(name, &taken), stored);
    }
    // the names the library file keeps for itself: a component called so is stored under another one, not left out
    for name in ["FileHeader", "library", "SectionKeys", "FileVersionInfo"] {
        assert_eq!(storable_name(name, &[]), format!("{name}_2"));
    }
    let long = "x".repeat(40);
    let first = storable_name(&long, &[]);
    let second = storable_name(&long, std::slice::from_ref(&first));
    assert_eq!((first.len(), second.len()), (31, 31));
    assert!(second.ends_with("x_2"));
    // a storage name counts UTF-16 units: 31 of them are 15 of these characters
    assert_eq!(
        storable_name(&"\u{1F600}".repeat(18), &[]).chars().count(),
        15
    );
    // the file compares in capitals, where the micro sign and the Greek letter are one
    let micro = storable_name("C10\u{b5}F", &[]);
    assert_eq!(
        storable_name("C10\u{3bc}F", std::slice::from_ref(&micro)),
        "C10\u{3bc}F_2"
    );
    let both = [
        part(&micro, ldo_objects()),
        part("C10\u{3bc}F_2", ldo_objects()),
    ];
    assert!(schlib_of_parts(&both, &[]).unwrap().left_out.is_empty());
    // a pin text that the binary record cannot hold is a short reason
    let mut omega = ldo_objects();
    for o in &mut omega {
        if o.props.get("RECORD") == Some("2") {
            o.props.set("Name", "\u{3a9}");
        }
    }
    let e = schlib_of_parts(&[part("OHM", omega)], &[])
        .unwrap_err()
        .to_string();
    assert!(e.contains("cannot hold") && e.len() < 200, "{e}");

    // an existing file is changed as a whole
    let path = dir("many").join("Old.SchLib");
    std::fs::write(&path, b"old").unwrap();
    replace_library(&path, &built.bytes).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), built.bytes);
}
