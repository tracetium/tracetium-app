//! The ui-script of poured copper past the board outline (QUEUE Q-456); a module of its own (G22).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "pouredge").then(|| pour_past_edge(arg))
}

/// File › Open Project by Path… the sample, Demo.PcbDoc: a corner of the GND pour is dragged over the right edge of the board (x = 1574.8 mil).
/// File › Fabrication Outputs › Gerber Files + NC Drill and, after File › Save, Order PCB… name the pour whose copper
/// reaches past the outline. The install tests find the copper in the Gerber file of the bottom layer.
fn pour_past_edge(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let esc = |name: &str| k(name, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let fabrication = |item: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Fabrication Outputs",
                Step::ClickContains(c("Fabrication Outputs")),
            ),
            k(
                &format!("File › Fabrication Outputs › {item}"),
                Step::ClickContains(c(item)),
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
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "a click inside the GND pour (149.6, 129.9) mil selects it",
            Step::ClickWorld(pcb.clone(), 149.6063, 129.9213),
        ),
        k("the pour is selected", Step::WaitSelected(pcb.clone(), 1)),
        k(
            "drag its upper right corner over the board edge",
            Step::DragWorld(pcb.clone(), (1496.063, 1102.3622), (1610.0, 1102.3622)),
        ),
        k("settle (poured)", Step::Frames(5)),
    ];
    v.extend(fabrication("Gerber Files + NC Drill"));
    v.extend([
        k(
            "Messages: the copper past the outline",
            Step::WaitPrefix(c(
                "[Warning] Copper past the board outline: polygon pour GND_BOTTOM.",
            )),
        ),
        k("close the toast", Step::Click(c("Close toast"))),
        k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
    ]);
    v.extend(fabrication("Order PCB…"));
    v.extend([
        k(
            "the files of the package are listed",
            Step::WaitPrefix(c("In the package: ")),
        ),
        k(
            "the window says it before the package is saved",
            Step::WaitPrefix(c("Copper past the board outline: polygon pour GND_BOTTOM.")),
        ),
        esc("Esc closes the window"),
        k(
            "the window is closed",
            Step::WaitNoPrefix(c("In the package: ")),
        ),
    ]);
    v
}
