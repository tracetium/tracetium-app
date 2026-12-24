//! ui-script of damaged files (QUEUE Q-250); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-250: the sample project with two damaged libraries (test input, `install_steps.json`): the list of
/// Sample.SchLib names a component the file does not have, a footprint of Sample.PcbLib has a wrong name length. Each
/// library opens from the Projects panel and Messages says what could not be read. Nothing is saved.
pub(super) fn damaged_libraries(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let open = |doc: &str, says: &str| {
        vec![
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
            k(
                &format!("Messages: {doc} is damaged"),
                Step::WaitPrefix(format!(
                    "[Warning] {doc}: damaged, not everything could be read – {says}"
                )),
            ),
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
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
    ];
    v.extend(open("Sample.SchLib", "REX: in the library's list"));
    v.extend(open(
        "Sample.PcbLib",
        "/R0603: the length of the name in its data is wrong",
    ));
    Some(v)
}
