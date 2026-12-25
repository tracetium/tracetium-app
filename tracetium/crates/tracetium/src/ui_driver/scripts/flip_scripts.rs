//! The ui-script of Edit › Move › Flip Selection.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "flipsel" => Some(flip_selection(arg)),
        _ => None,
    }
}

/// The sample board: the command is off with nothing selected; R1 is locked, No leaves it, Yes flips it and it stays
/// locked. Saved: install_test counts one more part on the bottom.
fn flip_selection(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let pcb = c("Demo.PcbDoc");
    const ASK: &str = "Selection includes locked items. Continue?";
    let escape = || {
        let key = Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
        k("close the menu (Escape)", key)
    };
    let menu = || {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k("Edit › Move", Step::ClickContains(c("Move"))),
        ]
    };
    let flip = || {
        let mut v = menu();
        v.push(k(
            "Edit › Move › Flip Selection",
            Step::Click(c("Flip Selection")),
        ));
        v
    };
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
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ];
    v.extend(menu());
    v.extend([
        k(
            "nothing selected: Flip Selection is disabled",
            Step::WaitEnabled(c("Flip Selection"), false),
        ),
        escape(),
        escape(),
        k(
            "board: click pad 1 of R1",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Properties › Locked", Step::Click(c("Locked"))),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(flip());
    v.extend([
        k("the question about the lock", Step::WaitLabel(c(ASK), 1)),
        k("No", Step::Click(c("No"))),
        k("the question is gone", Step::WaitGone(c(ASK))),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "nothing was flipped: Edit shows Undo Lock",
            Step::WaitLabel(c("Undo Lock  Ctrl+Z"), 1),
        ),
        escape(),
    ]);
    v.extend(flip());
    v.extend([
        k("the question again", Step::WaitLabel(c(ASK), 1)),
        k("Yes", Step::Click(c("Yes"))),
        k("settle (flipped)", Step::Frames(5)),
        k(
            "Properties › Layer shows Bottom Layer",
            Step::WaitLabel(c("Bottom Layer"), 2),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Flip Selection",
            Step::WaitLabel(c("Undo Flip Selection  Ctrl+Z"), 1),
        ),
        escape(),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        escape(),
        k("settle", Step::Frames(5)),
    ]);
    v
}
