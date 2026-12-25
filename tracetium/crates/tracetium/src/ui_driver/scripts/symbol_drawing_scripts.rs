//! The ui-script of Place › Drawing Tools in the library editor.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "symboldraw").then(|| symbol_drawing(arg))
}

/// The symbol RES of Sample.SchLib in the library editor: an arc from the Place menu and a polygon with P, D, Y; File ›
/// Save. The install tests check both in the library file.
fn symbol_drawing(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let sym = c("Sample.SchLib|RES");
    let click = |name: &str, x: f64, y: f64| k(name, Step::ClickWorld(sym.clone(), x, y));
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
        k(
            "Projects › double-click Sample.SchLib",
            Step::DoubleClick(c("Sample.SchLib"), false),
        ),
        k("Sample.SchLib tab open", Step::WaitTab(c("Sample.SchLib"))),
        k(
            "SCH Library › Edit Component",
            Step::Click(c("Edit Component")),
        ),
        k("component tab RES open", Step::WaitTab(sym.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Drawing Tools",
            Step::ClickContains(c("Drawing Tools")),
        ),
        k("Drawing Tools › Arc", Step::Click(c("Arc  P, D, A"))),
        k("settle", Step::Frames(3)),
        click("arc: centre", 0.0, 100.0),
        click("arc: radius", 100.0, 100.0),
        click("arc: start angle", 100.0, 100.0),
        click("arc: end angle", -100.0, 100.0),
        key("Esc leaves the tool", egui::Key::Escape),
        k(
            "pointer onto the symbol",
            Step::HoverWorld(sym.clone(), 0.0, -100.0),
        ),
        key("P", egui::Key::P),
        key("D", egui::Key::D),
        key("Y: Polygon", egui::Key::Y),
        k("settle", Step::Frames(3)),
        click("polygon: first corner", -100.0, -100.0),
        click("polygon: second corner", 100.0, -100.0),
        click("polygon: third corner", 0.0, -200.0),
        key("Esc closes the polygon", egui::Key::Escape),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]
}
