//! The ui-script of the sheet snap grid (QUEUE Q-348, parity P-schematic-0282); a module of its own for the G23 size
//! ceiling of ui_driver.rs, G22 module split.
use super::*;

#[path = "board_origin_scripts.rs"]
mod board_origin_scripts;
#[path = "board_select_scripts.rs"]
mod board_select_scripts;
#[path = "entrysync_scripts.rs"]
mod entrysync_scripts;
#[path = "make_schlib_scripts.rs"]
mod make_schlib_scripts;
#[path = "pour_shelve_scripts.rs"]
mod pour_shelve_scripts;
#[path = "view3d_scripts.rs"]
mod view3d_scripts;

/// The scripts ui_driver.rs reaches through this module – its G23 ceiling leaves no line for a new match arm or
/// `mod` line: `sheetsnap` (Q-348, below), `selcopper` (Q-371, board_select_scripts.rs), `pinshort` (Q-285,
/// drc_scripts.rs), `view3dpresets` (Q-396, view3d_scripts.rs) and `entrysync` (Q-399, entrysync_scripts.rs).
pub(super) fn by_name(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "picklist" => board_select_scripts::pick_list(arg), // Q-397
        "selcopper" => board_select_scripts::select_connected_copper(arg),
        "arrangerect" => board_select_scripts::arrange_within_rectangle(arg), // Q-398
        "selphys" => board_select_scripts::select_physical_connection(arg),   // Q-372
        "boardorigin" => board_origin_scripts::board_origin(arg),             // Q-395
        "pourshelve" => pour_shelve_scripts::pour_shelve(arg),                // Q-440
        "pinshort" => drc_scripts::pin_short(arg),                            // Q-285
        "entrysync" => entrysync_scripts::synchronize(arg),                   // Q-399
        "makeschlib" => make_schlib_scripts::make_library(arg),               // Q-488
        "view3dpresets" => view3d_scripts::presets(arg),                      // Q-396
        _ => sheet_snap(arg),
    }
}

/// QUEUE Q-348 steps 1-2: File › Open Project by Path… the sample, Child.SchDoc (snap grid 100 mil, snap on); on the
/// hovered canvas G → status bar `Grid 10mil`, Shift+G → `Grid 100mil` (wraps backward); the status-bar button
/// `Snap On` → `Snap Off`; View › Grids › Toggle Snap Grid → `Snap On` again; G → `Grid 10mil`; View › Grids › Set Snap
/// Grid… → 25 → OK → `Grid 25mil`; File › Save (the install tests read the saved sheet record: `SnapGridSize=2`,
/// `SnapGridSize_Frac=50000`, `SnapGridOn=T`).
fn sheet_snap(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let g = |name: &str, m: egui::Modifiers| k(name, Step::Key(egui::Key::G, m));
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
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "status bar: Grid 100mil",
            Step::WaitLabel(c("Grid 100mil"), 1),
        ),
        k(
            "pointer on the sheet (1000,1000) mil",
            Step::HoverWorld(sch.clone(), 1000.0, 1000.0),
        ),
        k("settle", Step::Frames(3)),
        g("G: next snap step", egui::Modifiers::NONE),
        k(
            "status bar: Grid 10mil",
            Step::WaitLabel(c("Grid 10mil"), 1),
        ),
        g(
            "Shift+G: previous snap step (wraps)",
            egui::Modifiers::SHIFT,
        ),
        k(
            "status bar: Grid 100mil",
            Step::WaitLabel(c("Grid 100mil"), 1),
        ),
        k(
            "status bar › Snap On (switch off)",
            Step::Click(c("Snap On")),
        ),
        k("status bar: Snap Off", Step::WaitLabel(c("Snap Off"), 1)),
        k("View", Step::Click(c("View"))),
        k("View › Grids", Step::ClickContains(c("Grids"))),
        k(
            "View › Grids › Toggle Snap Grid (switches it on)",
            Step::Click(c("Toggle Snap Grid")),
        ),
        k("status bar: Snap On", Step::WaitLabel(c("Snap On"), 1)),
        k(
            "pointer on the sheet again",
            Step::HoverWorld(sch.clone(), 1000.0, 1000.0),
        ),
        k("settle", Step::Frames(3)),
        g("G: 100 → 10 mil", egui::Modifiers::NONE),
        k(
            "status bar: Grid 10mil",
            Step::WaitLabel(c("Grid 10mil"), 1),
        ),
        // step 2: View › Grids › Set Snap Grid… (field pre-filled with 10mil: select all, type 25)
        k("View", Step::Click(c("View"))),
        k("View › Grids", Step::ClickContains(c("Grids"))),
        k(
            "View › Grids › Set Snap Grid…",
            Step::Click(c("Set Snap Grid…")),
        ),
        k(
            "Snap Grid dialog open",
            Step::WaitLabel(c("Snap grid step of this sheet (mil, or type mm):"), 1),
        ),
        k("Snap Grid › step field", Step::ClickTextInput),
        k(
            "Snap Grid › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Snap Grid › type 25", Step::Type("25".into())),
        k("Snap Grid › OK", Step::Click(c("OK"))),
        k(
            "status bar: Grid 25mil",
            Step::WaitLabel(c("Grid 25mil"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ])
}
