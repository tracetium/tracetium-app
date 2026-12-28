//! The ui-script of Assembly › Put on Connected Board.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "mbmate").then(|| put_on(arg))
}

/// Both boards of the fixture are 80 × 30 mm at X 100..180, Y −80..−50 with J1 on the top side; MB2 starts 5 mm
/// right and 3 mm up. Put on MB1 it lies upside down, 10 mm between the boards, J1 over J1: X 30..110.
const START: &str =
    "2 boards, bounds X 100..185 Y -80..-50 Z -0.035..4.67 mm · yaw -30° pitch +55°";
const MATED: &str =
    "2 boards, bounds X 30..180 Y -80..-50 Z -0.035..13.235 mm · yaw -30° pitch +55°";

/// File › Open Project by Path… Stack.TrMbd (written by the install test; a direct connection joins J1 of both
/// boards) → Show: 3D → without a selected board Assembly › Put on Connected Board is greyed → Select board MB2 →
/// the command → the bounds, the line in Properties, one undo step → Ctrl+Z → the button Put on MB1 → File › Save.
/// The install tests read the placement in the saved file.
fn put_on(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let esc = || {
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        )
    };
    let file = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let command = "Put on Connected Board";
    let value = |what: &str, text: &str| {
        k(
            what,
            Step::WaitValue(c("Assembly 3D view"), text.to_string()),
        )
    };
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Stack.TrMbd tab", Step::WaitTab(c("Stack.TrMbd"))),
        k("Show: 3D", Step::Click(c("3D"))),
        value("3D view: the boards where the file has them", START),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "no board is selected: the command is greyed",
            Step::WaitEnabled(c(command), false),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Select board MB2",
            Step::Click(c("Select board MB2")),
        ),
        k("Board MB2", Step::WaitLabel(c("Board MB2"), 1)),
        k("Assembly", Step::Click(c("Assembly"))),
        k("Assembly › Put on Connected Board", Step::Click(c(command))),
        value("3D view: MB2 lies upside down on MB1", MATED),
        k(
            "Properties say what is on what and how far apart",
            Step::WaitContains(c(
                "MB2 is on MB1: MB2:J1 on MB1:J1. The boards are 10 mm apart",
            )),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step Put MB2 on MB1",
            Step::WaitLabel(c("Undo Put MB2 on MB1  Ctrl+Z"), 1),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k("Ctrl+Z", Step::Key(egui::Key::Z, egui::Modifiers::COMMAND)),
        value("3D view: MB2 is back", START),
        k(
            "Properties › Placement › Put on MB1",
            Step::Click(c("Put on MB1")),
        ),
        value("3D view: MB2 is on MB1 again", MATED),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(5)),
    ]
}
