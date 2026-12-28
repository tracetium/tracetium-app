//! The Impedance part of the panel: what the rail is seen from, its target, the chart, and the values of planes,
//! regulators and capacitors. Everything stands below each other, as the docked panel is narrow.

use egui::{Id, RichText, Ui};
use tr_pdn_ac::Sweep;
use tr_pdn_tree::impedance::{CapacitorValues, ImpedanceInput, OutputModel};
use tr_pdn_tree::settings::ComponentRef;

use super::change::Change;
use super::field::{self, Range, Spec};
use super::impedance::{self, port_name, si, Swept, F_MAX_HZ, F_MIN_HZ};
use super::impedance_view::{Group, ImpedanceView};
use super::panel::{Cmd, Panel};
use super::proposal_panel;
use super::results::{self, RunView};
use super::value::Unit;
use super::view::View;
use super::z_chart;
use crate::theme::palette;

/// What the numbers leave out; shown beside the button that gives them.
pub const LIMITS: &str = "One plane pair as a rectangle";
const LIMITS_FULL: &str =
    "The supply and the return are one pair of planes, taken as a rectangle of the same area.\n\
     Other layers, slots and the package and die of the load are not in the model.";

pub(super) const MOST: i64 = 1 << 53;
const LIST_WIDTH: f32 = 118.0;
/// Bands above the target that are named one by one.
const BANDS: usize = 4;

/// The fields of one rail and why their last texts were not taken.
pub(super) struct Fields {
    pub at: Id,
    pub notes: Vec<String>,
}

/// One field: label, accessible name, unit and range.
pub(super) struct Item<'a>(pub &'a str, pub &'a str, pub Unit, pub Range);

impl Fields {
    /// Draws a field on a line of its own. `other`: what counts while it is empty, and where that is from; nothing
    /// means that the value is missing.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        key: impl std::hash::Hash + std::fmt::Debug,
        Item(label, name, unit, range): Item<'_>,
        slot: &mut Option<i64>,
        other: Option<(String, &str)>,
    ) {
        let id = self.at.with(key);
        let empty = match &other {
            Some((text, _)) => text.as_str(),
            None => "missing",
        };
        let spec = Spec {
            label,
            name,
            unit,
            range,
            empty,
        };
        ui.horizontal(|ui| {
            let (_, new) = field::show(ui, id, &spec, *slot);
            if let (Some((_, from)), None) = (&other, *slot) {
                ui.weak(*from);
            }
            if let Some(v) = new {
                *slot = v;
            }
        });
        self.notes.extend(field::note(ui, id));
    }
}

pub fn show(ui: &mut Ui, panel: &mut Panel, v: &View, run: RunView<'_>, out: &mut Vec<Cmd>) {
    let Some(z) = run.impedance else {
        ui.label("Tick a supply net and its return in step 1 first.");
        return;
    };
    let told = run.stage.is_some() || run.impedance_error.is_some();
    let more = [told, !z.blockers.is_empty()];
    let foot = 74.0 + 26.0 * more.iter().filter(|l| **l).count() as f32;
    let height = (ui.available_height() - foot).max(80.0);
    let mut new = z.input.clone();
    let mut f = Fields {
        at: Id::new(("pdn_z", &v.board, z.supply)),
        notes: Vec::new(),
    };
    egui::ScrollArea::vertical()
        .id_salt("pdn_impedance")
        .auto_shrink([false, false])
        .max_height(height)
        .show(ui, |ui| {
            seen_from(ui, panel, z, &mut new);
            if let Some(s) = z.swept() {
                let top = ui.next_widget_position();
                result(ui, z, s);
                // a new result comes into view, wherever the button was pressed
                let shown = f.at.with("shown");
                let number = z
                    .answer
                    .as_ref()
                    .map(|a| std::sync::Arc::as_ptr(a) as usize);
                if ui.data(|d| d.get_temp(shown)) != number {
                    ui.data_mut(|d| d.insert_temp(shown, number.unwrap_or_default()));
                    let bottom = ui.next_widget_position();
                    let all = egui::Rect::from_two_pos(top, bottom);
                    ui.scroll_to_rect(all, Some(egui::Align::TOP));
                }
            }
            target(ui, z, &mut new, &mut f);
            regulators(ui, z, &mut new, &mut f);
            planes(ui, v, z, &mut new, &mut f);
            capacitors(ui, z, &mut new, &mut f, out);
            proposal_panel::show(ui, z, &mut new, &mut f, run, out);
            range(ui, &mut new, &mut f);
            let err = palette(ui.ctx()).err;
            for n in &f.notes {
                ui.add(egui::Label::new(RichText::new(n).color(err)).wrap());
            }
            notes(ui, z);
        });
    tidy(&mut new, &z.input);
    if new != z.input {
        out.push(Cmd::Change(Change::Impedance(Box::new(new))));
    }
    ui.separator();
    let status = RunView {
        error: run.impedance_error,
        ..run
    };
    results::status(ui, status, out);
    footer(ui, z, run, out);
}

pub(super) fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.strong(text);
}

pub(super) fn wrapped(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

/// A list with a label. `Some`: another entry was chosen.
fn choice<T: PartialEq + Clone>(
    ui: &mut Ui,
    label: &str,
    shown: &str,
    now: Option<&T>,
    all: impl Iterator<Item = (T, String)>,
) -> Option<T> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.label(label);
        let list = egui::ComboBox::from_id_salt(("pdn_z_list", label))
            .selected_text(shown)
            .width(LIST_WIDTH)
            .show_ui(ui, |ui| {
                for (value, text) in all {
                    let on = now == Some(&value);
                    if ui.selectable_label(on, text).clicked() {
                        // a screen reader's click does not close the list by itself
                        ui.close();
                        chosen = (!on).then_some(value);
                    }
                }
            });
        field::name(ui, &list.response, label);
    });
    chosen
}

fn with_comment(c: &ComponentRef, comment: &str) -> String {
    match comment.is_empty() {
        true => c.designator.clone(),
        false => format!("{}  {comment}", c.designator),
    }
}

fn seen_from(ui: &mut Ui, panel: &mut Panel, z: &ImpedanceView, new: &mut ImpedanceInput) {
    let supplies = z.supplies.iter().cloned();
    if let Some(id) = choice(ui, "Supply", z.net(z.supply), Some(&z.supply), supplies) {
        panel.rail = Some(id);
    }
    let shown = new.ret.map_or("Choose…", |id| z.net(id)).to_string();
    let returns = z.returns.iter().cloned();
    if let Some(id) = choice(ui, "Return", &shown, new.ret.as_ref(), returns) {
        new.ret = Some(id);
    }
    let shown = new.load.as_ref().map(|c| c.designator.clone());
    let shown = shown.unwrap_or("Choose…".into());
    let parts = z
        .parts
        .iter()
        .map(|(c, comment)| (c.clone(), with_comment(c, comment)));
    if let Some(c) = choice(ui, "Load", &shown, new.load.as_ref(), parts) {
        new.load = Some(c);
        // the pins of another part
        new.load_pin = None;
    }
    let ports = z
        .read()
        .filter(|_| z.read_fits)
        .map_or(&[][..], |r| &r.load);
    if ports.len() > 1 {
        let now = match &new.load_pin {
            Some(pin) => ports.iter().find(|p| p.pins.contains(pin)),
            None => ports.first(),
        };
        let shown = now.map_or("Choose…".into(), port_name);
        let first = |p: &tr_pdn_ac_extract::BoardPort| p.pins.first().cloned();
        let all = ports.iter().filter_map(|p| Some((first(p)?, port_name(p))));
        let now = now.and_then(first);
        if let Some(pin) = choice(ui, "Seen from", &shown, now.as_ref(), all) {
            new.load_pin = Some(pin);
        }
    }
}

fn result(ui: &mut Ui, z: &ImpedanceView, s: &Swept) {
    let pal = palette(ui.ctx());
    heading(
        ui,
        &format!("|Z| of {} seen from {}", z.net(z.supply), s.seen_from),
    );
    if !z.swept_fits {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal.wrn, "Outdated");
            ui.label("The board or the values have changed since this result.");
        });
    }
    let proposed = z
        .proposal
        .as_ref()
        .filter(|p| z.swept_fits && z.proposal_fits && !p.design.added.is_empty());
    let proposed = proposed.map(|p| &p.design.after);
    z_chart::show(
        ui,
        &s.sweep,
        proposed,
        z.target_ohm,
        "Impedance over frequency",
    );
    if proposed.is_some() {
        wrapped(
            ui,
            "Solid: the rail as it is. Dashed: with the proposed capacitors.",
        );
    }
    let worst = s.sweep.worst();
    wrapped(
        ui,
        format!(
            "Highest {} at {}",
            si(worst.z.norm(), "Ohm"),
            si(worst.f_hz, "Hz")
        ),
    );
    match z.target_ohm {
        Some(t) => against(ui, &s.sweep, t),
        None => wrapped(
            ui,
            RichText::new("Not judged: the target needs ripple, current step and voltage.").weak(),
        ),
    }
    for c in &s.sweep.cautions {
        let text = impedance::sentence(&c.to_string());
        wrapped(ui, RichText::new(text).color(pal.wrn));
    }
    let marked: Vec<_> = s
        .sweep
        .points
        .iter()
        .filter_map(|p| Some((p, p.extremum?)))
        .collect();
    if !marked.is_empty() {
        egui::CollapsingHeader::new(format!("Resonances ({})", marked.len()))
            .id_salt("pdn_z_resonances")
            .show(ui, |ui| {
                for (p, e) in marked {
                    ui.label(format!(
                        "{} {} at {}",
                        z_chart::kind(e),
                        si(p.z.norm(), "Ohm"),
                        si(p.f_hz, "Hz")
                    ));
                }
            });
    }
    let text = "The way from the planes to the pins of the load and of the regulators is not in it. A ceramic \
                capacitor has less capacitance at its voltage: give the value there.";
    wrapped(ui, RichText::new(text).weak());
    let beta = RichText::new(tr_pdn_report::NOT_MEASURED).color(pal.wrn);
    wrapped(ui, beta);
}

/// Where the curve is above the target.
fn against(ui: &mut Ui, sweep: &Sweep, target: f64) {
    let pal = palette(ui.ctx());
    let bands = sweep.bands_above(target);
    if bands.is_empty() {
        let text = format!(
            "Below the target of {} in the whole range",
            si(target, "Ohm")
        );
        return wrapped(ui, RichText::new(text).color(pal.ok));
    }
    let parts: Vec<String> = bands
        .iter()
        .take(BANDS)
        .map(|(from, to)| match from == to {
            true => format!("at {}", si(*from, "Hz")),
            false => format!("from {} to {}", si(*from, "Hz"), si(*to, "Hz")),
        })
        .collect();
    let more = match bands.len() - parts.len() {
        0 => String::new(),
        n => format!(" and in {n} more places"),
    };
    let text = format!(
        "Above the target of {} {}{more}",
        si(target, "Ohm"),
        parts.join(", ")
    );
    wrapped(ui, RichText::new(text).color(pal.err));
}

fn target(ui: &mut Ui, z: &ImpedanceView, new: &mut ImpedanceInput, f: &mut Fields) {
    heading(ui, "Target");
    let t = &mut new.target;
    let rail = z
        .rail_uv
        .map(|uv| (Unit::Volt.text(uv.abs()), "from step 2"));
    let volts = Item("Voltage", "Target Voltage", Unit::Volt, (1, MOST));
    f.show(ui, "supply", volts, &mut t.supply_uv, rail);
    let ripple = Item("Ripple", "Allowed Ripple", Unit::Percent, (1, 1_000_000));
    f.show(ui, "ripple", ripple, &mut t.ripple_ppm, None);
    let step = Item("Current step", "Current Step", Unit::Ampere, (1, MOST));
    f.show(ui, "step", step, &mut t.step_ua, None);
    if let Some(t) = z.target_ohm {
        ui.label(format!("Target {}", si(t, "Ohm")))
            .on_hover_text("Voltage times allowed ripple, divided by the current step of the load");
    }
}

fn regulators(ui: &mut Ui, z: &ImpedanceView, new: &mut ImpedanceInput, f: &mut Fields) {
    heading(ui, "Regulators");
    let mut gone = None;
    for (i, r) in new.regulators.iter_mut().enumerate() {
        let name = r.component.designator.clone();
        ui.horizontal(|ui| {
            ui.label(&name);
            let b = ui.button("Remove");
            field::name(ui, &b, &format!("Remove {name}"));
            if b.clicked() {
                gone = Some(i);
            }
        });
        let key = |what: &'static str| (what, name.clone(), r.component.source_key.clone());
        let (rk, lk) = (key("r"), key("l"));
        let label = format!("{name} Output Resistance");
        let item = Item("Resistance", &label, Unit::Ohm, (1, MOST));
        f.show(ui, rk, item, &mut r.r_uohm, None);
        let label = format!("{name} Output Inductance");
        let item = Item("Inductance", &label, Unit::Henry, (0, MOST));
        f.show(ui, lk, item, &mut r.l_fh, None);
    }
    if let Some(i) = gone {
        new.regulators.remove(i);
    }
    if new.regulators.is_empty() {
        let text = "None: at low frequencies only the capacitors hold the rail.";
        wrapped(ui, RichText::new(text).weak());
    }
    let free: Vec<_> = z
        .parts
        .iter()
        .filter(|(c, _)| {
            new.load.as_ref() != Some(c) && !new.regulators.iter().any(|r| r.component == *c)
        })
        .collect();
    ui.add_enabled_ui(!free.is_empty(), |ui| {
        ui.menu_button("Add Regulator", |ui| {
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for (c, comment) in free {
                        if ui.button(with_comment(c, comment)).clicked() {
                            new.regulators.push(OutputModel {
                                component: c.clone(),
                                r_uohm: None,
                                l_fh: None,
                            });
                            ui.close();
                        }
                    }
                });
        });
    })
    .response
    .on_disabled_hover_text("No other part is on both nets");
}

fn planes(ui: &mut Ui, v: &View, z: &ImpedanceView, new: &mut ImpedanceInput, f: &mut Fields) {
    let Some(read) = z.read() else {
        return;
    };
    let p = &read.plane;
    heading(ui, "Planes");
    let layer = |l: u8| {
        let known = v.basis.layers.get(usize::from(l));
        known.map_or("?", |(name, _)| name.as_str()).to_string()
    };
    wrapped(
        ui,
        format!(
            "{} and {}, {:.1} x {:.1} mm, {} apart",
            layer(p.supply_layer),
            layer(p.return_layer),
            p.a_m * 1e3,
            p.b_m * 1e3,
            Unit::Micrometre.text((p.separation_m * 1e9).round() as i64),
        ),
    );
    let board = |v: Option<f64>| {
        v.map(|v| {
            let text = Unit::Plain.text((v * 1e6).round() as i64);
            (text, "board")
        })
    };
    let d = &mut new.dielectric;
    let eps = Item(
        "Permittivity",
        "Permittivity",
        Unit::Plain,
        (1_000_000, MOST),
    );
    f.show(ui, "eps", eps, &mut d.eps_r_ppm, board(p.eps_r));
    let loss = Item("Loss tangent", "Loss Tangent", Unit::Plain, (0, 1_000_000));
    let slot = &mut d.loss_tangent_ppm;
    f.show(ui, "loss", loss, slot, board(p.loss_tangent));
}

/// The stored values of a part, made when it has none.
fn values<'a>(new: &'a mut ImpedanceInput, part: &ComponentRef) -> Option<&'a mut CapacitorValues> {
    let all = &mut new.capacitors;
    let found = all.iter().position(|c| c.component == *part);
    let at = found.unwrap_or_else(|| {
        all.push(CapacitorValues {
            component: part.clone(),
            c_ff: None,
            esr_uohm: None,
            esl_fh: None,
            left_out: false,
        });
        all.len() - 1
    });
    all.get_mut(at)
}

fn capacitors(
    ui: &mut Ui,
    z: &ImpedanceView,
    new: &mut ImpedanceInput,
    f: &mut Fields,
    out: &mut Vec<Cmd>,
) {
    if z.read().is_none() {
        return;
    }
    heading(ui, "Capacitors");
    if z.groups.is_empty() {
        ui.weak("None was found between the two nets");
    }
    for g in &z.groups {
        group(ui, g, new, f, out);
    }
    if !z.maybe.is_empty() {
        ui.add_space(4.0);
        wrapped(
            ui,
            "Only the designator says capacitor. Give the capacitance to use it:",
        );
    }
    for (name, part, text) in &z.maybe {
        let stored = new.capacitors.iter().find(|c| c.component == *part);
        let before = stored.and_then(|c| c.c_ff);
        let mut slot = before;
        let label = format!("{name} Capacitance");
        let item = Item(name, &label, Unit::Farad, (1, MOST));
        f.show(ui, ("maybe", name), item, &mut slot, None);
        if !text.is_empty() {
            ui.weak(format!("Its text is \"{text}\""));
        }
        if slot != before {
            if let Some(c) = values(new, part) {
                c.c_ff = slot;
            }
        }
    }
}

/// Entries that a change left without a value go; the ones that came so from the file stay.
fn tidy(new: &mut ImpedanceInput, old: &ImpedanceInput) {
    new.capacitors.retain(|c| {
        let given = c.c_ff.is_some() || c.esr_uohm.is_some() || c.esl_fh.is_some();
        c.left_out || given || old.capacitors.contains(c)
    });
}

fn group(ui: &mut Ui, g: &Group, new: &mut ImpedanceInput, f: &mut Fields, out: &mut Vec<Cmd>) {
    let names: Vec<&str> = g.parts.iter().map(|(n, _)| n.as_str()).collect();
    let title = match names.len() {
        1 => names[0].to_string(),
        n => format!("{} ({n})", impedance::list(&names)),
    };
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if !g.fitted {
            ui.label(&title).on_hover_text(names.join(", "));
            ui.weak("not fitted, not calculated");
            return;
        }
        let mut on = !g.left_out;
        let r = ui.checkbox(&mut on, &title);
        if r.on_hover_text(names.join(", ")).changed() {
            for (_, part) in &g.parts {
                if let Some(c) = values(new, part) {
                    c.left_out = !on;
                }
            }
        }
        if let [(_, one)] = &g.parts[..] {
            let r = ui.small_button("Show");
            if r.on_hover_text("Select it on the board").clicked() {
                out.push(Cmd::Select(one.clone(), Vec::new()));
            }
        }
    });
    wrapped(ui, RichText::new(&g.evidence).weak());
    if !g.fitted || g.left_out {
        return;
    }
    let key = names[0];
    let board = |v: Option<f64>, unit| v.map(|v| (si(v, unit), "board"));
    let mut given = g.given;
    let rows = [
        ("Capacitance", Unit::Farad, 1, board(g.board.c_f, "F")),
        ("ESR", Unit::Ohm, 1, board(g.board.esr_ohm, "Ohm")),
        ("ESL", Unit::Henry, 0, board(g.board.esl_h, "H")),
    ];
    for (slot, (label, unit, low, other)) in given.iter_mut().zip(rows) {
        let name = format!("{key} {label}");
        let item = Item(label, &name, unit, (low, MOST));
        f.show(ui, ("part", key, label), item, slot, other);
    }
    if given != g.given {
        for (_, part) in &g.parts {
            if let Some(c) = values(new, part) {
                [c.c_ff, c.esr_uohm, c.esl_fh] = given;
            }
        }
    }
}

fn range(ui: &mut Ui, new: &mut ImpedanceInput, f: &mut Fields) {
    heading(ui, "Frequencies");
    let usual = |hz| Some((Unit::Hertz.text(hz), ""));
    let (mut low, mut high) = (new.f_min_hz, new.f_max_hz);
    let hz = (1, 1_000_000_000_000);
    let from = Item("From", "From Frequency", Unit::Hertz, hz);
    f.show(ui, "from", from, &mut low, usual(F_MIN_HZ));
    let to = Item("To", "To Frequency", Unit::Hertz, hz);
    f.show(ui, "to", to, &mut high, usual(F_MAX_HZ));
    // a range that ends before it starts is not taken, and the reason stays until the next change
    let refused = f.at.with("order");
    if (low, high) != (new.f_min_hz, new.f_max_hz) {
        let good = low.unwrap_or(F_MIN_HZ) < high.unwrap_or(F_MAX_HZ);
        ui.data_mut(|d| d.insert_temp(refused, !good));
        if good {
            (new.f_min_hz, new.f_max_hz) = (low, high);
        }
    }
    if ui.data(|d| d.get_temp(refused)).unwrap_or(false) {
        let text = "Not taken: the lowest frequency has to be below the highest";
        f.notes.push(text.into());
    }
}

fn notes(ui: &mut Ui, z: &ImpedanceView) {
    if z.notes.is_empty() {
        return;
    }
    ui.add_space(8.0);
    egui::CollapsingHeader::new(format!("Notes and Assumptions ({})", z.notes.len()))
        .id_salt("pdn_z_notes")
        .show(ui, |ui| {
            for n in &z.notes {
                wrapped(ui, n);
                ui.add_space(3.0);
            }
        });
}

fn footer(ui: &mut Ui, z: &ImpedanceView, run: RunView<'_>, out: &mut Vec<Cmd>) {
    let pal = palette(ui.ctx());
    let free = z.blockers.is_empty() && run.stage.is_none();
    let text = "Calculate Impedance";
    let button = match free && !z.swept_fits {
        true => egui::Button::new(RichText::new(text).color(pal.ac_tx)).fill(pal.ac),
        false => egui::Button::new(text),
    };
    let why = match z.blockers.is_empty() {
        true => "A run is under way".to_string(),
        false => z.blockers.join("\n"),
    };
    ui.horizontal_wrapped(|ui| {
        let r = ui.add_enabled(free, button);
        if r.on_hover_text("Read planes, vias and capacitors from the board and calculate")
            .on_disabled_hover_text(why)
            .clicked()
        {
            out.push(Cmd::Impedance(z.supply));
        }
        let report = ui.add_enabled(z.swept_fits, egui::Button::new("Write Report…"));
        if report
            .on_hover_text("One page with the impedance, for the output folder of the project")
            .on_disabled_hover_text("Calculate the impedance first")
            .clicked()
        {
            out.push(Cmd::ImpedanceReport);
        }
    });
    if let Some(first) = z.blockers.first() {
        let more = match z.blockers.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        let text = RichText::new(format!("{first}{more}")).color(pal.wrn);
        ui.add(egui::Label::new(text).truncate())
            .on_hover_text(z.blockers.join("\n"));
    }
    ui.add(egui::Label::new(RichText::new(LIMITS).weak()).truncate())
        .on_hover_text(LIMITS_FULL);
}
