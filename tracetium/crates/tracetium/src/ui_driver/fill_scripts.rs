//! Fill placement through the File menu, with saved attributes checked by the paired install tests.
use super::*;

/// Keep modifier state across scripted pointer moves.
pub(super) fn hover(
    s: &mut DriverState,
    doc: &str,
    x: f64,
    y: f64,
    mods: egui::Modifiers,
    timeout: bool,
) {
    match s.world(doc, x, y) {
        Some(p) => {
            s.queue.push_back(vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::PointerMoved(p),
            ]);
            s.queue.extend((0..3).map(|_| Vec::new()));
            s.finish_step(true, format!("at {p:?}, modifiers {mods:?}"));
        }
        None if timeout => s.finish_step(false, format!("no view for {doc:?}")),
        None => {}
    }
}

/// File > Open Project > Place > Fill, adoption, pre-anchor L, Tab, Alt, undo / redo and save.
pub(super) fn fill_extras(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |label: &str, step: Step| (c(label), step);
    let key = |label: &str, key| k(label, Step::Key(key, egui::Modifiers::NONE));
    let pcb = c("Demo.PcbDoc");
    let click = |label: &str, x, y| k(label, Step::ClickWorld(pcb.clone(), x, y));
    let axis = |label: &str, x, y| {
        k(
            label,
            Step::HoverWorldMods(pcb.clone(), x, y, egui::Modifiers::ALT),
        )
    };
    let shot = std::path::Path::new(arg)
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("fillextras.png");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k("Open project", Step::Click(c("Open Project by Path…"))),
        k("Project path", Step::ClickTextInput),
        k("Type project path", Step::Type(arg.to_owned())),
        k("Open", Step::Click(c("Open"))),
        k("Project opened", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("Open board", Step::DoubleClick(pcb.clone(), false)),
        k("Board tab", Step::WaitTab(pcb.clone())),
        k("Fit settled", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Fill", Step::Click(c("Fill  P, F"))),
        click("First corner outside pad", 540.0, 570.0),
        click(
            "Second corner outside pad; adopts enclosed GND pad",
            595.0,
            630.0,
        ),
        key("L flips the repeated fill to bottom", egui::Key::L),
        k(
            "Bottom layer",
            Step::WaitCurrentLayer(pcb.clone(), c("Copper(1)")),
        ),
        click("Bottom first corner", 800.0, 800.0),
        key("L after anchoring leaves layer unchanged", egui::Key::L),
        k(
            "Still bottom",
            Step::WaitCurrentLayer(pcb.clone(), c("Copper(1)")),
        ),
        click("Bottom opposite corner", 1000.0, 1000.0),
        key("L returns to top before next anchor", egui::Key::L),
        key("Tab pauses", egui::Key::Tab),
        k(
            "Placement paused",
            Step::WaitLabel(c("Resume placement"), 1),
        ),
        click("Paused click does not anchor", 1000.0, 750.0),
        k("Resume", Step::Click(c("Resume placement"))),
        click("Alt fill first corner", 1100.0, 800.0),
        axis("Alt starts here", 1150.0, 850.0),
        axis("Initial movement horizontal", 1250.0, 860.0),
        k(
            "Alt second corner locks Y",
            Step::ClickWorldMods(pcb.clone(), 1250.0, 860.0, egui::Modifiers::ALT),
        ),
        key("Esc finishes", egui::Key::Escape),
        k(
            "Undo fill",
            Step::Key(egui::Key::Z, egui::Modifiers::COMMAND),
        ),
        k(
            "Redo fill",
            Step::Key(egui::Key::Y, egui::Modifiers::COMMAND),
        ),
        k(
            "Placed fills",
            Step::SaveShot(shot.to_string_lossy().into_owned()),
        ),
        k("File", Step::Click(c("File"))),
        k("Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k("Saved", Step::WaitEnabled(c("Save  Ctrl+S"), false)),
        key("Close menu", egui::Key::Escape),
    ])
}
