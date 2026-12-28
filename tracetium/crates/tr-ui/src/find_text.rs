//! Edit › Find Text… (Ctrl+F, QUEUE Q-408): find text on the schematic sheets. The window takes the text, the scope
//! (the document in front or every sheet of the project) and the options Match Case, Whole Words, Wildcards (`*` = any
//! characters, `?` = one character) and Hidden Text. Every match becomes a Messages row (source Find) that jumps to
//! its object; the first jump goes to the document in front when it has a match. F3 / Shift+F3 walk the matches.
//!
//! Searched is the text as the sheet draws it: a free text that is a special string (`=Title`) by its value (a
//! parameter `=Value` as written, the way it is drawn), an object mention by its name, a designator with its part
//! suffix, an overlined name (`R\S\T\`) with and without its bars. Hidden texts are searched only with Hidden Text on
//! – without a visible match the result says how many hidden ones there are. The texts of another part or display
//! mode of a component are not on the sheet and never match.

use crate::messages::{self, Message, Target};
use tr_model::sch::{DocKind, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, to_mm, Point, Rect};
use tr_render::pick;
use tr_render::sheet::with_system_texts;

/// Most rows one search lists in Messages; the rest is counted in a row of its own.
pub const MAX_ROWS: usize = 1000;
/// Characters of a long text a row shows around the match.
const EXCERPT: usize = 80;

/// Smallest side of the area a jump frames (mil).
const SHOWN_MIL: f64 = 500.0;

/// Which sheets are searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    /// The sheet (or library symbol) in front.
    Document,
    /// Every schematic sheet of the project.
    #[default]
    Project,
}

/// What to find.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Query {
    pub text: String,
    pub scope: Scope,
    pub match_case: bool,
    pub whole_words: bool,
    pub wildcards: bool,
    pub hidden: bool,
}

/// One text of a sheet that matches.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Hit {
    /// Kind of the text with its owner, e.g. `Designator`, `Pin 1 of U1`.
    pub what: String,
    /// The text, one line, shortened around the match.
    pub text: String,
    pub hidden: bool,
    pub at: Point,
    /// Where the jump goes; None = the text has no place on the sheet (a hidden document parameter).
    pub place: Option<(Vec<SchId>, Rect)>,
}

/// The window and the last search (session only).
#[derive(Clone, Debug, Default)]
pub struct FindText {
    pub open: bool,
    pub query: Query,
    /// Give the text field the keyboard with its text selected (once).
    focus: bool,
    last: Option<Last>,
}

impl FindText {
    /// The project of the last search is gone: its matches are too, the query stays.
    pub(crate) fn forget_results(&mut self) {
        self.last = None;
    }
}

/// The last search: what was asked, of which state of the documents, and its block of Messages lines.
#[derive(Clone, Debug)]
struct Last {
    query: Query,
    docs: Vec<(String, u64)>,
    /// Line of the block's header and its text (another text there = the lines were replaced since).
    line: usize,
    header: String,
    /// Lines of the block, header included.
    len: usize,
    /// Matches found, listed or not.
    found: usize,
    /// The result for the window.
    status: String,
}

impl Last {
    fn alive(&self, lines: &[String]) -> bool {
        lines.get(self.line) == Some(&self.header)
    }
    fn holds(&self, line: usize) -> bool {
        line > self.line && line < self.line + self.len
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// One item of a search pattern.
#[derive(PartialEq)]
enum Item {
    Char(char),
    /// `?`
    One,
    /// `*`
    Any,
}

fn fold(q: &Query, c: char) -> char {
    if q.match_case {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn pattern(q: &Query) -> Vec<Item> {
    q.text
        .chars()
        .map(|c| match c {
            '*' if q.wildcards => Item::Any,
            '?' if q.wildcards => Item::One,
            c => Item::Char(fold(q, c)),
        })
        .collect()
}

/// May a match start or end before character `i`: always, or with Whole Words at the limit of a word (or outside of
/// any word)?
fn limit(q: &Query, text: &[char], i: usize) -> bool {
    !q.whole_words || i == 0 || i == text.len() || !(is_word(text[i - 1]) && is_word(text[i]))
}

/// `on[k]` = the first `k` items of `pat` match a run that ends here: `*` also matches nothing.
fn open_stars(pat: &[Item], on: &mut [bool]) {
    for k in 0..pat.len() {
        if on[k] && pat[k] == Item::Any {
            on[k + 1] = true;
        }
    }
}

/// `on` after the next character `c` of the text (folded).
fn advance(pat: &[Item], on: &mut [bool], c: char) {
    for k in (0..pat.len()).rev() {
        on[k + 1] = match pat[k] {
            Item::Char(p) => on[k] && p == c,
            Item::One => on[k],
            Item::Any => on[k + 1],
        };
    }
}

/// Index after the first match of `q` in `text` (characters), None = no match. A pattern with wildcards matches
/// anywhere in the text, like plain text does; Whole Words wants a word limit at both ends of the match.
pub fn find(q: &Query, text: &[char]) -> Option<usize> {
    let pat = pattern(q);
    if pat.is_empty() {
        return None;
    }
    // one pass over the text
    let mut on = vec![false; pat.len() + 1];
    for i in 0..=text.len() {
        on[0] = limit(q, text, i);
        open_stars(&pat, &mut on);
        if on[pat.len()] && limit(q, text, i) {
            return Some(i);
        }
        let Some(c) = text.get(i) else {
            break;
        };
        advance(&pat, &mut on, fold(q, *c));
    }
    None
}

/// Every match of `q` in `text` that holds a character, from left to right without overlaps: each starts as early
/// and ends as late as it can (`*` takes all it can get). What Replace Text replaces.
pub fn spans(q: &Query, text: &[char]) -> Vec<std::ops::Range<usize>> {
    let pat = pattern(q);
    let mut found = Vec::new();
    if find(q, text).is_none() {
        return found;
    }
    let mut from = 0;
    while from < text.len() {
        let mut end = from;
        if limit(q, text, from) {
            let mut on = vec![false; pat.len() + 1];
            on[0] = true;
            for i in from..=text.len() {
                open_stars(&pat, &mut on);
                if on[pat.len()] && limit(q, text, i) {
                    end = i;
                }
                let Some(c) = text.get(i) else {
                    break;
                };
                advance(&pat, &mut on, fold(q, *c));
                on[0] = false;
                if !on.contains(&true) {
                    break;
                }
            }
        }
        if end > from {
            found.push(from..end);
        }
        from = end.max(from + 1);
    }
    found
}

/// The matching text in one line, cut to [`EXCERPT`] characters that hold the end of the match; None = no match.
pub(crate) fn matched(q: &Query, text: &str) -> Option<String> {
    let line = text.replace("~1", " ").replace(['\r', '\n'], " ");
    let mut chars: Vec<char> = line.chars().collect();
    let end = find(q, &chars).or_else(|| {
        // overlined characters carry a backslash
        if !chars.contains(&'\\') {
            return None;
        }
        chars.retain(|c| *c != '\\');
        find(q, &chars)
    })?;
    if chars.len() <= EXCERPT {
        return Some(chars.into_iter().collect());
    }
    let from = end.saturating_sub(EXCERPT / 2).min(chars.len() - EXCERPT);
    let to = from + EXCERPT;
    let mut s: String = chars[from..to].iter().collect();
    if from > 0 {
        s.insert(0, '…');
    }
    if to < chars.len() {
        s.push('…');
    }
    Some(s)
}

/// The texts of one object as (kind, text, hidden).
pub(crate) fn texts(sheet: &Sheet, o: &SchObject) -> Vec<(String, String, bool)> {
    use tr_render::harness::{CONNECTOR_TYPE, ENTRY};
    let kind = crate::sheet_props::object_kind_name(o);
    let one = |what: String, text: &str, hidden: bool| vec![(what, text.to_string(), hidden)];
    match o.kind {
        SchKind::Label | SchKind::SheetName | SchKind::SheetFileName => {
            let what = match o.kind {
                SchKind::SheetName => "Sheet Name".into(),
                SchKind::SheetFileName => "Sheet File Name".into(),
                _ => kind,
            };
            let shown = tr_render::sheet::special_string(sheet, &o.text);
            one(what, &tr_render::sheet::mention_text(&shown), o.hidden)
        }
        SchKind::TextFrame => one(kind, &tr_render::sheet::mention_text(&o.text), o.hidden),
        SchKind::Designator => one(kind, &sheet.designator_shown(o), o.hidden),
        SchKind::Parameter => one(
            format!("Parameter {}", o.name),
            &sheet.designator_shown(o),
            o.hidden,
        ),
        SchKind::NetLabel | SchKind::PowerPort => one(kind, &o.text, o.hidden),
        SchKind::Port | SchKind::SheetEntry => one(kind, &o.name, o.hidden),
        SchKind::ParameterSet => {
            let drawn = tr_render::directive::look(sheet, o).label.is_some();
            one(kind, &o.name, o.hidden || !drawn)
        }
        SchKind::Pin => vec![
            (
                "Pin Designator".into(),
                o.text.clone(),
                o.hidden || !o.show_designator,
            ),
            (
                format!("Pin {} Name", o.text),
                o.name.clone(),
                o.hidden || !o.show_name,
            ),
        ],
        SchKind::Other(ENTRY) => one("Harness Entry".into(), &o.name, o.hidden),
        SchKind::Other(CONNECTOR_TYPE) => one("Harness Type".into(), &o.text, o.hidden),
        _ => Vec::new(),
    }
}

/// The component `o` belongs to, by its designator (` of U1`).
fn of_part(sheet: &Sheet, o: &SchObject) -> String {
    if o.kind == SchKind::Designator {
        return String::new();
    }
    o.owner
        .and_then(|w| sheet.get(w))
        .filter(|w| w.kind == SchKind::Component)
        .and_then(|w| sheet.children(w.id).find(|c| c.kind == SchKind::Designator))
        .map(|d| format!(" of {}", sheet.designator_shown(d)))
        .unwrap_or_default()
}

/// What a jump to `o` selects and shows. A visible text of a part selects itself, a pin its part (in a symbol of a
/// library: the pin), like a click on it does.
fn place(sheet: &Sheet, o: &SchObject, hidden: bool) -> Option<(Vec<SchId>, Rect)> {
    let owner = o.owner.and_then(|w| sheet.get(w));
    if hidden && o.kind == SchKind::Parameter {
        // a hidden parameter is shown by its part; one of the document has no place
        let w = owner.filter(|w| !w.kind.is_non_graphical())?;
        let r = pick::object_box(sheet, w.id);
        return Some((vec![pick::top_level(sheet, w)], r));
    }
    let own = matches!(
        o.kind,
        SchKind::Designator
            | SchKind::Parameter
            | SchKind::SheetName
            | SchKind::SheetFileName
            | SchKind::SheetEntry
    ) || (o.owner.is_some() && o.owner == pick::lib_root(sheet));
    let id = if own && !hidden {
        o.id
    } else {
        pick::top_level(sheet, o)
    };
    // the graphics of a sheet template cannot be selected
    let ids = match sheet.get(id) {
        Some(x) if !x.kind.is_non_graphical() => vec![id],
        _ => Vec::new(),
    };
    let r = pick::extent_box(sheet, o).unwrap_or_else(|| pick::own_box(o));
    Some((ids, r))
}

/// The match of a text `what` of `o`.
pub(crate) fn hit(sheet: &Sheet, o: &SchObject, what: String, text: String, hidden: bool) -> Hit {
    Hit {
        what: format!("{what}{}", of_part(sheet, o)),
        text,
        hidden,
        at: pick::sheet_entry_point(sheet, o)
            .filter(|_| o.kind == SchKind::SheetEntry)
            .unwrap_or(o.location),
        place: place(sheet, o, hidden),
    }
}

/// Every matching text of `sheet`, from the top of the sheet down and from left to right; hidden texts included
/// (marked), whatever [`Query::hidden`] says.
pub fn find_in_sheet(sheet: &Sheet, q: &Query) -> Vec<Hit> {
    let mut hits = Vec::new();
    for o in sheet.live() {
        if o.kind.is_non_graphical() || !sheet.child_visible(o) {
            continue;
        }
        for (what, text, hidden) in texts(sheet, o) {
            let Some(text) = matched(q, &text) else {
                continue;
            };
            hits.push(hit(sheet, o, what, text, hidden));
        }
    }
    // the second record list (harness connectors): drawn, but not selectable
    for o in sheet.additional.iter().filter(|o| !o.deleted) {
        for (what, text, hidden) in texts(sheet, o) {
            let Some(text) = matched(q, &text) else {
                continue;
            };
            let at = match tr_render::harness::owner(sheet, o) {
                Some(c) if o.kind == SchKind::Other(tr_render::harness::ENTRY) => {
                    let d = tr_render::harness::entry_distance_mil(o);
                    tr_render::harness::Frame::of(c).entry(d).text_at
                }
                _ => o.location,
            };
            hits.push(Hit {
                what,
                text,
                hidden,
                at,
                place: Some((Vec::new(), Rect::new(at, at))),
            });
        }
    }
    hits.sort_by_key(|h| (std::cmp::Reverse(h.at.y), h.at.x));
    hits
}

/// Does a text of `sheet` hold an object mention?
fn has_mentions(sheet: &Sheet) -> bool {
    sheet.live().any(|o| o.text.contains("@{\"Id\""))
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `r` grown about its centre to at least [`SHOWN_MIL`] a side: the jump fills a third of the view with it, and a short
/// text alone would leave nothing around it to tell where on the sheet it is.
pub(crate) fn with_surroundings(r: Rect) -> Rect {
    let side = mil(SHOWN_MIL);
    let (c, w, h) = (r.center(), r.width().max(side), r.height().max(side));
    Rect::new(
        Point::new(c.x - w / 2, c.y - h / 2),
        Point::new(c.x + w / 2, c.y + h / 2),
    )
}

/// The Messages row of a match.
fn row(doc: &str, h: Hit) -> Message {
    let quoted = format!("\"{}\"", h.text);
    row_of(doc, &quoted, h)
}

/// [`row`] that starts with `what` in place of the quoted text.
pub(crate) fn row_of(doc: &str, what: &str, h: Hit) -> Message {
    let hidden = if h.hidden { " (hidden)" } else { "" };
    // the text first: a narrow panel shows only the start of the row
    let head = format!("[Info] {what} – {}{hidden} in {doc}", h.what);
    match h.place {
        Some((objects, bbox)) => Message::at(
            format!("{head} at ({:.3}, {:.3}) mm", to_mm(h.at.x), to_mm(h.at.y)),
            Target::Sheet {
                doc: doc.to_string(),
                objects,
                bbox: with_surroundings(bbox),
            },
        ),
        None => Message::plain(head),
    }
}

/// Why Find Text cannot run now.
pub const NO_SHEET: &str = "Open a project with a schematic sheet first.";

impl crate::TracetiumApp {
    /// The document in front when Find Text can search it (a sheet, a library symbol).
    pub(crate) fn find_text_front(&self) -> Option<String> {
        let d = self.active_doc.clone()?;
        let p = self.project.as_ref()?;
        matches!(p.sheets.get(&d), Some(Ok(_))).then_some(d)
    }

    /// The documents a search in `scope` looks at.
    pub(crate) fn find_text_docs(&self, scope: Scope) -> Vec<String> {
        match (scope, &self.project) {
            (Scope::Document, _) => self.find_text_front().into_iter().collect(),
            (Scope::Project, Some(p)) => p
                .project
                .documents
                .iter()
                .filter(|d| d.kind == DocKind::Schematic)
                .map(|d| d.path.clone())
                .collect(),
            (Scope::Project, None) => Vec::new(),
        }
    }

    /// Is there a sheet to search?
    pub fn find_text_ready(&self) -> bool {
        self.find_text_front().is_some() || !self.find_text_docs(Scope::Project).is_empty()
    }

    /// Edit › Find Text… / Ctrl+F: show the window (in front already: its text is selected again).
    pub fn find_text_open(&mut self) {
        if !self.find_text_ready() {
            self.messages.push(format!("Find Text: {NO_SHEET}"));
            return;
        }
        self.replace_text_close(); // one window with a text to find at a time
        self.find_text.open = true;
        self.find_text.focus = true;
    }

    /// The documents of `docs` with the revision that is loaded (a later edit makes the last search out of date).
    fn find_text_state(&self, docs: Vec<String>) -> Vec<(String, u64)> {
        let sheets = self.project.as_ref().map(|p| &p.sheets);
        docs.into_iter()
            .map(|d| {
                let r = match sheets.and_then(|s| s.get(&d)) {
                    Some(Ok(e)) => e.revision,
                    _ => 0,
                };
                (d, r)
            })
            .collect()
    }

    /// Object mentions show names of the compiled project; opening a sheet that has some sets them, a sheet of `docs`
    /// that was not opened yet needs them here (and an edit since then may have renamed what they name).
    pub(crate) fn find_text_mentions(&mut self, docs: &[String]) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut mentions = false;
        for d in docs {
            mentions |= p.load(d).is_ok_and(has_mentions);
        }
        if mentions {
            tr_render::sheet::set_mentions(p.mention_names());
        }
    }

    /// Is (the document in front, any sheet of the project) there to search?
    pub(crate) fn find_text_scopes(&self) -> (bool, bool) {
        (
            self.find_text_front().is_some(),
            !self.find_text_docs(Scope::Project).is_empty(),
        )
    }

    /// Search: the matches become rows at the end of Messages (the rows of the last search go) and the view goes to
    /// the first one. Returns the number of matches.
    pub fn find_text_run(&mut self) -> usize {
        let q = self.find_text.query.clone();
        if q.text.is_empty() {
            return 0;
        }
        let front = self.active_doc.clone();
        let docs = self.find_text_docs(q.scope);
        self.find_text_mentions(&docs);
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        let mut rows = Vec::new();
        let (mut found, mut unseen, mut sheets) = (0, 0, 0);
        let mut first = None;
        let mut errors = Vec::new();
        for d in &docs {
            let texts = p.system_texts(d, self.variant.as_deref());
            let sheet = match p.load(d) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(Message::plain(format!("[Warning] not searched: {e}")));
                    continue;
                }
            };
            let (hits, skipped): (Vec<Hit>, Vec<Hit>) =
                with_system_texts(texts, || find_in_sheet(sheet, &q))
                    .into_iter()
                    .partition(|h| q.hidden || !h.hidden);
            unseen += skipped.len();
            sheets += usize::from(!hits.is_empty());
            found += hits.len();
            for h in hits {
                if rows.len() == MAX_ROWS {
                    break;
                }
                if first.is_none() && h.place.is_some() && front.as_ref() == Some(d) {
                    first = Some(rows.len());
                }
                rows.push(row(d, h));
            }
        }
        let first = first.or_else(|| rows.iter().position(|m| m.target.is_some()));
        let scope = match q.scope {
            Scope::Document => docs.first().cloned().unwrap_or_default(),
            Scope::Project => p.project.name.clone(),
        };
        let mut status = match found {
            0 => "Not found".to_string(),
            n => format!(
                "{} in {}",
                plural(n, "match", "matches"),
                plural(sheets, "sheet", "sheets")
            ),
        };
        if unseen > 0 {
            status += &format!(" ({unseen} more in hidden text)");
        }
        if !errors.is_empty() {
            status += &format!(", {} not searched", plural(errors.len(), "sheet", "sheets"));
        }
        let header = format!("Find Text {scope}: \"{}\" – {status}", q.text);
        if found > rows.len() {
            rows.push(Message::plain(format!(
                "[Info] {} more matches are not listed – narrow the search",
                found - rows.len()
            )));
        }
        if let Some(l) = self.find_text.last.take() {
            if l.alive(&self.messages) {
                self.remove_messages(l.line..l.line + l.len);
            }
        }
        let line = self.messages.len();
        let len = 1 + rows.len() + errors.len();
        self.push_message_at(Message::plain(header.clone()));
        for m in rows.into_iter().chain(errors) {
            self.push_message_at(m);
        }
        let docs = self.find_text_state(docs);
        self.find_text.last = Some(Last {
            query: q,
            docs,
            line,
            header,
            len,
            found,
            status,
        });
        self.show_find_rows(line);
        if let Some(i) = first {
            self.message_jump(line + 1 + i);
            self.reveal_message();
        }
        found
    }

    /// Bring the Messages list to the front with the rows of the search in it: a severity chip or a text filter that
    /// hides them is reset, the header is selected.
    pub(crate) fn show_find_rows(&mut self, line: usize) {
        self.show_panel(crate::Tab::Messages);
        let Some(ctx) = &self.egui_ctx else {
            return;
        };
        let mut st = messages::state(ctx);
        if st.tab == messages::PanelTab::CompileLog {
            st.tab = messages::PanelTab::Messages;
        }
        if st.filter != messages::Filter::Only(messages::Severity::Info) {
            st.filter = messages::Filter::All;
        }
        st.query.clear();
        st.selected = Some(line);
        messages::set_state(ctx, st);
    }

    /// Scroll the selected Messages row into view.
    fn reveal_message(&self) {
        if let Some(ctx) = &self.egui_ctx {
            let mut st = messages::state(ctx);
            st.reveal = true;
            messages::set_state(ctx, st);
        }
    }

    /// The last search when it still answers the window's question and its rows are still in Messages.
    fn find_text_current(&self) -> Option<&Last> {
        self.find_text.last.as_ref().filter(|l| {
            l.query == self.find_text.query
                && l.alive(&self.messages)
                && l.docs == self.find_text_state(self.find_text_docs(l.query.scope))
        })
    }

    /// Enter, the window's buttons and F3 in its text field: the next / previous match – a new search when the
    /// question or a searched document changed.
    pub fn find_text_next(&mut self, forward: bool) {
        let Some((line, holds)) = self.find_text_current().map(|l| {
            let sel = self
                .egui_ctx
                .as_ref()
                .and_then(|c| messages::state(c).selected);
            (l.line, sel.is_some_and(|s| l.holds(s)))
        }) else {
            self.find_text_run();
            return;
        };
        if !holds {
            // another row was selected meanwhile: start at the first match again
            if let Some(ctx) = &self.egui_ctx {
                let mut st = messages::state(ctx);
                st.selected = Some(line);
                messages::set_state(ctx, st);
            }
        }
        self.message_step(forward);
    }

    /// The rows F3 / Shift+F3 walk: from a row of the last search its matches, from any other row the findings of
    /// the checks.
    pub(crate) fn find_text_steps(&self, rows: Vec<usize>, selected: Option<usize>) -> Vec<usize> {
        let last = self.find_text.last.as_ref();
        let Some(l) = last.filter(|l| l.alive(&self.messages)) else {
            return rows;
        };
        let inside = selected.is_some_and(|s| s == l.line || l.holds(s));
        let (a, b): (Vec<usize>, Vec<usize>) =
            rows.into_iter().partition(|r| l.holds(*r) == inside);
        if a.is_empty() {
            b
        } else {
            a
        }
    }

    /// Ctrl+F anywhere (no placement tool running); F3 / Shift+F3 while the window's text field has the keyboard.
    pub(crate) fn find_text_keys(&mut self, ctx: &egui::Context) {
        let plain = |i: &egui::InputState| !i.modifiers.shift && !i.modifiers.alt;
        if self.tool.is_none()
            && ctx.input(plain)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            self.find_text_open();
            self.last_shortcut = Some("Ctrl+F".into());
        }
        if self.find_text.open && ctx.memory(|m| m.has_focus(field_id())) {
            for (m, forward, name) in [
                (egui::Modifiers::SHIFT, false, "Shift+F3"),
                (egui::Modifiers::NONE, true, "F3"),
            ] {
                if ctx.input_mut(|i| i.consume_key(m, egui::Key::F3)) {
                    self.find_text_next(forward);
                    self.last_shortcut = Some(name.into());
                }
            }
        }
    }

    /// The Edit menu item.
    pub(crate) fn find_text_menu(&mut self, ui: &mut egui::Ui) {
        let b = ui
            .add_enabled(
                self.find_text_ready(),
                egui::Button::new("Find Text…  Ctrl+F"),
            )
            .on_hover_text("Find text on the sheet in front or on every sheet of the project.")
            .on_disabled_hover_text(NO_SHEET);
        if b.clicked() {
            self.find_text_open();
            ui.close();
        }
    }

    /// The status line of the window: the place among the matches, else the result of the last search.
    fn find_text_status(&self) -> String {
        let Some(l) = self.find_text_current() else {
            return String::new();
        };
        let sel = self
            .egui_ctx
            .as_ref()
            .and_then(|c| messages::state(c).selected);
        match sel {
            Some(s) if l.holds(s) && s - l.line <= l.found.min(MAX_ROWS) => {
                format!("{} of {}", s - l.line, l.status)
            }
            _ => l.status.clone(),
        }
    }

    /// The Find Text window.
    pub(crate) fn find_text_window(&mut self, ui: &mut egui::Ui) {
        if !self.find_text.open {
            return;
        }
        if !self.find_text_ready() {
            self.find_text.open = false; // the project was closed
            return;
        }
        let (front, sheets) = self.find_text_scopes();
        possible_scope(&mut self.find_text.query, front, sheets);
        let mut q = self.find_text.query.clone();
        let status = self.find_text_status();
        let focus = std::mem::take(&mut self.find_text.focus);
        let mut open = true;
        let mut go = None;
        let mut close = false;
        let dlg = crate::prompt_window(ui.ctx(), "Find Text")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    if text_field(ui, "Text to find", field_id(), &mut q.text, focus) {
                        go = Some(true);
                    }
                });
                scope_row(ui, &mut q, front, sheets);
                option_row(ui, &mut q);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!q.text.is_empty(), |ui| {
                        let why = "Type the text to find first.";
                        if ui
                            .button("Find Next")
                            .on_hover_text("Enter or F3; every match is listed in Messages.")
                            .on_disabled_hover_text(why)
                            .clicked()
                        {
                            go = Some(true);
                        }
                        if ui
                            .button("Find Previous")
                            .on_hover_text("Shift+F3")
                            .on_disabled_hover_text(why)
                            .clicked()
                        {
                            go = Some(false);
                        }
                    });
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    ui.label(status);
                });
            });
        if go.is_some() {
            ui.memory_mut(|m| m.request_focus(field_id()));
        }
        // a jump to another tab can put that tab's notice above the window: the window with the keyboard stays in
        // front, so Esc closes it
        if let Some(d) = &dlg {
            if ui.memory(|m| m.has_focus(field_id())) {
                ui.ctx().move_to_top(d.response.layer_id);
            }
        }
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        self.find_text.query = q;
        self.find_text.open = open && !close;
        if let Some(forward) = go {
            self.find_text_next(forward);
        }
    }
}

/// Keep the scope of `q` to what there is to search.
pub(crate) fn possible_scope(q: &mut Query, front: bool, sheets: bool) {
    match q.scope {
        Scope::Document if !front => q.scope = Scope::Project,
        Scope::Project if !sheets => q.scope = Scope::Document,
        _ => {}
    }
}

/// A labelled one-line text; `focus` = give it the keyboard with its text selected. True = Enter in it.
pub(crate) fn text_field(
    ui: &mut egui::Ui,
    label: &str,
    id: egui::Id,
    text: &mut String,
    focus: bool,
) -> bool {
    let label = ui.label(label);
    let r = egui::TextEdit::singleline(text)
        .id(id)
        .desired_width(240.0)
        .show(ui);
    let field = r.response.response.labelled_by(label.id);
    if focus {
        field.request_focus();
        let mut state = r.state;
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        );
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Which sheets are searched.
pub(crate) fn scope_row(ui: &mut egui::Ui, q: &mut Query, front: bool, sheets: bool) {
    ui.horizontal(|ui| {
        ui.label("Scope");
        ui.add_enabled_ui(front, |ui| {
            ui.radio_value(&mut q.scope, Scope::Document, "Current Document")
                .on_disabled_hover_text("The document in front is not a sheet.");
        });
        ui.add_enabled_ui(sheets, |ui| {
            ui.radio_value(&mut q.scope, Scope::Project, "Project Documents")
                .on_disabled_hover_text("The project has no schematic sheet.");
        });
    });
}

/// The options of the comparison.
pub(crate) fn option_row(ui: &mut egui::Ui, q: &mut Query) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut q.match_case, "Match Case")
            .on_hover_text("Tell capital and small letters apart.");
        ui.checkbox(&mut q.whole_words, "Whole Words")
            .on_hover_text("SIG finds SIG and SIG-1, but not SIG_IN or SIGNAL.");
        ui.checkbox(&mut q.wildcards, "Wildcards * ?")
            .on_hover_text("* stands for any characters, ? for one character.");
        ui.checkbox(&mut q.hidden, "Hidden Text")
            .on_hover_text("Also find hidden parameters, pin names and pin numbers.");
    });
}

fn field_id() -> egui::Id {
    egui::Id::new("tr_find_text_field")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str, opts: &str) -> Query {
        Query {
            text: text.into(),
            match_case: opts.contains('c'),
            whole_words: opts.contains('w'),
            wildcards: opts.contains('*'),
            ..Default::default()
        }
    }
    fn hit(text: &str, opts: &str, value: &str) -> bool {
        matched(&q(text, opts), value).is_some()
    }

    #[test]
    fn plain_text_matches_anywhere_and_ignores_case_unless_asked() {
        assert!(hit("sig", "", "LIN_SIGNAL"));
        assert!(!hit("sig", "c", "LIN_SIGNAL"));
        assert!(hit("SIG", "c", "LIN_SIGNAL"));
        assert!(hit("žluť", "", "ŽLUŤOUČKÝ"));
        assert!(!hit("", "", "SIG"), "nothing asked, nothing found");
        assert!(hit("aab", "", "aaab"), "overlapping starts");
        // without Wildcards both characters are themselves: an unannotated designator
        assert!(hit("R?", "", "R?"));
        assert!(!hit("R?", "", "R12"));
        assert!(!hit("A*", "", "AB"));
    }

    #[test]
    fn whole_words_need_a_word_limit_at_both_ends() {
        assert!(hit("SIG", "w", "SIG"));
        assert!(hit("SIG", "w", "the SIG-1 net"));
        assert!(!hit("SIG", "w", "SIG_IN"));
        assert!(!hit("SIG", "w", "SIGNAL"));
        assert!(!hit("SIG", "w", "MSIG"));
        assert!(hit("SIG", "w", "SIGNAL SIG"), "a later match counts");
        assert!(hit("+3V3", "w", "+3V3"));
        assert!(!hit("+3V3", "w", "+3V3A"));
    }

    #[test]
    fn wildcards_stand_for_characters_inside_the_match() {
        assert!(hit("R?1", "*", "R21"));
        assert!(!hit("R?1", "*", "R1"));
        assert!(hit("C*F", "*", "Cap 10uF"));
        assert!(!hit("C*F", "*", "F10C"));
        assert!(hit("R1?", "*", "R123"), "anywhere in the text");
        assert!(!hit("R1?", "*w", "R123"), "as a whole word it is longer");
        assert!(hit("R1*", "*w", "R123"));
        assert!(!hit("r1*", "*c", "R123"));
        assert!(hit("*", "*", "x"));
    }

    #[test]
    fn spans_exist_exactly_where_find_matches() {
        for text in ["", "a", "SIG SIG_A aSIG", "aaab ab", "x*y? +3V3A"] {
            let chars: Vec<char> = text.chars().collect();
            for pat in ["", "a", "sig", "aab", "a?", "*b", "s*g", "+3V3", "*"] {
                for opts in ["", "w", "*", "*w", "c"] {
                    let q = q(pat, opts);
                    let s = spans(&q, &chars);
                    let some = find(&q, &chars).is_some_and(|_| !text.is_empty());
                    assert_eq!(!s.is_empty(), some, "{pat:?} {opts:?} in {text:?}");
                    assert!(s.windows(2).all(|w| w[0].end <= w[1].start));
                    // each one is a match on its own
                    assert!(s.iter().all(|r| find(&q, &chars[r.clone()]).is_some()));
                }
            }
        }
    }

    #[test]
    fn rows_show_one_line_around_the_match() {
        let long = format!("{}NEEDLE{}", "a".repeat(300), "b".repeat(300));
        let s = matched(&q("needle", ""), &long).unwrap();
        assert!(s.contains("NEEDLE") && s.starts_with('…') && s.ends_with('…'));
        assert_eq!(s.chars().count(), EXCERPT + 2);
        assert_eq!(matched(&q("two", ""), "one~1two\nx").unwrap(), "one two x");
        assert_eq!(matched(&q("rst", ""), "R\\S\\T\\").unwrap(), "RST");
        assert_eq!(matched(&q("c:\\x", ""), "C:\\x").unwrap(), "C:\\x");
    }
}
