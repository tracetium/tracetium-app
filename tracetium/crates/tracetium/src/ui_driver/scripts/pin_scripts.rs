//! The ui-script of the IEEE symbols on pins (QUEUE Q-228).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "pinieee" => Some(pin_ieee(arg)),
        _ => None,
    }
}

/// Pin 1 of R1 on Child.SchDoc is an Input pin with the dot on its outer edge (the install tests change the record).
/// The sheet and the Smart PDF show both; R1 is moved and saved, and the install tests find the symbol in the record.
fn pin_ieee(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let child = c("Child.SchDoc");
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
        k(
            "Child.SchDoc: one pin symbol",
            Step::WaitPinIeee(child.clone(), 1),
        ),
        k(
            "Child.SchDoc: the arrow of the Input pin behind it",
            Step::WaitPinSyms(child.clone(), 1, 0, 0),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Smart PDF…", Step::Click(c("Smart PDF…"))),
        k("settle (PDF written)", Step::Frames(15)),
        k(
            "sheet: drag R1 1000 mil down",
            Step::DragWorld(child.clone(), (3000.0, 3000.0), (3000.0, 2000.0)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "the moved pin has its symbol",
            Step::WaitPinIeee(child.clone(), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
    ]
}
