//! ui-scripts of the interactive router: keys and modes, shove, gloss, length tuning and pairs; a module of its own (G22
//! module split).
use super::*;

// R3 Tools › Interactive Length Tuning through real input: pick the sample track, move along it, click
pub(super) fn tune(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |k| Step::Key(k, egui::Modifiers::NONE);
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
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Interactive Length Tuning",
            Step::Click(c("Interactive Length Tuning")),
        ),
        k(
            "board: click the track (grab point)",
            Step::ClickWorld(pcb.clone(), 680.0, 600.0),
        ),
        k(
            "tool window shows the target",
            Step::WaitLabel(c("Target length (mm)"), 1),
        ),
        k(
            "board: move along the track",
            Step::HoverWorld(pcb.clone(), 980.0, 600.0),
        ),
        k(
            "status shows the meanders",
            Step::WaitContains(c(" meanders): ")),
        ),
        k(
            "board: click applies the meanders",
            Step::ClickWorld(pcb.clone(), 980.0, 600.0),
        ),
        k(
            "Messages: tuned length",
            Step::WaitPrefix(c("Interactive Length Tuning: Length")),
        ),
        k("Escape leaves the tool", key(egui::Key::Escape)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Length Tuning",
            Step::WaitLabel(c("Undo Interactive Length Tuning  Ctrl+Z"), 1),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// R3 Place › Interactive Differential Pair Routing through real input: pad P1 of pair DP, pointer, click
pub(super) fn pair(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |k| Step::Key(k, egui::Modifiers::NONE);
    // sample pads on the 0.1 mm grid: P1 (6.4, 8.2) mm; pointer 0.1 mm below the pair's centre line
    let mm = |v: f64| v / 0.0254;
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
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Differential Pair Routing",
            Step::Click(c("Interactive Differential Pair Routing")),
        ),
        k(
            "board: click pad P1 (pair DP)",
            Step::ClickWorld(pcb.clone(), mm(6.4), mm(8.2)),
        ),
        k(
            "board: pointer along the pair",
            Step::HoverWorld(pcb.clone(), mm(25.4), mm(7.3)),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "* drops a via pair, routing goes on on the bottom layer",
            Step::Type(c("*")),
        ),
        k(
            "board: pointer further on the bottom layer",
            Step::HoverWorld(pcb.clone(), mm(30.0), mm(7.3)),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "board: click fixes the pair (route ends)",
            Step::ClickWorld(pcb.clone(), mm(30.0), mm(7.3)),
        ),
        k("Escape leaves the tool", key(egui::Key::Escape)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Differential Pair Routing",
            Step::WaitLabel(c("Undo Interactive Differential Pair Routing  Ctrl+Z"), 1),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// owner click-test #2 item 1: Start closes (Ctrl+F4) and comes back (View › Home / Window › Home); documents
// open in the document area even with Start closed; Window › Close Document
pub(super) fn layout(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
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
        k("Start tab open", Step::WaitTab(c("Start"))),
        k(
            "Ctrl+F4 closes the Start tab",
            Step::Key(egui::Key::F4, egui::Modifiers::CTRL),
        ),
        k("Start tab gone", Step::WaitTabGone(c("Start"))),
        k(
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(c("Top.SchDoc"), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(c("Top.SchDoc"))),
        k(
            "Top.SchDoc in the document area (not in a panel)",
            Step::WaitLayoutOk,
        ),
        k("View", Step::Click(c("View"))),
        k("View › Home", Step::Click(c("Home"))),
        k("Start tab back", Step::WaitTab(c("Start"))),
        k(
            "Start page content shown",
            Step::WaitLabel(c("Open a Project…"), 1),
        ),
        k("layout still ok", Step::WaitLayoutOk),
        k("Window", Step::Click(c("Window"))),
        k(
            "Window › Close Document",
            Step::Click(c("Close Document  Ctrl+F4")),
        ),
        k("Start tab closed again", Step::WaitTabGone(c("Start"))),
        k("Top.SchDoc still open", Step::WaitTab(c("Top.SchDoc"))),
        k("Window", Step::Click(c("Window"))),
        k("Window › Home", Step::Click(c("Home"))),
        k("Start tab back (Window › Home)", Step::WaitTab(c("Start"))),
        k("layout ok at the end", Step::WaitLayoutOk),
        k("settle", Step::Frames(5)),
    ])
}

// brand item 4: Inspector routing panel while Place › Interactive Routing runs – MODE / CORNERS buttons and
// keys, the width typed there becomes the routed track's width, LENGTH counts the routed copper;
// the width is kept for the next start of the command, LENGTH starts again with every route
pub(super) fn routepanel(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let shift = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::SHIFT));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k("Inspector: ROUTING", Step::WaitLabel(c("ROUTING"), 1)),
        k("Inspector: MODE", Step::WaitLabel(c("MODE"), 1)),
        k("Inspector: CORNERS", Step::WaitLabel(c("CORNERS"), 1)),
        k("Inspector: LENGTH", Step::WaitLabel(c("LENGTH"), 1)),
        k(
            "Inspector: Clearance row",
            Step::WaitLabel(c("Clearance"), 1),
        ),
        k("Inspector › MODE › Push", Step::Click(c("Push"))),
        shift("Shift+R: next mode after Push", egui::Key::R),
        k(
            "Messages: mode HugNPush Obstacles (Push was active)",
            Step::WaitContains(c("Interactive Routing mode: HugNPush Obstacles")),
        ),
        shift("Shift+R: next mode after HugNPush", egui::Key::R),
        k(
            "Messages: mode Stop At First Obstacle",
            Step::WaitContains(c("Interactive Routing mode: Stop At First Obstacle")),
        ),
        shift(
            "Shift+R: next mode after Stop At First Obstacle",
            egui::Key::R,
        ),
        k(
            "Messages: mode Ignore Obstacles",
            Step::WaitContains(c("Interactive Routing mode: Ignore Obstacles")),
        ),
        k(
            "Inspector › MODE › Walkaround",
            Step::Click(c("Walkaround")),
        ),
        shift("Shift+Space: next corner style", egui::Key::Space),
        k(
            "Messages: corners 90°",
            Step::WaitContains(c("Interactive Routing corners: 90°")),
        ),
        k("Inspector › CORNERS › 45°", Step::Click(c("45°"))),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "Inspector › Width field (0.254 mm)",
            Step::ClickField(c("0.254 mm")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
    ];
    for _ in 0..8 {
        v.push(key("Backspace", egui::Key::Backspace));
    }
    v.extend([
        k("type 0.5mm", Step::Type(c("0.5mm"))),
        k("the field holds 0.5mm", Step::WaitLabel(c("0.5mm"), 1)),
        key("Enter", egui::Key::Enter),
        k("Width now 0.500 mm", Step::WaitLabel(c("0.500 mm"), 1)),
        k(
            "board: pointer 250 mil down",
            Step::HoverWorld(pcb.clone(), 570.0, 850.0),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "board: click fixes the segment",
            Step::ClickWorld(pcb.clone(), 570.0, 850.0),
        ),
        // 250 mil from the pad centre (the route starts at the pad centre, so ≈ 6.35–6.4 mm)
        k("Inspector: LENGTH 6.3… mm", Step::WaitPrefix(c("6.3"))),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k("Place (again)", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing (again)",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k("Width still 0.500 mm", Step::WaitLabel(c("0.500 mm"), 1)),
        k(
            "board: click the free pad 1 (another route starts)",
            Step::ClickWorld(pcb.clone(), 300.0, 900.0),
        ),
        k(
            "board: pointer 100 mil up",
            Step::HoverWorld(pcb.clone(), 300.0, 1000.0),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "board: click fixes the segment",
            Step::ClickWorld(pcb.clone(), 300.0, 1000.0),
        ),
        k(
            "Inspector: LENGTH of this route only, 2.5… mm",
            Step::WaitPrefix(c("2.5")),
        ),
        key("Backspace takes the segment back", egui::Key::Backspace),
        k("Use rule values", Step::Click(c("Use rule values"))),
        k("Width of the rule again", Step::WaitLabel(c("0.254 mm"), 1)),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Routing",
            Step::WaitLabel(c("Undo Interactive Routing  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "board: click the routed track",
            Step::ClickWorld(pcb.clone(), 570.0, 760.0),
        ),
        k(
            "Properties: track Width 0.5mm",
            Step::WaitLabel(c("0.5mm"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-042 step 4 (spec §3): dragging routed copper through the router. Two parallel free tracks are placed
// (Place › Line) and given the nets GND / SIG in Properties, a press-drag on the lower one slides it into the upper one: in Push mode (the default) the
// neighbour gives way – ONE undo step "Drag Track" for both, Undo / Redo –, with Tools › PCB Preferences ›
// Dragging › Stop At Obstacle the dragged track stops in front of the neighbour, which stays; saved. The tracks' places are read in
// Properties (X / Y of a clicked track); the install test checks the saved records.
pub(super) fn dragshove(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    // the board's snap grid is 0.1 mm: the tracks run from x = 26.7 mm to 38.1 mm at y = 27.9 / 28.7 mm
    // (width 0.254 mm, clearance 0.254 mm – 0.8 mm apart leaves 0.292 mm of slack)
    let mm = |v: f64| v / 0.0254;
    let (x0, x1, xm) = (mm(26.7), mm(38.1), mm(32.4));
    let edit_shows = |what: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            (format!("Edit shows {what}"), Step::WaitLabel(c(what), 1)),
            k(
                "close the menu (Escape)",
                Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
            ),
        ]
    };
    // a click on a track: one object selected, Properties shows its start Y (every check clicks another track
    // than the one before, or expects another value – a missed click cannot pass on the last selection)
    let track_at = |what: &str, y_click: f64, y_mm: &str| {
        vec![
            (
                format!("board: click {what}"),
                Step::ClickWorld(pcb.clone(), xm, mm(y_click)),
            ),
            (
                format!("{what}: one object selected"),
                Step::WaitSelected(pcb.clone(), 1),
            ),
            (
                format!("Properties: {what} starts at Y {y_mm}"),
                Step::WaitLabel(c(y_mm), 1),
            ),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
        k(
            "board: the lower track starts",
            Step::ClickWorld(pcb.clone(), x0, mm(27.9)),
        ),
        k(
            "board: the lower track ends",
            Step::ClickWorld(pcb.clone(), x1, mm(27.9)),
        ),
        k(
            "board: right-click ends the line",
            Step::RightClickWorld(pcb.clone(), x1, mm(27.9)),
        ),
        k(
            "board: the upper track starts 0.8 mm above",
            Step::ClickWorld(pcb.clone(), x0, mm(28.7)),
        ),
        k(
            "board: the upper track ends",
            Step::ClickWorld(pcb.clone(), x1, mm(28.7)),
        ),
        k(
            "board: right-click ends the line",
            Step::RightClickWorld(pcb.clone(), x1, mm(28.7)),
        ),
        key("Escape leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ];
    // the router drags copper of a net (copper without a net is an obstacle to it): the lower track joins
    // GND, the upper one SIG – Properties › Net
    for (what, y, y_mm, net) in [
        ("the lower track", 27.9, "27.9mm", "GND"),
        ("the upper track", 28.7, "28.7mm", "SIG"),
    ] {
        v.extend(track_at(what, y, y_mm));
        v.extend([
            (
                format!("Properties: Net of {what} (No Net)"),
                Step::Click(c("No Net")),
            ),
            (format!("Net list › {net}"), Step::Click(c(net))),
            k("settle", Step::Frames(3)),
        ]);
    }
    v.extend(edit_shows("Undo Change Track Net  Ctrl+Z"));
    // Push (the default): the lower track goes 0.6 mm up, the upper one gives way
    v.extend([
        k(
            "board: drag the lower track 0.6 mm up into the upper one",
            Step::DragWorld(pcb.clone(), (xm, mm(27.9)), (xm, mm(28.5))),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit_shows("Undo Drag Track  Ctrl+Z"));
    v.extend(track_at("the dragged track", 28.5, "28.5mm"));
    v.extend(track_at("the pushed track", 29.008, "29.008mm"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Drag Track",
            Step::Click(c("Undo Drag Track  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
    ]);
    // one undo step put BOTH tracks back
    v.extend(track_at("the lower track (after Undo)", 27.9, "27.9mm"));
    v.extend(track_at("the upper track (after Undo)", 28.7, "28.7mm"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Drag Track",
            Step::Click(c("Redo Drag Track  Ctrl+Y")),
        ),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(track_at(
        "the pushed track (after Redo)",
        29.008,
        "29.008mm",
    ));
    v.extend(track_at("the dragged track (after Redo)", 28.5, "28.5mm"));
    // Stop At Obstacle, from the start again: the dragged track stops one clearance in front of the
    // neighbour (28.7 − 0.254 − 0.254 = 28.192 mm), which stays where it is
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Drag Track (again)",
            Step::Click(c("Undo Drag Track  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › PCB Preferences",
            Step::ClickContains(c("PCB Preferences")),
        ),
        k(
            "PCB Preferences › Dragging",
            Step::ClickContains(c("Dragging")),
        ),
        k(
            "Dragging › Stop At Obstacle",
            Step::Click(c("Stop At Obstacle")),
        ),
        k("settle", Step::Frames(3)),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "board: drag the lower track 0.6 mm up again",
            Step::DragWorld(pcb.clone(), (xm, mm(27.9)), (xm, mm(28.5))),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit_shows("Undo Drag Track  Ctrl+Z"));
    v.extend(track_at("the neighbour (not pushed)", 28.7, "28.7mm"));
    v.extend(track_at(
        "the dragged track (stopped at the neighbour)",
        28.192,
        "28.192mm",
    ));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-051 phase 1 (spec §2): the conflict modes of Place › Interactive Routing. A free track is placed across
// the way (Place › Line, x = 750 mil), Tools › PCB Preferences › Interactive Routing takes Ignore Obstacles out
// of the Shift+R cycle; Shift+R then visits Push → HugNPush → Stop At First Obstacle → Walkaround. In Stop At
// First Obstacle the head ends in front of the track (heads-up display) and a click places it; in HugNPush the
// route goes around the track's end – the track stays. Saved; the install test checks the saved records.
pub(super) fn routemodes(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let shift = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::SHIFT));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
        k(
            "board: the crossing track starts",
            Step::ClickWorld(pcb.clone(), 750.0, 700.0),
        ),
        k(
            "board: the crossing track ends",
            Step::ClickWorld(pcb.clone(), 750.0, 1000.0),
        ),
        k(
            "board: right-click ends the line",
            Step::RightClickWorld(pcb.clone(), 750.0, 1000.0),
        ),
        key("Escape leaves Place › Line", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › PCB Preferences",
            Step::ClickContains(c("PCB Preferences")),
        ),
        k(
            "PCB Preferences › Interactive Routing",
            Step::ClickContains(c("Interactive Routing")),
        ),
        k(
            "Interactive Routing: the list of conflict modes",
            Step::WaitLabel(c("Conflict modes of Shift+R"), 1),
        ),
        k(
            "Interactive Routing › Ignore Obstacles off",
            Step::Click(c("Ignore Obstacles")),
        ),
        k("settle", Step::Frames(3)),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k("Inspector: MODE", Step::WaitLabel(c("MODE"), 1)),
        k(
            "Inspector: MODE › HugNPush",
            Step::WaitLabel(c("HugNPush"), 1),
        ),
        k("Inspector: MODE › Stop", Step::WaitLabel(c("Stop"), 1)),
        shift("Shift+R: Push", egui::Key::R),
        k(
            "Messages: mode Push",
            Step::WaitContains(c("Interactive Routing mode: Push (shove)")),
        ),
        shift("Shift+R: HugNPush", egui::Key::R),
        k(
            "Messages: mode HugNPush Obstacles",
            Step::WaitContains(c("Interactive Routing mode: HugNPush Obstacles")),
        ),
        shift("Shift+R: Stop At First Obstacle", egui::Key::R),
        k(
            "Messages: mode Stop At First Obstacle",
            Step::WaitContains(c("Interactive Routing mode: Stop At First Obstacle")),
        ),
        shift("Shift+R: Ignore Obstacles is skipped", egui::Key::R),
        k(
            "Messages: mode Walkaround (Ignore Obstacles is off in the preferences)",
            Step::WaitContains(c("Interactive Routing mode: Walkaround")),
        ),
        k("Inspector › MODE › Stop", Step::Click(c("Stop"))),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "board: click below the pad (first piece)",
            Step::ClickWorld(pcb.clone(), 570.0, 850.0),
        ),
        k(
            "board: pointer beyond the crossing track",
            Step::HoverWorld(pcb.clone(), 900.0, 850.0),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "heads-up display: stopped at the first obstacle",
            Step::WaitContains(c("Stopped at the first obstacle")),
        ),
        k(
            "board: click places the head up to the obstacle",
            Step::ClickWorld(pcb.clone(), 900.0, 850.0),
        ),
        k("settle", Step::Frames(5)),
        key("Escape ends the route", egui::Key::Escape),
        k("Inspector › MODE › HugNPush", Step::Click(c("HugNPush"))),
        k(
            "board: click the GND pad again (a second route)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k(
            "board: click above the first route",
            Step::ClickWorld(pcb.clone(), 650.0, 650.0),
        ),
        k(
            "board: pointer beyond the crossing track, level with its upper end",
            Step::HoverWorld(pcb.clone(), 900.0, 720.0),
        ),
        k("settle (preview)", Step::Frames(30)),
        k(
            "board: click places the route around the track's end",
            Step::ClickWorld(pcb.clone(), 900.0, 720.0),
        ),
        k("settle", Step::Frames(5)),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k(
            "board: click the crossing track (it is where it was placed)",
            Step::ClickWorld(pcb.clone(), 750.0, 950.0),
        ),
        k(
            "the crossing track: one object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "Properties: the crossing track still starts at Y 17.8 mm (0.1 mm grid)",
            Step::WaitLabel(c("17.8mm"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// Q-095 (Q-042 leftovers): the Route menu accelerators U, T / U, R / U, P / U, S; keys 3 / 4 pick the width /
// via size of the rules, Ctrl+W shows the clearance boundaries, a head stopped by a track names the rule
// that stops it; a SIG track and a locked track above it (Place › Line): a push stops at the locked track
// (lock mark, heads-up display); the centre handle of the selected SIG track breaks it (Edit › Undo Break
// Track), Space during that drag = vertex action Deform, again = Smooth (arcs at the corners), again = Keep 45°;
// the end handle of the selected SIG track moves that end (Edit › Undo Drag Track End) (Q-125). Saved.
pub(super) fn routekeys(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let ctrl = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::CTRL));
    let edit_shows = |what: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            (format!("Edit shows {what}"), Step::WaitLabel(c(what), 1)),
            k(
                "close the menu (Escape)",
                Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
            ),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        // three free tracks (Place › Line): the crossing track of the routing part, the SIG track and the
        // track 30 mil above it that gets locked
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
    ];
    for (what, (x0, y0), (x1, y1)) in [
        ("the crossing track", (750.0, 700.0), (750.0, 1000.0)),
        ("the SIG track", (1050.0, 1100.0), (1500.0, 1100.0)),
        ("the upper track", (1050.0, 1130.0), (1500.0, 1130.0)),
    ] {
        v.extend([
            (
                format!("board: {what} starts"),
                Step::ClickWorld(pcb.clone(), x0, y0),
            ),
            (
                format!("board: {what} ends"),
                Step::ClickWorld(pcb.clone(), x1, y1),
            ),
            (
                format!("board: right-click ends {what}"),
                Step::RightClickWorld(pcb.clone(), x1, y1),
            ),
        ]);
    }
    v.extend([
        key("Escape leaves Place › Line", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // the router drags copper of a net: the SIG track gets net SIG (Properties › Net)
        k(
            "board: click the SIG track",
            Step::ClickWorld(pcb.clone(), 1150.0, 1100.0),
        ),
        k(
            "the SIG track: one object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k("Properties: Net (No Net)", Step::Click(c("No Net"))),
        k("Net list › SIG", Step::Click(c("SIG"))),
        k("settle", Step::Frames(3)),
        k(
            "board: click the upper track",
            Step::ClickWorld(pcb.clone(), 1150.0, 1130.0),
        ),
        k(
            "the upper track: one object selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k("Properties › Locked", Step::Click(c("Locked"))),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(edit_shows("Undo Lock Track  Ctrl+Z"));
    v.extend([
        // a push of the SIG track up into the locked track: it stops there, with the lock mark
        k(
            "board: drag the SIG track up into the locked track (button held)",
            Step::DragWorldHold(pcb.clone(), (1275.0, 1100.0), (1275.0, 1125.0)),
        ),
        k("settle (preview)", Step::Frames(10)),
        k(
            "heads-up display: stopped by locked copper (lock mark)",
            Step::WaitContains(c("Stopped by locked copper")),
        ),
        key("Escape cancels the drag", egui::Key::Escape),
        k(
            "board: release the button",
            Step::ReleaseWorld(pcb.clone(), 1275.0, 1125.0),
        ),
        k("settle", Step::Frames(3)),
        // the centre handle of the selected SIG track breaks it; the new corner goes 50 mil down
        k(
            "board: click the SIG track (selected – its centre handle shows)",
            Step::ClickWorld(pcb.clone(), 1150.0, 1100.0),
        ),
        k(
            "the SIG track: one object selected (again)",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "board: drag the centre handle 50 mil down",
            Step::DragWorld(pcb.clone(), (1275.0, 1100.0), (1275.0, 1050.0)),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit_shows("Undo Break Track  Ctrl+Z"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Break Track",
            Step::Click(c("Undo Break Track  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "board: click the SIG track (after Undo)",
            Step::ClickWorld(pcb.clone(), 1150.0, 1100.0),
        ),
        k(
            "the SIG track: one object selected (after Undo)",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "board: drag the centre handle down, Space on the way (vertex action Deform)",
            Step::DragWorldKey(
                pcb.clone(),
                (1275.0, 1100.0),
                (1275.0, 1050.0),
                egui::Key::Space,
            ),
        ),
        k(
            "Messages: vertex action Deform",
            Step::WaitContains(c("Drag: vertex action Deform")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit_shows("Undo Break Track  Ctrl+Z"));
    // Q-125: Space once more = vertex action Smooth (arcs at the corners of the legs), Space again = Keep 45°;
    // the end handle of the selected SIG track moves that end
    let undo_break = |what: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            (
                format!("Edit › Undo Break Track ({what})"),
                Step::Click(c("Undo Break Track  Ctrl+Z")),
            ),
            k("settle", Step::Frames(3)),
            (
                format!("board: click the SIG track (after Undo, {what})"),
                Step::ClickWorld(pcb.clone(), 1150.0, 1100.0),
            ),
            (
                format!("the SIG track: one object selected (after Undo, {what})"),
                Step::WaitSelected(pcb.clone(), 1),
            ),
        ]
    };
    v.extend(undo_break("Deform"));
    v.extend([
        // the Route menu accelerators and the routing keys
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        key("U", egui::Key::U),
        key("T (U, T = Interactive Routing)", egui::Key::T),
        k("tool: Interactive Routing", Step::WaitTool(c("BoardRoute"))),
        k("routing panel", Step::WaitLabel(c("ROUTING"), 1)),
        key("3: next width of the Width rule", egui::Key::Num3),
        k(
            "Messages: width of the Width rule",
            Step::WaitContains(c("of the Width rule)")),
        ),
        key("4: next via size", egui::Key::Num4),
        k(
            "Messages: via of the Routing Via Style rule",
            Step::WaitContains(c("of the Routing Via Style rule)")),
        ),
        k(
            "heads-up display: the width pick",
            Step::WaitContains(c("(Max, 3)")),
        ),
        ctrl("Ctrl+W: clearance boundaries", egui::Key::W),
        k(
            "Messages: clearance boundaries shown",
            Step::WaitContains(c("Interactive Routing: clearance boundaries shown")),
        ),
        k(
            "tool: still Interactive Routing (Ctrl+W)",
            Step::WaitTool(c("BoardRoute")),
        ),
        k("Inspector › MODE › Stop", Step::Click(c("Stop"))),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k(
            "board: click below the pad (first piece)",
            Step::ClickWorld(pcb.clone(), 570.0, 850.0),
        ),
        k(
            "board: pointer beyond the crossing track",
            Step::HoverWorld(pcb.clone(), 900.0, 850.0),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "heads-up display: the rule that stops the head",
            Step::WaitContains(c("Blocked by rule Clearance")),
        ),
        k(
            "heads-up display: … to the crossing track",
            Step::WaitContains(c("to a track of No Net")),
        ),
        k(
            "board: click places the head up to the obstacle",
            Step::ClickWorld(pcb.clone(), 900.0, 850.0),
        ),
        k("settle", Step::Frames(5)),
        ctrl("Ctrl+W: clearance boundaries off", egui::Key::W),
        k(
            "Messages: clearance boundaries hidden",
            Step::WaitContains(c("Interactive Routing: clearance boundaries hidden")),
        ),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
    ]);
    for (letter, kk, tool, id) in [
        ("R", egui::Key::R, "Interactive Length Tuning", "BoardTune"),
        (
            "P",
            egui::Key::P,
            "Interactive Differential Pair Length Tuning",
            "BoardPairTune",
        ),
        (
            "S",
            egui::Key::S,
            "Interactive Pair Skew Tuning",
            "BoardSkewTune",
        ),
    ] {
        v.extend([
            (
                format!("U (U, {letter})"),
                Step::Key(egui::Key::U, egui::Modifiers::NONE),
            ),
            (
                format!("{letter} (U, {letter} = {tool})"),
                Step::Key(kk, egui::Modifiers::NONE),
            ),
            (format!("tool: {tool}"), Step::WaitTool(c(id))),
            (
                format!("Escape leaves {tool}"),
                Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
            ),
            k("settle", Step::Frames(3)),
            k("no tool", Step::WaitTool(c("None"))),
        ]);
    }
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    // Q-125 after the save (the Messages rows of these steps would push the save line below the visible
    // rows): the SIG track selected again (the save re-read the board)
    v.extend([
        k(
            "board: click the SIG track (after the save)",
            Step::ClickWorld(pcb.clone(), 1150.0, 1100.0),
        ),
        k(
            "the SIG track: one object selected (after the save)",
            Step::WaitSelected(pcb.clone(), 1),
        ),
    ]);
    // vertex action Smooth / back to Keep 45°, proven on the heads-up display while the button is held
    let held_space = |what: &str, hud: &[&str]| {
        let mut w = vec![
            (
                format!("board: drag the centre handle down, button held ({what})"),
                Step::DragWorldHold(pcb.clone(), (1275.0, 1100.0), (1275.0, 1050.0)),
            ),
            k("settle (preview)", Step::Frames(5)),
            (
                format!("Space: vertex action {what}"),
                Step::Key(egui::Key::Space, egui::Modifiers::NONE),
            ),
            k("settle (preview)", Step::Frames(10)),
        ];
        for t in hud {
            w.push((format!("heads-up display: {t}"), Step::WaitContains(c(t))));
        }
        w.extend([
            (
                format!("board: release the button ({what})"),
                Step::ReleaseWorld(pcb.clone(), 1275.0, 1050.0),
            ),
            k("settle", Step::Frames(5)),
        ]);
        w
    };
    v.extend(held_space(
        "Smooth",
        &["Vertex action Smooth (Space)", "arc(s) at the corners"],
    ));
    v.extend(edit_shows("Undo Break Track  Ctrl+Z"));
    v.extend(undo_break("Smooth"));
    v.extend(held_space("Keep 45°", &["Vertex action Keep 45° (Space)"]));
    v.extend(undo_break("Keep 45°"));
    v.extend([
        k(
            "board: drag the right end handle of the SIG track down and right",
            Step::DragWorld(pcb.clone(), (1500.0, 1100.0), (1540.0, 1040.0)),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(edit_shows("Undo Drag Track End  Ctrl+Z"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Drag Track End",
            Step::Click(c("Undo Drag Track End  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
    ]);
    Some(v)
}

// Q-051 phase 2 (spec §5): Tools › Gloss Selected / Retrace Selected. A detour of five free tracks is placed
// (Place › Line), its three middle tracks are selected (Shift+click) and glossed: ONE straight track between
// the two ends that were not selected, one undo step "Gloss Selected", the new track selected. A GND track is
// routed from the pad, selected, and – with Gloss And Retrace Options › Rule Maximum – retraced to the
// maximum of the GND width rule (0.508 mm); Properties shows the width. Saved; the install test checks the
// saved records.
pub(super) fn gloss(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let mm = |v: f64| v / 0.0254;
    let esc3 = || {
        vec![
            key("close the menu (Escape)", egui::Key::Escape),
            key("close the menu (Escape)", egui::Key::Escape),
            key("close the menu (Escape)", egui::Key::Escape),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Gloss Selected is off without a selection",
            Step::WaitEnabled(c("Gloss Selected  Ctrl+Alt+G"), false),
        ),
        k(
            "Tools › Retrace Selected is off without a selection",
            Step::WaitEnabled(c("Retrace Selected"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
    ];
    for (i, (x, y)) in [
        (27.0, 28.0),
        (29.0, 28.0),
        (31.0, 26.0),
        (34.0, 26.0),
        (36.0, 28.0),
        (38.0, 28.0),
    ]
    .into_iter()
    .enumerate()
    {
        v.push((
            format!("board: detour point {} ({x}, {y}) mm", i + 1),
            Step::ClickWorld(pcb.clone(), mm(x), mm(y)),
        ));
    }
    v.extend([
        k(
            "board: right-click ends the line",
            Step::RightClickWorld(pcb.clone(), mm(38.0), mm(28.0)),
        ),
        key("Escape leaves Place › Line", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k(
            "board: click the rising track of the detour",
            Step::ClickWorld(pcb.clone(), mm(30.0), mm(27.0)),
        ),
        k(
            "board: Shift+click the plateau",
            Step::ClickWorldMods(pcb.clone(), mm(32.5), mm(26.0), egui::Modifiers::SHIFT),
        ),
        k(
            "board: Shift+click the falling track",
            Step::ClickWorldMods(pcb.clone(), mm(35.0), mm(27.0), egui::Modifiers::SHIFT),
        ),
        k("three tracks selected", Step::WaitSelected(pcb.clone(), 3)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Gloss Selected",
            Step::Click(c("Gloss Selected  Ctrl+Alt+G")),
        ),
        k(
            "Messages: one section, 1.657 mm shorter, two corners fewer",
            Step::WaitContains(c(
                "Gloss Selected: 1 section shorter by 1.657 mm, 2 corners fewer",
            )),
        ),
        k(
            "the new track is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "Properties: ONE track, starting at X 29 mm (where the rising track started)",
            Step::WaitLabel(c("29mm"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Gloss Selected",
            Step::WaitLabel(c("Undo Gloss Selected  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "board: click below the pad (a GND track)",
            Step::ClickWorld(pcb.clone(), 570.0, 850.0),
        ),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k(
            "board: click the GND track",
            Step::ClickWorld(pcb.clone(), 570.0, 760.0),
        ),
        k(
            "the GND track is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Gloss And Retrace Options",
            Step::ClickContains(c("Gloss And Retrace Options")),
        ),
        k(
            "Options: Set Width › Rule Maximum",
            Step::Click(c("Rule Maximum")),
        ),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(esc3());
    v.extend([
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Retrace Selected",
            Step::Click(c("Retrace Selected")),
        ),
        k(
            "Messages: the GND track has the rule's maximum width",
            Step::WaitContains(c("Retrace Selected: 1 section set to 0.508 mm")),
        ),
        k(
            "the retraced track is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "Properties: Width 0.508 mm",
            Step::WaitLabel(c("0.508mm"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Retrace Selected",
            Step::WaitLabel(c("Undo Retrace Selected  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-051 phase 3 (spec §3): automatic loop removal of Place › Interactive Routing. The sample's SIG track runs
// from the pad of R1 to a via; a new route from that pad around to the via closes a loop – the click that
// reaches the via takes the old track out in the same undo step (Messages; a click where it lay selects
// nothing). Two undos bring it back. Shift+D switches the removal off: the same re-route leaves the old
// track on the board. Saved.
pub(super) fn loopremoval(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let shift = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::SHIFT));
    let mm = |v: f64| v / 0.0254;
    // the re-route: SIG pad (630, 600) mil → a corner below the old track → the via (1000, 600) mil
    let reroute = |pcb: &String| {
        vec![
            k(
                "board: pointer onto the SIG pad",
                Step::HoverWorld(pcb.clone(), 630.0, 600.0),
            ),
            k("Place", Step::Click(c("Place"))),
            k(
                "Place › Interactive Routing",
                Step::Click(c("Interactive Routing  Ctrl+W")),
            ),
            k(
                "board: click the SIG pad (route starts)",
                Step::ClickWorld(pcb.clone(), 630.0, 600.0),
            ),
            k("Inspector: net SIG", Step::WaitLabel(c("SIG"), 1)),
            k(
                "board: click below the old track",
                Step::ClickWorld(pcb.clone(), mm(20.0), mm(17.0)),
            ),
            k(
                "board: pointer onto the via at the old track's end",
                Step::HoverWorld(pcb.clone(), 1000.0, 600.0),
            ),
            k("settle (preview)", Step::Frames(10)),
            k(
                "board: click the via (the route joins its net again)",
                Step::ClickWorld(pcb.clone(), 1000.0, 600.0),
            ),
            k("settle", Step::Frames(5)),
        ]
    };
    let leave = || {
        vec![
            key("Escape ends the route", egui::Key::Escape),
            key("Escape leaves the tool", egui::Key::Escape),
            k("routing panel gone", Step::WaitGone(c("ROUTING"))),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click the old SIG track",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k(
            "the old SIG track is there (selected)",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "Properties: the old track starts at X 16.002 mm",
            Step::WaitLabel(c("16.002mm"), 1),
        ),
    ];
    v.extend(reroute(&pcb));
    v.push(k(
        "Messages: the old track (9.398 mm) went with the click",
        Step::WaitContains(c(
            "Interactive Routing: loop removed – 9.398 mm of the old route (1 track(s); Shift+D: keep loops)",
        )),
    ));
    v.extend(leave());
    v.extend([
        k(
            "board: click the new route below",
            Step::ClickWorld(pcb.clone(), mm(21.0), mm(17.0)),
        ),
        k(
            "the new route is there (selected)",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "board: click where the old track lay",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k(
            "the old track is not there any more (Properties shows no track from X 16.002 mm)",
            Step::WaitGone(c("16.002mm")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Interactive Routing (the click that closed the loop)",
            Step::Click(c("Undo Interactive Routing  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "board: click where the old track lay",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k(
            "one undo step brought the old track back",
            Step::WaitLabel(c("16.002mm"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Interactive Routing (the first piece)",
            Step::Click(c("Undo Interactive Routing  Ctrl+Z")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "board: pointer onto the SIG pad",
            Step::HoverWorld(pcb.clone(), 630.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        shift("Shift+D: automatic loop removal off", egui::Key::D),
        k(
            "Messages: loop removal off",
            Step::WaitContains(c("Interactive Routing: automatic loop removal off")),
        ),
    ]);
    v.extend(leave().into_iter().skip(1));
    v.extend(reroute(&pcb));
    v.extend(leave());
    v.extend([
        k(
            "board: click where the old track lies",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k(
            "with loop removal off the old track stays",
            Step::WaitLabel(c("16.002mm"), 1),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › PCB Preferences",
            Step::ClickContains(c("PCB Preferences")),
        ),
        k(
            "PCB Preferences › Interactive Routing",
            Step::ClickContains(c("Interactive Routing")),
        ),
        k(
            "Interactive Routing: Automatically Remove Loops (off)",
            Step::WaitLabel(c("Automatically Remove Loops"), 1),
        ),
        k(
            "Interactive Routing: Remove Loops With Vias",
            Step::WaitLabel(c("Remove Loops With Vias"), 1),
        ),
        k(
            "Interactive Routing: Remove Net Antennas",
            Step::WaitLabel(c("Remove Net Antennas"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-051 phase 4 (spec §4): follow mode of Place › Interactive Routing. A GND route is started at the pad and
// taken to a point below the SIG track; Shift+F arms follow mode (Messages, heads-up display), a click on
// the SIG track picks it – nothing is placed –, the head then runs along the track at the rule clearance;
// Backspace leaves follow mode; armed and picked again, a click places the followed copper (one undo step).
// The placed track is selected: Properties shows its Y = 15.24 + 0.508 mm. Saved.
pub(super) fn follow(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let shift = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::SHIFT));
    let mm = |v: f64| v / 0.0254;
    let arm_and_pick = |pcb: &String| {
        vec![
            shift("Shift+F: follow mode", egui::Key::F),
            k(
                "heads-up display: click the object to follow",
                Step::WaitContains(c(
                    "Follow (Shift+F): click the object the route shall run along",
                )),
            ),
            k(
                "board: click the SIG track (picked, nothing placed)",
                Step::ClickWorld(pcb.clone(), mm(20.0), 600.0),
            ),
            k(
                "board: pointer beside the track, further along",
                Step::HoverWorld(pcb.clone(), mm(24.0), mm(16.5)),
            ),
            k("settle (preview)", Step::Frames(10)),
            k(
                "heads-up display: following a contour",
                Step::WaitContains(c("Following a contour")),
            ),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "board: click below the SIG track (first piece)",
            Step::ClickWorld(pcb.clone(), mm(18.0), mm(17.0)),
        ),
        k("settle", Step::Frames(5)),
    ];
    v.extend(arm_and_pick(&pcb));
    v.extend([
        k(
            "Messages: the contour was picked",
            Step::WaitContains(c("Interactive Routing: following the picked contour")),
        ),
        key("Backspace leaves follow mode", egui::Key::Backspace),
        k(
            "Messages: follow mode left, nothing placed",
            Step::WaitContains(c("Interactive Routing: follow mode left – nothing placed")),
        ),
        k(
            "heads-up display: no follow line any more",
            Step::WaitGone(c(
                "Following a contour – a click places it · Backspace leaves follow mode",
            )),
        ),
    ]);
    v.extend(arm_and_pick(&pcb));
    v.extend([
        k(
            "board: click places the followed copper",
            Step::ClickWorld(pcb.clone(), mm(24.0), mm(16.5)),
        ),
        k(
            "Messages: placed along the contour",
            Step::WaitContains(c("mm placed along the contour – normal routing goes on")),
        ),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k(
            "board: click the track placed beside the SIG track",
            Step::ClickWorld(pcb.clone(), mm(21.0), mm(15.748)),
        ),
        k(
            "the followed track is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "Properties: it lies at Y 15.748 mm = the SIG track (15.24) + two half widths + the clearance",
            Step::WaitLabel(c("15.748mm"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Routing",
            Step::WaitLabel(c("Undo Interactive Routing  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-051 phase 5 (spec §6): automatic length tuning. Tools › Equalize Net Lengths… on the sample board says
// that the board has no readable length rules (nothing is invented). A GND track is routed from the pad;
// it and the SIG track are selected; Tools › Automatic Length Tuning… lists both nets with the window of
// the longest (SIG, 9.398 mm, tolerance 0.5 mm); Tune adds a pattern to the GND track – one undo step, the
// window shows both nets inside, Messages has the summary and the report page. Saved.
pub(super) fn autotune(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Equalize Net Lengths…",
            Step::Click(c("Equalize Net Lengths…")),
        ),
        k(
            "window Equalize Net Lengths – Demo.PcbDoc",
            Step::WaitContains(c("Equalize Net Lengths – Demo.PcbDoc")),
        ),
        k(
            "the board has no readable length rules",
            Step::WaitContains(c("This board has no readable length rules")),
        ),
        k("Tune is off", Step::WaitEnabled(c("Tune"), false)),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is gone",
            Step::WaitGone(c("Equalize Net Lengths – Demo.PcbDoc")),
        ),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "board: click below the pad (a GND track)",
            Step::ClickWorld(pcb.clone(), 570.0, 850.0),
        ),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k(
            "board: click the SIG track",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k(
            "board: Shift+click the GND track",
            Step::ClickWorldMods(pcb.clone(), 570.0, 760.0, egui::Modifiers::SHIFT),
        ),
        k("two tracks selected", Step::WaitSelected(pcb.clone(), 2)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Automatic Length Tuning…",
            Step::Click(c("Automatic Length Tuning…  Ctrl+Alt+T")),
        ),
        k(
            "window Automatic Length Tuning – Demo.PcbDoc",
            Step::WaitContains(c("Automatic Length Tuning – Demo.PcbDoc")),
        ),
        k(
            "Target: Longest selected net (the default)",
            Step::WaitLabel(c("Longest selected net"), 1),
        ),
        k(
            "the window of both nets: the longest (SIG, 9.398 mm) minus 0.5 mm",
            Step::WaitLabel(c("8.898 mm … 9.398 mm"), 2),
        ),
        k("Tune", Step::Click(c("Tune"))),
        k(
            "the window's summary: one pattern, both nets inside",
            Step::WaitContains(c(
                "Automatic Length Tuning: 1 net(s) got a pattern; 2 inside the window, 0 short, 0 long",
            )),
        ),
        k(
            "Messages: the report page was written",
            Step::WaitContains(c("Length Tuning Report → ")),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is gone",
            Step::WaitGone(c("Automatic Length Tuning – Demo.PcbDoc")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Automatic Length Tuning",
            Step::WaitLabel(c("Undo Automatic Length Tuning  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// Q-042 step 3 (spec §4): look-ahead mode of Place › Interactive Routing – the routing panel shows its switch,
// key 1 switches it on (Messages, heads-up display), a click places the head up to the corner before the last
// piece and the route goes on from there, Backspace takes that click back, key 1 again: a click places
// everything up to the cursor
pub(super) fn lookahead(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k(
            "Inspector: LOOK-AHEAD section",
            Step::WaitLabel(c("LOOK-AHEAD"), 1),
        ),
        k(
            "Inspector: the look-ahead switch",
            Step::WaitLabel(c("Leave the last piece unplaced (1)"), 1),
        ),
        k(
            "board: click the GND pad (route starts)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Inspector: net GND", Step::WaitLabel(c("GND"), 1)),
        k(
            "board: pointer down and to the right (a head with a corner)",
            Step::HoverWorld(pcb.clone(), 770.0, 900.0),
        ),
        k("settle (preview)", Step::Frames(5)),
        key("1: look-ahead on", egui::Key::Num1),
        k(
            "Messages: look-ahead on",
            Step::WaitContains(c("Interactive Routing: look-ahead on")),
        ),
        k(
            "heads-up display: Look-ahead on",
            Step::WaitContains(c("Look-ahead on (1)")),
        ),
        k(
            "board: the pointer stays (the last piece is drawn hollow)",
            Step::HoverWorld(pcb.clone(), 770.0, 900.0),
        ),
        k("settle (preview)", Step::Frames(30)),
        k(
            "board: click places the head up to the corner",
            Step::ClickWorld(pcb.clone(), 770.0, 900.0),
        ),
        k("settle (the route goes on)", Step::Frames(5)),
        key("Backspace: the click is taken back", egui::Key::Backspace),
        k(
            "Messages: the piece is back in the preview",
            Step::WaitContains(c(
                "Interactive Routing: the last placed piece is back in the preview",
            )),
        ),
        key("Backspace again: nothing left", egui::Key::Backspace),
        k(
            "Messages: nothing to take back",
            Step::WaitContains(c(
                "Interactive Routing: nothing placed in this route to take back",
            )),
        ),
        k(
            "board: click places the head up to the corner again",
            Step::ClickWorld(pcb.clone(), 770.0, 900.0),
        ),
        k("settle (the route goes on)", Step::Frames(5)),
        key("1: look-ahead off", egui::Key::Num1),
        k(
            "Messages: look-ahead off",
            Step::WaitContains(c("Interactive Routing: look-ahead off")),
        ),
        k(
            "board: click places the rest up to the cursor",
            Step::ClickWorld(pcb.clone(), 770.0, 900.0),
        ),
        key("Escape ends the route", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("routing panel gone", Step::WaitGone(c("ROUTING"))),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Routing",
            Step::WaitLabel(c("Undo Interactive Routing  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// Q-042 step 5 (spec §5): arc corners of Place › Interactive Differential Pair Routing – Shift+Space switches
// the corner style to 45° with arcs (Messages, heads-up display), `.` / Shift+`,` change the radius, Space
// starts the pair with its other piece, paused Properties shows the switch and the radius, a click places
// tracks and arcs (one undo step); the placed arc is selected and Properties shows its angles
pub(super) fn pairarc(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let shift = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::SHIFT));
    // sample pads on the 0.1 mm grid: P1 (6.4, 8.2) mm
    let mm = |v: f64| v / 0.0254;
    let cmd = "Interactive Differential Pair Routing";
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Differential Pair Routing",
            Step::Click(c(cmd)),
        ),
        k(
            "board: click pad P1 (pair DP)",
            Step::ClickWorld(pcb.clone(), mm(6.4), mm(8.2)),
        ),
        k(
            "board: pointer along the pair, then up (a route with a corner)",
            Step::HoverWorld(pcb.clone(), mm(30.0), mm(11.0)),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "heads-up display: Corners 45°",
            Step::WaitContains(c("Corners 45°")),
        ),
        k(
            "heads-up display: member lengths and skew",
            Step::WaitContains(c("Length P ")),
        ),
        shift("Shift+Space: corners 45° with arcs", egui::Key::Space),
        k(
            "Messages: corners 45° with arcs",
            Step::WaitContains(format!("{cmd}: corners 45° with arcs")),
        ),
        k(
            "heads-up display: radius = twice the pitch (2 × 0.508 mm)",
            Step::WaitContains(c("Corners 45° with arcs · radius 1.016 mm")),
        ),
        key(". : radius +10 %", egui::Key::Period),
        k(
            "Messages: arc radius 1.118 mm",
            Step::WaitContains(format!("{cmd}: arc radius 1.118 mm")),
        ),
        shift("Shift+, : radius two steps of −10 %", egui::Key::Comma),
        k(
            "Messages: arc radius 0.906 mm",
            Step::WaitContains(format!("{cmd}: arc radius 0.906 mm")),
        ),
        key(
            "Space: the pair starts with its diagonal piece",
            egui::Key::Space,
        ),
        k(
            "Messages: starts with its diagonal piece",
            Step::WaitContains(format!("{cmd}: the pair starts with its diagonal piece")),
        ),
        key("Space: back to the straight piece first", egui::Key::Space),
        k(
            "Messages: starts with its straight piece",
            Step::WaitContains(format!("{cmd}: the pair starts with its straight piece")),
        ),
        key("Tab pauses: Properties shows the pair tool", egui::Key::Tab),
        k(
            "Properties: the arc-corner switch",
            Step::WaitLabel(c("Round the corners with arcs (Shift+Space)"), 1),
        ),
        k(
            "Properties: Arc Radius",
            Step::WaitLabel(c("Arc Radius"), 1),
        ),
        k(
            "Properties: Arc Radius shows 0.906mm",
            Step::WaitLabel(c("0.906mm"), 1),
        ),
        key("Tab resumes", egui::Key::Tab),
        k(
            "board: the pointer stays (preview with arcs)",
            Step::HoverWorld(pcb.clone(), mm(30.0), mm(11.0)),
        ),
        k("settle (preview)", Step::Frames(30)),
        k(
            "heads-up display: both members have their arc here",
            Step::WaitContains(c("radius 0.906 mm · 2 arc(s) here")),
        ),
        k(
            "board: click fixes the pair (route ends)",
            Step::ClickWorld(pcb.clone(), mm(30.0), mm(11.0)),
        ),
        key("Escape leaves the tool", egui::Key::Escape),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Differential Pair Routing",
            Step::WaitLabel(c("Undo Interactive Differential Pair Routing  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        // the outer member's arc: centre (26.025, 8.306) mm, radius 1.160 mm, 270° → 315°
        k(
            "board: click the outer member's arc",
            Step::ClickWorld(pcb.clone(), mm(26.469), mm(7.234)),
        ),
        k("Properties: Arc", Step::WaitLabel(c("Arc"), 1)),
        k(
            "Properties: Angles 270° → 315°",
            Step::WaitLabel(c("270° → 315°"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

// Q-042 step 6 (spec §6): Tools › Interactive Differential Pair Length Tuning – the pair is routed first, a
// click on a member picks the pair, the meanders of BOTH members follow the pointer to the proposed manual
// target; the pattern key, the paused form (PATTERN / TARGET), target From Rules on a board without length
// rules (refused in words, nothing invented), back to Manual, a click places the pattern (one undo step)
pub(super) fn tunepair(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    // sample pads on the 0.1 mm grid: P1 (6.4, 8.2) mm
    let mm = |v: f64| v / 0.0254;
    let skew = name == "tuneskew";
    // the routed pair: straight to x = 25.4 mm (members at y = 7.654 / 7.146 mm, 19.546 mm each); for the
    // skew script up to (30, 11) mm – the outside member (N) is 0.421 mm longer
    let to = if skew { (30.0, 11.0) } else { (25.4, 7.3) };
    let cmd = if skew {
        "Interactive Pair Skew Tuning"
    } else {
        "Interactive Differential Pair Length Tuning"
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Differential Pair Routing",
            Step::Click(c("Interactive Differential Pair Routing")),
        ),
        k(
            "board: click pad P1 (pair DP)",
            Step::ClickWorld(pcb.clone(), mm(6.4), mm(8.2)),
        ),
        k(
            "board: pointer where the pair ends",
            Step::HoverWorld(pcb.clone(), mm(to.0), mm(to.1)),
        ),
        k("settle (preview)", Step::Frames(5)),
        k(
            "heads-up display: the pair is clean",
            Step::WaitContains(c("The pair is clean here")),
        ),
        k(
            "board: click fixes the pair (route ends)",
            Step::ClickWorld(pcb.clone(), mm(to.0), mm(to.1)),
        ),
        key("Escape leaves the routing tool", egui::Key::Escape),
        k("Tools", Step::Click(c("Tools"))),
        (format!("Tools › {cmd}"), Step::Click(c(cmd))),
    ];
    if skew {
        v.extend([
            k(
                "board: click the LONGER member (N)",
                Step::ClickWorld(pcb.clone(), mm(14.0), mm(7.146)),
            ),
            k(
                "tool window: the target is the longer member",
                Step::WaitLabel(c("Target: the longer member of the pair"), 1),
            ),
            k(
                "board: pointer along the shorter member (P)",
                Step::HoverWorld(pcb.clone(), mm(22.0), mm(7.654)),
            ),
            k(
                "status: the skew of 0.421 mm goes under the tolerance",
                Step::WaitContains(c("Pair DP skew 0.421 mm → 0.0")),
            ),
            k(
                "status: within the tolerance",
                Step::WaitContains(c("): within the tolerance")),
            ),
            k(
                "heads-up display: the shorter member's numbers",
                Step::WaitContains(c("Shorter member 25.427 mm → ")),
            ),
            key("Tab pauses: Properties shows the form", egui::Key::Tab),
            k("Properties: PATTERN", Step::WaitLabel(c("PATTERN"), 1)),
            k(
                "Properties: Skew Tolerance",
                Step::WaitLabel(c("Skew Tolerance"), 1),
            ),
            k(
                "Properties: tolerance 0.025mm",
                Step::WaitLabel(c("0.025mm"), 1),
            ),
            key("Tab resumes", egui::Key::Tab),
            k(
                "board: the pointer stays",
                Step::HoverWorld(pcb.clone(), mm(22.0), mm(7.654)),
            ),
            k("settle (preview)", Step::Frames(20)),
            k(
                "board: click places the bumps on the shorter member",
                Step::ClickWorld(pcb.clone(), mm(22.0), mm(7.654)),
            ),
            k(
                "Messages: skew tuned",
                Step::WaitContains(format!("{cmd}: Pair DP skew 0.421 mm → 0.0")),
            ),
            k(
                "board: click the pair again",
                Step::ClickWorld(pcb.clone(), mm(9.0), mm(7.146)),
            ),
            k(
                "status: nothing left to tune",
                Step::WaitContains(c("the members of pair DP differ by 0.0")),
            ),
        ]);
    } else {
        v.extend([
            k(
                "board: click the positive member",
                Step::ClickWorld(pcb.clone(), mm(12.0), mm(7.654)),
            ),
            k(
                "tool window shows the target",
                Step::WaitLabel(c("Target length (mm)"), 1),
            ),
            k(
                "board: pointer along the pair",
                Step::HoverWorld(pcb.clone(), mm(21.0), mm(7.654)),
            ),
            k(
                "status: 19.546 mm → the proposed 22 mm",
                Step::WaitContains(c(
                    "Pair DP length 19.546 mm → 22.000 mm (target 22.000 mm, ",
                )),
            ),
            k(
                "status: target reached",
                Step::WaitContains(c(" meanders): target reached")),
            ),
            k(
                "heads-up display: both members, no skew added",
                Step::WaitContains(c("Members P 22.000 mm · N 22.000 mm · skew 0.000 mm")),
            ),
            k("heads-up display: gauge", Step::WaitContains(c("Gauge ["))),
            key(". : max amplitude +10 %", egui::Key::Period),
            k(
                "Messages: max amplitude",
                Step::WaitContains(format!("{cmd}: max amplitude ")),
            ),
            key("Tab pauses: Properties shows the form", egui::Key::Tab),
            k("Properties: PATTERN", Step::WaitLabel(c("PATTERN"), 1)),
            k("Properties: Trombone", Step::WaitLabel(c("Trombone"), 1)),
            k(
                "Properties: Max Amplitude",
                Step::WaitLabel(c("Max Amplitude"), 1),
            ),
            k("Properties: TARGET", Step::WaitLabel(c("TARGET"), 1)),
            k(
                "Properties › TARGET › From Rules",
                Step::Click(c("From Rules")),
            ),
            key("Tab resumes", egui::Key::Tab),
            k(
                "board: the pointer stays",
                Step::HoverWorld(pcb.clone(), mm(21.0), mm(7.654)),
            ),
            k(
                "status: no length rules on this board – no target is invented",
                Step::WaitContains(c(
                    "Target From Rules: this board has no readable length rules for",
                )),
            ),
            key("Tab pauses", egui::Key::Tab),
            k("Properties › TARGET › Manual", Step::Click(c("Manual"))),
            k(
                "Properties: Target Length 22mm",
                Step::WaitLabel(c("22mm"), 1),
            ),
            key("Tab resumes", egui::Key::Tab),
            k(
                "board: the pointer stays",
                Step::HoverWorld(pcb.clone(), mm(21.0), mm(7.654)),
            ),
            k("settle (preview)", Step::Frames(20)),
            k(
                "status: target reached again",
                Step::WaitContains(c(" meanders): target reached")),
            ),
            k(
                "board: click places the pattern on both members",
                Step::ClickWorld(pcb.clone(), mm(21.0), mm(7.654)),
            ),
            k(
                "Messages: pair tuned to 22 mm",
                Step::WaitContains(format!("{cmd}: Pair DP length 19.546 mm → 22.000 mm")),
            ),
        ]);
    }
    v.extend([
        key("Escape drops the pick", egui::Key::Escape),
        key("Escape leaves the tool", egui::Key::Escape),
        k("Edit", Step::Click(c("Edit"))),
        (
            format!("Edit shows Undo {cmd}"),
            Step::WaitLabel(format!("Undo {cmd}  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// Q-042 step 7 (spec §6) + Q-127: Tools › Matched Lengths… on the sample board, which has no Matched Lengths
// rule – the window says that there is no readable length rule (it never invents a group); Esc closes it.
// Then the FILLED window (Q-127, keys measured in RefEDA, N-046): Design › Rules… › Matched Lengths, New Rule
// from the measured factory record, scope `InNet('SIG') Or InNet('GND')` as a Custom Query, Tolerance
// 3.1242 mm (= 123 mil), OK; Tools › Matched Lengths… lists the group (SIG the longest 9.398 mm, GND short
// with its Tune button); File › Save – install_test checks the saved record (RULEKIND=MatchedLengths,
// TOLERANCE=123mil).
pub(super) fn matched(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let empty =
        "This board has no readable length rules: no enabled Matched Lengths rule applies to a net.";
    let ctrl_a = || Step::Key(egui::Key::A, egui::Modifiers::COMMAND);
    let group = "MatchedLengths · tolerance 3.124 mm · longest 9.398 mm";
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Matched Lengths…",
            Step::Click(c("Matched Lengths…")),
        ),
        k(
            "window: Matched Lengths – Demo.PcbDoc",
            Step::WaitContains(c("Matched Lengths – Demo.PcbDoc")),
        ),
        k(
            "window: no readable length rules",
            Step::WaitLabel(c(empty), 1),
        ),
        k(
            "Escape closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("window gone", Step::WaitGone(c(empty))),
        k("settle", Step::Frames(5)),
        // Q-127: a Matched Lengths rule made in the rules editor fills the window
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules…", Step::Click(c("Rules…"))),
        k(
            "the rules editor is open",
            Step::WaitLabel(c("PCB Rules and Constraints Editor [mm] – Demo.PcbDoc"), 1),
        ),
        k("settle (window shown)", Step::Frames(20)),
        k(
            "tree › Matched Lengths",
            Step::Click(c("Matched Lengths rules")),
        ),
        k("settle (grid shown)", Step::Frames(10)),
        k(
            "New Rule (measured factory record)",
            Step::Click(c("New Rule")),
        ),
        k(
            "pending: 1 new",
            Step::WaitContains(c("Pending: 1 new, 0 changed, 0 deleted")),
        ),
        k(
            "the new rule MatchedLengths is in the tree",
            Step::WaitLabel(c("Rule MatchedLengths"), 1),
        ),
        k("open the rule", Step::Click(c("Rule MatchedLengths"))),
        k("settle (form shown)", Step::Frames(20)),
        k("scope › kind drop-down", Step::Click(c("Scope 1 kind"))),
        k("scope › Custom Query", Step::Click(c("Custom Query"))),
        k("scope › query field", Step::ClickField(c("Scope 1 query"))),
        k("scope › select all", ctrl_a()),
        k(
            "scope › type the query",
            Step::Type(c("InNet('SIG') Or InNet('GND')")),
        ),
        k(
            "scope › Enter",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k("settle (query taken)", Step::Frames(10)),
        k(
            "Tolerance › field (factory 25.4 mm = 1000 mil)",
            Step::ClickField(c("Tolerance field")),
        ),
        k("Tolerance › select all", ctrl_a()),
        k("Tolerance › type 3.1242 mm", Step::Type(c("3.1242"))),
        k(
            "Tolerance › Enter",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k("settle (value taken)", Step::Frames(10)),
        k("OK", Step::Click(c("OK"))),
        k(
            "the rules editor closed",
            Step::WaitGone(c("PCB Rules and Constraints Editor [mm] – Demo.PcbDoc")),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Matched Lengths… again",
            Step::Click(c("Matched Lengths…")),
        ),
        k(
            "window: the group of the rule with its tolerance and longest net",
            Step::WaitContains(c(group)),
        ),
        k(
            "window: SIG is the longest net",
            Step::WaitContains(c("SIG (longest)")),
        ),
        k(
            "window: GND (no copper) is offered for tuning",
            Step::WaitLabel(c("Tune GND"), 1),
        ),
        k(
            "window: no 'no readable rules' text",
            Step::WaitGone(c(empty)),
        ),
        k("settle (window shown)", Step::Frames(10)),
        k(
            "Escape closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("window gone", Step::WaitGone(c(group))),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ])
}
