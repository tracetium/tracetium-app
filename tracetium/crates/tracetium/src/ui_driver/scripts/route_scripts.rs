//! The ui-script of the Route menu.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "fanout" => Some(fanout(arg)),
        _ => None,
    }
}

/// The commands say what to select first. Then R1 of the sample board loses its connection (a track and a via), Undo
/// brings it back and Redo takes it again, both pads get a stub with a via, and the board is saved: install_test counts
/// the tracks and vias of the file. Both commands are also taken from the right-click menu of the selected part: the
/// connection that a second Undo brought back is removed from there, and Fanout… opens from there and is left by Esc.
fn fanout(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let pcb = c("Demo.PcbDoc");
    let escape = || {
        let key = Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
        k("Escape", key)
    };
    let route = || k("Route", Step::Click(c("Route")));
    let edit = |label: &str| {
        [
            k("Edit", Step::Click(c("Edit"))),
            k(label, Step::Click(c(label))),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = vec![
        route(),
        k(
            "no board: Fanout is disabled",
            Step::WaitEnabled(c("Fanout…"), false),
        ),
        escape(),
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
        route(),
        k(
            "nothing selected: Fanout is disabled",
            Step::WaitEnabled(c("Fanout…"), false),
        ),
        escape(),
        k(
            "click R1 between its pads",
            Step::ClickWorld(pcb.clone(), 600.0, 600.0),
        ),
        k("R1 is selected", Step::WaitSelected(pcb.clone(), 1)),
        route(),
        k("Route › Un-Route", Step::ClickContains(c("Un-Route"))),
        k("Un-Route › Component", Step::Click(c("Component"))),
        k(
            "Messages: what was removed",
            Step::WaitContains(c("Un-Route Component: 1 track and 1 via removed")),
        ),
    ];
    v.extend(edit("Undo Un-Route Component  Ctrl+Z"));
    v.extend(edit("Redo Un-Route Component  Ctrl+Y"));
    v.extend(edit("Undo Un-Route Component  Ctrl+Z"));
    let part = |entry: &str| {
        [
            k(
                "click R1 between its pads",
                Step::ClickWorld(pcb.clone(), 600.0, 600.0),
            ),
            k("R1 is selected", Step::WaitSelected(pcb.clone(), 1)),
            k(
                "right-click R1",
                Step::RightClickWorld(pcb.clone(), 600.0, 600.0),
            ),
            k(
                "right-click › Component Actions",
                Step::Click(c("Component Actions ⏵")),
            ),
            k(entry, Step::Click(c(entry))),
            k("settle", Step::Frames(5)),
        ]
    };
    v.extend(part("Un-Route Component"));
    v.extend(part("Fanout…"));
    v.extend([
        k(
            "the window opened from the right-click menu",
            Step::WaitLabel(c("Fan Out 2 Pads"), 1),
        ),
        escape(),
        k("Esc closes it", Step::WaitGone(c("Fan Out 2 Pads"))),
    ]);
    v.extend([
        k(
            "click R1 between its pads",
            Step::ClickWorld(pcb.clone(), 600.0, 600.0),
        ),
        k("R1 is selected", Step::WaitSelected(pcb.clone(), 1)),
        route(),
        k("Route › Fanout…", Step::Click(c("Fanout…"))),
        k(
            "both pads have a place",
            Step::WaitLabel(c("Fan Out 2 Pads"), 1),
        ),
        k("Direction › Alternate", Step::Click(c("Alternate"))),
        k("Direction › Out", Step::Click(c("Out"))),
        k("planned again", Step::WaitLabel(c("Fan Out 2 Pads"), 1)),
        k("Fan Out 2 Pads", Step::Click(c("Fan Out 2 Pads"))),
        k("the window is closed", Step::WaitGone(c("Fan Out 2 Pads"))),
        k(
            "Messages: the pads and the pour around the vias",
            Step::WaitContains(c("Fanout: 2 pads fanned out, 1 polygon poured again")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Fanout",
            Step::WaitLabel(c("Undo Fanout  Ctrl+Z"), 1),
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
