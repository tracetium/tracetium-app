//! ui-script of Project › Variants › Manage Variants… (QUEUE Q-494).
use super::*;

pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "variants" => manage(arg),
        _ => None,
    }
}

/// QUEUE Q-494: File › Open Project by Path… the sample; Manage Variants… shows R1 left out of one variant and with an
/// alternate part in the other. Add Variant… Lite without R1; Copy Variant… "Lite copy" that fits R1 with the Comment
/// 47k; Apply; Undo Last Apply and Redo Last Apply; the column head chooses Without R1 and Remove Variant of its
/// right-click menu takes it away; OK. Then Lite is the
/// current variant and the 3D view of the board says that one part is left out. The install tests read the variants
/// from the project file; screenshot variants.png.
fn manage(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let click = |label: &str| k(label, Step::Click(c(label)));
    let sees = |label: &str| k(&format!("sees: {label}"), Step::WaitLabel(c(label), 1));
    let settle = || k("settle", Step::Frames(4));
    let shot = std::path::Path::new(arg)
        .parent()
        .and_then(|d| d.parent())
        .unwrap_or(std::path::Path::new("."))
        .join("variants.png")
        .to_string_lossy()
        .to_string();
    let pcb = c("Demo.PcbDoc");
    Some(vec![
        click("File"),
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
        click("Project"),
        k("Project › Variants", Step::Click(c("Variants ⏵"))),
        click("Manage Variants…"),
        sees("R1 in Without R1: Not Fitted"),
        sees("R1 in R1 22k: Alternate: 22k"),
        k("nothing to apply", Step::WaitEnabled(c("Apply"), false)),
        click("Add Variant…"),
        settle(),
        k("type the name", Step::Type(c("Lite"))),
        settle(),
        click("Add"),
        settle(),
        click("R1 in Lite: Fitted"),
        settle(),
        click("Not Fitted"),
        sees("R1 in Lite: Not Fitted"),
        click("Copy Variant…"),
        settle(),
        click("Copy"),
        settle(),
        click("R1 in Lite copy: Not Fitted"),
        settle(),
        click("Fitted"),
        settle(),
        k("the Comment of R1", Step::ClickField(c("10k"))),
        settle(),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k("type 47k", Step::Type(c("47k"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        sees("R1 in Lite copy: Fitted, 1 value"),
        settle(),
        k(
            "screenshot variants.png (next to the sample folder)",
            Step::SaveShot(shot),
        ),
        click("Apply"),
        sees("Project Variants: 4 variants stored in Demo.PrjPcb"),
        settle(),
        click("Undo Last Apply"),
        k("Lite is gone", Step::WaitGone(c("R1 in Lite: Not Fitted"))),
        settle(),
        click("Redo Last Apply"),
        sees("R1 in Lite: Not Fitted"),
        // tracetium-app#213-r1-4 / r1-7: the head of a column chooses its variant; its right-click menu removes it
        click("Variant Without R1"),
        k(
            "Rename Variant… works on it",
            Step::WaitEnabled(c("Rename Variant…"), true),
        ),
        k(
            "right-click the head Without R1",
            Step::RightClick(c("Variant Without R1")),
        ),
        settle(),
        k(
            "its menu › Remove Variant",
            Step::ClickNth(c("Remove Variant"), 1),
        ),
        k(
            "Without R1 is gone",
            Step::WaitGone(c("R1 in Without R1: Not Fitted")),
        ),
        click("OK"),
        k("the window is closed", Step::WaitGone(c("Add Variant…"))),
        click("Project"),
        k("Project › Variants", Step::Click(c("Variants ⏵"))),
        click("Lite"),
        sees("Current variant: Lite"),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(pcb)),
        k("settle (board fitted)", Step::Frames(10)),
        k("the layer bar's 3D", Step::Click(c("3D"))),
        k(
            "the 3D view leaves R1 out",
            Step::WaitContains(c("1 part of the variant not fitted")),
        ),
        settle(),
    ])
}
