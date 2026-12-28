//! The ui-script of Edit › Origin (QUEUE Q-395); a module of its own (G22).
use super::super::*;

/// The status bar at (1500, 1000) mil, counted from the absolute origin and from the point set.
const ABSOLUTE: &str = "X:38.100mm Y:25.400mm";
const RELATIVE: &str = "X:12.700mm Y:12.700mm";

/// File › Open Project by Path… the sample, Demo.PcbDoc; Edit › Origin › Reset is disabled; Set and a click at
/// (1000, 500) mil: Messages names the point, the status bar counts from it. Edit › Undo Set Origin, Redo; Reset, Undo.
/// File › Save: the install tests read ORIGINX=1000mil and ORIGINY=500mil from the file.
pub(super) fn board_origin(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let esc = |name: &str| k(name, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let menu = || {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k("Edit › Origin", Step::Click(c("Origin ⏵"))),
        ]
    };
    let edit = |item: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {item}"), Step::ClickContains(c(item))),
            k("settle", Step::Frames(3)),
        ]
    };
    let shows = |text: &str| {
        let (x, y) = if text == RELATIVE {
            (1000.0, 500.0)
        } else {
            (0.0, 0.0)
        };
        vec![
            k(
                &format!("origin marker at ({x}, {y}) mil"),
                Step::WaitOriginMarker(pcb.clone(), x, y),
            ),
            k(
                "pointer at (1500, 1000) mil",
                Step::HoverWorld(pcb.clone(), 1500.0, 1000.0),
            ),
            k(&format!("status bar: {text}"), Step::WaitLabel(c(text), 1)),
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
    ];
    v.extend(shows(ABSOLUTE));
    v.extend(menu());
    v.extend([
        k(
            "Edit › Origin › Reset is disabled",
            Step::WaitEnabled(c("Reset"), false),
        ),
        k("Edit › Origin › Set", Step::Click(c("Set"))),
        k(
            "the command waits for a point",
            Step::WaitTool(c("BoardOrigin")),
        ),
        k(
            "board: click (1000, 500) mil",
            Step::ClickWorld(pcb.clone(), 1000.0, 500.0),
        ),
        k("select tool", Step::WaitTool(c("None"))),
        k(
            "Messages: the new origin",
            Step::WaitPrefix(c(
                "Set Origin: coordinates count from this point, (25.4mm, 12.7mm)",
            )),
        ),
    ]);
    v.extend(shows(RELATIVE));
    v.extend(edit("Undo Set Origin"));
    v.extend(shows(ABSOLUTE));
    v.extend(edit("Redo Set Origin"));
    v.extend(shows(RELATIVE));
    v.extend(menu());
    v.extend([
        k("Edit › Origin › Reset", Step::Click(c("Reset"))),
        k(
            "Messages: the absolute origin again",
            Step::WaitPrefix(c("Reset Origin: coordinates count from the absolute")),
        ),
    ]);
    v.extend(shows(ABSOLUTE));
    v.extend(edit("Undo Reset Origin"));
    v.extend(shows(RELATIVE));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
        k("File (again)", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc("close the menu (Escape)"),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
