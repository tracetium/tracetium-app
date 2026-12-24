//! ui-script of Tools › Cross Probe (QUEUE Q-233); a module of its own (G22 module split).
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
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
    ];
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
