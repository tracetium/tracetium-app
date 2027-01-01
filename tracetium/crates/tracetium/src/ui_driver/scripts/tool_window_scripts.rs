//! The ui-script of native tool windows that keep their size and their buttons: Place Part opened again after OK, the
//! Annotate window and its Engineering Change Order with more rows than fit.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "toolwinsize").then(|| tool_window_sizes(arg))
}

const SHEET: &str = "Child.SchDoc";

fn k(what: &str, s: Step) -> (String, Step) {
    (c(what), s)
}

fn place_part() -> Vec<(String, Step)> {
    vec![
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part is a native window", Step::WaitToolWindows(1)),
        k("act in it", Step::InWindow(c("Place Part"))),
        k("it lists RES", Step::WaitLabel(c("RES"), 1)),
        k("it is 420 × 320", Step::WaitWindowSize(420.0, 320.0)),
    ]
}

fn tool_window_sizes(arg: &str) -> Vec<(String, Step)> {
    let esc = || Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c(SHEET), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(c(SHEET))),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "tool windows native from here",
            Step::NativeToolWindows(true),
        ),
    ];
    v.extend(place_part());
    v.extend([
        k("RES", Step::Click(c("RES"))),
        k("OK closes the window", Step::Click(c("OK"))),
        k("no tool window", Step::WaitToolWindows(0)),
        k("back in the main window", Step::InWindow(c(""))),
    ]);
    for i in 0..20 {
        let (x, y) = (1000 + 800 * (i % 10), 5000 + 800 * (i / 10));
        v.push(k(
            &format!("part {} at ({x}, {y}) mil", i + 1),
            Step::ClickWorld(c(SHEET), f64::from(x), f64::from(y)),
        ));
    }
    v.push(k("Esc ends the placement", esc()));
    // opened again after OK it was 800 × 600 in the corner of the screen
    v.extend(place_part());
    v.extend([
        k("Esc closes it", esc()),
        k("no tool window after Esc", Step::WaitToolWindows(0)),
        k("back in the main window", Step::InWindow(c(""))),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
        k(
            "Tools › Annotation › Annotate Schematics…",
            Step::Click(c("Annotate Schematics…")),
        ),
        k("Annotate is a native window", Step::WaitToolWindows(1)),
        k("act in it", Step::InWindow(c("Annotate"))),
        k("its button", Step::WaitLabel(c("Update Changes List"), 1)),
        k("settle", Step::Frames(5)),
        k("where it is", Step::SamePlace(c("Update Changes List"))),
        k("Update Changes List", Step::Click(c("Update Changes List"))),
        k(
            "the info line",
            Step::WaitPrefix(c("Update Changes List: ")),
        ),
        k(
            "the button did not move",
            Step::SamePlace(c("Update Changes List")),
        ),
        k(
            "Accept Changes (Create ECO)",
            Step::Click(c("Accept Changes (Create ECO)")),
        ),
        k("back in the main window", Step::InWindow(c(""))),
        k(
            "act in the Engineering Change Order",
            Step::InWindow(c("Engineering Change Order")),
        ),
        k(
            "Execute Changes is inside",
            Step::WaitInside(c("Execute Changes")),
        ),
        k("Close is inside", Step::WaitInside(c("Close"))),
        k("where Close is", Step::SamePlace(c("Close"))),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k("the result line", Step::WaitPrefix(c("Execute Changes: "))),
        k("Close is still inside", Step::WaitInside(c("Close"))),
        k("and did not move", Step::SamePlace(c("Close"))),
        k("Close", Step::Click(c("Close"))),
        k("no tool window at the end", Step::WaitToolWindows(0)),
    ]);
    v
}
