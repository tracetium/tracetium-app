//! The ui-script of a copy pasted on another board.
use super::*;

const FROM: &str = "Demo.PcbDoc";
const TO: &str = "PCB1.PcbDoc";

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "pasteboards" => Some(paste_between(arg)),
        _ => None,
    }
}

/// Everything on the sample board copied (Ctrl+A, Ctrl+C, the reference point), a new board added to the project, the
/// copy pasted there twice and the new board saved under its own name.
fn paste_between(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let ctrl = |key| Step::Key(key, egui::Modifiers::COMMAND);
    let mut steps = vec![
        k("File", Step::Click(c("File"))),
        k(
            "Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("the path field", Step::ClickTextInput),
        k("the path", Step::Type(arg.to_string())),
        k("Open", Step::Click(c("Open"))),
        k("the project", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k(FROM, Step::DoubleClick(c(FROM), false)),
        k("the board", Step::WaitTab(c(FROM))),
        k("view fitted", Step::Frames(10)),
        k("pointer on it", Step::HoverWorld(c(FROM), 60.0, 60.0)),
        k("Ctrl+A", ctrl(egui::Key::A)),
        k("Ctrl+C", ctrl(egui::Key::C)),
        k(
            "asks for the reference point",
            Step::WaitContains(c("Copy: click the reference point")),
        ),
        k(
            "the reference point",
            Step::ClickWorld(c(FROM), 500.0, 500.0),
        ),
        k("copied", Step::WaitContains(c("Copy: reference point ("))),
        k("Project", Step::Click(c("Project"))),
        k(
            "Add New to Project",
            Step::ClickContains(c("Add New to Project")),
        ),
        k("Add New to Project › PCB", Step::Click(c("PCB"))),
        k("the new board", Step::WaitTab(c(TO))),
        k(
            "not saved yet",
            Step::WaitLabel(c("PCB1.PcbDoc (not saved)"), 1),
        ),
        k("view fitted", Step::Frames(10)),
    ];
    for x in [700.0, 2200.0] {
        steps.extend([
            k("to its place", Step::HoverWorld(c(TO), x, 1000.0)),
            k("Ctrl+V", ctrl(egui::Key::V)),
            k("on the cursor", Step::Frames(5)),
            k("placed", Step::ClickWorld(c(TO), x, 1000.0)),
        ]);
    }
    steps.extend([
        k("Ctrl+S", ctrl(egui::Key::S)),
        k("asks for the name", Step::WaitLabel(c("Save As"), 1)),
        k(
            "under the default name",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k("saved", Step::WaitGone(c("PCB1.PcbDoc (not saved)"))),
        k("settle", Step::Frames(10)),
    ]);
    steps
}
