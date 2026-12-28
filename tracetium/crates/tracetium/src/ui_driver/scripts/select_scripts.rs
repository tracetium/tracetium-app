//! The ui-script of Edit › Select and Edit › Deselect on a board (Q-373, Q-385) on the sample board.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "boardselect").then(|| select_and_deselect(arg))
}

const BOARD: &str = "Demo.PcbDoc";

fn k(what: &str, s: Step) -> (String, Step) {
    (c(what), s)
}

fn key(key: egui::Key) -> Step {
    Step::Key(key, egui::Modifiers::NONE)
}

fn edit(submenu: &str, item: &str) -> Vec<(String, Step)> {
    vec![
        k("Edit", Step::Click(c("Edit"))),
        k(
            &format!("Edit › {submenu}"),
            Step::Click(format!("{submenu} ⏵")),
        ),
        k(&format!("Edit › {submenu} › {item}"), Step::Click(c(item))),
    ]
}

fn selected(n: usize) -> (String, Step) {
    k(
        &format!("board: {n} object(s) selected"),
        Step::WaitSelected(c(BOARD), n),
    )
}

/// Every command of the two menus, each checked by the number of objects selected after it.
fn select_and_deselect(arg: &str) -> Vec<(String, Step)> {
    let track = (815.0, 600.0);
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(c(arg))),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c(BOARD), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(c(BOARD))),
        k("settle (board fitted)", Step::Frames(10)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Deselect", Step::Click(c("Deselect ⏵"))),
        k(
            "off with nothing selected",
            Step::WaitEnabled(c("Free Objects"), false),
        ),
        k("close the submenu (Escape)", key(egui::Key::Escape)),
        k("close the menu (Escape)", key(egui::Key::Escape)),
    ];
    // R1, MH1, the track and the four pads of the pair
    v.extend(edit("Select", "All on Layer"));
    v.push(k(
        "Messages: on Top Layer",
        Step::WaitPrefix(c("Select All on Layer: 7 object(s) selected on Top Layer")),
    ));
    v.push(selected(7));
    // the track, the via, five pads and the pour
    v.extend(edit("Select", "Free Objects"));
    v.push(selected(8));
    v.extend(edit("Select", "All Locked"));
    v.push(selected(0));
    // both pads of R1 and the through-hole pad
    v.extend(edit("Select", "Off Grid Pads"));
    v.push(selected(3));
    v.extend(edit("Select", "All  Ctrl+A"));
    v.extend(edit("Deselect", "Free Objects"));
    // R1 and MH1
    v.push(selected(2));
    v.extend(edit("Select", "Toggle Selection"));
    v.extend([
        k(
            "status bar: the command waits",
            Step::WaitContains(c("Toggle Selection · click an object")),
        ),
        k(
            "board: click the free track",
            Step::ClickWorld(c(BOARD), track.0, track.1),
        ),
        selected(3),
        k("Escape ends the command", key(egui::Key::Escape)),
        k("settle", Step::Frames(3)),
        k(
            "board: right-click the track",
            Step::RightClickWorld(c(BOARD), track.0, track.1),
        ),
        k("right-click › Deselect", Step::Click(c("Deselect ⏵"))),
        k(
            "right-click › Deselect › Outside Area",
            Step::Click(c("Outside Area")),
        ),
        k(
            "status bar: the area waits",
            Step::WaitContains(c("Deselect Outside Area · drag the rectangle")),
        ),
        // around R1 alone
        k(
            "board: drag the rectangle",
            Step::DragWorld(c(BOARD), (500.0, 700.0), (700.0, 500.0)),
        ),
        selected(1),
    ]);
    v.extend(edit("Deselect", "Inside Area"));
    v.extend([
        k("Escape ends the waiting area", key(egui::Key::Escape)),
        k("settle", Step::Frames(3)),
        selected(1),
    ]);
    v.extend(edit("Deselect", "All on Layer"));
    v.push(selected(0));
    v
}
