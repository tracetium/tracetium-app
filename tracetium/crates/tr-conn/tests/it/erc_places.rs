//! Q-041 phase 4 (P-schematic-0110): every ERC finding names its sheet objects (`Violation::places`) so a Messages
//! row can take the user there – the top-level object to select and, for pins and sheet entries, the child the
//! finding is about. Synthetic sample project (CI).
use tr_conn::erc::{check_project, off_grid, Place};
use tr_conn::{compile, Options, SheetIn};
use tr_model::sch::{PinElectrical, SchKind, Sheet};

fn sample() -> (Vec<&'static str>, Vec<Sheet>) {
    let dir = std::env::temp_dir().join(format!(
        "tr-conn-places-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let names = vec!["Top.SchDoc", "Child.SchDoc"];
    let sheets = names
        .iter()
        .map(|n| tr_io_refeda::schdoc::read_schdoc(&dir.join(n)).unwrap())
        .collect();
    (names, sheets)
}

pub(crate) fn matrix(cell: char) -> String {
    let mut t = String::from("[Design]\nAllowPortNetNames=0\n[ERC Connection Matrix]\n");
    for k in 1..=17 {
        t += &format!("L{k}={}\n", cell.to_string().repeat(17));
    }
    t
}

#[test]
fn off_grid_place_is_the_object_itself() {
    let (_, mut sheets) = sample();
    let sh = &mut sheets[1];
    let part = sh.of_kind(SchKind::Component).next().unwrap().id;
    sh.objects[part.0 as usize].location.x += sh.snap_grid / 2;
    let v = off_grid(&[("Child.SchDoc", sh)], 1);
    assert_eq!(v.len(), 1);
    assert_eq!(
        v[0].places,
        vec![Place {
            doc: "Child.SchDoc".into(),
            object: part,
            part: None
        }]
    );
}

#[test]
fn pin_findings_select_the_part_and_point_at_the_pin() {
    let (names, mut sheets) = sample();
    // make pin 2 of R1 a lone input pin: cut its wire away and change its type
    let (part, pin) = {
        let sh = &mut sheets[1];
        let part = sh.of_kind(SchKind::Component).next().unwrap().id;
        let pin = sh
            .children(part)
            .find(|o| o.kind == SchKind::Pin && o.text == "2")
            .unwrap()
            .id;
        let end = sh.objects[pin.0 as usize].pin_end();
        for o in sh.objects.iter_mut() {
            if o.kind == SchKind::Wire && o.points.contains(&end) {
                o.deleted = true;
            }
        }
        sh.objects[pin.0 as usize].electrical = Some(PinElectrical::Input);
        (part, pin)
    };
    let ins: Vec<SheetIn> = names
        .iter()
        .zip(&sheets)
        .map(|(d, s)| SheetIn { doc: d, sheet: s })
        .collect();
    let nl = compile(&ins, &Options::default());
    let sh: Vec<(&str, &Sheet)> = names.iter().zip(&sheets).map(|(d, s)| (*d, s)).collect();
    let v = check_project(&nl, &sh, "[Design]\n");
    let want = vec![Place {
        doc: "Child.SchDoc".into(),
        object: part,
        part: Some(pin),
    }];
    for kind in [
        "Nets containing floating input pins",
        "Unconnected objects in net",
        "Nets with no driving source",
    ] {
        let x = v
            .iter()
            .find(|x| x.kind == kind)
            .unwrap_or_else(|| panic!("{kind} missing: {v:#?}"));
        assert_eq!(x.places, want, "{kind}");
    }
}

#[test]
fn connection_matrix_findings_name_their_pins_ports_and_sheet_entries() {
    let (names, sheets) = sample();
    let ins: Vec<SheetIn> = names
        .iter()
        .zip(&sheets)
        .map(|(d, s)| SheetIn { doc: d, sheet: s })
        .collect();
    let nl = compile(&ins, &Options::default());
    let sh: Vec<(&str, &Sheet)> = names.iter().zip(&sheets).map(|(d, s)| (*d, s)).collect();
    let v = tr_conn::erc::connection_problems(&nl, &sh, &matrix('W'));
    assert!(!v.is_empty());
    for x in &v {
        assert!(!x.places.is_empty(), "no place: {x:?}");
        // one place per name of the finding (the text lists the names; a name is one object in its group here)
        let names_in_text = x.text.split(" (net ").next().unwrap().split(", ").count();
        assert_eq!(x.places.len(), names_in_text, "{x:?}");
        for pl in &x.places {
            let (_, sheet) = sh.iter().find(|(d, _)| *d == pl.doc).expect("known sheet");
            let top = sheet.get(pl.object).expect("object exists");
            assert!(top.owner.is_none(), "the place selects a top-level object");
            match pl.part.map(|c| sheet.get(c).unwrap()) {
                Some(c) => {
                    assert!(matches!(c.kind, SchKind::Pin | SchKind::SheetEntry));
                    assert_eq!(c.owner, Some(pl.object));
                }
                None => assert_eq!(top.kind, SchKind::Port),
            }
        }
    }
}

#[test]
fn two_names_on_a_net_point_at_the_naming_objects() {
    let (names, mut sheets) = sample();
    // two different net labels on the wire between R1 pin 2 and the port of the child sheet
    let (first, second) = {
        let proto = sheets[0].of_kind(SchKind::NetLabel).next().unwrap().clone();
        let sh = &mut sheets[1];
        let mut add = |text: &str, x: f64| {
            let mut o = proto.clone();
            o.id = tr_model::sch::SchId(sh.objects.len() as u32);
            o.text = text.into();
            o.location =
                tr_model::units::Point::new(tr_model::units::mil(x), tr_model::units::mil(2000.0));
            let id = o.id;
            sh.objects.push(o);
            id
        };
        (add("OTHER", 3500.0), add("THIRD", 4500.0))
    };
    let ins: Vec<SheetIn> = names
        .iter()
        .zip(&sheets)
        .map(|(d, s)| SheetIn { doc: d, sheet: s })
        .collect();
    let nl = compile(&ins, &Options::default());
    let sh: Vec<(&str, &Sheet)> = names.iter().zip(&sheets).map(|(d, s)| (*d, s)).collect();
    let v = check_project(&nl, &sh, "[Design]\n");
    let x = v
        .iter()
        .find(|x| x.kind == "Nets with multiple names" && x.text.contains("OTHER"))
        .unwrap_or_else(|| panic!("{v:#?}"));
    let objs: Vec<_> = x
        .places
        .iter()
        .filter(|p| p.doc == "Child.SchDoc")
        .map(|p| p.object)
        .collect();
    assert!(objs.contains(&first) && objs.contains(&second), "{x:?}");
}
