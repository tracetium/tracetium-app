//! The ui-scripts of the fabrication outputs; a module of its own for the G23 size ceiling of ui_driver.rs.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "testpoints" => test_points(arg),
        _ => None,
    }
}

/// File › Fabrication Outputs › Test Point Report of the sample board, whose via is a test point on both sides. The
/// install tests read the report and the 099 record of the netlist.
fn test_points(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    Some(vec![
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
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(c("Demo.PcbDoc"))),
        k("settle (view fitted)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Fabrication Outputs",
            Step::ClickContains(c("Fabrication Outputs")),
        ),
        k(
            "File › Fabrication Outputs › Test Point Report",
            Step::Click(c("Test Point Report")),
        ),
        k(
            "Messages: the four files of Demo written",
            Step::WaitPrefix(c("Test Point Report Demo: 4 files")),
        ),
        k("settle", Step::Frames(5)),
    ])
}
