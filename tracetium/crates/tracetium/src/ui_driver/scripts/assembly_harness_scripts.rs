//! The ui-script of the harnesses of a multi-board assembly.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "mbharn").then(|| connect_with_harness(arg))
}

/// File › Open Project by Path… Stack.TrMbd (written by the install test; a direct connection joins J1 of both
/// boards) → Assembly › Connect with Harness is greyed → the connection picked in the block view → the command → the
/// cable W1 in the block view, its connectors and wires in the table, one undo step → wire 1 gets the colour red, all
/// three wires 0.35 mm² in the table → Check Assembly names the
/// three pairs of differently named nets → Show: 3D, Properties › Add Point and its Z 40 mm lead the cable by hand →
/// Assembly › Add Harness File… takes the same file as W2 → Del removes W2 → MB2 up to
/// Z 60 mm → Take Lengths from 3D → File › Save →
/// Assembly › Wire List. The install tests read the saved assembly, the harness file and the two tables.
fn connect_with_harness(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let esc = || {
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        )
    };
    let settle = || k("settle", Step::Frames(3));
    let file = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let command = "Connect with Harness";
    let connection = "Connection MB1:J1 – MB2:J1";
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
        k("no harnesses yet", Step::WaitLabel(c("Harnesses (0)"), 1)),
        k(
            "the empty table: a file can be added",
            Step::WaitEnabled(c("+ Add Harness File…"), true),
        ),
        k(
            "the empty table: nothing is selected to connect",
            Step::WaitEnabled(c("Connect Selected with Harness"), false),
        ),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "nothing is selected: the command is greyed",
            Step::WaitEnabled(c(command), false),
        ),
        esc(),
        settle(),
        k(
            "block view: the direct connection",
            Step::Click(c(connection)),
        ),
        k(
            "the button of the empty table is for the selected connection",
            Step::WaitEnabled(c("Connect Selected with Harness"), true),
        ),
        k("Assembly", Step::Click(c("Assembly"))),
        k("Assembly › Connect with Harness", Step::Click(c(command))),
        k(
            "block view: the cable W1",
            Step::WaitLabel(c("Cable W1"), 1),
        ),
        k(
            "the connection is gone",
            Step::WaitLabel(c("Connections (0)"), 1),
        ),
        k(
            "Messages say what was made",
            Step::WaitContains(c(
                "Harness W1 connects MB1:J1 and MB2:J1 with 3 wires, file Harnesses/W1.TrHar.",
            )),
        ),
        k(
            "Harnesses: both ends are plugged in",
            Step::WaitLabel(c("P1 → MB1:J1, P2 → MB2:J1"), 1),
        ),
        k("the last wire", Step::WaitLabel(c("P2.3"), 1)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step Add Harness W1",
            Step::WaitLabel(c("Undo Add Harness W1  Ctrl+Z"), 1),
        ),
        esc(),
        settle(),
        k("the colour of wire 1", Step::ClickField(c("P1.1 colour"))),
        k("type red", Step::Type(c("red"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        settle(),
        k("Select All Wires", Step::Click(c("Select All Wires"))),
        settle(),
        k(
            "the cross-section of wire 1",
            Step::ClickField(c("P1.1 cross-section")),
        ),
        k("type 0.35", Step::Type(c("0.35"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        settle(),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step for the three wires",
            Step::WaitLabel(c("Undo Change Cross-section of 3 Wires of W1  Ctrl+Z"), 1),
        ),
        esc(),
        settle(),
        k("Check Assembly", Step::Click(c("Check Assembly"))),
        k(
            "the check finds only nets of different names",
            Step::WaitLabel(c("Last check: 3 info"), 1),
        ),
        k("Show: 3D", Step::Click(c("3D"))),
        k(
            "Properties: the cable is laid",
            Step::WaitLabel(c("Laid by the program"), 1),
        ),
        k("Add Point", Step::Click(c("Add Point"))),
        k(
            "the cable has a point",
            Step::WaitLabel(c("Remove W1 point 1"), 1),
        ),
        k("settle (laid again)", Step::Frames(20)),
        k("its field Z", Step::ClickField(c("W1 point 1 Z"))),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k("type 40", Step::Type(c("40"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        settle(),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step Move Route Point",
            Step::WaitLabel(c("Undo Move Route Point of W1  Ctrl+Z"), 1),
        ),
        esc(),
        k("Show: Both", Step::Click(c("Both"))),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Add Harness File…",
            Step::Click(c("Add Harness File…")),
        ),
        k("Add Harness File › path field", Step::ClickTextInput),
        k(
            "Add Harness File › type the file",
            Step::Type(c("Harnesses/W1.TrHar")),
        ),
        k(
            "Add Harness File › Add Harness",
            Step::Click(c("Add Harness")),
        ),
        k(
            "the same file as W2, nothing plugged in",
            Step::WaitLabel(c("P1 not plugged in, P2 not plugged in"), 1),
        ),
        settle(),
        k(
            "Del removes the selected harness W2",
            Step::Key(egui::Key::Delete, egui::Modifiers::NONE),
        ),
        k(
            "one harness is left",
            Step::WaitLabel(c("Harnesses (1)"), 1),
        ),
        k("the row of MB2", Step::Click(c("MB2"))),
        settle(),
        k(
            "Properties: Placement Z",
            Step::ClickField(c("Placement Z")),
        ),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k(
            "type 60: room for the cable between the boards",
            Step::Type(c("60")),
        ),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        settle(),
        k("Show: 3D lays the cable again", Step::Click(c("3D"))),
        k("settle", Step::Frames(60)),
        k("Show: Both", Step::Click(c("Both"))),
        k("the row of W1", Step::Click(c("Harness W1"))),
        settle(),
        k(
            "Take Lengths from 3D",
            Step::Click(c("Take Lengths from 3D")),
        ),
        settle(),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step for the three lengths",
            Step::WaitLabel(c("Undo Take Lengths of 3 Wires of W1 from 3D  Ctrl+Z"), 1),
        ),
        esc(),
        settle(),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("Assembly", Step::Click(c("Assembly"))),
        k("Assembly › Wire List", Step::Click(c("Wire List"))),
        k(
            "both tables are written",
            Step::WaitContains(c("Wire List written · 2 files")),
        ),
        k("settle", Step::Frames(5)),
    ]
}
