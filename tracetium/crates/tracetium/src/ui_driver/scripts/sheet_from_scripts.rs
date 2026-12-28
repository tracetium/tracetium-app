//! The ui-script of Create Sheet Symbol From Sheet and Create Sheet From Sheet Symbol (QUEUE Q-382).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "sheetfrom" => sheet_from(arg),
        _ => None,
    }
}

/// QUEUE Q-382: Top.SchDoc; Design › Create Sheet Symbol From Sheet… › Child.SchDoc (1 port), a click places the symbol
/// U_Child with the entry SIG. The first symbol gets the file name Power.SchDoc (Properties); right-click › Create Sheet From
/// Sheet Symbol opens Power.SchDoc with the ports IN_POS and LIN_TX; File › Save All writes Top.SchDoc and asks for the
/// name of the new sheet (the install tests read both sheets and the project file).
fn sheet_from(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let top = c("Top.SchDoc");
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let key = |path: &str, key: egui::Key| k(path, Step::Key(key, egui::Modifiers::NONE));
    Some(vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top.clone(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        click("Design", "Design"),
        click(
            "Design › Create Sheet Symbol From Sheet…",
            "Create Sheet Symbol From Sheet…",
        ),
        label("the child sheet has one port", "1 port"),
        click("Place Symbol", "Place Symbol"),
        k(
            "the symbol is on the pointer",
            Step::WaitTool(c("SymbolFromSheet")),
        ),
        k(
            "a click places it",
            Step::ClickWorld(top.clone(), 5000.0, 6500.0),
        ),
        k("the tool ended", Step::WaitTool(c("None"))),
        k(
            "Messages names what was placed",
            Step::WaitContains(c("U_Child for Child.SchDoc placed with 1 sheet entry")),
        ),
        k(
            "click the first symbol",
            Step::ClickWorld(top.clone(), 2000.0, 4600.0),
        ),
        label("Properties shows its file", "File Name"),
        k(
            "Properties › File Name",
            Step::ClickFieldRightOf(c("File Name")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the field",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type the new file name", Step::Type(c("Power.SchDoc"))),
        key("Enter takes it", egui::Key::Enter),
        k("settle", Step::Frames(5)),
        k(
            "right-click the first symbol",
            Step::RightClickWorld(top.clone(), 2000.0, 4600.0),
        ),
        click(
            "context menu › Create Sheet From Sheet Symbol",
            "Create Sheet From Sheet Symbol",
        ),
        k("the new sheet is open", Step::WaitTab(c("Power.SchDoc"))),
        k(
            "Messages names the new sheet",
            Step::WaitContains(c("Power.SchDoc created with 2 ports")),
        ),
        click("File", "File"),
        click("File › Save All", "Save All"),
        label("the new sheet needs its name (Save As)", "Save As"),
        k("settle (window sized)", Step::Frames(10)),
        click("Save As › Save", "Save"),
        k("the window is closed", Step::WaitGone(c("Save As"))),
        k("settle", Step::Frames(10)),
    ])
}
