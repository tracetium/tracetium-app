//! The ui-scripts of Add New to Project for the kinds of QUEUE Q-354 (`addnewlib`: Schematic Library / PCB Library in a
//! PrjPcb project, `kicadaddnew`: a new sheet in a KiCad project); a module of its own for the G23 size ceiling of
//! ui_driver.rs, G22 module split.
use super::*;

fn k(path: &str, s: Step) -> (String, Step) {
    (c(path), s)
}

/// File › Open Project by Path… with `path` (the field remembers the path typed last: it is replaced).
fn open_by_path(path: &str) -> Vec<(String, Step)> {
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Open Project › select the old path (Ctrl+A)",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Open Project › type the path", Step::Type(path.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
    ]
}

/// Project › Add New to Project (the submenu stays open).
fn add_new_menu() -> Vec<(String, Step)> {
    vec![
        k("Project menu", Step::Click(c("Project"))),
        k(
            "Project › Add New to Project",
            Step::ClickContains(c("Add New to Project")),
        ),
    ]
}

/// The never-saved library `doc` holding `item`: its notice tab, Save… asks for the name, Enter saves under the default
/// name and adds it to the project file.
fn save_new_library(doc: &str, item: &str) -> Vec<(String, Step)> {
    vec![
        k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
        k(
            &format!("the tab is the notice: {doc} holds {item}"),
            Step::WaitContains(c(&format!("{doc} (not saved) – it holds {item}."))),
        ),
        k(
            &format!("Messages: Added {doc}"),
            Step::WaitPrefix(c(&format!("Added {doc} to project Demo.PrjPcb"))),
        ),
        k("notice › Save…", Step::Click(c("Save…"))),
        k(
            "first save asks for the name (Save As)",
            Step::WaitLabel(c("Save As"), 1),
        ),
        k(
            "Enter saves under the default name",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k(
            "Messages: saved and added to the project",
            Step::WaitContains(c(&format!("{doc}; added to "))),
        ),
        k(
            &format!("Projects: {doc} no longer (not saved)"),
            Step::WaitGone(c(&format!("{doc} (not saved)"))),
        ),
    ]
}

/// QUEUE Q-354 step 4 (D1, P-env-0102): PrjPcb project › Project › Add New to Project lists Schematic Library and PCB
/// Library enabled; Schematic Library → Schlib1.SchLib notice tab (not saved, listed under Other Documents), Save… →
/// Save As → saved and added; File › New › PCB Library → PcbLib1.PcbLib the same way; Add with the
/// typed name TESTPOINT, Edit Footprint, Place › Pad puts its first pad down, Place › Line a line on Top Overlay,
/// Ctrl+S; Close Project and open again → both listed, no longer new (install_test checks the two files and
/// Demo.PrjPcb)
pub(super) fn add_new_lib(arg: &str) -> Option<Vec<(String, Step)>> {
    let path = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .to_string_lossy()
        .into_owned();
    let mut v = open_by_path(&path);
    v.extend([
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb project"), 1),
        ),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(add_new_menu());
    v.extend([
        k(
            "Schematic Library enabled",
            Step::WaitEnabled(c("Schematic Library"), true),
        ),
        k(
            "PCB Library enabled",
            Step::WaitEnabled(c("PCB Library"), true),
        ),
        k(
            "Add New to Project › Schematic Library",
            Step::Click(c("Schematic Library")),
        ),
        k(
            "Projects › Other Documents",
            Step::Click(c("Other Documents")),
        ),
        k(
            "Other Documents lists Schlib1.SchLib (not saved)",
            Step::WaitLabel(c("Schlib1.SchLib (not saved)"), 1),
        ),
    ]);
    v.extend(save_new_library("Schlib1.SchLib", "Component_1"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › New", Step::ClickContains(c("New"))),
        k("File › New › PCB Library", Step::Click(c("PCB Library"))),
    ]);
    v.extend(save_new_library("PcbLib1.PcbLib", "PCBComponent_1"));
    // a footprint with a name of its own, drawn from nothing: its first pad, saved
    let fp = c("PcbLib1.PcbLib|TESTPOINT");
    v.extend([
        k("PCB Library › name field", Step::ClickTextInput),
        k("settle (field focused)", Step::Frames(5)),
        k("type TESTPOINT", Step::Type(c("TESTPOINT"))),
        k("PCB Library › Add", Step::Click(c("Add"))),
        k(
            "Messages: Added TESTPOINT",
            Step::WaitPrefix(c("Added TESTPOINT to ")),
        ),
        k(
            "PCB Library › Edit Footprint",
            Step::Click(c("Edit Footprint")),
        ),
        k("footprint tab open", Step::WaitTab(fp.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer onto the empty footprint",
            Step::ClickWorld(fp.clone(), 0.0, 0.0),
        ),
        k("P", Step::Key(egui::Key::P, egui::Modifiers::NONE)),
        k(
            "P (P, P = Pad)",
            Step::Key(egui::Key::P, egui::Modifiers::NONE),
        ),
        k("Place › Pad runs", Step::WaitTool(c("BoardPad"))),
        k(
            "click places the first pad",
            Step::ClickWorld(fp.clone(), 0.0, 0.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Esc ends the tool",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        // its outline: the overlay has a layer tab although nothing is on it yet
        k("Top Overlay tab", Step::Click(c("Top Overlay"))),
        k(
            "the current layer is the overlay",
            Step::WaitCurrentLayer(fp.clone(), c("Overlay(Top)")),
        ),
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
        k("Place › Line runs", Step::WaitTool(c("BoardTrack"))),
        k("line start", Step::ClickWorld(fp.clone(), -50.0, 50.0)),
        k("line end", Step::ClickWorld(fp.clone(), 50.0, 50.0)),
        k(
            "right-click ends the line",
            Step::RightClickWorld(fp.clone(), 50.0, 50.0),
        ),
        k(
            "Esc leaves Place › Line",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND)),
        k(
            "Messages: Saved TESTPOINT",
            Step::WaitPrefix(c("Saved TESTPOINT in ")),
        ),
    ]);
    v.extend([
        k("Project menu", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k("project closed", Step::WaitGone(c("Demo.PrjPcb project"))),
    ]);
    v.extend(open_by_path(&path));
    v.extend([
        k(
            "Projects panel shows Demo.PrjPcb again",
            Step::WaitLabel(c("Demo.PrjPcb project"), 1),
        ),
        k("settle", Step::Frames(10)),
        k(
            "Projects › Other Documents",
            Step::Click(c("Other Documents")),
        ),
        k(
            "reopened: Schlib1.SchLib listed",
            Step::WaitLabel(c("Schlib1.SchLib"), 1),
        ),
        k(
            "reopened: PcbLib1.PcbLib listed",
            Step::WaitLabel(c("PcbLib1.PcbLib"), 1),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// QUEUE Q-354 step 4 (D2, D3, P-env-0102): KiCad project demo.kicad_pro (two sheets and its board) › Project › Add
/// New to Project: Schematic enabled, PCB disabled (the project has its board), Schematic Library / PCB Library
/// disabled (library tables); Schematic → Sheet1.kicad_sch (not saved) with its sheet symbol on the root; Ctrl+S
/// writes the new sheet and the root; Close Project and open again → 4 documents, Sheet1.kicad_sch among them
/// (install_test checks the new file and the root's sheet symbol)
pub(super) fn kicad_add_new(arg: &str) -> Option<Vec<(String, Step)>> {
    let pro = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.join("demo.kicad_pro"))
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let sheet = c("Sheet1.kicad_sch");
    let mut v = open_by_path(&pro);
    v.extend([
        k(
            "Projects panel shows demo.kicad_pro",
            Step::WaitLabel(c("demo.kicad_pro"), 1),
        ),
        k(
            "status bar: 3 documents",
            Step::WaitContains(c("3 documents · KiCad project")),
        ),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(add_new_menu());
    v.extend([
        k("Schematic enabled", Step::WaitEnabled(c("Schematic"), true)),
        k(
            "PCB disabled (the project has its board)",
            Step::WaitEnabled(c("PCB"), false),
        ),
        k(
            "Schematic Library disabled (library tables)",
            Step::WaitEnabled(c("Schematic Library"), false),
        ),
        k(
            "PCB Library disabled (library tables)",
            Step::WaitEnabled(c("PCB Library"), false),
        ),
        k(
            "Add New to Project › Schematic",
            Step::Click(c("Schematic")),
        ),
        k("Sheet1.kicad_sch tab open", Step::WaitTab(sheet.clone())),
        k(
            "Messages: Added Sheet1.kicad_sch",
            Step::WaitPrefix(c("Added Sheet1.kicad_sch to project demo.kicad_pro")),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the sheet",
            Step::HoverWorld(sheet.clone(), 3000.0, 3000.0),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND)),
        k(
            "Messages: the new sheet and its root saved",
            Step::WaitContains(c("new sheet of demo.kicad_pro")),
        ),
        k("Project menu", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k(
            "Sheet1.kicad_sch tab closed",
            Step::WaitTabGone(sheet.clone()),
        ),
    ]);
    v.extend(open_by_path(&pro));
    v.extend([
        k(
            "reopened: 4 documents (the root names the new sheet)",
            Step::WaitContains(c("4 documents · KiCad project")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
