//! The ui-scripts of net classes: the project options for bus sections and signal harnesses (QUEUE Q-487) and the
//! window of the classes of a board (QUEUE Q-384).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "netclassopts" => Some(net_class_options(arg)),
        "netclasses" => Some(net_classes(arg)),
        _ => None,
    }
}

/// QUEUE Q-487: Project › Project Options…, tab Class Generation of the sample. Without the classes of the buses their
/// sections cannot be switched; with them both options are switched on, OK stores them and the window shows them
/// again (the install test checks the project file).
fn net_class_options(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let (buses, sections, harnesses) = (
        "Generate Net Classes for Buses",
        "Generate Separate Net Classes for Bus Sections",
        "Generate Net Classes for Named Signal Harnesses",
    );
    let title = c("Project Options – Demo.PrjPcb");
    let window = || {
        vec![
            k("Project", Step::Click(c("Project"))),
            k(
                "Project › Project Options…",
                Step::Click(c("Project Options…")),
            ),
            k("the window is open", Step::WaitLabel(title.clone(), 1)),
            k("no change", Step::WaitLabel(c("No option changed"), 1)),
        ]
    };
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel lists Child.SchDoc",
            Step::WaitLabel(c("Child.SchDoc"), 1),
        ),
    ];
    v.extend(window());
    v.extend([
        k("buses off", Step::Click(c(buses))),
        k(
            "the sections cannot be switched",
            Step::WaitEnabled(c(sections), false),
        ),
        k("buses on again", Step::Click(c(buses))),
        k(
            "the sections can be switched",
            Step::WaitEnabled(c(sections), true),
        ),
        k("sections on", Step::Click(c(sections))),
        k("harnesses on", Step::Click(c(harnesses))),
        k(
            "2 options changed",
            Step::WaitLabel(c("2 options changed – OK writes the project file"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k(
            "Messages: both are stored",
            Step::WaitContains(c(
                "Generate Separate Net Classes for Bus Sections on; Generate Net Classes for Named Signal Harnesses on",
            )),
        ),
    ]);
    v.extend(window());
    v.extend([
        k("sections off", Step::Click(c(sections))),
        k(
            "1 option changed: it was on",
            Step::WaitLabel(c("1 option changed – OK writes the project file"), 1),
        ),
        k("Cancel", Step::Click(c("Cancel"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k("settle", Step::Frames(5)),
    ]);
    v
}

/// QUEUE Q-384: on the sample board Design › Create NetClass from Selected Nets makes the class Signals of the track's
/// net, GND joins it, a second class Scrap is made, OK, Ctrl+S. Design › Classes… deletes Scrap and renames Signals to
/// Mains, OK, Ctrl+S; the window shows the class again (the install test checks the board file).
fn net_classes(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let click = |what: &str| (c(what), Step::Click(c(what)));
    let shows = |text: &str| (format!("shown: {text}"), Step::WaitLabel(c(text), 1));
    let message = |text: &str| (format!("Messages: {text}"), Step::WaitContains(c(text)));
    let board = || c("Demo.PcbDoc");
    let save = || k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND));
    vec![
        click("File"),
        click("Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open"),
        k(
            "Projects panel lists Demo.PcbDoc",
            Step::WaitLabel(board(), 1),
        ),
        k(
            "double-click Demo.PcbDoc",
            Step::DoubleClick(board(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(board())),
        k("settle", Step::Frames(10)),
        click("Design"),
        k(
            "nothing selected: no class from it",
            Step::WaitEnabled(c("Create NetClass from Selected Nets"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
        k(
            "pointer on the track",
            Step::HoverWorld(board(), 800.0, 600.0),
        ),
        k(
            "click the track on SIG",
            Step::ClickWorld(board(), 800.0, 600.0),
        ),
        k("the track is selected", Step::WaitSelected(board(), 1)),
        click("Design"),
        click("Create NetClass from Selected Nets"),
        k("settle", Step::Frames(3)),
        k("type the name", Step::Type(c("Signals"))),
        shows("Members (1)"),
        click("GND"),
        click("Add to Class"),
        shows("Members (2)"),
        click("New Class"),
        k("settle", Step::Frames(3)),
        k("type the name", Step::Type(c("Scrap"))),
        shows("Scrap"),
        click("OK"),
        message("Net Classes Demo.PcbDoc: 2 new (one undo step)"),
        save(),
        message("2 added, 0 deleted"),
        click("Design"),
        click("Classes…"),
        click("Scrap"),
        click("Delete Class"),
        k("Scrap is gone", Step::WaitGone(c("Scrap"))),
        k("the name field", Step::ClickField(c("Signals"))),
        k(
            "select the name",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type the new name", Step::Type(c("Mains"))),
        click("OK"),
        message("Net Classes Demo.PcbDoc: 1 renamed, 1 deleted (one undo step)"),
        save(),
        k("settle (saved)", Step::Frames(10)),
        click("File"),
        k(
            "File › Save is off: all is saved",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
        click("Design"),
        click("Classes…"),
        click("All Nets"),
        shows("Members (4)"),
        click("Mains"),
        shows("Members (2)"),
        // review r1-4: the bulk member actions and the row menu; Cancel throws them away (the file stays as checked)
        click("Remove All Members"),
        shows("Members (0)"),
        click("Add All Non-members"),
        shows("Members (4)"),
        k("right-click the class Mains", Step::RightClick(c("Mains"))),
        k(
            "row menu › Rename Class is on",
            Step::WaitEnabled(c("Rename Class"), true),
        ),
        click("Rename Class"),
        click("Cancel"),
        k("settle", Step::Frames(5)),
        // the same command from the board: right-click › Net Actions
        k(
            "pointer on the track",
            Step::HoverWorld(board(), 800.0, 600.0),
        ),
        k(
            "click the track on SIG",
            Step::ClickWorld(board(), 800.0, 600.0),
        ),
        k("the track is selected", Step::WaitSelected(board(), 1)),
        k(
            "right-click the track",
            Step::RightClickWorld(board(), 800.0, 600.0),
        ),
        click("Net Actions ⏵"),
        click("Create NetClass from Selected Nets"),
        k("settle", Step::Frames(3)),
        shows("New Class"),
        shows("Members (1)"),
        click("Cancel"),
        k("settle", Step::Frames(5)),
    ]
}
