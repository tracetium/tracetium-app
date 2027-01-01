//! ui-script of Tools › Parameter Manager… (QUEUE Q-410); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-410: File › Open Project by Path… the sample, no sheet opened, Tools › Parameter Manager…: R1 with its
/// Comment 10k; Add Column… Tolerance with the value 1% for every part, the cell changed to 5%; Add Column… Draft
/// without a value, its open cell filled, the column removed again; Rename Column… Tolerance to Accuracy; Apply
/// writes one parameter of one sheet (Messages row); screenshot parammgr.png; OK closes; File › Save All (the install
/// tests read the one new parameter from Child.SchDoc).
pub(super) fn param_table(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let settle = || k("settle", Step::Frames(4));
    let column = |name: &str, command: &str| {
        vec![
            k(
                &format!("{name} › …"),
                Step::Click(format!("Column menu {name}")),
            ),
            settle(),
            k(&format!("… › {command}"), Step::Click(c(command))),
            settle(),
        ]
    };
    let shot = std::path::Path::new(arg)
        .parent()
        .and_then(|d| d.parent())
        .unwrap_or(std::path::Path::new("."))
        .join("parammgr.png")
        .to_string_lossy()
        .to_string();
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
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Parameter Manager…",
            Step::Click(c("Parameter Manager…")),
        ),
        k(
            "R1 is listed, no sheet was opened",
            Step::WaitLabel(c("R1 Comment: 10k"), 1),
        ),
        k("nothing to apply", Step::WaitEnabled(c("Apply"), false)),
        k("Add Column…", Step::Click(c("Add Column…"))),
        settle(),
        k("type the name", Step::Type(c("Tolerance"))),
        key("Tab", egui::Key::Tab),
        settle(),
        k("type the value", Step::Type(c("1%"))),
        key("Enter", egui::Key::Enter),
        k(
            "every part has 1%",
            Step::WaitLabel(c("R1 Tolerance: 1%"), 1),
        ),
        k("click the cell", Step::Click(c("R1 Tolerance: 1%"))),
        settle(),
        k("type over it", Step::Type(c("5%"))),
        key("Enter", egui::Key::Enter),
        k("the cell is 5%", Step::WaitLabel(c("R1 Tolerance: 5%"), 1)),
        k("Add Column…", Step::Click(c("Add Column…"))),
        settle(),
        k("type the name", Step::Type(c("Draft"))),
        key("Enter (no value)", egui::Key::Enter),
        settle(),
        k("the first cell is open: type", Step::Type(c("x"))),
        key("Enter", egui::Key::Enter),
        k("the cell is x", Step::WaitLabel(c("R1 Draft: x"), 1)),
    ];
    v.extend(column("Draft", "Remove Column"));
    v.push(k("Draft is gone", Step::WaitGone(c("Column Draft"))));
    v.extend([
        k("Apply", Step::Click(c("Apply"))),
        k(
            "Messages: one parameter",
            Step::WaitLabel(
                c("Parameter Manager: 1 parameter changed on 1 sheet (Child.SchDoc)"),
                1,
            ),
        ),
    ]);
    v.extend(column("Tolerance", "Rename Column…"));
    v.extend([
        k("type the new name", Step::Type(c("Accuracy"))),
        key("Enter", egui::Key::Enter),
        k(
            "one column waits",
            Step::WaitLabel(c("Waiting for OK or Apply: 1 renamed column"), 1),
        ),
        settle(),
        k(
            "screenshot parammgr.png (next to the sample folder)",
            Step::SaveShot(shot),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(c("Column Accuracy"))),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("settle (saved)", Step::Frames(10)),
    ]);
    Some(v)
}
