//! The ui-script of the automatic place of a designator in Properties (Q-137).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "textplace").then(|| text_place(arg))
}

/// R1 of the sample board: a click selects it, Properties › Designator Position goes from Manual to Right-Center, File
/// › Save. The install tests look for `NAMEAUTOPOSITION=8` in the saved board.
fn text_place(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    vec![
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
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "click R1 (600,600) mil",
            Step::ClickWorld(pcb, 600.0, 600.0),
        ),
        k(
            "Properties › Designator Position",
            Step::WaitLabel(c("Designator Position"), 1),
        ),
        k(
            "scroll to Designator Position",
            Step::ScrollTo(c("Designator Position")),
        ),
        k("settle (scrolled)", Step::Frames(5)),
        k("Designator Position (Manual)", Step::Click(c("Manual"))),
        k(
            "Designator Position › Right-Center",
            Step::Click(c("Right-Center")),
        ),
        k("settle (string placed)", Step::Frames(5)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Change Designator Position is offered",
            Step::WaitContains(c("Undo Change Designator Position")),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]
}
