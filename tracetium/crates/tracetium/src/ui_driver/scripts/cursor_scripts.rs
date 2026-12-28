//! The ui-script of the data at the pointer on a board (QUEUE Q-495).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "cursorinfo" => Some(cursor_info(arg)),
        _ => None,
    }
}

/// File › Open Project by Path… the sample, Demo.PcbDoc: a click on the free track selects it; Shift+H opens the panel,
/// which names the track and counts from the click; over R1 it names the part, and the track stays selected; View ›
/// Highlight Net Under Cursor on; Shift+H closes the panel; the switch goes back off.
fn cursor_info(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let shift_h = |what: &str| k(what, Step::Key(egui::Key::H, egui::Modifiers::SHIFT));
    let highlight = || {
        [
            k("View", Step::Click(c("View"))),
            k(
                "View › Highlight Net Under Cursor",
                Step::Click(c("Highlight Net Under Cursor")),
            ),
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
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "board: click the free track",
            Step::ClickWorld(pcb.clone(), 815.0, 600.0),
        ),
        k("one object selected", Step::WaitSelected(pcb.clone(), 1)),
        shift_h("Shift+H opens the panel"),
        k(
            "the panel names the track",
            Step::WaitPrefix(c("Track width ")),
        ),
        k(
            "the panel counts from the click",
            Step::WaitLabel(c("dX 0.000 mm  dY 0.000 mm from the last click"), 1),
        ),
    ];
    v.extend(highlight());
    v.extend([
        k(
            "board: the pointer over R1",
            Step::HoverWorld(pcb.clone(), 600.0, 600.0),
        ),
        k(
            "the panel names the part",
            Step::WaitPrefix(c("Component R1")),
        ),
        k("the track is still selected", Step::WaitSelected(pcb, 1)),
        shift_h("Shift+H closes the panel"),
        k("the panel is gone", Step::WaitGone(c("Component R1 – 10k"))),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(highlight());
    v
}
