//! ui-scripts of Project › Validate (ERC) on sheets; a module of its own for the G23 size ceiling of ui_driver.rs,
//! G22 module split.
use super::*;

/// The Messages header Project › Validate writes for the sample project with `n` violations.
fn header(n: usize) -> String {
    format!("Validate Demo: 2 sheets, 2 nets, {n} violations")
}

/// File › Open Project by Path… with the project file `path`.
fn open_project(path: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k(
            "Open Project › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Open Project › type the path", Step::Type(path.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
    ]
}

/// QUEUE Q-402 step 2: an active Generic No ERC marker is honoured by Project › Validate. install_steps.json turns
/// both pins of R1 on Child.SchDoc into Input pins (test input only), so Validate reports the pin checks on both
/// nets: GND (pin 1 + the power port: floating input pin, unconnected objects) and SIG (pin 2 + the port: these two
/// and no driving source). P, V, N + a click in the middle of the SIG wire (4000,2000) mil: Validate reports only
/// GND; a second marker on the connection point of pin 1 (3000,3400) mil: none of the pin checks is left. Edit › Undo
/// brings the GND findings back, Edit › Redo removes them again; File › Save, Project › Close Project, the project
/// opened again from disk: Validate still reports none of them (the install tests read the three records 22 of the
/// saved Child.SchDoc and the report's extra.message_kinds).
pub(super) fn noerc_validate(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let open = || open_project(arg);
    // Project › Validate PCB Project and the header with the number of violations it must report
    let validate = |n: usize| {
        vec![
            k("Project", Step::Click(c("Project"))),
            k(
                "Project › Validate PCB Project",
                Step::Click(c("Validate PCB Project")),
            ),
            k(
                &format!("Messages: Validate header, {n} violations"),
                Step::WaitLabel(header(n), 1),
            ),
        ]
    };
    let shown = |what: &str, line: &str| k(&format!("Messages: {what}"), Step::WaitPrefix(c(line)));
    let gone =
        |what: &str, line: &str| k(&format!("Messages: no {what}"), Step::WaitNoPrefix(c(line)));
    // P, V, N and a click at (x, y) mil place one marker; Esc leaves the tool
    let marker = |what: &str, x: f64, y: f64| {
        vec![
            k(
                &format!("pointer on {what} ({x},{y}) mil"),
                Step::HoverWorld(sch.clone(), x, y),
            ),
            key("P", egui::Key::P),
            key("V (Directives)", egui::Key::V),
            key("N (P, V, N = Generic No ERC)", egui::Key::N),
            k("settle", Step::Frames(3)),
            k(
                &format!("click places the marker on {what}"),
                Step::ClickWorld(sch.clone(), x, y),
            ),
            k("settle", Step::Frames(3)),
            key("Esc leaves the tool", egui::Key::Escape),
            k("select tool", Step::WaitTool(c("None"))),
        ]
    };
    let edit = |item: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {item}"), Step::Click(c(item))),
            k("settle", Step::Frames(3)),
        ]
    };
    const SIG: &str = "[Warning] Unconnected objects in net: SIG: pin R1-2";
    const GND: &str = "[Warning] Unconnected objects in net: GND: pin R1-1";
    let mut v = open();
    v.extend([
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ]);
    // both nets reported
    v.extend(validate(ALL));
    v.extend([
        shown("pin R1-2 alone on SIG", SIG),
        shown("pin R1-1 alone on GND", GND),
        shown(
            "SIG has no driving source",
            "[Warning] Nets with no driving source: SIG",
        ),
    ]);
    // a marker on the wire of SIG: only GND is left
    v.extend(marker("the SIG wire", 4000.0, 2000.0));
    v.extend(validate(ALL - 3));
    v.extend([
        gone("SIG finding", SIG),
        gone(
            "driving source finding",
            "[Warning] Nets with no driving source:",
        ),
        shown("pin R1-1 alone on GND", GND),
    ]);
    // a marker on the connection point of pin 1: nothing is left
    v.extend(marker("the end of pin 1", 3000.0, 3400.0));
    v.extend(validate(ALL - 5));
    v.extend([
        gone(
            "unconnected objects",
            "[Warning] Unconnected objects in net:",
        ),
        gone(
            "floating input pins",
            "[Error] Nets containing floating input pins:",
        ),
    ]);
    // one undo step per marker: without the second one GND is reported again, Redo silences it again
    v.extend(edit("Undo Place Generic No ERC  Ctrl+Z"));
    v.extend(validate(ALL - 3));
    v.push(shown("pin R1-1 alone on GND again", GND));
    v.extend(edit("Redo Place Generic No ERC  Ctrl+Y"));
    v.extend(validate(ALL - 5));
    v.push(gone(
        "unconnected objects",
        "[Warning] Unconnected objects in net:",
    ));
    // saved, closed, read back from disk
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Project", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k(
            "Child.SchDoc tab closed (project closed)",
            Step::WaitTabGone(sch.clone()),
        ),
    ]);
    v.extend(open());
    v.extend(validate(ALL - 5));
    v.extend([
        gone(
            "unconnected objects",
            "[Warning] Unconnected objects in net:",
        ),
        gone(
            "floating input pins",
            "[Error] Nets containing floating input pins:",
        ),
        gone(
            "driving source finding",
            "[Warning] Nets with no driving source:",
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// Violations Project › Validate reports on the sample project with both pins of R1 turned into Input pins: none in
/// the untouched sample, 2 for GND, 3 for SIG.
const ALL: usize = 5;

/// QUEUE Q-400 step 1: an Off Sheet Connector joins only connectors and ports of its name. install_steps.json makes the
/// power port on pin 1 of R1 a connector SIG and the port on pin 2 a net label SIG (test input only): Project ›
/// Validate counts two nets and reports the shared name. The connector is picked on its own symbol (step 2: the outer
/// chevron), set from Right to Left and renamed to OS1 in Properties: nothing is reported; File › Save All, Project ›
/// Close Project, opened again from disk: the same (the install tests read the saved record, which must still be a
/// connector).
pub(super) fn off_sheet_connector(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let sch = c("Child.SchDoc");
    let clash = "[Error] Duplicate nets: SIG: 2 separate nets have this name – Child.SchDoc (R1-1), Child.SchDoc (R1-2); an off sheet connector joins";
    let validate = |violations: usize| {
        vec![
            k("Project", Step::Click(c("Project"))),
            k(
                "Project › Validate PCB Project",
                Step::Click(c("Validate PCB Project")),
            ),
            k(
                &format!("Messages: 2 nets, {violations} violations"),
                Step::WaitLabel(header(violations), 1),
            ),
        ]
    };
    let mut v = open_project(arg);
    v.extend([
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ]);
    v.extend(validate(1));
    v.extend([
        k(
            "Messages: connector and net label SIG are two nets",
            Step::WaitPrefix(c(clash)),
        ),
        k(
            "sheet: click the connector on its outer chevron (3110,4000) mil",
            Step::ClickWorld(sch.clone(), 3110.0, 4000.0),
        ),
        k("settle (Properties)", Step::Frames(5)),
        k(
            "Properties: Off Sheet Connector",
            Step::WaitLabel(c("Off Sheet Connector"), 1),
        ),
        k("Properties › Style shows Right", Step::Click(c("Right"))),
        k("Style › Left", Step::Click(c("Left"))),
        k("settle (Style)", Step::Frames(5)),
        k("Properties › Text field (SIG)", Step::ClickField(c("SIG"))),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "select the old name",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type OS1", Step::Type(c("OS1"))),
        key("Enter applies the field", egui::Key::Enter),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(validate(0));
    v.extend([
        k(
            "Messages: no shared net name",
            Step::WaitNoPrefix(c("[Error] Duplicate nets:")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Project", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k("project closed", Step::WaitTabGone(sch)),
    ]);
    v.extend(open_project(arg));
    v.extend(validate(0));
    v.push(k("settle", Step::Frames(5)));
    Some(v)
}

/// QUEUE Q-400 step 3: Place › Off Sheet Connector on Child.SchDoc of the sample. Tab pauses: name LINK7, style Right;
/// Space turns it up; two clicks place LINK7 and LINK8 (the name counts up); a click on the chevron of the first shows
/// it in Properties; File › Save (the install tests read both records).
pub(super) fn place_off_sheet_connector(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let sch = c("Child.SchDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let mut v = open_project(arg);
    v.extend([
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(sch.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Off Sheet Connector",
            Step::Click(c("Off Sheet Connector")),
        ),
        k(
            "pointer at (5000,1000)",
            Step::HoverWorld(sch.clone(), 5000.0, 1000.0),
        ),
        k("settle (menu closed)", Step::Frames(3)),
        key("Space turns it up", egui::Key::Space),
        key("Tab pauses the connector", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties: Off Sheet Connector",
            Step::WaitLabel(c("Off Sheet Connector"), 1),
        ),
        k(
            "Properties › Name (OffSheet1)",
            Step::ClickField(c("OffSheet1")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "select the automatic name",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type LINK7", Step::Type(c("LINK7"))),
        key("Enter applies the field", egui::Key::Enter),
        k("Properties › Style shows Left", Step::Click(c("Left"))),
        k("Style › Right", Step::Click(c("Right"))),
        k("settle", Step::Frames(3)),
        k("Resume placement", Step::Click(c("Resume placement"))),
        k("resumed", Step::WaitGone(paused)),
        k(
            "click places LINK7 (5000,1000)",
            Step::ClickWorld(sch.clone(), 5000.0, 1000.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places LINK8 (5600,1000)",
            Step::ClickWorld(sch.clone(), 5600.0, 1000.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc ends the placement", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k(
            "click the outer chevron of LINK7 (5000,1110)",
            Step::ClickWorld(sch, 5000.0, 1110.0),
        ),
        k("Properties › Text LINK7", Step::WaitLabel(c("LINK7"), 1)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// QUEUE Q-418: the sheet symbol of Top.SchDoc becomes `Repeat(CH,1,3)` in Properties. Project › Validate finds
/// four nets, GND and the SIG of each channel, and no fault; before that, with the channels the wrong way round
/// (`Repeat(CH,3,1)`) it says why the sheet is not repeated.
pub(super) fn repeated_sheet(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let sch = c("Top.SchDoc");
    let rename = |from: &str, to: &str| {
        vec![
            k(
                "sheet: click the sheet symbol (2000,4500) mil",
                Step::ClickWorld(sch.clone(), 2000.0, 4500.0),
            ),
            k("settle (Properties)", Step::Frames(5)),
            k(
                &format!("Properties › Designator field ({from})"),
                Step::ClickField(c(from)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "select the old designator",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {to}"), Step::Type(c(to))),
            key("Enter applies the field", egui::Key::Enter),
            k("settle", Step::Frames(5)),
            k("Project", Step::Click(c("Project"))),
            k(
                "Project › Validate PCB Project",
                Step::Click(c("Validate PCB Project")),
            ),
        ]
    };
    let mut v = open_project(arg);
    v.extend([
        k(
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(c("Top.SchDoc"), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ]);
    v.extend(rename("Child", "Repeat(CH,3,1)"));
    v.extend([
        k(
            "Messages: 2 nets, 1 violation",
            Step::WaitLabel(header(1), 1),
        ),
        k(
            "Messages: why the sheet is not repeated",
            Step::WaitPrefix(c("[Error] Sheet symbols: Sheet symbol Repeat(CH,3,1) on Top.SchDoc is compiled as one sheet: the last channel comes before the first")),
        ),
    ]);
    v.extend(rename("Repeat(CH,3,1)", "Repeat(CH,1,3)"));
    v.extend([
        k(
            "Messages: GND and the net SIG of each channel, no violation",
            Step::WaitLabel(c("Validate Demo: 2 sheets, 4 nets, 0 violations"), 1),
        ),
        k(
            "Messages: no finding on the sheet symbol",
            Step::WaitNoPrefix(c("[Error] Sheet symbols:")),
        ),
    ]);
    Some(v)
}
