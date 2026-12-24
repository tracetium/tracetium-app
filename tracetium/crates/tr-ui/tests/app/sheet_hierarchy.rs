//! QUEUE Q-481: Tools › Up/Down Hierarchy and Ctrl + double-click – from a sheet symbol to its sheet, from a sheet entry
//! to its port and from a port back up. Three synthetic sheets, `Mid.SchDoc` used by two symbols of `Main.SchDoc`; real
//! pointer clicks on the canvases.
use super::cross_probe::{click, focused, sheet_sel, H};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_io_refeda::sample::write_schdoc_records;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::Point;
use tr_ui::{Tool, TracetiumApp};

const MAIN: &str = "Main.SchDoc";
const MID: &str = "Mid.SchDoc";
const LEAF: &str = "Leaf.SchDoc";
const TOOL: &str = "Up/Down Hierarchy";

/// A sheet symbol 200 × 100 units with its corner at (x, y), its records `n` and up, and one entry on its left edge.
fn symbol(n: usize, x: i32, y: i32, name: &str, file: &str, entry: &str) -> [String; 4] {
    [
        format!("|RECORD=15|Location.X={x}|Location.Y={y}|XSize=200|YSize=100|IsSolid=T|UniqueID=SYMBOL{n:02}"),
        format!("|RECORD=32|OwnerIndex={n}|Location.X={x}|Location.Y={}|Text={name}", y + 10),
        format!("|RECORD=33|OwnerIndex={n}|Location.X={x}|Location.Y={}|Text={file}", y - 110),
        format!("|RECORD=16|OwnerIndex={n}|Side=0|DistanceFromTop=5|Name={entry}|IOType=2"),
    ]
}

fn port(x: i32, y: i32, name: &str) -> String {
    format!("|RECORD=18|Location.X={x}|Location.Y={y}|Width=100|Height=10|Name={name}|IOType=2")
}

fn harness(first: &str) -> H {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-hierarchy-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let write = |file: &str, records: Vec<String>| {
        let records: Vec<&str> = records.iter().map(String::as_str).collect();
        write_schdoc_records(&dir.join(file), &records).unwrap();
    };
    let main = [
        symbol(1, 100, 600, "First", MID, "IN"),
        symbol(5, 100, 400, "Second", MID, "IN"),
        symbol(9, 500, 600, "Lost", "Gone.SchDoc", "X"),
        symbol(13, 500, 400, "Wrong", LEAF, "NOWHERE"),
    ];
    write(MAIN, main.concat());
    let mut mid = symbol(1, 100, 600, "Below", LEAF, "Repeat(DATA)").to_vec();
    mid.extend([port(500, 550, "In"), port(500, 400, "ALONE")]);
    write(MID, mid);
    write(LEAF, vec![port(500, 550, "DATA")]);
    let prj = dir.join("Levels.PrjPcb");
    let documents: String = [MAIN, MID, LEAF]
        .iter()
        .enumerate()
        .map(|(i, d)| format!("[Document{}]\r\nDocumentPath={d}\r\n", i + 1))
        .collect();
    std::fs::write(&prj, format!("[Design]\r\nVersion=1.0\r\n{documents}")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(first);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

/// A point of a sheet in its units of 10 mil.
fn at(x: i32, y: i32) -> Point {
    Point::mil(f64::from(x) * 10.0, f64::from(y) * 10.0)
}

fn tap(h: &mut H, doc: &str, p: Point) {
    click(h, doc, p, false, egui::PointerButton::Primary);
}

/// Ctrl + double-click.
fn dive(h: &mut H, doc: &str, p: Point) {
    let pos = h.state().project.as_ref().unwrap().views[doc].to_screen(p);
    let modifiers = egui::Modifiers::CTRL;
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        let button = egui::PointerButton::Primary;
        let event = egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        h.event_modifiers(event, modifiers);
        h.step();
    }
    h.run();
    h.run();
}

/// The whole sheet again, after a jump zoomed in.
fn fit(h: &mut H, doc: &str) {
    let app = h.state_mut();
    app.project.as_mut().unwrap().views.remove(doc);
    h.run();
    h.run();
}

/// `doc` is in front with nothing selected; the target is the `kind` called `name`: in the middle of the view, the rest
/// dimmed. Returns it.
fn arrived(h: &H, doc: &str, kind: SchKind, name: &str) -> SchObject {
    assert_eq!(focused(h), doc);
    assert!(sheet_sel(h, doc).is_empty(), "nothing selected in {doc}");
    let focus = tr_ui::messages::focus(&h.ctx).expect("the rest is dimmed");
    assert_eq!(focus.doc, doc);
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().ok().unwrap().sheet;
    let target = |o: &&SchObject| {
        let drawn = || tr_render::pick::object_box(sheet, o.id);
        tr_render::pick::extent_box(sheet, o).unwrap_or_else(drawn) == focus.bbox
    };
    let o = sheet.of_kind(kind).find(target).expect("the target");
    assert_eq!(o.name, name);
    let view = &p.views[doc];
    let off = view.to_screen(focus.bbox.center()) - view.screen.center();
    assert!(off.length() < 3.0, "{name} is {off:?} from the middle");
    o.clone()
}

/// `doc` is in front, the whole sheet is in the view and nothing is dimmed.
fn opened_whole(h: &H, doc: &str) {
    assert_eq!(focused(h), doc);
    assert_eq!(tr_ui::messages::focus(&h.ctx), None);
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().ok().unwrap().sheet;
    let view = &p.views[doc];
    for corner in [Point::ORIGIN, Point::new(sheet.width, sheet.height)] {
        let at = view.to_screen(corner);
        assert!(view.screen.expand(1.0).contains(at), "{corner:?} at {at:?}");
    }
}

fn said(h: &H) -> &str {
    h.state().messages.last().map_or("", String::as_str)
}

fn start(h: &mut H) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label(TOOL).click();
    h.run();
    assert_eq!(h.state().tool, Some(Tool::Hierarchy));
}

/// Tools › Up/Down Hierarchy: two levels down by the sheet symbols, two levels up by the ports.
#[test]
fn the_tool_walks_down_two_levels_and_back() {
    let mut h = harness(MAIN);
    start(&mut h);
    tap(&mut h, MAIN, at(230, 520));
    opened_whole(&h, MID);
    tap(&mut h, MID, at(230, 520));
    opened_whole(&h, LEAF);
    assert_eq!(h.state().tool, Some(Tool::Hierarchy), "the tool runs on");
    tap(&mut h, LEAF, at(550, 550));
    arrived(&h, MID, SchKind::SheetEntry, "Repeat(DATA)");
    fit(&mut h, MID);
    tap(&mut h, MID, at(550, 550));
    // two symbols use the sheet: the list asks which one
    assert_eq!(focused(&h), MID);
    h.get_by_label("Main.SchDoc – First");
    h.get_by_label("Main.SchDoc – Second").click();
    h.run();
    h.run();
    let entry = arrived(&h, MAIN, SchKind::SheetEntry, "IN");
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[MAIN].as_ref().ok().unwrap().sheet;
    let symbol = entry.owner.unwrap();
    let named = |o: &SchObject| o.kind == SchKind::SheetName && o.text == "Second";
    assert_eq!(sheet.children(symbol).filter(|o| named(o)).count(), 1);
    // the sheet that was left zoomed on an entry is shown whole when its symbol opens it
    fit(&mut h, MAIN);
    tap(&mut h, MAIN, at(230, 520));
    opened_whole(&h, MID);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    let sheets = &h.state().project.as_ref().unwrap().sheets;
    assert!(sheets
        .values()
        .all(|e| !e.as_ref().ok().unwrap().is_dirty()));
}

/// Ctrl + double-click on a sheet entry goes to its port, on the port back to the entry; the entry is called IN and the
/// port In.
#[test]
fn ctrl_double_click_goes_from_an_entry_to_its_port_and_back() {
    let mut h = harness(MAIN);
    dive(&mut h, MAIN, at(104, 550));
    arrived(&h, MID, SchKind::Port, "In");
    fit(&mut h, MID);
    dive(&mut h, MID, at(104, 550));
    arrived(&h, LEAF, SchKind::Port, "DATA");
    fit(&mut h, LEAF);
    dive(&mut h, LEAF, at(550, 550));
    arrived(&h, MID, SchKind::SheetEntry, "Repeat(DATA)");
    fit(&mut h, MID);
    dive(&mut h, MID, at(550, 550));
    h.get_by_label("Main.SchDoc – First").click();
    h.run();
    h.run();
    arrived(&h, MAIN, SchKind::SheetEntry, "IN");
}

/// Esc and a click beside it close the list, the tool stays.
#[test]
fn the_list_of_the_sheets_above_can_be_closed() {
    let mut h = harness(MID);
    start(&mut h);
    for esc in [true, false] {
        tap(&mut h, MID, at(550, 550));
        assert!(h.state().hierarchy_choice.is_some());
        if esc {
            h.key_press(egui::Key::Escape);
            h.run();
        } else {
            tap(&mut h, MID, at(300, 200));
        }
        assert_eq!(h.state().hierarchy_choice, None);
        assert_eq!(h.state().tool, Some(Tool::Hierarchy));
        assert_eq!(focused(&h), MID);
    }
    // a list that is still open goes with the tab of its sheet
    tap(&mut h, MID, at(550, 550));
    assert!(h.state().hierarchy_choice.is_some());
    h.state_mut().close_active_document_tab();
    h.run();
    assert_eq!(h.state().hierarchy_choice, None);
    h.state_mut().open_document(MID);
    h.run();
    start(&mut h);
    // and with its project
    tap(&mut h, MID, at(550, 550));
    let file = h.state().project.as_ref().unwrap().file.clone();
    h.state_mut().open_project(&file).unwrap();
    h.run();
    assert_eq!(h.state().hierarchy_choice, None);
}

/// Without a partner the sheet stays, the clicked object is shown and Messages says what is missing.
#[test]
fn a_missing_file_port_or_entry_is_said() {
    let mut h = harness(MAIN);
    dive(&mut h, MAIN, at(630, 520));
    let why = "Up/Down Hierarchy: sheet Gone.SchDoc is not part of the project";
    assert_eq!(said(&h), why);
    let symbol = arrived(&h, MAIN, SchKind::SheetSymbol, "");
    fit(&mut h, MAIN);
    dive(&mut h, MAIN, at(504, 350));
    let why = "Up/Down Hierarchy: Leaf.SchDoc has no port NOWHERE";
    assert_eq!(said(&h), why);
    let entry = arrived(&h, MAIN, SchKind::SheetEntry, "NOWHERE");
    assert_ne!(entry.owner, Some(symbol.id));

    let mut h = harness(MID);
    dive(&mut h, MID, at(550, 400));
    let why = "Up/Down Hierarchy: no sheet symbol of Mid.SchDoc has a sheet entry ALONE";
    assert_eq!(said(&h), why);
    arrived(&h, MID, SchKind::Port, "ALONE");
    assert_eq!(h.state().hierarchy_choice, None);
}

/// A sheet without anything to follow and no sheet at all: the entry of the menu is off and says why.
#[test]
fn the_menu_says_why_the_tool_cannot_be_used() {
    let mut h = harness(LEAF);
    assert_eq!(h.state().hierarchy_refusal(), None);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(LEAF).unwrap().as_mut().ok().unwrap();
    let port = ed.sheet.of_kind(SchKind::Port).next().unwrap().id;
    ed.delete(&[port], "Delete");
    h.run();
    let why = "This sheet has no sheet symbol to go down and no port to go up";
    assert_eq!(h.state().hierarchy_refusal(), Some(why));
    h.get_by_label("Tools").click();
    h.run();
    assert!(h.get_by_label(TOOL).accesskit_node().is_disabled());
    h.state_mut().active_doc = None;
    let why = "Open a schematic sheet of the project first";
    assert_eq!(h.state().hierarchy_refusal(), Some(why));
}

/// The right-click menu of a sheet entry leads to its port.
#[test]
fn the_right_click_menu_goes_the_same_way() {
    let mut h = harness(MAIN);
    let p = at(104, 550);
    click(&mut h, MAIN, p, false, egui::PointerButton::Secondary);
    h.get_by_label("Go to Port on Child Sheet").click();
    h.run();
    h.run();
    arrived(&h, MID, SchKind::Port, "In");
}
