//! The ui-scripts of Edit › Select › Connected Copper (QUEUE Q-371, parity P-pcb-0003) and Physical Connection
//! (+ Single Layer; QUEUE Q-372, parity P-pcb-0004); a module of its own for the G23
//! size ceiling of ui_driver.rs, G22 module split.
use super::super::*;

/// QUEUE Q-371: File › Open Project by Path… the sample, Demo.PcbDoc; Edit › Select › Connected Copper – the prompt
/// is in Messages; a click on the free track at (815, 600) mil selects the 3 object(s) of its copper piece
/// (Messages names the count); Esc ends the command – the same click then selects the one track as always and
/// right-click › Select Connected Copper grows that selection to the piece (3), a click selects 1 again; Ctrl+H on
/// the hovered board starts it again, a click on the pad of a part at (630, 600) mil selects the pad with the copper
/// it reaches (3), not the part; a click on free board clears the selection, the same click selects it again;
/// Shift+click on the free pad P1 adds its copper (4).
/// QUEUE Q-394: while the command waits the status bar says so (name · what to click · how it ends) and has the
/// switch "Add to the selection: off  (Shift+click)"; a click on the switch turns it on, a click on the free pad P1
/// adds its copper (4 selected, Messages names the total); a click on it turns it off – the same click selects the
/// pad alone (1); Esc – the idle hint is back in the status bar; Shift+F – the status bar says that Find Similar
/// Objects waits for a click; Esc.
pub(super) fn select_connected_copper(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let esc = |name: &str| k(name, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let (t1, p2, p3) = ((815.0, 600.0), (630.0, 600.0), (251.9685, 322.8346));
    let wait =
        c("Select Connected Copper · choose an object on signal layers · Esc / right-click ends");
    let add = |state: &str| format!("Add to the selection: {state}  (Shift+click)");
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
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Select", Step::ClickContains(c("Select ⏵"))),
        k(
            "Edit › Select › Connected Copper",
            Step::Click(c("Connected Copper  Ctrl+H")),
        ),
        k(
            "Messages: the command waits for a click on copper",
            Step::WaitPrefix(c(
                "Select Connected Copper: choose an object on signal layers",
            )),
        ),
        k(
            "status bar: the command waits for a click (Q-394)",
            Step::WaitLabel(wait, 1),
        ),
        k(
            "status bar: the switch Add to the selection is off",
            Step::WaitLabel(add("off"), 1),
        ),
        k(
            "board: click the free track",
            Step::ClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "Messages: the copper piece of the track is selected",
            Step::WaitPrefix(c("Select Connected Copper: 3 object(s) selected")),
        ),
        k(
            "board: 3 object(s) selected",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        esc("Esc ends the command"),
        k("settle", Step::Frames(3)),
        k(
            "board: the same click is a plain click again",
            Step::ClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "board: 1 object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "board: right-click the selected track",
            Step::RightClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "right-click › Select Connected Copper",
            Step::Click(c("Select Connected Copper")),
        ),
        k(
            "board: its copper piece joined the selection (3)",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        k(
            "board: a plain click selects the track alone again",
            Step::ClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "board: 1 object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "pointer on the pad of a part",
            Step::HoverWorld(pcb.clone(), p2.0, p2.1),
        ),
        k(
            "Ctrl+H (Select Connected Copper)",
            Step::Key(egui::Key::H, egui::Modifiers::COMMAND),
        ),
        k("settle", Step::Frames(3)),
        k(
            "board: click the pad of the part",
            Step::ClickWorld(pcb.clone(), p2.0, p2.1),
        ),
        k(
            "board: 3 object(s) selected",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        k(
            "board: a click on the free board",
            Step::ClickWorld(pcb.clone(), 40.0, 40.0),
        ),
        k(
            "board: nothing selected, the command goes on (Q-394)",
            Step::WaitSelected(pcb.clone(), 0),
        ),
        k(
            "board: click the pad of the part again",
            Step::ClickWorld(pcb.clone(), p2.0, p2.1),
        ),
        k(
            "board: 3 object(s) selected",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        k(
            "board: Shift+click the free pad P1",
            Step::ClickWorldMods(pcb.clone(), p3.0, p3.1, egui::Modifiers::SHIFT),
        ),
        k(
            "board: its copper joined the selection (4)",
            Step::WaitSelected(pcb.clone(), 4),
        ),
        k(
            "board: click the pad of the part once more",
            Step::ClickWorld(pcb.clone(), p2.0, p2.1),
        ),
        k(
            "board: the click starts a new selection (3)",
            Step::WaitSelected(pcb.clone(), 3),
        ),
        k(
            "status bar › Add to the selection (Q-394)",
            Step::Click(add("off")),
        ),
        k(
            "status bar: Add to the selection is on",
            Step::WaitLabel(add("on"), 1),
        ),
        k(
            "board: click the free pad P1",
            Step::ClickWorld(pcb.clone(), p3.0, p3.1),
        ),
        k(
            "Messages: its copper was added, 4 in the selection",
            Step::WaitContains(c("added – 4 object(s) in the selection now")),
        ),
        k(
            "board: 4 object(s) selected",
            Step::WaitSelected(pcb.clone(), 4),
        ),
        k(
            "status bar › Add to the selection again: each click starts a new selection",
            Step::Click(add("on")),
        ),
        k(
            "status bar: Add to the selection is off",
            Step::WaitLabel(add("off"), 1),
        ),
        k(
            "board: click the free pad P1 again",
            Step::ClickWorld(pcb.clone(), p3.0, p3.1),
        ),
        k(
            "board: 1 object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        esc("Esc ends the command"),
        k(
            "status bar: the idle hint is back",
            Step::WaitLabel(
                c("Select · drag moves · Space rotates · L flips while dragging"),
                1,
            ),
        ),
        k(
            "Shift+F (Find Similar Objects)",
            Step::Key(egui::Key::F, egui::Modifiers::SHIFT),
        ),
        k(
            "status bar: Find Similar Objects waits for a click (Q-394)",
            Step::WaitLabel(
                c("Find Similar Objects · click the reference object · Esc / right-click cancels"),
                1,
            ),
        ),
        esc("Esc cancels it"),
    ])
}

/// QUEUE Q-372 (parity P-pcb-0004): File › Open Project by Path… the sample, Demo.PcbDoc; Edit › Select › Physical
/// Connection – the prompt is in Messages; a click on the free track at (815, 600) mil selects the routing between
/// the pad of R1 and the end of the connection: the track and its via (2), the pad is not selected; Esc; Edit ›
/// Select › Physical Connection Single Layer – the same click selects the track alone (the via ends the layer);
/// Esc; right-click on the selected track › Select Physical Connection adds the via again (2).
pub(super) fn select_physical_connection(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let esc = |name: &str| k(name, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let t1 = (815.0, 600.0);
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
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Select", Step::ClickContains(c("Select ⏵"))),
        k(
            "Edit › Select › Physical Connection",
            Step::Click(c("Physical Connection")),
        ),
        k(
            "Messages: the command waits for a click on routing",
            Step::WaitPrefix(c("Select Physical Connection: click a track, arc or via")),
        ),
        k(
            "board: click the free track",
            Step::ClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "Messages: the track and its via are selected",
            Step::WaitPrefix(c("Select Physical Connection: 2 object(s) selected")),
        ),
        k(
            "board: 2 object(s) selected",
            Step::WaitSelected(pcb.clone(), 2),
        ),
        esc("Esc ends the command"),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Select", Step::ClickContains(c("Select ⏵"))),
        k(
            "Edit › Select › Physical Connection Single Layer",
            Step::Click(c("Physical Connection Single Layer")),
        ),
        k(
            "Messages: the command waits for a click on a track",
            Step::WaitPrefix(c(
                "Select Physical Connection Single Layer: click a track or arc",
            )),
        ),
        k(
            "board: click the free track",
            Step::ClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "Messages: the track alone – the via ends the layer",
            Step::WaitPrefix(c(
                "Select Physical Connection Single Layer: 1 object(s) selected",
            )),
        ),
        k(
            "board: 1 object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        esc("Esc ends the command"),
        k("settle", Step::Frames(3)),
        k(
            "board: right-click the selected track",
            Step::RightClickWorld(pcb.clone(), t1.0, t1.1),
        ),
        k(
            "right-click › Select Physical Connection",
            Step::Click(c("Select Physical Connection")),
        ),
        k(
            "board: the via joined the selection (2)",
            Step::WaitSelected(pcb.clone(), 2),
        ),
    ])
}

/// QUEUE Q-398: File › Open Project by Path… the sample, Demo.PcbDoc; Tools › Component Placement › Arrange Within
/// Rectangle is disabled with nothing selected. Edit › Select › All, the command, two clicks at (1300, 700) and
/// (800, 1000) mil: Messages names 2 components, Edit shows the one undo step; Undo, Redo. Right-click on R1 ›
/// Component Actions › Arrange Within Rectangle with a rectangle of 20 × 20 mil at (200, 500): enlarged, said in
/// Messages; Undo takes it back. File › Save (the install tests read the places of R1 and MH1 from the file).
pub(super) fn arrange_within_rectangle(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let name = "Arrange Within Rectangle";
    let menu = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › Component Placement",
                Step::Click(c("Component Placement ⏵")),
            ),
        ]
    };
    let edit = |item: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {item}"), Step::ClickContains(c(item))),
            k("settle", Step::Frames(3)),
        ]
    };
    let corner = |x: f64, y: f64| {
        k(
            &format!("board: click the corner ({x}, {y}) mil"),
            Step::ClickWorld(pcb.clone(), x, y),
        )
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
    ];
    v.extend(menu());
    v.extend([
        k(
            "disabled with nothing selected",
            Step::WaitEnabled(c(name), false),
        ),
        k(
            "close the submenu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Select", Step::ClickContains(c("Select ⏵"))),
        k("Edit › Select › All", Step::Click(c("All  Ctrl+A"))),
    ]);
    v.extend(menu());
    v.extend([
        k(
            "Tools › Component Placement › Arrange Within Rectangle",
            Step::Click(c(name)),
        ),
        k(
            "the tool waits for a corner",
            Step::WaitTool(c("BoardArrange")),
        ),
        corner(1300.0, 700.0),
        k(
            "the first corner is set",
            Step::WaitTool(c("BoardArrange(Some")),
        ),
        corner(800.0, 1000.0),
        k("select tool", Step::WaitTool(c("None"))),
        k(
            "Messages: two components arranged",
            Step::WaitPrefix(c("Arrange Within Rectangle: 2 component(s) in")),
        ),
    ]);
    v.extend(edit("Undo Arrange Within Rectangle"));
    v.extend(edit("Redo Arrange Within Rectangle"));
    v.extend([
        k(
            "board: click R1 at its new place",
            Step::ClickWorld(pcb.clone(), 820.0, 980.0),
        ),
        k("board: R1 selected", Step::WaitSelected(pcb.clone(), 1)),
        k(
            "board: right-click R1",
            Step::RightClickWorld(pcb.clone(), 820.0, 980.0),
        ),
        k(
            "right-click › Component Actions",
            Step::Click(c("Component Actions ⏵")),
        ),
        k(
            "right-click › Component Actions › Arrange Within Rectangle",
            Step::Click(c(name)),
        ),
        corner(200.0, 520.0),
        corner(220.0, 500.0),
        k(
            "Messages: the rectangle was too small and was enlarged",
            Step::WaitContains(c("was enlarged from its upper-left corner")),
        ),
    ]);
    v.extend(edit("Undo Arrange Within Rectangle"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
        k("File (again)", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// QUEUE Q-397: File › Open Project by Path… the sample, Demo.PcbDoc; at (1000, 600) mil a via lies on the end of a
/// free track – a click opens the pick list with one row each, Esc closes it and nothing is selected; the same click,
/// row Via: one object selected; a click on the track away from the via selects it without a list; Tools › PCB
/// Preferences › Pick List For Overlapping Objects off: the click at the via takes one object at once; the preference
/// goes back on (it is kept with the settings). The string R1 dragged onto the free track is dragged off it again by a
/// press where both lie, and the track is still there.
pub(super) fn pick_list(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let title = c("Choose an object");
    let at_via = |what: &str| k(what, Step::ClickWorld(pcb.clone(), 1000.0, 600.0));
    let selected = |n: usize| {
        (
            format!("board: {n} object(s) selected"),
            Step::WaitSelected(pcb.clone(), n),
        )
    };
    let preference = || {
        [
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › PCB Preferences",
                Step::ClickContains(c("PCB Preferences")),
            ),
            k(
                "PCB Preferences › Pick List For Overlapping Objects",
                Step::Click(c("Pick List For Overlapping Objects")),
            ),
            k(
                "Esc closes the menu",
                Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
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
        at_via("board: click the via on the end of a track"),
        k("the pick list is open", Step::WaitLabel(title.clone(), 1)),
        k(
            "Esc closes the list",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("the pick list is closed", Step::WaitGone(title.clone())),
        selected(0),
        k("settle (no double-click)", Step::Frames(40)),
        at_via("board: the same click again"),
        k("the pick list is open", Step::WaitLabel(title.clone(), 1)),
        k("pick list › the via", Step::ClickContains(c("Via "))),
        k("the pick list is closed", Step::WaitGone(title.clone())),
        selected(1),
        k("settle (no double-click)", Step::Frames(40)),
        k(
            "board: click the free track away from the via",
            Step::ClickWorld(pcb.clone(), 815.0, 600.0),
        ),
        k("no list for one object", Step::WaitGone(title.clone())),
        selected(1),
    ];
    v.extend(preference());
    v.extend([
        at_via("board: click the via with the list switched off"),
        k("no list", Step::WaitGone(title)),
        selected(1),
    ]);
    v.extend(preference());
    // the string R1 across the free track: a press where both lie drags the string, the track stays under the pointer
    v.extend([
        k("settle (no double-click)", Step::Frames(40)),
        k(
            "board: drag the string R1 onto the free track",
            Step::DragWorld(pcb.clone(), (620.0, 655.0), (830.0, 600.0)),
        ),
        k("settle (no double-click)", Step::Frames(40)),
        k(
            "board: drag the string off the track",
            Step::DragWorld(pcb.clone(), (830.0, 600.0), (830.0, 750.0)),
        ),
        k("settle (no double-click)", Step::Frames(40)),
        k(
            "board: click the free track where the string was",
            Step::ClickWorld(pcb.clone(), 830.0, 600.0),
        ),
        selected(1),
        k("Properties shows Track", Step::WaitLabel(c("Track"), 1)),
    ]);
    Some(v)
}
