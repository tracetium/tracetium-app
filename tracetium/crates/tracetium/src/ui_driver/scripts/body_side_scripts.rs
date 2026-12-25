//! The ui-script of 3D Bodies to Component Side (QUEUE Q-493).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "bodyside" => Some(bodies_to_component_side(arg)),
        _ => None,
    }
}

/// QUEUE Q-493: File › Open Project by Path… the sample; on Demo.PcbDoc the command is grey. OldSides.PcbDoc of the
/// sample folder, a board as an earlier version saved it, is added to the project and opened; Tools › Design Rule
/// Check… names B1 and B2; Tools › Component Placement › 3D Bodies to Component Side… with B2 unticked changes B1; Undo
/// and Redo; File › Save (the install tests read the sides 0, 1, 0 in both streams with 3D bodies).
fn bodies_to_component_side(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let label = |path: &str, text: &str| k(path, Step::WaitLabel(c(text), 1));
    let click = |path: &str, text: &str| k(path, Step::Click(c(text)));
    let command = "3D Bodies to Component Side…";
    let title = "3D Bodies to Component Side";
    let old = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("OldSides.PcbDoc")
        .to_string_lossy()
        .into_owned();
    let add = "Add Existing to Project";
    let submenu = || {
        vec![
            click("Tools", "Tools"),
            click("Tools › Component Placement", "Component Placement ⏵"),
        ]
    };
    let mut v = vec![
        click("File", "File"),
        click("File › Open Project by Path…", "Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        click("Open Project › Open", "Open"),
        label("Projects panel shows Demo.PrjPcb", "Demo.PrjPcb"),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k("open the board", Step::DoubleClick(c("Demo.PcbDoc"), false)),
        k("the board opened", Step::WaitTab(c("Demo.PcbDoc"))),
    ];
    v.extend(submenu());
    v.extend([
        k(
            "grey: every body is on the side of its component",
            Step::WaitEnabled(c(command), false),
        ),
        k(
            "close the menu",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
        k(
            "Projects › right-click the project",
            Step::RightClick(c("Demo.PrjPcb project")),
        ),
        click(
            "context › Add Existing to Project…",
            "Add Existing to Project…",
        ),
        label("Add Existing to Project window", add),
        k("Path field", Step::ClickFieldRightOf(c("Path"))),
        k("settle (field focused)", Step::Frames(5)),
        k("type the older board of the folder", Step::Type(old)),
        k("Add enabled", Step::WaitEnabled(c("Add"), true)),
        click("Add", "Add"),
        k("window closed", Step::WaitGone(c(add))),
        label("Projects panel lists the older board", "OldSides.PcbDoc"),
        k(
            "open the older board",
            Step::DoubleClick(c("OldSides.PcbDoc"), false),
        ),
        k(
            "the older board opened",
            Step::WaitTab(c("OldSides.PcbDoc")),
        ),
        click("Tools", "Tools"),
        click("Tools › Design Rule Check…", "Design Rule Check…"),
        click("Run Design Rule Check", "Run Design Rule Check"),
        k(
            "the check names B1",
            Step::WaitContains(c(
                "B1 is on the bottom side, the board file puts its 3D body on the top side",
            )),
        ),
        k(
            "the check names B2",
            Step::WaitContains(c(
                "B2 is on the bottom side, the board file puts its 3D body on the top side",
            )),
        ),
    ]);
    v.extend(submenu());
    v.extend([
        click("3D Bodies to Component Side…", command),
        label("the window lists B1", "B1 (bottom side)"),
        click("untick B2", "B2 (bottom side)"),
        click("Change Side", "Change Side"),
        k(
            "Messages: one body changed",
            Step::WaitPrefix(c(
                "3D Bodies to Component Side: 1 3D body changed on OldSides.PcbDoc",
            )),
        ),
        click("Edit", "Edit"),
        click("Edit › Undo", &format!("Undo {title}  Ctrl+Z")),
    ]);
    v.extend(submenu());
    v.extend([
        click("3D Bodies to Component Side… after Undo", command),
        label("B1 is listed again", "B1 (bottom side)"),
        click("Cancel", "Cancel"),
        k(
            "the window is closed",
            Step::WaitGone(c("B1 (bottom side)")),
        ),
        click("Edit", "Edit"),
        click("Edit › Redo", &format!("Redo {title}  Ctrl+Y")),
        click("File", "File"),
        click("File › Save", "Save  Ctrl+S"),
        k("settle", Step::Frames(20)),
        click("File", "File"),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
    ]);
    v
}
