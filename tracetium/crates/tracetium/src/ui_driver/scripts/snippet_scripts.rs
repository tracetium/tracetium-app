//! The ui-script of the snippets (Q-496).
use super::*;
use tr_ui::snippets::{DELETE_BUTTON, INSERT_LABEL, SAVE_LABEL};

const SHEET: &str = "Child.SchDoc";
const BOARD: &str = "Demo.PcbDoc";

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "snippets" => Some(snippets(arg)),
        _ => None,
    }
}

/// A sheet and a board saved whole as snippets, each inserted twice from the panel and saved; the search of the panel; the
/// question before a file is deleted, answered with Cancel. The snippets folder is the one below the step's own
/// Documents folder and does not exist at the start.
fn snippets(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let ctrl = |key| Step::Key(key, egui::Modifiers::COMMAND);
    let mut steps = vec![
        k("File", Step::Click(c("File"))),
        k(
            "Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("the path field", Step::ClickTextInput),
        k("the path", Step::Type(arg.to_string())),
        k("Open", Step::Click(c("Open"))),
        k("the project", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Snippet ⏵", Step::Click(c("Snippet ⏵"))),
        k(
            "nothing to save yet",
            Step::WaitEnabled(c(SAVE_LABEL), false),
        ),
        k("Insert Snippet…", Step::Click(c(INSERT_LABEL))),
        k(
            "the panel is empty",
            Step::WaitContains(c("No snippets yet")),
        ),
    ];
    for (doc, name, at, to) in [
        (
            SHEET,
            "Filter",
            (500.0, 7000.0),
            [(3500.0, 3000.0), (6500.0, 3000.0)],
        ),
        (
            BOARD,
            "Cell",
            (60.0, 60.0),
            [(450.0, 350.0), (550.0, 250.0)],
        ),
    ] {
        // the empty panel has a button of the same name
        let nth = usize::from(doc == SHEET);
        steps.extend([
            k(doc, Step::DoubleClick(c(doc), false)),
            k("the document", Step::WaitTab(c(doc))),
            k("view fitted", Step::Frames(10)),
            k("pointer on it", Step::HoverWorld(c(doc), at.0, at.1)),
            k("Ctrl+A", ctrl(egui::Key::A)),
            k("Edit", Step::Click(c("Edit"))),
            k("Edit › Snippet ⏵", Step::Click(c("Snippet ⏵"))),
            k(
                "Save Selection as Snippet…",
                Step::ClickNth(c(SAVE_LABEL), nth),
            ),
            k("the window", Step::WaitLabel(c("Save Snippet"), 1)),
            k("its name", Step::Type(c(name))),
            k("can be saved", Step::WaitEnabled(c("Save Snippet"), true)),
            k("Save Snippet", Step::Click(c("Save Snippet"))),
            k("a row of the panel", Step::WaitLabel(c(name), 1)),
            k("the row", Step::Click(c(name))),
        ]);
        for (x, y) in to {
            steps.extend([
                k("Insert", Step::Click(c("Insert"))),
                k("to its place", Step::HoverWorld(c(doc), x, y)),
                k("placed", Step::ClickWorld(c(doc), x, y)),
            ]);
        }
        steps.push(k("Ctrl+S", ctrl(egui::Key::S)));
    }
    steps.extend([
        k("search", Step::ClickField(c(tr_ui::snippets::PANEL_HINT))),
        k("fil", Step::Type(c("fil"))),
        k("only the sheet is left", Step::WaitGone(c("Cell"))),
        k("the sheet", Step::Click(c("Filter"))),
        k("Delete…", Step::Click(c("Delete…"))),
        k("the question", Step::WaitLabel(c(DELETE_BUTTON), 1)),
        k("Cancel", Step::Click(c("Cancel"))),
        k("the window is closed", Step::WaitGone(c(DELETE_BUTTON))),
        k("the file is still there", Step::WaitLabel(c("Filter"), 1)),
    ]);
    steps
}
