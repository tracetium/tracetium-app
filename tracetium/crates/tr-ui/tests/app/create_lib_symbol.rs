//! R14 `create_symbol` (Q-302 step 2): `OpenProject::create_lib_symbol` writes a new library part – pins at the
//! points the spec gives, designator `<prefix>?`, the footprint model of a project footprint library – into the
//! project's SchLib, or into a new `<project>.SchLib` it adds to the project; it never overwrites a file.
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::Point;
use tr_ui::project::{pin_type, PinSide, SymbolError, SymbolPin, SymbolSpec};
use tr_ui::TracetiumApp;

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tr-ui-symbol-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sample_app(tag: &str) -> (TracetiumApp, std::path::PathBuf) {
    let prj = tr_io_refeda::sample::write_sample_project(&dir(tag)).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    (app, prj.parent().unwrap().to_path_buf())
}

/// A project with no schematic library: one footprint library (Sample.PcbLib, footprint R0603).
fn bare_app(tag: &str) -> (TracetiumApp, std::path::PathBuf) {
    let d = dir(tag);
    tr_io_refeda::sample::write_sample_pcblib(&d.join("Sample.PcbLib")).unwrap();
    let prj = d.join("Bare.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Sample.PcbLib\r\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    (app, d)
}

fn pin(number: &str, name: &str, kind: &str, side: PinSide) -> SymbolPin {
    SymbolPin {
        number: number.into(),
        name: name.into(),
        electrical: pin_type(kind).unwrap(),
        side,
        position: None,
    }
}

/// LDO3 of the plan: GND 1 (bottom), VOUT 2 (right), VIN 3 (left) and the tab VOUT 4 (right) – a pin name twice
/// is legal, a pin number twice is not.
fn ldo(footprint: &str) -> SymbolSpec {
    SymbolSpec {
        name: "LDO3".into(),
        prefix: "U".into(),
        comment: "LDO 3.3V".into(),
        description: "3.3 V regulator".into(),
        pins: vec![
            pin("1", "GND", "power", PinSide::Bottom),
            pin("2", "VOUT", "output", PinSide::Right),
            pin("3", "VIN", "input", PinSide::Left),
            pin("4", "VOUT", "output", PinSide::Right),
        ],
        footprint: Some(footprint.into()),
    }
}

fn part(lib: &std::path::Path, name: &str) -> Vec<SchObject> {
    tr_io_refeda::schlib::read_schlib(lib)
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name} not in {}", lib.display()))
        .objects
}

/// The footprint model of a library part as placement reads it: a PCBLIB model under the implementation list.
fn model(objs: &[SchObject]) -> Option<&SchObject> {
    objs.iter().find(|m| {
        m.kind == SchKind::Implementation
            && m.props.get("ModelType") == Some("PCBLIB")
            && m.owner
                .is_some_and(|o| objs[o.0 as usize].kind == SchKind::ImplementationList)
    })
}

#[test]
fn a_part_goes_into_the_projects_schlib_with_pins_designator_and_footprint() {
    let (mut app, d) = sample_app("ldo");
    let p = app.project.as_mut().unwrap();
    let made = p.create_lib_symbol(None, &ldo("r0603")).unwrap();
    assert_eq!(
        (made.library.as_str(), made.created, made.part.as_str()),
        ("Sample.SchLib", false, "LDO3")
    );
    assert_eq!(made.designator, "U?");
    assert_eq!(made.footprint.as_deref(), Some("R0603"));
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    // body 600 x 300 mil from (0, -300) to (600, 0); 300-mil pins pointing away from it
    let want = [
        ("1", "GND", Point::mil(100.0, -600.0)),
        ("2", "VOUT", Point::mil(900.0, -100.0)),
        ("3", "VIN", Point::mil(-300.0, -100.0)),
        ("4", "VOUT", Point::mil(900.0, -200.0)),
    ];
    let got: Vec<(&str, &str, Point)> = made
        .pins
        .iter()
        .map(|(n, m, at)| (n.as_str(), m.as_str(), *at))
        .collect();
    assert_eq!(got, want);
    let lib = d.join("Sample.SchLib");
    let objs = part(&lib, "LDO3");
    let pins: Vec<&SchObject> = objs.iter().filter(|o| o.kind == SchKind::Pin).collect();
    assert_eq!(pins.len(), 4);
    for (n, name, at) in want {
        let p = pins
            .iter()
            .find(|p| p.props.get("Designator") == Some(n))
            .unwrap();
        assert_eq!(
            (p.props.get("Name"), p.pin_end()),
            (Some(name), at),
            "pin {n}"
        );
    }
    let electrical = |n: &str| {
        pins.iter()
            .find(|p| p.props.get("Designator") == Some(n))
            // the reader leaves out Electrical = 0 (input), the default
            .map(|p| p.props.get_i64("Electrical").unwrap_or(0))
    };
    assert_eq!(
        [electrical("1"), electrical("2"), electrical("3")],
        [Some(7), Some(2), Some(0)]
    );
    let des = objs.iter().find(|o| o.kind == SchKind::Designator).unwrap();
    assert_eq!(des.text, "U?");
    // Q-377: the solid body is written right after the component record, before the pins (record order is the
    // paint order – a body after the pins covers the pin names)
    assert_eq!(objs[1].kind, SchKind::Rectangle);
    assert!(objs[2..6].iter().all(|o| o.kind == SchKind::Pin));
    let m = model(&objs).expect("footprint model under the implementation list");
    assert_eq!(m.props.get("ModelName"), Some("R0603"));
    assert_eq!(m.props.get("ModelDatafileEntity0"), Some("Sample.PcbLib"));
    // the description is the component description, the comment its own parameter right after the designator, visible,
    // where every library part has it
    let comp = &objs[0];
    assert_eq!(
        comp.props.get("ComponentDescription"),
        Some("3.3 V regulator")
    );
    assert!(!comp.props.0.iter().any(|(_, v)| v == "LDO 3.3V"));
    let at = objs
        .iter()
        .position(|o| o.kind == SchKind::Designator)
        .unwrap();
    let comment = &objs[at + 1];
    assert_eq!(
        (comment.kind, comment.name.as_str(), comment.text.as_str()),
        (SchKind::Parameter, "Comment", "LDO 3.3V")
    );
    assert_eq!(
        (comment.hidden, comment.location),
        (false, Point::mil(-50.0, -150.0))
    );
    let parameters = objs.iter().filter(|o| o.kind == SchKind::Parameter);
    assert_eq!(parameters.count(), 1);
    // the library tab shows the new part, the old one still reads
    let p = app.project.as_mut().unwrap();
    let names: Vec<String> = p
        .load_lib("Sample.SchLib")
        .as_ref()
        .unwrap()
        .iter()
        .map(|c| c.name.clone())
        .collect();
    assert!(names.contains(&"RES".to_string()), "{names:?}");
    let pick = p.lib_pick["Sample.SchLib"];
    assert_eq!(names[pick], "LDO3");
}

#[test]
fn a_part_without_a_comment_stores_the_star() {
    let (mut app, d) = sample_app("nocomment");
    let p = app.project.as_mut().unwrap();
    let mut s = ldo("R0603");
    s.comment = "  ".into();
    s.pins.remove(0);
    let made = p.create_lib_symbol(None, &s).unwrap();
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    let objs = part(&d.join("Sample.SchLib"), "LDO3");
    let c = objs.iter().find(|o| o.kind == SchKind::Parameter).unwrap();
    assert_eq!(
        (c.name.as_str(), c.text.as_str(), c.hidden),
        ("Comment", "*", false)
    );
    assert_eq!(c.location, Point::mil(-50.0, -150.0));
}

#[test]
fn a_project_without_schlib_gets_a_new_library_that_joins_the_project() {
    let (mut app, d) = bare_app("new");
    let p = app.project.as_mut().unwrap();
    let made = p.create_lib_symbol(None, &ldo("SOT23")).unwrap();
    assert_eq!((made.library.as_str(), made.created), ("Bare.SchLib", true));
    assert_eq!(made.footprint, None);
    assert!(
        made.warnings
            .iter()
            .any(|w| w
                == "no project footprint library holds SOT23 – the part has no footprint model"),
        "{:?}",
        made.warnings
    );
    let lib = d.join("Bare.SchLib");
    let objs = part(&lib, "LDO3");
    assert!(model(&objs).is_none());
    assert!(!objs.iter().any(|o| o.kind == SchKind::ImplementationList));
    assert!(p.project.documents.iter().any(|x| x.path == "Bare.SchLib"));
    let prj = std::fs::read_to_string(d.join("Bare.PrjPcb")).unwrap();
    assert!(prj.contains("DocumentPath=Bare.SchLib"), "{prj}");
    // a second part goes into the same library; the footprint is found now
    let mut second = ldo("R0603");
    second.name = "LDO3B".into();
    second.prefix = "IC?".into();
    let made = p.create_lib_symbol(None, &second).unwrap();
    assert_eq!(
        (made.library.as_str(), made.created),
        ("Bare.SchLib", false)
    );
    assert_eq!(made.designator, "IC?");
    let names: Vec<String> = tr_io_refeda::schlib::read_schlib(&lib)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(model(&part(&lib, "LDO3B")).is_some());
}

#[test]
fn an_existing_file_that_is_no_project_document_is_never_overwritten() {
    let (mut app, d) = bare_app("exists");
    let stray = d.join("Bare.SchLib");
    std::fs::write(&stray, b"not a library").unwrap();
    let other = d.join("Other.SchLib");
    std::fs::write(&other, b"also not").unwrap();
    let p = app.project.as_mut().unwrap();
    for lib in [None, Some("Other.SchLib")] {
        match p.create_lib_symbol(lib, &ldo("R0603")) {
            Err(SymbolError::Invalid(t)) => {
                assert!(t.contains("is never overwritten"), "{t}")
            }
            r => panic!("{lib:?}: {r:?}"),
        }
    }
    assert_eq!(std::fs::read(&stray).unwrap(), b"not a library");
    assert_eq!(std::fs::read(&other).unwrap(), b"also not");
    assert_eq!(p.project.documents.len(), 1);
}

#[test]
fn a_bad_spec_or_library_writes_nothing() {
    let (mut app, d) = sample_app("bad");
    let lib = d.join("Sample.SchLib");
    let before = std::fs::read(&lib).unwrap();
    let p = app.project.as_mut().unwrap();
    let invalid = |p: &mut tr_ui::project::OpenProject, lib: Option<&str>, s: SymbolSpec| match p
        .create_lib_symbol(lib, &s)
    {
        Err(SymbolError::Invalid(t)) => t,
        r => panic!("{r:?}"),
    };
    let mut s = ldo("R0603");
    s.pins[3].number = "1".into();
    assert!(invalid(p, None, s).contains("pin number 1 is given twice"));
    let mut s = ldo("R0603");
    s.pins[0].position = Some(150);
    assert!(invalid(p, None, s).contains("100-mil grid"));
    let mut s = ldo("R0603");
    s.pins[1].position = Some(200);
    s.pins[3].position = Some(200);
    assert!(invalid(p, None, s).contains("same side"));
    let mut s = ldo("R0603");
    s.prefix = "U1".into();
    assert!(invalid(p, None, s).contains("prefix"));
    let mut s = ldo("R0603");
    s.pins.clear();
    assert!(invalid(p, None, s).contains("at least one pin"));
    let mut s = ldo("R0603");
    s.name = "res".into();
    assert!(invalid(p, None, s).contains("already has a part res"));
    let mut s = ldo("R0603");
    s.name = "A/B".into();
    assert!(invalid(p, None, s).contains("part name"));
    let mut s = ldo("R0603");
    s.description = "a|b".into();
    assert!(invalid(p, None, s).contains("'|'"));
    let mut s = ldo("R0603");
    s.comment = "a|b".into();
    assert!(invalid(p, None, s).contains("comment \"a|b\" holds a '|'"));
    assert!(invalid(p, Some("Sample.IntLib"), ldo("R0603")).contains("not a schematic library"));
    match p.create_lib_symbol(Some("..\\Elsewhere.SchLib"), &ldo("R0603")) {
        Err(SymbolError::OutsideProject(t)) => {
            assert!(t.contains("outside the project folder"), "{t}")
        }
        r => panic!("{r:?}"),
    }
    assert!(!d.parent().unwrap().join("Elsewhere.SchLib").exists());
    assert_eq!(std::fs::read(&lib).unwrap(), before);
    assert_eq!(pin_type("Open-Collector"), Some(3));
    assert_eq!(pin_type("analog"), None);
}

/// tracetium#68-r1-1: a new library the project file cannot list goes again – the request writes nothing, and the
/// same request succeeds once the project file can be written.
#[test]
fn a_failed_project_update_leaves_no_library_and_the_retry_works() {
    let (mut app, d) = bare_app("unlisted");
    let prj = d.join("Bare.PrjPcb");
    let before = std::fs::read(&prj).unwrap();
    // the project file is replaced through Bare.PrjPcb.tmp: a folder of that name makes the update fail
    let blocker = d.join("Bare.PrjPcb.tmp");
    std::fs::create_dir(&blocker).unwrap();
    let p = app.project.as_mut().unwrap();
    match p.create_lib_symbol(None, &ldo("R0603")) {
        Err(SymbolError::Failed(t)) => assert!(t.starts_with("Not written"), "{t}"),
        r => panic!("{r:?}"),
    }
    assert!(!d.join("Bare.SchLib").exists());
    assert_eq!(p.project.documents.len(), 1);
    assert_eq!(std::fs::read(&prj).unwrap(), before);
    std::fs::remove_dir(&blocker).unwrap();
    let made = p.create_lib_symbol(None, &ldo("R0603")).unwrap();
    assert_eq!((made.library.as_str(), made.created), ("Bare.SchLib", true));
    assert!(model(&part(&d.join("Bare.SchLib"), "LDO3")).is_some());
    assert!(p.project.documents.iter().any(|x| x.path == "Bare.SchLib"));
}
