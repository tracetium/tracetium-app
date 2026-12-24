//! QUEUE Q-394 (desktop-ux-review of Q-371, findings 4 and 7): a command that waits for a click on an object
//! (`PickCmd` – Find Similar Objects, the drawing-order commands of Edit › Move, the copper selection commands of
//! Edit › Select) says so in the status bar for as long as it waits, not only in one Messages line. Each
//! click of a copper selection command starts a new selection; Shift+click adds, and so does every click while the
//! switch on the right of the status bar is on (desktop-ux-review D1: never a key alone; the switch is ours).
//! Measured in the reference tool for Select Connected Copper: Shift+click adds, Space changes nothing. UNVERIFIED:
//! the same for the physical connection commands.
use crate::{PickCmd, TracetiumApp};
use tr_model::ObjectId;

/// The tail of the Messages line of one click of a copper selection command (`connected_copper_message`,
/// `physical_message`).
const CLICK_TAIL: &str = " (click again, Esc ends)";

impl PickCmd {
    /// What the next click of a copper selection command takes, short (status bar).
    fn copper_click(self) -> &'static str {
        match self {
            PickCmd::SelectPhysicalConnection {
                single_layer: false,
            } => "click a track, arc or via",
            PickCmd::SelectPhysicalConnection { single_layer: true } => "click a track or arc",
            _ => "choose an object on signal layers",
        }
    }

    /// The status-bar text while the command waits for a click: name · what to click · how it ends. `board`: a
    /// board is in front (the drawing-order commands take a polygon pour there).
    pub fn status_hint(self, board: bool) -> String {
        if self.copper_select() {
            return format!(
                "{} · {} · Esc / right-click ends",
                self.label(),
                self.copper_click()
            );
        }
        let pour = if board && self != PickCmd::FindSimilar {
            " – a polygon pour"
        } else {
            ""
        };
        format!(
            "{} · {}{pour} · Esc / right-click cancels",
            self.label(),
            self.prompt()
        )
    }
}

/// Text of the status-bar switch of a waiting copper selection command (`add`: the clicks add to the selection).
pub fn add_label(add: bool) -> &'static str {
    if add {
        "Add to the selection: on  (Shift+click)"
    } else {
        "Add to the selection: off  (Shift+click)"
    }
}

/// One click of a copper selection command that adds: the selection `sel` plus what the
/// click `found` (order kept, nothing twice), and the click's Messages line `msg` with the new total (as it is when
/// the click found nothing).
pub(crate) fn accumulate(
    sel: &[ObjectId],
    found: Vec<ObjectId>,
    msg: String,
) -> (Vec<ObjectId>, String) {
    let mut all = sel.to_vec();
    if found.is_empty() {
        return (all, msg);
    }
    for id in found {
        if !all.contains(&id) {
            all.push(id);
        }
    }
    let head = msg.strip_suffix(CLICK_TAIL).unwrap_or(&msg);
    let msg = format!(
        "{head}; added – {} object(s) in the selection now{CLICK_TAIL}",
        all.len()
    );
    (all, msg)
}

impl TracetiumApp {
    /// Space while a copper selection command waits changes nothing (measured for Select Connected Copper). The key is
    /// taken here so that it does not turn the selected objects either.
    pub(crate) fn pick_ignore_space(&mut self, ctx: &egui::Context) {
        let waits = self.pick_cmd.is_some_and(|c| c.copper_select());
        if waits && self.tool.is_none() && !ctx.egui_wants_keyboard_input() {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        }
    }

    fn set_pick_add(&mut self, cmd: PickCmd, add: bool) {
        self.pick_add = add;
        self.messages.push(format!(
            "{}: {}",
            cmd.label(),
            if add {
                "every click adds to the selection now"
            } else {
                "each click starts a new selection again (Shift+click adds)"
            }
        ));
    }

    /// Status bar, first on its right-hand side (always in view, next to Snap – the long prompt on the left never
    /// pushes it out): the add-to-the-selection switch of a waiting copper selection command as a button.
    /// Returns true when it was clicked – the caller then calls `toggle_pick_add`.
    pub(crate) fn pick_add_button(&self, ui: &mut egui::Ui) -> bool {
        if self.tool.is_some() || !self.pick_cmd.is_some_and(|c| c.copper_select()) {
            return false;
        }
        let tip = "On: every click adds the copper it finds to the selection. Off: every click starts a new selection. Shift+click adds with the switch off too.";
        let clicked = ui
            .selectable_label(self.pick_add, add_label(self.pick_add))
            .on_hover_text(tip)
            .clicked();
        ui.separator();
        clicked
    }

    /// A click on the status-bar switch (`pick_add_button`).
    pub(crate) fn toggle_pick_add(&mut self) {
        if let Some(cmd) = self.pick_cmd.filter(|c| c.copper_select()) {
            self.set_pick_add(cmd, !self.pick_add);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_hints_name_the_command_the_click_and_the_way_out() {
        assert_eq!(
            PickCmd::FindSimilar.status_hint(true),
            "Find Similar Objects · click the reference object · Esc / right-click cancels"
        );
        assert_eq!(
            PickCmd::BringToFront.status_hint(false),
            "Bring To Front · click the object · Esc / right-click cancels"
        );
        assert_eq!(
            PickCmd::SendToBack.status_hint(true),
            "Send To Back · click the object – a polygon pour · Esc / right-click cancels"
        );
        assert_eq!(
            PickCmd::SelectConnectedCopper.status_hint(true),
            "Select Connected Copper · choose an object on signal layers · Esc / right-click ends"
        );
        assert_eq!(
            PickCmd::SelectPhysicalConnection { single_layer: true }.status_hint(true),
            "Select Physical Connection Single Layer · click a track or arc · Esc / right-click ends"
        );
    }

    #[test]
    fn accumulate_keeps_the_selection_and_adds_each_object_once() {
        let id = |n: u64| ObjectId(n);
        let (all, msg) = accumulate(
            &[id(1), id(2)],
            vec![id(2), id(3)],
            crate::connections::connected_copper_message(2, 0, 0, false),
        );
        assert_eq!(all, vec![id(1), id(2), id(3)]);
        assert_eq!(
            msg,
            "Select Connected Copper: 2 object(s) selected; added – 3 object(s) in the selection now (click again, Esc ends)"
        );
    }
}
