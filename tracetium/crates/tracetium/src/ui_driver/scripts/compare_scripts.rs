//! The ui-script of Project › Compare Versions… (QUEUE Q-505).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "comparever" => compare_versions(arg),
        _ => None,
    }
}

/// QUEUE Q-505: Demo.PcbDoc, R1 nudged; Project › Compare Versions… offers the board in the editor against its saved
/// file, Compare lists one change; a click on it zooms onto R1; Old, New and Both show the versions; Export Report…
/// writes the page, and the board still waits to be saved. The install tests read the page.
fn compare_versions(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PcbDoc",
            Step::WaitLabel(pcb.clone(), 1),
        ),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click R1 by its pad 1 (570,600) mil",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Ctrl+Right nudges R1 one grid step",
            Step::Key(egui::Key::ArrowRight, egui::Modifiers::COMMAND),
        ),
        k("settle", Step::Frames(5)),
        k("Project", Step::Click(c("Project"))),
        k(
            "Project › Compare Versions…",
            Step::Click(c("Compare Versions…")),
        ),
        k(
            "the open board is offered as the new version",
            Step::WaitLabel(c("Demo.PcbDoc as it is in the editor"), 1),
        ),
        k("Compare", Step::Click(c("Compare"))),
        k(
            "one difference",
            Step::WaitLabel(c("1 difference (1 changed)"), 1),
        ),
        k("settle (picture drawn)", Step::Frames(10)),
        k(
            "click the R1 moved row (zooms onto R1)",
            Step::ClickContains(c("R1 moved")),
        ),
        k(
            "what is known about it",
            Step::WaitLabel(c("Changed: Component R1"), 1),
        ),
        k("only the old version", Step::Click(c("Old"))),
        k("settle", Step::Frames(5)),
        k("only the new version", Step::Click(c("New"))),
        k("settle", Step::Frames(5)),
        k("both versions", Step::Click(c("Both"))),
        k("Fit", Step::Click(c("Fit"))),
        k("settle", Step::Frames(5)),
        k("Export Report…", Step::Click(c("Export Report…"))),
        k(
            "the toast says that the page is written",
            Step::WaitContains(c("Version Comparison written")),
        ),
        k(
            "Escape closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "the window closed",
            Step::WaitGone(c("1 difference (1 changed)")),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is still on: nothing was saved",
            Step::WaitEnabled(c("Save  Ctrl+S"), true),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
    ])
}
