//! The ui-script of Design › Copy Room Layout.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "copyroom" => Some(copy_room(arg)),
        _ => None,
    }
}

/// The sample board Channels has three channels, the first one with two tracks and a via. The window lists the parts
/// of both others, the copy is one undo step, and install_test counts the tracks and vias in the saved file.
fn copy_room(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let project = std::path::Path::new(arg)
        .with_file_name("Channels")
        .join("Channels.PrjPcb");
    let pcb = c("Channels.PcbDoc");
    const COPY: &str = "Copy Room Layout…";
    let menu = |title: &str, item: &str| {
        [
            k(title, Step::Click(c(title))),
            k(item, Step::Click(c(item))),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = menu("File", "Open Project by Path…").to_vec();
    v.extend([
        k("Open Project › path field", Step::ClickTextInput),
        k(
            "Open Project › type the path",
            Step::Type(project.to_string_lossy().into_owned()),
        ),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects › double-click Channels.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Channels.PcbDoc tab open", Step::WaitTab(pcb)),
        k("settle (view fitted)", Step::Frames(10)),
    ]);
    v.extend(menu("Design", COPY));
    v.extend([
        k(
            "both targets are listed",
            Step::WaitLabel(c("2 parts arranged"), 2),
        ),
        k(
            "their tracks and vias are counted",
            Step::WaitLabel(c("Tracks and vias: 3 copied"), 2),
        ),
        k("Copy to 2 Channels", Step::Click(c("Copy to 2 Channels"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Copy to 2 Channels")),
        ),
    ]);
    v.extend(menu("Edit", "Undo Copy Room Layout  Ctrl+Z"));
    v.extend(menu("Edit", "Redo Copy Room Layout  Ctrl+Y"));
    v.extend(menu("File", "Save  Ctrl+S"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "Escape",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v
}
