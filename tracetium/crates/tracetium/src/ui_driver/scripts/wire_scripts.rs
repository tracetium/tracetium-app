//! The ui-script of the end of Place › Wire (QUEUE Q-477).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "wireend" => wire_end(arg),
        _ => None,
    }
}

/// QUEUE Q-477: Child.SchDoc – Place › Wire: a click on the end of R1 pin 1 ends the wire from (4000,3000), the next
/// click starts another one, which a click on the wire of R1 pin 2 at (4000,2000) ends; the third one (6000,1000) →
/// (6500,1000) goes on after a double-click and is ended by Esc; a click at (6500,2000) fixes only the first segment of the
/// fourth one from (6000,1500), and the fifth one, which goes on from its end, becomes part of it; Esc with only a start
/// point gives that up, the next one ends the command. The install tests check the four saved wires.
fn wire_end(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| (c(name), Step::Key(kk, egui::Modifiers::NONE));
    let sheet = c("Child.SchDoc");
    let at = |name: &str, x: f64, y: f64| {
        [
            (c(name), Step::ClickWorld(sheet.clone(), x, y)),
            (c("settle"), Step::Frames(3)),
        ]
    };
    let wire_on = || k("the command goes on", Step::WaitTool(c("Wire")));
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
            Step::DoubleClick(sheet.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sheet.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the sheet",
            Step::HoverWorld(sheet.clone(), 4000.0, 3000.0),
        ),
        key("P", egui::Key::P),
        key("W (P, W = Place Wire)", egui::Key::W),
        k("settle", Step::Frames(3)),
    ];
    v.extend(at("wire 1 starts at (4000,3000) mil", 4000.0, 3000.0));
    v.extend(at("a click on the end of R1 pin 1 ends it", 3000.0, 3400.0));
    v.push(wire_on());
    v.extend(at("wire 2 starts at (4000,1500) mil", 4000.0, 1500.0));
    v.extend(at("a click on another wire ends it", 4000.0, 2000.0));
    v.push(wire_on());
    v.extend(at("wire 3 starts at (6000,1000) mil", 6000.0, 1000.0));
    v.extend([
        k(
            "double-click into the empty sheet (6500,1000) mil",
            Step::DoubleClickWorld(sheet.clone(), 6500.0, 1000.0, false),
        ),
        k("settle", Step::Frames(3)),
        key("Esc ends wire 3 at its last fixed point", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        wire_on(),
    ]);
    v.extend(at("wire 4 starts at (6000,1500) mil", 6000.0, 1500.0));
    v.extend(at("a click fixes the first segment only", 6500.0, 2000.0));
    v.push(key("Esc drops the second segment", egui::Key::Escape));
    v.push(k("settle", Step::Frames(3)));
    v.extend(at("wire 5 starts at the end of wire 4", 6500.0, 1500.0));
    v.extend(at("wire 5 to (7000,1500) mil", 7000.0, 1500.0));
    v.push(key("Esc ends it, both are one wire", egui::Key::Escape));
    v.push(k("settle", Step::Frames(3)));
    v.push(wire_on());
    v.extend(at("a start point at (7000,1000) mil", 7000.0, 1000.0));
    v.extend([
        key("Esc gives the start point up", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        wire_on(),
        key("Esc ends the command", egui::Key::Escape),
        k("select tool", Step::WaitTool(c("None"))),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
