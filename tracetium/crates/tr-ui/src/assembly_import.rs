//! The Import Connectors window of a multi-board assembly: per board the components that may be connectors, each with
//! the reason it is or is not ticked. Nothing gets into the assembly before Import is pressed.

use crate::assembly_doc::pins_text;
use tr_model::assembly_connector::Reason;
use tr_model::assembly_link::{BoardComponent, CandidateRule};
use tr_model::our_id::OurId;

/// One candidate of the Import Connectors window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    pub component: BoardComponent,
    pub ticked: bool,
    /// Already a connector of the assembly (shown greyed, never imported twice).
    pub known: bool,
    /// Why it is taken for a connector or not (a likely one is ticked at first).
    pub reason: Reason,
}

/// The candidates of one board entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportGroup {
    pub board: OurId,
    pub designator: String,
    /// Why these components are offered (`None` when the board was not read).
    pub rule: Option<CandidateRule>,
    /// Why the board was not read.
    pub error: Option<String>,
    pub rows: Vec<ImportRow>,
    /// The other components with pins: a cable may end on a motor or a battery. Shown on request only.
    pub others: Vec<ImportRow>,
}

impl ImportRow {
    /// Does the designator, the footprint or the comment have the typed text (lower case)?
    fn matches(&self, find: &str) -> bool {
        let c = &self.component;
        let has = |s: &str| s.to_lowercase().contains(find);
        has(&c.designator) || has(&c.footprint) || has(&c.comment)
    }
}

impl ImportGroup {
    fn all(&self) -> impl Iterator<Item = &ImportRow> {
        self.rows.iter().chain(&self.others)
    }

    fn title(&self) -> String {
        let why = match self.rule {
            Some(CandidateRule::System) => "components marked System = Connector",
            Some(CandidateRule::Prefix) if self.all().any(|r| r.known) => {
                "tick the connectors to add"
            }
            Some(CandidateRule::Prefix) => {
                "no component is marked as a connector; the likely ones are ticked"
            }
            None => "board not read",
        };
        format!("{} – {why}", self.designator)
    }

    /// Ticks or unticks every offered candidate that is not a connector of the assembly yet.
    pub fn tick_all(&mut self, on: bool) {
        for r in self.rows.iter_mut().filter(|r| !r.known) {
            r.ticked = on;
        }
    }
}

/// Assembly › Import Connectors… (spec §5.3, §7c.2): per board entry the components its board marks as connectors
/// (parameter System = Connector) or – when it marks none – the components with the designator of a connector. The
/// likely ones ([`Reason::likely`]) are ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDialog {
    /// The assembly the connectors are imported into (key of its tab).
    pub key: String,
    pub groups: Vec<ImportGroup>,
    /// Show all components: the other components are listed too, those that have the text `find`.
    pub show_all: bool,
    pub find: String,
}

impl ImportDialog {
    /// The ticked components per board entry (boards without a ticked one left out).
    pub fn picks(&self) -> Vec<(OurId, Vec<BoardComponent>)> {
        self.groups
            .iter()
            .filter_map(|g| {
                let v: Vec<BoardComponent> = g
                    .all()
                    .filter(|r| r.ticked && !r.known)
                    .map(|r| r.component.clone())
                    .collect();
                (!v.is_empty()).then_some((g.board, v))
            })
            .collect()
    }

    /// Ticks (or unticks) the candidate `designator` of the board entry shown as `board`; false when it is not
    /// offered or already a connector.
    pub fn tick(&mut self, board: &str, designator: &str, on: bool) -> bool {
        self.groups
            .iter_mut()
            .filter(|g| g.designator == board)
            .flat_map(|g| g.rows.iter_mut())
            .find(|r| r.component.designator == designator && !r.known)
            .map(|r| r.ticked = on)
            .is_some()
    }

    /// `3 of 5 ticked`: the candidates that are not connectors of the assembly yet (and the other components ticked).
    fn count_text(&self) -> String {
        let offered = self.groups.iter().flat_map(|g| &g.rows);
        let others = self.groups.iter().flat_map(|g| &g.others);
        let new = offered.chain(others.filter(|r| r.ticked));
        let new: Vec<_> = new.filter(|r| !r.known).collect();
        let ticked = new.iter().filter(|r| r.ticked).count();
        format!("{ticked} of {} ticked", new.len())
    }
}

/// `HDR-2x16 · CPU MODULE A`: how the board names the component (empty when it does not).
fn board_text(c: &BoardComponent) -> String {
    let names = [c.footprint.trim(), c.comment.trim()];
    let shown: Vec<&str> = names.into_iter().filter(|s| !s.is_empty()).collect();
    shown.join(" · ")
}

/// `find`: the text the other components are searched for; `None` = only the ticked ones of them are shown.
fn group_ui(ui: &mut egui::Ui, g: &mut ImportGroup, find: Option<&str>) {
    ui.horizontal(|ui| {
        ui.strong(g.title());
        if g.rows.iter().filter(|r| !r.known).count() > 1 {
            for (text, verb, on) in [("All", "Tick", true), ("None", "Untick", false)] {
                let r = ui.small_button(text);
                let name = format!("{verb} all of {}", g.designator);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
                if r.on_hover_text(&name).clicked() {
                    g.tick_all(on);
                }
            }
        }
    });
    if let Some(e) = &g.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
        return;
    }
    if g.rows.is_empty() {
        ui.weak(
            "No component has the designator of a connector (J, P, X, CN, CON): tick Show all components below.",
        );
    }
    egui::Grid::new(("assembly_import", g.board))
        .num_columns(3)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            let others = g.others.iter_mut();
            let others = others.filter(|r| r.ticked || find.is_some_and(|f| r.matches(f)));
            for r in g.rows.iter_mut().chain(others) {
                let mut text = format!(
                    "{}:{} – {}",
                    g.designator,
                    r.component.designator,
                    pins_text(r.component.pins.len())
                );
                if r.known {
                    text.push_str(" (already a connector)");
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, text));
                } else {
                    ui.checkbox(&mut r.ticked, text);
                }
                ui.label(board_text(&r.component));
                ui.horizontal(|ui| {
                    ui.weak(r.reason.text());
                    ui.add_space(10.0); // clear of the scroll bar
                });
                ui.end_row();
            }
        });
}

/// Draws the Import Connectors window; the ticked components when Import was pressed. `open` turns false on
/// Cancel / × / Esc.
pub fn import_dialog(
    ctx: &egui::Context,
    d: &mut ImportDialog,
    open: &mut bool,
) -> Option<Vec<(OurId, Vec<BoardComponent>)>> {
    let mut go = false;
    let mut cancel = false;
    let dlg = crate::dialog_window(ctx, "Import Connectors")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            if d.groups.is_empty() {
                ui.label("The assembly has no boards yet – add one with Add Board Project….");
            }
            let find = d.find.trim().to_lowercase();
            let find = d.show_all.then_some(find.as_str());
            egui::ScrollArea::vertical()
                .id_salt("assembly_import_list")
                .max_height(420.0)
                .show(ui, |ui| {
                    for g in &mut d.groups {
                        group_ui(ui, g, find);
                        ui.add_space(8.0);
                    }
                });
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.show_all, "Show all components")
                    .on_hover_text(
                    "A cable can also end on a motor, a battery or any other component with pins",
                );
                if d.show_all {
                    let edit = egui::TextEdit::singleline(&mut d.find)
                        .hint_text("Find a designator or name")
                        .desired_width(200.0);
                    ui.add(edit).widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::TextEdit,
                            true,
                            "Find a component",
                        )
                    });
                }
            });
            let any = !d.picks().is_empty();
            ui.horizontal(|ui| {
                go = ui
                    .add_enabled(any, egui::Button::new("Import"))
                    .on_disabled_hover_text("Tick a connector first")
                    .clicked();
                cancel = ui.button("Cancel").clicked();
                ui.weak(d.count_text());
            });
        });
    crate::esc_closes(ctx, &dlg, open);
    if cancel {
        *open = false;
    }
    if !go || !*open {
        return None;
    }
    Some(d.picks())
}
