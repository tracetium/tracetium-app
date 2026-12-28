//! The ui-script of the net highlight on the sheets (QUEUE Q-386).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "sheetnet" => Some(net_highlight(arg)),
        _ => None,
    }
}

/// File › Open Project by Path… the sample. Alt + click on the SIG wire of Child.SchDoc highlights the net and says
/// that the SIG of Top.SchDoc is another one, the status bar names the net there too, a click on free paper ends it.
/// Edit › Highlight Net with the GND wire, Shift+C ends it. Edit › Select › Connection selects the net's objects on the
/// sheet and dims the rest of it. The right-click menu highlights the net under the pointer and clears it. Nothing was
/// edited: File › Save is disabled.
fn net_highlight(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let click = |label: &str| k(label, Step::Click(c(label)));
    let key = |name: &str, kk: egui::Key, m: egui::Modifiers| k(name, Step::Key(kk, m));
    let said = |s: &str| k(&format!("said: {s}"), Step::WaitContains(c(s)));
    let settle = || k("settle", Step::Frames(5));
    let child = || c("Child.SchDoc");
    let none = egui::Modifiers::NONE;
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
    let mut v = vec![
        click("File"),
        click("Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(c(arg))),
        click("Open"),
        k("the project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        settle(),
    ];
    v.extend(open("Child.SchDoc"));
    v.extend([
        k(
            "Alt + click the SIG wire",
            Step::ClickWorldMods(child(), 4000.0, 2000.0, egui::Modifiers::ALT),
        ),
        // (the label SIG on Top.SchDoc is on a wire that no sheet entry joins to this sheet: another net)
        said("Net SIG highlighted on 1 sheet · another net has the same name"),
        k("nothing was selected", Step::WaitSelected(child(), 0)),
    ]);
    v.extend(open("Top.SchDoc"));
    v.push(k(
        "the status bar names the net",
        Step::WaitLabel(c("Highlight: SIG"), 1),
    ));
    v.extend(open("Child.SchDoc"));
    v.extend([
        k(
            "click free paper",
            Step::ClickWorld(child(), 9000.0, 6000.0),
        ),
        k("no highlight", Step::WaitGone(c("Highlight: SIG"))),
        click("Edit"),
        click("Highlight Net  Alt+Click"),
        k("the command runs", Step::WaitTool(c("NetClick"))),
        k(
            "click the GND wire",
            Step::ClickWorld(child(), 3000.0, 3600.0),
        ),
        k("GND", Step::WaitLabel(c("Highlight: GND"), 1)),
        k("the command has ended", Step::WaitTool(c("None"))),
        key("Shift+C", egui::Key::C, egui::Modifiers::SHIFT),
        k("no highlight", Step::WaitGone(c("Highlight: GND"))),
        click("Edit"),
        click("Select ⏵"),
        click("Connection"),
        k(
            "click the SIG wire",
            Step::ClickWorld(child(), 4000.0, 2000.0),
        ),
        said("3 objects selected on this sheet"),
        said("the rest of the sheet is dimmed"),
        k(
            "wire, port and junction selected",
            Step::WaitSelected(child(), 3),
        ),
        key("Esc", egui::Key::Escape, none),
        k("the command has ended", Step::WaitTool(c("None"))),
        settle(),
        k(
            "right-click the SIG wire",
            Step::RightClickWorld(child(), 4000.0, 2000.0),
        ),
        click("Highlight Net  Alt+Click"),
        k("SIG", Step::WaitLabel(c("Highlight: SIG"), 1)),
        settle(),
        k(
            "right-click the SIG wire",
            Step::RightClickWorld(child(), 4000.0, 2000.0),
        ),
        click("Clear Net Highlight  Shift+C"),
        k("no highlight", Step::WaitGone(c("Highlight: SIG"))),
        click("File"),
        k(
            "File › Save is disabled: nothing was edited",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape, none),
        settle(),
    ]);
    v
}
