//! The ui-script of the measured power port presets and sheet symbols (Q-235).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "portsheet" => port_sheet(arg),
        _ => None,
    }
}

/// On Top.SchDoc: Place › More Power Ports › Power Port -5 (points down), a sheet symbol whose second corner lies left
/// and above the first (the smallest one, right and below), and Space on the sample's symbol (its entries go to the
/// top and the bottom); saved, the install tests read the records.
fn port_sheet(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |path: &str, key: egui::Key| (c(path), Step::Key(key, egui::Modifiers::NONE));
    let top = c("Top.SchDoc");
    let click = |path: &str, x: f64, y: f64| (c(path), Step::ClickWorld(c("Top.SchDoc"), x, y));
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
            "Projects › double-click Top.SchDoc",
            Step::DoubleClick(top.clone(), false),
        ),
        k("Top.SchDoc tab open", Step::WaitTab(top.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › More Power Ports",
            Step::ClickContains(c("More Power Ports")),
        ),
        k("Power Port -5", Step::Click(c("Power Port -5"))),
        k("settle", Step::Frames(3)),
        click("click places the port", 6000.0, 5000.0),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k(
            "pointer onto the sheet",
            Step::HoverWorld(top.clone(), 5000.0, 3000.0),
        ),
        key("P", egui::Key::P),
        key("S (P, S = Place › Sheet Symbol)", egui::Key::S),
        click("first corner", 6000.0, 3500.0),
        k("settle", Step::Frames(3)),
        click("second corner left and above", 5500.0, 3900.0),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        click("select the sample's sheet symbol", 2000.0, 4700.0),
        k(
            "Properties shows the sheet symbol",
            Step::WaitLabel(c("Sheet Symbol"), 1),
        ),
        key("Space turns it", egui::Key::Space),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle", Step::Frames(5)),
    ])
}
