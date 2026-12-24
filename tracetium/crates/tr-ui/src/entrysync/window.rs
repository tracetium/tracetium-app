//! The window of Synchronize Sheet Entries and Ports and the menu items that open it.

use super::{Command, EntrySync, Key, Row, SymbolSync};
use crate::messages::Target;
use std::collections::BTreeSet;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::Rect;

const MENU: &str = "Synchronize Sheet Entries and Ports…";
/// Height of the part above the last action; fixed, so that the window does not jump with the lists.
const BODY_HEIGHT: f32 = 500.0;
/// Room for a name in the lists before its I/O type.
const NAME_WIDTH: f32 = 170.0;
const NO_SYMBOL: &str =
    "The project has no sheet symbol: place one with Place › Sheet Symbol first";

/// The right-click item of a sheet symbol (or of one of its entries or texts).
pub(crate) fn symbol_menu_item(
    ui: &mut egui::Ui,
    doc: &str,
    sheet: &Sheet,
    selected: &[SchId],
) -> Option<crate::Action> {
    let [id] = selected else {
        return None;
    };
    let o = sheet.get(*id)?;
    let owner = o.owner.and_then(|w| sheet.get(w));
    let symbol = [Some(o), owner]
        .into_iter()
        .flatten()
        .find(|o| o.kind == SchKind::SheetSymbol)?
        .id;
    let clicked = ui
        .button(MENU)
        .on_hover_text(
            "Compares the entries of this sheet symbol with the ports of its child sheet",
        )
        .clicked();
    if !clicked {
        return None;
    }
    ui.close();
    Some(crate::Action::SyncEntries(doc.to_string(), symbol))
}

/// What the user did in the window.
enum Click {
    Symbol((String, SchId)),
    Run(Command),
    Break,
    /// (on the child sheet, objects)
    Show(bool, Vec<SchId>),
    Close,
}

/// The rows of one list with a tick box each; a double-click or the right-click menu shows the object.
fn list(
    ui: &mut egui::Ui,
    side: &str,
    rows: &[Row],
    chosen: &mut BTreeSet<Key>,
    empty: &str,
) -> Option<Vec<SchId>> {
    let mut show = None;
    if rows.is_empty() {
        ui.weak(empty);
        return None;
    }
    let mut all = rows.iter().all(|r| chosen.contains(&r.key));
    if ui.checkbox(&mut all, format!("All {side}")).changed() {
        chosen.clear();
        if all {
            chosen.extend(rows.iter().map(|r| r.key.clone()));
        }
    }
    egui::ScrollArea::vertical()
        .id_salt(("entrysync_list", side))
        .max_height(180.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for r in rows {
                ui.horizontal(|ui| {
                    let mut on = chosen.contains(&r.key);
                    let mut name = r.key.name.clone();
                    if r.ids.len() > 1 {
                        name += &format!(" ({}×)", r.ids.len());
                    }
                    let left = ui.cursor().left();
                    let b = ui
                        .checkbox(&mut on, name)
                        .on_hover_text("Double-click: show it on its sheet");
                    if b.changed() {
                        if on {
                            chosen.insert(r.key.clone());
                        } else {
                            chosen.remove(&r.key);
                        }
                    }
                    if b.double_clicked() {
                        show = Some(r.ids.clone());
                    }
                    b.context_menu(|ui| {
                        if ui.button("Show on Sheet").clicked() {
                            show = Some(r.ids.clone());
                            ui.close();
                        }
                    });
                    // the types line up under each other as long as the names are not too long
                    let used = ui.cursor().left() - left;
                    ui.add_space((NAME_WIDTH - used).max(0.0));
                    ui.label(r.key.io_name());
                    ui.label(&r.key.harness);
                });
                if let Some(note) = &r.note {
                    let colour = crate::theme::palette(ui.ctx()).wrn;
                    ui.colored_label(colour, format!("⚠ {note}"));
                }
            }
        });
    show
}

fn button(ui: &mut egui::Ui, label: &str, off: Option<&str>, tip: &str) -> bool {
    ui.add_enabled(off.is_none(), egui::Button::new(label))
        .on_hover_text(tip)
        .on_disabled_hover_text(off.unwrap_or_default())
        .clicked()
}

/// The two unmatched lists, the links and their buttons.
fn symbol_ui(ui: &mut egui::Ui, w: &mut EntrySync, s: &SymbolSync) -> Option<Click> {
    let mut click = None;
    let child = match &s.child {
        Ok(c) => crate::tab_name(c).to_string(),
        Err(why) => {
            ui.colored_label(crate::theme::palette(ui.ctx()).wrn, why);
            return None;
        }
    };
    let no_entry = w.entries.is_empty().then_some("Tick a sheet entry first");
    let no_port = w.ports.is_empty().then_some("Tick a port first");
    ui.columns(2, |c| {
        let ui = &mut c[0];
        ui.strong(format!("Unmatched Sheet Entries ({})", s.name));
        let empty = "Every sheet entry has its port";
        if let Some(ids) = list(ui, "sheet entries", &s.found.entries, &mut w.entries, empty) {
            click = Some(Click::Show(false, ids));
        }
        ui.horizontal(|ui| {
            let tip = "Puts a port for each ticked sheet entry on a free place of the child sheet";
            if button(ui, "Add Ports", no_entry, tip) {
                click = Some(Click::Run(Command::AddPorts));
            }
            let tip = "Deletes the ticked sheet entries from the sheet symbol";
            if button(ui, "Delete Sheet Entries", no_entry, tip) {
                click = Some(Click::Run(Command::DeleteEntries));
            }
        });
        let ui = &mut c[1];
        ui.strong(format!("Unmatched Ports ({child})"));
        let empty = "Every port has its sheet entry";
        if let Some(ids) = list(ui, "ports", &s.found.ports, &mut w.ports, empty) {
            click = Some(Click::Show(true, ids));
        }
        ui.horizontal(|ui| {
            let tip = "Puts a sheet entry for each ticked port on a free place of the sheet symbol";
            if button(ui, "Add Sheet Entries", no_port, tip) {
                click = Some(Click::Run(Command::AddEntries));
            }
            let tip = "Deletes the ticked ports from the child sheet";
            if button(ui, "Delete Ports", no_port, tip) {
                click = Some(Click::Run(Command::DeletePorts));
            }
        });
    });
    ui.add_space(6.0);
    let pair = (w.entries.len() != 1 || w.ports.len() != 1)
        .then_some("Tick one sheet entry and one port first");
    ui.horizontal(|ui| {
        let tip = "Links the ticked pair: the port takes the name and the types of the sheet entry";
        if button(ui, "Name Using Sheet Entry →", pair, tip) {
            click = Some(Click::Run(Command::NameUsingEntry));
        }
        let tip = "Links the ticked pair: the sheet entry takes the name and the types of the port";
        if button(ui, "← Name Using Port", pair, tip) {
            click = Some(Click::Run(Command::NameUsingPort));
        }
    });
    ui.separator();
    ui.strong(format!("Links ({})", s.found.links.len()));
    if s.found.links.is_empty() {
        ui.weak("No sheet entry and port belong together yet");
        return click;
    }
    egui::ScrollArea::vertical()
        .id_salt("entrysync_links")
        .max_height(140.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (e, p) in &s.found.links {
                let mut on = w.links.contains(&e.key.name);
                let mut text = format!("{} – {}", e.key.name, e.key.io_name());
                if e.key.io_type != p.key.io_type {
                    text += &format!(" / {}", p.key.io_name());
                }
                if !e.key.harness.is_empty() {
                    text += &format!(" – {}", e.key.harness);
                }
                let b = ui.checkbox(&mut on, text);
                if b.changed() {
                    if on {
                        w.links.insert(e.key.name.clone());
                    } else {
                        w.links.remove(&e.key.name);
                    }
                }
                b.context_menu(|ui| {
                    for (label, on_child, ids) in [
                        ("Show Sheet Entry", false, &e.ids),
                        ("Show Port", true, &p.ids),
                    ] {
                        if ui.button(label).clicked() {
                            click = Some(Click::Show(on_child, ids.clone()));
                            ui.close();
                        }
                    }
                });
            }
        });
    let off = w.links.is_empty().then_some("Tick a link first");
    let tip = "Puts the ticked pairs back into the lists above, to link them with something else. \
               The sheets do not change.";
    if button(ui, "Break Link", off, tip) {
        click = Some(Click::Break);
    }
    click
}

/// The list of sheet symbols on the left.
fn symbols_ui(ui: &mut egui::Ui, w: &mut EntrySync) -> Option<Click> {
    let mut click = None;
    ui.checkbox(&mut w.only_unmatched, "Only unmatched")
        .on_hover_text("Lists only the sheet symbols with something unmatched");
    egui::ScrollArea::vertical()
        .id_salt("entrysync_symbols")
        .max_height(420.0)
        .show(ui, |ui| {
            let mut none = true;
            for s in &w.symbols {
                if w.only_unmatched && s.synchronized() {
                    continue;
                }
                none = false;
                let state = match &s.child {
                    Err(_) => "no child sheet".to_string(),
                    Ok(_) if s.synchronized() => "synchronized".to_string(),
                    Ok(_) => format!("{} unmatched", s.found.entries.len() + s.found.ports.len()),
                };
                let at = (s.doc.clone(), s.symbol);
                let text = format!("{} · {}\n{state}", s.name, crate::tab_name(&s.doc));
                if ui
                    .selectable_label(w.current.as_ref() == Some(&at), text)
                    .clicked()
                {
                    click = Some(Click::Symbol(at));
                }
            }
            if none {
                ui.weak("All sheet symbols are synchronized");
            }
        });
    click
}

impl crate::TracetiumApp {
    /// Design › Synchronize Sheet Entries and Ports…
    pub(crate) fn entry_sync_menu_item(&mut self, ui: &mut egui::Ui) {
        let on = !self.schematic_docs().is_empty();
        if ui
            .add_enabled(on, egui::Button::new(MENU))
            .on_hover_text(
                "Compares the entries of every sheet symbol with the ports of its child sheet",
            )
            .on_disabled_hover_text("Open a project with a schematic document first")
            .clicked()
        {
            self.open_entry_sync(None);
            ui.close();
        }
    }

    /// The window, while it is open.
    pub(crate) fn entry_sync_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.entry_sync.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        self.entry_sync_refresh(&mut w);
        let current = w.symbols.iter().find(|s| {
            let at = w.current.as_ref();
            at.is_some_and(|(d, id)| *d == s.doc && *id == s.symbol)
        });
        let current = current.cloned();
        let mut open = true;
        let mut click = None;
        let dlg = crate::dialog_window(ui.ctx(), "Synchronize Ports To Sheet Entries")
            .open(&mut open)
            .collapsible(false)
            .default_width(860.0)
            .default_pos(egui::pos2(140.0, 110.0))
            .show(ui.ctx(), |ui| {
                if w.symbols.is_empty() {
                    ui.label(NO_SYMBOL);
                } else {
                    let size = egui::vec2(ui.available_width(), BODY_HEIGHT);
                    let row = egui::Layout::left_to_right(egui::Align::TOP);
                    ui.allocate_ui_with_layout(size, row, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(190.0);
                            click = symbols_ui(ui, &mut w);
                        });
                        ui.separator();
                        ui.vertical(|ui| match &current {
                            Some(s) => {
                                if let Some(c) = symbol_ui(ui, &mut w, s) {
                                    click = Some(c);
                                }
                            }
                            None => {
                                ui.weak("Choose a sheet symbol on the left");
                            }
                        });
                    });
                }
                ui.separator();
                let p = crate::theme::palette(ui.ctx());
                match &w.done {
                    Some(Ok(done)) => ui.colored_label(p.ok, done),
                    Some(Err(why)) => ui.colored_label(p.err, why),
                    None => ui.weak(
                        "Each button changes its sheet at once; Undo in that sheet takes it back.",
                    ),
                };
                if ui.button("Close").clicked() {
                    click = Some(Click::Close);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        match (click, current) {
            (Some(Click::Close), _) => open = false,
            (Some(Click::Symbol(at)), _) => w.choose(at),
            (Some(Click::Break), _) => {
                let links = std::mem::take(&mut w.links);
                w.broken.extend(links);
                w.stamp.clear();
            }
            (Some(Click::Run(command)), Some(s)) => {
                let done = self.entry_sync_run(&s, command, &w.entries, &w.ports);
                if let Ok(done) = &done {
                    // a pair taken apart by Break Link may be joined again
                    let used = w.entries.iter().chain(&w.ports).map(|k| &k.name);
                    for name in used {
                        w.broken.remove(name);
                    }
                    w.stamp.clear();
                    self.messages.push(format!("{}: {done}", command.label()));
                }
                w.done = Some(done);
            }
            (Some(Click::Show(on_child, objects)), Some(s)) => {
                let doc = if on_child { s.child.ok() } else { Some(s.doc) };
                if let Some(doc) = doc {
                    self.show_target(Target::Sheet {
                        doc,
                        objects,
                        bbox: Rect::EMPTY,
                    });
                }
            }
            _ => {}
        }
        if open {
            self.entry_sync = Some(w);
        }
    }
}
