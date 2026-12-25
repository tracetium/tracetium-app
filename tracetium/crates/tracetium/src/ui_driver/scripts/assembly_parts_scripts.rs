//! The ui-script of the mechanical parts of a multi-board assembly.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "mbpart").then(|| add_a_part(arg))
}

/// File › Open Project by Path… Stack.TrMbd (written by the install test) → Assembly › Add Mechanical Part… → the
/// STEP file in the folder of the assembly, twice → Del removes the second one → Show: 3D → Properties give the first
/// one a name, a colour, 40 % opacity and the place Z 60 mm, each one undo step → a colour that is none is refused with
/// the reason → File › Save → Export STEP → Assembly BOM. The install tests read the saved assembly and both exports.
fn add_a_part(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |what: &str, key: egui::Key| k(what, Step::Key(key, egui::Modifiers::NONE));
    let settle = || k("settle", Step::Frames(3));
    let file = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Stack.TrMbd tab", Step::WaitTab(c("Stack.TrMbd"))),
        k(
            "no mechanical parts yet",
            Step::WaitLabel(c("Mechanical Parts (0)"), 1),
        ),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Add Mechanical Part…",
            Step::Click(c("Add Mechanical Part…")),
        ),
        k(
            "the STEP file in the folder of the assembly",
            Step::Click(c("Mechanics/Case.step")),
        ),
        k("it is a part", Step::WaitLabel(c("Added Case"), 1)),
        settle(),
        k("the same file again", Step::ClickTextInput),
        k("type its path", Step::Type(c("Mechanics/Case.step"))),
        k("Add Part", Step::Click(c("Add Part"))),
        k(
            "with a name of its own",
            Step::WaitLabel(c("Added Case 2"), 1),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "both are in the table",
            Step::WaitLabel(c("Mechanical Parts (2)"), 1),
        ),
        settle(),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Remove Mechanical Part",
            Step::Click(c("Remove Mechanical Part  Del")),
        ),
        k(
            "one part is left",
            Step::WaitLabel(c("Mechanical Parts (1)"), 1),
        ),
        k("its row", Step::Click(c("Part Case"))),
        settle(),
        k("Show: 3D", Step::Click(c("3D"))),
        k(
            "the box is drawn with the boards",
            Step::WaitValue(
                c("Assembly 3D view"),
                c(
                    "2 boards, bounds X -0.8..185 Y -80..0.4 Z -0.035..4.67 mm, 1 mechanical part · yaw -30° pitch +55°",
                ),
            ),
        ),
    ];
    for (field, text, undo) in [
        ("Part name", "Housing", "Undo Rename Part Case  Ctrl+Z"),
        (
            "Part colour",
            "#c04020",
            "Undo Set Colour of Housing  Ctrl+Z",
        ),
        ("Part opacity", "40", "Undo Set Opacity of Housing  Ctrl+Z"),
        ("Placement Z", "60", "Undo Move Housing  Ctrl+Z"),
    ] {
        v.extend([
            k(&format!("Properties: {field}"), Step::ClickField(c(field))),
            k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
            k(&format!("type {text}"), Step::Type(c(text))),
            key("Enter", egui::Key::Enter),
            settle(),
            k("Edit", Step::Click(c("Edit"))),
            k("one undo step", Step::WaitLabel(c(undo), 1)),
            key("close the menu (Escape)", egui::Key::Escape),
            settle(),
        ]);
    }
    v.extend([
        k(
            "the box is 60 mm up",
            Step::WaitValue(
                c("Assembly 3D view"),
                c(
                    "2 boards, bounds X -0.8..185 Y -80..0.4 Z -0.035..60.45 mm, 1 mechanical part · yaw -30° pitch +55°",
                ),
            ),
        ),
        k("nothing collides", Step::WaitLabel(c("No collisions"), 1)),
        k(
            "Properties: Part opacity",
            Step::ClickField(c("Part opacity")),
        ),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k("type 0", Step::Type(c("0"))),
        key("Enter", egui::Key::Enter),
        k(
            "refused with the reason",
            Step::WaitLabel(c("Type a number from 1 to 100"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
        // the part is in the STEP file and in the bill of materials of the assembly
        k("Export STEP", Step::Click(c("Export STEP"))),
        k(
            "the STEP file is written",
            Step::WaitContains(c("Assembly STEP written")),
        ),
        k("Assembly BOM", Step::Click(c("Assembly BOM"))),
        k(
            "the bill of materials is written",
            Step::WaitContains(c("Assembly BOM written · 5 parts in 3 lines")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v
}
