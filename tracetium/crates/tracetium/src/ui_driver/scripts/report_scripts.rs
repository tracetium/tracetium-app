//! The ui-script of the board reports (Q-503).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "boardreports" => Some(board_reports(arg)),
        _ => None,
    }
}

/// Both commands of the Reports menu: off without a board, then Board Information… with its tables and
/// both exports, Net Lengths… with a click on a net that selects its copper and a sort by a head. The install tests
/// read the written files.
fn board_reports(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let click = |label: &str| (c(label), Step::Click(c(label)));
    let sees = |text: &str| (format!("shows {text}"), Step::WaitContains(c(text)));
    let escape = |what: &str| {
        let key = Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
        (c(what), key)
    };
    vec![
        click("Reports"),
        k(
            "Board Information… is off without a board",
            Step::WaitEnabled(c("Board Information…"), false),
        ),
        k(
            "Net Lengths… is off without a board",
            Step::WaitEnabled(c("Net Lengths…"), false),
        ),
        escape("close the menu"),
        click("File"),
        click("Open Project by Path…"),
        k("path field", Step::ClickTextInput),
        k("type the path", Step::Type(arg.to_string())),
        click("Open"),
        k("the project", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("the board", Step::DoubleClick(c("Demo.PcbDoc"), false)),
        k("board tab", Step::WaitTab(c("Demo.PcbDoc"))),
        k("settle", Step::Frames(10)),
        click("Reports"),
        click("Board Information…"),
        sees("Board width | "),
        click("Holes"),
        sees(" | Round | "),
        click("Unrouted"),
        k("settle", Step::Frames(3)),
        click("Objects"),
        sees("Surface pads | "),
        click("Export CSV"),
        sees("Board Information written · 6 files"),
        click("Export Excel"),
        sees("Board Information written · 1 file"),
        k(
            "Board Information in front",
            Step::ClickContains(c("Surface pads | ")),
        ),
        escape("Esc closes Board Information"),
        k("closed", Step::WaitGone(c("Holes"))),
        click("Reports"),
        click("Net Lengths…"),
        click("Sort by Net"),
        k("sorted", Step::Frames(5)),
        k("the row of SIG", Step::ClickContains(c("SIG | "))),
        k(
            "its copper is selected",
            Step::WaitContains(c("Tracks (1)")),
        ),
        click("Differential Pairs"),
        k("settle", Step::Frames(3)),
        click("Classes"),
        k("settle", Step::Frames(3)),
        click("Nets"),
        sees("GND | "),
        click("Export CSV"),
        sees("Net Lengths written · 3 files"),
        click("Export Excel"),
        sees("Net Lengths written · 1 file"),
    ]
}
