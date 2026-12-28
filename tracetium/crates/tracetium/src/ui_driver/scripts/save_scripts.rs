//! The ui-script of saving after a delete (QUEUE Q-375); a module of its own for the G23 size ceiling of
//! ui_driver.rs, G22 module split.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "savedel" => save_delete(arg),
        "saveasname" => save_as_name(arg),
        "saverepair" => save_repairs(arg),
        _ => None,
    }
}

/// QUEUE Q-375 (S1 data loss, owner MCP session 2026-12-18): after a delete and File › Save, the next change and save
/// wrote the raw bytes of each object's neighbour (objects lost, deleted ones back, others doubled). Delete the port
/// SIG of Child.SchDoc (index 10 – the junction, note, No-ERC marker, directive and models come after it), save, drag
/// the No-ERC marker, save again; the install tests compare the saved records with an untouched sample.
pub(super) fn save_delete(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let child = c("Child.SchDoc");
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
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the port SIG (select)",
            Step::ClickWorld(child.clone(), 5300.0, 2000.0),
        ),
        k("Properties shows Port", Step::WaitLabel(c("Port"), 1)),
        k(
            "Delete removes the port",
            Step::Key(egui::Key::Delete, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save (port deleted)", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "sheet: click the No-ERC marker (select)",
            Step::ClickWorld(child.clone(), 7000.0, 2500.0),
        ),
        k("Properties shows No ERC", Step::WaitLabel(c("No ERC"), 1)),
        k(
            "sheet: drag the No-ERC marker 500 mil right",
            Step::DragWorld(child.clone(), (7000.0, 2500.0), (7500.0, 2500.0)),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save again (after the delete)",
            Step::Click(c("Save  Ctrl+S")),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after the second save",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ])
}

/// QUEUE Q-362 (owner MCP test 0.8.139): after File › Save As the open board already carries its new name – before
/// the fix the board model kept `Demo.PcbDoc` until a reopen, so the ODB++ job (named after the board) was still
/// `demo.tgz`. Demo.PcbDoc › File › Save As… Board2.PcbDoc, then File › Fabrication Outputs › ODB++ Files; the install
/// tests check that `Project Outputs for Demo/ODB/board2.tgz` exists and `demo.tgz` does not.
pub(super) fn save_as_name(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let board2 = dir.join("Board2.PcbDoc").to_string_lossy().to_string();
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
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb project"), 1),
        ),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k("File › Save As…", Step::Click(c("Save As…"))),
        k("Save As window", Step::WaitLabel(c("Save As"), 1)),
        k(
            "the prefilled file exists – refused",
            Step::WaitContains(c("already exists")),
        ),
        k("Save disabled", Step::WaitEnabled(c("Save"), false)),
        k("settle (window sized)", Step::Frames(10)),
        k("File name field", Step::ClickFieldRightOf(c("File name"))),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the field",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type Board2.PcbDoc", Step::Type(board2)),
        k("Save enabled", Step::WaitEnabled(c("Save"), true)),
        k("Save", Step::Click(c("Save"))),
        k("window closed", Step::WaitGone(c("Save As"))),
        k(
            "tab continues as Board2.PcbDoc",
            Step::WaitTab(c("Board2.PcbDoc")),
        ),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Fabrication Outputs",
            Step::ClickContains(c("Fabrication Outputs")),
        ),
        k(
            "File › Fabrication Outputs › ODB++ Files",
            Step::Click(c("ODB++ Files")),
        ),
        k(
            "Messages: ODB++ of Board2 written",
            Step::WaitPrefix(c("ODB++ Files Board2: 1 files")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

/// QUEUE Q-548: a board of an earlier version (its texts hold zeros as their second place, the patch of the step) is
/// opened and not edited. File › Save can be chosen, writes the file and has nothing left to do afterwards; the install
/// tests check that every text got its bytes back.
pub(super) fn save_repairs(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let save = c("Save  Ctrl+S");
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
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open, not modified", Step::WaitTab(pcb)),
        k("settle (view fitted)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save can be chosen without an edit",
            Step::WaitEnabled(save.clone(), true),
        ),
        k("File › Save", Step::Click(save.clone())),
        k(
            "Messages: the board was saved",
            Step::WaitPrefix(c("Saved ")),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(save, false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
    ])
}
