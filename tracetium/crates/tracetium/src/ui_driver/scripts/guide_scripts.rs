//! The ui-script of the light bulb, the quick guides and the welcome tour.
use super::*;
use tr_ui::{guides, tour};

/// The scripts of this module by name.
pub(super) fn script(name: &str, _arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "tour" => Some(tour_and_guides()),
        _ => None,
    }
}

/// The first start of the installed program (its config folder is new): the tour shows itself, every card comes up, the
/// last one leads to the guides; a search unfolds the guide, which shows the newer text of the web; the light bulb
/// closes and opens them; the Help menu starts the tour again and Esc ends it.
fn tour_and_guides() -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let mut steps = Vec::new();
    let n = tour::CARDS.len();
    for (i, card) in tour::CARDS.iter().enumerate() {
        let what = format!("tour card {}: {}", i + 1, card.title);
        steps.push((what, Step::WaitLabel(card.text.into(), 1)));
        if i + 1 < n {
            steps.push(k("Next", Step::Click(c("Next"))));
        }
    }
    let path = guides::shown_path(&["File", "Fabrication Outputs", "Gerber Files + NC Drill"]);
    let first = tour::CARDS[0].text;
    let escape = || Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
    steps.extend([
        k(
            "last card › Show the Guides",
            Step::Click(c("Show the Guides")),
        ),
        k(
            "the guides are open",
            Step::WaitLabel(c("Create a project"), 1),
        ),
        k("the search field", Step::ClickField(c("Search the guides"))),
        k("search: gerber", Step::Type(c("gerber"))),
        k("the guide with the menu path", Step::WaitLabel(path, 1)),
        k(
            "a sentence that is newer on the web (a stand-in, no connection)",
            Step::WaitLabel(format!("3. {}", crate::web_guides::STAND_IN.1), 1),
        ),
        k(
            "the light bulb closes the guides",
            Step::Click(c(guides::BULB_LABEL)),
        ),
        k(
            "guides closed",
            Step::WaitGone(c("Make the production files")),
        ),
        k(
            "the light bulb opens them",
            Step::Click(c(guides::BULB_LABEL)),
        ),
        k(
            "guides open again",
            Step::WaitLabel(c("Make the production files"), 1),
        ),
        k("Esc closes them", escape()),
        k(
            "guides closed by Esc",
            Step::WaitGone(c("Make the production files")),
        ),
        k("Help", Step::Click(c("Help"))),
        k("Help › Welcome Tour…", Step::Click(c(tour::MENU_LABEL))),
        k("the tour starts again", Step::WaitLabel(c(first), 1)),
        k("Esc ends the tour", escape()),
        k("tour closed", Step::WaitGone(c(first))),
    ]);
    steps
}
