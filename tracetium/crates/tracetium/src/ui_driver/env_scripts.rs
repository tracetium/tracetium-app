//! The ui-script of File › Recent Documents and the All Recent window (QUEUE Q-343, parity P-env-0148); a module of its own for the
//! G23 size ceiling of ui_driver.rs, G22 module split.
use super::*;

/// QUEUE Q-343: File › Open Project by Path… the sample, Child.SchDoc opened from the Projects panel, closed with
/// File › Close (Ctrl+F4), then File › Recent Documents › <full path of Child.SchDoc> opens its tab again in the open
/// project. Own config folder (install_steps.json `config_dir`): the install tests read `recent_documents.txt` there
/// (Child.SchDoc first, with Demo.PrjPcb as its project).
/// Step 2/2: File › All Recent Documents and Projects… › row Child.SchDoc › Remove from List – the row goes, the
/// project row stays, and File › Recent Documents shows `(none)`; the install tests read that the stored list no
/// longer names Child.SchDoc while recent_projects.txt still names Demo.PrjPcb.
pub(super) fn recent_docs(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let child = c("Child.SchDoc");
    let p = std::path::Path::new(arg);
    let dir = if p.is_dir() { p } else { p.parent()? };
    let row = tr_ui::recent::canonical(&dir.join("Child.SchDoc"))
        .display()
        .to_string();
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k(
            "Open Project › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k("File › Close  Ctrl+F4", Step::Click(c("Close  Ctrl+F4"))),
        k("Child.SchDoc tab closed", Step::WaitTabGone(child.clone())),
        k("File", Step::Click(c("File"))),
        k(
            "File › Recent Documents",
            Step::ClickContains(c("Recent Documents")),
        ),
        k("Recent Documents › Child.SchDoc row", Step::Click(row)),
        k("Child.SchDoc tab open again", Step::WaitTab(child)),
        k("settle", Step::Frames(5)),
        // Q-343 step 2/2: the All Recent window removes the entry from the stored list
        k("File", Step::Click(c("File"))),
        k(
            "File › All Recent Documents and Projects…",
            Step::Click(c("All Recent Documents and Projects…")),
        ),
        k(
            "All Recent › Child.SchDoc row",
            Step::Click(c("Recent entry Child.SchDoc")),
        ),
        k(
            "All Recent › Remove from List",
            Step::Click(c("Remove from List")),
        ),
        k(
            "Child.SchDoc row gone",
            Step::WaitGone(c("Recent entry Child.SchDoc")),
        ),
        k(
            "Demo.PrjPcb row stays",
            Step::WaitLabel(c("Recent entry Demo.PrjPcb"), 1),
        ),
        k(
            "Esc closes All Recent",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Recent Documents",
            Step::ClickContains(c("Recent Documents")),
        ),
        k(
            "Recent Documents shows (none)",
            Step::WaitLabel(c("(none)"), 1),
        ),
        k(
            "Esc closes the menu",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
    ])
}
