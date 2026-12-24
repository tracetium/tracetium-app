//! ui-script `bodies2d` (QUEUE Q-437): 3D bodies in the 2D board view; a module of its own for the G23 size ceiling
//! of ui_driver.rs, G22 module split.
use super::*;

/// [`Step::WaitBodies`]: the board's last paint drew exactly `n` 3D bodies, `hatched` of them with their hatch.
pub(super) fn wait(st: &mut DriverState, doc: &str, n: usize, hatched: usize, timeout: bool) {
    let p = st.paint.get(doc).copied().unwrap_or_default();
    let d = format!(
        "bodies {} hatched {} objects {}",
        p.bodies, p.hatched_bodies, p.objects
    );
    if (p.bodies, p.hatched_bodies) == (n, hatched) && p.objects > 0 {
        st.finish_step(true, d);
    } else if timeout {
        st.finish_step(false, d);
    }
}

/// The board `pcb` is in front and its part R1 has the footprint R0603B (an extruded body and a cylinder): the 2D
/// view draws both bodies with their hatch; L = View Configuration › Object Visibility: 3D Bodies off (none drawn),
/// on again, Draft on (outlines without the hatch), off again; 50 % typed – both still drawn, see-through.
pub(super) fn look(pcb: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let panel = |l: &str| Step::ClickInPanel(c("View Configuration"), c(l));
    let bodies = |what: &str, n, hatched| k(what, Step::WaitBodies(pcb.to_string(), n, hatched));
    vec![
        bodies("2D view: both bodies of R0603B hatched", 2, 2),
        k(
            "pointer on the board",
            Step::HoverWorld(pcb.to_string(), 1000.0, 1000.0),
        ),
        k(
            "L = View Configuration",
            Step::Key(egui::Key::L, egui::Modifiers::NONE),
        ),
        k("View Configuration", Step::WaitTab(c("View Configuration"))),
        k(
            "View Configuration › Object Visibility",
            panel("Object Visibility"),
        ),
        k(
            "scroll 3D Bodies: Draft into view",
            Step::ScrollTo(c("3D Bodies: Draft")),
        ),
        k("settle (scrolled)", Step::Frames(5)),
        k("Object Visibility › 3D Bodies off", panel("3D Bodies")),
        bodies("no body drawn", 0, 0),
        k("Object Visibility › 3D Bodies on", panel("3D Bodies")),
        bodies("both bodies drawn again", 2, 2),
        k(
            "Object Visibility › 3D Bodies: Draft on",
            panel("3D Bodies: Draft"),
        ),
        bodies("both bodies as outlines", 2, 0),
        k(
            "Object Visibility › 3D Bodies: Draft off",
            panel("3D Bodies: Draft"),
        ),
        bodies("both bodies hatched again", 2, 2),
        k(
            "Object Visibility › 3D Bodies transparency field",
            Step::ClickFieldRightOf(c("3D Bodies")),
        ),
        k("type 50", Step::Type(c("50"))),
        k(
            "Enter applies it",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k("3D Bodies 50 %", Step::WaitLabel(c("50 %"), 1)),
        k(
            "the bodies are drawn see-through",
            Step::WaitBoardLook(pcb.to_string(), Some(0), Some(1), Some(0)),
        ),
        bodies("both bodies still drawn", 2, 2),
        k("settle", Step::Frames(5)),
    ]
}
