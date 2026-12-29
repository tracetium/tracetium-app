//! The ui-script of the net class options for bus sections and signal harnesses (QUEUE Q-487).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "netclassopts" => Some(net_class_options(arg)),
        _ => None,
    }
}

/// QUEUE Q-487: Project › Project Options…, tab Class Generation of the sample. Without the classes of the buses their
/// sections cannot be switched; with them both options are switched on, OK stores them and the window shows them
/// again (the install test checks the project file).
fn net_class_options(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let (buses, sections, harnesses) = (
        "Generate Net Classes for Buses",
        "Generate Separate Net Classes for Bus Sections",
        "Generate Net Classes for Named Signal Harnesses",
    );
    let title = c("Project Options – Demo.PrjPcb");
    let window = || {
        vec![
            k("Project", Step::Click(c("Project"))),
            k(
                "Project › Project Options…",
                Step::Click(c("Project Options…")),
            ),
            k("the window is open", Step::WaitLabel(title.clone(), 1)),
            k("no change", Step::WaitLabel(c("No option changed"), 1)),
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
            "Projects panel lists Child.SchDoc",
            Step::WaitLabel(c("Child.SchDoc"), 1),
        ),
    ];
    v.extend(window());
    v.extend([
        k("buses off", Step::Click(c(buses))),
        k(
            "the sections cannot be switched",
            Step::WaitEnabled(c(sections), false),
        ),
        k("buses on again", Step::Click(c(buses))),
        k(
            "the sections can be switched",
            Step::WaitEnabled(c(sections), true),
        ),
        k("sections on", Step::Click(c(sections))),
        k("harnesses on", Step::Click(c(harnesses))),
        k(
            "2 options changed",
            Step::WaitLabel(c("2 options changed – OK writes the project file"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k(
            "Messages: both are stored",
            Step::WaitContains(c(
                "Generate Separate Net Classes for Bus Sections on; Generate Net Classes for Named Signal Harnesses on",
            )),
        ),
    ]);
    v.extend(window());
    v.extend([
        k("sections off", Step::Click(c(sections))),
        k(
            "1 option changed: it was on",
            Step::WaitLabel(c("1 option changed – OK writes the project file"), 1),
        ),
        k("Cancel", Step::Click(c("Cancel"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k("settle", Step::Frames(5)),
    ]);
    v
}
