//! The ui-script of a copy from one sheet to another.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "copysheet" => Some(copysheet(arg)),
        _ => None,
    }
}

/// All of Top.SchDoc, with its embedded logo, copied to Child.SchDoc, whose font has another size; both sheets saved.
fn copysheet(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let ctrl = |key| Step::Key(key, egui::Modifiers::COMMAND);
    let (from, to) = ("Top.SchDoc", "Child.SchDoc");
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
    ];
    let open = |doc: &str| {
        [
            k(doc, Step::DoubleClick(c(doc), false)),
            k("the document", Step::WaitTab(c(doc))),
            k("view fitted", Step::Frames(10)),
            k("pointer on it", Step::HoverWorld(c(doc), 5000.0, 6500.0)),
        ]
    };
    steps.extend(open(from));
    steps.extend([
        k("Ctrl+A", ctrl(egui::Key::A)),
        k("Edit", Step::Click(c("Edit"))),
        k("Copy", Step::Click(c("Copy  Ctrl+C"))),
    ]);
    steps.extend(open(to));
    steps.extend([
        k("Ctrl+V", Step::PasteKey),
        k("pasted", Step::Frames(10)),
        k("Ctrl+S", ctrl(egui::Key::S)),
        k("saved", Step::Frames(10)),
    ]);
    steps
}
