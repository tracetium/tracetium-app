//! The ui-script of Tools › Via Stitching.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "stitch" => Some(via_stitching(arg)),
        _ => None,
    }
}

/// The sample board has GND copper on its bottom only: the command is off. A fill on the top around pad 1 of R1 takes
/// the net of that pad, and the vias go where both lie. They are counted first, placed, removed as a group, brought
/// back with Undo and saved: install_test counts them in the file.
fn via_stitching(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let pcb = c("Demo.PcbDoc");
    const ADD: &str = "Add Stitching Vias…";
    let escape = || {
        let key = Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
        k("Escape", key)
    };
    let menu = || {
        [
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › Via Stitching",
                Step::ClickContains(c("Via Stitching")),
            ),
        ]
    };
    let edit = |label: &str| {
        [
            k("Edit", Step::Click(c("Edit"))),
            k(label, Step::Click(c(label))),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = vec![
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
    ];
    v.extend(menu());
    v.extend([
        k(
            "copper on one layer only: the command is disabled",
            Step::WaitEnabled(c(ADD), false),
        ),
        escape(),
        escape(),
        k("Place", Step::Click(c("Place"))),
        k("Place › Fill", Step::Click(c("Fill  P, F"))),
        k(
            "first corner (250,570) mil",
            Step::ClickWorld(pcb.clone(), 250.0, 570.0),
        ),
        k(
            "opposite corner (595,1000) mil, around pad 1 of R1",
            Step::ClickWorld(pcb.clone(), 595.0, 1000.0),
        ),
        escape(),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Polygon Pours",
            Step::ClickContains(c("Polygon Pours")),
        ),
        k("Repour All", Step::Click(c("Repour All"))),
        k("settle", Step::Frames(20)),
    ]);
    v.extend(menu());
    v.extend([
        k(ADD, Step::Click(c(ADD))),
        k(
            "the vias are counted",
            Step::WaitLabel(c("Place 8 Vias"), 1),
        ),
        k("Place 8 Vias", Step::Click(c("Place 8 Vias"))),
        k("the window is closed", Step::WaitGone(c("Place 8 Vias"))),
    ]);
    v.extend(menu());
    v.extend([
        k(
            "Remove Stitching Vias",
            Step::Click(c("Remove Stitching Vias")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit("Undo Remove Stitching Vias  Ctrl+Z"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Add Stitching Vias",
            Step::WaitLabel(c("Undo Add Stitching Vias  Ctrl+Z"), 1),
        ),
        escape(),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        escape(),
        k("settle", Step::Frames(5)),
    ]);
    v
}
