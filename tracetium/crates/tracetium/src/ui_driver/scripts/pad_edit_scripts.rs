//! The ui-script of the pad rows in Properties: layer, shape, size, rotation and hole.
use super::*;
use std::path::Path;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "padprops").then(|| pad_properties(arg))
}

fn k(what: &str, s: Step) -> (String, Step) {
    (c(what), s)
}

/// A field of Properties, by its label, gets a new value.
fn retype(label: &str, value: &str) -> Vec<(String, Step)> {
    vec![
        k(&format!("{label} field"), Step::ClickFieldRightOf(c(label))),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "select the old value",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k(&format!("type {value}"), Step::Type(c(value))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        k("settle", Step::Frames(5)),
    ]
}

/// A list of Properties that shows `shown` gets the entry `item`. An accessible click leaves the list open; the click on
/// the list, which shows `item` by then, closes it.
fn pick(shown: &str, item: &str) -> Vec<(String, Step)> {
    vec![
        k(
            &format!("Properties › the list showing {shown}"),
            Step::ClickInPanel(c("Properties"), c(shown)),
        ),
        k("settle (list open)", Step::Frames(5)),
        k(item, Step::ClickInPanel(c("Properties"), c(item))),
        k("settle", Step::Frames(5)),
        k(
            &format!("close the list, it shows {item}"),
            Step::ClickInPanel(c("Properties"), c(item)),
        ),
        k("settle (list closed)", Step::Frames(20)),
    ]
}

/// A new footprint EDGEPAD in Sample.PcbLib: Place › Pad, Tab, a rectangular surface pad of 0.6 × 1.2 mm on the top
/// layer; a second pad like it. The second one is selected and becomes a through-hole pad: rounded rectangle, 1.6 mm,
/// turned by 30 degrees, with a slot of 0.7 × 1.1 mm. File › Save; the install tests read both pads from the saved library. Screenshots padprops_place.png and padprops.png.
fn pad_properties(arg: &str) -> Vec<(String, Step)> {
    let out = Path::new(arg).parent().and_then(Path::parent);
    let out = out.unwrap_or(Path::new("."));
    let shot = |name: &str| Step::SaveShot(out.join(name).to_string_lossy().into_owned());
    let lib = c("Sample.PcbLib");
    let doc = c("Sample.PcbLib|EDGEPAD");
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("path field", Step::ClickTextInput),
        k("type the path", Step::Type(arg.to_string())),
        k("Open", Step::Click(c("Open"))),
        k("project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
        k(
            "double-click Sample.PcbLib",
            Step::DoubleClick(lib.clone(), false),
        ),
        k("Sample.PcbLib tab open", Step::WaitTab(lib)),
        k("PCB Library › name field", Step::ClickTextInput),
        k("settle (field focused)", Step::Frames(5)),
        k("type EDGEPAD", Step::Type(c("EDGEPAD"))),
        k("PCB Library › Add", Step::Click(c("Add"))),
        k(
            "Messages: Added EDGEPAD",
            Step::WaitPrefix(c("Added EDGEPAD to ")),
        ),
        k("Edit Footprint", Step::Click(c("Edit Footprint"))),
        k("footprint tab open", Step::WaitTab(doc.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Pad", Step::Click(c("Pad  P, P"))),
        k("Place › Pad runs", Step::WaitTool(c("BoardPad"))),
        k(
            "pointer over the empty footprint",
            Step::HoverWorld(doc.clone(), 0.0, 0.0),
        ),
        k(
            "Tab pauses the placement",
            Step::Key(egui::Key::Tab, egui::Modifiers::NONE),
        ),
        k(
            "Properties of the next pad",
            Step::WaitLabel(c("Resume placement"), 1),
        ),
    ];
    v.extend(pick("Multi-Layer", "Top Layer"));
    v.extend(pick("Round", "Rectangular"));
    v.extend(retype("X Size", "0.6mm"));
    v.extend(retype("Y Size", "1.2mm"));
    v.extend([
        k("screenshot padprops_place.png", shot("padprops_place.png")),
        k("Resume placement", Step::Click(c("Resume placement"))),
        k("pad 1", Step::ClickWorld(doc.clone(), 0.0, 0.0)),
        k("pad 2", Step::ClickWorld(doc.clone(), 60.0, 0.0)),
        k("settle", Step::Frames(3)),
        k(
            "Esc ends the tool",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("click pad 2", Step::ClickWorld(doc.clone(), 60.0, 0.0)),
        k("pad 2 is selected", Step::WaitSelected(doc.clone(), 1)),
    ]);
    v.extend(pick("Top Layer", "Multi-Layer"));
    v.extend(pick("Rectangular", "Rounded Rectangle"));
    v.extend(retype("X Size", "1.6mm"));
    v.extend(retype("Hole Size", "0.7mm"));
    v.extend(retype("Rotation", "30"));
    v.extend(pick("Round", "Slot"));
    v.extend(retype("Slot Length", "1.1mm"));
    v.extend([
        k("screenshot padprops.png", shot("padprops.png")),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved EDGEPAD",
            Step::WaitPrefix(c("Saved EDGEPAD in ")),
        ),
        k("settle (saved)", Step::Frames(5)),
    ]);
    v
}
