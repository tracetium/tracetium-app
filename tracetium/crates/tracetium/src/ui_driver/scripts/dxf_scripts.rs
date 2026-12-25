//! The ui-script of File › Import › DXF….
use super::*;
use tr_ui::import_dxf::LABEL;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "importdxf" => import_dxf(arg),
        _ => None,
    }
}

/// Without a board the command is off; on Demo.PcbDoc the drawing `drawing.dxf` beside the project (written by the
/// install test: an outline of 50 × 40 mm with a hole, a line, an arc, a text, a block) gives the board shape and three
/// objects; Undo and Redo take it as one step; File › Save (the install test looks into the saved board).
fn import_dxf(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |what: &str, s: Step| (c(what), s);
    let key = |what: &str, key: egui::Key, m| (c(what), Step::Key(key, m));
    let project = std::path::absolute(arg).ok()?;
    let drawing = project.with_file_name("drawing.dxf");
    let pcb = c("Demo.PcbDoc");
    let menu = |what: &str| {
        vec![
            k(what, Step::Click(c("File"))),
            k("File › Import", Step::Click(c("Import ⏵"))),
        ]
    };
    let mut s = menu("File (no project)");
    s.extend([
        k(
            "File › Import › DXF… is off without a board",
            Step::WaitEnabled(c("DXF…"), false),
        ),
        key("close the menu", egui::Key::Escape, egui::Modifiers::NONE),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("project open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("board open", Step::WaitTab(pcb.clone())),
        k("settle", Step::Frames(10)),
    ]);
    s.extend(menu("File (board in front)"));
    s.extend([
        k("File › Import › DXF…", Step::Click(c("DXF…"))),
        k("the window: path field", Step::ClickTextInput),
        k(
            "the window: type the path",
            Step::Type(drawing.to_string_lossy().into_owned()),
        ),
        k("the window: Read", Step::Click(c("Read"))),
        k(
            "the size on the board",
            Step::WaitLabel(c("Size on the board: 50.00 × 48.00 mm"), 1),
        ),
        k(
            "what is imported",
            Step::WaitContains(c(
                "Imports the board shape with 1 board cutout, 1 line, 1 arc, 1 text.",
            )),
        ),
        k(
            "what is not",
            Step::WaitLabel(c("Not imported: blocks: 1."), 1),
        ),
        k("the window: Import", Step::Click(c("Import"))),
        k(
            "three new objects selected",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        k(
            "Messages name what came",
            Step::WaitContains(format!("{LABEL}: the board shape with 1 board cutout")),
        ),
        key("Undo", egui::Key::Z, egui::Modifiers::COMMAND),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one step was undone",
            Step::WaitLabel(format!("Redo {LABEL}  Ctrl+Y"), 1),
        ),
        key("close the menu", egui::Key::Escape, egui::Modifiers::NONE),
        key("Redo", egui::Key::Y, egui::Modifiers::COMMAND),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k("saved", Step::WaitEnabled(c("Save  Ctrl+S"), false)),
        key("close the menu", egui::Key::Escape, egui::Modifiers::NONE),
    ]);
    Some(s)
}
