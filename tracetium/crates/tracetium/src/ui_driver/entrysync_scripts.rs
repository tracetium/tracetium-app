//! The ui-script of Synchronize Sheet Entries and Ports (QUEUE Q-399); a module of its own for the G23 size ceiling
//! of ui_driver.rs, G22 module split.
use super::super::*;

/// QUEUE Q-399: File › Open Project by Path… the sample, Top.SchDoc; right-click the sheet symbol › Synchronize Sheet
/// Entries and Ports…: IN_POS and LIN_TX have no port, SIG has no sheet entry. All sheet entries › Add Ports, SIG ›
/// Add Sheet Entries: three links, nothing unmatched. The Design menu opens the same window again, Esc closes it;
/// File › Save All (the install tests read the new records in both sheets).
pub(super) fn synchronize(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let top = c("Top.SchDoc");
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let command = "Synchronize Sheet Entries and Ports…";
    Some(vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top.clone(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "right-click the sheet symbol",
            Step::RightClickWorld(top.clone(), 2000.0, 4600.0),
        ),
        click(
            "context menu › Synchronize Sheet Entries and Ports…",
            command,
        ),
        label("no port for the entries", "Unmatched Sheet Entries (Child)"),
        label("no entry for the port", "Unmatched Ports (Child.SchDoc)"),
        k(
            "Add Ports waits for a choice",
            Step::WaitEnabled(c("Add Ports"), false),
        ),
        click("tick all sheet entries", "All sheet entries"),
        k(
            "Add Ports can be used",
            Step::WaitEnabled(c("Add Ports"), true),
        ),
        click("Add Ports", "Add Ports"),
        label("two ports were added", "2 ports added to Child.SchDoc"),
        click("tick the port SIG", "SIG"),
        click("Add Sheet Entries", "Add Sheet Entries"),
        label("the entry was added", "1 sheet entry added to Top.SchDoc"),
        label("three links", "Links (3)"),
        label("no entry left", "Every sheet entry has its port"),
        label("no port left", "Every port has its sheet entry"),
        click("Close", "Close"),
        k(
            "the window is closed",
            Step::WaitGone(c("Every port has its sheet entry")),
        ),
        click("Design", "Design"),
        click("Design › Synchronize Sheet Entries and Ports…", command),
        label("the links are still there", "Links (3)"),
        k(
            "Esc closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("the window is closed", Step::WaitGone(c("Links (3)"))),
        click("File", "File"),
        click("File › Save All", "Save All"),
        k("settle", Step::Frames(10)),
    ])
}
