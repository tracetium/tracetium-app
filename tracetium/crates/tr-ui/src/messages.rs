//! Messages panel (Workspace v2 design, BRAND.md §5): tabs Messages · Compile log · Find results, severity filter chips
//! All / Errors / Warnings / Info with counts, a "Filter messages" text field and the columns
//! Code · Description · Document · Location (mm) · Source.
//!
//! The app keeps its messages as plain lines (`App::messages`, the order the commands wrote them); this module reads
//! the columns out of those lines by the conventions the commands use:
//! - a summary line starts a block and names the source + document: `Design Rule Check <doc>: …` (DRC),
//!   `Validate <project>: …` (ERC), `Netlist <project>: …`, `Repour All <doc>: …`, …;
//! - a finding line starts with a tag: `[Error] …`, `[Warning] …`, `[Info] …` or a rule name such as `[Clearance] …`
//!   (a rule-named finding of a check is an error, like the reference's DRC);
//! - a location is written `at (x, y) mm`; a document is any word ending in a design-file extension, else the
//!   document of the block.
//!
//! No check runs by itself (D-049) – the panel only shows what commands wrote.
//!
//! Jump (Q-041 phase 4, spec §4.6): a command that knows where its finding is hands the line over as a [`Message`]
//! with a [`Target`]; the targets live beside the lines in [`Targets`] (`App::message_targets`). Double-click, Enter
//! (selected row, pointer over the panel) or right-click › Cross Probe on such a row – and F3 / Shift+F3 for the next / previous one – open the document,
//! select the objects, zoom so the finding fills a third of the view and dim everything else ([`Focus`]) until a
//! click on empty space or Shift+C.

use egui::{Color32, RichText};
use tr_model::units::{Point, Rect};

/// Where a Messages row takes the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A place on a board: `at` = the marker point, `bbox` = what the view should show (board coordinates),
    /// `layer` = made the current layer when it is visible, `objects` = selected (those that still exist).
    Board {
        doc: String,
        at: Point,
        bbox: Rect,
        layer: Option<tr_model::Layer>,
        objects: Vec<tr_model::ObjectId>,
    },
    /// Objects of a sheet: `objects` = the top-level objects to select, `bbox` = what the view should show.
    Sheet {
        doc: String,
        objects: Vec<tr_model::sch::SchId>,
        bbox: Rect,
    },
    /// A row of an open multi-board assembly (Q-215 ph4): `key` = the key of its tab, `row` = the board entry,
    /// connector, connection, pin pair or system net a check finding points at.
    Assembly {
        key: String,
        row: tr_model::assembly_check::Target,
    },
    /// A place in the open fabrication files `key` (Q-357).
    Fabrication { key: String, at: Point, bbox: Rect },
}

impl Target {
    pub fn doc(&self) -> &str {
        match self {
            Target::Board { doc, .. } | Target::Sheet { doc, .. } => doc,
            Target::Assembly { key, .. } | Target::Fabrication { key, .. } => key,
        }
    }
}

/// One Messages line with the place it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub text: String,
    pub target: Option<Target>,
}

impl Message {
    /// A line without a place (every producer that only writes text).
    pub fn plain(text: impl Into<String>) -> Message {
        Message {
            text: text.into(),
            target: None,
        }
    }
    pub fn at(text: impl Into<String>, target: Target) -> Message {
        Message {
            text: text.into(),
            target: Some(target),
        }
    }
}

/// The targets of the Messages lines, by line index. `App::messages` stays the plain list of lines every command
/// writes; a target is valid only while its line still holds the text it was stored with, so a command that clears or
/// rewrites the lines can never leave a row that jumps somewhere unrelated.
#[derive(Clone, Debug, Default)]
pub struct Targets(std::collections::BTreeMap<usize, (String, Target)>);

impl Targets {
    /// Split `msgs` into the lines (returned) and their targets (kept here, replacing the old ones).
    pub fn replace(&mut self, msgs: Vec<Message>) -> Vec<String> {
        self.0.clear();
        let mut lines = Vec::with_capacity(msgs.len());
        for (i, m) in msgs.into_iter().enumerate() {
            if let Some(t) = m.target {
                self.0.insert(i, (m.text.clone(), t));
            }
            lines.push(m.text);
        }
        lines
    }
    /// Target of line `i` of `lines`, if that line is still the one the target was stored for.
    pub fn get(&self, lines: &[String], i: usize) -> Option<&Target> {
        let (text, t) = self.0.get(&i)?;
        (lines.get(i) == Some(text)).then_some(t)
    }
    /// Lines of `lines` that have a valid target, ascending.
    pub fn lines_with_target(&self, lines: &[String]) -> Vec<usize> {
        self.0
            .keys()
            .copied()
            .filter(|i| self.get(lines, *i).is_some())
            .collect()
    }
    /// Keep `target` for line `i` whose text is `text` (a line appended to the existing ones).
    pub fn insert(&mut self, i: usize, text: String, target: Target) {
        self.0.insert(i, (text, target));
    }
    /// The files of the fabrication tab `key` are read again: a place of the former ones is no place of the new ones.
    pub(crate) fn forget_fabrication(&mut self, key: &str) {
        self.0
            .retain(|_, (_, t)| !matches!(t, Target::Fabrication { key: k, .. } if k == key));
    }
    /// The lines `gone` were removed: the targets behind them move up with their lines.
    fn remove_lines(&mut self, gone: &std::ops::Range<usize>) {
        self.0 = std::mem::take(&mut self.0)
            .into_iter()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(i, t)| (if i >= gone.end { i - gone.len() } else { i }, t))
            .collect();
    }
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Target> {
        self.0.values_mut().map(|(_, t)| t)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What the user did in the panel this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAction {
    /// A row was clicked (line index in `App::messages`).
    Select(usize),
    /// Double-click / Enter / Cross Probe on a row that has a target.
    Jump(usize),
}

/// The finding the last jump went to: everything outside `bbox` of document `doc` is dimmed and `at` gets a marker.
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub doc: String,
    pub bbox: Rect,
    pub at: Point,
    /// Messages line the jump came from.
    pub line: usize,
}

fn focus_id() -> egui::Id {
    egui::Id::new("tr_messages_focus")
}

/// The current jump focus (tests and ui-scripts read it).
pub fn focus(ctx: &egui::Context) -> Option<Focus> {
    ctx.data(|d| d.get_temp::<Focus>(focus_id()))
}

pub fn set_focus(ctx: &egui::Context, f: Option<Focus>) {
    ctx.data_mut(|d| match f {
        Some(f) => {
            d.insert_temp(focus_id(), f);
        }
        None => {
            d.remove::<Focus>(focus_id());
        }
    });
}

/// The world rectangle a jump shows: the finding's box – or, when that box is empty or covers more than half of the
/// document in one direction (a whole-board object such as the outline or a large pour), a small box around the marker
/// point – grown three times about its centre so the finding fills a third of the view. `min_side` keeps a single
/// point from zooming in without end.
pub fn jump_rect(bbox: Rect, at: Point, document: Rect, min_side: i64) -> (Rect, Rect) {
    let whole = !bbox.is_empty()
        && !document.is_empty()
        && (bbox.width() > document.width() / 2 || bbox.height() > document.height() / 2);
    let mut b = if bbox.is_empty() || whole {
        Rect::new(at, at)
    } else {
        bbox
    };
    let (w, h) = (b.width().max(min_side), b.height().max(min_side));
    let c = b.center();
    b = Rect::new(
        Point::new(c.x - w / 2, c.y - h / 2),
        Point::new(c.x + w / 2, c.y + h / 2),
    );
    let zoom = Rect::new(
        Point::new(c.x - w * 3 / 2, c.y - h * 3 / 2),
        Point::new(c.x + w * 3 / 2, c.y + h * 3 / 2),
    );
    (b, zoom)
}

/// Draw the jump focus of `doc` over its canvas (after the document and its selection are painted): a veil over
/// everything outside the finding's box, a frame around the box and a cross at the marker point. A primary click on
/// the canvas that leaves nothing selected (`selection_empty` after the click was handled) or Shift+C ends it.
pub fn focus_overlay(
    ui: &egui::Ui,
    painter: &egui::Painter,
    view: &tr_render::View,
    resp: &egui::Response,
    doc: &str,
    selection_empty: bool,
) {
    let Some(f) = focus(ui.ctx()) else {
        return;
    };
    if f.doc != doc {
        return;
    }
    let shift_c = !ui.ctx().text_edit_focused()
        && ui.input(|i| {
            i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.command
                && !i.modifiers.alt
                && i.key_pressed(egui::Key::C)
        });
    if shift_c || (resp.clicked() && selection_empty) {
        set_focus(ui.ctx(), None);
        return;
    }
    let pal = crate::theme::palette(ui.ctx());
    let screen = view.screen;
    let hole = egui::Rect::from_two_pos(view.to_screen(f.bbox.min), view.to_screen(f.bbox.max))
        .expand(8.0)
        .intersect(screen);
    let veil = Color32::from_black_alpha(120);
    if hole.is_positive() {
        for r in [
            egui::Rect::from_min_max(screen.min, egui::pos2(screen.right(), hole.top())),
            egui::Rect::from_min_max(egui::pos2(screen.left(), hole.bottom()), screen.max),
            egui::Rect::from_min_max(
                egui::pos2(screen.left(), hole.top()),
                egui::pos2(hole.left(), hole.bottom()),
            ),
            egui::Rect::from_min_max(
                egui::pos2(hole.right(), hole.top()),
                egui::pos2(screen.right(), hole.bottom()),
            ),
        ] {
            if r.is_positive() {
                painter.rect_filled(r, 0.0, veil);
            }
        }
        painter.rect_stroke(
            hole,
            2.0,
            egui::Stroke::new(1.5, pal.ac),
            egui::StrokeKind::Outside,
        );
    } else {
        // the finding is outside the view (the user panned away): only the veil
        painter.rect_filled(screen, 0.0, veil);
    }
    let c = view.to_screen(f.at);
    if screen.contains(c) {
        let s = egui::Stroke::new(1.5, pal.err);
        painter.line_segment([c + egui::vec2(-6.0, -6.0), c + egui::vec2(6.0, 6.0)], s);
        painter.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(6.0, -6.0)], s);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn glyph(self) -> &'static str {
        match self {
            Severity::Error => "err",
            Severity::Warning => "wrn",
            Severity::Info => "inf",
        }
    }
}

/// One row of the Messages table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// index of the line in `App::messages`
    pub line: usize,
    pub severity: Severity,
    pub code: String,
    pub description: String,
    pub document: String,
    /// (x, y) in mm, as the command wrote it
    pub location: Option<(f64, f64)>,
    pub source: String,
}

const DOC_EXT: [&str; 11] = [
    ".SchDoc", ".PcbDoc", ".PrjPcb", ".PrjMbd", ".SchLib", ".PcbLib", ".IntLib", ".OutJob",
    ".BomDoc", ".PrjHar", ".TrMbd",
];

/// Summary-line prefixes → source column (longest first where one prefix starts another).
const SOURCES: [(&str, &str); 20] = [
    ("Design Rule Check ", "DRC"),
    ("Check Assembly ", "Assembly"),
    ("DFM Check ", "DFM"),
    ("Power Analysis ", "Power"),
    ("Validate ", "ERC"),
    ("Netlist ", "Netlist"),
    ("Repour Selected ", "Pour"),
    ("Repour All ", "Pour"),
    ("Repour ", "Pour"),
    ("Saved ", "Save"),
    ("Gerber ", "Output"),
    ("Generate ", "Output"),
    ("Smart PDF ", "Output"),
    ("Bill of Materials ", "Output"),
    ("Pick and Place ", "Output"),
    ("Jump ", "Find"),
    ("Cross Probe", "Find"),
    ("Find Text ", "Find"),
    ("Replace Text ", "Find"),
    ("Net ", "Find"),
];

fn document_in(s: &str) -> Option<String> {
    for w in s.split(|c: char| c.is_whitespace() || "()[],;:'\"→".contains(c)) {
        if DOC_EXT
            .iter()
            .any(|e| w.len() > e.len() && w.to_ascii_lowercase().ends_with(&e.to_ascii_lowercase()))
        {
            return Some(w.rsplit(['\\', '/']).next().unwrap_or(w).to_string());
        }
    }
    None
}

/// `at (x, y) mm` → (x, y).
fn location_in(s: &str) -> Option<(f64, f64)> {
    let i = s.rfind("at (")?;
    let rest = &s[i + 4..];
    let j = rest.find(')')?;
    if !rest[j + 1..].trim_start().starts_with("mm") {
        return None;
    }
    let mut it = rest[..j].split(',').map(|v| v.trim().parse::<f64>());
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Some((x, y)),
        _ => None,
    }
}

fn source_of(line: &str) -> Option<&'static str> {
    SOURCES
        .iter()
        .find(|(p, _)| line.starts_with(p))
        .map(|(_, s)| *s)
}

/// The rows of `lines` (one per line, same order).
pub fn rows(lines: &[String]) -> Vec<Row> {
    let mut out = Vec::with_capacity(lines.len());
    let mut block_src = String::from("Tracetium");
    let mut block_doc = String::new();
    let mut n_in_block = 0usize;
    for (i, l) in lines.iter().enumerate() {
        let line = l.trim();
        let tagged = line
            .strip_prefix('[')
            .and_then(|r| r.split_once(']'))
            .map(|(t, rest)| (t.trim().to_string(), rest.trim().to_string()));
        let row = match tagged {
            Some((tag, rest)) => {
                n_in_block += 1;
                let severity = match tag.as_str() {
                    "Error" => Severity::Error,
                    "Warning" => Severity::Warning,
                    "Info" => Severity::Info,
                    _ => Severity::Error,
                };
                let code = match tag.as_str() {
                    "Error" | "Warning" | "Info" => {
                        let pre: String = if block_src == "Assembly" {
                            "ASM".into()
                        } else {
                            block_src.chars().take(3).collect::<String>().to_uppercase()
                        };
                        format!("{pre}-{n_in_block:03}")
                    }
                    t => t.to_string(),
                };
                // a found text can be a file name itself: the row of a match names its document behind the text
                let named = match block_src.as_str() {
                    "Find" => rest.rsplit('"').next().unwrap_or(&rest),
                    _ => &rest,
                };
                Row {
                    line: i,
                    severity,
                    code,
                    document: document_in(named).unwrap_or_else(|| block_doc.clone()),
                    location: location_in(&rest),
                    description: rest,
                    source: block_src.clone(),
                }
            }
            None => {
                let src = source_of(line).unwrap_or("Tracetium");
                let doc = document_in(line).unwrap_or_else(|| {
                    // `Validate <project>: …` names the project without an extension
                    line.split_once(':')
                        .and_then(|(head, _)| {
                            SOURCES
                                .iter()
                                .find(|(p, _)| head.starts_with(p))
                                .map(|(p, _)| head[p.len()..].trim().to_string())
                        })
                        .unwrap_or_default()
                });
                block_src = src.to_string();
                block_doc = doc.clone();
                n_in_block = 0;
                Row {
                    line: i,
                    severity: Severity::Info,
                    code: String::new(),
                    description: line.to_string(),
                    document: doc,
                    location: location_in(line),
                    source: src.to_string(),
                }
            }
        };
        out.push(row);
    }
    out
}

/// Which tab of the panel is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelTab {
    #[default]
    Messages,
    CompileLog,
    FindResults,
}

/// Severity filter chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Only(Severity),
}

/// Per-window panel state (kept in egui memory, not saved).
#[derive(Clone, Debug, Default)]
pub struct PanelState {
    pub tab: PanelTab,
    pub filter: Filter,
    pub query: String,
    pub selected: Option<usize>,
    /// the filter button was clicked: show the text field and give it the focus once
    pub editing: bool,
    /// scroll the selected row into view once (F3 / Shift+F3 moved the selection)
    pub reveal: bool,
    /// rows the list showed in the last frame and the text of its first row: more rows now = new messages, the
    /// list scrolls to them (QUEUE Q-124); another first row = the rows were replaced, all of them are new
    pub seen_rows: usize,
    pub seen_first: Option<String>,
}

fn state_id() -> egui::Id {
    egui::Id::new("tr_messages_panel")
}

/// Current panel state of `ctx` (tests read it).
pub fn state(ctx: &egui::Context) -> PanelState {
    ctx.data(|d| d.get_temp::<PanelState>(state_id()))
        .unwrap_or_default()
}

/// Replace the panel state (a toast's Show action resets the tab and the filter).
pub fn set_state(ctx: &egui::Context, st: PanelState) {
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
}

/// Rows the Messages tab shows for this state (filter chip + text filter over every column).
pub fn visible<'a>(rows: &'a [Row], st: &PanelState) -> Vec<&'a Row> {
    let q = st.query.trim().to_lowercase();
    rows.iter()
        .filter(|r| match st.filter {
            Filter::All => true,
            Filter::Only(s) => r.severity == s,
        })
        .filter(|r| st.tab != PanelTab::FindResults || r.source == "Find")
        .filter(|r| {
            q.is_empty()
                || [&r.code, &r.description, &r.document, &r.source]
                    .iter()
                    .any(|c| c.to_lowercase().contains(&q))
        })
        .collect()
}

const COLS: [f32; 5] = [76.0, 0.0, 150.0, 112.0, 48.0];

/// The whole panel. Returns what the user did with a row: a click selects it; a double-click, Enter (pointer over the
/// panel, for the selected row) or right-click › Cross Probe asks for the jump to its target (`targets`).
pub fn panel(ui: &mut egui::Ui, lines: &[String], targets: &Targets) -> Option<PanelAction> {
    let pal = crate::theme::palette(ui.ctx());
    let mut st = state(ui.ctx());
    let rows = rows(lines);
    let count = |f: Filter| match f {
        Filter::All => rows.len(),
        Filter::Only(s) => rows.iter().filter(|r| r.severity == s).count(),
    };
    let mut clicked = None;
    // tab row: Messages <n> · Compile log · Find results | chips | filter field – wraps when the panel is a narrow
    // side column (default layout since 2026-11-07: Messages docks on the right, never at the bottom)
    ui.horizontal_wrapped(|ui| {
        for (t, name) in [
            (PanelTab::Messages, "Messages"),
            (PanelTab::CompileLog, "Compile log"),
            (PanelTab::FindResults, "Find results"),
        ] {
            let label = if t == PanelTab::Messages {
                format!("{name} {}", rows.len())
            } else {
                name.to_string()
            };
            let on = st.tab == t;
            let text = RichText::new(label.clone()).color(if on { pal.tx } else { pal.tx3 });
            let r = ui.selectable_label(on, if on { text.strong() } else { text });
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &label)
            });
            if r.clicked() {
                st.tab = t;
            }
        }
        ui.separator();
        for (f, name, col) in [
            (Filter::All, "All", pal.tx2),
            (Filter::Only(Severity::Error), "Errors", pal.err),
            (Filter::Only(Severity::Warning), "Warnings", pal.wrn),
            (Filter::Only(Severity::Info), "Info", pal.inf),
        ] {
            let on = st.filter == f;
            let n = count(f);
            // chip: severity glyph in its status colour + label + count (design: rounded, border ln / ln2 when on)
            let mut job = egui::text::LayoutJob::default();
            let body = egui::TextStyle::Body.resolve(ui.style());
            let mono = egui::TextStyle::Monospace.resolve(ui.style());
            job.append(
                &format!("      {name} "),
                0.0,
                egui::TextFormat::simple(body, if on { pal.tx } else { pal.tx2 }),
            );
            job.append(&n.to_string(), 0.0, egui::TextFormat::simple(mono, col));
            let r = ui.add(
                egui::Button::new(job)
                    .selected(on)
                    .corner_radius(10.0)
                    .stroke(egui::Stroke::new(1.0, if on { pal.ln2 } else { pal.ln })),
            );
            let glyph = match f {
                Filter::All => "filter",
                Filter::Only(s) => s.glyph(),
            };
            crate::icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(r.rect.left() + 12.0, r.rect.center().y),
                    egui::vec2(12.0, 12.0),
                ),
                glyph,
                col,
            );
            r.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    on,
                    format!("{name} {n}"),
                )
            });
            if r.clicked() {
                st.filter = f;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // the field is a button until it is used: a text field that is always there would take the keyboard
            // focus order of every other text field in the app (dialogs, Properties)
            let field_id = egui::Id::new("tr_messages_filter_field");
            let focused = ui.memory(|m| m.has_focus(field_id));
            if st.editing || focused || !st.query.is_empty() {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.query)
                        .id(field_id)
                        .hint_text("Filter messages")
                        .desired_width(200.0),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Filter messages")
                });
                if st.editing {
                    r.request_focus();
                    st.editing = false;
                }
            } else {
                let r = ui.add(
                    egui::Button::new(RichText::new("     Filter messages").color(pal.tx3))
                        .min_size(egui::vec2(200.0, 0.0))
                        .fill(pal.bg0)
                        .stroke(egui::Stroke::new(1.0, pal.ln)),
                );
                crate::icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        egui::pos2(r.rect.left() + 13.0, r.rect.center().y),
                        egui::vec2(12.0, 12.0),
                    ),
                    "search",
                    pal.tx3,
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Filter messages")
                });
                if r.clicked() {
                    st.editing = true;
                }
            }
        });
    });
    ui.separator();
    match st.tab {
        PanelTab::CompileLog => {
            // the raw lines as the commands wrote them (monospace), filtered by the text field
            let q = st.query.trim().to_lowercase();
            egui::ScrollArea::both()
                .auto_shrink(false)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let shown: Vec<&String> = lines
                        .iter()
                        .filter(|l| q.is_empty() || l.to_lowercase().contains(&q))
                        .collect();
                    if lines.is_empty() {
                        ui.weak("No messages");
                    } else if shown.is_empty() {
                        ui.weak("No matching lines");
                    }
                    for l in shown {
                        ui.label(RichText::new(l).monospace().color(pal.tx2));
                    }
                });
        }
        PanelTab::Messages | PanelTab::FindResults => {
            let vis = visible(&rows, &st);
            let width = ui.available_width();
            let flex = (width - 26.0 - COLS[0] - COLS[2] - COLS[3] - COLS[4] - 4.0).max(80.0);
            let widths = [26.0, COLS[0], flex, COLS[2], COLS[3], COLS[4]];
            let header = [
                "",
                "Code",
                "Description",
                "Document",
                "Location (mm)",
                "Source",
            ];
            // header aligned with the painted row cells: no item spacing, every caption left-aligned in its column
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (w, h) in widths.iter().zip(header) {
                    ui.allocate_ui_with_layout(
                        egui::vec2(*w, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(*w);
                            ui.add(
                                egui::Label::new(RichText::new(h).small().color(pal.tx3))
                                    .truncate(),
                            );
                        },
                    );
                }
            });
            if vis.is_empty() {
                ui.weak("No messages");
            }
            // Enter with the pointer over the panel = go to the selected row's place (keys follow the pointer, like on
            // the canvases; never while a text field is being typed in)
            if ui.rect_contains_pointer(ui.max_rect())
                && !ui.ctx().text_edit_focused()
                && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.any())
            {
                if let Some(line) = st.selected.filter(|l| {
                    vis.iter().any(|r| r.line == *l) && targets.get(lines, *l).is_some()
                }) {
                    clicked = Some(PanelAction::Jump(line));
                }
            }
            let h = 23.0;
            // Q-124: new rows scroll the list so that the first of them is the top row (as far as the list goes):
            // one new message is then the newest row in view, a check's batch shows from its summary line; rows that
            // replaced the list are all new (the list starts at the top). Nothing added: the list stays where the
            // user put it; an F3 reveal of the selected row wins
            let mut area = egui::ScrollArea::vertical().auto_shrink(false);
            let first = vis.first().map(|r| lines[r.line].clone());
            let first_new = if first == st.seen_first {
                st.seen_rows
            } else {
                0
            };
            let changed = vis.len() != st.seen_rows || first != st.seen_first;
            st.seen_rows = vis.len();
            st.seen_first = first;
            if changed && vis.len() > first_new && !st.reveal {
                let step = h + ui.spacing().item_spacing.y;
                area = area.vertical_scroll_offset(first_new as f32 * step);
            }
            if st.reveal {
                st.reveal = false;
                if let Some(k) = vis.iter().position(|r| st.selected == Some(r.line)) {
                    let step = h + ui.spacing().item_spacing.y;
                    area = area.vertical_scroll_offset((k as f32 - 2.0).max(0.0) * step);
                }
            }
            area.show_rows(ui, h, vis.len(), |ui, range| {
                for r in &vis[range] {
                    let sel = st.selected == Some(r.line);
                    let has_target = targets.get(lines, r.line).is_some();
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::click());
                    if sel {
                        ui.painter().rect_filled(rect, 0.0, pal.bg3);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(rect.min, egui::vec2(2.0, h)),
                            0.0,
                            pal.ac,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 0.0, pal.bg2);
                    }
                    let sev_col = match r.severity {
                        Severity::Error => pal.err,
                        Severity::Warning => pal.wrn,
                        Severity::Info => pal.inf,
                    };
                    let mut x = rect.left();
                    let cy = rect.center().y;
                    crate::icons::paint(
                        ui.painter(),
                        egui::Rect::from_center_size(
                            egui::pos2(x + 13.0, cy),
                            egui::vec2(14.0, 14.0),
                        ),
                        r.severity.glyph(),
                        sev_col,
                    );
                    x += widths[0];
                    let loc = r
                        .location
                        .map(|(a, b)| format!("{a:.3}, {b:.3}"))
                        .unwrap_or_default();
                    let cells: [(&str, Color32, bool); 5] = [
                        (&r.code, pal.tx2, true),
                        (&r.description, pal.tx, false),
                        (&r.document, pal.tx2, false),
                        (&loc, pal.tx2, true),
                        (&r.source, pal.tx3, false),
                    ];
                    for (k, (t, c, mono)) in cells.iter().enumerate() {
                        let w = widths[k + 1];
                        let cell = egui::Rect::from_min_size(
                            egui::pos2(x, rect.top()),
                            egui::vec2(w - 6.0, h),
                        );
                        let font = if *mono {
                            egui::TextStyle::Monospace.resolve(ui.style())
                        } else {
                            egui::TextStyle::Body.resolve(ui.style())
                        };
                        let galley = ui.painter().layout(t.to_string(), font, *c, f32::INFINITY);
                        ui.painter().with_clip_rect(cell).galley(
                            egui::pos2(x, cy - galley.size().y / 2.0),
                            galley,
                            *c,
                        );
                        x += w;
                    }
                    // accessible name = the message line itself (ui-scripts and tests find messages by their text)
                    let text = lines[r.line].clone();
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            sel,
                            &text,
                        )
                    });
                    if resp.clicked() || resp.secondary_clicked() {
                        st.selected = Some(r.line);
                        clicked = Some(PanelAction::Select(r.line));
                    }
                    if has_target && resp.double_clicked() {
                        st.selected = Some(r.line);
                        clicked = Some(PanelAction::Jump(r.line));
                    }
                    let line = r.line;
                    resp.context_menu(|ui| {
                        let b = ui.add_enabled(has_target, egui::Button::new("Cross Probe"));
                        if b.clicked() {
                            clicked = Some(PanelAction::Jump(line));
                            ui.close();
                        }
                        if !has_target {
                            ui.weak("This message has no location");
                        }
                    });
                    let tip = if has_target {
                        format!("{}\nDouble-click: go to the location", r.description)
                    } else {
                        r.description.clone()
                    };
                    resp.on_hover_text(tip);
                }
            });
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id(), st));
    clicked
}

impl crate::TracetiumApp {
    /// Replace the Messages lines with `msgs`, keeping their targets for the jump.
    pub fn set_messages(&mut self, msgs: Vec<Message>) {
        self.follow_moved_ids(); // the new rows name objects of the present boards
        self.messages = self.message_targets.replace(msgs);
    }

    /// Take the lines `gone` out of Messages; the other rows keep their places to jump to.
    pub(crate) fn remove_messages(&mut self, gone: std::ops::Range<usize>) {
        let gone = gone.start.min(self.messages.len())..gone.end.min(self.messages.len());
        self.messages.drain(gone.clone());
        self.message_targets.remove_lines(&gone);
    }

    /// Append one Messages line; a line with a target becomes a row that jumps there (double-click / Enter / F3).
    pub fn push_message_at(&mut self, m: Message) {
        if let Some(t) = m.target {
            self.message_targets
                .insert(self.messages.len(), m.text.clone(), t);
        }
        self.messages.push(m.text);
    }

    /// Target of Messages line `line` (None: a plain line, or the line was rewritten since).
    pub fn message_target(&self, line: usize) -> Option<&Target> {
        self.message_targets.get(&self.messages, line)
    }

    /// Jump to the place of Messages line `line` (double-click / Enter / Cross Probe, spec Q-041 §4.6): the document
    /// tab opens or comes to the front, a board makes the finding's layer current when that layer is shown, the
    /// objects that still exist are selected (a primitive of a component selects the component, like a click), the
    /// view zooms so the finding fills a third of it and the rest is dimmed. Returns false when the line has no
    /// target or its document does not load (nothing changes then).
    pub fn message_jump(&mut self, line: usize) -> bool {
        self.follow_moved_ids();
        let Some(target) = self.message_target(line).cloned() else {
            return false;
        };
        self.jump_to(target, Some(line))
    }

    /// Show a place the way a Messages jump does, without a Messages line: the document comes to the front, the
    /// objects of `target` that still exist are selected, the view zooms onto them and the rest is dimmed. Used
    /// by callers that point the user at objects (the `select` tool of `tracetium --mcp`). False when the document
    /// does not load.
    pub fn show_target(&mut self, target: Target) -> bool {
        self.jump_to(target, None)
    }

    /// The jump itself; `line` = the Messages row it came from (becomes the selected row), None = no row
    /// ([`Focus::line`] is `usize::MAX` then and the selected row stays).
    fn jump_to(&mut self, target: Target, line: Option<usize>) -> bool {
        // Q-215 ph4: a row of an assembly – a document of its own, open with or without a project
        if let Target::Assembly { key, row } = &target {
            if !self.assembly_show_finding(key, row) {
                return false;
            }
            if let (Some(ctx), Some(line)) = (&self.egui_ctx, line) {
                let mut st = state(ctx);
                st.selected = Some(line);
                set_state(ctx, st);
            }
            return true;
        }
        if let Target::Fabrication { key, at, bbox } = &target {
            if !self.fab_show_place(key, *at, *bbox) {
                return false;
            }
            if let (Some(ctx), Some(line)) = (&self.egui_ctx, line) {
                let mut st = state(ctx);
                st.selected = Some(line);
                set_state(ctx, st);
            }
            return true;
        }
        let Some(p) = self.project.as_mut() else {
            return false;
        };
        let (doc, shown, zoom, at) = match target {
            Target::Board {
                doc,
                at,
                bbox,
                layer,
                objects,
            } => {
                let Ok(lb) = p.load_board(&doc) else {
                    return false;
                };
                let b = lb.board();
                let mut ids: Vec<tr_model::ObjectId> = Vec::new();
                for id in objects {
                    let owner = match b.kind_of(id) {
                        Some(tr_model::ObjKind::Pad) => {
                            b.pad(tr_model::PadId(id.0)).and_then(|x| x.component)
                        }
                        Some(tr_model::ObjKind::Track) => {
                            b.track(tr_model::TrackId(id.0)).and_then(|x| x.component)
                        }
                        Some(tr_model::ObjKind::Arc) => {
                            b.arc(tr_model::ArcId(id.0)).and_then(|x| x.component)
                        }
                        _ => None,
                    };
                    let id = owner.map_or(id, Into::into);
                    // a polygon pour has no selection box of its own (it is selected like by a click on its copper;
                    // Q-227 phase 5c: the row of a pour without copper selects that pour)
                    let pour = b.kind_of(id) == Some(tr_model::ObjKind::Polygon)
                        && b.polygon(tr_model::PolygonId(id.0)).is_some();
                    if (pour || !tr_render::board_pick::object_box(b, id).is_empty())
                        && !ids.contains(&id)
                    {
                        ids.push(id);
                    }
                }
                let present = lb.scene.present_layers();
                let (shown, zoom) = jump_rect(bbox, at, b.bbox(), tr_model::units::mm(1.0));
                let cd = p.conn_defaults;
                let st = p.layers.entry(doc.clone()).or_insert_with(|| {
                    crate::project::LayerState::for_layers(&present).with_conn(cd)
                });
                if let Some(l) = layer {
                    if present.contains(&l) && st.is_visible(l) {
                        st.current = Some(l);
                    }
                }
                p.board_selection.insert(doc.clone(), ids);
                p.board_dim_selection.remove(&doc);
                // the place is shown in the 2D view
                if let Some(v) = p.view3d.get_mut(&doc) {
                    v.on = false;
                }
                (doc, shown, zoom, at)
            }
            Target::Sheet { doc, objects, bbox } => {
                let Ok(sheet) = p.load(&doc) else {
                    return false;
                };
                // objects that still exist; their box as it is now (the sheet may have been edited since the check)
                let mut ids = Vec::new();
                let mut now = Rect::EMPTY;
                for id in objects {
                    if sheet.get(id).is_some_and(|o| !o.deleted) {
                        // a sheet entry sits on the edge of its symbol, its own location is unused
                        now = now.union(match sheet.get(id) {
                            Some(e) if e.kind == tr_model::sch::SchKind::SheetEntry => {
                                tr_render::pick::extent_box(sheet, e).unwrap_or(Rect::EMPTY)
                            }
                            _ => tr_render::pick::object_box(sheet, id),
                        });
                        ids.push(id);
                    }
                }
                let bbox = if ids.is_empty() || now.is_empty() {
                    bbox
                } else if bbox.is_empty() || !rects_touch(bbox, now) {
                    now
                } else {
                    bbox
                };
                let size = Rect::new(Point::ORIGIN, Point::new(sheet.width, sheet.height));
                let at = bbox.center();
                let (shown, zoom) = jump_rect(bbox, at, size, tr_model::units::mil(200.0));
                p.selection.insert(doc.clone(), ids);
                (doc, shown, zoom, at)
            }
            Target::Assembly { .. } | Target::Fabrication { .. } => return false, // handled above
        };
        if let Some(ctx) = &self.egui_ctx {
            ctx.memory_mut(|mem| {
                mem.data.insert_temp(
                    egui::Id::new(("zoom_request", doc.as_str())),
                    [zoom.min.x, zoom.min.y, zoom.max.x, zoom.max.y],
                )
            });
            set_focus(
                ctx,
                Some(Focus {
                    doc: doc.clone(),
                    bbox: shown,
                    at,
                    line: line.unwrap_or(usize::MAX),
                }),
            );
            if let Some(line) = line {
                let mut st = state(ctx);
                st.selected = Some(line);
                set_state(ctx, st);
            }
        }
        self.open_document(&doc);
        self.active_doc = Some(doc);
        true
    }

    /// F3 / Shift+F3: jump to the next (`forward`) / previous Messages row that has a location, counted from the
    /// selected row and wrapping around; the row becomes the selected one and scrolls into view. Returns the line.
    /// From a row of the last Find Text only its matches are walked, from any other row the others (Q-408).
    pub fn message_step(&mut self, forward: bool) -> Option<usize> {
        let with = self.message_targets.lines_with_target(&self.messages);
        let cur = self.egui_ctx.as_ref().and_then(|c| state(c).selected);
        let with = self.find_text_steps(with, cur);
        let next = match (cur, forward) {
            (Some(c), true) => with
                .iter()
                .copied()
                .find(|i| *i > c)
                .or(with.first().copied()),
            (Some(c), false) => with
                .iter()
                .rev()
                .copied()
                .find(|i| *i < c)
                .or(with.last().copied()),
            (None, true) => with.first().copied(),
            (None, false) => with.last().copied(),
        }?;
        if !self.message_jump(next) {
            return None;
        }
        if let Some(ctx) = &self.egui_ctx {
            let mut st = state(ctx);
            st.reveal = true;
            set_state(ctx, st);
        }
        Some(next)
    }
}

fn rects_touch(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn drc_block_gives_document_location_and_rule_code() {
        let r = rows(&s(&[
            "Design Rule Check Demo.PcbDoc: 1 clearance, 0 board-edge violations (3 ms)",
            "[Clearance] Top Layer: Track – Pad 0.100 mm < 0.200 mm at (12.500, -3.250) mm",
        ]));
        assert_eq!(r[0].severity, Severity::Info);
        assert_eq!(r[0].source, "DRC");
        assert_eq!(r[0].document, "Demo.PcbDoc");
        assert_eq!(r[1].severity, Severity::Error);
        assert_eq!(r[1].code, "Clearance");
        assert_eq!(r[1].document, "Demo.PcbDoc");
        assert_eq!(r[1].location, Some((12.5, -3.25)));
        assert_eq!(r[1].source, "DRC");
        assert!(r[1].description.starts_with("Top Layer: Track"));
    }

    #[test]
    fn erc_block_numbers_findings_and_reads_the_sheet() {
        let r = rows(&s(&[
            "Validate Demo: 2 sheets, 10 nets, 2 violations",
            "[Error] Floating input pin: U1-3 (Child.SchDoc)",
            "[Warning] Off-grid object: Net Label A (Top.SchDoc)",
            "[Info] not checked yet: harness (1)",
        ]));
        assert_eq!(r[0].document, "Demo");
        assert_eq!(r[0].source, "ERC");
        assert_eq!(
            (r[1].severity, r[1].code.as_str(), r[1].document.as_str()),
            (Severity::Error, "ERC-001", "Child.SchDoc")
        );
        assert_eq!(
            (r[2].severity, r[2].code.as_str(), r[2].document.as_str()),
            (Severity::Warning, "ERC-002", "Top.SchDoc")
        );
        assert_eq!(
            (r[3].severity, r[3].document.as_str()),
            (Severity::Info, "Demo")
        );
    }

    #[test]
    fn filters_by_chip_text_and_find_tab() {
        let r = rows(&s(&[
            "Validate Demo: 2 sheets, 10 nets, 2 violations",
            "[Error] Floating input pin: U1-3 (Child.SchDoc)",
            "[Warning] Off-grid object: Net Label A (Top.SchDoc)",
            "Net GND: 12 objects selected on Demo.PcbDoc",
        ]));
        let mut st = PanelState {
            filter: Filter::Only(Severity::Error),
            ..Default::default()
        };
        assert_eq!(visible(&r, &st).len(), 1);
        st.filter = Filter::All;
        st.query = "top.sch".into();
        assert_eq!(visible(&r, &st).len(), 1);
        st.query.clear();
        st.tab = PanelTab::FindResults;
        let v = visible(&r, &st);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].source, "Find");
    }

    #[test]
    fn targets_follow_their_lines_and_die_with_them() {
        let t = |x: i64| Target::Sheet {
            doc: "A.SchDoc".into(),
            objects: vec![tr_model::sch::SchId(x as u32)],
            bbox: Rect::new(Point::new(x, x), Point::new(x + 10, x + 10)),
        };
        let mut ts = Targets::default();
        let mut lines = ts.replace(vec![
            Message::plain("Validate Demo: 1 sheets, 2 nets, 2 violations"),
            Message::at("[Error] a", t(1)),
            Message::plain("[Info] b"),
            Message::at("[Warning] c", t(3)),
        ]);
        assert_eq!(lines.len(), 4);
        assert_eq!(ts.len(), 2);
        assert_eq!(ts.get(&lines, 1), Some(&t(1)));
        assert_eq!(ts.get(&lines, 2), None);
        assert_eq!(ts.lines_with_target(&lines), [1, 3]);
        // a command appends: the old rows keep their targets
        lines.push("Saved A.SchDoc".into());
        assert_eq!(ts.lines_with_target(&lines), [1, 3]);
        // a command rewrites a line / shortens the list: those targets are gone, the untouched one stays
        lines[1] = "Net GND: 3 object(s) selected on B.PcbDoc".into();
        assert_eq!(ts.get(&lines, 1), None);
        assert_eq!(ts.get(&lines, 3), Some(&t(3)));
        lines.truncate(2);
        assert!(ts.lines_with_target(&lines).is_empty());
        // a new check replaces everything
        let lines = ts.replace(vec![Message::plain("x")]);
        assert!(ts.is_empty() && lines == ["x"]);
    }

    #[test]
    fn jump_rect_fills_a_third_and_goes_to_the_marker_for_whole_document_boxes() {
        let doc = Rect::new(Point::ORIGIN, Point::new(10_000, 8_000));
        // a normal finding: its own box, three times as large for the zoom, same centre
        let b = Rect::new(Point::new(1_000, 1_000), Point::new(1_400, 1_200));
        let (shown, zoom) = jump_rect(b, Point::new(1_100, 1_100), doc, 100);
        assert_eq!(shown, b);
        assert_eq!((zoom.width(), zoom.height()), (1_200, 600));
        assert_eq!(zoom.center(), b.center());
        // a point: the minimum side keeps the zoom finite
        let p = Point::new(500, 600);
        let (shown, zoom) = jump_rect(Rect::new(p, p), p, doc, 100);
        assert_eq!((shown.width(), shown.height()), (100, 100));
        assert_eq!((zoom.width(), zoom.center()), (300, p));
        // an empty box and a box that spans most of the document: the marker point decides (KB-0058)
        for b in [
            Rect::EMPTY,
            Rect::new(Point::new(10, 10), Point::new(9_000, 500)),
        ] {
            let (shown, zoom) = jump_rect(b, p, doc, 100);
            assert_eq!(shown.center(), p, "{b:?}");
            assert_eq!(zoom.width(), 300);
        }
    }

    #[test]
    fn plain_lines_and_paths() {
        let r = rows(&s(&[
            "Saved C:\\x\\Board.PcbDoc",
            "[Error] /tmp/a/b.SchLib: cannot read",
            "hello",
        ]));
        assert_eq!(
            (r[0].source.as_str(), r[0].document.as_str()),
            ("Save", "Board.PcbDoc")
        );
        assert_eq!(
            (r[1].severity, r[1].document.as_str()),
            (Severity::Error, "b.SchLib")
        );
        assert_eq!(
            (r[2].source.as_str(), r[2].severity),
            ("Tracetium", Severity::Info)
        );
    }
}
