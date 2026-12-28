//! The light bulb of the menu bar and Help › Quick Guides…: one window with short "where is what" guides, grouped by the
//! stage of the work. It stays beside the document while a guide is followed.
//!
//! The texts are data: `assets/guides.json` is part of the program, and the same file on the web site ([`WEB_ADDRESS`])
//! can be newer. The window asks the web once when it opens ([`Guides::load_from_web`]) and shows the web's guides if
//! this version can read them; without the web it shows its own. A text from the web is only shown: a guide names one of
//! the commands of [`GuideAction`], anything else gets no button.
//!
//! Every menu path is data ([`Step::menu`]) and `tests/app/guides.rs` looks each of them up in the real menus, so a
//! renamed command cannot leave a wrong guide behind. The format and how to change a guide: `docs/guides.md`.
use crate::{icons, theme};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

/// Window title (also the accessible name the tests look for).
pub const TITLE: &str = "Quick Guides";

/// Help menu item that opens the window.
pub const MENU_LABEL: &str = "Quick Guides…";

/// Start page button that opens the window (unlike the menu label, so a menu entry is never found twice).
pub const START_LABEL: &str = "Show Me Where Things Are…";

/// Accessible name of the light bulb in the menu bar.
pub const BULB_LABEL: &str = "Light bulb: quick guides";

/// The page of the guides on the web: the button in the window copies it (the program opens no web pages itself).
pub const WEB_ADDRESS: &str = "https://tracetium.com/docs/guides";

/// The guides as data on the web, the file the window reads.
pub const WEB_DATA: &str = "https://tracetium.com/docs/guides.json";

/// A larger file from the web is not read.
pub const MAX_BYTES: usize = 256 * 1024;

/// A file with more guides, steps of a guide, menu items of a step or characters of a text is not used: the window lays
/// out every text in every frame.
const MAX_GUIDES: usize = 200;
const MAX_STEPS: usize = 30;
const MAX_MENU: usize = 8;
const MAX_CHARS: usize = 600;

/// The guides that are part of the program.
pub const BUILT_IN: &str = include_str!("../assets/guides.json");

/// The format this version reads. New optional fields do not change it; a file with another number is not used.
const FORMAT: u32 = 1;

/// Marker file in the per-user config folder: the user switched off reading the guides from the web.
const WEB_OFF_FILE: &str = "guides_web_off.txt";

/// Check box that switches reading from the web on and off.
pub const WEB_LABEL: &str = "Read new guides from tracetium.com";

/// Shown when the web did not answer.
pub const NOT_READ: &str = "The web was not reached. These are the guides of this version.";

/// Reads [`WEB_DATA`]; it runs on its own thread. The binary provides it, so tests and scripts make no connection.
pub type Fetcher = fn() -> Result<String, String>;

/// What has to be in front for the menu items of a guide to be enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    Project,
    Sheet,
    Board,
    /// The menus of the guide work on an assembly. Its first step makes one or says to open one, so there is no note.
    Assembly,
}

impl Needs {
    fn from_name(name: &str) -> Option<Needs> {
        Some(match name {
            "" => Needs::Nothing,
            "project" => Needs::Project,
            "sheet" => Needs::Sheet,
            "board" => Needs::Board,
            "assembly" => Needs::Assembly,
            _ => return None,
        })
    }

    fn note(self) -> Option<&'static str> {
        match self {
            Needs::Nothing | Needs::Assembly => None,
            Needs::Project => Some("Open a project first."),
            Needs::Sheet => Some("Open a schematic sheet first: double-click it in Projects."),
            Needs::Board => Some("Open a board first: double-click it in Projects."),
        }
    }
}

/// A command a guide can start by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAction {
    OpenProject,
    NewProject,
    NewAssembly,
    AssistantGuide,
}

impl GuideAction {
    fn from_name(name: &str) -> Option<GuideAction> {
        Some(match name {
            "open_project" => GuideAction::OpenProject,
            "new_project" => GuideAction::NewProject,
            "new_assembly" => GuideAction::NewAssembly,
            "assistant_guide" => GuideAction::AssistantGuide,
            _ => return None,
        })
    }

    /// Button text (no menu item and no Start page button has the same one).
    pub fn label(self) -> &'static str {
        match self {
            GuideAction::OpenProject => "Choose a Project to Open…",
            GuideAction::NewProject => "Start a New Project…",
            GuideAction::NewAssembly => "Start a New Assembly…",
            GuideAction::AssistantGuide => "Show the Assistant Setup…",
        }
    }
}

/// One step: a sentence and the menu path it talks about (empty: no menu). The path holds the labels of the real menu
/// items; after two spaces such a label names its shortcut. The last label may be the beginning of the real one
/// (Update PCB Document is followed by the file name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub menu: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub title: String,
    pub needs: Needs,
    pub steps: Vec<Step>,
    pub action: Option<GuideAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub guides: Vec<Guide>,
}

/// The guides of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    /// Grows with every change of the texts: the web's file is used unless it is older than the program's own.
    pub revision: u32,
    pub groups: Vec<Group>,
}

#[derive(Deserialize)]
struct FileData {
    revision: u32,
    groups: Vec<GroupData>,
}

#[derive(Deserialize)]
struct GroupData {
    title: String,
    guides: Vec<GuideData>,
}

/// `from` / `until`: the first and the last version of the program the guide or the step is for.
#[derive(Deserialize)]
struct GuideData {
    title: String,
    #[serde(default)]
    needs: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    until: Option<String>,
    steps: Vec<StepData>,
}

#[derive(Deserialize)]
struct StepData {
    text: String,
    #[serde(default)]
    menu: Vec<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    until: Option<String>,
}

type Version = [u32; 3];

/// `major.minor.build`.
fn version(text: &str) -> Option<Version> {
    let mut parts = text.split('.').map(|p| p.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

/// The version of this program for `from` and `until`. A local build has no build number (0) and counts as the newest.
fn own_version() -> Version {
    match version(crate::VERSION) {
        Some(v) if v[2] != 0 => v,
        _ => [u32::MAX; 3],
    }
}

/// Is `own` within the two limits? A limit that cannot be read excludes: it was written for another version.
fn fits(own: Version, from: Option<&str>, until: Option<&str>) -> bool {
    from.is_none_or(|t| version(t).is_some_and(|v| own >= v))
        && until.is_none_or(|t| version(t).is_some_and(|v| own <= v))
}

/// Is the file small enough to be drawn?
fn within_limits(file: &FileData) -> bool {
    let short = |t: &String| t.chars().count() <= MAX_CHARS;
    let step =
        |s: &StepData| short(&s.text) && s.menu.len() <= MAX_MENU && s.menu.iter().all(short);
    let guide =
        |g: &GuideData| short(&g.title) && g.steps.len() <= MAX_STEPS && g.steps.iter().all(step);
    file.groups.len() <= MAX_GUIDES
        && file.groups.iter().map(|g| g.guides.len()).sum::<usize>() <= MAX_GUIDES
        && file
            .groups
            .iter()
            .all(|g| short(&g.title) && g.guides.iter().all(guide))
}

/// Read a guides file for this version of the program.
pub fn parse(text: &str) -> Result<Set, String> {
    parse_for(text, own_version())
}

/// What this version does not know is left out: a guide with an unknown `needs`, the button of an unknown `action`, a
/// guide or a step for other versions, and a second guide with the same title (the window tells them apart by it).
fn parse_for(text: &str, own: Version) -> Result<Set, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("the file has more than {MAX_BYTES} bytes"));
    }
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    // the number first: a file of another format need not have the fields of this one
    let head: Head = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if head.format != FORMAT {
        return Err(format!("format {} is for another version", head.format));
    }
    let file: FileData = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !within_limits(&file) {
        return Err("too many guides or too long a text".into());
    }
    let mut titles = std::collections::HashSet::new();
    let mut groups = Vec::new();
    for group in file.groups {
        let mut guides = Vec::new();
        for g in group.guides {
            let Some(needs) = Needs::from_name(&g.needs) else {
                continue;
            };
            if !fits(own, g.from.as_deref(), g.until.as_deref()) {
                continue;
            }
            let steps: Vec<Step> = g
                .steps
                .into_iter()
                .filter(|s| fits(own, s.from.as_deref(), s.until.as_deref()))
                .map(|s| Step {
                    text: s.text,
                    menu: s.menu,
                })
                .collect();
            if steps.is_empty() || !titles.insert(g.title.clone()) {
                continue;
            }
            guides.push(Guide {
                title: g.title,
                needs,
                steps,
                action: GuideAction::from_name(&g.action),
            });
        }
        if !guides.is_empty() {
            groups.push(Group {
                title: group.title,
                guides,
            });
        }
    }
    if groups.is_empty() {
        return Err("no guide in the file is for this version".into());
    }
    Ok(Set {
        revision: file.revision,
        groups,
    })
}

/// The guides that are part of the program.
pub fn built_in() -> Set {
    // a test reads the file; an empty window is still better than none if it ever failed
    parse(BUILT_IN).unwrap_or(Set {
        revision: 0,
        groups: Vec::new(),
    })
}

/// Where the shown guides come from.
#[derive(Debug, Default, PartialEq, Eq)]
enum Web {
    /// The web was not asked yet.
    #[default]
    NotAsked,
    Loading,
    /// The web's guides are shown, or the program's own are as new.
    Current,
    /// The reason is the hover text of the notice.
    Failed(String),
}

/// The window's state.
#[derive(Debug)]
pub struct Guides {
    pub open: bool,
    search: String,
    set: Set,
    web: Web,
    fetcher: Option<Fetcher>,
    answer: Option<Receiver<Result<String, String>>>,
    web_off: bool,
    /// The web was asked since the window was opened.
    asked: bool,
    config_dir: Option<PathBuf>,
}

impl Default for Guides {
    fn default() -> Self {
        Guides {
            open: false,
            search: String::new(),
            set: built_in(),
            web: Web::NotAsked,
            fetcher: None,
            answer: None,
            web_off: false,
            asked: false,
            config_dir: None,
        }
    }
}

impl Guides {
    /// Let the window read the guides from the web, unless the user has switched it off (remembered in `config_dir`).
    pub fn load_from_web(&mut self, fetcher: Fetcher, config_dir: Option<&Path>) {
        self.fetcher = Some(fetcher);
        self.config_dir = config_dir.map(Path::to_path_buf);
        self.web_off = config_dir.is_some_and(|d| d.join(WEB_OFF_FILE).exists());
    }

    /// Ask the web: once per run of the program, and again at the next opening of the window after a failure.
    fn ask_web(&mut self, ctx: &egui::Context) {
        let Some(fetcher) = self.fetcher.filter(|_| !self.web_off) else {
            return;
        };
        if matches!(self.web, Web::Loading | Web::Current) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let thread = std::thread::Builder::new().name("guides".into());
        let started = thread.spawn(move || {
            // the window may be gone: nobody waits for the answer then
            let _ = tx.send(fetcher());
            ctx.request_repaint();
        });
        match started {
            Ok(_) => {
                self.answer = Some(rx);
                self.web = Web::Loading;
            }
            Err(e) => self.web = Web::Failed(e.to_string()),
        }
    }

    fn take_answer(&mut self) {
        let Some(rx) = &self.answer else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the reading stopped".into()),
        };
        self.answer = None;
        if self.web_off {
            self.web = Web::NotAsked;
            return;
        }
        self.web = match answer.and_then(|text| parse(&text)) {
            Ok(set) => {
                // an older file on the web (a new program, the web not updated yet) may name commands that moved
                if set.revision >= self.set.revision {
                    self.set = set;
                }
                Web::Current
            }
            Err(e) => Web::Failed(e),
        };
    }

    /// The check box: remember the choice; switched off, the program's own guides come back.
    fn set_web_off(&mut self, off: bool, ctx: &egui::Context) -> Result<(), String> {
        self.web_off = off;
        if off {
            self.set = built_in();
            self.web = Web::NotAsked;
        } else {
            self.ask_web(ctx);
        }
        let Some(dir) = &self.config_dir else {
            return Ok(());
        };
        let file = dir.join(WEB_OFF_FILE);
        let done = if off {
            std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&file, "Quick Guides: do not read the web.\n"))
        } else if file.exists() {
            std::fs::remove_file(&file)
        } else {
            Ok(())
        };
        done.map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// A menu path as it is shown: `Place › Wire (P, W)`.
pub fn shown_path<S: AsRef<str>>(menu: &[S]) -> String {
    let mut out = String::new();
    for (i, item) in menu.iter().enumerate() {
        if i > 0 {
            out.push_str(" › ");
        }
        match item.as_ref().split_once("  ") {
            Some((name, key)) => out.push_str(&format!("{name} ({key})")),
            None => out.push_str(item.as_ref()),
        }
    }
    out
}

impl Guide {
    /// Every word of `query` (lower case) is in the title, a sentence or a menu path.
    fn matches(&self, query: &str) -> bool {
        let mut text = self.title.to_lowercase();
        for st in &self.steps {
            text.push(' ');
            text.push_str(&st.text.to_lowercase());
            text.push(' ');
            text.push_str(&shown_path(&st.menu).to_lowercase());
        }
        query.split_whitespace().all(|w| text.contains(w))
    }
}

/// The light bulb button.
pub(crate) fn bulb(ui: &mut egui::Ui) -> egui::Response {
    let r = ui
        .add(egui::Button::new("").min_size(egui::vec2(26.0, 0.0)))
        .on_hover_text("Quick guides: where is what");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, BULB_LABEL));
    let at = egui::Rect::from_center_size(r.rect.center(), egui::vec2(16.0, 16.0));
    let color = theme::palette(ui.ctx()).wrn;
    icons::paint(ui.painter(), at, "bulb", color);
    r
}

fn guide_body(ui: &mut egui::Ui, guide: &Guide) -> Option<GuideAction> {
    let weak = ui.visuals().weak_text_color();
    if let Some(note) = guide.needs.note() {
        ui.colored_label(weak, note);
    }
    for (i, st) in guide.steps.iter().enumerate() {
        if guide.steps.len() > 1 {
            ui.label(format!("{}. {}", i + 1, st.text));
        } else {
            ui.label(&st.text);
        }
        if !st.menu.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.strong(shown_path(&st.menu));
            });
        }
    }
    let action = guide.action?;
    ui.add_space(2.0);
    ui.button(action.label()).clicked().then_some(action)
}

/// What the window asks of the program.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    /// The command of a pressed button.
    pub action: Option<GuideAction>,
    /// For the Messages panel.
    pub error: Option<String>,
}

/// The guides window; × or Esc closes it.
pub(crate) fn window(ctx: &egui::Context, st: &mut Guides) -> Outcome {
    let mut out = Outcome::default();
    st.take_answer();
    if !st.open {
        st.asked = false;
        return out;
    }
    if !st.asked {
        st.asked = true;
        st.ask_web(ctx);
    }
    let mut open = true;
    let mut web_on = !st.web_off;
    let search = &mut st.search;
    let groups = &st.set.groups;
    let web = st.fetcher.is_some().then_some(&st.web);
    let dlg = crate::dialog_window(ctx, TITLE)
        .open(&mut open)
        .collapsible(false)
        .default_size([460.0, 560.0])
        .show(ctx, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("Search the guides")
                    .desired_width(f32::INFINITY),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search the guides")
            });
            let query = search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut any = false;
                    for group in groups {
                        let hits: Vec<&Guide> =
                            group.guides.iter().filter(|g| g.matches(&query)).collect();
                        if hits.is_empty() {
                            continue;
                        }
                        any = true;
                        ui.add_space(8.0);
                        ui.strong(&group.title);
                        for guide in hits {
                            // a search shows what it found; without one the user folds and unfolds
                            let force = (!query.is_empty()).then_some(true);
                            let body = egui::CollapsingHeader::new(&guide.title)
                                .open(force)
                                .show(ui, |ui| guide_body(ui, guide))
                                .body_returned;
                            out.action = out.action.or(body.flatten());
                        }
                    }
                    if !any {
                        ui.add_space(8.0);
                        ui.label("No guide has these words.");
                        if ui.button("Show All Guides").clicked() {
                            search.clear();
                        }
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    if let Some(web) = web {
                        ui.checkbox(&mut web_on, WEB_LABEL).on_hover_text(
                            "When this window opens, the program downloads the texts of the guides. It sends nothing \
                             about you or your designs.",
                        );
                        if let Web::Failed(reason) = web {
                            let weak = ui.visuals().weak_text_color();
                            ui.colored_label(weak, NOT_READ).on_hover_text(reason);
                        }
                    }
                    if ui
                        .button("Copy the Web Address")
                        .on_hover_text(WEB_ADDRESS)
                        .clicked()
                    {
                        ui.ctx().copy_text(WEB_ADDRESS.to_string());
                    }
                });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    st.open = open;
    if web_on == st.web_off {
        out.error = st.set_web_off(!web_on, ctx).err();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_shown_with_its_shortcut_in_brackets() {
        assert_eq!(shown_path(&["Place", "Wire  P, W"]), "Place › Wire (P, W)");
        assert_eq!(
            shown_path(&["File", "Open Project…"]),
            "File › Open Project…"
        );
    }

    #[test]
    fn the_search_takes_every_word_from_titles_sentences_and_paths() {
        let set = parse(BUILT_IN).unwrap();
        let found = |q: &str| -> Vec<&str> {
            let all = set.groups.iter().flat_map(|g| &g.guides);
            all.filter(|g| g.matches(q))
                .map(|g| g.title.as_str())
                .collect()
        };
        assert_eq!(found("gerber"), ["Make the production files"]);
        assert_eq!(found("wire net"), ["Place parts and connect them"]);
        assert!(found("gerber wire").is_empty());
    }

    /// Nothing of the program's own file is left out by the reader (a misspelt name would be), and no two are alike.
    #[test]
    fn the_built_in_file_is_read_completely() {
        let set = parse(BUILT_IN).unwrap();
        let raw: serde_json::Value = serde_json::from_str(BUILT_IN).unwrap();
        let raw: Vec<&serde_json::Value> = raw["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["guides"].as_array().unwrap())
            .collect();
        let all: Vec<&Guide> = set.groups.iter().flat_map(|g| &g.guides).collect();
        assert_eq!(all.len(), raw.len());
        for (g, r) in all.iter().zip(raw) {
            assert_eq!(g.title, r["title"].as_str().unwrap());
            assert_eq!(g.steps.len(), r["steps"].as_array().unwrap().len());
            assert_eq!(g.action.is_some(), r.get("action").is_some());
        }
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a.action.is_none() || a.action != b.action);
            }
        }
    }

    fn titles(text: &str, own: &str) -> Vec<String> {
        let set = parse_for(text, version(own).unwrap()).unwrap();
        let all = set.groups.into_iter().flat_map(|g| g.guides);
        all.map(|g| g.title).collect()
    }

    #[test]
    fn what_this_version_does_not_know_is_left_out() {
        let text = r#"{"format": 1, "revision": 7, "new field": [1], "groups": [
            {"title": "A", "guides": [
                {"title": "plain", "steps": [{"text": "t", "video": "x"}]},
                {"title": "plain", "steps": [{"text": "a second one"}]},
                {"title": "unknown place", "needs": "simulation", "steps": [{"text": "t"}]},
                {"title": "unknown button", "action": "format_disk", "steps": [{"text": "t"}]},
                {"title": "newer", "from": "0.8.400", "steps": [{"text": "t"}]},
                {"title": "older", "until": "0.8.399", "steps": [{"text": "t"}]},
                {"title": "bad limit", "from": "next", "steps": [{"text": "t"}]},
                {"title": "steps", "steps": [{"text": "old", "until": "0.8.399"}, {"text": "new", "from": "0.8.400"}]},
                {"title": "no steps", "steps": []}]},
            {"title": "empty", "guides": []}]}"#;
        assert_eq!(
            titles(text, "0.8.399"),
            ["plain", "unknown button", "older", "steps"]
        );
        assert_eq!(
            titles(text, "0.8.400"),
            ["plain", "unknown button", "newer", "steps"]
        );
        let set = parse_for(text, [0, 8, 400]).unwrap();
        assert_eq!((set.revision, set.groups.len()), (7, 1));
        let g = &set.groups[0].guides;
        assert_eq!(g[0].steps[0].text, "t", "the first of two equal titles");
        assert_eq!(g[1].action, None, "an unknown command has no button");
        assert_eq!(g[3].steps.len(), 1);
        assert_eq!(g[3].steps[0].text, "new");
    }

    #[test]
    fn a_file_that_cannot_be_used_is_an_error() {
        for text in [
            "",
            "<!DOCTYPE html><title>Tracetium</title>",
            r#"{"format": 2, "revision": 9, "chapters": []}"#,
            r#"{"format": 1, "revision": 9, "groups": []}"#,
            r#"{"format": 1, "revision": -1, "groups": []}"#,
            r#"{"format": 1, "revision": 9, "groups": [{"title": "A", "guides": [{"title": "t", "steps": "x"}]}]}"#,
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
        assert!(parse(&" ".repeat(MAX_BYTES + 1)).is_err());
        assert!(parse(&"[".repeat(100_000)).is_err(), "deep nesting");
    }

    #[test]
    fn a_file_too_large_to_draw_is_an_error() {
        let file = |guides: usize, steps: usize, menu: usize, chars: usize| {
            let menu = vec!["m"; menu];
            let step = serde_json::json!({"text": "é".repeat(chars), "menu": menu});
            let guides: Vec<_> = (0..guides)
                .map(|i| serde_json::json!({"title": i.to_string(), "steps": vec![step.clone(); steps]}))
                .collect();
            let groups = [serde_json::json!({"title": "A", "guides": guides})];
            serde_json::json!({"format": 1, "revision": 1, "groups": groups}).to_string()
        };
        assert!(parse(&file(200, 1, 8, 9)).is_ok());
        assert!(parse(&file(1, 30, 1, 600)).is_ok());
        assert!(parse(&file(201, 1, 1, 9)).is_err());
        assert!(parse(&file(1, 31, 1, 9)).is_err());
        assert!(parse(&file(1, 1, 9, 9)).is_err());
        assert!(parse(&file(1, 1, 1, 601)).is_err());
    }
}
