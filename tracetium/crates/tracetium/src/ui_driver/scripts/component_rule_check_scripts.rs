//! The ui-script of the Component Rule Check (QUEUE Q-508).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "comprulecheck" => Some(check_library(arg)),
        _ => None,
    }
}

/// QUEUE Q-508: File › Open Project by Path… the sample; the command is grey on a sheet; the footprint library in
/// front, Reports › Component Rule Check… finds the missing 3D body, a click on it opens the footprint, Export CSV
/// writes the list (the install tests read it), the check switched off empties the list, Esc closes the window.
fn check_library(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let escape = || Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
    let command = "Component Rule Check…";
    let finding = "the footprint has no 3D body";
    vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k("open a sheet", Step::DoubleClick(c("Top.SchDoc"), false)),
        k("the sheet opened", Step::WaitTab(c("Top.SchDoc"))),
        click("Reports", "Reports"),
        k("grey on a sheet", Step::WaitEnabled(c(command), false)),
        k("close the menu", escape()),
        k(
            "open the library",
            Step::DoubleClick(c("Sample.PcbLib"), false),
        ),
        k("the library opened", Step::WaitTab(c("Sample.PcbLib"))),
        click("Reports", "Reports"),
        click("Reports › Component Rule Check…", command),
        label("one finding", "1 footprint in Sample.PcbLib: 1 finding"),
        click("the finding", finding),
        k(
            "the footprint opened",
            Step::WaitTab(c("Sample.PcbLib|R0603")),
        ),
        click("Export CSV", "Export CSV"),
        k(
            "the file is named",
            Step::WaitContains(c("Component Rule Check - Sample.PcbLib.csv")),
        ),
        k("No 3D body off", Step::ClickNth(c("No 3D body"), 0)),
        label("it is counted as switched off", "1 more switched off"),
        k("the finding left the list", Step::WaitGone(c(finding))),
        label("the list is empty", "Nothing found."),
        k("Esc", escape()),
        k("the window is closed", Step::WaitGone(c("Export CSV"))),
        k("settle", Step::Frames(10)),
    ]
}
