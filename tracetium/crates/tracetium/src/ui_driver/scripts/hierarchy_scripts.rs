//! The ui-script of Tools › Up/Down Hierarchy (QUEUE Q-481).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "hierarchy" => Some(up_and_down(arg)),
        _ => None,
    }
}

/// QUEUE Q-481: the sample, its port on Child.SchDoc renamed to IN_POS by the install step so that one sheet entry of
/// Top.SchDoc has its port and one has none. Tools › Up/Down Hierarchy: a click on the sheet symbol opens the child
/// sheet, a click on the port goes back to its sheet entry; the sheet entry LIN_TX has no port, Messages says so. Then
/// the same without the tool: Ctrl + double-click on the sheet entry and on the port, and the right-click menu.
/// Nothing is edited: File › Save stays disabled.
fn up_and_down(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let (top, child) = (c("Top.SchDoc"), c("Child.SchDoc"));
    let tool = "Up/Down Hierarchy";
    let whole = |what: &str| {
        vec![
            k("V", Step::Key(egui::Key::V, egui::Modifiers::NONE)),
            k(what, Step::Key(egui::Key::D, egui::Modifiers::NONE)),
            k("settle", Step::Frames(10)),
        ]
    };
    let start = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k("Tools › Up/Down Hierarchy", Step::Click(c(tool))),
            k("the tool runs", Step::WaitTool(c("Hierarchy"))),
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
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top.clone(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k("settle (document fitted)", Step::Frames(10)),
    ];
    v.extend(start());
    v.extend([
        k(
            "click the sheet symbol",
            Step::ClickWorld(top.clone(), 2000.0, 4600.0),
        ),
        k("the child sheet opens", Step::WaitTab(child.clone())),
        k("settle (document fitted)", Step::Frames(10)),
        k("nothing dimmed", Step::WaitJumpFocus(child.clone(), false)),
        k(
            "click the port",
            Step::ClickWorld(child.clone(), 5300.0, 2000.0),
        ),
        k(
            "its sheet entry is shown, the rest dimmed",
            Step::WaitJumpFocus(top.clone(), true),
        ),
        k("nothing selected", Step::WaitSelected(top.clone(), 0)),
        k("the tool still runs", Step::WaitTool(c("Hierarchy"))),
        k("Esc", Step::Key(egui::Key::Escape, egui::Modifiers::NONE)),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(whole("V, D: the whole parent sheet"));
    v.extend(start());
    v.extend([
        k(
            "click the sheet entry LIN_TX, which has no port",
            Step::ClickWorld(top.clone(), 2960.0, 4800.0),
        ),
        k(
            "Messages names the missing port",
            Step::WaitContains(c("Child.SchDoc has no port LIN_TX")),
        ),
        k(
            "the sheet entry is shown",
            Step::WaitJumpFocus(top.clone(), true),
        ),
        k("Esc", Step::Key(egui::Key::Escape, egui::Modifiers::NONE)),
        k("the tool has ended", Step::WaitTool(c("None"))),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(whole("V, D: the whole parent sheet"));
    v.extend([
        k(
            "Ctrl + double-click the sheet entry with a port",
            Step::DoubleClickWorld(top.clone(), 1040.0, 4200.0, true),
        ),
        k(
            "its port is shown, the rest dimmed",
            Step::WaitJumpFocus(child.clone(), true),
        ),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(whole("V, D: the whole child sheet"));
    v.extend([
        k(
            "Ctrl + double-click the port",
            Step::DoubleClickWorld(child.clone(), 5300.0, 2000.0, true),
        ),
        k(
            "its sheet entry is shown, the rest dimmed",
            Step::WaitJumpFocus(top.clone(), true),
        ),
        k("nothing selected", Step::WaitSelected(top.clone(), 0)),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(whole("V, D: the whole parent sheet"));
    v.extend([
        k(
            "right-click the sheet entry",
            Step::RightClickWorld(top.clone(), 1040.0, 4200.0),
        ),
        k(
            "right-click › Go to Port on Child Sheet",
            Step::Click(c("Go to Port on Child Sheet")),
        ),
        k(
            "its port is shown, the rest dimmed",
            Step::WaitJumpFocus(child, true),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v
}
