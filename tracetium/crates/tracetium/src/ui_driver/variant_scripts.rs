//! ui-script of the outputs of a project variant (QUEUE Q-288); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-288: File › Open Project by Path… the sample, Project › Variants › Without R1; File › Fabrication Outputs ›
/// Order PCB… names the variant and saves the package; File › Fabrication Outputs › Gerber Files + NC Drill says that
/// the paste of one part is left out. install_test reads both paste files: the pads of R1 are not in them.
pub(super) fn order_variant(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let fabrication = |item: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Fabrication Outputs",
                Step::ClickContains(c("Fabrication Outputs")),
            ),
            k(
                &format!("File › Fabrication Outputs › {item}"),
                Step::Click(c(item)),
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(pcb)),
        k("settle (board fitted)", Step::Frames(10)),
        k("Project", Step::Click(c("Project"))),
        k("Project › Variants", Step::ClickContains(c("Variants"))),
        k(
            "Project › Variants › Without R1",
            Step::Click(c("Without R1")),
        ),
        k(
            "Messages: the current variant",
            Step::WaitLabel(c("Current variant: Without R1"), 1),
        ),
    ];
    v.extend(fabrication("Order PCB…"));
    v.extend([
        k(
            "the window names the variant",
            Step::WaitLabel(c("Board: Demo.PcbDoc · Variant: Without R1"), 1),
        ),
        k(
            "the files of the package are listed",
            Step::WaitPrefix(c("In the package: ")),
        ),
        k("Save Package", Step::Click(c("Save Package"))),
        k(
            "Messages: the package is saved",
            Step::WaitPrefix(c("Order PCB: package saved – ")),
        ),
        k("close the toast", Step::Click(c("Close toast"))),
        k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        k(
            "Esc closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "the window is closed",
            Step::WaitNoPrefix(c("In the package: ")),
        ),
    ]);
    v.extend(fabrication("Gerber Files + NC Drill"));
    v.push(k(
        "Messages: the paste of R1 is left out",
        Step::WaitLabel(
            c("[Info] No paste for 1 part the variant \"Without R1\" does not fit"),
            1,
        ),
    ));
    Some(v)
}
