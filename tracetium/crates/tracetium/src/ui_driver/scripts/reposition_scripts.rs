//! The ui-script of Tools › Component Placement › Reposition Selected Components (Q-482) on the sample board.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "reposition").then(|| two_components(arg))
}

const BOARD: &str = "Demo.PcbDoc";
const NAME: &str = "Reposition Selected Components";

fn k(what: &str, s: Step) -> (String, Step) {
    (c(what), s)
}

fn key(key: egui::Key) -> Step {
    Step::Key(key, egui::Modifiers::NONE)
}

fn menu() -> [(String, Step); 2] {
    [
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Component Placement",
            Step::Click(c("Component Placement ⏵")),
        ),
    ]
}

fn edit(item: &str) -> [(String, Step); 3] {
    [
        k("Edit", Step::Click(c("Edit"))),
        k(&format!("Edit › {item}"), Step::ClickContains(c(item))),
        k("settle", Step::Frames(3)),
    ]
}

/// Both components of the board are put down, R1 turned by 90°; Undo and Redo take the command as one step; from the
/// context menu Esc ends it before R1. The install tests read the places and the rotation from the saved board.
fn two_components(arg: &str) -> Vec<(String, Step)> {
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(c(arg))),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c(BOARD), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(c(BOARD))),
        k("settle (board fitted)", Step::Frames(10)),
    ];
    v.extend(menu());
    v.extend([
        k(
            "off with nothing selected",
            Step::WaitEnabled(c(NAME), false),
        ),
        k("close the submenu (Escape)", key(egui::Key::Escape)),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Select", Step::ClickContains(c("Select ⏵"))),
        k("Edit › Select › All", Step::Click(c("All  Ctrl+A"))),
    ]);
    v.extend(menu());
    v.extend([
        k(
            "Tools › Component Placement › Reposition Selected Components",
            Step::Click(c(NAME)),
        ),
        k(
            "status bar: R1 is on the cursor",
            Step::WaitContains(c("Reposition R1 (1 of 2)")),
        ),
        k(
            "board: pointer to (900, 700) mil",
            Step::HoverWorld(c(BOARD), 900.0, 700.0),
        ),
        k("L brings R1 to the other side", key(egui::Key::L)),
        k("L again: back on its side", key(egui::Key::L)),
        k("Space turns R1", key(egui::Key::Space)),
        k(
            "board: click puts R1 down",
            Step::ClickWorld(c(BOARD), 900.0, 700.0),
        ),
        k(
            "status bar: MH1 comes next",
            Step::WaitContains(c("Reposition MH1 (2 of 2)")),
        ),
        k(
            "board: click puts MH1 down",
            Step::ClickWorld(c(BOARD), 1200.0, 700.0),
        ),
        k("select tool", Step::WaitTool(c("None"))),
        k(
            "Messages: both put down",
            Step::WaitPrefix(format!("{NAME}: 2 put down")),
        ),
    ]);
    v.extend(edit(&format!("Undo {NAME}")));
    v.extend(edit(&format!("Redo {NAME}")));
    v.extend([
        k(
            "board: click R1 at its new place",
            Step::ClickWorld(c(BOARD), 900.0, 700.0),
        ),
        k("board: R1 selected", Step::WaitSelected(c(BOARD), 1)),
        k(
            "board: right-click R1",
            Step::RightClickWorld(c(BOARD), 900.0, 700.0),
        ),
        k(
            "right-click › Component Actions",
            Step::Click(c("Component Actions ⏵")),
        ),
        k(
            "right-click › Component Actions › Reposition Selected Components",
            Step::Click(c(NAME)),
        ),
        k(
            "status bar: R1 is on the cursor",
            Step::WaitContains(c("Reposition R1 (1 of 1)")),
        ),
        k("Escape ends the command", key(egui::Key::Escape)),
        k(
            "Messages: ended",
            Step::WaitPrefix(format!("{NAME}: 0 put down, ended before the other 1")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
        k("File (again)", Step::Click(c("File"))),
        k(
            "File › Save is off after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
    ]);
    v
}
