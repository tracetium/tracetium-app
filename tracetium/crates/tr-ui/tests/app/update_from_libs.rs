//! Tools › Update From Libraries… (QUEUE Q-492): the window over the sample project and over a sheet with a turned, a
//! mirrored and a two-part component. Synthetic projects.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

const CHILD: &str = "Child.SchDoc";
const TOP: &str = "Top.SchDoc";

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-libupdate-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    tr_io_refeda::sample::write_sample_project(&d).unwrap()
}

/// The project with `doc` in front.
fn harness(prj: &Path, doc: Option<&str>) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    if let Some(d) = doc {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(6);
    h
}

fn open_window(h: &mut H) {
    click(h, "Tools");
    click(h, "Update From Libraries…");
}

fn click(h: &mut H, label: &str) {
    h.query_all_by_label(label)
        .next()
        .unwrap_or_else(|| panic!("no widget {label:?}"))
        .click();
    h.run_steps(4);
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

fn sheet<'a>(h: &'a H, doc: &str) -> &'a Sheet {
    let p = h.state().project.as_ref().unwrap();
    &p.sheets[doc].as_ref().unwrap().sheet
}

fn depth(h: &H, doc: &str) -> usize {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[doc].as_ref().unwrap().undo_depth()
}

fn part(s: &Sheet, designator: &str) -> SchId {
    let d = |o: &&SchObject| o.kind == SchKind::Designator && o.text == designator;
    s.live().find(d).unwrap().owner.unwrap()
}

fn pins(s: &Sheet, id: SchId) -> Vec<(String, String, Point)> {
    let mut v: Vec<_> = s
        .children(id)
        .filter(|o| o.kind == SchKind::Pin)
        .map(|o| (o.text.clone(), o.name.clone(), o.pin_end()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn at(x: i64, y: i64) -> Point {
    Point::new(x * 25_400_000, y * 25_400_000)
}

const GRAPHICS: &str = "R1 Graphics: 1 object changed";
const PINS: &str = "R1 Pins: 2 pins changed";

/// R1 of the sample was drawn by hand: another box and other pins than RES of Sample.SchLib. The pins of the library
/// lie elsewhere, so both would come off their wires: said, and not ticked.
#[test]
fn the_list_comes_first_and_only_the_ticked_rows_are_taken() {
    let prj = project("list");
    let mut h = harness(&prj, Some(CHILD));
    open_window(&mut h);
    assert!(has(&h, GRAPHICS));
    assert!(has(&h, PINS));
    assert!(has(&h, "R1 Description: (empty) → Resistor"));
    assert!(has(&h, "Pin 1 comes off what it is connected to"));
    assert!(has(&h, "Pin 2 comes off what it is connected to"));
    assert!(has(&h, "2 of 3 ticked"));
    assert_eq!(depth(&h, CHILD), 0, "looking changes nothing");
    let before = sheet(&h, CHILD).clone();
    let r1 = part(&before, "R1");

    click(&mut h, "Update");
    assert_eq!(depth(&h, CHILD), 1);
    assert!(!has(&h, GRAPHICS));
    assert!(has(&h, PINS), "what was not taken stays in the list");
    let s = sheet(&h, CHILD);
    assert_eq!(pins(s, r1), pins(&before, r1));
    let body: Vec<_> = s
        .children(r1)
        .filter(|o| o.kind == SchKind::Rectangle)
        .map(|o| (o.location, o.corner.unwrap()))
        .collect();
    assert_eq!(body, [(at(290, 296), at(310, 304))]);

    click(&mut h, PINS);
    click(&mut h, "Update");
    assert_eq!(depth(&h, CHILD), 2);
    assert!(has(&h, "No differences: 1 part compared."));
    let s = sheet(&h, CHILD);
    let want = [("1", "A", at(280, 300)), ("2", "B", at(320, 300))];
    assert_eq!(
        pins(s, r1),
        want.map(|(d, n, p)| (d.to_string(), n.to_string(), p))
    );
    let c = s.get(r1).unwrap();
    assert_eq!(c.location, at(300, 300));
    assert_eq!(c.props.get("UniqueID"), Some("ABCDEFGH"));
    assert!(s
        .children(r1)
        .any(|o| o.name == "Comment" && o.text == "10k"));

    // saved and opened again: still nothing to take
    let app = h.state_mut();
    app.project.as_mut().unwrap().save(CHILD).unwrap();
    let mut h = harness(&prj, Some(CHILD));
    open_window(&mut h);
    assert!(has(&h, "No differences: 1 part compared."));
    let s = sheet(&h, CHILD);
    assert_eq!(
        s.get(part(s, "R1")).unwrap().props.get("UniqueID"),
        Some("ABCDEFGH")
    );
}

/// Dual.SchLib with a wider part 2 and another value, and a sheet with U1A turned, U1B mirrored and turned, U2A plain.
fn dual_project(tag: &str) -> PathBuf {
    let prj = project(tag);
    let dir = prj.parent().unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let lib = tr_io_refeda::schlib::read_schlib(&dir.join("Dual.SchLib")).unwrap();
    let p = app.project.as_mut().unwrap();
    p.load(TOP).unwrap();
    let ed = p.editor(TOP).unwrap();
    for (name, n, turns, flip, y) in [
        ("U1", 1, 1, false, 300),
        ("U1", 2, 3, true, 200),
        ("U2", 1, 0, false, 100),
    ] {
        let mut clip = lib[0].objects.clone();
        clip[0].current_part = n;
        for o in clip.iter_mut().filter(|o| o.kind == SchKind::Designator) {
            o.text = name.into();
        }
        let id = tr_ui::place::part(ed, "DUAL", &clip, at(700, y))[0];
        ed.rotate_quarters(&[id], at(700, y), turns, "Rotate");
        if flip {
            ed.mirror(&[id], at(700, y), true, "Mirror");
        }
    }
    app.project.as_mut().unwrap().save(TOP).unwrap();
    prj
}

/// The library as an edit of its part 2 leaves it: the body wider, pin 4 further out and named Q.
fn change_dual(prj: &Path) {
    let path = prj.parent().unwrap().join("Dual.SchLib");
    let lib = tr_io_refeda::schlib::read_schlib(&path).unwrap().remove(0);
    let edits: Vec<tr_io_refeda::schlib::LibEdit> = lib
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let mut o = o.clone();
            if o.owner_part == 2 && o.kind == SchKind::Rectangle {
                o.corner = Some(at(20, 6));
            }
            if o.kind == SchKind::Pin && o.text == "4" {
                o.location = at(20, 0);
                o.name = "Q".into();
            }
            let was = o.props.clone();
            tr_io_refeda::schdoc::sync_props(&mut o);
            tr_io_refeda::schlib::LibEdit {
                untouched: o.props == was,
                props: o.props,
                record: Some(i),
            }
        })
        .collect();
    let bytes = std::fs::read(&path).unwrap();
    tr_io_refeda::schlib::write_schlib_component(&bytes, &lib, &edits, &path).unwrap();
}

#[test]
fn turned_mirrored_and_two_part_components_take_the_change_once() {
    let prj = dual_project("dual");
    let mut h = harness(&prj, Some(TOP));
    open_window(&mut h);
    assert!(has(&h, "No differences: 3 parts compared."), "as placed");
    click(&mut h, "Close");
    change_dual(&prj);
    open_window(&mut h);
    // every part of the package holds the graphics of all parts
    for d in ["U1A", "U1B", "U2A"] {
        assert!(has(&h, &format!("{d} Graphics: 1 object changed")), "{d}");
        assert!(has(&h, &format!("{d} Pins: 1 pin changed")), "{d}");
    }
    assert!(!has(&h, "comes off"));
    let before = sheet(&h, TOP).clone();
    click(&mut h, "Update");
    assert!(has(&h, "No differences: 3 parts compared."));
    assert_eq!(depth(&h, TOP), 1, "one undo step for the sheet");
    let s = sheet(&h, TOP);
    for c in before.of_kind(SchKind::Component) {
        let n = s.get(c.id).unwrap();
        assert_eq!(
            (n.location, n.orientation, n.mirrored, n.current_part),
            (c.location, c.orientation, c.mirrored, c.current_part)
        );
        assert_eq!(n.props.get("UniqueID"), c.props.get("UniqueID"));
    }
    // U1B: turned by 270° and mirrored: (20 + 10, 0) → (0, -30)
    let u1b = before
        .of_kind(SchKind::Component)
        .find(|c| c.current_part == 2)
        .unwrap()
        .id;
    let q = pins(s, u1b).into_iter().find(|p| p.0 == "4").unwrap();
    assert_eq!(q, ("4".into(), "Q".into(), at(700, 170)));
    // opened again from the file
    h.state_mut().project.as_mut().unwrap().save(TOP).unwrap();
    let mut h = harness(&prj, Some(TOP));
    open_window(&mut h);
    assert!(has(&h, "No differences: 3 parts compared."));
}

#[test]
fn a_missing_library_or_component_is_said_and_nothing_changes() {
    let prj = project("missing");
    let records = [
        "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|SourceLibraryName=Gone.SchLib|UniqueID=MISSNG01",
        "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
        "|RECORD=1|Location.X=500|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=NOPE|SourceLibraryName=Sample.SchLib|UniqueID=MISSNG02",
        "|RECORD=34|OwnerIndex=3|Location.X=520|Location.Y=305|Text=R2|Name=Designator|Color=8388608",
        "|RECORD=1|Location.X=700|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=OTHER|UniqueID=MISSNG03",
        "|RECORD=34|OwnerIndex=5|Location.X=720|Location.Y=305|Text=R3|Name=Designator|Color=8388608",
    ];
    let dir = prj.parent().unwrap().to_path_buf();
    tr_io_refeda::sample::write_schdoc_records(&dir.join(CHILD), &records).unwrap();
    let mut h = harness(&prj, Some(CHILD));
    open_window(&mut h);
    assert!(has(&h, "3 parts not compared"));
    assert!(has(&h, "R1 (Child.SchDoc): library Gone.SchLib not found"));
    assert!(has(
        &h,
        "R2 (Child.SchDoc): no component NOPE in Sample.SchLib"
    ));
    assert!(has(
        &h,
        "R3 (Child.SchDoc): no component OTHER in the libraries"
    ));
    let update = h.get_by_label("Update");
    assert!(update.accesskit_node().is_disabled());
    assert_eq!(depth(&h, CHILD), 0);

    // the file turns up elsewhere: given in the window
    let other = dir.join("elsewhere");
    std::fs::create_dir_all(&other).unwrap();
    let gone = other.join("Gone.SchLib");
    std::fs::copy(dir.join("Sample.SchLib"), &gone).unwrap();
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Look also in")
        .click();
    h.run_steps(2);
    h.event(egui::Event::Text(gone.display().to_string()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(has(&h, "2 parts not compared"));
    assert!(has(&h, "R1 Pins: 2 pins added"));
}

#[test]
fn an_undo_brings_the_difference_back_into_the_open_window() {
    let prj = project("undo");
    let mut h = harness(&prj, Some(CHILD));
    open_window(&mut h);
    click(&mut h, "Update");
    assert!(!has(&h, GRAPHICS));
    let p = h.state_mut().project.as_mut().unwrap();
    p.editor(CHILD).unwrap().undo();
    h.run_steps(4);
    assert!(has(&h, GRAPHICS));
}

#[test]
fn all_sheets_without_one_in_front_and_the_window_leaves_with_the_project() {
    let prj = project("all");
    let mut h = harness(&prj, None);
    open_window(&mut h);
    assert!(has(&h, GRAPHICS), "the part of a sheet without a tab");
    click(&mut h, "Untick All");
    assert!(has(&h, "0 of 3 ticked"));
    click(&mut h, "Tick All");
    assert!(has(&h, "3 of 3 ticked"));
    let other = project("all2");
    h.state_mut().open_project(&other).unwrap();
    h.run_steps(2);
    assert!(h.state().lib_update.is_none());
}

#[test]
fn the_command_is_grey_without_a_sheet() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run_steps(4);
    click(&mut h, "Tools");
    let item = h.get_by_label("Update From Libraries…");
    assert!(item.accesskit_node().is_disabled());
}
