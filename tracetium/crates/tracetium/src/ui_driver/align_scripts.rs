//! ui-script of Edit › Align ⏵ and Edit › Move › Move Selection by X, Y… on sheets (QUEUE Q-406, Q-407); a module of
//! its own (G22 module split).
use super::*;

/// File › Open Project by Path… the sample, Child.SchDoc: Edit › Align is disabled with nothing selected; R1 and the
/// note: Align Top moves R1 off one of its wires and Messages says so (undone); right-click › Align › Align… Left and
/// Ctrl+Shift+L move the note (undone); Move Selection by X, Y 250 / -100 puts both off the grid, Align To Grid puts
/// them back on it. Saved: install_test reads R1 at 3300, 2900 mil and the note at 6300, 2900 mil from the file.
pub(super) fn align_sheet(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let none = egui::Modifiers::NONE;
    let esc = || {
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, none),
        )
    };
    let menu = |sub: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {sub}"), Step::Click(format!("{sub} ⏵"))),
        ]
    };
    let undo = |what: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(
                &format!("Edit › Undo {what}"),
                Step::Click(format!("Undo {what}  Ctrl+Z")),
            ),
            k("settle", Step::Frames(3)),
        ]
    };
    let says = |text: &str| k(&format!("Messages: {text}"), Step::WaitPrefix(c(text)));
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
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(sch.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ];
    v.extend(menu("Align"));
    v.extend([
        k(
            "disabled with nothing selected",
            Step::WaitEnabled(c("Align…"), false),
        ),
        esc(),
        esc(),
        k("click R1", Step::ClickWorld(sch.clone(), 3000.0, 3050.0)),
        k(
            "Ctrl+click the note",
            Step::ClickWorldMods(sch.clone(), 7000.0, 3400.0, egui::Modifiers::COMMAND),
        ),
        k("both selected", Step::WaitSelected(sch.clone(), 2)),
    ]);
    v.extend(menu("Align"));
    v.extend([
        k(
            "three objects are needed",
            Step::WaitEnabled(c("Distribute Vertically"), false),
        ),
        k(
            "Edit › Align › Align Top",
            Step::Click(c("Align Top  Ctrl+Shift+T")),
        ),
        says("Align Top: 1 object moved; 1 connection point came apart (wires do not follow)"),
    ]);
    v.extend(undo("Align Top"));
    v.extend([
        k(
            "right-click R1",
            Step::RightClickWorld(sch.clone(), 3000.0, 3050.0),
        ),
        k("right-click › Align", Step::Click(c("Align ⏵"))),
        k("right-click › Align › Align…", Step::Click(c("Align…"))),
        k(
            "Align Objects: nothing chosen yet",
            Step::WaitEnabled(c("OK"), false),
        ),
        k("Align Objects › Left", Step::Click(c("Left"))),
        k("Align Objects › OK", Step::Click(c("OK"))),
        says("Align Objects: 1 object moved"),
    ]);
    v.extend(undo("Align Objects"));
    v.extend([
        k(
            "Ctrl+Shift+L",
            Step::Key(
                egui::Key::L,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            ),
        ),
        says("Align Left: 1 object moved"),
    ]);
    v.extend(undo("Align Left"));
    v.extend(menu("Move"));
    v.extend([
        k(
            "Edit › Move › Move Selection by X, Y…",
            Step::Click(c("Move Selection by X, Y…")),
        ),
        k("settle (X has the keyboard)", Step::Frames(3)),
        k("X: 250", Step::Type(c("250"))),
        k("Tab to Y", Step::Key(egui::Key::Tab, none)),
        k("settle", Step::Frames(3)),
        k("Y: -100", Step::Type(c("-100"))),
        k("Move Selection by X, Y › OK", Step::Click(c("OK"))),
        says("Move Selection by X, Y: 2 objects moved; 2 connection points came apart"),
    ]);
    v.extend(menu("Align"));
    v.extend([
        k(
            "Edit › Align › Align To Grid",
            Step::Click(c("Align To Grid  Ctrl+Shift+D")),
        ),
        says("Align To Grid: 2 objects moved"),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
