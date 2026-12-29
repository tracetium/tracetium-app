//! ui-script of the footprint of several parts at once: Properties of a multi-selection and the Footprint column of
//! Tools › Parameter Manager….
use super::*;

pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "footprints").then(|| footprints(arg))
}

/// Child.SchDoc: two RES placed beside R1 (Annotate names them R2 and R3), all three selected; Properties › Footprint
/// typed once gives them R0805 (one undo step). Tools › Parameter Manager… lists the three footprints; the cell of R3
/// changed to R0603, OK (Messages row); screenshot footprints.png; File › Save All (the install tests read two models
/// R0805 and one R0603 from Child.SchDoc).
fn footprints(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let sch = c("Child.SchDoc");
    let sample = std::path::Path::new(arg).parent();
    let out = sample.and_then(|d| d.parent());
    let shot = out
        .unwrap_or(std::path::Path::new("."))
        .join("footprints.png")
        .to_string_lossy()
        .to_string();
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
            Step::DoubleClick(sch.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k("Place Part › RES", Step::Click(c("RES"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
    ];
    for x in [4000.0, 4600.0] {
        v.extend([
            k(
                "pointer on the sheet",
                Step::HoverWorld(sch.clone(), x, 3000.0),
            ),
            k("settle", Step::Frames(3)),
            k(
                "click places the part",
                Step::ClickWorld(sch.clone(), x, 3000.0),
            ),
            k("settle", Step::Frames(3)),
        ]);
    }
    v.extend([
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
        k(
            "Tools › Annotation › Annotate Schematics Quietly",
            Step::Click(c("Annotate Schematics Quietly")),
        ),
        k(
            "Messages: R2 and R3",
            Step::WaitPrefix(c("Annotate Schematics Quietly: 2 designators changed")),
        ),
        k(
            "sheet: click R1",
            Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
        ),
    ]);
    for x in [4000.0, 4600.0] {
        v.push(k(
            "sheet: Shift+click the next part",
            Step::ClickWorldMods(sch.clone(), x, 3000.0, egui::Modifiers::SHIFT),
        ));
    }
    v.extend([
        k(
            "three parts are selected",
            Step::WaitSelected(sch.clone(), 3),
        ),
        k(
            "Properties shows their Footprint",
            Step::WaitLabel(c("Footprint"), 1),
        ),
        k("Properties › Footprint R0603", Step::ClickField(c("R0603"))),
        k("settle (field focused)", Step::Frames(5)),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k("type R0805", Step::Type(c("R0805"))),
        key("Enter applies the field", egui::Key::Enter),
        k("settle", Step::Frames(5)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Change Footprint",
            Step::WaitLabel(c("Undo Change Footprint  Ctrl+Z"), 1),
        ),
        key("Esc closes the menu", egui::Key::Escape),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Parameter Manager…",
            Step::Click(c("Parameter Manager…")),
        ),
    ]);
    for r in ["R1", "R2", "R3"] {
        let cell = format!("{r} Footprint: R0805");
        v.push(k(&cell, Step::WaitLabel(cell.clone(), 1)));
    }
    v.extend([
        k(
            "click the cell of R3",
            Step::Click(c("R3 Footprint: R0805")),
        ),
        k("settle", Step::Frames(4)),
        k("type over it", Step::Type(c("R0603"))),
        key("Enter", egui::Key::Enter),
        k(
            "the cell is R0603",
            Step::WaitLabel(c("R3 Footprint: R0603"), 1),
        ),
        k("settle", Step::Frames(4)),
        k("screenshot footprints.png", Step::SaveShot(shot)),
        k("OK", Step::Click(c("OK"))),
        k(
            "Messages: one footprint",
            Step::WaitLabel(
                c("Parameter Manager: 1 footprint changed on 1 sheet (Child.SchDoc)"),
                1,
            ),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("settle (saved)", Step::Frames(10)),
    ]);
    v
}
