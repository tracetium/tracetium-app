//! The ui-script of the special strings no file stores: date, project, variant, path (QUEUE Q-383).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "systexts" => system_texts(arg),
        _ => None,
    }
}

/// What the text of the title block is changed to; the install tests read it back from the saved sheet.
const STORED: &str = "=ProjectName+' '+VariantName+' '+CurrentDate";

/// QUEUE Q-383: Top.SchDoc; the text `=Title` becomes [`STORED`]. Find Text, which searches what the sheet shows, finds
/// the project's file name, the variant and a date in it; File › Save keeps the text as typed.
fn system_texts(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let top = c("Top.SchDoc");
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let key = |path: &str, key: egui::Key| k(path, Step::Key(key, egui::Modifiers::NONE));
    let command = |path: &str, key: egui::Key| k(path, Step::Key(key, egui::Modifiers::COMMAND));
    Some(vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k(
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top.clone(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "click the text =Title",
            Step::ClickWorld(top.clone(), 8250.0, 840.0),
        ),
        k("it is selected", Step::WaitSelected(top.clone(), 1)),
        k("Properties › Text", Step::ClickFieldRightOf(c("Text"))),
        k("settle (field focused)", Step::Frames(5)),
        command("Ctrl+A selects the field", egui::Key::A),
        k("type the expression", Step::Type(c(STORED))),
        key("Enter takes it", egui::Key::Enter),
        k("settle", Step::Frames(5)),
        k(
            "the title block has values, one text stays marked",
            Step::WaitSpecial(top.clone(), 2, 1),
        ),
        command("Ctrl+F", egui::Key::F),
        label("Find Text shown", "Text to find"),
        click("Wildcards", "Wildcards * ?"),
        k(
            "Find Text › the text field",
            Step::ClickFieldRightOf(c("Text to find")),
        ),
        k(
            "type what the sheet shows",
            Step::Type(c("Demo.PrjPcb [No Variations] ??.??.20??")),
        ),
        key("Enter", egui::Key::Enter),
        k(
            "Messages: found in the text of the title block",
            Step::WaitContains(c("20??\" – 1 match in 1 sheet")),
        ),
        key("Esc closes the window", egui::Key::Escape),
        k("Find Text gone", Step::WaitGone(c("Text to find"))),
        click("File", "File"),
        click("File › Save All", "Save All"),
        k("settle", Step::Frames(10)),
    ])
}
