//! ui-scripts of Project › Validate (ERC) on sheets; a module of its own for the G23 size ceiling of ui_driver.rs,
//! G22 module split.
use super::*;

/// The Messages header Project › Validate writes for the sample project with `n` violations.
fn header(n: usize) -> String {
    format!("Validate Demo: 2 sheets, 2 nets, {n} violations")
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
    let open = || {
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(
                "Projects panel shows Demo.PrjPcb",
                Step::WaitLabel(c("Demo.PrjPcb"), 1),
            ),
        ]
    };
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
