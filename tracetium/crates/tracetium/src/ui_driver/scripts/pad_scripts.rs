//! The ui-scripts of deleting a pad and a component on a board whose file lists its pads by record number.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "deletepad" => Some(delete_on_pad_lists(arg, "pad P1", 252.0, 323.0)),
        "deletepart" => Some(delete_on_pad_lists(arg, "component R1", 570.0, 600.0)),
        _ => None,
    }
}

/// The object `what` at `x`, `y` mil of the sample board PadLists is deleted, brought back with Undo, deleted again and
/// saved: install_test counts the pads and their entries in the file.
fn delete_on_pad_lists(arg: &str, what: &str, x: f64, y: f64) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let project = std::path::Path::new(arg)
        .with_file_name("PadLists")
        .join("PadLists.PrjPcb");
    let pcb = c("PadLists.PcbDoc");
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
            "Projects › double-click PadLists.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("PadLists.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(what, Step::ClickWorld(pcb, x, y)),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(menu("Edit", "Delete  Del"));
    v.extend(menu("Edit", "Undo Delete  Ctrl+Z"));
    v.extend(menu("Edit", "Redo Delete  Ctrl+Y"));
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
