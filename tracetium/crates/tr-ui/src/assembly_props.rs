//! Properties of a board entry or a mechanical part ([`crate::assembly_parts`]) of a multi-board assembly (QUEUE Q-215 phase 5 step b, spec docs/features Q-215
//! §7f.4): the section `Placement` – where the board is in the space of the assembly.
//!
//! `X`, `Y`, `Z` are the place of the board's own origin (millimetres shown; a typed value may carry any unit,
//! `0.5in`), `Rotation X / Y / Z` the angles in degrees about the axes of the assembly through that origin (about
//! X first, then Y, then Z), each with a `−90°` and a `+90°` button that makes an exact quarter turn. `Side up`
//! is read from the rotation. `Reset Placement` puts the board back at the assembly's origin, not rotated. Every
//! change is ONE undo step of the assembly (`tr_edit::assembly::AssemblyEditor`); a text that is not taken stays
//! in its field, red, with the reason under it and in the status bar – nothing vanishes without a word.
//!
//! The panel shows the assembly whose tab had the keyboard last (`TracetiumApp::props_assembly`): clicking into
//! the Properties panel does not take the board away from it.

use crate::assembly_doc::{self, AssemblyDoc};
use crate::{Tab, TracetiumApp};
use std::collections::BTreeMap;
use tr_model::assembly::{Axis, SideUp, Transform};
use tr_model::our_id::{IdKind, OurId};

/// One text field of the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// X / Y / Z of the board's origin.
    Origin(Axis),
    /// The angle about X / Y / Z.
    Angle(Axis),
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Origin(Axis::X),
        Field::Origin(Axis::Y),
        Field::Origin(Axis::Z),
        Field::Angle(Axis::X),
        Field::Angle(Axis::Y),
        Field::Angle(Axis::Z),
    ];

    /// The text in front of the field.
    pub fn label(self) -> String {
        match self {
            Field::Origin(a) => a.as_str().to_string(),
            Field::Angle(a) => format!("Rotation {}", a.as_str()),
        }
    }

    /// The field as the status bar names it (`Placement X`, `Rotation X`).
    pub fn title(self) -> String {
        match self {
            Field::Origin(a) => format!("Placement {}", a.as_str()),
            Field::Angle(a) => format!("Rotation {}", a.as_str()),
        }
    }

    /// The accessible name of the field (`Placement X`, `Rotation X angle` – the text in front of an angle field
    /// is `Rotation X` already).
    pub fn name(self) -> String {
        match self {
            Field::Origin(_) => self.title(),
            Field::Angle(_) => format!("{} angle", self.title()),
        }
    }

    fn index(self) -> usize {
        match self {
            Field::Origin(a) => a.index(),
            Field::Angle(a) => 3 + a.index(),
        }
    }
}

/// A typed text that was not taken: it stays in its field until the field gets a text that is taken, another
/// board is selected or the assembly changes (an edit, Undo, Redo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub board: OurId,
    pub field: Field,
    /// What the user typed.
    pub text: String,
    /// Why it was not taken and what can be typed.
    pub why: String,
    /// The editor revision the refusal belongs to.
    revision: u64,
}

/// A board that did not go all the way, and why. Shown until the next edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub board: OurId,
    pub text: String,
    revision: u64,
}

/// A length of the section as its field shows it: millimetres, four decimals at most (`20mm`, `-1.5mm`).
pub fn length_text(v: tr_model::units::Coord) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(v));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
}

/// An angle of the section as its field shows it: degrees, four decimals at most (`90°`, `-45.5°`).
pub fn angle_text(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}°", if s == "-0" { "0" } else { s })
}

/// A typed angle: a number of degrees, comma or point as the decimal separator, `°` or `deg` after it allowed.
pub fn parse_angle(text: &str) -> Option<f64> {
    let t = text.trim().replace(',', ".").to_ascii_lowercase();
    let t = t
        .strip_suffix('°')
        .or_else(|| t.strip_suffix("deg"))
        .unwrap_or(&t)
        .trim();
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// What the section shows for one board entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub designator: String,
    /// The six field texts in the order of [`Field::ALL`].
    pub texts: [String; 6],
    pub side_up: SideUp,
    /// The board is where a new board entry is (Reset Placement has nothing to do).
    pub is_reset: bool,
}

impl AssemblyDoc {
    /// The placement of board entry `id` as the section shows it (`None` = no such board entry). A field whose
    /// typed text was refused shows that text.
    pub fn placement_shown(&self, id: OurId) -> Option<Shown> {
        let (designator, t) = self.assembly().placed(id)?;
        let board = self.assembly().board(id);
        let a = t.angles();
        let mut texts = [
            length_text(t.origin[0]),
            length_text(t.origin[1]),
            length_text(t.origin[2]),
            angle_text(a[0]),
            angle_text(a[1]),
            angle_text(a[2]),
        ];
        if let Some(r) = self.placement_refusal().filter(|r| r.board == id) {
            texts[r.field.index()] = r.text.clone();
        }
        Some(Shown {
            designator: designator.to_string(),
            texts,
            side_up: t.side_up(),
            is_reset: t == Transform::IDENTITY && board.is_none_or(|b| b.side_up == SideUp::Top),
        })
    }

    /// The refused text the section still shows, if any (see [`Refused`]).
    pub fn placement_refusal(&self) -> Option<&Refused> {
        self.placement_refused
            .as_ref()
            .filter(|r| self.selected == Some(r.board) && r.revision == self.ed.revision())
    }

    /// The status bar text of a refused placement text: `MB2 Placement X "abc": <why>`.
    pub fn placement_status(&self) -> Option<String> {
        let r = self.placement_refusal()?;
        let (name, _) = self.assembly().placed(r.board)?;
        Some(format!(
            "{name} {} \"{}\": {}",
            r.field.title(),
            r.text,
            r.why
        ))
    }

    /// The text typed into `field` of board entry `id`. A text that is taken is one undo step ("Move MB2" /
    /// "Rotate MB2"; the value the field shows already is no edit). A text that is not taken – not a number, a
    /// place further than 10 m from the assembly's origin – changes nothing and stays in the field with the
    /// reason (`Err(reason)`).
    pub fn set_placement_text(
        &mut self,
        id: OurId,
        field: Field,
        text: &str,
    ) -> Result<(), String> {
        let Some((_, t)) = self.assembly().placed(id) else {
            return Err("no such board entry".to_string());
        };
        let mut note = self.not_looked();
        let done = match field {
            Field::Origin(axis) => match crate::parse_length(text, tr_model::units::UNITS_PER_MM) {
                None => Err(
                    "Not a length – type a number in mm or with a unit, e.g. 20 or 0.5in"
                        .to_string(),
                ),
                Some(v) => {
                    let mut origin = t.origin;
                    let stop = tr_model::assembly::check_origin(origin.map(|_| v))
                        .is_ok()
                        .then(|| self.stop_before(id, axis, v))
                        .flatten();
                    origin[axis.index()] = stop.as_ref().map_or(v, |s| s.0);
                    if let Some((at, why)) = stop {
                        note = Some(if at == t.origin[axis.index()] {
                            format!("Not moved, there is no room: {why}")
                        } else {
                            format!("Stopped at {} {}: {why}", axis.as_str(), length_text(at))
                        });
                    }
                    self.ed
                        .set_origin(id, origin)
                        .map_err(|e| format!("Not taken – {}", e.message))
                }
            },
            Field::Angle(axis) => match parse_angle(text) {
                None => Err("Not an angle – type degrees, e.g. 90 or -45.5".to_string()),
                Some(v) => {
                    let mut angles = t.angles();
                    // the angle the field shows already (also a full turn more or less) is no edit
                    let off = (v - angles[axis.index()]).rem_euclid(360.0);
                    if !(5e-5..=360.0 - 5e-5).contains(&off) {
                        Ok(())
                    } else {
                        angles[axis.index()] = v;
                        let blocked =
                            Transform::rotation_of_angles(angles)
                                .ok()
                                .and_then(|rotation| {
                                    self.turn_blocked(id, Transform { rotation, ..t })
                                });
                        match blocked {
                            Some(why) => Err(format!("Not turned, there is no room: {why}")),
                            None => self
                                .ed
                                .set_angles(id, angles)
                                .map_err(|e| format!("Not taken – {}", e.message)),
                        }
                    }
                }
            },
        };
        self.placement_refused = done.as_ref().err().map(|why| Refused {
            board: id,
            field,
            text: text.to_string(),
            why: why.clone(),
            revision: self.ed.revision(),
        });
        self.set_note(id, note.filter(|_| done.is_ok()));
        done
    }

    fn set_note(&mut self, board: OurId, text: Option<String>) {
        let revision = self.ed.revision();
        self.placement_note = text.map(|text| Note {
            board,
            text,
            revision,
        });
    }

    /// Why board entry `id` did not go where it was sent by the last edit.
    pub fn placement_note(&self, id: OurId) -> Option<&str> {
        self.placement_note
            .as_ref()
            .filter(|n| n.board == id && n.revision == self.ed.revision())
            .map(|n| n.text.as_str())
    }

    /// The `−90°` / `+90°` button of an axis: an exact quarter turn of board entry `id` about `axis` of the
    /// assembly through the board's origin – one undo step "Rotate MB2 90° about X".
    pub fn turn_board(&mut self, id: OurId, axis: Axis, quarters: i32) -> Result<(), String> {
        self.placement_refused = None;
        let now = self.assembly().placed(id);
        let blocked =
            now.and_then(|(_, t)| self.turn_blocked(id, t.quarter_turned(axis, quarters)));
        if let Some(why) = blocked {
            let why = format!("Not turned, there is no room: {why}");
            self.set_note(id, Some(why.clone()));
            return Err(why);
        }
        let note = self.not_looked();
        let done = self
            .ed
            .turn_board(id, axis, quarters)
            .map_err(|e| format!("Rotate refused: {}", e.message));
        self.set_note(id, note.filter(|_| done.is_ok()));
        done
    }

    /// Reset Placement: board entry `id` back at the assembly's origin, not rotated – one undo step.
    pub fn reset_placement(&mut self, id: OurId) -> Result<(), String> {
        self.placement_refused = None;
        self.placement_note = None;
        self.ed
            .reset_placement(id)
            .map_err(|e| format!("Reset Placement refused: {}", e.message))
    }
}

/// The id of the placement field `f` of board entry `board` of assembly `key` – global, so the reason line that
/// appears under a field does not move the keyboard focus away, and so a save can take a text typed but not entered.
fn field_id(key: &str, board: OurId, f: Field) -> egui::Id {
    egui::Id::new((
        "assembly_placement_field",
        key,
        board.to_string(),
        f.index(),
    ))
}

/// Q-323 (ux review ph5-d #3): the width of a placement field – what the panel leaves next to the label column
/// and the two quarter-turn buttons, never narrower than `-12.5mm` needs. Before, the field got the grid
/// column's width of the previous frame (40 px) and `20mm` was cut.
pub const FIELD_MIN_WIDTH: f32 = 64.0;

fn field_width(panel: f32) -> f32 {
    (panel - 160.0).clamp(FIELD_MIN_WIDTH, 160.0)
}

/// A text field of the section: keeps what is typed until it is left; Enter or leaving returns the text when it
/// differs from `value`. `bad` draws the text red (a refused text).
pub(crate) fn field(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    value: &str,
    name: &str,
    bad: bool,
) -> Option<String> {
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let red = bad && buf == value;
    let mut edit = egui::TextEdit::singleline(&mut buf)
        .id(id.with("edit"))
        .desired_width(width);
    if red {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    // a sized cell: a grid cell alone is only as wide as its column was in the previous frame
    let r = ui.add_sized([width, ui.spacing().interact_size.y], edit);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value {
            return Some(buf);
        }
    }
    None
}

/// What a click or a typed text of the section asks for.
enum Act {
    Select(OurId),
    Text(Field, String),
    Turn(Axis, i32),
    Reset,
    /// Put on the connected board ([`crate::assembly_mate`]).
    PutOn(OurId),
}

/// The Properties panel while an assembly is the document it looks at.
pub fn ui(ui: &mut egui::Ui, doc: &mut AssemblyDoc) {
    if let Some(h) = doc.sel_harness.as_ref().map(|s| s.harness) {
        crate::assembly_route::section(ui, doc, h);
        return;
    }
    let Some((id, shown)) = doc
        .selected
        .and_then(|id| Some((id, doc.placement_shown(id)?)))
    else {
        nothing_selected(ui, doc);
        return;
    };
    if doc.stop_at_collisions && crate::assembly_3d::Assembly3d::keep_ready(doc) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
    let refused = doc.placement_refusal().cloned();
    let key = doc.path.to_string_lossy().to_string();
    let mut acts: Vec<Act> = Vec::new();
    let width = field_width(ui.available_width());
    let part = doc.selected_part().is_some();
    if part {
        ui.strong(format!("Part {}", shown.designator));
        crate::inspector_section(ui, "MECHANICAL PART");
        crate::assembly_parts::section(ui, doc, id);
    } else {
        ui.strong(format!("Board {}", shown.designator));
    }
    if part {
        crate::assembly_part_connectors::section(ui, doc, id);
    }
    crate::inspector_section(ui, "PLACEMENT");
    egui::Grid::new("assembly_board_placement")
        .num_columns(4)
        .show(ui, |ui| {
            for f in Field::ALL {
                let bad = refused.as_ref().filter(|r| r.field == f);
                ui.label(f.label());
                if let Some(t) = field(
                    ui,
                    field_id(&key, id, f),
                    width,
                    &shown.texts[f.index()],
                    &f.name(),
                    bad.is_some(),
                ) {
                    acts.push(Act::Text(f, t));
                }
                if let Field::Angle(axis) = f {
                    for (text, quarters, way) in [("−90°", -1, "clockwise"), ("+90°", 1, "counter-clockwise")] {
                        let r = ui.small_button(text).on_hover_text(format!(
                            "A quarter turn about the assembly's {} axis through the board's or part's \
                             origin ({way} seen from the axis' positive end)",
                            axis.as_str()
                        ));
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Rotate {text} about {}", axis.as_str()),
                            )
                        });
                        if r.clicked() {
                            acts.push(Act::Turn(axis, quarters));
                        }
                    }
                }
                ui.end_row();
                if let Some(r) = bad {
                    ui.label("");
                    ui.colored_label(ui.visuals().error_fg_color, &r.why);
                    ui.end_row();
                }
            }
            if part {
                return;
            }
            ui.label("Side up");
            ui.label(match shown.side_up {
                SideUp::Top => "Top",
                SideUp::Bottom => "Bottom",
            })
            .on_hover_text("Which side of the board faces up (+Z of the assembly); follows the rotation");
            ui.end_row();
        });
    if let Some(note) = doc.placement_note(id) {
        ui.colored_label(ui.visuals().warn_fg_color, note);
    }
    ui.checkbox(&mut doc.stop_at_collisions, "Stop at Collisions")
        .on_hover_text(
            "A board or part that is moved stops in front of the others and is not turned into one. What it already \
             runs into does not hold it.",
        );
    ui.add_space(4.0);
    if ui
        .add_enabled(!shown.is_reset, egui::Button::new("Reset Placement"))
        .on_hover_text("Back at the assembly's origin, not rotated (one undo step)")
        .on_disabled_hover_text("Already at the assembly's origin and not rotated")
        .clicked()
    {
        acts.push(Act::Reset);
    }
    if let Some(other) = crate::assembly_mate::buttons(ui, doc) {
        acts.push(Act::PutOn(other));
    }
    ui.add_space(4.0);
    let of = if part { "part" } else { "board" };
    ui.weak(format!(
        "X / Y / Z: where the {of}'s own origin is in the assembly. Rotation: about the assembly's X axis \
         first, then Y, then Z, through the {of}'s origin."
    ));
    apply(doc, id, acts);
}

/// Q-323 (ux review ph5-d #6): before File › Save / Ctrl+S writes assembly `doc`, a placement text typed into a
/// field of its selected board but not entered yet is taken as Enter would take it. `Err(reason)` = the text was
/// not taken (it stays red in its field with the reason, as after Enter) – the caller does not save then.
pub fn take_typed_placement(ctx: &egui::Context, doc: &mut AssemblyDoc) -> Result<(), String> {
    crate::assembly_parts::take_typed(ctx, doc)?;
    let Some((id, shown)) = doc
        .selected
        .and_then(|id| Some((id, doc.placement_shown(id)?)))
    else {
        return Ok(());
    };
    let key = doc.path.to_string_lossy().to_string();
    for f in Field::ALL {
        let fid = field_id(&key, id, f);
        let typed = ctx.data_mut(|d| d.remove_temp::<String>(fid));
        if let Some(t) = typed.filter(|t| *t != shown.texts[f.index()]) {
            doc.set_placement_text(id, f, &t)?;
        }
    }
    Ok(())
}

/// Nothing is selected: the boards and mechanical parts of the assembly as buttons that select one.
fn nothing_selected(ui: &mut egui::Ui, doc: &mut AssemblyDoc) {
    ui.label("Nothing selected");
    let boards: Vec<(OurId, String)> = doc
        .rows()
        .into_iter()
        .chain(doc.part_rows())
        .filter_map(|id| Some((id, doc.assembly().placed(id)?.0.to_string())))
        .collect();
    if boards.is_empty() {
        return;
    }
    crate::inspector_section(ui, "BOARDS AND PARTS");
    ui.weak("Select one to place it in the space of the assembly:");
    let mut acts = Vec::new();
    ui.horizontal_wrapped(|ui| {
        for (id, name) in &boards {
            let what = match id.kind() {
                IdKind::PartUse => "part",
                _ => "board",
            };
            let r = ui
                .button(name)
                .on_hover_text(format!("Select {what} {name} of the assembly"));
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Select {what} {name}"),
                )
            });
            if r.clicked() {
                acts.push(Act::Select(*id));
            }
        }
    });
    apply(doc, boards[0].0, acts);
}

fn apply(doc: &mut AssemblyDoc, id: OurId, acts: Vec<Act>) {
    for act in acts {
        // a refusal stays in the section (the field, the line under it, the status bar)
        let _ = match act {
            Act::Select(board) => {
                doc.select_board(board);
                Ok(())
            }
            Act::Text(f, text) => doc.set_placement_text(id, f, &text),
            Act::Turn(axis, quarters) => doc.turn_board(id, axis, quarters),
            Act::Reset => doc.reset_placement(id),
            Act::PutOn(other) => doc.put_on(Some(other)).map(|_| ()),
        };
    }
}

/// The Properties panel of the frame: the selected board entry of assembly `key` when an assembly is the document
/// the panel looks at (`true` = drawn, nothing else belongs into the panel).
pub(crate) fn panel(
    ui: &mut egui::Ui,
    key: Option<&str>,
    docs: &mut BTreeMap<String, AssemblyDoc>,
) -> bool {
    let Some(d) = key.and_then(|k| docs.get_mut(k)) else {
        return false;
    };
    egui::ScrollArea::vertical()
        .id_salt("assembly_props")
        .show(ui, |ui| self::ui(ui, d));
    true
}

/// The status bar part of the section: a text Properties › Placement did not take, and why.
pub(crate) fn status_bar(
    ui: &mut egui::Ui,
    key: Option<&str>,
    docs: &BTreeMap<String, AssemblyDoc>,
) {
    if let Some(t) = key
        .and_then(|k| docs.get(k))
        .and_then(|d| d.placement_status())
    {
        ui.separator();
        ui.colored_label(ui.visuals().error_fg_color, t);
    }
}

impl TracetiumApp {
    /// Q-215 ph2: the assembly whose tab is the active tab of the focused dock leaf (it gets the keys).
    pub fn focused_assembly(&self) -> Option<String> {
        let p = self.dock.focused_leaf()?;
        let l = self.dock.leaf(p).ok()?;
        match l.tabs().get(l.active.0) {
            Some(Tab::Assembly(k)) => Some(k.clone()),
            _ => None,
        }
    }

    /// Q-215 ph5 (d): the assembly File › Save, Edit › Undo / Redo and their keys act on – the focused assembly tab,
    /// or, while the Properties panel has the keyboard, the assembly whose board the panel shows: a placement typed
    /// or turned there is undone and saved without clicking the tab first.
    pub fn edit_assembly(&self) -> Option<String> {
        self.focused_assembly().or_else(|| {
            let l = self.dock.leaf(self.dock.focused_leaf()?).ok()?;
            match l.tabs().get(l.active.0) {
                Some(Tab::Properties) => self.props_assembly.clone(),
                _ => None,
            }
        })
    }

    /// Q-215 ph5 (b): keeps [`TracetiumApp::props_assembly`] – the focused assembly tab becomes the document of
    /// the Properties panel, another focused document tab ends that, a focused panel changes nothing.
    pub(crate) fn track_props_assembly(&mut self) {
        let focused = self
            .dock
            .focused_leaf()
            .and_then(|p| self.dock.leaf(p).ok())
            .and_then(|l| l.tabs().get(l.active.0).cloned());
        match focused {
            Some(Tab::Assembly(k)) => self.props_assembly = Some(k),
            Some(t) if t.is_document_area() => self.props_assembly = None,
            _ => {}
        }
        if self
            .props_assembly
            .as_ref()
            .is_some_and(|k| !self.assembly_docs.contains_key(k))
        {
            self.props_assembly = None;
        }
    }

    /// Q-215 ph5 (b): Assembly › Board Placement… / right-click a block › Placement… – the Properties panel comes
    /// to the front showing the selected board entry of assembly `key`.
    pub fn assembly_show_placement(&mut self, key: &str) {
        if self.assembly_docs.contains_key(key) {
            self.props_assembly = Some(key.to_string());
            if !self.activate_tab(&Tab::Properties) {
                self.show_panel(Tab::Properties);
            }
        }
    }

    /// Q-295 (G27 D4): the assembly the Assembly menu and View › System Nets act on – the focused assembly tab, else
    /// the only open assembly. `Err` = the hover text of the greyed items (what to do first).
    pub fn assembly_target(&self) -> Result<String, &'static str> {
        if let Some(k) = self.focused_assembly() {
            return Ok(k);
        }
        let mut keys = self.assembly_docs.keys();
        match (keys.next(), keys.next()) {
            (Some(k), None) => Ok(k.clone()),
            (None, _) => Err(assembly_doc::NONE_OPEN),
            _ => Err(assembly_doc::NONE_FOCUSED),
        }
    }
}
