//! ui-script of the parameter lock outside the Parameters table (QUEUE Q-355): a directive's own fields and Number
//! Schematic Sheets; a module of its own (G22 module split).
use super::*;

/// QUEUE Q-355: the sample with two locked parameters (test input, `install_steps.json`): `ClassName` of the directive
/// on Child.SchDoc and `SheetNumber` of Top.SchDoc. The table of the directive unlocks the name (that the field is
/// read-only before: tr-ui test directives.rs), then Net Class Name takes Clocks. Tools › Annotation › Number
/// Schematic Sheets: Auto Sheet Number passes Top.SchDoc by and OK says so; opened again, the lock beside the cell
/// unlocks it and it gets number 1. File › Save All (install tests read both records: the new values, no lock).
pub(super) fn param_lock_fields(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let doc = c("Child.SchDoc");
    let class = "LockedSignalClass";
    let numbering = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
            k(
                "Tools › Annotation › Number Schematic Sheets…",
                Step::Click(c("Number Schematic Sheets…")),
            ),
            k(
                "Sheet Numbering For Project window",
                Step::WaitLabel(c("Update Sheet Count"), 1),
            ),
            k("settle", Step::Frames(5)),
        ]
    };
    let auto = || {
        vec![
            k("Auto Sheet Number", Step::Click(c("Auto Sheet Number"))),
            k(
                "› Depth First",
                Step::Click(c("Sheets Hierarchical Structure - Depth First")),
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
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(doc.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the directive (6500,2000) mil",
            Step::ClickWorld(doc.clone(), 6500.0, 2000.0),
        ),
        k(
            "Properties shows Net Class Name",
            Step::WaitLabel(c("Net Class Name"), 1),
        ),
        k(
            "the locked name in Net Class Name and in the table",
            Step::WaitLabel(c(class), 2),
        ),
        k("the table is in view", Step::ScrollTo(c("Lock ClassName"))),
        k("settle", Step::Frames(3)),
        k("Parameters › unlock", Step::Click(c("Lock ClassName"))),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Net Class Name is a field",
            Step::ScrollToField(c(class)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › click Net Class Name",
            Step::ClickField(c(class)),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the name",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type Clocks", Step::Type(c("Clocks"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        k("settle", Step::Frames(5)),
    ];
    v.extend(numbering());
    v.extend(auto());
    v.extend([
        k(
            "the window names the locked number",
            Step::WaitLabel(c("Locked, not changed: SheetNumber of Top.SchDoc"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k(
            "Messages: one sheet changed, the locked one named",
            Step::WaitPrefix(c(
                "Number Schematic Sheets: 1 sheets changed (Child.SchDoc); locked, not changed: SheetNumber of Top.SchDoc",
            )),
        ),
    ]);
    v.extend(numbering());
    v.extend([
        k(
            "unlock the number of Top.SchDoc",
            Step::Click(c("Unlock SheetNumber of Top.SchDoc")),
        ),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(auto());
    v.extend([
        k(
            "1 sheets will change",
            Step::WaitLabel(c("1 sheets will change"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k(
            "Messages: Top.SchDoc changed",
            Step::WaitPrefix(c("Number Schematic Sheets: 1 sheets changed (Top.SchDoc)")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
