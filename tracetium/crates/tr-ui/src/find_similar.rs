//! Edit › Find Similar Objects (QUEUE Q-025, UX baseline 16, parity P-env-0122 / P-env-0123 / P-env-0124): a clicked
//! reference object lists its attributes; each attribute has a rule Any / Same / Different and an editable search
//! pattern (`*` = any characters, `?` = one character, case-insensitive; the reference itself is not changed). Default:
//! Object Kind = Same, everything else Any. Apply selects (and optionally zooms to) every object of the active
//! document that matches all rules, without closing the window; OK applies and closes. Only objects the Selection
//! Filter allows are candidates; on boards these are the objects a selection frame can pick (parts, free primitives,
//! pads of parts, pours), on sheets the top-level objects. Scope: the active document.
//!
//! QUEUE Q-097 (parity P-env-0123): Scope (sheets: Current Document / Open Documents / Project Documents; a library
//! symbol: Current Component / All Components; a library footprint: Whole Library), the result filtering (sheets: Mask
//! Matching; boards: Normal / Mask / Dim – masked objects are dimmed and cannot be selected, dimmed ones stay editable;
//! Shift+C or right-click › Clear Filter ends it), Create Expression (the rules as a query in the Filter panel, which
//! can apply it again) and Open Properties (the Properties panel for the matched set).

use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::{Board, ObjKind, ObjectId};

/// Rule of one attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Any,
    Same,
    Different,
}

impl Rule {
    pub const ALL: [Rule; 3] = [Rule::Any, Rule::Same, Rule::Different];
    pub fn label(self) -> &'static str {
        match self {
            Rule::Any => "Any",
            Rule::Same => "Same",
            Rule::Different => "Different",
        }
    }
}

/// One row of the window: attribute name, the reference value (shown), the search pattern (editable) and the rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub name: String,
    pub value: String,
    pub pattern: String,
    pub rule: Rule,
}

/// Name of the kind attribute (always the first row).
pub const KIND: &str = "Object Kind";

/// Where Find Similar Objects looks (Q-097). `Library` = All Components of a symbol library / Whole Library of a
/// footprint library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Document,
    OpenDocuments,
    ProjectDocuments,
    Library,
}

/// What kind of document the reference is in – decides the Scope choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DocFlavor {
    #[default]
    Sheet,
    /// A symbol of a schematic library opened as a tab (`Lib.SchLib|Name`).
    LibSymbol,
    Board,
    /// A footprint of a footprint library opened as a tab (`Lib.PcbLib|Name`).
    LibFootprint,
}

impl DocFlavor {
    pub fn of(doc: &str, board: bool) -> DocFlavor {
        match (board, doc.split_once('|')) {
            (false, Some(_)) => DocFlavor::LibSymbol,
            (false, None) => DocFlavor::Sheet,
            (true, Some(_)) => DocFlavor::LibFootprint,
            (true, None) => DocFlavor::Board,
        }
    }
    /// The Scope choices of the window (label, scope); empty = the document only, no choice shown.
    pub fn scopes(self) -> Vec<(&'static str, Scope)> {
        match self {
            DocFlavor::Sheet => vec![
                ("Current Document", Scope::Document),
                ("Open Documents", Scope::OpenDocuments),
                ("Project Documents", Scope::ProjectDocuments),
            ],
            DocFlavor::LibSymbol => vec![
                ("Current Component", Scope::Document),
                ("All Components", Scope::Library),
            ],
            DocFlavor::Board | DocFlavor::LibFootprint => Vec::new(),
        }
    }
}

/// Result filtering of the matched objects (Q-097). Mask: every other object is dimmed and cannot be selected; Dim:
/// every other object is shaded but stays editable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filtering {
    #[default]
    Normal,
    Mask,
    Dim,
}

impl Filtering {
    pub const ALL: [Filtering; 3] = [Filtering::Normal, Filtering::Mask, Filtering::Dim];
    pub fn label(self) -> &'static str {
        match self {
            Filtering::Normal => "Normal",
            Filtering::Mask => "Mask",
            Filtering::Dim => "Dim",
        }
    }
}

/// A masked / dimmed result on one document (Q-097): the matched objects (sheet: `SchId.0`, board: `ObjectId.0`).
#[derive(Clone, Debug, PartialEq)]
pub struct ResultFilter {
    pub mode: Filtering,
    pub ids: std::collections::BTreeSet<u64>,
}

impl ResultFilter {
    /// May object `o` be selected? Mask locks everything that is not matched (a matched object's own children
    /// stay selectable); Dim and Normal lock nothing.
    pub fn allows_sheet(&self, sheet: &Sheet, o: &SchObject) -> bool {
        self.mode != Filtering::Mask
            || self.ids.contains(&(o.id.0 as u64))
            || self
                .ids
                .contains(&(tr_render::pick::top_level(sheet, o).0 as u64))
    }
    /// May board object `id` be selected? (pads of a matched part stay selectable)
    pub fn allows_board(&self, board: &Board, id: ObjectId) -> bool {
        self.mode != Filtering::Mask
            || self.ids.contains(&id.0)
            || board
                .pad(tr_model::PadId(id.0))
                .and_then(|p| p.component)
                .is_some_and(|c| self.ids.contains(&c.0))
    }
    /// Veil strength (0 … 1) over the unmatched objects.
    pub fn veil(&self, mask_level: f32, dim_level: f32) -> f32 {
        match self.mode {
            Filtering::Normal => 0.0,
            Filtering::Mask => mask_level,
            Filtering::Dim => dim_level,
        }
    }
}

/// A test over an object's attribute rows and what the query language knows about it (a board object's facts; a
/// sheet object: nothing) – Find Similar rules, a Filter expression.
pub type AttrMatch<'a> = dyn Fn(&[(String, String)], &tr_model::query::Facts) -> bool + 'a;

/// How a search applies its matches (Find Similar Objects window, Filter panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matcher {
    pub zoom: bool,
    pub select: bool,
    pub clear_existing: bool,
    pub filtering: Filtering,
    /// Find Similar Objects on a board: polygon pours count only on the active layer (P-env-0124, Q-124); the Filter
    /// panel looks at the pours of every layer.
    pub pours_on_active_layer: bool,
    /// Filter panel on a sheet (R-Q-124): the designators / parameters of the parts are candidates too, next to the
    /// top-level objects – an expression that asks for them (`IsDesignator`, `ObjectKind = 'Parameter'`) finds them.
    pub part_texts: bool,
}

/// The Filter panel (Q-097): an expression (written by Find Similar › Create Expression or typed), Apply on the
/// active document, the same Select / Zoom / Clear Existing options, the result filtering and the veil levels.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterPanel {
    pub expr: String,
    /// The expression came from a board reference (shown only).
    pub board: bool,
    pub error: Option<String>,
    /// A warning of the last Apply that did not stop it (unknown keywords, Q-124).
    pub note: Option<String>,
    /// Applied expressions, newest first (Q-124; reference: one history for the schematic editors, one for the PCB
    /// editors). Session only.
    pub history_sch: Vec<String>,
    pub history_pcb: Vec<String>,
    /// The Query Helper window while it is open (Q-124).
    pub helper: Option<QueryHelper>,
    pub zoom: bool,
    pub select: bool,
    pub clear_existing: bool,
    pub filtering: Filtering,
    pub mask_level: f32,
    pub dim_level: f32,
    pub last: Option<usize>,
}

impl Default for FilterPanel {
    fn default() -> Self {
        FilterPanel {
            expr: String::new(),
            board: false,
            error: None,
            note: None,
            history_sch: Vec::new(),
            history_pcb: Vec::new(),
            helper: None,
            zoom: true,
            select: true,
            clear_existing: true,
            filtering: Filtering::Mask,
            mask_level: MASK_LEVEL,
            dim_level: DIM_LEVEL,
            last: None,
        }
    }
}

/// Most entries a history keeps (the panel's History menu shows the newest [`HISTORY_SHOWN`]).
pub const HISTORY_MAX: usize = 30;
/// Entries of the History menu (reference: the nine most recent).
pub const HISTORY_SHOWN: usize = 9;

impl FilterPanel {
    /// The history of the schematic (`board` false) or PCB domain.
    pub fn history(&self, board: bool) -> &[String] {
        if board {
            &self.history_pcb
        } else {
            &self.history_sch
        }
    }
    /// Put the current expression at the top of its domain's history (an earlier copy moves up).
    pub fn remember(&mut self, board: bool) {
        let e = self.expr.trim().to_string();
        if e.is_empty() {
            return;
        }
        let h = if board {
            &mut self.history_pcb
        } else {
            &mut self.history_sch
        };
        h.retain(|x| *x != e);
        h.insert(0, e);
        h.truncate(HISTORY_MAX);
    }
}

/// State of the Query Helper window (Q-124, parity P-env-0164): a category, the Mask over the keywords and the result
/// of the last Check Syntax.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct QueryHelper {
    pub category: HelperCategory,
    pub mask: String,
    pub check: Option<Result<(), String>>,
}

/// Keyword categories of the Query Helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HelperCategory {
    /// The attributes of Find Similar Objects (what Create Expression writes).
    #[default]
    Attributes,
    /// The PCB keywords of the query language (the catalogue of [`tr_model::query`]).
    PcbFunctions,
    /// Arithmetic, trigonometry, logarithms, aggregates, strings.
    SystemFunctions,
}

impl HelperCategory {
    pub const ALL: [HelperCategory; 3] = [
        HelperCategory::Attributes,
        HelperCategory::PcbFunctions,
        HelperCategory::SystemFunctions,
    ];
    pub fn label(self) -> &'static str {
        match self {
            HelperCategory::Attributes => "Object Attributes",
            HelperCategory::PcbFunctions => "PCB Functions",
            HelperCategory::SystemFunctions => "System Functions",
        }
    }
}

/// System functions of the query language (the documentation's global functions, any editor).
pub const SYSTEM_FUNCTIONS: &[&str] = &[
    "Abs", "ACos", "ASin", "ATan", "Avg", "Ceil", "Copy", "Cos", "CosH", "CoTan", "Exp", "Floor",
    "Frac", "IIf", "Int", "Length", "Lg", "Ln", "Log", "Max", "Min", "Pos", "Power", "Pred",
    "Prod", "Random", "Round", "Sign", "Sin", "SinH", "Sqr", "Sqrt", "Succ", "Sum", "Tan", "TanH",
    "Trunc", "Zero",
];

/// Syntax buttons of the Query Helper (inserted with spaces around them).
pub const SYNTAX_WORDS: &[&str] = &[
    "And", "Or", "Not", "Xor", "Like", "Between", "=", "<>", "<", ">", "<=", ">=", "(", ")",
    "True", "False",
];

/// The keywords of a Query Helper category whose name contains `mask` (any case; `*` / `?` wildcards when it has
/// them), sorted as listed. Attributes are written as [`keyword`] makes them.
pub fn helper_keywords(cat: HelperCategory, mask: &str) -> Vec<String> {
    let all: Vec<String> = match cat {
        HelperCategory::Attributes => {
            let mut v: Vec<String> = ATTR_KEYWORDS.iter().map(|k| attr_display(k)).collect();
            v.sort();
            v
        }
        HelperCategory::PcbFunctions => tr_model::query::catalogue()
            .iter()
            .filter(|k| ATTR_KEYWORDS.binary_search(k).is_err())
            .map(|k| k.to_string())
            .collect(),
        HelperCategory::SystemFunctions => SYSTEM_FUNCTIONS.iter().map(|k| k.to_string()).collect(),
    };
    let m = mask.trim();
    all.into_iter()
        .filter(|k| {
            m.is_empty()
                || if m.contains(['*', '?']) {
                    wildcard(m, k)
                } else {
                    k.to_lowercase().contains(&m.to_lowercase())
                }
        })
        .collect()
}

/// An attribute keyword as [`keyword`] writes it (`objectkind` → `ObjectKind`).
fn attr_display(k: &str) -> String {
    const NAMES: &[&str] = &[
        "ArcRadius",
        "Collapsed",
        "Color",
        "Comment",
        "Component",
        "Description",
        "Designator",
        "FillColor",
        "Footprint",
        "Height",
        "HoleSize",
        "Keepout",
        "Layer",
        "LibraryReference",
        "LineWidth",
        "Locked",
        "Name",
        "Net",
        "ObjectKind",
        "PartCount",
        "SizeX",
        "SizeY",
        "Text",
        "TextHeight",
        "ViaDiameter",
        "Width",
    ];
    NAMES
        .iter()
        .find(|n| n.eq_ignore_ascii_case(k))
        .map(|n| n.to_string())
        .unwrap_or_else(|| k.to_string())
}

/// Insert `word` at the end of `expr` with one space before it (Query Helper double-click / syntax button).
pub fn insert_word(expr: &mut String, word: &str) {
    let needs_space = !expr.is_empty() && !expr.ends_with([' ', '(']) && word != ")";
    if needs_space {
        expr.push(' ');
    }
    expr.push_str(word);
}

/// What the Filter panel asks for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelReply {
    None,
    Apply,
    Clear,
}

/// The Filter panel body. `board` = the active document is a board (decides the history domain and the Helper's
/// categories).
pub fn filter_panel_ui(
    ui: &mut egui::Ui,
    f: &mut FilterPanel,
    doc: Option<&str>,
    board: bool,
) -> PanelReply {
    let mut reply = PanelReply::None;
    ui.label(match doc {
        Some(d) => format!("Applies to {d}"),
        None => "Open a sheet or a board first.".to_string(),
    });
    ui.add(
        egui::TextEdit::multiline(&mut f.expr)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("(ObjectKind = 'Track') And (Net Like 'S*')")
            .id_salt("filter_expr"),
    )
    .on_hover_text(
        "A query: keywords (ObjectKind, Net, Layer, Width … – the attributes of Find Similar Objects – and the query \
         language's IsTrack, InNet('GND'), OnLayer('Top Layer') …), strings in single quotes, = <> < > <= >=, Like \
         (* and ?), Between … And …, Not, And, Or, Xor, && ||, brackets. Helper lists the keywords.",
    );
    if let Some(e) = &f.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    if let Some(n) = &f.note {
        ui.colored_label(ui.visuals().warn_fg_color, n);
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(doc.is_some(), egui::Button::new("Apply Filter"))
            .clicked()
        {
            reply = PanelReply::Apply;
        }
        if ui
            .button("Clear Filter")
            .on_hover_text("Show every object of the document again (Shift+C).")
            .clicked()
        {
            reply = PanelReply::Clear;
        }
    });
    ui.horizontal(|ui| {
        if ui
            .button("Helper")
            .on_hover_text(
                "Query Helper: the keywords by category, a mask, syntax buttons and Check Syntax.",
            )
            .clicked()
            && f.helper.is_none()
        {
            f.helper = Some(QueryHelper::default());
        }
        let hist: Vec<String> = f.history(board).to_vec();
        ui.add_enabled_ui(!hist.is_empty(), |ui| {
            ui.menu_button("History", |ui| {
                for h in hist.iter().take(HISTORY_SHOWN) {
                    let shown: String = if h.chars().count() > 60 {
                        format!("{}…", h.chars().take(60).collect::<String>())
                    } else {
                        h.clone()
                    };
                    if ui.button(shown).on_hover_text(h.as_str()).clicked() {
                        f.expr = h.clone();
                        f.error = None;
                        f.note = None;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Clear History").clicked() {
                    if board {
                        f.history_pcb.clear();
                    } else {
                        f.history_sch.clear();
                    }
                    ui.close();
                }
            })
            .response
            .on_hover_text(if board {
                "Applied expressions of the PCB editors, newest first."
            } else {
                "Applied expressions of the schematic editors, newest first."
            });
        });
    });
    if let Some(n) = f.last {
        ui.label(format!(
            "{n} matching object{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut f.select, "Select");
        ui.checkbox(&mut f.zoom, "Zoom");
        ui.checkbox(&mut f.clear_existing, "Clear Existing");
    });
    ui.horizontal(|ui| {
        ui.label("Result");
        egui::ComboBox::from_id_salt("filter_mode")
            .selected_text(f.filtering.label())
            .show_ui(ui, |ui| {
                for m in Filtering::ALL {
                    ui.selectable_value(&mut f.filtering, m, m.label());
                }
            });
    });
    ui.add(egui::Slider::new(&mut f.mask_level, 0.1..=1.0).text("Mask Level"))
        .on_hover_text(
            "How strongly masked objects fade: on a board they are drawn in one grey, on a sheet behind a veil.",
        );
    ui.add(egui::Slider::new(&mut f.dim_level, 0.1..=1.0).text("Dim Level"))
        .on_hover_text("How strongly dimmed objects are shaded.");
    query_helper_window(ui.ctx(), f, board);
    reply
}

/// The Query Helper window (Q-124, P-env-0164) while `f.helper` is set: the expression (the panel's own field),
/// categories, a Mask over the keywords, double-click inserts a keyword at the end, syntax buttons, Check Syntax; OK
/// or the close button returns to the panel.
pub fn query_helper_window(ctx: &egui::Context, f: &mut FilterPanel, board: bool) {
    let Some(mut h) = f.helper.take() else {
        return;
    };
    let mut open = true;
    let mut done = false;
    let resp = crate::dialog_window(ctx, "Query Helper")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.label("Query");
            // R-Q-124 S3: a Check Syntax answer belongs to the text it checked – typing clears it
            if ui
                .add(
                    egui::TextEdit::multiline(&mut f.expr)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .id_salt("helper_expr"),
                )
                .changed()
            {
                h.check = None;
            }
            ui.horizontal_wrapped(|ui| {
                for w in SYNTAX_WORDS {
                    if ui.small_button(*w).clicked() {
                        insert_word(&mut f.expr, w);
                        h.check = None;
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Categories");
                for c in HelperCategory::ALL {
                    // the PCB keywords mean nothing on a sheet
                    if c == HelperCategory::PcbFunctions && !board {
                        continue;
                    }
                    ui.selectable_value(&mut h.category, c, c.label());
                }
            });
            if h.category == HelperCategory::PcbFunctions && !board {
                h.category = HelperCategory::Attributes;
            }
            ui.horizontal(|ui| {
                // the reference calls it "Mask" – named apart from the panel's Result mode Mask
                ui.label("Keyword Mask");
                ui.add(
                    egui::TextEdit::singleline(&mut h.mask)
                        .desired_width(200.0)
                        .hint_text("part of a name, or * ?")
                        .id_salt("helper_mask"),
                );
            });
            let words = helper_keywords(h.category, &h.mask);
            ui.label(format!(
                "{} keyword{} – double-click one to add it to the query",
                words.len(),
                if words.len() == 1 { "" } else { "s" }
            ));
            egui::ScrollArea::vertical()
                .id_salt("helper_words")
                .max_height(220.0)
                .show(ui, |ui| {
                    for w in &words {
                        let r = ui.selectable_label(false, w.as_str());
                        if r.double_clicked() {
                            insert_word(&mut f.expr, w);
                            h.check = None;
                        }
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Check Syntax").clicked() {
                    h.check = Some(parse_expr(&f.expr).map(|_| ()));
                }
                if ui.button("OK").clicked() {
                    done = true;
                }
            });
            match &h.check {
                Some(Ok(())) => {
                    ui.label("Syntax OK");
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Syntax error: {e}"));
                }
                None => {}
            }
        });
    // × and Esc close it (UX baseline); Enter = OK while no text field is being typed in
    crate::esc_closes(ctx, &resp, &mut open);
    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !ctx.text_edit_focused() {
        done = true;
    }
    if open && !done {
        f.helper = Some(h);
    }
}

/// The sheet with only the matched objects of `r` (and their children) – drawn over the veil (Q-097). Kept in the
/// egui memory per document, revision and match set.
pub fn masked_sheet(
    ctx: &egui::Context,
    doc: &str,
    revision: u64,
    sheet: &Sheet,
    r: &ResultFilter,
) -> std::sync::Arc<Sheet> {
    let key = (
        revision,
        r.ids.len(),
        r.ids
            .iter()
            .fold(0u64, |h, x| h.wrapping_mul(31).wrapping_add(*x)),
    );
    let id = egui::Id::new(("masked_sheet", doc));
    if let Some((k, sh)) = ctx.memory(|m| {
        m.data
            .get_temp::<((u64, usize, u64), std::sync::Arc<Sheet>)>(id)
    }) {
        if k == key {
            return sh;
        }
    }
    let sh = std::sync::Arc::new(only(sheet, |id| r.ids.contains(&u64::from(id.0))));
    ctx.memory_mut(|m| m.data.insert_temp(id, (key, sh.clone())));
    sh
}

/// `sheet` with only the objects `keep` names and their children – what is drawn again over a dimmed sheet.
pub(crate) fn only(sheet: &Sheet, keep: impl Fn(tr_model::sch::SchId) -> bool) -> Sheet {
    let mut sh = sheet.clone();
    for k in 0..sh.objects.len() {
        let o = &sh.objects[k];
        if o.id.0 != 0 && !keep(o.id) && !keep(tr_render::pick::top_level(&sh, o)) {
            sh.objects[k].deleted = true;
        }
    }
    sh
}

/// The board scene of only the matched objects of `r` – drawn over the veil (Q-097). Kept in the egui memory per
/// document, revision and match set.
pub fn masked_scene(
    ctx: &egui::Context,
    doc: &str,
    lb: &crate::project::LoadedBoard,
    r: &ResultFilter,
) -> std::sync::Arc<tr_render::board::BoardScene> {
    let key = (
        lb.ed.revision,
        r.ids.len(),
        r.ids
            .iter()
            .fold(0u64, |h, x| h.wrapping_mul(31).wrapping_add(*x)),
    );
    let id = egui::Id::new(("masked_scene", doc));
    type Cached = (
        (u64, usize, u64),
        std::sync::Arc<tr_render::board::BoardScene>,
    );
    if let Some((k, sc)) = ctx.memory(|m| m.data.get_temp::<Cached>(id)) {
        if k == key {
            return sc;
        }
    }
    let sc = std::sync::Arc::new(tr_render::board_part::id_scene(
        lb.board(),
        lb.whole_scene(),
        &r.ids,
    ));
    ctx.memory_mut(|m| m.data.insert_temp(id, (key, sc.clone())));
    sc
}

/// Default veil of Mask (0 … 1).
pub const MASK_LEVEL: f32 = 0.8;
/// Default veil of Dim (0 … 1).
pub const DIM_LEVEL: f32 = 0.5;

/// State of the open window.
#[derive(Clone, Debug)]
pub struct FindSimilar {
    /// Document the reference object belongs to.
    pub doc: String,
    pub board: bool,
    /// Reference object (sheet: `SchId.0`, board: `ObjectId.0`) – shown in the title only.
    pub reference: u64,
    pub reference_label: String,
    pub attrs: Vec<Attr>,
    pub zoom: bool,
    pub select: bool,
    pub clear_existing: bool,
    /// Matches of the last Apply (None = not applied yet).
    pub last: Option<usize>,
    /// Documents the last Apply found matches in.
    pub last_docs: usize,
    /// Q-097 options.
    pub flavor: DocFlavor,
    pub scope: Scope,
    pub filtering: Filtering,
    pub create_expression: bool,
    pub open_properties: bool,
}

impl FindSimilar {
    pub fn new(
        doc: &str,
        board: bool,
        reference: u64,
        label: String,
        attrs: Vec<(String, String)>,
    ) -> Self {
        let attrs = attrs
            .into_iter()
            .map(|(name, value)| Attr {
                rule: if name == KIND { Rule::Same } else { Rule::Any },
                pattern: value.clone(),
                name,
                value,
            })
            .collect();
        FindSimilar {
            doc: doc.to_string(),
            board,
            reference,
            reference_label: label,
            attrs,
            zoom: true,
            select: true,
            clear_existing: true,
            last: None,
            last_docs: 0,
            flavor: DocFlavor::of(doc, board),
            scope: Scope::Document,
            filtering: Filtering::Normal,
            create_expression: false,
            open_properties: false,
        }
    }
    /// The query the rules make (Create Expression, Q-097; reference query language since Q-124): one term per
    /// attribute whose rule is not Any, joined by `And`; `All` when every rule is Any. The attribute becomes its
    /// [`keyword`] (`Object Kind` → `ObjectKind`), the pattern a quoted string (`(ObjectKind = 'Pad') And (Net =
    /// 'GND')`, the documentation's example); a pattern with a wildcard is compared with `Like`, Different becomes
    /// `<>` / `Not (… Like …)`. Read back by [`parse_expr`] / [`eval_expr`].
    pub fn expression(&self) -> String {
        let terms: Vec<String> = self
            .attrs
            .iter()
            .filter(|a| a.rule != Rule::Any)
            .map(|a| {
                let id = keyword(&a.name);
                let v = format!("'{}'", a.pattern.replace('\'', "''"));
                let wild = a.pattern.contains(['*', '?']);
                match (a.rule, wild) {
                    (Rule::Same, false) => format!("({id} = {v})"),
                    (Rule::Same, true) => format!("({id} Like {v})"),
                    (Rule::Different, false) => format!("({id} <> {v})"),
                    _ => format!("Not ({id} Like {v})"),
                }
            })
            .collect();
        if terms.is_empty() {
            "All".to_string()
        } else {
            terms.join(" And ")
        }
    }
    /// Set the rule of attribute `name` (tests, scripts). Returns false when the reference has no such attribute.
    pub fn set_rule(&mut self, name: &str, rule: Rule) -> bool {
        match self.attrs.iter_mut().find(|a| a.name == name) {
            Some(a) => {
                a.rule = rule;
                true
            }
            None => false,
        }
    }
}

/// Reference query keyword of a Find Similar attribute (Create Expression, QUEUE Q-124): `Object Kind` →
/// `ObjectKind`, a via's `Diameter` → `ViaDiameter`, an arc's `Radius` → `ArcRadius`, every other name without its
/// spaces (`Hole Size` → `HoleSize`, `Text Height` → `TextHeight`). Which keywords the reference tool itself writes
/// for the pad sizes and the schematic fields is UNVERIFIED (`SizeX`, `LibraryReference` … are ours).
pub fn keyword(attr: &str) -> String {
    match attr {
        KIND => "ObjectKind".to_string(),
        "Diameter" => "ViaDiameter".to_string(),
        "Radius" => "ArcRadius".to_string(),
        _ => attr.chars().filter(|c| !c.is_whitespace()).collect(),
    }
}

/// Every keyword [`keyword`] makes from the attributes of [`sheet_attrs`] / [`board_attrs`] (sorted, lower case) –
/// the Query Helper lists them and the Filter panel does not warn about them.
pub const ATTR_KEYWORDS: &[&str] = &[
    "arcradius",
    "collapsed",
    "color",
    "comment",
    "component",
    "description",
    "designator",
    "fillcolor",
    "footprint",
    "height",
    "holesize",
    "keepout",
    "layer",
    "libraryreference",
    "linewidth",
    "locked",
    "name",
    "net",
    "objectkind",
    "partcount",
    "sizex",
    "sizey",
    "text",
    "textheight",
    "viadiameter",
    "width",
];

/// A parsed Filter panel expression: the reference query language of [`tr_model::query`] (QUEUE Q-124; before it
/// a small language of our own, Q-097).
pub type Expr = tr_model::query::Expr;

/// Parse a Filter panel expression; the error names the column (`column 12: ")" expected`).
pub fn parse_expr(s: &str) -> Result<Expr, String> {
    tr_model::query::parse(s).map_err(|e| e.to_string())
}

/// Keywords of `e` that neither the query language, nor an attribute of Find Similar Objects, nor (`sheet`) an
/// `Is<Kind>` word of a sheet knows – most likely typing errors, with the closest known keyword when there is one.
/// Such a keyword is not evaluated, so the term matches nothing.
pub fn unknown_keywords(e: &Expr, sheet: bool) -> Vec<(String, Option<&'static str>)> {
    let mut out: Vec<(String, Option<&'static str>)> = Vec::new();
    for (n, _) in e.names() {
        let attr = ATTR_KEYWORDS.binary_search(&n).is_ok();
        // R-Q-124: on a sheet an `Is<Kind>` word is known only for a kind a sheet has (`IsWire`); a typing error
        // (`IsWier`) or a board word (`IsTrack`) is said and not evaluated
        let (known, hint) = match sheet_is_word(n) {
            Some(k) if sheet => (attr || SHEET_KINDS.contains(&k), suggest_sheet_is_word(n)),
            _ => (
                tr_model::query::is_known_name(n) || attr,
                tr_model::query::suggest(n),
            ),
        };
        if !known && !out.iter().any(|(x, _)| x == n) {
            out.push((n.to_string(), hint));
        }
    }
    out
}

/// Does an object match a Filter expression? `cand` = its Find Similar attribute rows, asked first for every bare
/// keyword ([`keyword`] of the row's name or the name without spaces, any case; the value as text, so lengths compare
/// with their unit: `Width = '0.254mm'` = `'10mil'`); `base` = what the query language itself knows about the object
/// (a board object's facts; a sheet object: nothing). On a sheet (`sheet`) `Is<Kind>` asks the Object Kind
/// (`IsWire`, `IsNetLabel`). Three-valued as in the reference: a term that cannot be evaluated (an attribute the
/// object does not have) matches nothing.
pub fn eval_expr(
    e: &Expr,
    cand: &[(String, String)],
    base: &tr_model::query::Facts,
    sheet: bool,
) -> bool {
    use tr_model::query::Value;
    let nospace = |n: &str| -> String { n.chars().filter(|c| !c.is_whitespace()).collect() };
    let resolve = |name: &str| -> Option<Value> {
        if let Some((_, v)) = cand.iter().find(|(n, _)| {
            keyword(n).eq_ignore_ascii_case(name) || nospace(n).eq_ignore_ascii_case(name)
        }) {
            return Some(Value::Str(v.clone()));
        }
        if sheet {
            if let Some(k) = sheet_is_word(name) {
                if !SHEET_KINDS.iter().any(|s| s.eq_ignore_ascii_case(k)) {
                    // R-Q-124: not a kind of a sheet (a typing error, a board word): not evaluated – a value that
                    // is no truth value, so the term and its `Not` match nothing (the query language's own board
                    // facts must not answer it either)
                    return Some(Value::Str(String::new()));
                }
                let kind = cand
                    .iter()
                    .find(|(n, _)| n == KIND)
                    .map(|(_, v)| nospace(v))?;
                return Some(Value::Bool(kind.eq_ignore_ascii_case(k)));
            }
        }
        None
    };
    let mut f = *base;
    f.ext = Some(tr_model::query::Ext(&resolve));
    e.matches(&f) == Some(true)
}

/// Object kinds of a sheet as `Is<Kind>` words know them (lower case, without spaces): the Object Kind texts of
/// [`crate::kind_name`] (a free text is `Text`).
pub const SHEET_KINDS: &[&str] = &[
    "arc",
    "bezier",
    "bus",
    "busentry",
    "compilemask",
    "component",
    "designator",
    "ellipse",
    "ellipticalarc",
    "image",
    "implementation",
    "implementationlist",
    "implmap",
    "implmaplist",
    "implparamlist",
    "junction",
    "line",
    "netlabel",
    "noerc",
    "parameter",
    "parameterset",
    "piechart",
    "pin",
    "polygon",
    "polyline",
    "port",
    "powerport",
    "rectangle",
    "roundrect",
    "sheet",
    "sheetentry",
    "sheetfilename",
    "sheetname",
    "sheetsymbol",
    "template",
    "text",
    "textframe",
    "wire",
];

/// `Is<Kind>` words of a sheet, for the suggestion of a mistyped one.
const SHEET_IS_WORDS: &[&str] = &[
    "isarc",
    "isbezier",
    "isbus",
    "isbusentry",
    "iscompilemask",
    "iscomponent",
    "isdesignator",
    "isellipse",
    "isellipticalarc",
    "isimage",
    "isimplementation",
    "isimplementationlist",
    "isimplmap",
    "isimplmaplist",
    "isimplparamlist",
    "isjunction",
    "isline",
    "isnetlabel",
    "isnoerc",
    "isparameter",
    "isparameterset",
    "ispiechart",
    "ispin",
    "ispolygon",
    "ispolyline",
    "isport",
    "ispowerport",
    "isrectangle",
    "isroundrect",
    "issheet",
    "issheetentry",
    "issheetfilename",
    "issheetname",
    "issheetsymbol",
    "istemplate",
    "istext",
    "istextframe",
    "iswire",
];

/// The kind part of an `Is<Kind>` word (any case), `None` for every other word.
fn sheet_is_word(name: &str) -> Option<&str> {
    (name.len() > 2 && name.is_char_boundary(2) && name[..2].eq_ignore_ascii_case("is"))
        .then(|| &name[2..])
}

/// The closest `Is<Kind>` word of a sheet (at most 2 edits away) for a mistyped one.
fn suggest_sheet_is_word(name: &str) -> Option<&'static str> {
    let n: Vec<char> = name.to_ascii_lowercase().chars().collect();
    let dist = |k: &str| -> usize {
        let k: Vec<char> = k.chars().collect();
        let mut row: Vec<usize> = (0..=k.len()).collect();
        for (i, a) in n.iter().enumerate() {
            let mut prev = row[0];
            row[0] = i + 1;
            for (j, b) in k.iter().enumerate() {
                let cur = row[j + 1];
                row[j + 1] = (prev + usize::from(a != b)).min(cur + 1).min(row[j] + 1);
                prev = cur;
            }
        }
        row[k.len()]
    };
    SHEET_IS_WORDS
        .iter()
        .map(|w| (dist(w), *w))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, w)| w)
}

/// Does a Filter expression ask for the designators / parameters of parts (R-Q-124)? `IsDesignator` /
/// `IsParameter`, or the Object Kind compared with `'Designator'` / `'Parameter'` (as Create Expression writes it).
pub fn asks_part_texts(expr: &str) -> bool {
    let e = expr.to_ascii_lowercase();
    ["isdesignator", "isparameter"]
        .iter()
        .any(|w| e.contains(w))
        || ["designator", "parameter"]
            .iter()
            .any(|w| e.contains(&format!("'{w}'")) || e.contains(&format!("\"{w}\"")))
}

/// Case-insensitive wildcard match: `*` any run of characters, `?` exactly one.
pub fn wildcard(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let v: Vec<char> = value.to_lowercase().chars().collect();
    // classic greedy matcher with back-tracking to the last star
    let (mut i, mut j) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while j < v.len() {
        if i < p.len() && (p[i] == '?' || p[i] == v[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// Does a candidate with attributes `cand` satisfy every rule? A candidate without an attribute fails Same and
/// passes Different for it.
pub fn matches(attrs: &[Attr], cand: &[(String, String)]) -> bool {
    attrs.iter().all(|a| {
        let v = cand
            .iter()
            .find(|(n, _)| *n == a.name)
            .map(|(_, v)| v.as_str());
        match a.rule {
            Rule::Any => true,
            Rule::Same => v.is_some_and(|v| wildcard(&a.pattern, v)),
            Rule::Different => !v.is_some_and(|v| wildcard(&a.pattern, v)),
        }
    })
}

fn mm(c: tr_model::units::Coord) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}mm")
}

fn line_width(w: u8) -> &'static str {
    match w {
        0 => "Smallest",
        1 => "Small",
        2 => "Medium",
        _ => "Large",
    }
}

fn colour(c: u32) -> String {
    // stored BGR → shown as #RRGGBB
    let (r, g, b) = (c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff);
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn graphic(k: SchKind) -> bool {
    use SchKind::*;
    matches!(
        k,
        Line | Polyline
            | Polygon
            | Rectangle
            | RoundRect
            | Ellipse
            | Arc
            | EllipticalArc
            | Bezier
            | Piechart
            | Wire
            | Bus
            | BusEntry
    )
}

/// Attributes of a schematic object (name, value) – the rows of the window, Object Kind first.
pub fn sheet_attrs(sheet: &Sheet, o: &SchObject) -> Vec<(String, String)> {
    let mut v = vec![(KIND.to_string(), crate::sheet_props::object_kind_name(o))];
    let mut push = |n: &str, s: String| v.push((n.to_string(), s));
    match o.kind {
        SchKind::Component => {
            let child = |k: SchKind, name: Option<&str>| {
                sheet
                    .children(o.id)
                    .find(|c| c.kind == k && name.is_none_or(|n| c.name.eq_ignore_ascii_case(n)))
                    .map(|c| c.text.clone())
            };
            if let Some(d) = child(SchKind::Designator, None) {
                push("Designator", d);
            }
            if let Some(c) = child(SchKind::Parameter, Some("Comment")) {
                push("Comment", c);
            }
            if let Some(l) = o.props.get("LibReference").or(o.props.get("DesignItemId")) {
                push("Library Reference", l.to_string());
            }
            if let Some(d) = o.props.get("ComponentDescription") {
                push("Description", d.to_string());
            }
            push(
                "Part Count",
                o.props.get("PartCount").unwrap_or("1").to_string(),
            );
        }
        _ => {
            if !o.name.is_empty() {
                push("Name", o.name.clone());
            }
            if !o.text.is_empty() {
                push("Text", o.text.clone());
            }
        }
    }
    if graphic(o.kind) {
        push("Line Width", line_width(o.line_width).to_string());
    }
    if o.kind != SchKind::Component {
        push("Color", colour(o.color));
    }
    // Q-119: compile masks – Collapsed (the reference query field), size and fill colour
    if o.kind == SchKind::CompileMask {
        let yes = if tr_conn::mask::is_active(o) {
            "False"
        } else {
            "True"
        };
        push("Collapsed", yes.to_string());
        if let Some(c) = o.corner {
            push("Width", mil((c.x - o.location.x).abs()));
            push("Height", mil((c.y - o.location.y).abs()));
        }
        push("Fill Color", colour(o.area_color));
    }
    v
}

fn mil(c: tr_model::units::Coord) -> String {
    let s = format!("{:.3}", tr_model::units::to_mil(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}mil")
}

/// Attributes of a board object (name, value), Object Kind first.
pub fn board_attrs(board: &Board, id: ObjectId) -> Vec<(String, String)> {
    let st = board.stackup();
    let layer = |l: tr_model::Layer| st.layer_name(l);
    let net = |n: Option<tr_model::NetId>| board.net_name(n).unwrap_or("No Net").to_string();
    let keepout = tr_render::selfilter::board_kind(board, id) == Some(1);
    let mut v: Vec<(String, String)> = Vec::new();
    let mut push = |n: &str, s: String| v.push((n.to_string(), s));
    let Some(k) = board.kind_of(id) else {
        return v;
    };
    let kind = match k {
        ObjKind::Component => "Component",
        ObjKind::Track => "Track",
        ObjKind::Arc => "Arc",
        ObjKind::Pad => "Pad",
        ObjKind::Via => "Via",
        ObjKind::Region | ObjKind::Cutout => "Region",
        ObjKind::Polygon => "Polygon",
        ObjKind::Fill => "Fill",
        ObjKind::Text => "Text",
        ObjKind::Body => "3D Body",
        _ => "Other",
    };
    push(KIND, kind.to_string());
    match k {
        ObjKind::Component => {
            if let Some(c) = board.component(tr_model::ComponentId(id.0)) {
                push("Designator", c.designator.clone());
                push("Comment", c.comment.clone());
                push("Footprint", c.footprint.clone());
                push(
                    "Layer",
                    match c.side {
                        tr_model::Side::Top => "Top Layer",
                        tr_model::Side::Bottom => "Bottom Layer",
                    }
                    .to_string(),
                );
                push(
                    "Locked",
                    if c.locked { "True" } else { "False" }.to_string(),
                );
            }
        }
        ObjKind::Track => {
            if let Some(t) = board.track(tr_model::TrackId(id.0)) {
                push("Layer", layer(t.layer));
                push("Net", net(t.net));
                push("Width", mm(t.width));
            }
        }
        ObjKind::Arc => {
            if let Some(a) = board.arc(tr_model::ArcId(id.0)) {
                push("Layer", layer(a.layer));
                push("Net", net(a.net));
                push("Width", mm(a.width));
                push("Radius", mm(a.radius));
            }
        }
        ObjKind::Via => {
            if let Some(a) = board.via(tr_model::ViaId(id.0)) {
                push("Net", net(a.net));
                push("Diameter", mm(a.diameter));
                push("Hole Size", mm(a.hole));
            }
        }
        ObjKind::Pad => {
            if let Some(p) = board.pad(tr_model::PadId(id.0)) {
                push("Designator", p.name.clone());
                push("Net", net(p.net));
                let l = match &p.stack {
                    tr_model::PadStack::Smd { layer: l, .. } => layer(*l),
                    _ => "Multi-Layer".to_string(),
                };
                push("Layer", l);
                let shape = match &p.stack {
                    tr_model::PadStack::Smd { shape, .. } => shape,
                    tr_model::PadStack::Through { top, .. } => top,
                };
                if let tr_model::PadShape::Simple { size_x, size_y, .. } = shape {
                    push("Size X", mm(*size_x));
                    push("Size Y", mm(*size_y));
                }
                push(
                    "Hole Size",
                    p.hole
                        .as_ref()
                        .map(|h| mm(h.diameter))
                        .unwrap_or_else(|| "0mm".into()),
                );
                push(
                    "Component",
                    p.component
                        .and_then(|c| board.component(c))
                        .map(|c| c.designator.clone())
                        .unwrap_or_else(|| "Free".into()),
                );
            }
        }
        ObjKind::Fill => {
            if let Some(f) = board.fills().get(tr_model::FillId(id.0)) {
                push("Layer", layer(f.layer));
                push("Net", net(f.net));
            }
        }
        ObjKind::Region | ObjKind::Cutout => {
            if let Some(r) = board.regions().get(tr_model::RegionId(id.0)) {
                push("Layer", layer(r.layer));
                push("Net", net(r.net));
            }
        }
        ObjKind::Polygon => {
            if let Some(p) = board.polygon(tr_model::PolygonId(id.0)) {
                push("Name", p.name.clone());
                push("Layer", layer(p.layer));
                push("Net", net(p.net));
            }
        }
        ObjKind::Text => {
            if let Some(t) = board.texts().get(tr_model::TextId(id.0)) {
                push("Layer", layer(t.layer));
                push("Text", t.text.clone());
                push("Text Height", mm(t.height));
            }
        }
        ObjKind::Body => {
            if let Some(b) = board.bodies().get(tr_model::BodyId(id.0)) {
                push("Layer", layer(b.layer));
            }
        }
        _ => {}
    }
    if matches!(
        k,
        ObjKind::Track | ObjKind::Arc | ObjKind::Fill | ObjKind::Region
    ) {
        push(
            "Keepout",
            if keepout { "True" } else { "False" }.to_string(),
        );
    }
    v
}

/// Matching sheet objects among `candidates` (the reference included when it matches).
pub fn find_sheet(
    fs: &FindSimilar,
    sheet: &Sheet,
    candidates: &[tr_model::sch::SchId],
) -> Vec<tr_model::sch::SchId> {
    candidates
        .iter()
        .copied()
        .filter(|id| {
            sheet
                .get(*id)
                .is_some_and(|o| matches(&fs.attrs, &sheet_attrs(sheet, o)))
        })
        .collect()
}

/// Matching board objects among `candidates`.
pub fn find_board(fs: &FindSimilar, board: &Board, candidates: &[ObjectId]) -> Vec<ObjectId> {
    candidates
        .iter()
        .copied()
        .filter(|id| matches(&fs.attrs, &board_attrs(board, *id)))
        .collect()
}

/// What the window asks for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    None,
    Apply,
    Ok,
    Cancel,
}

/// The window body (rows + options + buttons).
pub fn body(ui: &mut egui::Ui, fs: &mut FindSimilar) -> Reply {
    let mut reply = Reply::None;
    ui.label(format!("Reference: {}", fs.reference_label));
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            egui::Grid::new("find_similar_grid")
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Attribute");
                    ui.strong("Value");
                    ui.strong("Rule");
                    ui.end_row();
                    for (k, a) in fs.attrs.iter_mut().enumerate() {
                        ui.label(&a.name);
                        ui.add(
                            egui::TextEdit::singleline(&mut a.pattern)
                                .desired_width(160.0)
                                .id_salt(("fs_pat", k)),
                        )
                        .on_hover_text(format!(
                            "Search pattern for {} (* = any characters); the reference value is {}",
                            a.name, a.value
                        ));
                        egui::ComboBox::from_id_salt(("fs_rule", k))
                            .selected_text(a.rule.label())
                            .show_ui(ui, |ui| {
                                for r in Rule::ALL {
                                    ui.selectable_value(&mut a.rule, r, r.label());
                                }
                            });
                        ui.end_row();
                    }
                });
        });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut fs.zoom, "Zoom Matching");
        ui.checkbox(&mut fs.select, "Select Matching");
        ui.checkbox(&mut fs.clear_existing, "Clear Existing");
    });
    // Q-097: scope, result filtering, Create Expression, Open Properties
    let scopes = fs.flavor.scopes();
    if !scopes.is_empty() {
        ui.horizontal(|ui| {
            ui.label("Scope");
            let cur = scopes
                .iter()
                .find(|(_, s)| *s == fs.scope)
                .map(|(l, _)| *l)
                .unwrap_or(scopes[0].0);
            egui::ComboBox::from_id_salt("fs_scope")
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    for (l, sc) in &scopes {
                        ui.selectable_value(&mut fs.scope, *sc, *l);
                    }
                });
        });
    }
    if fs.flavor == DocFlavor::LibFootprint {
        let mut whole = fs.scope == Scope::Library;
        if ui
            .checkbox(&mut whole, "Whole Library")
            .on_hover_text("Search every footprint of this library, not only the open one.")
            .changed()
        {
            fs.scope = if whole {
                Scope::Library
            } else {
                Scope::Document
            };
        }
    }
    ui.horizontal_wrapped(|ui| {
        if fs.board {
            ui.label("Filtering");
            egui::ComboBox::from_id_salt("fs_filtering")
                .selected_text(fs.filtering.label())
                .show_ui(ui, |ui| {
                    for m in Filtering::ALL {
                        ui.selectable_value(&mut fs.filtering, m, m.label());
                    }
                })
                .response
                .on_hover_text("Normal: the other objects stay as they are. Mask: they are dimmed and cannot be selected. Dim: they are shaded but stay editable. Shift+C ends it.");
        } else {
            let mut mask = fs.filtering == Filtering::Mask;
            if ui
                .checkbox(&mut mask, "Mask Matching")
                .on_hover_text("Dim every object that does not match and lock it from selection (Shift+C ends it).")
                .changed()
            {
                fs.filtering = if mask {
                    Filtering::Mask
                } else {
                    Filtering::Normal
                };
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut fs.create_expression, "Create Expression")
            .on_hover_text("Write these rules as an expression into the Filter panel and open it.");
        ui.checkbox(&mut fs.open_properties, "Open Properties")
            .on_hover_text("Open the Properties panel for the matched objects.");
    });
    if let Some(n) = fs.last {
        ui.label(if fs.scope == Scope::Document {
            format!("{n} matching object{}", if n == 1 { "" } else { "s" })
        } else {
            format!(
                "{n} matching object{} in {} document{}",
                if n == 1 { "" } else { "s" },
                fs.last_docs,
                if fs.last_docs == 1 { "" } else { "s" }
            )
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Apply").clicked() {
            reply = Reply::Apply;
        }
        if ui.button("OK").clicked() {
            reply = Reply::Ok;
        }
        if ui.button("Cancel").clicked() {
            reply = Reply::Cancel;
        }
    });
    // Enter = the default button (OK), Esc = Cancel (UX baseline)
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        reply = Reply::Ok;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        reply = Reply::Cancel;
    }
    reply
}

/// Candidates of a board for Find Similar / Filter: what a selection frame picks, pads of parts and polygon pours,
/// limited by the Selection Filter. `pour_layer` = only the pours of this layer (Find Similar: the active layer,
/// P-env-0124); `None` = pours of every layer.
pub fn board_candidates(
    b: &Board,
    sf: &tr_render::selfilter::SelFilter,
    pour_layer: Option<tr_model::Layer>,
) -> Vec<ObjectId> {
    let huge = |k: i64| tr_model::units::Point::new(k, k);
    let area = tr_model::units::Rect::new(huge(-(1 << 50)), huge(1 << 50));
    let mut cand = tr_render::board_pick::in_area(b, area, true, &|_| true);
    // pads of parts and polygon pours are candidates too (reference: children except pads are left out)
    for pd in b.pads().iter().filter(|x| x.component.is_some()) {
        cand.push(pd.id.into());
    }
    for pg in b
        .polygons()
        .iter()
        .filter(|pg| pour_layer.is_none_or(|l| pg.layer == l))
    {
        cand.push(pg.id.into());
    }
    cand.retain(|id| sf.allows_board(b, *id));
    cand.dedup();
    cand
}

/// Candidates of a sheet: its top-level objects, or – `texts` – the designators / parameters of every part (a
/// part's own text was the reference), limited by the Selection Filter.
pub fn sheet_candidates(
    sheet: &Sheet,
    sf: &tr_render::selfilter::SelFilter,
    texts: bool,
) -> Vec<tr_model::sch::SchId> {
    let huge = |k: i64| tr_model::units::Point::new(k, k);
    let area = tr_model::units::Rect::new(huge(-(1 << 50)), huge(1 << 50));
    let mut cand: Vec<tr_model::sch::SchId> = if texts {
        sheet
            .live()
            .filter(|o| {
                o.owner.is_some()
                    && matches!(o.kind, SchKind::Designator | SchKind::Parameter)
                    && sheet.child_visible(o)
            })
            .map(|o| o.id)
            .collect()
    } else {
        tr_render::pick::in_area(sheet, area, true)
    };
    cand.retain(|id| sheet.get(*id).is_some_and(|o| sf.allows_sheet(sheet, o)));
    cand
}

impl crate::TracetiumApp {
    /// The documents a Find Similar search with this window looks at (Q-097): the reference's document first.
    pub fn find_similar_docs(&mut self, fs: &FindSimilar) -> Vec<String> {
        let tabs = self.open_document_tabs();
        let Some(p) = self.project.as_mut() else {
            return Vec::new();
        };
        let mut docs = vec![fs.doc.clone()];
        let mut add = |d: String| {
            if !docs.contains(&d) {
                docs.push(d);
            }
        };
        let sheet_doc = |p: &crate::project::OpenProject, d: &str| {
            !d.contains('|') && p.kind(d) == tr_model::sch::DocKind::Schematic
        };
        match (fs.flavor, fs.scope) {
            (_, Scope::Document) => {}
            (DocFlavor::Sheet, Scope::OpenDocuments) => {
                for d in tabs.into_iter().filter(|d| sheet_doc(p, d)) {
                    add(d);
                }
            }
            (DocFlavor::Sheet, Scope::ProjectDocuments) => {
                let all: Vec<String> = p
                    .project
                    .documents
                    .iter()
                    .filter(|d| d.kind == tr_model::sch::DocKind::Schematic)
                    .map(|d| d.path.clone())
                    .collect();
                for d in all {
                    add(d);
                }
            }
            (DocFlavor::LibSymbol, Scope::Library) => {
                if let Some((lib, _)) = crate::project::lib_component_key(&fs.doc) {
                    let lib = lib.to_string();
                    let names: Vec<String> = match p.load_lib(&lib) {
                        Ok(v) => v.iter().map(|c| c.name.clone()).collect(),
                        Err(_) => Vec::new(),
                    };
                    for n in names {
                        add(format!("{lib}|{n}"));
                    }
                }
            }
            (DocFlavor::LibFootprint, Scope::Library) => {
                if let Some((lib, _)) = crate::project::footprint_key(&fs.doc) {
                    let lib = lib.to_string();
                    let names: Vec<String> = match p.load_fplib(&lib) {
                        Ok(v) => v.iter().map(|c| c.name.clone()).collect(),
                        Err(_) => Vec::new(),
                    };
                    for n in names {
                        add(format!("{lib}|{n}"));
                    }
                }
            }
            _ => {}
        }
        docs
    }

    /// Apply the open Find Similar Objects window: match the active rules against the candidates of every document
    /// in the scope, select (Clear Existing off = add to the selection), mask / dim the rest, zoom onto the matches of
    /// the reference's document, write the expression into the Filter panel and open Properties when asked.
    /// Returns the number of matches.
    pub fn find_similar_apply(&mut self) -> usize {
        let Some(fs) = self.find_similar.clone() else {
            return 0;
        };
        let docs = self.find_similar_docs(&fs);
        let n = self.run_matcher(
            &docs,
            fs.board,
            &|cand, _| matches(&fs.attrs, cand),
            Some(fs.reference),
            Matcher {
                zoom: fs.zoom,
                select: fs.select,
                clear_existing: fs.clear_existing,
                filtering: fs.filtering,
                pours_on_active_layer: true,
                part_texts: false,
            },
            "Find Similar Objects",
        );
        let found_docs = self.last_match_docs;
        if let Some(f) = self.find_similar.as_mut() {
            f.last = Some(n);
            f.last_docs = found_docs;
        }
        if fs.create_expression {
            self.filter_panel.expr = fs.expression();
            self.filter_panel.board = fs.board;
            self.filter_panel.error = None;
            self.filter_panel.note = None;
            self.show_panel(crate::Tab::Filter);
        }
        if fs.open_properties && n > 0 {
            self.show_panel(crate::Tab::Properties);
        }
        n
    }

    /// Match `docs` (the first is the active one) with `is_match` over each document's candidates; select / filter /
    /// zoom per `m`. `reference` = the clicked reference object of the first document (its kind of text decides the
    /// sheet candidates). Messages name `what`. Returns the number of matches; `last_match_docs` = documents with
    /// matches.
    pub fn run_matcher(
        &mut self,
        docs: &[String],
        board: bool,
        is_match: &AttrMatch<'_>,
        reference: Option<u64>,
        m: Matcher,
        what: &str,
    ) -> usize {
        let sf = self.sel_filter;
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        let mut total = 0usize;
        let mut with = 0usize;
        let mut matches: Vec<(String, Vec<u64>)> = Vec::new();
        let mut zoom_rect: Option<(tr_model::units::Rect, tr_model::units::Coord)> = None;
        // a part's own text as the reference: the texts of every part are the candidates (every sheet of the scope);
        // a pin of a library symbol (owned by the symbol's root record) is an ordinary object
        let texts = !board
            && reference.is_some_and(|r| {
                docs.first()
                    .and_then(|d| p.sheets.get(d))
                    .and_then(|e| e.as_ref().ok())
                    .and_then(|ed| ed.sheet.get(tr_model::sch::SchId(r as u32)))
                    .is_some_and(|o| {
                        o.owner.is_some()
                            && matches!(o.kind, SchKind::Designator | SchKind::Parameter)
                    })
            });
        for (k, doc) in docs.iter().enumerate() {
            let (found, bb, min_side): (Vec<u64>, tr_model::units::Rect, tr_model::units::Coord) =
                if board {
                    let pour_layer = m.pours_on_active_layer.then(|| {
                        p.layers
                            .get(doc)
                            .and_then(|s| s.current)
                            .unwrap_or(tr_model::Layer::Copper(0))
                    });
                    let Ok(lb) = p.load_board(doc) else {
                        continue;
                    };
                    let b = lb.board();
                    let cands = board_candidates(b, &sf, pour_layer);
                    // what the query language knows about each candidate (net classes, layer names, kinds …)
                    let bf = tr_check::facts::BoardFacts::build_for(b, &cands);
                    let none = tr_model::query::Facts::default();
                    let found: Vec<ObjectId> = cands
                        .into_iter()
                        .filter(|id| {
                            let attrs = board_attrs(b, *id);
                            match bf.index_of(*id) {
                                Some(i) => bf.with_facts(i, |f| is_match(&attrs, f)),
                                None => is_match(&attrs, &none),
                            }
                        })
                        .collect();
                    let mut bb = tr_model::units::Rect::EMPTY;
                    for id in &found {
                        let r = tr_render::board_pick::object_box(b, *id);
                        if !r.is_empty() {
                            bb = if bb.is_empty() { r } else { bb.union(r) };
                        }
                    }
                    if m.select {
                        let sel = p.board_selection.entry(doc.clone()).or_default();
                        if m.clear_existing {
                            *sel = found.clone();
                            p.board_dim_selection.remove(doc);
                        } else {
                            for id in &found {
                                if !sel.contains(id) {
                                    sel.push(*id);
                                }
                            }
                        }
                    }
                    (
                        found.iter().map(|x| x.0).collect(),
                        bb,
                        tr_model::units::mm(1.0),
                    )
                } else {
                    if p.load(doc).is_err() {
                        continue;
                    }
                    let Some(Ok(ed)) = p.sheets.get(doc) else {
                        continue;
                    };
                    let sheet = &ed.sheet;
                    let none = tr_model::query::Facts::default();
                    let mut cand = sheet_candidates(sheet, &sf, texts);
                    if m.part_texts && !texts {
                        cand.extend(sheet_candidates(sheet, &sf, true));
                    }
                    let found: Vec<tr_model::sch::SchId> = cand
                        .into_iter()
                        .filter(|id| {
                            sheet
                                .get(*id)
                                .is_some_and(|o| is_match(&sheet_attrs(sheet, o), &none))
                        })
                        .collect();
                    let mut bb = tr_model::units::Rect::EMPTY;
                    for id in &found {
                        let r = tr_render::pick::object_box(sheet, *id);
                        if !r.is_empty() {
                            bb = if bb.is_empty() { r } else { bb.union(r) };
                        }
                    }
                    if m.select {
                        let sel = p.selection.entry(doc.clone()).or_default();
                        if m.clear_existing {
                            *sel = found.clone();
                        } else {
                            for id in &found {
                                if !sel.contains(id) {
                                    sel.push(*id);
                                }
                            }
                        }
                    }
                    (
                        found.iter().map(|x| x.0 as u64).collect(),
                        bb,
                        tr_model::units::mil(200.0),
                    )
                };
            total += found.len();
            if !found.is_empty() {
                with += 1;
            }
            matches.push((doc.clone(), found.clone()));
            match m.filtering {
                Filtering::Normal => {
                    p.result_filter.remove(doc);
                }
                mode => {
                    p.result_filter.insert(
                        doc.clone(),
                        ResultFilter {
                            mode,
                            ids: found.into_iter().collect(),
                        },
                    );
                }
            }
            if k == 0 && !bb.is_empty() {
                zoom_rect = Some((bb, min_side));
            }
        }
        if let (true, Some((bbox, min_side)), Some(ctx), Some(doc)) =
            (m.zoom, zoom_rect, &self.egui_ctx, docs.first())
        {
            // the matches fill the view (a margin of a tenth, at least half the minimum side)
            let zoom = bbox.inflate((bbox.width().max(bbox.height()) / 10).max(min_side / 2));
            ctx.memory_mut(|mem| {
                mem.data.insert_temp(
                    egui::Id::new(("zoom_request", doc.as_str())),
                    [zoom.min.x, zoom.min.y, zoom.max.x, zoom.max.y],
                )
            });
        }
        self.post_filter = None;
        self.last_match_docs = with;
        self.last_matches = matches;
        let s = if total == 1 { "" } else { "s" };
        self.messages.push(match docs {
            [one] => format!("{what}: {total} matching object{s} in {one}"),
            _ => format!(
                "{what}: {total} matching object{s} in {with} of {} documents",
                docs.len()
            ),
        });
        total
    }

    /// Filter panel › Apply Filter on the active document (Q-097). Returns the number of matches (None = the
    /// expression has an error, shown in the panel).
    pub fn filter_panel_apply(&mut self) -> Option<usize> {
        let doc = self.active_doc.clone()?;
        let board = self
            .project
            .as_ref()
            .is_some_and(|p| matches!(p.boards.get(&doc), Some(Ok(_))));
        let e = match parse_expr(&self.filter_panel.expr) {
            Ok(e) => e,
            Err(why) => {
                self.filter_panel.error = Some(format!("Expression: {why}"));
                self.filter_panel.note = None;
                return None;
            }
        };
        self.filter_panel.error = None;
        // Q-124: a keyword nobody knows is most likely a typing error – said, and the term matches nothing
        let unknown = unknown_keywords(&e, !board);
        self.filter_panel.note = (!unknown.is_empty()).then(|| {
            let words: Vec<String> = unknown
                .iter()
                .map(|(n, s)| match s {
                    Some(s) => format!("{n} (did you mean {s}?)"),
                    None => n.clone(),
                })
                .collect();
            format!(
                "Unknown keyword{}: {} – not evaluated",
                if words.len() == 1 { "" } else { "s" },
                words.join(", ")
            )
        });
        self.filter_panel.remember(board);
        let f = self.filter_panel.clone();
        let n = self.run_matcher(
            &[doc],
            board,
            &|cand, facts| eval_expr(&e, cand, facts, !board),
            None,
            Matcher {
                zoom: f.zoom,
                select: f.select,
                clear_existing: f.clear_existing,
                filtering: f.filtering,
                pours_on_active_layer: false,
                part_texts: !board && asks_part_texts(&f.expr),
            },
            "Filter",
        );
        self.filter_panel.last = Some(n);
        Some(n)
    }

    /// Shift+C / right-click › Clear Filter (Q-097): end the masked / dimmed result of `doc`.
    pub fn clear_result_filter(&mut self, doc: &str) -> bool {
        let gone = self
            .project
            .as_mut()
            .is_some_and(|p| p.result_filter.remove(doc).is_some());
        if gone {
            self.messages
                .push(format!("Clear Filter: {doc} shows every object again"));
        }
        gone
    }

    /// The Find Similar Objects window (shown while `find_similar` is set).
    pub fn find_similar_window(&mut self, ctx: &egui::Context) {
        let Some(mut fs) = self.find_similar.take() else {
            return;
        };
        let mut open = true;
        let mut reply = Reply::None;
        crate::dialog_window(ctx, "Find Similar Objects")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                reply = body(ui, &mut fs);
            });
        self.find_similar = Some(fs);
        match reply {
            Reply::Apply => {
                self.find_similar_apply();
            }
            Reply::Ok => {
                self.find_similar_apply();
                self.find_similar = None;
            }
            Reply::Cancel => self.find_similar = None,
            Reply::None => {}
        }
        if !open {
            self.find_similar = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard("C*", "C12"));
        assert!(wildcard("c*", "C12"));
        assert!(!wildcard("C*", "R1"));
        assert!(wildcard("*", ""));
        assert!(wildcard("R?", "R1"));
        assert!(!wildcard("R?", "R10"));
        assert!(wildcard("*k*", "10k 1%"));
        assert!(wildcard("GND", "gnd"));
        assert!(!wildcard("GND", "AGND"));
        assert!(wildcard("a*b*c", "axxbyyc"));
        assert!(!wildcard("a*b*c", "axxbyy"));
    }

    #[test]
    fn expressions_are_written_and_read_back() {
        let mut fs = FindSimilar::new(
            "x",
            true,
            1,
            "Track".into(),
            vec![
                (KIND.into(), "Track".into()),
                ("Net".into(), "GND".into()),
                ("Hole Size".into(), "0.8mm".into()),
            ],
        );
        assert_eq!(fs.expression(), "(ObjectKind = 'Track')");
        fs.set_rule(KIND, Rule::Any);
        assert_eq!(fs.expression(), "All");
        fs.set_rule(KIND, Rule::Same);
        fs.set_rule("Net", Rule::Different);
        fs.attrs[1].pattern = "G*".into();
        fs.set_rule("Hole Size", Rule::Same);
        fs.attrs[2].pattern = "O'Brien".into();
        let e = fs.expression();
        assert_eq!(
            e,
            "(ObjectKind = 'Track') And Not (Net Like 'G*') And (HoleSize = 'O''Brien')"
        );
        let x = parse_expr(&e).unwrap();
        let cand = |net: &str, hole: &str| {
            vec![
                (KIND.to_string(), "Track".to_string()),
                ("Net".to_string(), net.to_string()),
                ("Hole Size".to_string(), hole.to_string()),
            ]
        };
        let none = tr_model::query::Facts::default();
        let ev = |x: &Expr, c: &[(String, String)]| eval_expr(x, c, &none, false);
        assert!(ev(&x, &cand("SIG", "O'Brien")));
        assert!(
            !ev(&x, &cand("SIG", "o'brien")),
            "= compares exactly (the query language's string rule)"
        );
        assert!(!ev(&x, &cand("GND", "O'Brien")));
        assert!(!ev(&x, &cand("SIG", "1mm")));
        // the window's matcher and the expression agree
        for c in [
            cand("SIG", "O'Brien"),
            cand("GND", "O'Brien"),
            cand("A", "b"),
        ] {
            assert_eq!(matches(&fs.attrs, &c), ev(&x, &c));
        }
        // Or, nesting, <>, All, errors
        let y = parse_expr("((Net = 'A') Or (Net = 'B')) and (ObjectKind <> 'Via')").unwrap();
        assert!(ev(&y, &cand("B", "")));
        assert!(!ev(&y, &cand("C", "")));
        assert!(ev(&parse_expr("all").unwrap(), &cand("C", "")));
        assert!(parse_expr("").is_err());
        assert!(parse_expr("(Net = 'A'").is_err());
        assert!(parse_expr("(Net = 'A) ").is_err());
        assert!(parse_expr("(Net = 'A') (Net = 'B')").is_err());
        assert!(parse_expr("(Net # 'A')").is_err());
        // the reference grammar: a comparison needs no brackets of its own; the error names the column
        assert!(ev(&parse_expr("Net = 'A'").unwrap(), &cand("A", "")));
        assert!(parse_expr("(Net = 'A'").unwrap_err().starts_with("column "));
        // an attribute the object does not have cannot be evaluated: neither = nor <> matches (three-valued)
        assert!(!ev(&parse_expr("(Width = '1mm')").unwrap(), &cand("A", "")));
        assert!(!ev(
            &parse_expr("(Width <> '1mm')").unwrap(),
            &cand("A", "")
        ));
    }

    #[test]
    fn reference_query_language_over_attributes_and_facts() {
        // Q-124: lengths compare with their units, functions of the query language, board facts, sheet Is<Kind>
        let none = tr_model::query::Facts::default();
        let track = vec![
            (KIND.to_string(), "Track".to_string()),
            ("Net".to_string(), "GND".to_string()),
            ("Width".to_string(), "0.254mm".to_string()),
        ];
        let ev = |q: &str, f: &tr_model::query::Facts, sheet: bool| {
            eval_expr(&parse_expr(q).unwrap(), &track, f, sheet)
        };
        assert!(ev("(Width = '10mil')", &none, false), "0.254 mm = 10 mil");
        assert!(ev("AsMM(Width) > 0.2", &none, false));
        assert!(ev("AsMils(Width) Between 9 And 11", &none, false));
        assert!(!ev("(Width = '0.3mm')", &none, false));
        assert!(ev(
            "(Net Like 'g*') And Not (ObjectKind = 'Via')",
            &none,
            false
        ));
        assert!(ev("Length(Net) = 3", &none, false));
        // keyword names in any case, the attribute name with or without spaces
        assert!(ev("(objectkind = 'Track') && (NET = 'GND')", &none, false));
        // what the query language knows from the board's facts
        let facts = tr_model::query::Facts {
            net: Some("GND"),
            kind: Some("Track"),
            layer: Some(tr_model::Layer::Copper(0)),
            copper_count: Some(2),
            ..Default::default()
        };
        assert!(ev("IsTrack And InNet('GND')", &facts, false));
        assert!(!ev("IsVia Or InNet('SIG')", &facts, false));
        assert!(ev("OnTopLayer", &facts, false));
        assert!(!ev("IsTrack", &none, false), "nothing known: not evaluated");
        // a via's Diameter and an arc's Radius are written as the reference keywords
        assert_eq!(keyword("Diameter"), "ViaDiameter");
        assert_eq!(keyword("Radius"), "ArcRadius");
        assert_eq!(keyword(KIND), "ObjectKind");
        assert_eq!(keyword("Text Height"), "TextHeight");
        let via = vec![
            (KIND.to_string(), "Via".to_string()),
            ("Diameter".to_string(), "0.6mm".to_string()),
        ];
        assert!(eval_expr(
            &parse_expr("(ViaDiameter = '0.6mm')").unwrap(),
            &via,
            &none,
            false
        ));
        // a sheet: Is<Kind> asks the Object Kind
        let wire = vec![(KIND.to_string(), "Wire".to_string())];
        let label = vec![(KIND.to_string(), "Net Label".to_string())];
        let sev =
            |q: &str, c: &[(String, String)]| eval_expr(&parse_expr(q).unwrap(), c, &none, true);
        assert!(sev("IsWire", &wire));
        assert!(!sev("IsWire", &label));
        assert!(sev("IsNetLabel", &label));
        // unknown keywords are reported (with a suggestion), attributes and sheet Is<Kind> are not
        let e = parse_expr("(Widht = '1mm') And (HoleSize = '1mm') And IsNetLabel").unwrap();
        let u = unknown_keywords(&e, true);
        assert_eq!(u, vec![("widht".to_string(), Some("width"))]);
        let u = unknown_keywords(&e, false);
        assert_eq!(u.len(), 2, "IsNetLabel is no PCB keyword: {u:?}");
        assert!(ATTR_KEYWORDS.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn helper_history_and_insert() {
        let a = helper_keywords(HelperCategory::Attributes, "");
        assert!(a.contains(&"ObjectKind".to_string()));
        assert_eq!(a.len(), ATTR_KEYWORDS.len());
        let s = helper_keywords(HelperCategory::Attributes, "*size*");
        assert_eq!(s, vec!["HoleSize", "SizeX", "SizeY"]);
        let p = helper_keywords(HelperCategory::PcbFunctions, "innet");
        assert!(p.contains(&"innet".to_string()) && p.contains(&"innetclass".to_string()));
        assert!(!helper_keywords(HelperCategory::PcbFunctions, "").contains(&"net".to_string()));
        assert_eq!(
            helper_keywords(HelperCategory::SystemFunctions, "sq"),
            vec!["Sqr", "Sqrt"]
        );
        let mut e = String::new();
        insert_word(&mut e, "(");
        insert_word(&mut e, "Net");
        insert_word(&mut e, "=");
        insert_word(&mut e, "'GND'");
        insert_word(&mut e, ")");
        assert_eq!(e, "(Net = 'GND')");
        let mut f = FilterPanel::default();
        for q in ["A", "B", "A", " "] {
            f.expr = q.to_string();
            f.remember(true);
        }
        assert_eq!(
            f.history(true),
            ["A", "B"],
            "newest first, no doubles, no empty"
        );
        assert!(
            f.history(false).is_empty(),
            "the schematic domain has its own"
        );
        for k in 0..40 {
            f.expr = format!("X{k}");
            f.remember(false);
        }
        assert_eq!(f.history(false).len(), HISTORY_MAX);
        assert_eq!(f.history(false)[0], "X39");
    }

    #[test]
    fn flavors_and_scopes() {
        assert_eq!(DocFlavor::of("Top.SchDoc", false), DocFlavor::Sheet);
        assert_eq!(DocFlavor::of("A.SchLib|RES", false), DocFlavor::LibSymbol);
        assert_eq!(DocFlavor::of("Demo.PcbDoc", true), DocFlavor::Board);
        assert_eq!(
            DocFlavor::of("A.PcbLib|R0603", true),
            DocFlavor::LibFootprint
        );
        assert_eq!(DocFlavor::Sheet.scopes().len(), 3);
        assert_eq!(
            DocFlavor::LibSymbol.scopes()[1],
            ("All Components", Scope::Library)
        );
        assert!(DocFlavor::Board.scopes().is_empty());
        let r = ResultFilter {
            mode: Filtering::Dim,
            ids: Default::default(),
        };
        assert_eq!(r.veil(0.8, 0.5), 0.5);
    }

    #[test]
    fn rules() {
        let fs = FindSimilar::new(
            "x",
            true,
            1,
            "Track".into(),
            vec![
                (KIND.into(), "Track".into()),
                ("Net".into(), "GND".into()),
                ("Width".into(), "0.254mm".into()),
            ],
        );
        assert_eq!(fs.attrs[0].rule, Rule::Same);
        assert_eq!(fs.attrs[1].rule, Rule::Any);
        let track = |net: &str, w: &str| {
            vec![
                (KIND.to_string(), "Track".to_string()),
                ("Net".to_string(), net.to_string()),
                ("Width".to_string(), w.to_string()),
            ]
        };
        let via = vec![(KIND.to_string(), "Via".to_string())];
        assert!(matches(&fs.attrs, &track("SIG", "1mm")));
        assert!(!matches(&fs.attrs, &via));
        let mut fs2 = fs.clone();
        fs2.set_rule("Net", Rule::Same);
        assert!(matches(&fs2.attrs, &track("GND", "1mm")));
        assert!(!matches(&fs2.attrs, &track("SIG", "1mm")));
        fs2.set_rule("Net", Rule::Different);
        assert!(!matches(&fs2.attrs, &track("GND", "1mm")));
        assert!(matches(&fs2.attrs, &track("SIG", "1mm")));
        // edited pattern with a wildcard; the reference value stays
        fs2.attrs[1].pattern = "S*".into();
        fs2.set_rule("Net", Rule::Same);
        assert!(matches(&fs2.attrs, &track("SIG", "1mm")));
        assert_eq!(fs2.attrs[1].value, "GND");
        assert!(!fs2.set_rule("Missing", Rule::Same));
    }
}
