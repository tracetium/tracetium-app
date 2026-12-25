//! The ui-script of the pictures a sheet names but does not hold.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "sheetpictures" => Some(linked_pictures(arg)),
        _ => None,
    }
}

/// `install_steps.json` changes Top.SchDoc of the sample (test input only): its logo is a picture beside the sheet with
/// Keep Aspect in a square frame, and another picture is nowhere. The first is drawn, the second has no placeholder;
/// File › Smart PDF… then writes the page on which the install test measures the grown frame and reads the text of the
/// missing picture. Nothing is saved.
fn linked_pictures(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let top = || c("Top.SchDoc");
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
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top())),
        k(
            "Top.SchDoc: the picture beside the sheet is drawn",
            Step::WaitImages(top(), 1),
        ),
        k(
            "Top.SchDoc: no placeholder",
            Step::WaitUnsupported(top(), 0),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Smart PDF…", Step::Click(c("Smart PDF…"))),
        k("settle (PDF written)", Step::Frames(15)),
    ]
}
