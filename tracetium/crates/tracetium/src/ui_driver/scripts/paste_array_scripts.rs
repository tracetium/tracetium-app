//! The ui-script of Paste Array on a board (QUEUE Q-506).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "pastearray").then(|| paste_array(arg))
}

/// QUEUE Q-506: R1 copied, Edit › Paste Special… › Paste Array…; a step of 0 is refused in words and the button waits;
/// three copies 5 mm apart follow the pointer, Esc drops them, then one click places R2, R3 and R4 as one undo step;
/// four copies in a full circle (first click = centre, second = first copy) are R5 to R8. File › Save; the install
/// tests count the parts and their designators in the saved file.
fn paste_array(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let all = || {
        k(
            "select the field's text",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        )
    };
    let click = |name: &str, x: f64, y: f64| k(name, Step::ClickWorld(c("Demo.PcbDoc"), x, y));
    let hover = |x: f64, y: f64| k("pointer", Step::HoverWorld(c("Demo.PcbDoc"), x, y));
    let field = |name: &str, text: &str| {
        vec![
            k(name, Step::ClickFieldRightOf(c(name))),
            all(),
            k(&format!("{name}: {text}"), Step::Type(c(text))),
        ]
    };
    let window = || {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k("Edit › Paste Special…", Step::Click(c("Paste Special…"))),
            k("Paste Array…", Step::Click(c("Paste Array…"))),
            k(
                "the window is open",
                Step::WaitLabel(c("Number of copies"), 1),
            ),
            k("settle", Step::Frames(3)),
        ]
    };
    let mut s = vec![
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
        k("settle (view fitted)", Step::Frames(10)),
        click("board: click pad 1 of R1 (570,600) mil", 570.0, 600.0),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Ctrl+C copies R1",
            Step::Key(egui::Key::C, egui::Modifiers::COMMAND),
        ),
    ];
    // a line
    s.extend(window());
    s.extend(field("Step X", "0"));
    s.extend([
        k(
            "the window says what is wrong",
            Step::WaitLabel(c("Step X and Step Y: 0 puts all copies in one place"), 1),
        ),
        k(
            "the button waits",
            Step::WaitEnabled(c("Place Array"), false),
        ),
    ]);
    s.extend(field("Step X", "5"));
    s.extend(field("Number of copies", "3"));
    let place = || {
        [
            k("Place Array", Step::Click(c("Place Array"))),
            k("the window closed", Step::WaitGone(c("Number of copies"))),
        ]
    };
    s.push(k(
        "the names of the copies",
        Step::WaitLabel(c("Designators: R2, R3, R4"), 1),
    ));
    s.extend(place());
    s.extend([
        hover(500.0, 1000.0),
        k("the copies follow the pointer", Step::Frames(3)),
        k(
            "Esc drops them",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "Messages say so",
            Step::WaitContains(c("Paste Array cancelled")),
        ),
    ]);
    s.extend(window());
    s.extend(place());
    s.extend([
        click("one click places R2, R3 and R4", 500.0, 1000.0),
        k(
            "Messages name them",
            Step::WaitContains(c("Paste Array: 3 copies placed (R2, R3, R4)")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step",
            Step::WaitLabel(c("Undo Paste Array  Ctrl+Z"), 1),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
    ]);
    // a circle
    s.extend(window());
    s.extend(field("Number of copies", "4"));
    s.extend([
        k("In a circle", Step::Click(c("In a circle"))),
        k("Full circle", Step::Click(c("Full circle"))),
        k("a quarter turn each", Step::ClickField(c("90"))),
    ]);
    s.extend(place());
    s.extend([
        k(
            "the status bar asks for the center",
            Step::WaitPrefix(c("Paste Array: click the center of the circle")),
        ),
        click("the center of the circle", 1300.0, 300.0),
        hover(1500.0, 300.0),
        k("the circle follows the pointer", Step::Frames(3)),
        click("the first copy", 1500.0, 300.0),
        k(
            "Messages name them",
            Step::WaitContains(c("Paste Array: 4 copies placed (R5, R6, R7, R8)")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(3)),
    ]);
    s
}
