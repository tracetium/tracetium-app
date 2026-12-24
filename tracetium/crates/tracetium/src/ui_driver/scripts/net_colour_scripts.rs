//! The ui-script of View › Set Net Colors (QUEUE Q-483).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "netcolors" => Some(net_colours(arg)),
        _ => None,
    }
}

/// File › Open Project by Path… the sample. A click colours the net SIG on Top.SchDoc, another colour the net GND on
/// Child.SchDoc; F5 on the board hides and shows both, Clear Net Color takes one away and Clear All the rest. Nothing was
/// edited: File › Save is disabled, and the install test compares the files with those of an untouched sample.
fn net_colours(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let click = |label: &str| k(label, Step::Click(c(label)));
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let said = |s: &str| k(&format!("said: {s}"), Step::WaitContains(c(s)));
    let open = |doc: &str| {
        vec![
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
            k("settle (document fitted)", Step::Frames(10)),
        ]
    };
    let colours = |entry: &str| {
        vec![
            click("View"),
            click("Set Net Colors ⏵"),
            click(entry),
            k("settle", Step::Frames(3)),
        ]
    };
    let mut v = vec![
        click("File"),
        click("Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(c(arg))),
        click("Open"),
        k("the project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
    ];
    v.extend(open("Child.SchDoc"));
    v.extend(open("Top.SchDoc"));
    v.extend([
        key("F5 before any color", egui::Key::F5),
        said("No net has a color yet"),
    ]);
    v.extend(colours("■ Fuchsia"));
    v.extend([
        k(
            "sheet: click the SIG wire",
            Step::ClickWorld(c("Top.SchDoc"), 3500.0, 4500.0),
        ),
        said("Net SIG colored until the project is closed, not saved in a file"),
        key("Esc", egui::Key::Escape),
        k("the tool has ended", Step::WaitTool(c("None"))),
    ]);
    v.extend(open("Child.SchDoc"));
    v.extend(colours("■ Blue"));
    v.extend([
        k(
            "sheet: click the GND wire",
            Step::ClickWorld(c("Child.SchDoc"), 3000.0, 3600.0),
        ),
        said("Net GND colored"),
        key("Esc", egui::Key::Escape),
        k("the tool has ended", Step::WaitTool(c("None"))),
    ]);
    v.extend(open("Demo.PcbDoc"));
    v.extend([
        key("board: F5", egui::Key::F5),
        said("Net colors hidden (F5 shows them)"),
        key("board: F5 again", egui::Key::F5),
        said("Net colors shown"),
        click("View"),
        click("Set Net Colors ⏵"),
        said("Colored now: GND, SIG"),
        key("close the menus (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(open("Child.SchDoc"));
    v.extend(colours("Clear Net Color"));
    v.extend([
        k(
            "sheet: click the SIG wire",
            Step::ClickWorld(c("Child.SchDoc"), 4000.0, 2000.0),
        ),
        // (no sheet entry joins it to the coloured SIG of Top.SchDoc: another net of the same name)
        said("Net SIG has no color"),
    ]);
    v.extend(open("Top.SchDoc"));
    v.extend([
        k(
            "sheet: click the colored SIG wire",
            Step::ClickWorld(c("Top.SchDoc"), 3500.0, 4500.0),
        ),
        said("Net SIG has no color any more"),
        key("Esc", egui::Key::Escape),
        k("the tool has ended", Step::WaitTool(c("None"))),
    ]);
    v.extend(colours("Clear All Net Colors"));
    v.extend([
        said("1 net has its usual color again"),
        click("File"),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    v
}
