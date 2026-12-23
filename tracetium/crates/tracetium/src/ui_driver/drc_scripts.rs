//! Ui-scripts of the design rule check; a module of its own for the G23 size ceiling of ui_driver.rs.
use super::*;

/// QUEUE Q-285: MoreViolations.PcbDoc – R1 and R2 stand 6 mil apart, their pads have no net. Design Rule Check: 9
/// errors, no Short-Circuit row. R2 dragged 20 mil to the left, its pad 1 onto pad 2 of R1: the next check lists the
/// short of the two pads (and their clearance). Edit › Undo Move: the row is gone after the next check; Edit › Redo:
/// it is back (the install tests read it in the report page).
pub(super) fn pin_short(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("MoreViolations.PcbDoc");
    let row = "[Short-Circuit] ";
    let project = std::path::Path::new(arg)
        .with_file_name("MoreViolations")
        .join("MoreViolations.PrjPcb")
        .to_string_lossy()
        .to_string();
    // the Design Rule Check window, Enter = Run, the toast with the count, closed again
    let check = |errors: &str| {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k(
                "Tools › Design Rule Check…",
                Step::Click(c("Design Rule Check…")),
            ),
            k(
                "Enter (default button: Run Design Rule Check)",
                Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
            ),
            k(
                &format!("toast: {errors}"),
                Step::WaitPrefix(format!("Toast: DRC finished · {errors}")),
            ),
            k("close the toast", Step::Click(c("Close toast"))),
            k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        ]
    };
    let edit = |item: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit › {item}"), Step::ClickContains(c(item))),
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
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows MoreViolations.PrjPcb",
            Step::WaitLabel(c("MoreViolations.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click MoreViolations.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("MoreViolations.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
    ];
    v.extend(check("9 errors"));
    v.extend([
        k("pads apart: no short", Step::WaitNoPrefix(c(row))),
        k(
            "click pad 2 of R2 (selects the component)",
            Step::ClickWorld(pcb.clone(), 1326.0, 200.0),
        ),
        k("R2 is selected", Step::WaitSelected(pcb.clone(), 1)),
        k(
            "drag R2 20 mil left, pad 1 onto pad 2 of R1",
            Step::DragWorld(pcb.clone(), (1326.0, 200.0), (1306.0, 200.0)),
        ),
    ]);
    v.extend(check("11 errors"));
    let touching = format!("{row}Pad R1-2 touches Pad R2-1");
    v.push(k("the short is listed", Step::WaitPrefix(touching.clone())));
    v.extend(edit("Undo Move"));
    v.extend(check("9 errors"));
    v.push(k("apart again: no short", Step::WaitNoPrefix(c(row))));
    v.extend(edit("Redo"));
    v.extend(check("11 errors"));
    v.push(k("the short is listed again", Step::WaitPrefix(touching)));
    Some(v)
}
