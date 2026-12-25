//! The capacitor proposal in the Impedance part of the panel: free places, parts to choose from, the result with its
//! reasons.

use egui::{Id, RichText, TextEdit, Ui};
use tr_pdn_tree::impedance::{CandidatePart, ImpedanceInput};

use super::field;
use super::impedance;
use super::impedance_panel::{heading, wrapped, Fields, Item, MOST};
use super::impedance_view::ImpedanceView;
use super::panel::Cmd;
use super::proposal::Proposal;
use super::results::RunView;
use super::value::Unit;
use crate::theme::palette;

pub(super) fn show(
    ui: &mut Ui,
    z: &ImpedanceView,
    new: &mut ImpedanceInput,
    f: &mut Fields,
    run: RunView<'_>,
    out: &mut Vec<Cmd>,
) {
    if z.read().is_none() {
        return;
    }
    let pal = palette(ui.ctx());
    heading(ui, "Capacitor Proposal");
    let list = |all: &[String]| match all.is_empty() {
        true => "none".to_string(),
        false => {
            let names: Vec<&str> = all.iter().map(String::as_str).collect();
            impedance::list(&names)
        }
    };
    let places = format!("Free places: {}", list(&z.places));
    ui.add(egui::Label::new(places).wrap()).on_hover_text(
        "Capacitors that are not fitted, and the ones without a tick above. Untick a part that may change.",
    );
    wrapped(ui, format!("Parts of this rail: {}", list(&z.offered)));
    candidates(ui, new, f);
    let free = z.proposal_blockers.is_empty() && run.stage.is_none();
    let why = match z.proposal_blockers.is_empty() {
        true => "A run is under way".to_string(),
        false => z.proposal_blockers.join("\n"),
    };
    let r = ui.add_enabled(free, egui::Button::new("Propose Capacitors"));
    if r.on_hover_text("Search which parts at the free places bring the rail below its target")
        .on_disabled_hover_text(why)
        .clicked()
    {
        out.push(Cmd::Propose(z.supply));
    }
    if let Some(first) = z.proposal_blockers.first() {
        wrapped(ui, RichText::new(first).color(pal.wrn));
    }
    if let Some(p) = &z.proposal {
        result(ui, z, p);
    }
}

fn result(ui: &mut Ui, z: &ImpedanceView, p: &Proposal) {
    let pal = palette(ui.ctx());
    if !z.proposal_fits {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal.wrn, "Outdated");
            ui.label("The board or the values have changed since this proposal.");
        });
    }
    let color = if p.design.met { pal.ok } else { pal.err };
    wrapped(ui, RichText::new(p.verdict()).color(color));
    for (i, step) in p.design.added.iter().enumerate() {
        let what = format!("{}. {} at {}", i + 1, step.part_name, step.site_name);
        wrapped(ui, what);
        wrapped(ui, RichText::new(Proposal::reason(step)).weak());
    }
    for r in p.remarks() {
        wrapped(ui, r);
    }
    let text = "A proposal only: the board and the schematic stay as they are. Whether a part fits the pads of its \
                place and stands the voltage is not checked.";
    wrapped(ui, RichText::new(text).weak());
}

/// The user's own parts to choose from.
fn candidates(ui: &mut Ui, new: &mut ImpedanceInput, f: &mut Fields) {
    let mut gone = None;
    let mut renamed = None;
    let names: Vec<String> = new.candidates.iter().map(|c| c.name.clone()).collect();
    for (i, c) in new.candidates.iter_mut().enumerate() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let id = f.at.with(("candidate name", &c.name));
            if let Some(to) = name_field(ui, id, &c.name, &names, &mut f.notes) {
                renamed = Some((i, to));
            }
            let b = ui.button("Remove");
            field::name(ui, &b, &format!("Remove {}", c.name));
            if b.clicked() {
                gone = Some(i);
            }
        });
        let name = c.name.clone();
        for (label, unit, low, slot) in [
            ("Capacitance", Unit::Farad, 1, &mut c.c_ff),
            ("ESR", Unit::Ohm, 1, &mut c.esr_uohm),
            ("ESL", Unit::Henry, 0, &mut c.esl_fh),
        ] {
            let full = format!("{name} {label}");
            let item = Item(label, &full, unit, (low, MOST));
            f.show(ui, ("candidate", &name, label), item, slot, None);
        }
    }
    if let Some((i, to)) = renamed {
        new.candidates[i].name = to;
    }
    if let Some(i) = gone {
        new.candidates.remove(i);
    }
    let add = ui.button("Add Part");
    if add
        .on_hover_text("A part the proposal may use beside the ones of this rail")
        .clicked()
    {
        let free = (1..).map(|n| format!("Part {n}"));
        let name = free.into_iter().find(|n| !names.contains(n));
        new.candidates.extend(name.map(|name| CandidatePart {
            name,
            c_ff: None,
            esr_uohm: None,
            esl_fh: None,
        }));
    }
}

/// The name of a part. `Some`: another one was typed that no other part has.
fn name_field(
    ui: &mut Ui,
    id: Id,
    stored: &str,
    names: &[String],
    notes: &mut Vec<String>,
) -> Option<String> {
    let draft = id.with("draft");
    let mut text: String = ui
        .data(|d| d.get_temp(draft))
        .unwrap_or_else(|| stored.to_string());
    let edit = TextEdit::singleline(&mut text).id(id).desired_width(110.0);
    let r = ui.add(edit);
    field::name(ui, &r, &format!("{stored} Name"));
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(draft, text.clone()));
    }
    let new = text.trim().to_string();
    let taken = new != stored && names.contains(&new);
    if taken {
        notes.push(format!("There is a part \"{new}\" already"));
    }
    if r.has_focus() {
        return None;
    }
    let escaped = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
    ui.data_mut(|d| d.remove_temp::<String>(draft));
    (!escaped && !taken && !new.is_empty() && new != stored).then_some(new)
}
