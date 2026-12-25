//! Edit › Replace Text… (Ctrl+H, QUEUE Q-409): replace text on the schematic sheets. The matches are those of
//! Find Text ([`crate::find_text`]); the window adds what to put there, which texts and objects to change and Prompt On
//! Replace, which shows every match and asks. All changes of one run are applied together at its end: one undo step
//! "Replace Text" on each changed sheet, a summary and a row per change in Messages.
//!
//! From the public documentation of the reference tool: Replace With takes the place of the whole found text; written
//! as `{old=new}` (one or more groups, from left to right) it changes only `old` inside the found text; the choices
//! All / Net / Designators Only and All / Selected / Not Selected; the prompt for each match and the count at the end.
//!
//! OUR choices (UNVERIFIED against the reference tool): `*` takes as many characters as it can; parameters and sheet
//! names are changed too; a designator is changed only when it is asked for (Designators Only, the prompt, or a
//! question before a run without the prompt), because annotation numbered it. Never changed, but counted: text that
//! is not stored where it is drawn (the value of a special string, an object mention, a part suffix), a pin of a
//! placed part (its library symbol holds it), the file name of a sheet symbol, harness texts, what is locked.

use crate::find_text::{self as find, Hit, Query, Scope};
use crate::messages::{Message, Target};
use crate::propfield::{text_reason, TextLimits};
use std::collections::{BTreeMap, BTreeSet};
use tr_edit::SheetEditor;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_render::pick;

/// Name of the command, its window and its undo step.
pub const NAME: &str = "Replace Text";
/// Characters of a long text shown around its change.
const EXCERPT: usize = 60;

/// Which texts are changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Which {
    #[default]
    All,
    /// Net labels, power ports, ports and sheet entries.
    Nets,
    Designators,
}

/// Which objects are changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Objects {
    #[default]
    All,
    Selected,
    NotSelected,
}

/// What to replace.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Job {
    pub query: Query,
    pub with: String,
    pub which: Which,
    pub objects: Objects,
}

/// Why a matching text stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    PlacedPin,
    SheetFile,
    Harness,
    Locked,
    /// Drawn from somewhere else: a special string, an object mention, a part suffix, a parameter name.
    NotStored,
    /// The new text would be empty, too long or hold a "|".
    Refused,
    Same,
}

impl Why {
    fn text(self) -> &'static str {
        match self {
            Why::PlacedPin => "pins of placed parts",
            Why::SheetFile => "file names of sheet symbols",
            Why::Harness => "harness texts",
            Why::Locked => "locked",
            Why::NotStored => "drawn from a value stored elsewhere",
            Why::Refused => "new text empty, too long or with a \"|\"",
            Why::Same => "would stay the same",
        }
    }
}

/// Names that belong together: two equal ones mean one net / one part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Net,
    Designator,
}

fn group(k: SchKind) -> Option<Group> {
    match k {
        SchKind::NetLabel | SchKind::PowerPort | SchKind::Port | SchKind::SheetEntry => {
            Some(Group::Net)
        }
        SchKind::Designator => Some(Group::Designator),
        _ => None,
    }
}

/// One text to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub doc: String,
    pub id: SchId,
    /// The name of the object, else its text.
    is_name: bool,
    /// The text as stored, before and after.
    pub old: String,
    pub new: String,
    group: Option<Group>,
    hit: Hit,
}

impl Edit {
    /// `"old" → "new"`, each in one line around the change.
    fn change(&self) -> String {
        let (a, b) = (one_line(&self.old), one_line(&self.new));
        let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        format!("\"{}\" → \"{}\"", excerpt(&a, same), excerpt(&b, same))
    }
}

fn one_line(s: &str) -> Vec<char> {
    let s = s.replace("~1", " ").replace(['\r', '\n'], " ");
    s.chars().collect()
}

/// At most [`EXCERPT`] characters of `s` that hold the one at `at`.
fn excerpt(s: &[char], at: usize) -> String {
    if s.len() <= EXCERPT {
        return s.iter().collect();
    }
    let from = at.saturating_sub(EXCERPT / 3).min(s.len() - EXCERPT);
    let to = from + EXCERPT;
    let cut = |yes: bool| if yes { "…" } else { "" };
    let mid: String = s[from..to].iter().collect();
    format!("{}{mid}{}", cut(from > 0), cut(to < s.len()))
}

/// The groups of a Replace With written as `{old=new}{old=new}…`; None = plain text.
fn groups(with: &str) -> Option<Vec<(&str, &str)>> {
    let mut found = Vec::new();
    let mut rest = with;
    while !rest.is_empty() {
        let body = rest.strip_prefix('{')?;
        let (inside, after) = body.split_once('}')?;
        let (old, new) = inside.split_once('=')?;
        if old.is_empty() {
            return None;
        }
        found.push((old, new));
        rest = after;
    }
    (!found.is_empty()).then_some(found)
}

/// What takes the place of the found text `found`.
fn replacement(job: &Job, found: &str) -> String {
    let Some(groups) = groups(&job.with) else {
        return job.with.clone();
    };
    let mut s = found.to_string();
    for (old, new) in groups {
        let q = Query {
            text: old.to_string(),
            match_case: job.query.match_case,
            ..Default::default()
        };
        let chars: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut at = 0;
        for r in find::spans(&q, &chars) {
            out.extend(&chars[at..r.start]);
            out += new;
            at = r.end;
        }
        out.extend(&chars[at..]);
        s = out;
    }
    s
}

/// `stored` with every match replaced; None = no match in it. A line break of a text frame (`~1`) counts as a space.
/// `bars`: a backslash behind a character is its overline, the match looks at the characters alone and the new text
/// keeps the overline.
pub fn replaced(job: &Job, stored: &str, bars: bool) -> Option<String> {
    let bars = bars && stored.contains('\\') && !job.query.text.contains('\\');
    // (the character compared, what is stored for it)
    let mut parts: Vec<(char, &str)> = Vec::new();
    let mut rest = stored;
    let mut head = "";
    if bars {
        // backslashes in front of the first character belong to no character
        rest = stored.trim_start_matches('\\');
        head = &stored[..stored.len() - rest.len()];
    }
    while let Some(c) = rest.chars().next() {
        let (key, mut n) = match c {
            '~' if rest.starts_with("~1") => (' ', 2),
            '\r' | '\n' => (' ', 1),
            c => (c, c.len_utf8()),
        };
        if bars && rest[n..].starts_with('\\') {
            n += 1;
        }
        parts.push((key, &rest[..n]));
        rest = &rest[n..];
    }
    let keys: Vec<char> = parts.iter().map(|p| p.0).collect();
    let spans = find::spans(&job.query, &keys);
    if spans.is_empty() {
        return None;
    }
    let src = |r: std::ops::Range<usize>| parts[r].iter().map(|p| p.1).collect::<String>();
    let barred = |i: usize| bars && parts[i].1.len() > 1 && parts[i].1.ends_with('\\');
    let mut out = head.to_string();
    let mut at = 0;
    for r in spans {
        out += &src(at..r.start);
        at = r.end;
        if !r.clone().any(barred) {
            out += &replacement(job, &src(r));
            continue;
        }
        let found: String = keys[r.clone()].iter().collect();
        let new = replacement(job, &found);
        let all = r.clone().all(barred);
        let same_len = new.chars().count() == r.len();
        for (k, c) in new.chars().enumerate() {
            out.push(c);
            if !new.contains('\\') && (all || (same_len && barred(r.start + k))) {
                out.push('\\');
            }
        }
    }
    out += &src(at..parts.len());
    Some(out)
}

/// Is `o`, or what it belongs to, selected?
fn is_selected(sheet: &Sheet, o: &SchObject, sel: &BTreeSet<SchId>) -> bool {
    let mut at = Some(o.id);
    // a file with owners in a circle ends the walk
    for _ in 0..8 {
        let Some(id) = at else { return false };
        if sel.contains(&id) {
            return true;
        }
        at = sheet.get(id).and_then(|o| o.owner);
    }
    false
}

/// Is the text of `o` held by the object's name (`Some(true)`) or text (`Some(false)`)? None = it is not changed here.
fn holds_name(k: SchKind, nth: usize) -> Option<bool> {
    match k {
        SchKind::Port | SchKind::SheetEntry | SchKind::ParameterSet => Some(true),
        SchKind::Pin => Some(nth == 1),
        SchKind::Label
        | SchKind::TextFrame
        | SchKind::NetLabel
        | SchKind::PowerPort
        | SchKind::Designator
        | SchKind::Parameter
        | SchKind::SheetName => Some(false),
        _ => None,
    }
}

/// The new text of `o`, or why it stays.
fn new_text(sheet: &Sheet, o: &SchObject, old: &str, job: &Job) -> Result<String, Why> {
    if o.kind == SchKind::SheetFileName {
        return Err(Why::SheetFile);
    }
    if o.kind == SchKind::Pin && (o.owner.is_none() || o.owner != pick::lib_root(sheet)) {
        return Err(Why::PlacedPin);
    }
    let owner = o.owner.and_then(|w| sheet.get(w));
    if o.value_locked()
        || (o.kind == SchKind::Designator
            && owner.is_some_and(|w| w.props.flag("DesignatorLocked")))
    {
        return Err(Why::Locked);
    }
    // (the two kinds whose stored text can be a special string; a file name is refused above)
    let special = matches!(o.kind, SchKind::Label | SchKind::SheetName)
        && tr_render::sheet::special_string(sheet, old) != old;
    if special || old.contains("@{\"Id\"") {
        return Err(Why::NotStored);
    }
    let bars = group(o.kind) == Some(Group::Net) || o.kind == SchKind::Pin;
    let new = replaced(job, old, bars).ok_or(Why::NotStored)?;
    if new == old {
        return Err(Why::Same);
    }
    let max = match o.kind {
        SchKind::TextFrame => TextLimits::TEXT_FRAME.max,
        _ => TextLimits::NAME.max,
    };
    let limits = TextLimits {
        empty: matches!(o.kind, SchKind::TextFrame | SchKind::Parameter),
        max: max.max(old.chars().count()), // a longer text of the file stays editable
        ..TextLimits::NAME
    };
    text_reason(&new, limits).map_err(|_| Why::Refused)
}

/// What a run on one sheet would do.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub edits: Vec<Edit>,
    pub kept: BTreeMap<Why, usize>,
    /// Matches in hidden texts that were not asked for.
    pub unseen: usize,
    /// Net names and designators of the sheet that stay.
    used: BTreeSet<(Group, String)>,
}

/// The changes `job` makes on `sheet` (document `doc`), from the top of the sheet down.
pub fn plan(sheet: &Sheet, doc: &str, job: &Job, sel: &[SchId]) -> Plan {
    let sel: BTreeSet<SchId> = sel.iter().copied().collect();
    let mut p = Plan::default();
    for o in sheet.live() {
        if o.kind.is_non_graphical() || !sheet.child_visible(o) {
            continue;
        }
        let g = group(o.kind);
        let wanted = match job.which {
            Which::All => true,
            Which::Nets => g == Some(Group::Net),
            Which::Designators => g == Some(Group::Designator),
        } && match job.objects {
            Objects::All => true,
            Objects::Selected => is_selected(sheet, o, &sel),
            Objects::NotSelected => !is_selected(sheet, o, &sel),
        };
        for (nth, (what, shown, hidden)) in find::texts(sheet, o).into_iter().enumerate() {
            let is_name = holds_name(o.kind, nth);
            let old = if is_name == Some(true) {
                &o.name
            } else {
                &o.text
            };
            let mut stays = true;
            if let Some(text) = find::matched(&job.query, &shown).filter(|_| wanted) {
                if hidden && !job.query.hidden {
                    p.unseen += 1;
                } else {
                    match new_text(sheet, o, old, job) {
                        Err(why) => *p.kept.entry(why).or_default() += 1,
                        Ok(new) => {
                            stays = false;
                            p.edits.push(Edit {
                                doc: doc.to_string(),
                                id: o.id,
                                is_name: is_name == Some(true),
                                old: old.clone(),
                                new,
                                group: g,
                                hit: find::hit(sheet, o, what, text, hidden),
                            });
                        }
                    }
                }
            }
            if let Some(g) = g.filter(|_| stays) {
                p.used.insert((g, old.clone()));
            }
        }
    }
    if job.which == Which::All && job.objects == Objects::All {
        for o in sheet.additional.iter().filter(|o| !o.deleted) {
            let n = find::texts(sheet, o)
                .iter()
                .filter(|t| find::matched(&job.query, &t.1).is_some())
                .count();
            if n > 0 {
                *p.kept.entry(Why::Harness).or_default() += n;
            }
        }
    }
    p.edits
        .sort_by_key(|e| (std::cmp::Reverse(e.hit.at.y), e.hit.at.x));
    p
}

/// Write `edits` as one undo step; a text that changed since the plan is left alone. Returns which were written.
pub fn apply(ed: &mut SheetEditor, edits: &[&Edit]) -> Vec<bool> {
    let mut changed: BTreeMap<SchId, SchObject> = BTreeMap::new();
    let mut done = Vec::new();
    for e in edits {
        let now = changed.get(&e.id).or_else(|| ed.sheet.get(e.id));
        let same = |o: &&SchObject| {
            !o.deleted && *(if e.is_name { &o.name } else { &o.text }) == e.old && !o.value_locked()
        };
        let Some(mut o) = now.filter(same).cloned() else {
            done.push(false);
            continue;
        };
        crate::place::write_text(&mut o, e.is_name, &e.new);
        changed.insert(e.id, o);
        done.push(true);
    }
    ed.change_and_add(changed.into_values().collect(), Vec::new(), NAME);
    done
}

/// A name before a run; with its document and object where the name alone does not say which part it is.
type Before<'a> = (&'a str, Option<(&'a str, SchId)>);

/// The names two or more nets or parts share only since `done` was written, each with what they were called before.
fn merged<'a>(plan: &'a Plan, done: &[&'a Edit]) -> Vec<(&'a str, Vec<&'a str>)> {
    // for each name now in use: the names before; parts without a number ("R?") are different parts under one name
    let mut were: BTreeMap<(Group, &str), BTreeSet<Before>> = BTreeMap::new();
    for e in done {
        let Some(g) = e.group else { continue };
        let part = (g == Group::Designator && e.old.contains('?')).then_some((&*e.doc, e.id));
        let names = were.entry((g, &e.new)).or_default();
        names.insert((&e.old, part));
    }
    let written: BTreeSet<(&str, SchId)> = done.iter().map(|e| (&*e.doc, e.id)).collect();
    let left = plan.edits.iter();
    let left = left.filter(|e| !written.contains(&(&*e.doc, e.id)));
    let left = left.filter_map(|e| Some((e.group?, e.old.as_str())));
    for (g, name) in left.chain(plan.used.iter().map(|(g, name)| (*g, name.as_str()))) {
        if let Some(names) = were.get_mut(&(g, name)) {
            names.insert((name, None));
        }
    }
    were.into_iter()
        .filter(|(_, names)| names.len() > 1)
        .map(|((_, new), names)| (new, names.into_iter().map(|n| n.0).collect()))
        .collect()
}

/// What a running replace asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// Every match, Prompt On Replace.
    Each,
    /// Whether the designators are changed as well.
    Designators,
}

/// A run that waits for an answer; nothing is changed yet.
#[derive(Clone, Debug)]
struct Run {
    job: Job,
    scope: String,
    plan: Plan,
    errors: Vec<String>,
    ask: Ask,
    /// Answers so far: change the edit of this index?
    yes: Vec<bool>,
    /// Give the first button the keyboard (once per question).
    focus: bool,
    /// The sheets a match was shown on: what was selected there before, and the match selected now.
    shown: BTreeMap<String, (Vec<SchId>, Vec<SchId>)>,
}

/// An answer in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Replace,
    Skip,
    /// This and all that follow.
    Rest,
    /// None of those that follow; what was accepted is changed.
    Finish,
    AllTexts,
    NoDesignators,
    Cancel,
}

/// The window (session only).
#[derive(Clone, Debug)]
pub struct ReplaceText {
    pub open: bool,
    pub job: Job,
    pub prompt: bool,
    /// Give the first field the keyboard with its text selected (once).
    focus: bool,
    status: String,
    run: Option<Run>,
}

impl Default for ReplaceText {
    fn default() -> Self {
        Self {
            open: false,
            job: Job::default(),
            prompt: true,
            focus: false,
            status: String::new(),
            run: None,
        }
    }
}

impl ReplaceText {
    /// Close the window; a run that waits for an answer ends without a change.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.project_changed();
    }

    /// Another project or none: a waiting run belongs to the sheets of the one before.
    pub(crate) fn project_changed(&mut self) {
        self.run = None;
    }
}

impl crate::TracetiumApp {
    /// Edit › Replace Text… / Ctrl+H: show the window, with the text of Find Text when it has none of its own.
    pub fn replace_text_open(&mut self) {
        if !self.find_text_ready() {
            self.messages.push(format!("{NAME}: {}", find::NO_SHEET));
            return;
        }
        if self.find_text.open || self.replace_text.job.query.text.is_empty() {
            self.replace_text.job.query = self.find_text.query.clone();
        }
        self.find_text.open = false; // one window with a text to find at a time
        self.replace_text.open = true;
        self.replace_text.focus = true;
    }

    /// Ctrl+H while a sheet is in front (on a board it is Select › Connected Copper).
    pub(crate) fn replace_text_keys(&mut self, ctx: &egui::Context) {
        if self.tool.is_none()
            && (self.find_text_front().is_some()
                || (self.active_doc.is_none() && self.find_text_ready()))
            && ctx.input(|i| !i.modifiers.shift && !i.modifiers.alt)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::H))
        {
            self.replace_text_open();
            self.last_shortcut = Some("Ctrl+H".into());
        }
    }

    /// The Edit menu item.
    pub(crate) fn replace_text_menu(&mut self, ui: &mut egui::Ui) {
        let b = ui
            .add_enabled(
                self.find_text_ready(),
                egui::Button::new(format!("{NAME}…  Ctrl+H")),
            )
            .on_hover_text("Replace text on the sheet in front or on every sheet of the project.")
            .on_disabled_hover_text(find::NO_SHEET);
        if b.clicked() {
            self.replace_text_open();
            ui.close();
        }
    }

    /// Look for the matches, then ask (Prompt On Replace, designators) or change them.
    pub fn replace_text_run(&mut self) {
        let job = self.replace_text.job.clone();
        self.replace_text.status.clear();
        if job.query.text.is_empty() {
            return;
        }
        let mut docs = self.find_text_docs(job.query.scope);
        // the sheet in front first: the prompt starts where the user is
        if let Some(i) = docs
            .iter()
            .position(|d| Some(d) == self.active_doc.as_ref())
        {
            docs[..=i].rotate_right(1);
        }
        self.find_text_mentions(&docs);
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let scope = match job.query.scope {
            Scope::Document => docs.first().cloned().unwrap_or_default(),
            Scope::Project => p.project.name.clone(),
        };
        let mut all = Plan::default();
        let mut errors = Vec::new();
        for d in &docs {
            let sel = p.selection.get(d).cloned().unwrap_or_default();
            let texts = p.system_texts(d, self.variant.as_deref());
            match p.load(d) {
                Err(e) => errors.push(e),
                Ok(sheet) => {
                    let one =
                        tr_render::sheet::with_system_texts(texts, || plan(sheet, d, &job, &sel));
                    all.edits.extend(one.edits);
                    all.unseen += one.unseen;
                    all.used.extend(one.used);
                    for (why, n) in one.kept {
                        *all.kept.entry(why).or_default() += n;
                    }
                }
            }
        }
        let is_designator = |e: &Edit| e.group == Some(Group::Designator);
        let ask = if all.edits.is_empty() {
            None
        } else if self.replace_text.prompt {
            Some(Ask::Each)
        } else if job.which == Which::All && all.edits.iter().any(is_designator) {
            Some(Ask::Designators)
        } else {
            None
        };
        let yes = match ask {
            None => vec![true; all.edits.len()],
            Some(_) => Vec::new(),
        };
        let run = Run {
            job,
            scope,
            plan: all,
            errors,
            ask: ask.unwrap_or(Ask::Each),
            yes,
            focus: true,
            shown: BTreeMap::new(),
        };
        if ask.is_none() {
            self.replace_text_finish(run);
            return;
        }
        self.replace_text.run = Some(run);
        self.replace_text_show();
    }

    /// Bring the match the prompt asks about to the front.
    fn replace_text_show(&mut self) {
        let Some(run) = &self.replace_text.run else {
            return;
        };
        if run.ask != Ask::Each {
            return;
        }
        let edit = run.plan.edits.get(run.yes.len());
        if let Some((e, (objects, r))) =
            edit.and_then(|e| e.hit.place.clone().map(|place| (e, place)))
        {
            let doc = e.doc.clone();
            let before = self.selected_on(&doc);
            self.show_target(Target::Sheet {
                doc: doc.clone(),
                objects,
                bbox: find::with_surroundings(r),
            });
            let now = self.selected_on(&doc);
            if let Some(run) = &mut self.replace_text.run {
                match run.shown.get_mut(&doc) {
                    // (what the user selected during the questions counts, not the match before)
                    Some((_, last)) if *last == before => *last = now,
                    _ => {
                        run.shown.insert(doc, (before, now));
                    }
                }
            }
        }
    }

    fn selected_on(&self, doc: &str) -> Vec<SchId> {
        let sel = self.project.as_ref().and_then(|p| p.selection.get(doc));
        sel.cloned().unwrap_or_default()
    }

    /// The end of the questions: the user's own selection again, which "Selected" and "Not Selected" go by.
    fn replace_text_reselect(&mut self, run: &mut Run) {
        for (doc, (before, now)) in std::mem::take(&mut run.shown) {
            if self.selected_on(&doc) == now {
                if let Some(p) = self.project.as_mut() {
                    p.selection.insert(doc, before);
                }
            }
        }
    }

    /// Find Text takes over: the window closes and a waiting run ends as with Cancel.
    pub(crate) fn replace_text_close(&mut self) {
        if let Some(mut run) = self.replace_text.run.take() {
            self.replace_text_reselect(&mut run);
        }
        self.replace_text.close();
    }

    fn replace_text_answer(&mut self, a: Answer) {
        let Some(mut run) = self.replace_text.run.take() else {
            return;
        };
        let n = run.plan.edits.len();
        match a {
            Answer::Cancel => {
                self.replace_text_reselect(&mut run);
                self.replace_text.status = "Canceled, nothing changed".into();
                self.replace_text.focus = true;
                return;
            }
            Answer::Replace => run.yes.push(true),
            Answer::Skip => run.yes.push(false),
            Answer::Rest | Answer::AllTexts => run.yes.resize(n, true),
            Answer::Finish => run.yes.resize(n, false),
            Answer::NoDesignators => {
                let edits = run.plan.edits.iter();
                run.yes = edits.map(|e| e.group != Some(Group::Designator)).collect();
            }
        }
        if run.yes.len() >= n {
            self.replace_text_reselect(&mut run);
            self.replace_text_finish(run);
            return;
        }
        run.focus = true;
        self.replace_text.run = Some(run);
        self.replace_text_show();
    }

    /// Change what was accepted and tell what was done.
    fn replace_text_finish(&mut self, run: Run) {
        let accepted: Vec<&Edit> = run
            .plan
            .edits
            .iter()
            .zip(&run.yes)
            .filter_map(|(e, yes)| yes.then_some(e))
            .collect();
        let mut by_doc: Vec<(&str, Vec<&Edit>)> = Vec::new();
        for e in &accepted {
            match by_doc.last_mut() {
                Some((d, v)) if *d == e.doc => v.push(e),
                _ => by_doc.push((&e.doc, vec![e])),
            }
        }
        let mut done: Vec<&Edit> = Vec::new();
        let mut sheets = 0;
        for (doc, edits) in &by_doc {
            let p = self.project.as_mut();
            let Some(Ok(ed)) = p.and_then(|p| p.sheets.get_mut(*doc)) else {
                continue;
            };
            let written = apply(ed, edits);
            sheets += usize::from(written.contains(&true));
            done.extend(
                edits
                    .iter()
                    .zip(written)
                    .filter_map(|(e, w)| w.then_some(*e)),
            );
        }
        let matches = run.plan.edits.len() + run.plan.kept.values().sum::<usize>();
        let mut status = if matches == 0 {
            "Not found".to_string()
        } else if done.is_empty() {
            "nothing changed".to_string()
        } else {
            format!(
                "{} changed on {}",
                find::plural(done.len(), "text", "texts"),
                find::plural(sheets, "sheet", "sheets")
            )
        };
        let mut kept: Vec<String> = Vec::new();
        for (n, what) in [
            (run.plan.edits.len() - accepted.len(), "skipped"),
            (accepted.len() - done.len(), "edited meanwhile"),
        ] {
            if n > 0 {
                kept.push(format!("{what} ({n})"));
            }
        }
        kept.extend(
            run.plan
                .kept
                .iter()
                .map(|(why, n)| format!("{} ({n})", why.text())),
        );
        if !kept.is_empty() {
            status += &format!("; not changed: {}", kept.join(", "));
        }
        if run.plan.unseen > 0 {
            status += &format!(" ({} more in hidden text)", run.plan.unseen);
        }
        if !run.errors.is_empty() {
            let n = find::plural(run.errors.len(), "sheet", "sheets");
            status += &format!(", {n} not searched");
        }
        let merged = merged(&run.plan, &done);
        let line = self.messages.len();
        self.push_message_at(Message::plain(format!(
            "{NAME} {}: \"{}\" → \"{}\" – {status}",
            run.scope, run.job.query.text, run.job.with
        )));
        for (name, were) in &merged {
            let were: Vec<String> = were.iter().map(|w| format!("\"{w}\"")).collect();
            self.push_message_at(Message::plain(format!(
                "[Warning] \"{name}\" was {} before the replace – check that they should be the same",
                were.join(", ")
            )));
        }
        for e in done.iter().take(find::MAX_ROWS) {
            let m = find::row_of(&e.doc, &e.change(), e.hit.clone());
            self.push_message_at(m);
        }
        if done.len() > find::MAX_ROWS {
            self.push_message_at(Message::plain(format!(
                "[Info] {} more changes are not listed",
                done.len() - find::MAX_ROWS
            )));
        }
        for e in run.errors {
            self.push_message_at(Message::plain(format!("[Warning] not searched: {e}")));
        }
        self.show_find_rows(line);
        if !merged.is_empty() {
            status += "; different names are now the same, see Messages";
        }
        self.replace_text.status = status;
        self.replace_text.focus = true;
    }

    /// The Replace Text window with the question of a running replace.
    pub(crate) fn replace_text_window(&mut self, ui: &mut egui::Ui) {
        if !self.replace_text.open {
            return;
        }
        if !self.find_text_ready() {
            self.replace_text.close(); // the project was closed
            return;
        }
        let (front, sheets) = self.find_text_scopes();
        let mut w = std::mem::take(&mut self.replace_text);
        find::possible_scope(&mut w.job.query, front, sheets);
        let focus = std::mem::take(&mut w.focus);
        let mut open = true;
        let (mut go, mut close) = (false, false);
        let mut answer = None;
        let dlg = crate::prompt_window(ui.ctx(), NAME)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.add_enabled_ui(w.run.is_none(), |ui| {
                    go = form(ui, &mut w, focus, front, sheets);
                    ui.horizontal(|ui| {
                        // the caption says whether it asks
                        let (name, hover) = if w.prompt {
                            ("Replace", "Show the first match and ask.")
                        } else {
                            (
                                "Replace All",
                                "Change every match at once. One undo step on each sheet.",
                            )
                        };
                        let b = ui
                            .add_enabled(!w.job.query.text.is_empty(), egui::Button::new(name))
                            .on_hover_text(hover);
                        let b = if w.run.is_none() {
                            b.on_disabled_hover_text("Type the text to find first.")
                        } else {
                            b // the question below says what it waits for
                        };
                        go |= b.clicked();
                        close = ui.button("Close").clicked();
                    });
                });
                if !w.status.is_empty() && w.run.is_none() {
                    ui.add(egui::Label::new(&w.status).wrap());
                }
                if let Some(run) = &mut w.run {
                    ui.separator();
                    answer = question(ui, run);
                }
            });
        // a jump to another tab can put that tab's notice above the window: it stays in front, so Esc reaches it
        if let Some(d) = &dlg {
            if w.run.is_some() || ui.memory(|m| m.has_focus(find_id())) {
                ui.ctx().move_to_top(d.response.layer_id);
            }
        }
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open && w.run.is_some() {
            // Esc and × end the question first
            answer = Some(Answer::Cancel);
            open = true;
        }
        w.open = open && !close;
        self.replace_text = w;
        if let Some(a) = answer {
            self.replace_text_answer(a);
        } else if go {
            self.replace_text_run();
        }
    }
}

/// The fields and choices of the window; true = Enter in a field.
fn form(ui: &mut egui::Ui, w: &mut ReplaceText, focus: bool, front: bool, sheets: bool) -> bool {
    let mut enter = false;
    egui::Grid::new("tr_replace_text_fields")
        .num_columns(2)
        .show(ui, |ui| {
            enter |= find::text_field(ui, "Text to find", find_id(), &mut w.job.query.text, focus);
            ui.end_row();
            let id = egui::Id::new("tr_replace_text_with");
            enter |= find::text_field(ui, "Replace with", id, &mut w.job.with, false);
            ui.end_row();
        });
    ui.weak("{old=new} changes only a part of the found text.")
        .on_hover_text(
            "Find VCC, replace with {CC=DD}: VCC becomes VDD. Several groups are applied from left to right.",
        );
    find::scope_row(ui, &mut w.job.query, front, sheets);
    ui.horizontal(|ui| {
        ui.label("Texts");
        for (v, name, hover) in [
            (
                Which::All,
                "All Identifiers",
                "Text strings, frames, net names, designators, parameters and sheet names; in a library also pins.",
            ),
            (
                Which::Nets,
                "Net Identifiers Only",
                "Net labels, power ports, ports and sheet entries.",
            ),
            (
                Which::Designators,
                "Designators Only",
                "Designators of parts, such as R12.",
            ),
        ] {
            ui.radio_value(&mut w.job.which, v, name)
                .on_hover_text(hover);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Objects");
        for (v, name) in [
            (Objects::All, "All Objects"),
            (Objects::Selected, "Selected"),
            (Objects::NotSelected, "Not Selected"),
        ] {
            ui.radio_value(&mut w.job.objects, v, name);
        }
    });
    find::option_row(ui, &mut w.job.query);
    ui.checkbox(&mut w.prompt, "Prompt On Replace")
        .on_hover_text("Show every match and ask. Off: change all of them at once.");
    enter && !w.job.query.text.is_empty()
}

/// The question of a running replace.
fn question(ui: &mut egui::Ui, run: &mut Run) -> Option<Answer> {
    let edits = &run.plan.edits;
    let buttons: &[(&str, &str, Answer)] = match run.ask {
        Ask::Each => {
            let i = run.yes.len();
            let e = edits.get(i)?;
            ui.label(format!(
                "Match {} of {}: {} in {}",
                i + 1,
                edits.len(),
                e.hit.what,
                e.doc
            ));
            ui.strong(e.change());
            &[
                ("Replace This", "Enter", Answer::Replace),
                ("Skip", "Leave this one as it is.", Answer::Skip),
                (
                    "Replace Rest",
                    "This one and all that follow, without asking.",
                    Answer::Rest,
                ),
                (
                    "Finish",
                    "Change those accepted so far and leave the rest.",
                    Answer::Finish,
                ),
                ("Cancel", "Change nothing (Esc).", Answer::Cancel),
            ]
        }
        Ask::Designators => {
            let n = edits
                .iter()
                .filter(|e| e.group == Some(Group::Designator))
                .count();
            ui.label(if n == edits.len() {
                format!("Only designators match ({n}). Change them?")
            } else {
                format!(
                    "{} of the {} matching texts would change. Change designators too?",
                    find::plural(n, "designator", "designators"),
                    edits.len()
                )
            });
            &[
                (
                    "Keep Designators",
                    "Leave them, change the other texts.",
                    Answer::NoDesignators,
                ),
                (
                    "Change Designators",
                    "The board and the BOM know the parts by these names.",
                    Answer::AllTexts,
                ),
                ("Cancel", "Change nothing (Esc).", Answer::Cancel),
            ]
        }
    };
    let focus = std::mem::take(&mut run.focus);
    let mut answer = None;
    ui.horizontal(|ui| {
        for (k, (name, hover, a)) in buttons.iter().enumerate() {
            let b = ui.button(*name).on_hover_text(*hover);
            if focus && k == 0 {
                b.request_focus();
            }
            if b.clicked() {
                answer = Some(*a);
            }
        }
    });
    answer
}

fn find_id() -> egui::Id {
    egui::Id::new("tr_replace_text_find")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(find: &str, with: &str, opts: &str) -> Job {
        Job {
            query: Query {
                text: find.into(),
                match_case: opts.contains('c'),
                whole_words: opts.contains('w'),
                wildcards: opts.contains('*'),
                ..Default::default()
            },
            with: with.into(),
            ..Default::default()
        }
    }
    fn new(find: &str, with: &str, opts: &str, stored: &str) -> String {
        replaced(&job(find, with, opts), stored, true).unwrap_or_else(|| "no match".into())
    }

    #[test]
    fn every_match_is_replaced_and_the_rest_stays() {
        assert_eq!(new("vcc", "VDD", "", "VCC and VCC_IN"), "VDD and VDD_IN");
        assert_eq!(new("vcc", "VDD", "w", "VCC and VCC_IN"), "VDD and VCC_IN");
        assert_eq!(new("vcc", "VDD", "c", "VCC"), "no match");
        assert_eq!(new("aa", "b", "", "aaaaa"), "bba", "no overlaps");
        assert_eq!(new("a", "aa", "", "aba"), "aabaa", "not again in the new");
        assert_eq!(new("ž", "z", "", "Žluť žába"), "zluť zába");
        assert_eq!(new("X", "", "", "AXB"), "AB");
    }

    #[test]
    fn a_wildcard_match_is_replaced_as_a_whole() {
        assert_eq!(new("R?1", "R9", "*", "R21 R31"), "R9 R9");
        assert_eq!(new("U*", "X", "*", "see U12"), "see X");
        assert_eq!(new("U*", "X", "*w", "U12"), "X");
        assert_eq!(new("*", "X", "*", "abc"), "X");
        assert_eq!(new("*", "X", "*", ""), "no match");
    }

    #[test]
    fn groups_change_a_part_of_the_found_text_from_left_to_right() {
        assert_eq!(new("VCC", "{CC=DD}", "", "VCC_IN"), "VDD_IN");
        assert_eq!(new("V*", "{CC=DD}{DD_=X}", "*", "VCC_IN"), "VXIN");
        assert_eq!(new("SIG", "{G=}", "", "SIG1"), "SI1");
        assert_eq!(new("SIG", "{x=y}", "", "SIG1"), "SIG1", "nothing in it");
        // not the form: plain text
        assert_eq!(new("A", "{=x}", "", "A"), "{=x}");
        assert_eq!(new("A", "{b}", "", "A"), "{b}");
        assert_eq!(new("A", "~{A=B}", "", "A"), "~{A=B}");
    }

    #[test]
    fn line_breaks_of_a_frame_stay_outside_a_match() {
        assert_eq!(new("sig", "NET", "", "sig~1sig 2"), "NET~1NET 2");
        assert_eq!(new("one two", "X", "", "one~1two~1three"), "X~1three");
        assert_eq!(new("b", "c", "", "a\r\nb"), "a\r\nc");
    }

    #[test]
    fn an_overlined_name_keeps_its_bars() {
        assert_eq!(new("RST", "RESET", "", "R\\S\\T\\"), "R\\E\\S\\E\\T\\");
        assert_eq!(new("RST", "RES", "", "R\\S\\T\\_1"), "R\\E\\S\\_1");
        assert_eq!(new("RD", "WR", "", "RD\\"), "WR\\", "bar for bar");
        assert_eq!(new("_1", "_2", "", "R\\S\\T\\_1"), "R\\S\\T\\_2");
        assert_eq!(new("T\\", "X", "", "R\\S\\T\\"), "R\\S\\X", "as typed");
        // a backslash of a free text is no bar
        let path = replaced(&job("c:", "D:", ""), "C:\\x", false);
        assert_eq!(path.as_deref(), Some("D:\\x"));
    }

    #[test]
    fn a_long_text_is_shown_around_its_change() {
        let (a, b) = ("a".repeat(200), "b".repeat(200));
        let e = Edit {
            doc: String::new(),
            id: SchId(0),
            is_name: false,
            old: format!("{a}OLD{b}"),
            new: format!("{a}NEW{b}"),
            group: None,
            hit: Hit::default(),
        };
        let s = e.change();
        assert!(s.contains("OLD") && s.contains("NEW"), "{s}");
        assert!(s.starts_with("\"…") && s.ends_with("…\""), "{s}");
        assert!(s.chars().count() < 2 * EXCERPT + 20, "{s}");
    }
}
