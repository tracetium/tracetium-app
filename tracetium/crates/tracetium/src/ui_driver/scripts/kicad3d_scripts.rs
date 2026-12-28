//! The ui-script of the component models of a KiCad board in its 3D view.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "kicad3d" => kicad3d(arg),
        _ => None,
    }
}

/// File › Open Project by Path… a KiCad project (install_steps.json fixtures) whose board names the model body.step for
/// U1 on top and U2 below, and a file that is not there for U3. The switch 3D draws two bodies, the line above the view
/// names U3, Look Again builds the view anew, View › 3D View Control › Isometric turns it; a screenshot goes beside the
/// project. File › Export › STEP 3D… writes models.step, and Messages names U3. The install tests check that the board
/// file is not touched and that models.step has both parts.
fn kicad3d(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pro = std::path::Path::new(arg).with_file_name("models.kicad_pro");
    let shot = std::path::Path::new(arg).with_file_name("kicad3d.png");
    let pcb = c("models.kicad_pcb");
    let missing = c("3D models not shown for 1 part: U3");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k(
            "Open Project › type the path",
            Step::Type(pro.to_string_lossy().into_owned()),
        ),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects › double-click models.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("models.kicad_pcb tab open", Step::WaitTab(pcb)),
        k("layer bar › 3D", Step::Click(c("3D"))),
        k(
            "3D view: the models of U1 and U2",
            Step::WaitContains(c("· 2 bodies ·")),
        ),
        k(
            "3D view: U2 is on the bottom side",
            Step::WaitContains(c("· 1 bottom bodies")),
        ),
        k(
            "the model of U3 is not there",
            Step::WaitLabel(missing.clone(), 1),
        ),
        k("Look Again", Step::Click(c("Look Again"))),
        k("settle", Step::Frames(20)),
        k("U3 is still named", Step::WaitLabel(missing, 1)),
        k(
            "the models are drawn again",
            Step::WaitContains(c("· 2 bodies ·")),
        ),
        k("View", Step::Click(c("View"))),
        k(
            "View › 3D View Control",
            Step::ClickContains(c("3D View Control")),
        ),
        k(
            "View › 3D View Control › Isometric",
            Step::Click(c("Isometric  8")),
        ),
        k(
            "3D view: isometric",
            Step::WaitContains(c(" · yaw +45° pitch +55°")),
        ),
        k("settle", Step::Frames(10)),
        k(
            "screenshot of the board with its models",
            Step::SaveShot(shot.to_string_lossy().into_owned()),
        ),
        k("layer bar › 2D", Step::Click(c("2D"))),
        k("3D view gone", Step::WaitGone(c("· 2 bodies ·"))),
        k("File", Step::Click(c("File"))),
        k("File › Export", Step::ClickContains(c("Export"))),
        k("File › Export › STEP 3D…", Step::Click(c("STEP 3D…"))),
        k(
            "Messages: the part without a model",
            Step::WaitContains(c("no 3D model for 1 part: U3")),
        ),
        k("settle", Step::Frames(5)),
    ])
}
