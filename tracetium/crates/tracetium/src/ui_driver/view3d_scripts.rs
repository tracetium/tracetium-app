//! The ui-script of the preset views of the board's 3D view (QUEUE Q-396); a module of its own (G22, G23).
use super::*;

/// QUEUE Q-396: File › Open Project by Path… the sample, Demo.PcbDoc in 2D. View › 3D View Control › Front shows the
/// board in 3D from the front (the way of a user who has not found the 3D switch yet), then every other preset by its
/// menu entry, by the right-click menu of the 3D view and by its key; each view is read from the accessible label of
/// the 3D view (yaw / pitch). A screenshot of the isometric view goes next to the project; key 2 goes back to 2D.
pub(super) fn presets(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let shot = std::path::Path::new(arg).with_file_name("view3dpresets.png");
    let view = |what: &str, yaw: i32, pitch: i32| {
        (
            format!("3D view: {what}"),
            Step::WaitContains(format!(" · yaw {yaw:+}° pitch {pitch:+}°")),
        )
    };
    let key = |path: &str, key: egui::Key, m: egui::Modifiers| (c(path), Step::Key(key, m));
    let mut s = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k(
            "the board in 2D",
            Step::WaitLabel(c("Active Bar: Interactive Routing"), 1),
        ),
    ];
    // (menu entry, yaw, pitch): the first one also switches the board to 3D
    for (entry, yaw, pitch) in [
        ("Front  7", 0, 90),
        ("Back  Ctrl+7", 180, 90),
        ("Left", -90, 90),
        ("Right  Ctrl+3", 90, 90),
        ("Bottom  Ctrl+1", 180, 180),
        ("Isometric from Below  Ctrl+8", 45, 125),
        ("Top, Turned 90°  9", 90, 0),
        ("Top  0", 0, 0),
        ("Isometric  8", 45, 55),
    ] {
        s.push(k("View", Step::Click(c("View"))));
        s.push(k(
            "View › 3D View Control",
            Step::ClickContains(c("3D View Control")),
        ));
        s.push((
            format!("View › 3D View Control › {entry}"),
            Step::Click(c(entry)),
        ));
        s.push(view(entry, yaw, pitch));
    }
    let (none, ctrl) = (egui::Modifiers::NONE, egui::Modifiers::COMMAND);
    s.extend([
        k("settle", Step::Frames(10)),
        k(
            "screenshot of the isometric view",
            Step::SaveShot(shot.to_string_lossy().into_owned()),
        ),
        k(
            "right-click on the 3D view",
            Step::RightClickWorld(pcb.clone(), 870.0, 850.0),
        ),
        k("right-click › Left", Step::Click(c("Left"))),
        view("left", -90, 90),
        k(
            "pointer over the 3D view",
            Step::HoverWorld(pcb, 870.0, 850.0),
        ),
        key("key 7 = front", egui::Key::Num7, none),
        view("front", 0, 90),
        key("Ctrl+7 = back", egui::Key::Num7, ctrl),
        view("back", 180, 90),
        key("Ctrl+3 = right", egui::Key::Num3, ctrl),
        view("right", 90, 90),
        key("Ctrl+1 = bottom", egui::Key::Num1, ctrl),
        view("bottom", 180, 180),
        key("key 8 = isometric", egui::Key::Num8, none),
        view("isometric", 45, 55),
        key("key 9 = top, turned", egui::Key::Num9, none),
        view("top, turned", 90, 0),
        key("key 1 = top", egui::Key::Num1, none),
        view("top", 0, 0),
        key("key 2 = 2D Layout Mode", egui::Key::Num2, none),
        k("3D view gone", Step::WaitGone(c("triangles · 0 bodies"))),
        k("settle", Step::Frames(5)),
    ]);
    Some(s)
}
