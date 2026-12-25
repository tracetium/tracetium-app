//! The Power Analysis panel: steps 1 to 3 (nets, sources and loads, limits) of docs/pdn-ui.md, sections 3.2 to 3.4,
//! and the way to step 4 ([`results`]).
//! It draws a [`View`] and answers with commands; nothing is changed here.

use std::path::PathBuf;

use egui::{Id, RichText, Ui};
use tr_model::our_id::OurId;
use tr_model::{Board, ObjectId};
use tr_pdn_tree::edit::Part;
use tr_pdn_tree::settings::{
    ComponentRef, Detail, DeviceKind, Limit, LoadCurrent, NetRole, PowerDevice, RegulatorInput,
    ASSUMED_TEMPERATURE_MC,
};

use super::change::{estimate, value, Change, Field};
use super::field::{self, Spec, ANY, NOT_NEGATIVE};
use super::impedance_panel;
use super::map::MapChoice;
use super::results::{self, RunView, TableChoice, NO_RESULT};
use super::run::WayOut;
use super::tables::Place;
use super::value::Unit;
use super::view::{Line, NetRow, Step, View};
use crate::theme::palette;

/// Says what the results leave out; shown beside the button that will give them.
pub const DC_ONLY: &str = "DC only - no ripple, no noise, no heating by the current itself";

/// What the user asked for in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Change(Change),
    /// Select the pins of a component on the board.
    Select(ComponentRef, Vec<String>),
    LayerStack,
    Run,
    /// Stop the run under way.
    Cancel,
    /// The way out of the error of the last run.
    WayOut(WayOut),
    /// Show a place of the result on the board.
    Jump(Place),
    Report,
    /// Calculate the impedance of this supply net.
    Impedance(OurId),
    /// Search for capacitors that bring this supply net below its target.
    Propose(OurId),
    /// Write the page with the impedance alone.
    ImpedanceReport,
    /// Open a setup file.
    Open(PathBuf),
    /// Right-click on copper: this net of the board.
    AnalyseNet(tr_model::NetId),
}

/// The search field of `Add Net…` or `Choose Return Net…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    role: NetRole,
    text: String,
    /// The field takes the keyboard in the next frame.
    fresh: bool,
}

/// What the panel remembers between frames.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub step: Step,
    picker: Option<Picker>,
    /// `Set Current…`: this load's field takes the keyboard.
    to_current: Option<OurId>,
    /// A part that was just added: the first field of its line takes the keyboard.
    added: Option<ComponentRef>,
    pub map: MapChoice,
    pub table: TableChoice,
    /// The supply net of the Impedance part.
    pub rail: Option<OurId>,
}

/// From this width on a net, a limit, or a device with its fields, stands on one line of a table. The panel opens beside
/// Properties and is narrower: there each part gets lines of its own, so that nothing is out of sight.
const WIDE: f32 = 420.0;
const WIDE_DEVICES: f32 = 760.0;
/// How far the lines below the first one of a part stand in.
const INDENT: f32 = 22.0;

/// Longest list of the net search.
const HITS: usize = 40;

/// The board with its selection, for the two-way selection of the device table.
pub struct Selected<'a> {
    pub board: &'a Board,
    pub ids: &'a [ObjectId],
}

/// Pads of a component's pins on the board.
pub fn pads(board: &Board, designator: &str, pins: &[String]) -> Vec<ObjectId> {
    let Some(c) = board.component_by_designator(designator) else {
        return Vec::new();
    };
    board
        .pads_of(c.id)
        .filter(|p| pins.contains(&p.name))
        .map(|p| ObjectId::from(p.id))
        .collect()
}

impl Selected<'_> {
    /// The whole component, or one of the device's pins, is selected.
    fn has(&self, d: &PowerDevice) -> bool {
        let name = &d.component.designator;
        let Some(c) = self.board.component_by_designator(name) else {
            return false;
        };
        self.ids.contains(&ObjectId::from(c.id))
            || pads(self.board, name, &pins(&d.kind))
                .iter()
                .any(|p| self.ids.contains(p))
    }
}

fn pins(kind: &DeviceKind) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, t) in kind.terminals() {
        for p in &t.pins {
            if !out.contains(p) {
                out.push(p.clone());
            }
        }
    }
    out
}

pub fn kind_name(part: Part) -> &'static str {
    match part {
        Part::Source => "Voltage Source",
        Part::Load => "Load",
        Part::Resistor => "Resistor",
        Part::Series => "Series Element",
        Part::Regulator => "Regulator",
    }
}

const KINDS: [Part; 5] = [
    Part::Source,
    Part::Load,
    Part::Resistor,
    Part::Series,
    Part::Regulator,
];
const IGNORED: &str = "Ignored";

fn role_name(role: NetRole) -> &'static str {
    match role {
        NetRole::Ground => "Return",
        _ => "Supply",
    }
}

/// Draws the panel. `selected`: the board on screen, when it is the board of the setup. `run`: what its runs left.
pub fn show(
    ui: &mut Ui,
    panel: &mut Panel,
    v: &View,
    selected: Option<Selected<'_>>,
    run: RunView<'_>,
) -> Vec<Cmd> {
    if panel.step == Step::Results && run.done.is_none() {
        panel.step = Step::Limits;
    }
    let mut out = Vec::new();
    ui.horizontal_wrapped(|ui| {
        ui.label("Board:");
        ui.strong(crate::tab_name(&v.board));
    });
    step_strip(ui, panel, v, run);
    ui.separator();
    if panel.step == Step::Impedance {
        impedance_panel::show(ui, panel, v, run, &mut out);
        return out;
    }
    // the lines the footer needs: in a narrow panel the buttons and what stands beside them take two
    let told = run.stage.is_some() || run.error.is_some();
    let more = [told, !v.blockers.is_empty()];
    let foot = 96.0 + 26.0 * more.iter().filter(|l| **l).count() as f32;
    let height = (ui.available_height() - foot).max(80.0);
    if panel.step == Step::Results {
        // the tables scroll on their own, so that their heads stay in view
        let size = egui::vec2(ui.available_width(), height);
        ui.allocate_ui(size, |ui| {
            ui.set_min_height(height);
            results::show(ui, panel, &v.board, run, &mut out);
        });
    } else {
        egui::ScrollArea::both()
            .id_salt("pdn_step")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| match panel.step {
                Step::Rails => rails(ui, panel, v, &mut out),
                Step::Devices => devices(ui, panel, v, selected.as_ref(), &mut out),
                Step::Limits => limits(ui, v, &mut out),
                Step::Results | Step::Impedance => {}
            });
    }
    ui.separator();
    results::status(ui, run, &mut out);
    footer(ui, panel, v, run, &mut out);
    out
}

fn step_strip(ui: &mut Ui, panel: &mut Panel, v: &View, run: RunView<'_>) {
    let pal = palette(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        for (step, name) in [
            (Step::Rails, "1 Rails"),
            (Step::Devices, "2 Sources and Loads"),
            (Step::Limits, "3 Limits"),
        ] {
            let on = panel.step == step;
            let missing = v.open(step);
            let text = match missing {
                true => RichText::new(format!("{name} !")).color(pal.wrn),
                false => RichText::new(name),
            };
            let r = ui.selectable_label(on, text);
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, name)
            });
            let r = match missing {
                true => r.on_hover_text("Something is missing here"),
                false => r,
            };
            if r.clicked() {
                panel.step = step;
                panel.picker = None;
            }
            ui.weak("–");
        }
        let on = panel.step == Step::Results;
        let text = match run.done.is_some_and(|d| d.outdated) {
            true => RichText::new("4 Results !").color(pal.wrn),
            false => RichText::new("4 Results"),
        };
        let r = ui.add_enabled(run.done.is_some(), egui::Button::selectable(on, text));
        field::name(ui, &r, "4 Results");
        if r.on_disabled_hover_text(NO_RESULT).clicked() {
            panel.step = Step::Results;
            panel.picker = None;
        }
        // no dash: it does not follow from the results
        let on = panel.step == Step::Impedance;
        let r = ui.selectable_label(on, "Impedance");
        if r.on_hover_text("Impedance of a supply over frequency, against its target")
            .clicked()
        {
            panel.step = Step::Impedance;
            panel.picker = None;
        }
    });
}

fn footer(ui: &mut Ui, panel: &mut Panel, v: &View, run: RunView<'_>, out: &mut Vec<Cmd>) {
    let ready = v.blockers.is_empty();
    let pal = palette(ui.ctx());
    let strong = |text: &str| egui::Button::new(RichText::new(text).color(pal.ac_tx)).fill(pal.ac);
    ui.horizontal_wrapped(|ui| {
        let next = match panel.step {
            Step::Rails => Some((Step::Devices, "Next: Sources and Loads")),
            Step::Devices => Some((Step::Limits, "Next: Limits")),
            Step::Limits | Step::Results | Step::Impedance => None,
        };
        if let Some((step, text)) = next {
            // the way on is lit once this step has all it needs
            let done = !v.open(panel.step) && !ready;
            let b = if done {
                strong(text)
            } else {
                egui::Button::new(text)
            };
            if ui.add(b).clicked() {
                panel.step = step;
                panel.picker = None;
            }
        }
        // a result that still fits needs no second run
        let current = run.done.is_some_and(|d| !d.outdated);
        let text = match run.done.is_some_and(|d| d.outdated) {
            true => "Run Again",
            false => "Run Analysis",
        };
        let free = ready && run.stage.is_none();
        let button = match free && !current {
            true => strong(text),
            false => egui::Button::new(text),
        };
        let list: Vec<&str> = v.blockers.iter().map(|b| b.text.as_str()).collect();
        let why = match ready {
            true => "A run is under way".to_string(),
            false => list.join("\n"),
        };
        let r = ui.add_enabled(free, button);
        if r.on_disabled_hover_text(why).clicked() {
            out.push(Cmd::Run);
        }
        let report = egui::Button::new("Write Report…");
        let r = ui.add_enabled(run.done.is_some(), report);
        if r.on_hover_text("One page with the result, for the output folder of the project")
            .on_disabled_hover_text(NO_RESULT)
            .clicked()
        {
            out.push(Cmd::Report);
        }
        if let Some(d) = run.done {
            ui.weak(results::assumptions_text(&d.analysis));
        }
    });
    if let Some(first) = v.blockers.first() {
        let more = match v.blockers.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        let r = ui.add(
            egui::Label::new(RichText::new(format!("{}{more}", first.text)).color(pal.wrn))
                .truncate()
                .sense(egui::Sense::click()),
        );
        if r.on_hover_text("Click: go to the step that needs it")
            .clicked()
        {
            panel.step = first.step;
        }
    }
    ui.add(egui::Label::new(RichText::new(DC_ONLY).weak()).truncate());
}

// ---- step 1 ----------------------------------------------------------------------------------------------------

fn rails(ui: &mut Ui, panel: &mut Panel, v: &View, out: &mut Vec<Cmd>) {
    let pal = palette(ui.ctx());
    let ticked = |role: NetRole| v.nets.iter().any(|n| n.ticked && n.role == role);
    if v.nets.is_empty() {
        ui.label("No power nets chosen");
    }
    let sure: Vec<(String, NetRole)> = v
        .nets
        .iter()
        .filter(|n| n.sure && !n.ticked)
        .map(|n| (n.net.clone(), n.role))
        .collect();
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Add Net…")
            .on_hover_text("Search all nets of the design")
            .clicked()
        {
            open_picker(panel, NetRole::Supply);
        }
        if ticked(NetRole::Supply)
            && !ticked(NetRole::Ground)
            && ui
                .button("Choose Return Net…")
                .on_hover_text(
                    "The net the current goes back through; every voltage is shown against it",
                )
                .clicked()
        {
            open_picker(panel, NetRole::Ground);
        }
        if !sure.is_empty()
            && ui
                .button(format!("Tick {} Proposed", sure.len()))
                .on_hover_text("The nets with a reason of the design itself, not only a name")
                .clicked()
        {
            out.push(Cmd::Change(Change::Take(sure.clone())));
        }
    });
    if panel.picker.is_some() {
        picker(ui, panel, v, out);
    }
    if v.nets.is_empty() {
        return;
    }
    if ui.available_width() < WIDE {
        for row in &v.nets {
            ui.horizontal(|ui| net_cells(ui, row, out));
            ui.horizontal_wrapped(|ui| {
                ui.add_space(INDENT);
                ui.label(why(row, pal.wrn));
            });
        }
    } else {
        egui::Grid::new("pdn_nets")
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                for head in ["Net", "Role", "Voltage", "Why"] {
                    ui.strong(head);
                }
                ui.end_row();
                for row in &v.nets {
                    net_cells(ui, row, out);
                    ui.label(why(row, pal.wrn));
                    ui.end_row();
                }
            });
    }
    if v.nets.iter().any(|n| n.ticked) {
        let back: Vec<&str> = v
            .nets
            .iter()
            .filter(|n| n.ticked && n.role == NetRole::Ground)
            .map(|n| n.net.as_str())
            .collect();
        ui.add_space(4.0);
        ui.weak(match back.is_empty() {
            true => "Voltages are shown once a return net is chosen.".to_string(),
            false => format!("Voltages are counted from {} (0 V).", back.join(", ")),
        });
    }
}

/// The tick box, the role and the voltage of a net.
fn net_cells(ui: &mut Ui, row: &NetRow, out: &mut Vec<Cmd>) {
    let mut on = row.ticked;
    if ui.checkbox(&mut on, &row.net).changed() {
        out.push(Cmd::Change(match on {
            true => Change::Take(vec![(row.net.clone(), row.role)]),
            false => Change::Drop(row.net.clone()),
        }));
    }
    let mut role = row.role;
    let list = egui::ComboBox::from_id_salt(("pdn_role", &row.net))
        .selected_text(role_name(role))
        .width(70.0)
        .show_ui(ui, |ui| {
            for r in [NetRole::Supply, NetRole::Ground] {
                ui.selectable_value(&mut role, r, role_name(r));
            }
        });
    field::name(ui, &list.response, &format!("Role of {}", row.net));
    if role != row.role {
        // a role is only chosen for a net of the analysis, so choosing one takes the net in
        out.push(Cmd::Change(Change::Take(vec![(row.net.clone(), role)])));
    }
    match (row.ticked, row.voltage) {
        (true, Some(uv)) => ui.label(Unit::Volt.text(uv)),
        (true, None) => ui
            .label("–")
            .on_hover_text("No source with a voltage reaches this net yet"),
        _ => ui.label(""),
    };
}

/// Why the net is in the list.
fn why(row: &NetRow, warn: egui::Color32) -> RichText {
    match row.why.ends_with("please confirm") && !row.ticked {
        true => RichText::new(&row.why).color(warn),
        false => RichText::new(&row.why),
    }
}

fn open_picker(panel: &mut Panel, role: NetRole) {
    panel.picker = Some(Picker {
        role,
        text: String::new(),
        fresh: true,
    });
}

/// Nets whose name holds the text, the ones that start with it first.
fn hits<'v>(v: &'v View, p: &Picker) -> Vec<&'v str> {
    let want = p.text.trim().to_lowercase();
    let taken = |name: &str| {
        let row = v.nets.iter().find(|n| n.net == name);
        row.is_some_and(|n| n.ticked && n.role == p.role)
    };
    let mut names: Vec<(bool, &str)> = v
        .basis
        .netlist
        .nets
        .iter()
        .map(|n| n.name.as_str())
        .filter(|n| !taken(n))
        .filter_map(|n| {
            let low = n.to_lowercase();
            low.contains(&want).then(|| (!low.starts_with(&want), n))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| tr_conn::natural(a.1, b.1)));
    names.into_iter().map(|(_, n)| n).collect()
}

fn picker(ui: &mut Ui, panel: &mut Panel, v: &View, out: &mut Vec<Cmd>) {
    let Some(p) = panel.picker.as_mut() else {
        return;
    };
    let mut chosen: Option<String> = None;
    let mut close = false;
    ui.group(|ui| {
        ui.horizontal(|ui| {
            let label = ui.label(match p.role {
                NetRole::Ground => "Return net:",
                _ => "Net:",
            });
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut p.text)
                        .id(Id::new("pdn_net_search"))
                        .hint_text("part of the name")
                        .desired_width(140.0),
                )
                .labelled_by(label.id);
            if std::mem::take(&mut p.fresh) {
                field.request_focus();
            }
            let (enter, esc) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if field.lost_focus() && enter {
                // without a text the first net of the list is nobody's choice
                match p.text.trim().is_empty() {
                    true => p.fresh = true,
                    false => chosen = hits(v, p).first().map(|n| n.to_string()),
                }
            }
            close = esc || ui.button("Close Search").clicked();
        });
        let all = hits(v, p);
        if all.is_empty() {
            ui.weak("No net has this in its name");
        }
        egui::ScrollArea::vertical()
            .id_salt("pdn_net_hits")
            .max_height(150.0)
            .show(ui, |ui| {
                for n in all.iter().take(HITS) {
                    let r = ui.selectable_label(false, *n);
                    // the table below names the same net
                    let name = format!("Take {n}");
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                    });
                    if r.clicked() {
                        chosen = Some(n.to_string());
                    }
                }
            });
        if all.len() > HITS {
            ui.weak(format!("{} more: type a longer part", all.len() - HITS));
        }
    });
    if let Some(net) = chosen {
        out.push(Cmd::Change(Change::Take(vec![(net, p.role)])));
        close = true;
    }
    if close {
        panel.picker = None;
    }
}

// ---- step 2 ----------------------------------------------------------------------------------------------------

fn devices(
    ui: &mut Ui,
    panel: &mut Panel,
    v: &View,
    selected: Option<&Selected<'_>>,
    out: &mut Vec<Cmd>,
) {
    if v.lines.is_empty() && v.candidates.is_empty() {
        ui.label("Tick a supply net and its return in step 1 first.");
        return;
    }
    let mut notes: Vec<String> = Vec::new();
    if !v.lines.is_empty() {
        let wide = ui.available_width() >= WIDE_DEVICES;
        let mut lines = |ui: &mut Ui| {
            for line in &v.lines {
                match line {
                    Line::Heading(text) => {
                        ui.weak(*text);
                    }
                    Line::Rail { net, depth } => {
                        let line = |ui: &mut Ui| rail_line(ui, v, *net, *depth);
                        match wide {
                            true => line(ui),
                            false => ui.horizontal(line).inner,
                        }
                    }
                    Line::Device { id, depth } => {
                        let Some(d) = v.doc.devices.iter().find(|d| d.id == *id) else {
                            continue;
                        };
                        let row = Row {
                            wide,
                            depth: *depth,
                            selected: selected.is_some_and(|s| s.has(d)),
                            to_current: panel.to_current.take_if(|c| c == id).is_some()
                                | panel.added.take_if(|c| *c == d.component).is_some(),
                        };
                        device_line(ui, v, d, row, out, &mut notes);
                    }
                }
                ui.end_row();
            }
        };
        if wide {
            egui::Grid::new("pdn_devices")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    for head in ["Device", "Kind", "Pins", "Value"] {
                        ui.strong(head);
                    }
                    ui.end_row();
                    lines(ui);
                });
        } else {
            lines(ui);
        }
    }
    let pal = palette(ui.ctx());
    for n in notes {
        ui.colored_label(pal.err, n);
    }
    ignored(ui, v, out);
    others(ui, v, out);
    for cmd in out.iter() {
        if let Cmd::Change(Change::AddPart(part, ..)) = cmd {
            panel.added = Some(part.clone());
        }
    }
    if !v.notes.is_empty() {
        egui::CollapsingHeader::new(format!("Notes ({})", v.notes.len()))
            .id_salt("pdn_notes")
            .show(ui, |ui| {
                for n in &v.notes {
                    ui.label(n);
                }
            });
    }
}

/// `CORE  3.3 V  Loads 2.35 A of 3 A`.
fn rail_line(ui: &mut Ui, v: &View, net: OurId, depth: usize) {
    let name = v.doc.net(net).map_or("?", |n| n.net.as_str());
    ui.horizontal(|ui| {
        ui.add_space(14.0 * depth as f32 + 8.0);
        ui.strong(name);
    });
    ui.label(match v.volts.nets.get(&net) {
        Some(uv) => Unit::Volt.text(*uv),
        None => "–".into(),
    });
    ui.label("");
    let Some(d) = v.draws.get(&net) else {
        ui.label("");
        return;
    };
    let pal = palette(ui.ctx());
    let mut text = format!("Loads {}", Unit::Ampere.text(d.ua));
    if !d.unknown.is_empty() {
        text.push_str(" + unknown");
    }
    if let Some(most) = d.available_ua {
        text.push_str(&format!(" of {}", Unit::Ampere.text(most)));
    }
    let over = d.available_ua.is_some_and(|most| d.ua > most);
    let mut hover = String::from(match over {
        true => "More than the source can deliver",
        false => "The sum of the loads of this rail and of what it feeds",
    });
    if !d.unknown.is_empty() {
        let part = |id: &OurId| {
            let d = v.doc.devices.iter().find(|d| d.id == *id);
            d.map_or("?", |d| d.component.designator.as_str())
        };
        let names: Vec<&str> = d.unknown.iter().map(part).collect();
        hover.push_str(&format!("\nNot known yet: {}", names.join(", ")));
    }
    if d.shared {
        hover.push_str("\nAnother source carries a part of it, or can");
    }
    let text = RichText::new(text);
    ui.label(if over { text.color(pal.err) } else { text })
        .on_hover_text(hover);
}

/// How a device is drawn: on one line of the table or on lines of its own, how deep in the tree, marked as selected,
/// and whether its current takes the keyboard.
struct Row {
    wide: bool,
    depth: usize,
    selected: bool,
    to_current: bool,
}

fn device_line(
    ui: &mut Ui,
    v: &View,
    d: &PowerDevice,
    row: Row,
    out: &mut Vec<Cmd>,
    notes: &mut Vec<String>,
) {
    let mut current = row.to_current;
    if row.wide {
        device_name(ui, v, d, &row, &mut current, out);
        pins_cell(ui, v, &d.kind);
        ui.horizontal(|ui| values(ui, &v.board, d, current, false, out, notes));
        return;
    }
    ui.horizontal(|ui| device_name(ui, v, d, &row, &mut current, out));
    ui.horizontal(|ui| {
        ui.add_space(14.0 * row.depth as f32 + INDENT);
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Pins");
                pins_cell(ui, v, &d.kind);
            });
            values(ui, &v.board, d, current, true, out, notes);
        });
    });
}

/// The name with its menu and the list of kinds.
fn device_name(
    ui: &mut Ui,
    v: &View,
    d: &PowerDevice,
    row: &Row,
    current: &mut bool,
    out: &mut Vec<Cmd>,
) {
    let name = &d.component.designator;
    let select = || Cmd::Select(d.component.clone(), pins(&d.kind));
    let r = ui
        .horizontal(|ui| {
            ui.add_space(14.0 * row.depth as f32);
            ui.selectable_label(row.selected, name)
        })
        .inner;
    let comment = tr_pdn_tree::edit::component(&v.basis.netlist, &d.component)
        .map(|c| c.comment.clone())
        .filter(|c| !c.is_empty());
    let r =
        r.on_hover_text(comment.unwrap_or_else(|| "Click: select its pins on the board".into()));
    if r.clicked() {
        out.push(select());
    }
    r.context_menu(|ui| {
        if ui.button("Select on Board").clicked() {
            out.push(select());
            ui.close();
        }
        let load = matches!(d.kind, DeviceKind::Load { .. });
        if ui
            .add_enabled(load, egui::Button::new("Set Current…"))
            .on_disabled_hover_text("Only a load has a current of its own")
            .clicked()
        {
            *current = true;
            ui.close();
        }
        if let DeviceKind::Load { current, .. } = &d.kind {
            let mut each = matches!(current, LoadCurrent::PerPin(_));
            if ui.checkbox(&mut each, "Current for Each Pin").changed() {
                out.push(Cmd::Change(Change::PerPin(d.id, each)));
                ui.close();
            }
        }
        if let Some(text) = match d.kind {
            DeviceKind::Regulator { .. } => Some("Swap Input and Output"),
            DeviceKind::Series { .. } => Some("Swap Sides"),
            _ => None,
        } {
            if ui.button(text).clicked() {
                out.push(Cmd::Change(Change::Swap(d.id)));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Ignore Device").clicked() {
            out.push(Cmd::Change(Change::Ignore(d.component.clone())));
            ui.close();
        }
    });
    let now = Part::of(&d.kind);
    if let Some(choice) = kind_list(ui, Id::new(("pdn_kind", d.id)), name, Some(now)) {
        out.push(Cmd::Change(match choice {
            Some(p) => Change::SetPart(d.id, p),
            None => Change::Ignore(d.component.clone()),
        }));
    }
}

/// The list of kinds. `Some(None)`: `Ignored` was chosen.
fn kind_list(ui: &mut Ui, id: Id, device: &str, now: Option<Part>) -> Option<Option<Part>> {
    let mut chosen = None;
    let list = egui::ComboBox::from_id_salt(id)
        .selected_text(now.map_or(IGNORED, kind_name))
        .width(110.0)
        .show_ui(ui, |ui| {
            for p in KINDS {
                if ui.selectable_label(now == Some(p), kind_name(p)).clicked() {
                    chosen = Some(Some(p));
                }
            }
            if ui.selectable_label(now.is_none(), IGNORED).clicked() {
                chosen = Some(None);
            }
        });
    field::name(ui, &list.response, &format!("Kind of {device}"));
    chosen.filter(|c| *c != now)
}

fn pins_cell(ui: &mut Ui, v: &View, kind: &DeviceKind) {
    let words = match kind {
        DeviceKind::Regulator { .. } => ["in", "", "out", ""],
        DeviceKind::Series { .. } => ["", "to", "", ""],
        _ => ["", "back", "", ""],
    };
    let mut short: Vec<String> = Vec::new();
    let mut long: Vec<String> = Vec::new();
    for ((_, t), word) in kind.terminals().iter().zip(words) {
        let net = v.doc.net(t.net).map_or("?", |n| n.net.as_str());
        long.push(format!("{net}: {}", t.pins.join(", ")));
        let hidden = matches!(kind, DeviceKind::Regulator { .. }) && word.is_empty();
        if hidden {
            continue;
        }
        let some = match t.pins.len() {
            0..=4 => t.pins.join(", "),
            n => format!("{} … ({n})", t.pins[..3].join(", ")),
        };
        short.push(format!("{word} {some}").trim().to_string());
    }
    ui.label(short.join(" ")).on_hover_text(long.join("\n"));
}

/// The fields of a kind: (field, label, unit, range, text of the empty field).
fn fields(kind: &DeviceKind) -> Vec<(Field, String, Unit, field::Range, &'static str)> {
    let ohms = |f, label: &str| (f, label.to_string(), Unit::Ohm, NOT_NEGATIVE, "missing");
    let volts = |label: &str| {
        (
            Field::Voltage,
            label.to_string(),
            Unit::Volt,
            ANY,
            "missing",
        )
    };
    let most = (
        Field::MaxCurrent,
        "Can deliver".to_string(),
        Unit::Ampere,
        NOT_NEGATIVE,
        "not given",
    );
    match kind {
        DeviceKind::Source { .. } => {
            vec![
                volts("Voltage"),
                ohms(Field::OutputResistance, "Resistance"),
                most,
            ]
        }
        DeviceKind::Regulator { input, .. } => {
            let loss = match input {
                RegulatorInput::Efficiency { .. } => (
                    Field::Efficiency,
                    "Efficiency".to_string(),
                    Unit::Percent,
                    (1, 1_000_000),
                    "missing",
                ),
                RegulatorInput::Bias { .. } => (
                    Field::OwnConsumption,
                    "Own consumption".to_string(),
                    Unit::SmallAmpere,
                    NOT_NEGATIVE,
                    "missing",
                ),
            };
            vec![
                volts("Output voltage"),
                loss,
                ohms(Field::OutputResistance, "Resistance"),
                most,
            ]
        }
        DeviceKind::Load { current, .. } => {
            let one = |f, label| (f, label, Unit::Ampere, NOT_NEGATIVE, "missing");
            match current {
                LoadCurrent::Total(_) => vec![one(Field::Current, "Current".to_string())],
                LoadCurrent::PerPin(pins) => pins
                    .iter()
                    .map(|(p, _)| one(Field::PinCurrent(p.clone()), format!("Pin {p}")))
                    .collect(),
            }
        }
        DeviceKind::Series { .. } => {
            let mut all = vec![ohms(Field::Resistance, "Resistance")];
            if Part::of(kind) == Part::Series {
                all.push((
                    Field::Drop,
                    "Fixed drop".to_string(),
                    Unit::Volt,
                    NOT_NEGATIVE,
                    "missing",
                ));
            }
            all
        }
    }
}

/// The fields of a device; `below`: one below the other.
fn values(
    ui: &mut Ui,
    board: &str,
    d: &PowerDevice,
    to_current: bool,
    below: bool,
    out: &mut Vec<Cmd>,
    notes: &mut Vec<String>,
) {
    if let DeviceKind::Regulator { input, .. } = &d.kind {
        let was = matches!(input, RegulatorInput::Bias { .. });
        let mut linear = was;
        let list = egui::ComboBox::from_id_salt(("pdn_input", d.id))
            .selected_text(if linear { "Linear" } else { "Switching" })
            .width(80.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut linear, false, "Switching");
                ui.selectable_value(&mut linear, true, "Linear");
            });
        let name = format!("Losses of {}", d.component.designator);
        field::name(ui, &list.response, &name);
        if linear != was {
            out.push(Cmd::Change(Change::Linear(d.id, linear)));
        }
    }
    let mut missing = false;
    for (i, (f, label, unit, range, empty)) in fields(&d.kind).into_iter().enumerate() {
        let id = Id::new(("pdn_value", board, d.id, &f));
        let stored = value(&d.kind, d.max_current_ua, &f).flatten();
        let name = format!("{} {label}", d.component.designator);
        let spec = Spec {
            label: &label,
            name: &name,
            unit,
            range,
            empty,
        };
        missing |= stored.is_none() && matches!(f, Field::Current | Field::PinCurrent(_));
        let (r, new) = match below {
            true => ui.horizontal(|ui| field::show(ui, id, &spec, stored)).inner,
            false => field::show(ui, id, &spec, stored),
        };
        if to_current && i == 0 {
            r.request_focus();
            r.scroll_to_me(None);
        }
        if let Some(v) = new {
            out.push(Cmd::Change(Change::Value(d.id, f, v)));
        }
        if let Some(n) = field::note(ui, id) {
            notes.push(format!("{} {n}", d.component.designator));
        }
    }
    if missing {
        let pal = palette(ui.ctx());
        ui.colored_label(pal.wrn, "Current missing")
            .on_hover_text("It is not taken as 0: give the current of the load");
    }
}

fn ignored(ui: &mut Ui, v: &View, out: &mut Vec<Cmd>) {
    if v.doc.ignored.is_empty() {
        return;
    }
    ui.add_space(6.0);
    egui::Grid::new("pdn_ignored")
        .num_columns(2)
        .show(ui, |ui| {
            for c in &v.doc.ignored {
                let r = ui.label(&c.designator);
                r.context_menu(|ui| {
                    if ui.button("Take Device Back").clicked() {
                        out.push(Cmd::Change(Change::Unignore(c.clone())));
                        ui.close();
                    }
                });
                let id = Id::new(("pdn_ignored_kind", &c.designator, &c.source_key));
                if let Some(Some(p)) = kind_list(ui, id, &c.designator, None) {
                    out.push(Cmd::Change(Change::TakeBack(c.clone(), p)));
                }
                ui.end_row();
            }
        });
}

/// Components on the ticked nets that are no device: most of them (capacitors, pull-ups) never will be.
fn others(ui: &mut Ui, v: &View, out: &mut Vec<Cmd>) {
    if v.candidates.is_empty() {
        return;
    }
    let any = |of: fn(&DeviceKind) -> bool| v.doc.devices.iter().any(|d| of(&d.kind));
    let source = any(|k| matches!(k, DeviceKind::Source { .. }));
    let load = any(|k| matches!(k, DeviceKind::Load { .. }));
    ui.add_space(6.0);
    if !source {
        ui.label("Choose what feeds the supply: open the list and add it as a Voltage Source.");
    } else if !load {
        ui.label("Choose what the supply feeds: open the list and add it as a Load.");
    }
    egui::CollapsingHeader::new(format!(
        "Other Parts on These Nets ({})",
        v.candidates.len()
    ))
    .id_salt("pdn_others")
    .default_open(!source || !load)
    .show(ui, |ui| {
        egui::Grid::new("pdn_candidates")
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                for c in &v.candidates {
                    let name = &c.component.designator;
                    let comment = tr_pdn_tree::edit::component(&v.basis.netlist, &c.component)
                        .map_or("", |c| c.comment.as_str());
                    ui.label(name).on_hover_text(comment);
                    // the way on stands before the texts of any length
                    ui.menu_button(format!("Add {name} as"), |ui| {
                        for p in KINDS {
                            if ui.button(kind_name(p)).clicked() {
                                let part = c.component.clone();
                                out.push(Cmd::Change(Change::AddPart(part, c.net, p)));
                                ui.close();
                            }
                        }
                    });
                    ui.label(v.doc.net(c.net).map_or("?", |n| n.net.as_str()));
                    ui.label(comment);
                    ui.end_row();
                }
            });
    });
}

// ---- step 3 ----------------------------------------------------------------------------------------------------

const LIMITS: [(&str, Unit, field::Range); 3] = [
    ("Allowed drop", Unit::Percent, (1, 1_000_000)),
    ("Allowed current density", Unit::Density, (1, 1 << 53)),
    ("Allowed via current", Unit::Ampere, (1, 1 << 53)),
];

/// The mark of a temperature nobody gave, and the button that takes it over.
fn assumed(ui: &mut Ui, shown: i64, out: &mut Vec<Cmd>) {
    ui.colored_label(palette(ui.ctx()).wrn, "assumed")
        .on_hover_text("Hot copper has a higher resistance: about 0.4 % for each °C");
    let r = ui.button("Confirm Temperature");
    if r.on_hover_text("Take it as your own value").clicked() {
        out.push(Cmd::Change(Change::Temperature(Some(shown))));
    }
}

fn limits(ui: &mut Ui, v: &View, out: &mut Vec<Cmd>) {
    let pal = palette(ui.ctx());
    let mut notes: Vec<String> = Vec::new();
    let all = v.doc.limits.entries();
    let wide = ui.available_width() >= WIDE;
    egui::Grid::new("pdn_limits").num_columns(3).show(ui, |ui| {
        for (i, ((about, limit), (label, unit, range))) in all.into_iter().zip(LIMITS).enumerate() {
            let id = Id::new(("pdn_limit", &v.board, about.key));
            let spec = Spec {
                label,
                name: label,
                unit,
                range,
                empty: "No limit",
            };
            let (r, new) = field::show(ui, id, &spec, limit.value());
            if let Some(v) = new {
                let limit = v.map_or(Limit::Off, Limit::Set);
                out.push(Cmd::Change(Change::Limit(i, limit)));
            }
            r.context_menu(|ui| {
                if ui.button("Reset to Estimate").clicked() {
                    out.push(Cmd::Change(Change::Limit(i, estimate(i))));
                    ui.close();
                }
            });
            if !wide {
                ui.end_row();
                ui.label("");
            }
            ui.horizontal(|ui| match limit {
                Limit::Estimate(_) => {
                    let same = limit == estimate(i);
                    ui.colored_label(pal.wrn, "Estimate")
                        .on_hover_text(match same {
                            true => about.reason,
                            false => "Filled in by another version of the program",
                        });
                    if ui
                        .button("Confirm")
                        .on_hover_text("Take the estimate over as your own value")
                        .clicked()
                    {
                        out.push(Cmd::Change(Change::Limit(i, limit.confirmed())));
                    }
                }
                Limit::Off => {
                    ui.weak("No limit").on_hover_text("This is not checked");
                }
                Limit::Set(_) => {
                    ui.weak("Set by you");
                }
            });
            ui.end_row();
            notes.extend(field::note(ui, id));
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        let id = Id::new(("pdn_temperature", &v.board));
        let spec = Spec {
            label: "Copper temperature",
            name: "Copper temperature",
            unit: Unit::Celsius,
            range: (-100_000, 300_000),
            empty: "",
        };
        let given = v.doc.copper.temperature_mc;
        let shown = given.unwrap_or(ASSUMED_TEMPERATURE_MC);
        let (_, new) = field::show(ui, id, &spec, Some(shown));
        if let Some(t) = new {
            out.push(Cmd::Change(Change::Temperature(t)));
        }
        if given.is_none() && wide {
            assumed(ui, shown, out);
        }
        notes.extend(field::note(ui, id));
    });
    if let (None, false) = (v.doc.copper.temperature_mc, wide) {
        ui.horizontal(|ui| {
            ui.add_space(INDENT);
            assumed(ui, ASSUMED_TEMPERATURE_MC, out);
        });
    }
    ui.horizontal(|ui| {
        let id = Id::new(("pdn_plating", &v.board));
        let spec = Spec {
            label: "Via plating",
            name: "Via plating",
            unit: Unit::Micrometre,
            range: (1, 1_000_000),
            empty: "missing",
        };
        let (r, new) = field::show(ui, id, &spec, v.doc.copper.plating_nm);
        r.on_hover_text(
            "Thickness of the copper on the wall of a hole; the board file does not hold it",
        );
        if let Some(t) = new {
            out.push(Cmd::Change(Change::Plating(t)));
        }
        notes.extend(field::note(ui, id));
    });
    for n in notes {
        ui.colored_label(pal.err, n);
    }
    ui.horizontal(|ui| {
        ui.label("Detail");
        for (d, name) in [
            (Detail::Coarse, "Coarse"),
            (Detail::Normal, "Normal"),
            (Detail::Fine, "Fine"),
        ] {
            let edge = tr_pdn_tree::problem::mesh(d).max_edge_m * 1e3;
            if ui
                .radio(v.doc.detail == d, name)
                .on_hover_text(format!(
                    "Pieces of copper up to {edge} mm; finer takes longer"
                ))
                .clicked()
                && v.doc.detail != d
            {
                out.push(Cmd::Change(Change::Detail(d)));
            }
        }
    });
    ui.separator();
    ui.strong("Copper thickness, from the layer stack");
    egui::Grid::new("pdn_layers").num_columns(2).show(ui, |ui| {
        for (name, nm) in &v.basis.layers {
            ui.label(name);
            match *nm > 0 {
                true => ui.label(Unit::Micrometre.text(*nm)),
                false => ui.colored_label(pal.err, "missing"),
            };
            ui.end_row();
        }
    });
    if ui
        .button("Layer Stack…")
        .on_hover_text("Show the layer stack of the board")
        .clicked()
    {
        out.push(Cmd::LayerStack);
    }
}
