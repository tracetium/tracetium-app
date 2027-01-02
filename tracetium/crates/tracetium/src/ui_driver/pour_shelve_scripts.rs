//! The ui-script of a shelved polygon pour with a net (QUEUE Q-440); a module of its own (G22).
use super::super::*;

/// File › Open Project by Path… the sample, Demo.PcbDoc: a click selects the GND pour, Tools › Polygon Pours › Shelve
/// Selected, File › Save writes it. The saved board still offers Restore Shelved; the install tests read SHELVED=TRUE,
/// RESTORELAYER and RESTORENET=GND from the file.
pub(super) fn pour_shelve(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let esc = |name: &str| k(name, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let pours = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › Polygon Pours",
                Step::ClickContains(c("Polygon Pours ⏵")),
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
            "a click inside the GND pour (149.6,129.9) mil selects it",
            Step::ClickWorld(pcb.clone(), 149.6063, 129.9213),
        ),
        k("the pour is selected", Step::WaitSelected(pcb.clone(), 1)),
    ];
    v.extend(pours());
    v.extend([
        k(
            "Tools › Polygon Pours › Shelve Selected",
            Step::Click(c("Shelve Selected")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Shelve Polygon",
            Step::WaitLabel(c("Undo Shelve Polygon  Ctrl+Z"), 1),
        ),
        esc("close the menu (Escape)"),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
        k("File (again)", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc("close the menu (Escape)"),
    ]);
    v.extend(pours());
    v.extend([
        k(
            "Tools › Polygon Pours › Restore Shelved is offered for the saved pour",
            Step::WaitEnabled(c("Restore Shelved"), true),
        ),
        esc("close the submenu (Escape)"),
        esc("close the menu (Escape)"),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
