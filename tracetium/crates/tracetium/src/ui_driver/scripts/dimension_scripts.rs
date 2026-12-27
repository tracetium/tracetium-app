//! The ui-script of the dimension kinds other than linear (Q-137).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "q137kinds" => Some(dimension_kinds(arg)),
        _ => None,
    }
}

/// Q-137: DimensionKinds/DimensionKinds.PrjPcb of the sample folder has one dimension of each kind that a file holds as
/// a record only. A click on the arc of the angular one and on the line of the radial one selects them (Properties
/// names the kind), the leader is exploded into free primitives, another arc gets a radius
/// in Properties that its diameter follows, the arc of the radial one is deleted and the radius
/// stays as a free one, saved. The install tests look for the seven records that stay and for the leader's words
/// among the texts.
fn dimension_kinds(arg: &str) -> Vec<(String, Step)> {
    let k = |name: &str, s: Step| (c(name), s);
    let pcb = c("DimensionKinds.PcbDoc");
    let project = std::path::Path::new(arg)
        .with_file_name("DimensionKinds")
        .join("DimensionKinds.PrjPcb")
        .to_string_lossy()
        .to_string();
    let click = |name: &str, x: f64, y: f64| k(name, Step::ClickWorld(pcb.clone(), x, y));
    let shows = |kind: &str| {
        let title = format!("{kind} Dimension");
        k(
            &format!("Properties: {title}"),
            Step::WaitLabel(title.clone(), 1),
        )
    };
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows DimensionKinds.PrjPcb",
            Step::WaitLabel(c("DimensionKinds.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click DimensionKinds.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("DimensionKinds.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        click("click the arc 10 degrees after its start", 744.683, 460.777),
        shows("Angular"),
        click("click the level part of the radial line", 1850.0, 800.0),
        shows("Radial"),
        click("click the level part of the leader", 350.0, 1700.0),
        shows("Leader"),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Convert", Step::Click(c("Convert ⏵"))),
        k(
            "Explode Dimension to Free Primitives",
            Step::Click(c("Explode Dimension to Free Primitives")),
        ),
        k(
            "Messages: exploded",
            Step::WaitPrefix(c("Explode Dimension: 1 dimension(s) →")),
        ),
        click(
            "click the arc that the linear diameter measures",
            2318.092,
            397.394,
        ),
        k("Properties › Radius", Step::ClickFieldRightOf(c("Radius"))),
        k(
            "select the old radius",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type 170mil", Step::Type(c("170mil"))),
        k(
            "Enter applies it",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k("settle (radius applied)", Step::Frames(5)),
        // only the radius measures this arc; the dimensions of the later arcs get the new numbers of theirs
        click("click the arc that the radius measures", 1312.061, 431.596),
        k(
            "Delete",
            Step::Key(egui::Key::Delete, egui::Modifiers::NONE),
        ),
        k(
            "the question names one dimension",
            Step::WaitPrefix(c("1 dimension(s) reference the object(s)")),
        ),
        k("settle (window sized)", Step::Frames(3)),
        k("the question about the radius › No", Step::Click(c("No"))),
        k(
            "Messages: the radius stays",
            Step::WaitPrefix(c("Delete: 1 object(s); 1 dimension(s) kept")),
        ),
        click("click the line of the radius again", 1850.0, 800.0),
        shows("Radial"),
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
    ]
}
