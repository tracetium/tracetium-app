//! Tools › Parameter Manager… (QUEUE Q-410): the table of every part's parameters – cells, columns, one undo step per
//! sheet, locked and missing parameters, sheets without a tab, saving. Synthetic projects.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

const TOP: &str = "Top.SchDoc";
const CHILD: &str = "Child.SchDoc";

/// Child.SchDoc: R1 (Comment, Tolerance 1%, a locked Maker), R2 (Comment, no Tolerance), R10 (no Comment, but a
/// TOLERANCE 5%).
const CHILD_RECORDS: [&str; 13] = [
    "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=CHILDR01",
    "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|Color=8388608",
    "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=280|Text=1%|Name=Tolerance|Color=8388608",
    "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=270|Text=ACME|Name=Maker|Color=8388608|ReadOnlyState=3",
    "|RECORD=1|Location.X=500|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=CHILDR02",
    "|RECORD=34|OwnerIndex=6|Location.X=520|Location.Y=305|Text=R2|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=6|Location.X=520|Location.Y=290|Text=22k|Name=Comment|Color=8388608",
    "|RECORD=41|OwnerIndex=6|Location.X=520|Location.Y=280|Text=Other|Name=Maker|Color=8388608",
    "|RECORD=1|Location.X=700|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=CHILDR10",
    "|RECORD=34|OwnerIndex=10|Location.X=720|Location.Y=305|Text=R10|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=10|Location.X=720|Location.Y=280|Text=5%|Name=TOLERANCE|Color=8388608",
    "|RECORD=41|Location.X=0|Location.Y=0|Text=sheet|Name=Title|IsHidden=T|Color=8388608",
];

/// Top.SchDoc: Child.SchDoc placed twice (two channels) and C1 (Comment, Tolerance 10%).
const TOP_RECORDS: [&str; 10] = [
    "|RECORD=15|Location.X=100|Location.Y=500|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=CHANNELA",
    "|RECORD=32|OwnerIndex=1|Location.X=100|Location.Y=510|Text=A",
    "|RECORD=33|OwnerIndex=1|Location.X=100|Location.Y=390|Text=Child.SchDoc",
    "|RECORD=15|Location.X=400|Location.Y=500|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=CHANNELB",
    "|RECORD=32|OwnerIndex=4|Location.X=400|Location.Y=510|Text=B",
    "|RECORD=33|OwnerIndex=4|Location.X=400|Location.Y=390|Text=Child.SchDoc",
    "|RECORD=1|Location.X=700|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=CAP|UniqueID=TOPCAP01",
    "|RECORD=34|OwnerIndex=7|Location.X=720|Location.Y=305|Text=C1|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=7|Location.X=720|Location.Y=290|Text=100n|Name=Comment|Color=8388608",
    "|RECORD=41|OwnerIndex=7|Location.X=720|Location.Y=280|Text=10%|Name=Tolerance|Color=8388608",
];

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-parammgr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    tr_io_refeda::sample::write_schdoc_records(&d.join(TOP), &TOP_RECORDS).unwrap();
    tr_io_refeda::sample::write_schdoc_records(&d.join(CHILD), &CHILD_RECORDS).unwrap();
    prj
}

/// The project with no document open and the window opened from the Tools menu.
fn harness(prj: &Path) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    click(&mut h, "Tools");
    click(&mut h, "Parameter Manager…");
    h
}

fn click(h: &mut H, label: &str) {
    h.query_all_by_label(label)
        .next()
        .unwrap_or_else(|| panic!("no widget {label:?}"))
        .click();
    h.run_steps(4);
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

fn key(h: &mut H, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(4);
}

/// Type into the field that has the keyboard (its text is selected).
fn typed(h: &mut H, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
}

fn enter(h: &mut H) {
    key(h, egui::Modifiers::NONE, egui::Key::Enter);
}

fn column_command(h: &mut H, column: &str, command: &str) {
    click(h, &format!("Column menu {column}"));
    click(h, command);
}

fn sheet<'a>(h: &'a H, doc: &str) -> &'a Sheet {
    let p = h.state().project.as_ref().unwrap();
    &p.sheets[doc].as_ref().unwrap().sheet
}

fn depth(h: &H, doc: &str) -> usize {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[doc].as_ref().unwrap().undo_depth()
}

/// Name = value of every parameter of the part `designator`, in file order.
fn params(sheet: &Sheet, designator: &str) -> Vec<String> {
    let owner = |o: &SchObject| o.kind == SchKind::Designator && o.text == designator;
    let part = sheet.live().find(|o| owner(o)).unwrap().owner.unwrap();
    sheet
        .children(part)
        .filter(|c| c.kind == SchKind::Parameter)
        .map(|c| format!("{}={}", c.name, c.text))
        .collect()
}

fn read(prj: &Path, doc: &str) -> Sheet {
    tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join(doc)).unwrap()
}

fn bytes(prj: &Path) -> Vec<Vec<u8>> {
    [TOP, CHILD]
        .iter()
        .map(|d| std::fs::read(prj.parent().unwrap().join(d)).unwrap())
        .collect()
}

fn undo(h: &mut H, doc: &str) {
    let p = h.state_mut().project.as_mut().unwrap();
    assert!(p.editor(doc).unwrap().undo());
    h.run_steps(3);
}

/// Every part of both sheets is listed (the twice placed sheet once), a name differing in capitals is one column, a
/// parameter a part lacks is an empty cell; looking and closing changes no object, no undo history and no file.
#[test]
fn opening_and_closing_lists_every_part_and_changes_nothing() {
    let prj = project("look");
    let before = bytes(&prj);
    let mut h = harness(&prj);
    for cell in [
        "C1 Tolerance: 10%",
        "R1 Tolerance: 1%",
        "R2 Tolerance: (none)",
        "R10 Tolerance: 5%",
        "R1 Comment: 10k",
        "R10 Comment: (none)",
        "C1 Maker: (none)",
        "4 parts",
    ] {
        assert_eq!(h.query_all_by_label(cell).count(), 1, "{cell}");
    }
    assert!(!has(&h, "Column Title"), "a parameter of the sheet itself");
    // into an empty cell and out of it again
    click(&mut h, "R2 Tolerance: (none)");
    enter(&mut h);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!enabled(&h, "Apply"));
    click(&mut h, "OK");
    assert!(!has(&h, "Column Tolerance"), "closed");
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (0, 0));
    assert!(h.state_mut().save_all().is_empty(), "nothing to save");
    assert_eq!(bytes(&prj), before);
}

/// Typed values wait for Apply, then each changed sheet has ONE undo step, also without a tab; the saved files hold
/// the values, a value typed into an empty cell became a hidden parameter, the untouched parts stay as they were.
#[test]
fn typed_cells_are_one_undo_step_per_sheet_and_are_read_back() {
    let prj = project("cells");
    let mut h = harness(&prj);
    click(&mut h, "R1 Tolerance: 1%");
    typed(&mut h, "0.5%");
    enter(&mut h); // goes on to R2, which has no Tolerance
    typed(&mut h, "2%");
    enter(&mut h);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape); // leaves R10, not the window
    click(&mut h, "C1 Comment: 100n");
    typed(&mut h, "220n");
    enter(&mut h);
    assert!(has(&h, "Waiting for OK or Apply: 3 values"));
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (0, 0), "not yet");
    click(&mut h, "Apply");
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (1, 1));
    let last = h.state().messages.last().unwrap().clone();
    assert_eq!(
        last,
        "Parameter Manager: 3 parameters changed on 2 sheets (Top.SchDoc, Child.SchDoc)"
    );
    click(&mut h, "OK");
    assert_eq!(h.state_mut().save_all().len(), 2);
    let (top, child) = (read(&prj, TOP), read(&prj, CHILD));
    assert_eq!(params(&top, "C1"), ["Comment=220n", "Tolerance=10%"]);
    assert_eq!(
        params(&child, "R1"),
        ["Comment=10k", "Tolerance=0.5%", "Maker=ACME"]
    );
    assert_eq!(
        params(&child, "R2"),
        ["Comment=22k", "Maker=Other", "Tolerance=2%"]
    );
    assert_eq!(params(&child, "R10"), ["TOLERANCE=5%"]);
    let new = child.live().find(|o| o.text == "2%").unwrap();
    assert!(new.hidden && !new.locked);
    let part = child.get(new.owner.unwrap()).unwrap();
    assert_eq!(new.location, part.location);
}

/// Rename Column renames the parameter on every sheet; the locked one keeps its name and is counted. One undo step
/// per sheet takes it back.
#[test]
fn renaming_a_column_reaches_every_sheet_but_no_locked_parameter() {
    let prj = project("rename");
    let mut h = harness(&prj);
    column_command(&mut h, "Tolerance", "Rename Column…");
    typed(&mut h, "Maker"); // the old name is selected
    assert!(has(&h, "there is a column Maker already"));
    assert!(!enabled(&h, "Rename"));
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::A);
    typed(&mut h, "Accuracy");
    enter(&mut h);
    column_command(&mut h, "Maker", "Rename Column…");
    typed(&mut h, "Manufacturer");
    click(&mut h, "Rename");
    assert!(has(&h, "Waiting for OK or Apply: 2 renamed columns"));
    click(&mut h, "Apply");
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (1, 1));
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .ends_with("; 1 locked parameter left as they are"));
    // the locked one is a column of its own now
    assert!(has(&h, "R1 Maker: ACME") && has(&h, "R2 Manufacturer: Other"));
    h.state_mut().save_all();
    let child = read(&prj, CHILD);
    assert_eq!(
        params(&child, "R1"),
        ["Comment=10k", "Accuracy=1%", "Maker=ACME"]
    );
    assert_eq!(params(&child, "R10"), ["Accuracy=5%"]);
    assert_eq!(params(&read(&prj, TOP), "C1")[1], "Accuracy=10%");
    undo(&mut h, CHILD);
    assert_eq!(params(sheet(&h, CHILD), "R10"), ["TOLERANCE=5%"]);
    assert!(
        has(&h, "R10 Tolerance: 5%"),
        "the open table follows the undo"
    );
}

/// Remove Column waits like every change (Restore Column takes it back) and leaves the locked parameter.
#[test]
fn removing_a_column_can_be_restored_and_keeps_the_locked_parameter() {
    let prj = project("remove");
    let mut h = harness(&prj);
    column_command(&mut h, "Tolerance", "Remove Column");
    assert!(!enabled(&h, "R1 Tolerance: 1%"));
    column_command(&mut h, "Tolerance", "Restore Column");
    assert!(!enabled(&h, "Apply"));
    column_command(&mut h, "Tolerance", "Remove Column");
    column_command(&mut h, "Maker", "Remove Column");
    click(&mut h, "OK");
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (1, 1));
    h.state_mut().save_all();
    let child = read(&prj, CHILD);
    assert_eq!(params(&child, "R1"), ["Comment=10k", "Maker=ACME"]);
    assert_eq!(params(&child, "R2"), ["Comment=22k"]);
    assert!(params(&child, "R10").is_empty());
    assert_eq!(params(&read(&prj, TOP), "C1"), ["Comment=100n"]);
    let title = child.live().find(|o| o.name == "Title").unwrap();
    assert_eq!(title.text, "sheet", "the sheet's own parameter stays");
}

/// Add Column… with a value gives the parameter to every part; without one only the cells that are filled get it.
#[test]
fn adding_a_column_with_and_without_a_value() {
    let prj = project("add");
    let mut h = harness(&prj);
    click(&mut h, "Add Column…");
    assert!(!enabled(&h, "OK"), "the open form comes first");
    typed(&mut h, "comment");
    assert!(!enabled(&h, "Add"));
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::A);
    typed(&mut h, "RoHS");
    key(&mut h, egui::Modifiers::NONE, egui::Key::Tab);
    typed(&mut h, "Yes");
    enter(&mut h);
    assert!(has(&h, "R10 RoHS: Yes"));
    click(&mut h, "Add Column…");
    typed(&mut h, "MPN");
    enter(&mut h); // the first cell of the new column is open
    typed(&mut h, "GRM155");
    enter(&mut h);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(has(&h, "C1 MPN: GRM155") && has(&h, "R1 MPN: (none)"));
    click(&mut h, "OK");
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (1, 1));
    h.state_mut().save_all();
    assert_eq!(
        params(&read(&prj, TOP), "C1")[2..],
        ["RoHS=Yes", "MPN=GRM155"]
    );
    assert_eq!(
        params(&read(&prj, CHILD), "R10"),
        ["TOLERANCE=5%", "RoHS=Yes"]
    );
}

/// A locked value and a missing Comment do not open for typing; Tab steps over them.
#[test]
fn read_only_cells_do_not_open() {
    let mut h = harness(&project("locked"));
    assert!(!enabled(&h, "R1 Maker: ACME"));
    assert!(!enabled(&h, "R10 Comment: (none)"));
    assert!(enabled(&h, "R2 Maker: Other"));
    click(&mut h, "R1 Comment: 10k");
    key(&mut h, egui::Modifiers::NONE, egui::Key::Tab); // over Maker to Tolerance
    typed(&mut h, "3%");
    key(&mut h, egui::Modifiers::NONE, egui::Key::ArrowUp); // C1
    typed(&mut h, "20%");
    key(&mut h, egui::Modifiers::SHIFT, egui::Key::Tab);
    assert!(has(&h, "R1 Tolerance: 3%") && has(&h, "C1 Tolerance: 20%"));
    assert!(has(&h, "R1 Maker: ACME"));
}

/// Esc with changes waiting asks first; Keep Editing keeps them, Discard Changes drops them.
#[test]
fn closing_with_waiting_changes_asks_first() {
    let mut h = harness(&project("discard"));
    click(&mut h, "R1 Tolerance: 1%");
    typed(&mut h, "3%");
    enter(&mut h);
    let esc = |h: &mut H| key(h, egui::Modifiers::NONE, egui::Key::Escape);
    esc(&mut h); // the open cell
    esc(&mut h);
    click(&mut h, "Keep Editing");
    assert!(has(&h, "R1 Tolerance: 3%"));
    esc(&mut h);
    click(&mut h, "Discard Changes");
    assert!(!has(&h, "Column Tolerance"));
    assert_eq!(depth(&h, CHILD), 0);
}

/// An edit elsewhere while the window is open: the table shows it, the waiting changes stay, the ones of a deleted
/// part go.
#[test]
fn waiting_changes_survive_an_edit_of_the_sheet() {
    let mut h = harness(&project("meanwhile"));
    for (cell, v) in [("R1 Tolerance: 1%", "3%"), ("R10 Tolerance: 5%", "4%")] {
        click(&mut h, cell);
        typed(&mut h, v);
        enter(&mut h);
    }
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let part = |ed: &tr_edit::SheetEditor, d: &str| {
        let o = ed.sheet.of_kind(SchKind::Designator);
        o.filter(|o| o.text == d).last().unwrap().owner.unwrap()
    };
    let (r2, r10) = (part(ed, "R2"), part(ed, "R10"));
    tr_ui::place::add_parameter(ed, r2, "Power", "1W", false).unwrap();
    ed.delete(&[r10], "Delete");
    h.run_steps(3);
    assert!(has(&h, "R2 Power: 1W") && has(&h, "R1 Tolerance: 3%"));
    assert!(has(&h, "3 parts") && has(&h, "Waiting for OK or Apply: 1 value"));
    click(&mut h, "Apply");
    assert_eq!(depth(&h, CHILD), 3);
    assert_eq!(params(sheet(&h, CHILD), "R1")[1], "Tolerance=3%");
}

/// The filter and a click on a head change what is shown, never what a column command reaches.
#[test]
fn filter_and_sort_only_change_the_view() {
    let mut h = harness(&project("filter"));
    let top_of = |h: &H, l: &str| h.get_by_label(l).rect().top();
    assert!(top_of(&h, "R2") < top_of(&h, "R10"), "natural order");
    click(&mut h, "Column Designator");
    assert!(top_of(&h, "R2") > top_of(&h, "R10"));
    h.get_by_label("Filter").click();
    h.run_steps(2);
    typed(&mut h, "cap");
    assert!(has(&h, "1 of 4 parts") && !has(&h, "R1 Tolerance: 1%"));
    column_command(&mut h, "Tolerance", "Remove Column");
    click(&mut h, "OK");
    assert!(params(sheet(&h, CHILD), "R10").is_empty());
}

/// A KiCad project: a changed value is written and read back; what its sheets cannot save is not offered.
#[test]
fn a_kicad_project_gets_values_edited_but_no_columns() {
    let d = dir("kicad");
    std::fs::create_dir_all(&d).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::copy(src.join(f), d.join(f)).unwrap();
    }
    let prj = d.join("demo.kicad_pro");
    std::fs::write(&prj, "{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n").unwrap();
    let mut h = harness(&prj);
    // the footprint is one of the fields here: one column, no second one for PCB models
    assert_eq!(h.query_all_by_label("Column Footprint").count(), 1);
    assert!(!enabled(&h, "Add Column…"));
    click(&mut h, "Column menu Datasheet");
    assert!(!enabled(&h, "Rename Column…") && !enabled(&h, "Remove Column"));
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    click(&mut h, "R4 Comment: 4k7"); // Esc closed the menu, not the window
    typed(&mut h, "5k6");
    enter(&mut h);
    click(&mut h, "OK");
    let saved = h.state_mut().save_all();
    assert_eq!(saved, ["load.kicad_sch"], "{:?}", h.state().messages);
    let mut p = tr_ui::project::OpenProject::open(&prj).unwrap();
    let s = p.load("load.kicad_sch").unwrap();
    assert!(params(s, "R4").contains(&"Comment=5k6".to_string()));
}

/// Records of a sheet with four parts: U1 with a current and another PCB model, U2 with one, U3 with an empty list of
/// models and U4 with none. U4 has a parameter named Footprint.
const FOOTPRINT_RECORDS: [&str; 15] = [
    "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=A|UniqueID=FOOTPR01",
    "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=U1|Name=Designator|Color=8388608",
    "|RECORD=44|OwnerIndex=1",
    "|RECORD=45|OwnerIndex=3|ModelName=OTHER|ModelType=PCBLIB|UniqueID=MODELS01",
    "|RECORD=45|OwnerIndex=3|ModelName=R0603|ModelType=PCBLIB|IsCurrent=T|UniqueID=MODELS02",
    "|RECORD=1|Location.X=500|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=B|UniqueID=FOOTPR02",
    "|RECORD=34|OwnerIndex=6|Location.X=520|Location.Y=305|Text=U2|Name=Designator|Color=8388608",
    "|RECORD=44|OwnerIndex=6",
    "|RECORD=45|OwnerIndex=8|ModelName=R0805|ModelType=PCBLIB|IsCurrent=T|UniqueID=MODELS03",
    "|RECORD=1|Location.X=700|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=C|UniqueID=FOOTPR03",
    "|RECORD=34|OwnerIndex=10|Location.X=720|Location.Y=305|Text=U3|Name=Designator|Color=8388608",
    "|RECORD=44|OwnerIndex=10",
    "|RECORD=1|Location.X=900|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=D|UniqueID=FOOTPR04",
    "|RECORD=34|OwnerIndex=13|Location.X=920|Location.Y=305|Text=U4|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=13|Location.X=920|Location.Y=280|Text=SOT23|Name=Footprint|Color=8388608",
];

/// Designator → (current footprint, number of PCB models) of every part.
fn footprints(s: &Sheet) -> Vec<(String, Option<String>, usize)> {
    s.of_kind(SchKind::Component)
        .map(|c| {
            let des = s.children(c.id).find(|o| o.kind == SchKind::Designator);
            let lists = s
                .children(c.id)
                .filter(|o| o.kind == SchKind::ImplementationList);
            let models = lists.flat_map(|l| s.children(l.id)).count();
            let fp = tr_ui::place::current_footprint(s, c.id).map(|f| f.1);
            (des.unwrap().text.clone(), fp, models)
        })
        .collect()
}

fn list(v: &[(&str, &str, usize)]) -> Vec<(String, Option<String>, usize)> {
    v.iter()
        .map(|(d, f, n)| {
            let f = (!f.is_empty()).then(|| f.to_string());
            (d.to_string(), f, *n)
        })
        .collect()
}

/// The Footprint column: the current PCB model of each part, a new one for a part without, one undo step per sheet,
/// saved and read back. The other model and a parameter of the same name stay as they are.
#[test]
fn the_footprint_column_edits_the_pcb_models() {
    let prj = project("footprint");
    let d = prj.parent().unwrap();
    tr_io_refeda::sample::write_schdoc_records(&d.join(CHILD), &FOOTPRINT_RECORDS).unwrap();
    let before = list(&[
        ("U1", "R0603", 2),
        ("U2", "R0805", 1),
        ("U3", "", 0),
        ("U4", "", 0),
    ]);
    assert_eq!(footprints(&read(&prj, CHILD)), before);
    let mut h = harness(&prj);
    for cell in [
        "U1 Footprint: R0603",
        "U2 Footprint: R0805",
        "U3 Footprint: (none)",
        "U4 Footprint: (none)",
        "U4 Footprint (parameter): SOT23",
        "C1 Footprint: (none)",
    ] {
        assert_eq!(h.query_all_by_label(cell).count(), 1, "{cell}");
    }
    // the column is neither renamed nor removed, and no parameter takes its name
    assert!(!has(&h, "Column menu Footprint"));
    let m = h.state_mut().param_manager.as_mut().unwrap();
    assert!(m.add_column("footprint", "").is_err());
    // an empty name is refused, spaces around a name are not kept
    click(&mut h, "U1 Footprint: R0603");
    typed(&mut h, " ");
    enter(&mut h);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(has(&h, "U1 Footprint: R0603"));
    for (cell, name) in [
        ("U1 Footprint: R0603", " LED "),
        ("U2 Footprint: R0805", "LED"),
        ("U3 Footprint: (none)", "LED"),
        ("U4 Footprint: (none)", "LED"),
        ("C1 Footprint: (none)", "C0603"),
    ] {
        click(&mut h, cell);
        typed(&mut h, name); // the next click takes it over
    }
    click(&mut h, "OK");
    let line = "Parameter Manager: 5 footprints changed on 2 sheets";
    assert!(
        h.state().messages.iter().any(|m| m.starts_with(line)),
        "{:?}",
        h.state().messages
    );
    let after = list(&[
        ("U1", "LED", 2),
        ("U2", "LED", 1),
        ("U3", "LED", 1),
        ("U4", "LED", 1),
    ]);
    assert_eq!(footprints(sheet(&h, CHILD)), after);
    assert_eq!((depth(&h, TOP), depth(&h, CHILD)), (1, 1));
    undo(&mut h, CHILD);
    assert_eq!(footprints(sheet(&h, CHILD)), before);
    let p = h.state_mut().project.as_mut().unwrap();
    assert!(p.editor(CHILD).unwrap().redo());
    h.state_mut().save_all();
    let saved = read(&prj, CHILD);
    assert_eq!(footprints(&saved), after);
    assert_eq!(params(&saved, "U4"), ["Footprint=SOT23"]);
    assert_eq!(footprints(&read(&prj, TOP)), list(&[("C1", "C0603", 1)]));
}

/// Several selected parts share the field Footprint in Properties: "*" while it differs, one undo step for all,
/// also with a wire in the selection; a part without a PCB model gets one.
#[test]
fn several_selected_parts_get_one_footprint_in_properties() {
    let prj = project("many");
    let d = prj.parent().unwrap();
    let mut records = FOOTPRINT_RECORDS.to_vec();
    records.push("|RECORD=27|LocationCount=2|X1=300|Y1=450|X2=500|Y2=450|Color=8388608");
    tr_io_refeda::sample::write_schdoc_records(&d.join(CHILD), &records).unwrap();
    let mut h = harness(&prj);
    click(&mut h, "Cancel");
    h.state_mut().open_document(CHILD);
    h.run();
    let s = sheet(&h, CHILD);
    let ids = |k| s.of_kind(k).map(|o| o.id).collect::<Vec<_>>();
    let (parts, wires) = (ids(SchKind::Component), ids(SchKind::Wire));
    let select = |h: &mut H, ids: &[tr_model::sch::SchId]| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.insert(CHILD.into(), ids.to_vec());
        h.run_steps(4);
    };
    select(&mut h, &wires);
    assert!(!has(&h, "Footprint"), "no part is selected");
    select(&mut h, &parts);
    assert!(has(&h, "4 objects selected") && has(&h, "Footprint"));
    let field = |h: &mut H, value: &str, text: &str| {
        let f = h
            .get_all_by_role(egui::accesskit::Role::TextInput)
            .find(|n| n.value().as_deref() == Some(value))
            .unwrap_or_else(|| panic!("no field {value:?}"));
        f.click();
        h.run_steps(4);
        key(h, egui::Modifiers::COMMAND, egui::Key::A);
        typed(h, text);
        enter(h);
    };
    field(&mut h, "*", "LED");
    let all = list(&[
        ("U1", "LED", 2),
        ("U2", "LED", 1),
        ("U3", "LED", 1),
        ("U4", "LED", 1),
    ]);
    assert_eq!(footprints(sheet(&h, CHILD)), all);
    assert_eq!(depth(&h, CHILD), 1);
    // a name the file cannot hold changes nothing
    field(&mut h, "LED", "a|b");
    assert_eq!(footprints(sheet(&h, CHILD)), all);
    assert_eq!(depth(&h, CHILD), 1);
    // two parts and a wire: the third and the fourth part keep theirs
    select(&mut h, &[parts[0], parts[1], wires[0]]);
    assert!(has(&h, "Footprint of 2 parts"));
    field(&mut h, "LED", "R1206");
    let two = list(&[
        ("U1", "R1206", 2),
        ("U2", "R1206", 1),
        ("U3", "LED", 1),
        ("U4", "LED", 1),
    ]);
    assert_eq!(footprints(sheet(&h, CHILD)), two);
    h.state_mut().save_all();
    assert_eq!(footprints(&read(&prj, CHILD)), two);
}

/// A "|" would end the value in the file: the cell keeps its value, the window says why and stays open.
#[test]
fn a_value_with_a_bar_is_refused() {
    let prj = project("bar");
    let mut h = harness(&prj);
    let why = "Tolerance \"1|2\" refused – \"|\" cannot be stored (it separates the fields of the file record)";
    click(&mut h, "R1 Tolerance: 1%");
    typed(&mut h, "1|2");
    click(&mut h, "OK");
    assert!(has(&h, why) && has(&h, "R1 Tolerance: 1%"));
    // the next value ends the refusal, adding a column checks its value too
    click(&mut h, "R1 Tolerance: 1%");
    typed(&mut h, "2%");
    enter(&mut h);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!has(&h, why) && has(&h, "Waiting for OK or Apply: 1 value"));
    let m = h.state_mut().param_manager.as_mut().unwrap();
    assert!(m.add_column("Maker2", "a|b").is_err());
    click(&mut h, "OK");
    assert!(params(sheet(&h, CHILD), "R1").contains(&"Tolerance=2%".to_string()));
}

/// 500 parts with 12 parameters each: only the cells in view are widgets. The times are printed, not asserted (a
/// loaded machine would fail them).
#[test]
fn five_hundred_parts_lay_out_only_what_is_in_view() {
    let d = dir("many");
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let mut records = Vec::new();
    for k in 0..500 {
        let owner = records.len() + 1;
        let (x, y) = (100 + 10 * (k % 50), 100 + 10 * (k / 50));
        records.push(format!("|RECORD=1|Location.X={x}|Location.Y={y}|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=PART{k:04}"));
        records.push(format!("|RECORD=34|OwnerIndex={owner}|Location.X={x}|Location.Y={y}|Text=R{}|Name=Designator|IsHidden=T", k + 1));
        for n in 0..12 {
            records.push(format!("|RECORD=41|OwnerIndex={owner}|Location.X={x}|Location.Y={y}|Text=v{k}-{n}|Name=Field{n:02}|IsHidden=T"));
        }
    }
    let records: Vec<&str> = records.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&d.join(CHILD), &records).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let frame = |h: &mut H| {
        let t = std::time::Instant::now();
        h.run_steps(20);
        t.elapsed().as_secs_f64() * 50.0
    };
    let closed = frame(&mut h);
    let t = std::time::Instant::now();
    h.state_mut().open_param_manager();
    let open = t.elapsed().as_secs_f64() * 1e3;
    h.run_steps(3);
    assert!(has(&h, "500 parts"));
    let shown = frame(&mut h);
    let cells = h.query_all_by_label_contains(" Field").count();
    assert!(cells > 50 && cells < 400, "{cells} cells of 6000");
    click(&mut h, "Add Column…");
    typed(&mut h, "Stock");
    key(&mut h, egui::Modifiers::NONE, egui::Key::Tab);
    typed(&mut h, "0");
    enter(&mut h);
    let t = std::time::Instant::now();
    let done = h.state_mut().apply_param_manager();
    let apply = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!((done.parameters, done.sheets.len()), (500, 1));
    println!(
        "500 parts: open {open:.1} ms, frame {shown:.2} ms (window closed {closed:.2} ms), new column on all {apply:.1} ms"
    );
}

/// Row and column of R1's Tolerance, with 77 % typed there.
fn type_tolerance(h: &mut H) -> (usize, usize) {
    let m = h.state_mut().param_manager.as_mut().unwrap();
    let row = m.rows().iter().position(|r| r.designator == "R1").unwrap();
    let col = m.column("Tolerance").unwrap();
    assert!(m.set_value(row, col, "77%"));
    (row, col)
}

/// Another project with a sheet of the same name is opened (and the same one again) while a change waits: the window
/// closes, the change is told and reaches neither project.
#[test]
fn a_waiting_change_never_reaches_another_project() {
    let (a, b) = (project("switch-a"), project("switch-b"));
    for next in [&b, &a] {
        let mut h = harness(&a);
        type_tolerance(&mut h);
        h.state_mut().open_project(next).unwrap();
        h.run_steps(4);
        assert!(h.state().param_manager.is_none());
        let told = |m: &String| m.ends_with("not applied: 1 value");
        assert!(h.state().messages.iter().any(told));
        h.state_mut().apply_param_manager();
        click(&mut h, "Tools");
        click(&mut h, "Parameter Manager…");
        let m = h.state().param_manager.as_ref().unwrap();
        assert!(!m.pending());
        let row = m.rows().iter().position(|r| r.designator == "R1").unwrap();
        let tolerance = m.column("Tolerance").unwrap();
        assert_eq!(m.cell(row, tolerance).text, Some("1%"));
    }
    // closed without a change: nothing to tell
    let mut h = harness(&a);
    h.state_mut().close_project_now();
    assert!(h.state().param_manager.is_none());
    assert!(!h.state().messages.iter().any(|m| m.contains("not applied")));
}

/// A parameter locked in Properties while its new value waits: the value is dropped and the window says so.
#[test]
fn a_value_waiting_for_a_parameter_locked_meanwhile_is_counted_as_lost() {
    let mut h = harness(&project("locked-meanwhile"));
    let (row, col) = type_tolerance(&mut h);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let id = ed.sheet.live().find(|o| o.name == "Tolerance").unwrap().id;
    tr_ui::place::set_parameter_locked(ed, id, true).unwrap();
    h.run_steps(4);
    let m = h.state().param_manager.as_ref().unwrap();
    assert!(!m.pending());
    assert_eq!(m.cell(row, col).text, Some("1%"));
    let said = "The sheets were edited meanwhile: 1 change no longer possible";
    assert!(h.query_by_label_contains(said).is_some());
}

/// A Comment with a read-only value has a closed lock (measured), so its cell is read-only like a locked one; any
/// other parameter with a read-only value can be written here (measured).
#[test]
fn a_comment_with_a_read_only_value_is_a_locked_cell() {
    let mut h = harness(&project("half-locked"));
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    for name in ["Comment", "Tolerance"] {
        let id = ed.sheet.live().find(|o| o.name == name).unwrap().id;
        let half = Some(tr_model::sch::HalfLock::Value);
        ed.modify(id, "test", |o| o.half_lock = half);
    }
    h.run_steps(4);
    let m = h.state().param_manager.as_ref().unwrap();
    let row = m.rows().iter().position(|r| r.designator == "R1").unwrap();
    let locked = |name: &str| m.cell(row, m.column(name).unwrap()).read_only.is_some();
    assert_eq!(["Comment", "Tolerance"].map(locked), [true, false]);
}
