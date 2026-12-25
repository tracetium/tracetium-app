//! The ui-script of the Symbol Wizard (Q-509).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "symbolwizard").then(|| symbol_wizard(arg))
}

/// Tools › Symbol Wizard… in Sample.SchLib: the pins of a CSV file, a row with an unknown type repaired in the window,
/// two parts, Finish; the new part is then placed on Child.SchDoc and the sheet saved. The install tests check the part
/// in both files.
fn symbol_wizard(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let csv = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("pins.csv")
        .to_string_lossy()
        .to_string();
    let sheet = c("Child.SchDoc");
    vec![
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
            "Tools › Symbol Wizard… is off without a library",
            Step::WaitEnabled(c("Symbol Wizard…"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
        k(
            "Projects › double-click Sample.SchLib",
            Step::DoubleClick(c("Sample.SchLib"), false),
        ),
        k("Sample.SchLib tab open", Step::WaitTab(c("Sample.SchLib"))),
        k(
            "SCH Library › Symbol Wizard…",
            Step::Click(c("Symbol Wizard…")),
        ),
        k(
            "wizard: Finish is off without pins",
            Step::WaitEnabled(c("Finish"), false),
        ),
        k("settle", Step::Frames(5)),
        k(
            "wizard: CSV file field",
            Step::ClickFieldRightOf(c("CSV file:")),
        ),
        k("wizard: type the path of pins.csv", Step::Type(csv)),
        k("wizard: Load CSV", Step::Click(c("Load CSV"))),
        k(
            "wizard: the unknown type is named",
            Step::WaitLabel(c("unknown type \"analog\""), 1),
        ),
        k(
            "wizard: Finish stays off",
            Step::WaitEnabled(c("Finish"), false),
        ),
        k("wizard: Set Type (Passive)", Step::Click(c("Set Type"))),
        k(
            "wizard: 6 pins in 2 parts",
            Step::WaitLabel(c("6 pins, 2 parts"), 1),
        ),
        k("wizard: Name field", Step::ClickFieldRightOf(c("Name:"))),
        k("wizard: type the name", Step::Type(c("WIZ6"))),
        k("wizard: Finish", Step::Click(c("Finish"))),
        k(
            "Messages: Added WIZ6",
            Step::WaitPrefix(c("Added WIZ6 to ")),
        ),
        k(
            "wizard closed",
            Step::WaitGone(c("Symbol Wizard – Sample.SchLib")),
        ),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(sheet.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sheet.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part › WIZ6", Step::Click(c("WIZ6"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
        k(
            "sheet: click places the part",
            Step::ClickWorld(sheet.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]
}
