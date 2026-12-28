//! Step 4 of the panel: the switch of the map, the tables of the result and what a run has to say.

use egui::{Align, Id, Layout, RichText, Sense, TextStyle, Ui};
use tr_pdn_tree::settings::Limit;
use tr_render::power_map::MapKind;

use super::field::{self, Spec, ANY};
use super::impedance_view::ImpedanceView;
use super::map::{self, MapChoice};
use super::panel::{Cmd, Panel};
use super::run::{Analysis, RunError, Stage, WayOut};
use super::session::{Done, Runs};
use super::tables::{self, density, Kind, Table};
use super::view::Step;
use crate::theme::palette;

/// What the runs of the shown board have left, for one frame of the panel.
#[derive(Default, Clone, Copy)]
pub struct RunView<'a> {
    /// A run of this board is under way.
    pub stage: Option<Stage>,
    pub error: Option<&'a RunError>,
    pub done: Option<&'a Done>,
    /// The Impedance part and the error of its last run, while it is shown.
    pub impedance: Option<&'a ImpedanceView>,
    pub impedance_error: Option<&'a RunError>,
}

impl<'a> RunView<'a> {
    pub fn of(runs: &'a Runs, board: &str) -> RunView<'a> {
        let outcome = runs.outcome(board);
        RunView {
            stage: runs.stage(board),
            error: outcome.and_then(|o| o.error.as_ref()),
            done: outcome.and_then(|o| o.done.as_ref()),
            ..RunView::default()
        }
    }
}

/// Why there is nothing to show, to write or to clear.
pub const NO_RESULT: &str = "Run the analysis first";

const ROW: f32 = 21.0;
const GAP: f32 = 14.0;

/// The table of the panel and how it is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableChoice {
    pub kind: Kind,
    /// Column, and whether the largest comes first.
    sort: Option<(usize, bool)>,
    row: Option<usize>,
}

/// Progress or the error of the last run, above the buttons.
pub fn status(ui: &mut Ui, run: RunView<'_>, out: &mut Vec<Cmd>) {
    let pal = palette(ui.ctx());
    if let Some(stage) = run.stage {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0));
            ui.label(format!("{}…", stage.name()));
            let r = ui.button("Cancel");
            if r.on_hover_text("The result before this run stays")
                .clicked()
            {
                out.push(Cmd::Cancel);
            }
        });
        return;
    }
    let Some(e) = run.error else {
        return;
    };
    ui.horizontal(|ui| {
        let way = e.way.as_ref().map(|w| match w {
            WayOut::ShowGap(_) => ("Show Gap", "Select these pins on the board"),
            WayOut::Coarse => ("Try Coarse Detail", "Calculate again with larger pieces"),
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let (Some((text, hover)), Some(w)) = (way, &e.way) {
                if ui.button(text).on_hover_text(hover).clicked() {
                    out.push(Cmd::WayOut(w.clone()));
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let text = RichText::new(&e.text).color(pal.err);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(&e.text);
            });
        });
    });
}

/// The step itself.
pub fn show(ui: &mut Ui, panel: &mut Panel, board: &str, run: RunView<'_>, out: &mut Vec<Cmd>) {
    let Some(done) = run.done else {
        ui.label("There is no result yet.");
        return;
    };
    let pal = palette(ui.ctx());
    let beta = RichText::new(tr_pdn_report::NOT_MEASURED).color(pal.wrn);
    ui.add(egui::Label::new(beta).wrap());
    map_switch(ui, &mut panel.map, board, done);
    if done.outdated {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal.wrn, "Outdated");
            ui.label("The board or the setup has changed since this result.");
        });
    }
    ui.separator();
    let a = &*done.analysis;
    ui.horizontal_wrapped(|ui| {
        for (kind, name) in tables::KINDS {
            let n = a.tables.get(kind).rows.len();
            let on = panel.table.kind == kind;
            let r = ui.selectable_label(on, format!("{name} ({n})"));
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, name)
            });
            if r.clicked() && !on {
                panel.table = TableChoice {
                    kind,
                    ..Default::default()
                };
            }
        }
    });
    let kind = panel.table.kind;
    let table = a.tables.get(kind);
    match kind {
        Kind::Assumptions => sentences(ui, table),
        Kind::Violations if table.rows.is_empty() => {
            if no_violation(ui, a) {
                panel.step = Step::Limits;
            }
        }
        _ if table.rows.is_empty() => {
            ui.weak("Nothing to show");
        }
        _ => rows(ui, &mut panel.table, table, out),
    }
}

fn map_switch(ui: &mut Ui, c: &mut MapChoice, board: &str, done: &Done) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Map:");
        ui.radio_value(&mut c.kind, None, "Off");
        for (kind, name) in map::KINDS {
            ui.radio_value(&mut c.kind, Some(kind), name);
        }
    });
    let Some(kind) = c.kind else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut c.all_layers, "All Layers")
            .on_hover_text("Off: the current layer of the board view");
        ui.checkbox(&mut c.arrows, "Current Arrows");
    });
    let mut notes = Vec::new();
    ui.horizontal_wrapped(|ui| {
        ui.label("Range");
        let ends = &mut c.ranges[map::index(kind)];
        for (i, (label, name)) in [("from", "Range from"), ("to", "Range to")]
            .into_iter()
            .enumerate()
        {
            let id = Id::new(("pdn_range", board, map::index(kind), i));
            let spec = Spec {
                label,
                name,
                unit: map::unit(kind),
                range: ANY,
                empty: "auto",
            };
            let (_, new) = field::show(ui, id, &spec, ends[i]);
            if let Some(v) = new {
                ends[i] = v;
            }
            notes.extend(field::note(ui, id));
        }
        if *ends != [None, None] && ui.button("Auto").clicked() {
            *ends = [None, None];
        }
        if map::range(kind, *ends).is_none() {
            notes.push(match ends {
                [Some(_), Some(_)] => {
                    "The range is automatic: its low end is not below the high one".into()
                }
                _ => "The range is automatic until both ends are given".into(),
            });
        }
    });
    let pal = palette(ui.ctx());
    for n in notes {
        ui.colored_label(pal.wrn, n);
    }
    match done.drawn.as_ref().map(|d| &d.scene) {
        Some(Err(e)) => {
            ui.colored_label(pal.err, format!("No map: {e}"));
        }
        Some(Ok(s)) if s.kind == kind => {
            if let (MapKind::CurrentDensity, Some(peak)) = (kind, s.peak) {
                ui.weak(format!(
                    "Largest {}. Peak at a corner depends on Detail.",
                    density(peak)
                ));
            }
            if !s.without_reference.is_empty() {
                let nets: Vec<&str> = s.without_reference.iter().map(|n| n.0.as_str()).collect();
                ui.weak(format!("No drop for {}: nothing feeds it", nets.join(", ")));
            }
        }
        _ => {}
    }
}

/// An empty table of violations. True: the user wants to set limits.
fn no_violation(ui: &mut Ui, a: &Analysis) -> bool {
    let limits = a.inputs.limits().entries();
    if limits.iter().all(|(_, l)| *l == Limit::Off) {
        ui.label("No limits set");
        return ui.button("Set Limits").clicked();
    }
    let guessed = limits.iter().any(|(_, l)| l.is_estimate());
    ui.label("No place is over a limit.");
    if guessed {
        ui.weak("Some limits are estimates, see Assumptions.");
    }
    if limits.iter().any(|(_, l)| *l == Limit::Off) {
        ui.weak("Not every limit is set.");
    }
    false
}

fn copy_menu(r: &egui::Response, table: &Table, row: usize, order: &[usize]) {
    r.context_menu(|ui| copy_entries(ui, table, row, order));
}

fn copy_entries(ui: &mut Ui, table: &Table, row: usize, order: &[usize]) {
    if ui.button("Copy Row").clicked() {
        ui.ctx().copy_text(table.row_text(row));
        ui.close();
    }
    if ui.button("Copy Table").clicked() {
        ui.ctx().copy_text(table.text(order));
        ui.close();
    }
}

/// Assumptions: whole sentences, wrapped.
fn sentences(ui: &mut Ui, table: &Table) {
    if table.rows.is_empty() {
        ui.weak("Nothing was assumed");
    }
    let order = table.sorted(None);
    egui::ScrollArea::vertical()
        .id_salt("pdn_assumptions")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, row) in table.rows.iter().enumerate() {
                let r = ui
                    .vertical(|ui| {
                        for (k, c) in row.cells.iter().enumerate() {
                            let text = RichText::new(&c.text);
                            let text = if k == 0 { text.strong() } else { text };
                            ui.add(egui::Label::new(text).wrap());
                        }
                    })
                    .response;
                copy_menu(&r.interact(Sense::click()), table, i, &order);
                ui.add_space(4.0);
            }
        });
}

/// Widths of the columns, for the longest texts by their number of characters.
fn widths(ui: &Ui, table: &Table) -> Vec<f32> {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let measure = |t: &str| {
        let g = ui
            .painter()
            .layout_no_wrap(t.to_string(), font.clone(), color);
        g.size().x
    };
    let column = |(c, head): (usize, &&str)| {
        let texts = table.rows.iter().filter_map(|r| r.cells.get(c));
        let longest = texts
            .map(|c| c.text.as_str())
            .max_by_key(|t| t.chars().count());
        // room for the mark of the sorted column
        let head = measure(head) + 16.0;
        head.max(longest.map_or(0.0, |t| measure(t) * 1.08)) + GAP
    };
    table.heads.iter().enumerate().map(column).collect()
}

fn rows(ui: &mut Ui, choice: &mut TableChoice, table: &Table, out: &mut Vec<Cmd>) {
    let pal = palette(ui.ctx());
    let widths = widths(ui, table);
    let whole: f32 = widths.iter().sum();
    egui::ScrollArea::horizontal()
        .id_salt("pdn_table_across")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.set_min_width(whole);
            heads(ui, choice, table, &widths);
            let order = table.sorted(choice.sort);
            egui::ScrollArea::vertical()
                .id_salt(("pdn_table", choice.kind as u8))
                .auto_shrink(false)
                .show_rows(ui, ROW, order.len(), |ui, range| {
                    for &i in &order[range] {
                        let row = &table.rows[i];
                        let size = egui::vec2(whole.max(ui.available_width()), ROW);
                        // the row reaches as far as it is seen, so that its middle can be clicked
                        let (id, rect) = ui.allocate_space(size);
                        let seen = rect.intersect(ui.clip_rect());
                        let r = ui.interact(seen, id, Sense::click());
                        let on = choice.row == Some(i);
                        if on {
                            ui.painter().rect_filled(rect, 0.0, pal.bg3);
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, 0.0, pal.bg2);
                        }
                        let font = TextStyle::Body.resolve(ui.style());
                        let color = if row.over { pal.err } else { pal.tx };
                        let mut x = rect.left() + 4.0;
                        for (c, w) in row.cells.iter().zip(&widths) {
                            ui.painter().text(
                                egui::pos2(x, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &c.text,
                                font.clone(),
                                color,
                            );
                            x += w;
                        }
                        let name = table.row_text(i).replace('\t', " | ");
                        r.widget_info(|| {
                            let kind = egui::WidgetType::SelectableLabel;
                            egui::WidgetInfo::selected(kind, true, on, &name)
                        });
                        if r.clicked() || r.secondary_clicked() {
                            choice.row = Some(i);
                        }
                        let jump = || row.place.clone().map(Cmd::Jump);
                        if r.double_clicked() {
                            out.extend(jump());
                        }
                        r.context_menu(|ui| {
                            let b = egui::Button::new("Jump to Place");
                            if ui.add_enabled(row.place.is_some(), b).clicked() {
                                out.extend(jump());
                                ui.close();
                            }
                            copy_entries(ui, table, i, &order);
                        });
                        if row.place.is_some() {
                            r.on_hover_text("Double-click: show the place on the board");
                        }
                    }
                });
        });
}

fn heads(ui: &mut Ui, choice: &mut TableChoice, table: &Table, widths: &[f32]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (c, (head, w)) in table.heads.iter().zip(widths).enumerate() {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(*w, ROW), Sense::click());
            let sorted = choice.sort.filter(|s| s.0 == c);
            let mark = match sorted {
                Some((_, true)) => " ⏷",
                Some((_, false)) => " ⏶",
                None => "",
            };
            let font = TextStyle::Body.resolve(ui.style());
            let color = ui.visuals().strong_text_color();
            ui.painter().text(
                rect.left_center() + egui::vec2(4.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("{head}{mark}"),
                font,
                color,
            );
            let name = format!("Sort by {head}");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            if r.on_hover_text("Click: sort by this column").clicked() {
                // the largest first, then the other way
                choice.sort = Some((c, sorted.is_none_or(|s| !s.1)));
            }
        }
    });
}

/// How many assumptions a result rests on.
pub fn assumptions_text(a: &Analysis) -> String {
    match a.tables.get(Kind::Assumptions).rows.len() {
        1 => "1 assumption".into(),
        n => format!("{n} assumptions"),
    }
}
