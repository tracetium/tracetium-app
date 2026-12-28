//! ui-scripts of the length tuning. `tuneclip`: Tools › Interactive Length Tuning against its target – the clip switch
//! beside the target, the gauge with what is missing or over, a pattern that fills the way to the cursor.
//! `tunepairarc`: a differential pair tuned with round bends.
use super::*;

/// The sample's SIG track runs along y = 600 mil. Clipped the pattern reaches the proposed 12 mm; with the clip off it
/// fills 680 … 980 mil and goes past them; Properties has the same switch; the filled pattern is placed and saved.
pub(super) fn tuneclip(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |k| Step::Key(k, egui::Modifiers::NONE);
    let end = |path: &str| (c(path), Step::HoverWorld(c("Demo.PcbDoc"), 980.0, 600.0));
    let clip = || Step::Click(c("Clip to Target"));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Interactive Length Tuning",
            Step::Click(c("Interactive Length Tuning")),
        ),
        k(
            "board: click the track (grab point)",
            Step::ClickWorld(pcb.clone(), 680.0, 600.0),
        ),
        end("board: move along the track"),
        k(
            "status: clipped, the target is reached",
            Step::WaitContains(c(" meanders): target reached")),
        ),
        k(
            "heads-up display: on target",
            Step::WaitContains(c(" % · on target")),
        ),
        k("tool window: Clip to Target off", clip()),
        end("board: along the track again"),
        k(
            "status: past the target",
            Step::WaitContains(c(" mm over the target")),
        ),
        k(
            "heads-up display: how much is over",
            Step::WaitContains(c(" mm over ·")),
        ),
        k("Tab pauses: Properties shows the form", key(egui::Key::Tab)),
        k("Properties: TARGET", Step::WaitLabel(c("TARGET"), 1)),
        k("Properties: Clip to Target on", clip()),
        k("Tab resumes", key(egui::Key::Tab)),
        end("board: the pointer stays"),
        k(
            "status: the target is reached again",
            Step::WaitContains(c(" meanders): target reached")),
        ),
        k("tool window: Clip to Target off again", clip()),
        end("board: back to the end of the pattern"),
        k(
            "status: past the target again",
            Step::WaitContains(c(" mm over the target")),
        ),
        k(
            "board: click places the filled pattern",
            Step::ClickWorld(pcb.clone(), 980.0, 600.0),
        ),
        k(
            "Messages: tuned length",
            Step::WaitPrefix(c("Interactive Length Tuning: Length")),
        ),
        k("Escape leaves the tool", key(egui::Key::Escape)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Interactive Length Tuning",
            Step::WaitLabel(c("Undo Interactive Length Tuning  Ctrl+Z"), 1),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}

/// The sample's pair DP is routed from its pads and tuned to the proposed 22 mm with arc corners: the check box in
/// Properties and the Space key both switch them; the pattern on both members is placed as one step and saved.
pub(super) fn tunepairarc(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |k| Step::Key(k, egui::Modifiers::NONE);
    let cmd = "Interactive Differential Pair Length Tuning";
    let on = |x: f64, y: f64| (c("Demo.PcbDoc"), x / 0.0254, y / 0.0254);
    let click = |x: f64, y: f64| {
        let (doc, x, y) = on(x, y);
        Step::ClickWorld(doc, x, y)
    };
    let hover = |x: f64, y: f64| {
        let (doc, x, y) = on(x, y);
        Step::HoverWorld(doc, x, y)
    };
    let said = |text: &str| Step::WaitContains(format!("{cmd}: {text}"));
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb)),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Differential Pair Routing",
            Step::Click(c("Interactive Differential Pair Routing")),
        ),
        k("board: click pad P1 (pair DP)", click(6.4, 8.2)),
        k("board: pointer where the pair ends", hover(25.4, 7.3)),
        k(
            "heads-up display: the pair is clean",
            Step::WaitContains(c("The pair is clean here")),
        ),
        k("board: click fixes the pair (route ends)", click(25.4, 7.3)),
        k("Escape leaves the routing tool", key(egui::Key::Escape)),
        k("Tools", Step::Click(c("Tools"))),
        (format!("Tools › {cmd}"), Step::Click(c(cmd))),
        k("Tab pauses: Properties shows the form", key(egui::Key::Tab)),
        k(
            "Properties: Arc corners",
            Step::Click(c("Arc corners (Space)")),
        ),
        k("Tab resumes", key(egui::Key::Tab)),
        k("board: click the positive member", click(12.0, 7.654)),
        k("Space: mitered corners again", key(egui::Key::Space)),
        k("Messages: mitered", said("corners mitered")),
        k("Space: arcs", key(egui::Key::Space)),
        k("Messages: arcs", said("corners arcs")),
        k("board: pointer along the pair", hover(21.0, 7.654)),
        k(
            "status: target reached",
            Step::WaitContains(c(" meanders): target reached")),
        ),
        k(
            "heads-up display: both members, no skew added",
            Step::WaitContains(c("Members P 22.000 mm · N 22.000 mm · skew 0.000 mm")),
        ),
        k("settle (preview)", Step::Frames(20)),
        k(
            "board: click places the pattern on both members",
            click(21.0, 7.654),
        ),
        k(
            "Messages: pair tuned to 22 mm",
            said("Pair DP length 19.546 mm → 22.000 mm"),
        ),
        k("Escape drops the pick", key(egui::Key::Escape)),
        k("Escape leaves the tool", key(egui::Key::Escape)),
        k("Edit", Step::Click(c("Edit"))),
        (
            format!("Edit shows Undo {cmd}"),
            Step::WaitLabel(format!("Undo {cmd}  Ctrl+Z"), 1),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved with added objects",
            Step::WaitContains(c(" added, ")),
        ),
        k("settle", Step::Frames(5)),
    ])
}
