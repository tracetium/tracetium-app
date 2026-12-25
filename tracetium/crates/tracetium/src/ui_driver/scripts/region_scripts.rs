//! The ui-script of an arc on a copper region with a hole (QUEUE Q-520).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "regionarc").then(|| region_arc(arg))
}

/// QUEUE Q-520: a polygon pour with a cutout inside becomes a free region with a hole (Tools › Convert › Explode
/// Polygon to Free Primitives); its corner is mitred to an arc (2 × Shift+Space). The arc becomes straight segments,
/// Messages says so, it is one undo step, and File › Save takes the board – before, the save was refused. The install
/// tests read the region record of the saved file.
fn region_arc(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let pcb = c("Demo.PcbDoc");
    let corners = |pts: [(f64, f64); 4]| {
        pts.map(|(x, y)| {
            k(
                &format!("click adds the corner ({x},{y}) mil"),
                Step::ClickWorld(pcb.clone(), x, y),
            )
        })
    };
    let undo_offered = |what: &str| {
        [
            k("Edit", Step::Click(c("Edit"))),
            k(&format!("Edit shows {what}"), Step::WaitLabel(c(what), 1)),
            key("close the menu (Escape)", egui::Key::Escape),
        ]
    };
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Polygon Pour", Step::Click(c("Polygon Pour  P, G"))),
        k(
            "the tool is Polygon Pour",
            Step::WaitTool(c("BoardPolygon")),
        ),
    ];
    v.extend(corners([
        (245.0, 315.0),
        (700.0, 315.0),
        (700.0, 700.0),
        (245.0, 700.0),
    ]));
    v.extend([
        key("Esc closes the outline and pours", egui::Key::Escape),
        key("Esc leaves the tool", egui::Key::Escape),
        k("select tool", Step::WaitTool(c("None"))),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Polygon Pour Cutout",
            Step::Click(c("Polygon Pour Cutout  P, Y")),
        ),
        k(
            "the tool is Polygon Pour Cutout",
            Step::WaitTool(c("BoardCutout")),
        ),
    ]);
    v.extend(corners([
        (400.0, 450.0),
        (550.0, 450.0),
        (550.0, 600.0),
        (400.0, 600.0),
    ]));
    v.extend([
        key("Esc closes the cutout: the pour is cut", egui::Key::Escape),
        key("Esc leaves the tool", egui::Key::Escape),
        k("select tool", Step::WaitTool(c("None"))),
        k(
            "a click inside the pour selects it",
            Step::ClickWorld(pcb.clone(), 300.0, 400.0),
        ),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Convert", Step::ClickContains(c("Convert ⏵"))),
        k(
            "Tools › Convert › Explode Polygon to Free Primitives",
            Step::Click(c("Explode Polygon to Free Primitives")),
        ),
        k(
            "Messages: the pour became one free region",
            Step::WaitContains(c("became 1 free region(s)")),
        ),
        k("Properties shows Region", Step::WaitLabel(c("Region"), 1)),
        k(
            "hold the corner (245,315), 2 × Shift+Space (Mitre to Arc), pull it to (305,375) mil",
            Step::DragWorldKeys(
                pcb.clone(),
                (245.0, 315.0),
                (305.0, 375.0),
                egui::Key::Space,
                egui::Modifiers::SHIFT,
                2,
            ),
        ),
        k(
            "Messages: the arc became straight segments",
            Step::WaitContains(c("the arc edges became straight segments")),
        ),
    ]);
    v.extend(undo_offered("Undo Edit Region Outline  Ctrl+Z"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Edit Region Outline",
            Step::Click(c("Undo Edit Region Outline  Ctrl+Z")),
        ),
    ]);
    v.extend(undo_offered(
        "Undo Explode Polygons To Free Primitives  Ctrl+Z",
    ));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Edit Region Outline",
            Step::ClickContains(c("Redo Edit Region Outline")),
        ),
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
    v
}
