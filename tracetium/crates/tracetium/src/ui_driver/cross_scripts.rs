//! ui-scripts of Tools › Cross Probe and Tools › Cross Select Mode (QUEUE Q-233); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-233: File › Open Project by Path… the sample; Demo.PcbDoc and Child.SchDoc as tabs of one place. Tools ›
/// Cross Probe: a click on R1 on the sheet selects it on the board and says so, the sheet stays in front and the tool
/// runs; a click on the note says what can be probed; Ctrl + click on R1 goes to the board. There Ctrl + click on pad
/// 2 goes to pin 2 on the sheet. Right-click › Cross Probe on R1 goes to the board again. T, C starts the tool, a
/// click on the GND wire selects the copper of GND, Esc ends. Nothing was edited: File › Save is disabled.
pub(super) fn cross_probe(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let (pcb, child) = (c("Demo.PcbDoc"), c("Child.SchDoc"));
    let ctrl = egui::Modifiers::COMMAND;
    let open = |doc: &str| {
        vec![
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
            k("settle (document fitted)", Step::Frames(10)),
        ]
    };
    let start = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k("Tools › Cross Probe", Step::Click(c("Cross Probe  T, C"))),
            k("the tool runs", Step::WaitTool(c("CrossProbe"))),
        ]
    };
    let said = |s: &str| k(&format!("said: {s}"), Step::WaitContains(c(s)));
    let mut v = open_project(arg);
    v.extend(open("Demo.PcbDoc"));
    v.extend(open("Child.SchDoc"));
    v.extend(start());
    v.extend([
        k(
            "sheet: click R1",
            Step::ClickWorld(child.clone(), 3000.0, 3000.0),
        ),
        said("Part R1 – shown in Demo.PcbDoc (Ctrl+click to go there)"),
        k("board: R1 selected", Step::WaitSelected(pcb.clone(), 1)),
        k(
            "sheet: nothing selected",
            Step::WaitSelected(child.clone(), 0),
        ),
        k("the tool still runs", Step::WaitTool(c("CrossProbe"))),
        k(
            "sheet (still in front): click the note",
            Step::ClickWorld(child.clone(), 7000.0, 3400.0),
        ),
        said("Cross Probe: click a part, a pin, a wire or a net label"),
        k(
            "sheet: Ctrl + click R1",
            Step::ClickWorldMods(child.clone(), 3000.0, 3000.0, ctrl),
        ),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k(
            "board: the rest is dimmed",
            Step::WaitJumpFocus(pcb.clone(), true),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(start());
    v.extend([
        k(
            "board: Ctrl + click pad 2 of R1",
            Step::ClickWorldMods(pcb.clone(), 630.0, 600.0, ctrl),
        ),
        said("Pad R1-2 – shown in Child.SchDoc"),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k(
            "sheet: pin 2 selected",
            Step::WaitSelected(child.clone(), 1),
        ),
        k(
            "sheet: the rest is dimmed",
            Step::WaitJumpFocus(child.clone(), true),
        ),
        k("settle", Step::Frames(5)),
        k(
            "sheet: right-click R1",
            Step::RightClickWorld(child.clone(), 3050.0, 2850.0),
        ),
        k("right-click › Cross Probe", Step::Click(c("Cross Probe"))),
        k(
            "board: the rest is dimmed again",
            Step::WaitJumpFocus(pcb.clone(), true),
        ),
        k("board: R1 selected", Step::WaitSelected(pcb.clone(), 1)),
    ]);
    v.extend(open("Child.SchDoc"));
    v.extend([
        key("V", egui::Key::V),
        key("V, D: the whole sheet", egui::Key::D),
        k("settle", Step::Frames(5)),
        key("T", egui::Key::T),
        key("T, C", egui::Key::C),
        k("the tool runs", Step::WaitTool(c("CrossProbe"))),
        k(
            "sheet: click the GND wire",
            Step::ClickWorld(child.clone(), 3000.0, 3500.0),
        ),
        said("Net GND – shown in Demo.PcbDoc"),
        key("Esc", egui::Key::Escape),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// File › Open Project by Path… `path`, window 1600 × 1000.
fn open_project(path: &str) -> Vec<(String, Step)> {
    let k = |name: &str, s: Step| (c(name), s);
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(path.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
    ]
}

/// QUEUE Q-233: Demo.PcbDoc and Child.SchDoc open. Tools › Cross Select Mode: R1 clicked on the sheet is selected on
/// the board, the GND wire added with Ctrl adds the copper of GND, a click on empty paper clears both. On the board a
/// click on R1 selects the part on the sheet. The mode off: a click beside the board leaves the sheet's selection.
/// Nothing was edited: File › Save is disabled.
pub(super) fn cross_select(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |name: &str, s: Step| (c(name), s);
    let (pcb, child) = (c("Demo.PcbDoc"), c("Child.SchDoc"));
    let selected = |label: &str, doc: &String, n| k(label, Step::WaitSelected(doc.clone(), n));
    let click = |label: &str, doc: &String, x, y| k(label, Step::ClickWorld(doc.clone(), x, y));
    let open = |doc: &str| {
        [
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
            k("settle (document fitted)", Step::Frames(10)),
        ]
    };
    let mode = || {
        [
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › Cross Select Mode",
                Step::Click(c("Cross Select Mode")),
            ),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = open_project(arg);
    v.extend(open(&pcb));
    v.extend(open(&child));
    v.extend(mode());
    v.extend([
        click("sheet: click R1", &child, 3000.0, 3000.0),
        selected("sheet: R1 selected", &child, 1),
        selected("board: R1 selected", &pcb, 1),
        k(
            "sheet: Ctrl + click the GND wire",
            Step::ClickWorldMods(child.clone(), 3000.0, 3700.0, egui::Modifiers::COMMAND),
        ),
        selected("sheet: R1 and the wire", &child, 2),
        selected("board: R1 and the copper of GND", &pcb, GND_AND_R1),
        click("sheet: click empty paper", &child, 1000.0, 1000.0),
        selected("sheet: nothing selected", &child, 0),
        selected("board: nothing selected", &pcb, 0),
    ]);
    v.extend(open(&pcb));
    v.extend([
        click("board: click R1", &pcb, 600.0, 600.0),
        selected("board: R1 selected", &pcb, 1),
        selected("sheet: R1 selected", &child, 1),
    ]);
    v.extend(mode());
    v.extend([
        click("board: click beside the board", &pcb, 700.0, -60.0),
        selected("board: nothing selected", &pcb, 0),
        selected("sheet: R1 stays selected", &child, 1),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// Objects `xselect` finds selected on the board for R1 and the GND wire: R1, and the pads and tracks of GND.
const GND_AND_R1: usize = 3;

/// QUEUE Q-233: Child.SchDoc in a window of its own (tab menu › Move to New Window), Demo.PcbDoc in the main window.
/// Cross Select Mode carries R1 both ways; a Cross Probe click on the sheet leaves its window in front, Ctrl + click
/// goes to the board in the main window. Nothing was edited: File › Save is disabled.
pub(super) fn cross_windows(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |name: &str, s: Step| (c(name), s);
    let (pcb, child) = (c("Demo.PcbDoc"), c("Child.SchDoc"));
    let selected = |label: &str, doc: &String, n| k(label, Step::WaitSelected(doc.clone(), n));
    let click = |label: &str, doc: &String, x, y| k(label, Step::ClickWorld(doc.clone(), x, y));
    let into = |label: &str, window: &str| k(label, Step::InWindow(c(window)));
    let open = |doc: &String| {
        [
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(doc.clone(), false),
            ),
            k(&format!("{doc} tab open"), Step::WaitTab(doc.clone())),
            k("settle (document fitted)", Step::Frames(10)),
        ]
    };
    let tools = |entry: &str| {
        [
            k("Tools", Step::Click(c("Tools"))),
            k(&format!("Tools › {entry}"), Step::Click(c(entry))),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = open_project(arg);
    v.extend(open(&pcb));
    v.extend(open(&child));
    v.extend(tools("Cross Select Mode"));
    v.extend([
        k(
            "right-click the Child.SchDoc tab",
            Step::RightClick(format!("{child} tab")),
        ),
        k(
            "tab menu › Move to New Window",
            Step::Click(c("Move to New Window")),
        ),
        k("one extra window", Step::WaitWindows(1)),
        k(
            "the sheet is in it",
            Step::WaitTabInWindow(child.clone(), true),
        ),
        into("in the sheet's window", &child),
        k("settle", Step::Frames(10)),
        // the view keeps the scale it had in the larger window
        k("V", Step::Key(egui::Key::V, egui::Modifiers::NONE)),
        k(
            "V, D: the whole sheet",
            Step::Key(egui::Key::D, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(10)),
        click("sheet: click R1", &child, 3000.0, 3000.0),
        selected("sheet: R1 selected", &child, 1),
        selected("board: R1 selected", &pcb, 1),
        click("sheet: click empty paper", &child, 1000.0, 1000.0),
        selected("board: nothing selected", &pcb, 0),
        into("in the main window", ""),
        click("board: click R1", &pcb, 600.0, 600.0),
        selected("board: R1 selected", &pcb, 1),
        selected("sheet: R1 selected", &child, 1),
    ]);
    v.extend(tools("Cross Select Mode"));
    v.push(k(
        "close the menu (Escape)",
        Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
    ));
    v.extend(tools("Cross Probe  T, C"));
    v.extend([
        k("the tool runs", Step::WaitTool(c("CrossProbe"))),
        into("in the sheet's window", &child),
        click("sheet: click R1", &child, 3000.0, 3000.0),
        into("in the main window (status bar)", ""),
        k(
            "said: shown, and nothing about going there",
            Step::WaitContains(c("Part R1 – shown in Demo.PcbDoc")),
        ),
        k("the tool still runs", Step::WaitTool(c("CrossProbe"))),
        into("in the sheet's window", &child),
        k(
            "sheet: Ctrl + click R1",
            Step::ClickWorldMods(child.clone(), 3000.0, 3000.0, egui::Modifiers::COMMAND),
        ),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k(
            "board: the rest is dimmed",
            Step::WaitJumpFocus(pcb.clone(), true),
        ),
        k(
            "the sheet is still in its own window",
            Step::WaitTabInWindow(child.clone(), true),
        ),
        into("in the main window", ""),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
