//! ui-script of Edit › Find Text… on sheets (QUEUE Q-408); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-408: File › Open Project by Path… the sample, Child.SchDoc in front, Edit › Find Text…, "LIN_TX" + Enter:
/// the sheet entry on Top.SchDoc comes to the front, selected; "sig" on the Current Document: the port of
/// Child.SchDoc after its tab is shown again; Match Case finds nothing; back on the project "10k": the comment of
/// R1; "1?k" only with Wildcards; Esc closes the window; Ctrl+F opens it again, Close closes it. Nothing is saved.
pub(super) fn find_text(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key, m: egui::Modifiers| k(name, Step::Key(kk, m));
    let none = egui::Modifiers::NONE;
    let (top, child) = (c("Top.SchDoc"), c("Child.SchDoc"));
    let head = |s: &str| k(&format!("Messages: {s}"), Step::WaitLabel(c(s), 1));
    // the text field keeps the keyboard: select its text, type another one, Enter
    let ask = |text: &str| {
        vec![
            key(
                "Ctrl+F (the text is selected)",
                egui::Key::F,
                egui::Modifiers::COMMAND,
            ),
            k("settle", Step::Frames(3)),
            k(&format!("type {text}"), Step::Type(c(text))),
            key("Enter", egui::Key::Enter, none),
        ]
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
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Find Text…", Step::Click(c("Find Text…  Ctrl+F"))),
        k("Find Text shown", Step::WaitLabel(c("Text to find"), 1)),
        k(
            "Find Next waits for a text",
            Step::WaitEnabled(c("Find Next"), false),
        ),
        k("type LIN_TX", Step::Type(c("LIN_TX"))),
        key("Enter", egui::Key::Enter, none),
        head("Find Text Demo: \"LIN_TX\" – 1 match in 1 sheet"),
        k(
            "Messages: the row of the sheet entry",
            Step::WaitPrefix(c("[Info] \"LIN_TX\" – Sheet Entry in Top.SchDoc at (")),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k(
            "the view is on the match",
            Step::WaitJumpFocus(top.clone(), true),
        ),
        k("the entry is selected", Step::WaitSelected(top.clone(), 1)),
    ];
    // R1's comment on the other sheet
    v.extend(ask("10k"));
    v.extend([
        head("Find Text Demo: \"10k\" – 1 match in 1 sheet"),
        k(
            "the view is on R1",
            Step::WaitJumpFocus(child.clone(), true),
        ),
        k(
            "the comment is selected",
            Step::WaitSelected(child.clone(), 1),
        ),
        k("Current Document", Step::Click(c("Current Document"))),
    ]);
    v.extend(ask("sig"));
    v.extend([
        head("Find Text Child.SchDoc: \"sig\" – 1 match in 1 sheet"),
        k("Match Case", Step::Click(c("Match Case"))),
        k("Find Next", Step::Click(c("Find Next"))),
        head("Find Text Child.SchDoc: \"sig\" – Not found"),
        k("Match Case off", Step::Click(c("Match Case"))),
    ]);
    v.extend(ask("1?k"));
    v.extend([
        head("Find Text Child.SchDoc: \"1?k\" – Not found"),
        k("Wildcards", Step::Click(c("Wildcards * ?"))),
        k("Find Next", Step::Click(c("Find Next"))),
        head("Find Text Child.SchDoc: \"1?k\" – 1 match in 1 sheet"),
        key("F3 (the only match again)", egui::Key::F3, none),
        k(
            "the window says where it is",
            Step::WaitLabel(c("1 of 1 match in 1 sheet"), 1),
        ),
        key("Esc closes the window", egui::Key::Escape, none),
        k("Find Text gone", Step::WaitGone(c("Text to find"))),
        key("Ctrl+F", egui::Key::F, egui::Modifiers::COMMAND),
        k("Find Text shown", Step::WaitLabel(c("Text to find"), 1)),
        k("Close", Step::Click(c("Close"))),
        k("Find Text gone", Step::WaitGone(c("Text to find"))),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
