//! ui-script of the interactive bill of materials (QUEUE Q-502).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "ibom" => Some(interactive_bom(arg)),
        _ => None,
    }
}

/// File › Open Project by Path… the sample, Project › Variants › Without R1, Reports › Interactive BOM (HTML).
/// install_test reads the page: its variants, the one shown first and the parts.
fn interactive_bom(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let item = "Interactive BOM (HTML)";
    vec![
        k("Reports", Step::Click(c("Reports"))),
        k(
            "without a board the command is there, but disabled",
            Step::WaitEnabled(c(item), false),
        ),
        k(
            "Esc closes the menu",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(c("Demo.PcbDoc"))),
        k("Project", Step::Click(c("Project"))),
        k("Project › Variants", Step::ClickContains(c("Variants"))),
        k(
            "Project › Variants › Without R1",
            Step::Click(c("Without R1")),
        ),
        k(
            "Messages: the current variant",
            Step::WaitLabel(c("Current variant: Without R1"), 1),
        ),
        k("Reports", Step::Click(c("Reports"))),
        k("Reports › Interactive BOM (HTML)", Step::Click(c(item))),
        k(
            "Messages: the page is written",
            Step::WaitPrefix(c("Interactive BOM Demo → ")),
        ),
        k(
            "the toast says so too",
            Step::WaitPrefix(c("Toast: Interactive BOM written · 1 file")),
        ),
    ]
}
