//! Sheet snap grid (QUEUE Q-348, PARITY P-schematic-0282): G / Shift+G cycle the snap step, View › Grids › Toggle
//! Snap Grid and the status-bar `Snap On` / `Snap Off` button switch snapping, both one undo step and saved in the
//! sheet record (`SnapGridSize`, `SnapGridOn` – keys read and written since Q-016). Snap off moves the cursor and a
//! drag in 1 mil steps (our choice; the reference tool's off resolution is UNVERIFIED); Ctrl+arrow keeps the measured
//! 10 mil ([`sheet_nudge_step`]). `.kicad_sch` sheets and library symbols store no snap grid: their snap stays on with
//! today's step and the commands are refused with [`NOT_STORED`].
use tr_model::sch::{SchId, Sheet, SheetSnap};
use tr_model::units::{mil, Coord};

/// Snap steps G / Shift+G cycle through (OUR list; the reference tool's presets are UNVERIFIED).
pub const SHEET_SNAP_PRESETS: [f64; 3] = [10.0, 50.0, 100.0];

/// Why the snap grid commands are refused on a sheet that does not store it.
pub const NOT_STORED: &str =
    ".kicad_sch sheet or .SchLib symbol: snap grid is not stored in this format";

/// Messages line of G / Shift+G on such a sheet.
pub const NOT_EDITABLE: &str =
    "Snap grid of a .kicad_sch sheet or .SchLib symbol is not editable here";

/// Snap state of the sheet shown in document tab `doc`: [`Sheet::snap`], plus a library symbol tab
/// (`<lib>.SchLib|<symbol>`) never stores a snap grid.
pub fn sheet_snap_of(doc: &str, sheet: &Sheet) -> SheetSnap {
    let mut s = sheet.snap();
    if crate::project::lib_component_key(doc).is_some() {
        s.stored = false;
        s.on = true;
    }
    s
}

/// Cursor / drag step on the sheet: the snap step when snap is on, else 1 mil.
pub fn cursor_step(s: &SheetSnap) -> Coord {
    if s.on {
        s.step
    } else {
        mil(1.0)
    }
}

/// Next preset after `cur` (`forward`: next larger, wrapping to the smallest; else next smaller, wrapping to the
/// largest). A step not in the list goes to the nearest preset in that direction.
pub fn next_preset(cur: Coord, forward: bool) -> Coord {
    let p: Vec<Coord> = SHEET_SNAP_PRESETS.iter().map(|v| mil(*v)).collect();
    if forward {
        p.iter().copied().find(|v| *v > cur).unwrap_or(p[0])
    } else {
        p.iter()
            .rev()
            .copied()
            .find(|v| *v < cur)
            .unwrap_or(p[p.len() - 1])
    }
}

/// `25mil`, `12.5mil` – the status-bar / Messages form of a step.
pub fn step_text(step: Coord) -> String {
    format!("{}mil", super::fmt_num(tr_model::units::to_mil(step)))
}

/// G / Shift+G: next / previous preset as one undo step "Set Snap Grid" (also switches snap on). Returns the
/// Messages line.
pub fn cycle_snap_grid(ed: &mut tr_edit::SheetEditor, doc: &str, forward: bool) -> String {
    let s = sheet_snap_of(doc, &ed.sheet);
    if !s.stored {
        return NOT_EDITABLE.to_string();
    }
    let step = next_preset(s.step, forward);
    ed.modify(SchId(0), "Set Snap Grid", |o| {
        tr_io_refeda::schdoc::set_snap_grid(o, step);
        tr_io_refeda::schdoc::set_snap_on(o, true);
    });
    ed.sheet.refresh_grids();
    format!("Snap grid: {}", step_text(step))
}

/// View › Grids › Set Snap Grid… on a sheet: `25` (mil), `25mil`, `1.27mm`; None unless 0 < step <= 1000 mil.
pub fn parse_sheet_step(text: &str) -> Option<Coord> {
    let t = text.trim().to_ascii_lowercase();
    crate::parse_length(&t, mil(1.0)).filter(|v| *v > 0 && *v <= mil(1000.0))
}

/// Set Snap Grid… OK on a sheet: the step as one undo step "Set Snap Grid" (also switches snap on). Returns the
/// Messages line.
pub fn set_snap_step(ed: &mut tr_edit::SheetEditor, doc: &str, step: Coord) -> String {
    let s = sheet_snap_of(doc, &ed.sheet);
    if !s.stored {
        return NOT_EDITABLE.to_string();
    }
    ed.modify(SchId(0), "Set Snap Grid", |o| {
        tr_io_refeda::schdoc::set_snap_grid(o, step);
        tr_io_refeda::schdoc::set_snap_on(o, true);
    });
    ed.sheet.refresh_grids();
    format!("Snap grid: {}", step_text(step))
}

/// A sheet command of View › Grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetGridCmd {
    /// G (`true`) / Shift+G (`false`).
    Cycle(bool),
    /// Toggle Snap Grid.
    Toggle,
    /// Set Snap Grid… (opens the Snap Grid dialog).
    Dialog,
}

/// View › Grids › Toggle Snap Grid / status-bar button: snap on ↔ off, one undo step. False (nothing changed) on a
/// sheet that does not store the snap grid.
pub fn toggle_snap_grid(ed: &mut tr_edit::SheetEditor, doc: &str) -> bool {
    let s = sheet_snap_of(doc, &ed.sheet);
    if !s.stored {
        return false;
    }
    ed.modify(SchId(0), "Toggle Snap Grid", |o| {
        tr_io_refeda::schdoc::set_snap_on(o, !s.on)
    });
    true
}

/// G / Shift+G on the hovered sheet canvas (no focused field, no Ctrl / Alt; the caller skips it while an in-place
/// text editor holds the keys). Returns the Messages line when a key was handled.
pub fn sheet_grid_keys(
    ui: &egui::Ui,
    resp: &egui::Response,
    doc: &str,
    ed: &mut tr_edit::SheetEditor,
) -> Option<String> {
    if !resp.hovered() || ui.memory(|m| m.focused().is_some()) {
        return None;
    }
    let shift = ui.input(|i| {
        let m = i.modifiers;
        (!m.ctrl && !m.alt && !m.command && i.key_pressed(egui::Key::G)).then_some(m.shift)
    })?;
    Some(cycle_snap_grid(ed, doc, !shift))
}

/// Status-bar button `Snap On` / `Snap Off` of a sheet; true when clicked (the caller toggles).
pub fn snap_button(ui: &mut egui::Ui, s: &SheetSnap) -> bool {
    let t = egui::RichText::new(if s.on { "Snap On" } else { "Snap Off" }).monospace();
    ui.add_enabled(s.stored, egui::Button::new(t).frame(false))
        .on_hover_text("Snap to the sheet grid on / off (View › Grids)")
        .on_disabled_hover_text(NOT_STORED)
        .clicked()
}

/// The sheet items of View › Grids; `snap` = state of the active sheet tab (None: no sheet is the active tab).
/// Returns the command picked.
pub fn sheet_grid_menu_items(ui: &mut egui::Ui, snap: Option<SheetSnap>) -> Option<SheetGridCmd> {
    let on = snap.is_some_and(|s| s.stored);
    let why = if snap.is_none() {
        "A schematic sheet of this project must be active"
    } else {
        NOT_STORED
    };
    let mut pick = None;
    for (label, forward) in [
        ("Cycle Snap Grid  G", true),
        ("Cycle Snap Grid (Backward)  Shift+G", false),
    ] {
        if ui
            .add_enabled(on, egui::Button::new(label))
            .on_hover_text("Snap grid of the sheet: 10 → 50 → 100 mil")
            .on_disabled_hover_text(why)
            .clicked()
        {
            pick = Some(SheetGridCmd::Cycle(forward));
        }
    }
    if ui
        .add_enabled(on, egui::Button::new("Set Snap Grid…"))
        .on_hover_text("Type the snap grid step of the sheet (mil, or mm)")
        .on_disabled_hover_text(why)
        .clicked()
    {
        pick = Some(SheetGridCmd::Dialog);
    }
    if ui
        .add_enabled(
            on,
            egui::Button::selectable(snap.is_some_and(|s| s.on), "Toggle Snap Grid"),
        )
        .on_hover_text("Snap to the sheet grid on / off (status bar: Snap On / Snap Off)")
        .on_disabled_hover_text(why)
        .clicked()
    {
        pick = Some(SheetGridCmd::Toggle);
    }
    pick
}

/// One Ctrl+arrow step on a sheet (RefEDA probe R20261105T1708): the snap grid when the sheet's snap is on
/// (sheet record `SnapGridOn`), else a fixed 10 mil (Ctrl+Shift+arrow = ten steps = 100 mil).
pub fn sheet_nudge_step(sheet: &Sheet, grid: i64) -> i64 {
    let snap_on = sheet
        .objects
        .first()
        .is_some_and(|o| o.props.flag("SnapGridOn"));
    if snap_on {
        grid
    } else {
        mil(10.0)
    }
}

/// View › Grids › Toggle Electrical Grid (Shift+E): switches the sheet's electrical grid (Document Options › Snap to
/// Electrical Object Hotspots, stored in the document) – one undo step (QUEUE Q-016).
pub fn toggle_electrical_grid(ed: &mut tr_edit::SheetEditor) {
    let (on, range) = tr_io_refeda::schdoc::hotspot_grid(&ed.sheet);
    ed.modify(SchId(0), "Toggle Electrical Grid", |o| {
        tr_io_refeda::schdoc::set_hotspot_grid(o, !on, range)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_cycle_forward_and_backward_with_wrap() {
        assert_eq!(next_preset(mil(100.0), true), mil(10.0));
        assert_eq!(next_preset(mil(10.0), true), mil(50.0));
        assert_eq!(next_preset(mil(10.0), false), mil(100.0));
        assert_eq!(next_preset(mil(25.0), true), mil(50.0));
        assert_eq!(next_preset(mil(25.0), false), mil(10.0));
        assert_eq!(step_text(mil(12.5)), "12.5mil");
    }

    #[test]
    fn dialog_step_parses_mil_by_default_and_mm_and_rejects_out_of_range() {
        assert_eq!(parse_sheet_step(" 25 "), Some(mil(25.0)));
        assert_eq!(parse_sheet_step("25mil"), Some(mil(25.0)));
        assert_eq!(parse_sheet_step("1.27mm"), Some(mil(50.0)));
        assert_eq!(parse_sheet_step("1000"), Some(mil(1000.0)));
        for bad in ["0", "abc", "2000", "-5", ""] {
            assert_eq!(parse_sheet_step(bad), None, "{bad}");
        }
    }
}
