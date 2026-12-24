//! The ui-script of the editor beta notice on a narrow canvas (QUEUE Q-310 step 3); a module of its own (G22, G23).
use super::*;

/// QUEUE Q-310 step 3: File › Open Project by Path… the sample, Top.SchDoc, then Demo.PcbDoc in a window so narrow that
/// the notice has no room beside the tool bar. On both canvases the notice and the bar keep clear of each other and the
/// text stays inside the notice; its Dismiss can still be clicked.
pub(super) fn narrow(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let mut s = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
    ];
    for doc in ["Top.SchDoc", "Demo.PcbDoc"] {
        s.extend([
            k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
            (
                format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            (format!("{doc} tab open"), Step::WaitTab(c(doc))),
            k("window 750 × 700", Step::SetWindowSize(750.0, 700.0)),
            k("settle", Step::Frames(10)),
            (
                format!("{doc}: notice clear of the tool bar, text inside it"),
                Step::WaitOverlaysClear(2),
            ),
            (
                format!("{doc}: the notice has its Dismiss"),
                Step::WaitLabel(c("Dismiss"), 1),
            ),
        ]);
    }
    s.extend([
        k("beta notice › Dismiss", Step::Click(c("Dismiss"))),
        k("beta notice gone", Step::WaitGone(c("Dismiss"))),
    ]);
    Some(s)
}
