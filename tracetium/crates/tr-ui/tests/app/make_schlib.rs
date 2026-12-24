//! QUEUE Q-488 – Design › Make Schematic Library: the library holds every component of the project once, a component
//! placed from it looks as on the sheet and has the same pins, an existing file is replaced only by the button that
//! says so, and the sheets stay as they are.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_ui::TracetiumApp;

const SHEET: &str = "Gates.SchDoc";

/// Two parts of a two-part gate (each placed part holds both), a resistor and the same resistor turned.
fn project(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-make-schlib-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut records: Vec<String> = Vec::new();
    for (part, x) in [(1, 300), (2, 600)] {
        let owner = records.len() + 1;
        records.push(format!("|RECORD=1|LibReference=DUAL|ComponentDescription=Two-part gate|PartCount=3|DisplayModeCount=1|OwnerPartId=-1|Location.X={x}|Location.Y=500|CurrentPartId={part}|SourceLibraryName=Gone.SchLib|UniqueID=GATE000{part}|AreaColor=11599871|Color=128"));
        for (p, pins) in [(1, [1, 2]), (2, [3, 4])] {
            let height = 10 * p;
            records.push(format!("|RECORD=14|OwnerIndex={owner}|OwnerPartId={p}|Location.X={}|Location.Y={}|Corner.X={}|Corner.Y={}|Color=128|AreaColor=11599871|IsSolid=T", x - 20, 500 - height, x + 20, 500 + height));
            for (pin, side, conglomerate) in [(pins[0], -20, 58), (pins[1], 20, 56)] {
                records.push(format!("|RECORD=2|OwnerIndex={owner}|OwnerPartId={p}|FormalType=1|Electrical=4|PinConglomerate={conglomerate}|PinLength=20|Location.X={}|Location.Y=500|Name=P{pin}|Designator={pin}", x + side));
            }
        }
        records.push(format!("|RECORD=34|OwnerIndex={owner}|OwnerPartId=-1|Location.X={}|Location.Y=510|Color=8388608|FontID=1|Text=U1|Name=Designator", x - 20));
        records.push(format!("|RECORD=41|IndexInSheet=-1|OwnerIndex={owner}|OwnerPartId=-1|Location.X={}|Location.Y=480|Color=8388608|FontID=1|Text=74X2|Name=Comment", x - 20));
        let list = records.len() + 1;
        records.push(format!("|RECORD=44|OwnerIndex={owner}"));
        records.push(format!("|RECORD=45|OwnerIndex={list}|Description=Package|ModelName=SOT23|ModelType=PCBLIB|DatafileCount=1|ModelDatafileEntity0=P.PcbLib|ModelDatafileKind0=PCBLib|IsCurrent=T"));
    }
    let list: Vec<&str> = records.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&dir.join(SHEET), &list).unwrap();
    let prj = dir.join("Gates.PrjPcb");
    std::fs::write(
        &prj,
        format!("[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath={SHEET}\r\n"),
    )
    .unwrap();
    prj
}

fn window(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

fn sheet(app: &TracetiumApp) -> &Sheet {
    &app.project.as_ref().unwrap().sheets[SHEET]
        .as_ref()
        .unwrap()
        .sheet
}

/// What can be seen of the component `c` and its pins, every number as the sheet holds it.
fn seen(s: &Sheet, c: &SchObject) -> Vec<String> {
    let mut v: Vec<String> = s
        .children(c.id)
        .filter(|o| !matches!(o.kind, SchKind::ImplementationList))
        .map(|o| {
            let text = if o.kind == SchKind::Designator {
                ""
            } else {
                &o.text
            };
            format!(
                "{:?} part {} at {:?} {:?} {} {} {} {text} {} {:?} {} {} {}",
                o.kind,
                o.owner_part,
                o.location,
                o.corner,
                o.color,
                o.area_color,
                o.solid,
                o.name,
                o.electrical,
                o.pin_length,
                o.orientation,
                o.hidden
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn a_part_placed_from_the_new_library_looks_as_on_the_sheet() {
    let prj = project("look");
    let file = prj.with_file_name("Gates.SchLib");
    let sheet_file = std::fs::read(prj.with_file_name(SHEET)).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(SHEET);
    let mut h = window(app);
    click(&mut h, "Design");
    click(&mut h, "Make Schematic Library…");
    click(&mut h, "Make Library");
    let app = h.state_mut();
    assert!(app.make_schlib.is_none());
    let said = format!(
        "Make Schematic Library: 1 component from 2 parts on 1 sheet in {}",
        file.display()
    );
    assert_eq!(
        app.messages
            .iter()
            .filter(|m| m.contains("Make Schematic Library"))
            .collect::<Vec<_>>(),
        [&said]
    );
    // the project lists the library and shows it; the sheet is untouched
    assert_eq!(app.active_doc.as_deref(), Some("Gates.SchLib"));
    let listed = String::from_utf8(std::fs::read(&prj).unwrap()).unwrap();
    assert!(listed.contains("DocumentPath=Gates.SchLib"));
    assert!(!app.project.as_ref().unwrap().is_dirty(SHEET));
    assert_eq!(
        std::fs::read(prj.with_file_name(SHEET)).unwrap(),
        sheet_file
    );

    // the component is whole: both parts with their pins, and its footprint under its own list
    let lib = tr_io_refeda::schlib::read_schlib(&file).unwrap();
    let [gate] = lib.as_slice() else {
        panic!("{} components", lib.len())
    };
    assert_eq!(
        (gate.name.as_str(), gate.description.as_str()),
        ("DUAL", "Two-part gate")
    );
    assert_eq!(
        (gate.objects[0].part_count, gate.objects[0].current_part),
        (3, 1)
    );
    let model = gate
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Implementation)
        .unwrap();
    let list = &gate.objects[model.owner.unwrap().0 as usize];
    assert_eq!(list.kind, SchKind::ImplementationList);
    // neither has a place, on the sheet or in the library
    assert_eq!((model.location, list.location), Default::default());

    // placed where the first part stands, it is drawn as that one
    let clip = tr_ui::libclip::library_clip(gate);
    let ed = app.project.as_mut().unwrap().editor(SHEET).unwrap();
    let first = ed.sheet.of_kind(SchKind::Component).next().unwrap().clone();
    let id = tr_ui::place::part(ed, "DUAL", &clip, first.location)[0];
    let s = sheet(app);
    let placed = s.get(id).unwrap();
    assert_eq!(
        (placed.current_part, placed.orientation, placed.mirrored),
        (1, 0, false)
    );
    assert_eq!(seen(s, placed).len(), 8);
    assert_eq!(seen(s, placed), seen(s, &first));
}

#[test]
fn an_existing_library_is_replaced_only_after_the_question() {
    let prj = project("replace");
    let file = prj.with_file_name("Gates.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&file).unwrap();
    let before = std::fs::read(&file).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    assert!(app
        .make_schlib("Gates.SchLib", false)
        .unwrap_err()
        .contains("already exists"));
    app.open_make_schlib();
    let mut h = window(app);
    h.get_by_label("This library already exists. Replace it with the components of the sheets?");
    click(&mut h, "Cancel");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    h.state_mut().open_make_schlib();
    h.run();
    click(&mut h, "Replace");
    let names: Vec<String> = tr_io_refeda::schlib::read_schlib(&file)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["DUAL"]);
    // made once more: the project lists the library once and reads the new file
    h.state_mut().make_schlib("Gates", true).unwrap();
    let p = h.state().project.as_ref().unwrap();
    let listed = p
        .project
        .documents
        .iter()
        .filter(|d| d.path == "Gates.SchLib")
        .count();
    assert_eq!(listed, 1);
}

#[test]
fn the_command_says_why_it_is_not_possible() {
    let mut app = TracetiumApp::new();
    app.open_make_schlib();
    assert!(app.make_schlib.is_none());
    let said = "Make Schematic Library: Open a project with a schematic document first";
    assert_eq!(app.messages.last().map(String::as_str), Some(said));
}
