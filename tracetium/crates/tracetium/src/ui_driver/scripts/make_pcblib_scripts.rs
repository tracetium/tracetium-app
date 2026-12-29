//! The ui-script of Make PCB Library (QUEUE Q-493).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "makepcblib" => Some(make_library(arg)),
        _ => None,
    }
}

/// QUEUE Q-493: File › Open Project by Path… the sample, its board; Design › Make PCB Library… proposes Demo.PcbLib,
/// Make Library writes it, adds it to the project and opens it; the command once more asks before it replaces the
/// file, and Replace does (the install tests read the library, the project file and the board).
fn make_library(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let command = "Make PCB Library…";
    let asks = "This library already exists. Replace it with the footprints of the board?";
    let intro = "Every different footprint of Demo.PcbDoc goes into the library once. The board does not change.";
    let library = c("Demo.PcbLib");
    vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k("open the board", Step::DoubleClick(c("Demo.PcbDoc"), false)),
        k("the board opened", Step::WaitTab(c("Demo.PcbDoc"))),
        click("Design", "Design"),
        click("Design › Make PCB Library…", command),
        label("the window says what it does", intro),
        k("nothing is there to replace", Step::WaitGone(c(asks))),
        click("Make Library", "Make Library"),
        k("the library opened", Step::WaitTab(library.clone())),
        k("the window is closed", Step::WaitGone(c(intro))),
        click("Design", "Design"),
        click("Design › Make PCB Library… again", command),
        label("the question before the file is replaced", asks),
        click("Cancel", "Cancel"),
        k("the window is closed", Step::WaitGone(c(asks))),
        click("Design", "Design"),
        click("Design › Make PCB Library… once more", command),
        label("the question is there again", asks),
        click("Replace", "Replace"),
        k(
            "the window is closed after Replace",
            Step::WaitGone(c(asks)),
        ),
        k("the library is still open", Step::WaitTab(library)),
        k("settle", Step::Frames(10)),
    ]
}
