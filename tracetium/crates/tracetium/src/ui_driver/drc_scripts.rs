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

/// QUEUE Q-431: File › Open Project by Path… the sample, Demo.PcbDoc; Design › Rules…: New Rule of Acute Angle and of
/// SMD Neck-Down (the board has none; factory templates), Neck-Down 5 %; OK. Tools › Design Rule Check…: Batch Acute
/// Angle can be unticked and ticked (it was greyed), Run: both types are in the summary line, the track on pad R1-2
/// breaks the SMD Neck-Down rule. File › Save (install_test reads both rule records).
pub(super) fn angle_neck(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key, m: egui::Modifiers| k(name, Step::Key(kk, m));
    let none = egui::Modifiers::NONE;
    let pcb = c("Demo.PcbDoc");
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
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb)),
        k("settle (board fitted)", Step::Frames(10)),
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules…", Step::Click(c("Rules…"))),
        k(
            "the rules editor is open",
            Step::WaitPrefix(c("PCB Rules and Constraints Editor [")),
        ),
        k("settle (window shown)", Step::Frames(20)),
        k("tree › Acute Angle", Step::Click(c("Acute Angle rules"))),
        k("settle (grid shown)", Step::Frames(10)),
        k("New Rule", Step::Click(c("New Rule"))),
        k(
            "the new rule AcuteAngle is in the tree",
            Step::WaitLabel(c("Rule AcuteAngle"), 1),
        ),
        k(
            "tree › SMD Neck-Down",
            Step::Click(c("SMD Neck-Down rules")),
        ),
        k("settle (grid shown)", Step::Frames(10)),
        k("New Rule", Step::Click(c("New Rule"))),
        k("select the new rule", Step::Click(c("Rule SMDNeckDown"))),
        k("settle (form shown)", Step::Frames(10)),
        k("Neck-Down (%)", Step::ClickField(c("Neck-Down (%) field"))),
        key(
            "Ctrl+A (the whole value)",
            egui::Key::A,
            egui::Modifiers::COMMAND,
        ),
        k("type 5", Step::Type(c("5"))),
        key("Enter", egui::Key::Enter, none),
        k(
            "pending: 2 new",
            Step::WaitContains(c("Pending: 2 new, 0 changed, 0 deleted")),
        ),
        k("OK", Step::Click(c("OK"))),
        k(
            "the rules editor closed",
            Step::WaitNoPrefix(c("PCB Rules and Constraints Editor [")),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Design Rule Check…",
            Step::Click(c("Design Rule Check…")),
        ),
        k(
            "Design Rule Checker window is open",
            Step::WaitLabel(c("Run Design Rule Check"), 1),
        ),
        k("Rules To Check › sort by Rule", Step::Click(c("Rule"))),
        k("settle (sorted)", Step::Frames(10)),
        k(
            "Batch Acute Angle can be changed",
            Step::WaitEnabled(c("Batch Acute Angle"), true),
        ),
        k("untick it", Step::Click(c("Batch Acute Angle"))),
        k("settle", Step::Frames(3)),
        k("tick it again", Step::Click(c("Batch Acute Angle"))),
        k(
            "Run Design Rule Check",
            Step::Click(c("Run Design Rule Check")),
        ),
        k(
            "summary line: both types were checked",
            Step::WaitContains(c("Acute Angle 0, SMD To Corner 0")),
        ),
        k(
            "… SMD Neck-Down with one violation",
            Step::WaitContains(c("SMD Neck-Down 1, Height 0")),
        ),
        k(
            "the violation names the track, the pad and both shares",
            Step::WaitPrefix(c(
                "[SMD Neck-Down] Track (SIG) is 0.254 mm wide on Pad R1-2 (SIG) which is 0.889 mm across – 28.6 % > 5.0 %",
            )),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
    ])
}
