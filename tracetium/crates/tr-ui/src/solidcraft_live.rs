//! Tools › Live Link to SolidCraft… (QUEUE Q-237): the boards and assemblies that are open here, in the design that
//! is open in a running SolidCraft. The window installs the plugin that comes with this program, places a document and
//! shows how the design stands to it; after a save SolidCraft gets the change without a command and without a file in
//! between. What talks to SolidCraft is [`tr_mcad::solidcraft_link`], on a thread of its own.
//!
//! What was changed in SolidCraft is offered in the same window ([`crate::solidcraft_back`]).
//!
//! The files on disk decide, as for Update STEP on Save: a board saved in another program counts as well.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tr_mcad::solidcraft_link::{Do, LiveLink, Place, Plugin, Status};

use crate::solidcraft_back::{self, Back, Offer};
use crate::toast::{Toast, ToastAction, ToastKind};
use crate::{recent, TracetiumApp};

pub const TITLE: &str = "Live Link to SolidCraft";
pub const MENU_LABEL: &str = "Live Link to SolidCraft…";
pub const MENU_HINT: &str =
    "Place this board or assembly in the design that is open in SolidCraft; after a save here it changes there";
pub const PLACE: &str = "Place in SolidCraft";
pub const MOVE: &str = "Move as in Tracetium";
pub const UPDATE: &str = "Update SolidCraft after every save";

const CONNECT: &str = "Start SolidCraft (0.72 or later) and switch on Preferences › Assistant › Agents through MCP › \
     Let AI agents connect. This window connects by itself, on this computer only.";

/// The plugin while SolidCraft is not connected.
pub const PLUGIN_READY: &str =
    "comes with this program; install it here once SolidCraft is connected";
const NO_PLUGIN: &str = "this build of Tracetium comes without it";

/// The plugin package that comes with this program; empty in a build without it (`build.rs`).
static PACKAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/solidcraft_plugin.zip"));
const VERSION: &str = env!("SOLIDCRAFT_PLUGIN_VERSION");

/// There while the update after a save is on.
const FILE: &str = "solidcraft_live.txt";
/// How often SolidCraft and the files are looked at.
const LOOK: Duration = Duration::from_secs(1);

/// What the thread is asked for.
enum Job {
    Install,
    Place(PathBuf, Do),
    /// One board or part of the document back to where the document has it.
    Back(PathBuf, String),
}

/// What the window and the thread tell each other.
#[derive(Default)]
struct Shared {
    docs: Vec<PathBuf>,
    update: bool,
    status: Option<Status>,
    /// What runs now, for the window.
    doing: Option<String>,
    /// The jobs that are not done yet, the running one included.
    open: usize,
    said: Vec<String>,
    /// The status is another one than the application has seen.
    news: bool,
}

struct Worker {
    jobs: Sender<Job>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Worker {
    /// What is placed when the window closes is finished, the rest is not started.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    fn start(ctx: &egui::Context, mut link: LiveLink) -> Worker {
        let (jobs, todo) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (ctx, mine, stopped) = (ctx.clone(), shared.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut wait = Duration::from_millis(50);
            loop {
                match todo.recv_timeout(wait) {
                    Ok(job) => {
                        let said = run(&mut link, job, &mine, &stopped, &ctx);
                        let mut s = lock(&mine);
                        s.said.extend(said);
                        s.open = s.open.saturating_sub(1);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                wait = LOOK;
                let (docs, update) = {
                    let s = lock(&mine);
                    (s.docs.clone(), s.update)
                };
                let (status, said) = link.look(&docs, update);
                let mut s = lock(&mine);
                if !said.is_empty() || s.doing.is_some() || s.status.as_ref() != Some(&status) {
                    ctx.request_repaint();
                }
                s.said.extend(said);
                s.news |= s.status.as_ref() != Some(&status);
                s.status = Some(status);
                // a job asked for during the look waits; it is shown until it is done
                if s.open == 0 {
                    s.doing = None;
                }
            }
        });
        Worker { jobs, shared, stop }
    }

    fn ask(&self, job: Job, doing: &str) {
        self.stop.store(false, Ordering::Relaxed);
        {
            let mut s = lock(&self.shared);
            s.doing = Some(doing.to_string());
            s.open += 1;
        }
        let _ = self.jobs.send(job);
    }
}

fn run(
    link: &mut LiveLink,
    job: Job,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    ctx: &egui::Context,
) -> Vec<String> {
    match job {
        Job::Install => vec![match install(link) {
            Ok(()) => "SolidCraft: the Tracetium plugin is installed".to_string(),
            Err(why) => format!("[Error] SolidCraft: the plugin was not installed: {why}"),
        }],
        Job::Place(doc, what) => {
            let mut go_on = |name: &str, done: usize, of: usize| {
                lock(shared).doing = Some(format!("{name} ({} of {of})…", done + 1));
                ctx.request_repaint();
                !stop.load(Ordering::Relaxed)
            };
            link.place(&doc, what, &mut go_on)
                .unwrap_or_else(|why| vec![format!("[Error] SolidCraft: {why}")])
        }
        Job::Back(doc, name) => link
            .put_back(&doc, &name)
            .unwrap_or_else(|why| vec![format!("[Error] SolidCraft: {why}")]),
    }
}

/// SolidCraft takes a package from a file. It lies in a folder made for it: one that is there already may be of
/// somebody else.
fn install(link: &mut LiveLink) -> Result<(), String> {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let name = format!(
        "tracetium-solidcraft-{}-{}",
        std::process::id(),
        since.as_nanos()
    );
    let dir = std::env::temp_dir().join(name);
    let zip = dir.join("tracetium.zip");
    let failed = |e: std::io::Error| format!("{}: {e}", zip.display());
    std::fs::create_dir(&dir).map_err(failed)?;
    let r = std::fs::write(&zip, PACKAGE)
        .map_err(failed)
        .and_then(|()| link.install_plugin(&zip));
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The link, its window and the choice that is kept.
#[derive(Default)]
pub struct SolidCraftLive {
    pub open: bool,
    /// SolidCraft follows every save.
    update: bool,
    /// The document of the window when the user chose one.
    doc: Option<PathBuf>,
    worker: Option<Worker>,
    pub(crate) back: Back,
}

impl SolidCraftLive {
    pub fn load(dir: Option<&Path>) -> SolidCraftLive {
        SolidCraftLive {
            update: dir.is_some_and(|d| d.join(FILE).is_file()),
            ..Default::default()
        }
    }

    /// Opens the window for `doc`.
    pub(crate) fn show(&mut self, doc: PathBuf) {
        (self.open, self.doc) = (true, Some(doc));
    }

    fn set_update(&mut self, on: bool, dir: Option<&Path>) -> Result<(), String> {
        self.update = on;
        let Some(file) = dir.map(|d| d.join(FILE)) else {
            return Ok(());
        };
        let r = match on {
            true => std::fs::write(&file, "on\n"),
            false if file.exists() => std::fs::remove_file(&file),
            false => Ok(()),
        };
        r.map_err(|e| format!("[Error] {}: {e}", file.display()))
    }
}

/// How many of the rows are in each state: missing, somewhere else, older.
fn counts(rows: &[tr_mcad::solidcraft_link::Row]) -> [usize; 3] {
    let mut n = [0; 3];
    for r in rows {
        match r.place {
            Place::NotThere => n[0] += 1,
            Place::Elsewhere => n[1] += 1,
            Place::Older(_) => n[2] += 1,
            Place::Same => {}
        }
    }
    n
}

/// The folder the design has to be saved in so that SolidCraft may read `files` when it is opened again; `None`: it is
/// saved in such a folder, or there is none.
fn folder_for(design: Option<&Path>, files: &[PathBuf]) -> Option<PathBuf> {
    let files: Vec<PathBuf> = files.iter().map(|f| recent::canonical(f)).collect();
    let holds_all = |d: &&Path| files.iter().all(|f| f.starts_with(d));
    let folder = files.first()?.ancestors().skip(1).find(holds_all)?;
    let at = design.map(recent::canonical);
    match at.as_deref().and_then(Path::parent) {
        Some(d) if holds_all(&d) => None,
        // the root of a drive is no place for a design
        _ => folder.parent().map(|_| folder.to_path_buf()),
    }
}

/// The toast about what was done; the lines are in Messages.
fn toast_of(said: &[String]) -> Option<Toast> {
    let any = |mark: &str| said.iter().any(|l| l.starts_with(mark));
    let done: Vec<&String> = said.iter().filter(|l| !l.starts_with('[')).collect();
    let (text, kind) = match &done[..] {
        _ if any("[Error]") => (
            "SolidCraft: not everything was done".to_string(),
            ToastKind::Error,
        ),
        _ if any("[Warning]") => (
            "SolidCraft: done with a warning".to_string(),
            ToastKind::Warning,
        ),
        [] => return None,
        [one] => (one.to_string(), ToastKind::Ok),
        all => (format!("SolidCraft: {} changes", all.len()), ToastKind::Ok),
    };
    Some(Toast::new(text, kind).with_action("Show", ToastAction::ShowMessages))
}

impl TracetiumApp {
    /// The documents the link knows: the open assemblies and the boards of the open project; `true`: unsaved changes.
    fn solidcraft_docs(&self) -> Vec<(PathBuf, bool)> {
        let mut docs: Vec<(PathBuf, bool)> = self
            .assembly_docs
            .values()
            .map(|d| (d.path.clone(), d.is_dirty()))
            .collect();
        if let Some(p) = &self.project {
            docs.extend(p.boards.keys().map(|b| (p.resolve(b), p.is_dirty(b))));
        }
        docs
    }

    /// The document in front: the assembly, else the board.
    pub(crate) fn mcad_front(&self) -> Option<PathBuf> {
        let assembly = |k: String| self.assembly_docs.get(&k).map(|d| d.path.clone());
        let board = || Some(self.project.as_ref()?.resolve(self.active_board.as_ref()?));
        self.focused_assembly()
            .and_then(assembly)
            .or_else(board)
            .or_else(|| self.assembly_target().ok().and_then(assembly))
    }

    /// Opens the window for the document in front.
    pub(crate) fn open_solidcraft_live(&mut self) {
        self.solidcraft.open = true;
        self.solidcraft.doc = self.mcad_front();
    }

    /// The item of the Tools and the Assembly menu.
    pub(crate) fn solidcraft_live_item(&mut self, ui: &mut egui::Ui) {
        if ui.button(MENU_LABEL).on_hover_text(MENU_HINT).clicked() {
            self.open_solidcraft_live();
            ui.close();
        }
    }

    /// Every frame: hands the open documents to the thread, takes what it said and draws the window.
    pub(crate) fn solidcraft_live_poll(&mut self, ctx: &egui::Context) {
        if !self.solidcraft.open && !self.solidcraft.update {
            // the running command ends, then the thread
            self.solidcraft.worker = None;
            self.solidcraft.back.preview.clear();
            return;
        }
        let docs = self.solidcraft_docs();
        let live = &mut self.solidcraft;
        let worker = live
            .worker
            .get_or_insert_with(|| Worker::start(ctx, LiveLink::new(VERSION)));
        let (said, news) = {
            let mut s = lock(&worker.shared);
            s.docs = docs.iter().map(|(d, _)| d.clone()).collect();
            s.update = live.update;
            let news = std::mem::take(&mut s.news).then(|| s.status.clone());
            (std::mem::take(&mut s.said), news.flatten())
        };
        let news = news.and_then(|status| self.solidcraft_news(&status));
        if let Some(t) = toast_of(&said) {
            self.toast = Some(t);
        }
        self.messages.extend(said);
        self.solidcraft.back.preview.clear();
        if let Some((doc, text)) = news.filter(|_| !self.solidcraft.open) {
            self.messages.push(format!("[Info] {text}"));
            let look = ToastAction::SolidCraft(doc);
            self.toast = Some(Toast::new(text, ToastKind::Warning).with_action("Look", look));
        }
        if self.solidcraft.open {
            self.solidcraft_live_window(ctx, &docs);
        }
    }

    fn solidcraft_live_window(&mut self, ctx: &egui::Context, docs: &[(PathBuf, bool)]) {
        let front = self.mcad_front();
        let live = &mut self.solidcraft;
        if !docs.iter().any(|(d, _)| Some(d) == live.doc.as_ref()) {
            live.doc = front;
        }
        let Some(worker) = &live.worker else { return };
        let (status, doing) = {
            let s = lock(&worker.shared);
            (s.status.clone(), s.doing.clone())
        };
        let doc = live.doc.clone();
        let offers = match (&doc, &status) {
            (Some(doc), Some(status)) => self.solidcraft_offers(doc, status),
            _ => Vec::new(),
        };
        let outline = |o: &Offer| match &o.what {
            solidcraft_back::What::Outline(new, Some(board)) => Some((board.clone(), new.clone())),
            _ => None,
        };
        let live = &mut self.solidcraft;
        live.back.preview = offers.iter().filter_map(outline).collect();
        let Some(worker) = &live.worker else { return };
        let mut answer = None;
        let mut open = true;
        let mut update = live.update;
        let mut to_open = None;
        let mut ask = None;
        let shown = crate::dialog_window(ctx, TITLE)
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 480.0])
            .show(ctx, |ui| {
                ui.label(
                    "Boards and assemblies stand in the design that is open in SolidCraft, read straight from the \
                     project. What you draw in SolidCraft stays.",
                );
                ui.add_space(6.0);
                let connected = status.as_ref().is_some_and(|s| s.connected);
                step_solidcraft(ui, status.as_ref());
                ui.add_space(6.0);
                let plugin = status.as_ref().filter(|s| s.connected).map(|s| &s.plugin);
                if step_plugin(ui, plugin, doing.is_none()) {
                    ask = Some((Job::Install, "Installing the plugin…"));
                }
                ui.add_space(6.0);
                let idle = doing.is_none();
                let place = document(ui, docs, &mut live.doc, status.as_ref(), idle, &mut to_open, |ui| {
                    answer = solidcraft_back::show(ui, &offers, idle);
                });
                if let (Some(what), Some(doc)) = (place, &live.doc) {
                    ask = Some((Job::Place(doc.clone(), what), "Placing…"));
                }
                ui.add_space(6.0);
                ui.checkbox(&mut update, UPDATE).on_hover_text(
                    "A saved board or assembly changes in SolidCraft by itself, also while this window is closed",
                );
                if let Some(d) = doing.as_ref().filter(|_| connected) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(d);
                        if ui.button("Stop").on_hover_text("What is placed already stays").clicked() {
                            worker.stop.store(true, Ordering::Relaxed);
                        }
                    });
                }
            });
        crate::esc_closes(ctx, &shown, &mut open);
        if let Some((job, doing)) = ask {
            // who places a document wants it to follow; it can be switched off below
            update |= matches!(job, Job::Place(_, Do::Add));
            worker.ask(job, doing);
        }
        live.open = open;
        if update != live.update {
            let r = live.set_update(update, self.config_dir.as_deref());
            self.messages.extend(r.err());
        }
        if let Some(what) = to_open {
            self.open_from_window(what);
        }
        let Some((doc, answer)) = doc.zip(answer) else {
            return;
        };
        if let Some(name) = self.solidcraft_answer(&doc, answer) {
            if let Some(worker) = &self.solidcraft.worker {
                worker.ask(Job::Back(doc, name), "Putting it back…");
            }
        }
    }
}

fn step(ui: &mut egui::Ui, name: &str, done: bool, state: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(name);
        let mut text = egui::RichText::new(state);
        if done {
            text = text.color(crate::theme::palette(ui.ctx()).ok);
        }
        ui.label(text);
    });
}

fn step_solidcraft(ui: &mut egui::Ui, status: Option<&Status>) {
    match status {
        None => step(ui, "SolidCraft", false, "looking for it…"),
        Some(s) if !s.connected => {
            step(ui, "SolidCraft", false, "not connected");
            ui.label(CONNECT);
        }
        Some(s) => {
            step(
                ui,
                "SolidCraft",
                true,
                &format!("connected, design in front: {}", s.design),
            );
            if let Some(why) = &s.trouble {
                ui.colored_label(ui.visuals().warn_fg_color, why);
            }
        }
    }
}

/// `plugin`: `None` while SolidCraft is not connected. `true`: install it.
fn step_plugin(ui: &mut egui::Ui, plugin: Option<&Plugin>, idle: bool) -> bool {
    let (state, button) = match plugin {
        None if PACKAGE.is_empty() => (NO_PLUGIN, None),
        None => (PLUGIN_READY, None),
        Some(Plugin::Unknown) => ("looking for it…", None),
        Some(Plugin::Ready) => ("installed", None),
        Some(Plugin::Missing) if PACKAGE.is_empty() => (NO_PLUGIN, None),
        Some(Plugin::Missing) => (
            "not installed yet; it reads the boards inside SolidCraft",
            Some("Install Plugin"),
        ),
        Some(Plugin::Other(_)) => (
            "installed, from another version of Tracetium",
            Some("Update Plugin"),
        ),
        Some(Plugin::Off) => ("switched off in SolidCraft: Preferences › Plugins", None),
    };
    step(
        ui,
        "Tracetium plugin",
        plugin == Some(&Plugin::Ready),
        state,
    );
    button.is_some_and(|b| ui.add_enabled(idle, egui::Button::new(b)).clicked())
}

/// What a window with no board or assembly to work with can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Open {
    Project,
    Assembly,
    NewAssembly,
}

/// The buttons for [`Open`]; the answer is the clicked one.
pub(crate) fn open_buttons(ui: &mut egui::Ui) -> Option<Open> {
    let new = "A new .TrMbd file: boards of several projects and the connections between them";
    let buttons = [
        (
            "Open a Project…",
            "Its boards can be chosen here once they are open",
            Open::Project,
        ),
        (
            "Open Assembly…",
            "Open a .TrMbd multi-board assembly",
            Open::Assembly,
        ),
        ("Create Assembly…", new, Open::NewAssembly),
    ];
    let row = ui.horizontal_wrapped(|ui| {
        let clicked = |(label, hint, open)| {
            let button = ui.button(label).on_hover_text(hint);
            button.clicked().then_some(open)
        };
        buttons.map(clicked).into_iter().flatten().next()
    });
    row.inner
}

impl TracetiumApp {
    pub(crate) fn open_from_window(&mut self, what: Open) {
        match what {
            Open::Project => self.start_browse_open(),
            Open::Assembly => self.start_open_assembly(),
            Open::NewAssembly => self.open_new_assembly(),
        }
    }
}

/// The document of the window and how the design stands to it; the answer is what to do with it.
fn document(
    ui: &mut egui::Ui,
    docs: &[(PathBuf, bool)],
    chosen: &mut Option<PathBuf>,
    status: Option<&Status>,
    idle: bool,
    to_open: &mut Option<Open>,
    offers: impl FnOnce(&mut egui::Ui),
) -> Option<Do> {
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let Some(doc) = chosen.clone() else {
        ui.label("Open a board or a multi-board assembly to place it in SolidCraft.");
        *to_open = open_buttons(ui);
        return None;
    };
    ui.horizontal(|ui| {
        ui.strong("Document");
        egui::ComboBox::from_id_salt("solidcraft_doc")
            .selected_text(name(&doc))
            .show_ui(ui, |ui| {
                for (d, _) in docs {
                    ui.selectable_value(chosen, Some(d.clone()), name(d));
                }
            });
    });
    if docs.iter().any(|(d, dirty)| *d == doc && *dirty) {
        ui.label("It has unsaved changes; they reach SolidCraft when you save.");
    }
    let status = status?;
    let state = match status.docs.get(&doc)? {
        Ok(s) => s,
        Err(why) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return None;
        }
    };
    for l in &state.left_out {
        ui.colored_label(ui.visuals().warn_fg_color, l);
    }
    if !status.connected {
        return None;
    }
    let mut what = None;
    let [missing, moved, _] = counts(&state.rows);
    let readable = matches!(status.plugin, Plugin::Ready | Plugin::Other(_));
    ui.horizontal(|ui| {
        let on = idle && readable && missing > 0;
        let why = match () {
            () if !readable => "Install the plugin first",
            () if !idle => "Wait until the running command is done",
            () => "Everything of this document is in the design",
        };
        let place = ui
            .add_enabled(on, egui::Button::new(PLACE))
            .on_hover_text("Add what the design in front does not have of this document, where the assembly has it")
            .on_disabled_hover_text(why);
        if place.clicked() {
            what = Some(Do::Add);
        }
        if moved > 0 {
            let r = ui
                .add_enabled(idle, egui::Button::new(MOVE))
                .on_hover_text("Put what stands elsewhere in the design back to where the assembly has it");
            if r.clicked() {
                what = Some(Do::Move);
            }
        }
    });
    offers(ui);
    let files: Vec<PathBuf> = state.rows.iter().map(|r| r.file.clone()).collect();
    if let Some(folder) = folder_for(status.design_file.as_deref(), &files) {
        ui.label(format!(
            "Save the SolidCraft design in this folder, so that SolidCraft may read the boards when it is opened \
             again:\n{}",
            folder.display()
        ));
    }
    egui::ScrollArea::vertical()
        .max_height(220.0)
        .show(ui, |ui| {
            egui::Grid::new("solidcraft_rows")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for r in &state.rows {
                        ui.label(&r.name)
                            .on_hover_text(r.file.display().to_string());
                        let (text, warn) = match &r.place {
                            Place::NotThere => ("not in the design", false),
                            Place::Same => ("up to date", false),
                            Place::Elsewhere => ("in another place than here", true),
                            Place::Older(why) if why.is_empty() => ("changed here since", true),
                            Place::Older(why) => (why.as_str(), true),
                        };
                        let label = egui::RichText::new(text);
                        ui.add(
                            egui::Label::new(if warn {
                                label.color(ui.visuals().warn_fg_color)
                            } else {
                                label
                            })
                            .wrap(),
                        );
                        ui.end_row();
                    }
                });
        });
    what
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_belongs_above_all_boards() {
        let p = |s: &str| PathBuf::from(s);
        let files = [p("/w/car/Power/P.PcbDoc"), p("/w/car/Control/C.PcbDoc")];
        assert_eq!(folder_for(None, &files), Some(p("/w/car")));
        assert_eq!(
            folder_for(Some(&p("/w/car/Car/m.sc")), &files),
            Some(p("/w/car"))
        );
        assert_eq!(folder_for(Some(&p("/w/car/m.sc")), &files), None);
        assert_eq!(folder_for(Some(&p("/w/m.sc")), &files), None);
        // no folder in common but the root
        assert_eq!(
            folder_for(None, &[p("/a/P.PcbDoc"), p("/b/C.PcbDoc")]),
            None
        );
        assert_eq!(folder_for(None, &[]), None);
    }

    #[test]
    fn the_choice_is_kept() {
        let dir = std::env::temp_dir().join(format!("tr-solidcraft-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = SolidCraftLive::load(Some(&dir));
        assert!(!s.update);
        for on in [true, false, false] {
            s.set_update(on, Some(&dir)).unwrap();
            assert_eq!(SolidCraftLive::load(Some(&dir)).update, on);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_warning_is_not_told_as_a_success() {
        let s = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(toast_of(&[]), None);
        assert_eq!(toast_of(&s(&["[Info] x"])), None);
        assert_eq!(
            toast_of(&s(&["SolidCraft: a moved"])).unwrap().text,
            "SolidCraft: a moved"
        );
        assert_eq!(
            toast_of(&s(&["a", "[Warning] b"])).unwrap().kind,
            ToastKind::Warning
        );
        assert_eq!(
            toast_of(&s(&["a", "[Warning] b", "[Error] c"]))
                .unwrap()
                .kind,
            ToastKind::Error
        );
    }
}
