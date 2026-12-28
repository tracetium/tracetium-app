//! Project › Compare Versions… (QUEUE Q-505): two files of one kind, or the open document as it is in the editor
//! against its saved file, drawn over each other with the differences marked, listed and exported.
//!
//! * This module: the choice of the two versions, reading and comparing them on a worker thread, and the commands.
//! * [`read`]: reading a version from its file, with what the reader could not use of it.
//! * [`picture`]: how the two versions and the marks are drawn (the window and the report).
//! * [`window`]: the list, the fade between the versions, the way from difference to difference.
//! * [`report`]: Export Report….
//!
//! The comparison itself is `tr_edit::versions`. Comparing changes neither the open document nor a file; only Export
//! Report… writes, and only its own page. The look is our own choice; how the reference tool draws a graphical
//! comparison is not measured (UNVERIFIED).
//!
//! Licence: MIT OR Apache-2.0.

mod picture;
mod read;
mod report;
mod window;

pub use picture::Look;
pub(crate) use read::{gaps_of, said as said_gaps, Gap};
pub use window::CompareWindow;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use tr_edit::versions::{Change, Detail, Difference, ObjRef};
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::{Board, Rect};
use tr_render::board::BoardScene;
use tr_render::sheet::DecodedImage;

/// The kind of a document that can be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sheet,
    Board,
}

impl Kind {
    fn of(path: &str) -> Option<Kind> {
        let l = path.to_ascii_lowercase();
        if l.ends_with(".schdoc") || l.ends_with(".kicad_sch") {
            Some(Kind::Sheet)
        } else if l.ends_with(".pcbdoc") || l.ends_with(".kicad_pcb") {
            Some(Kind::Board)
        } else {
            None
        }
    }
    fn word(self) -> &'static str {
        match self {
            Kind::Sheet => "a schematic sheet",
            Kind::Board => "a board",
        }
    }
}

/// What one side of the comparison is read from.
enum Source {
    File,
    Sheet(Box<Sheet>),
    Board(Box<Board>),
}

/// One side: where it comes from and what the window calls it.
struct Side {
    name: String,
    /// The file (also of an open document: its embedded pictures are read from there).
    path: PathBuf,
    source: Source,
    /// The open document has changes that are not in the file.
    edited: bool,
}

/// One version, ready to be drawn.
pub(crate) enum Content {
    Sheet(Box<Sheet>),
    Board(Box<Board>, Box<BoardScene>),
}

/// A version in the window.
pub(crate) struct Version {
    pub name: String,
    pub path: PathBuf,
    pub content: Content,
    images: Vec<DecodedImage>,
    unreadable: Vec<String>,
    /// What of its file could not be read, so it is not compared.
    pub gaps: Vec<Gap>,
}

/// A difference and the boxes of its object in both versions.
pub struct Row {
    pub diff: Difference,
    pub old_box: Option<Rect>,
    pub new_box: Option<Rect>,
}

/// Two versions and what differs.
pub struct Comparison {
    pub(crate) old: Version,
    pub(crate) new: Version,
    pub rows: Vec<Row>,
    /// Both files hold the same, not only what is compared.
    identical: bool,
}

/// What can be said without any difference.
#[derive(Clone, Copy, PartialEq)]
enum NoDifference {
    /// The two versions are the same.
    Same,
    /// Nothing that is compared differs; whether the rest does is not known.
    Compared,
    /// A part of a file could not be read.
    Incomplete,
}

impl NoDifference {
    fn sentence(self) -> &'static str {
        match self {
            NoDifference::Same => "No differences. The two versions are the same.",
            NoDifference::Compared => {
                "No differences found in what is compared. The rest of the two versions may differ."
            }
            NoDifference::Incomplete => {
                "No differences in what could be read. The versions may still differ, see above."
            }
        }
    }
}

impl Comparison {
    /// `None` when there are differences.
    fn no_difference(&self) -> Option<NoDifference> {
        let sure = match (self.identical, self.incomplete().is_empty()) {
            (_, false) => NoDifference::Incomplete,
            (false, true) => NoDifference::Compared,
            (true, true) => NoDifference::Same,
        };
        self.rows.is_empty().then_some(sure)
    }

    /// One line for each version whose file could not be read as a whole.
    pub fn incomplete(&self) -> Vec<String> {
        let of = |v: &Version| read::said(&v.name, &v.gaps);
        [&self.old, &self.new].into_iter().filter_map(of).collect()
    }

    /// "3 differences (1 removed, 2 changed)"; without one, "no differences" only when the versions are the same.
    fn counted(&self) -> String {
        match self.no_difference() {
            Some(NoDifference::Compared) => "no differences found in what is compared".to_string(),
            Some(NoDifference::Incomplete) => "no differences in what could be read".to_string(),
            Some(NoDifference::Same) | None => counted(&self.rows),
        }
    }
}

/// Project › Compare Versions…: which two versions.
#[derive(Debug, Clone, Default)]
pub struct Chooser {
    /// The open sheet or board (`None`: there is none, both versions are files).
    pub doc: Option<String>,
    /// The document has no saved file yet.
    unsaved: bool,
    /// The new version is the open document, not a file.
    pub new_open: bool,
    pub new_path: String,
    /// The old version is the saved file of the open document, not another file.
    pub old_saved: bool,
    pub old_path: String,
    pub error: Option<String>,
}

impl Chooser {
    /// Why Compare cannot run yet.
    fn missing(&self) -> Option<&'static str> {
        if !self.old_saved && self.old_path.trim().is_empty() {
            Some("Choose the file of the old version")
        } else if !self.new_open && self.new_path.trim().is_empty() {
            Some("Choose the file of the new version")
        } else {
            None
        }
    }
}

/// The comparison that is being made.
pub struct Job {
    rx: mpsc::Receiver<Result<Comparison, String>>,
    chooser: Chooser,
}

/// Everything Compare Versions keeps in the app; at most one of the three is there.
#[derive(Default)]
pub struct CompareVersions {
    pub choose: Option<Chooser>,
    pub job: Option<Job>,
    pub window: Option<CompareWindow>,
}

impl CompareVersions {
    /// The open document that is offered or drawn as one of the versions.
    pub fn doc(&self) -> Option<&String> {
        let job = self.job.as_ref().map(|j| &j.chooser);
        let chosen = self.choose.as_ref().or(job).and_then(|c| c.doc.as_ref());
        chosen.or_else(|| self.window.as_ref().and_then(CompareWindow::doc))
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// The sheet as it would be read from its saved file – an edit sets values that a record carries only when it is
/// written – and the id each of its objects has in `sheet`.
pub(crate) fn stored_sheet(sheet: &Sheet) -> Result<(Sheet, Vec<SchId>), String> {
    let bytes = tr_io_refeda::schdoc::write_file_header(sheet);
    let mut stored = tr_io_refeda::schdoc::parse_file_header(&sheet.file_name, &bytes)
        .map_err(|e| format!("the open sheet cannot be compared: {e}"))?;
    stored.additional = sheet.additional.clone();
    let live = sheet.objects.iter().filter(|o| !o.deleted).map(|o| o.id);
    Ok((stored, live.collect()))
}

fn load(side: Side) -> Result<Version, String> {
    let kicad = crate::kicad::is_kicad_file(&side.path);
    let mut gaps = Vec::new();
    let content = match (&side.source, kicad) {
        (Source::Sheet(s), true) => Content::Sheet(s.clone()),
        (Source::Sheet(s), false) => Content::Sheet(Box::new(stored_sheet(s)?.0)),
        (Source::Board(b), _) => board_content(Board::clone(b)),
        (Source::File, _) => {
            let (model, not_read) = read::file(&side.path)?;
            gaps = not_read;
            match model {
                read::Model::Sheet(s) => Content::Sheet(s),
                read::Model::Board(b) => board_content(*b),
            }
        }
    };
    if !matches!(side.source, Source::File) {
        // the open document has the same gaps as the file it was read from
        gaps = gaps_of(&side.path);
    }
    let (mut images, mut unreadable) = Default::default();
    if matches!(content, Content::Sheet(_)) && !kicad {
        let notes;
        (images, unreadable, notes) = crate::sheet_images::decoded(&side.path);
        gaps.extend(notes.into_iter().map(Gap::from));
        let lost = |n: &String| format!("the embedded picture {n} cannot be decoded");
        gaps.extend(unreadable.iter().map(lost).map(Gap::from));
    }
    Ok(Version {
        name: side.name,
        path: side.path,
        content,
        images,
        unreadable,
        gaps,
    })
}

fn board_content(board: Board) -> Content {
    let scene = tr_render::board::build_scene(&board);
    Content::Board(Box::new(board), Box::new(scene))
}

/// Read both sides and compare them (on the worker thread).
fn compare(old: Side, new: Side) -> Result<Comparison, String> {
    let unedited = !old.edited && !new.edited;
    let (mut old, mut new) = (load(old)?, load(new)?);
    read::drop_same(&mut old.gaps, &mut new.gaps);
    let diffs = match (&old.content, &new.content) {
        (Content::Sheet(a), Content::Sheet(b)) => {
            let mut v = tr_edit::versions::sheets(a, b);
            replaced_pictures(a, b, &old, &new, &mut v);
            v
        }
        (Content::Board(a, _), Content::Board(b, _)) => tr_edit::versions::boards(a, b),
        _ => return Err("A schematic sheet and a board cannot be compared.".to_string()),
    };
    // only asked when nothing was found
    let identical = diffs.is_empty() && unedited && read::same_files(&old.path, &new.path);
    let rows = diffs
        .into_iter()
        .map(|diff| Row {
            old_box: diff.old.and_then(|r| picture::box_of(&old.content, r)),
            new_box: diff.new.and_then(|r| picture::box_of(&new.content, r)),
            diff,
        })
        .collect();
    Ok(Comparison {
        old,
        new,
        rows,
        identical,
    })
}

/// An embedded picture that was replaced under its old name: the record on the sheet stays the same, so only the
/// pixels tell.
fn replaced_pictures(
    a: &Sheet,
    b: &Sheet,
    old: &Version,
    new: &Version,
    diffs: &mut Vec<Difference>,
) {
    let find = |v: &Version, name: &str| {
        v.images
            .iter()
            .find(|i| i.0.eq_ignore_ascii_case(name))
            .map(|i| (i.1, i.2, i.3.clone()))
    };
    let pictures = |s: &Sheet| -> Vec<(SchId, String, tr_model::Point)> {
        s.objects
            .iter()
            .filter(|o| o.kind == SchKind::Image && !o.deleted)
            .filter_map(|o| Some((o.id, o.props.get("FileName")?.to_string(), o.location)))
            .collect()
    };
    let before = pictures(a);
    for (id, name, at) in pictures(b) {
        let Some((old_id, ..)) = before.iter().find(|(_, n, p)| *n == name && *p == at) else {
            continue;
        };
        let (was, is) = (find(old, &name), find(new, &name));
        if was.is_none() || is.is_none() || was == is {
            continue;
        }
        let said = Detail {
            what: "picture replaced".to_string(),
            old: String::new(),
            new: String::new(),
        };
        let mine = Some(ObjRef::Sheet(id));
        match diffs.iter_mut().find(|d| d.new == mine) {
            Some(d) => d.details.push(said),
            None => diffs.push(Difference {
                change: Change::Changed,
                kind: "Image".to_string(),
                name,
                details: vec![said],
                old: Some(ObjRef::Sheet(*old_id)),
                new: mine,
                at: Some(at),
            }),
        }
    }
}

impl crate::TracetiumApp {
    /// Project › Compare Versions…: choose the two versions. An open sheet or board is offered as the new version
    /// and its saved file as the old one.
    pub fn compare_versions_command(&mut self) {
        let doc = self
            .active_doc
            .clone()
            .filter(|d| self.project.is_some() && Kind::of(d).is_some());
        let unsaved = match (&doc, &self.project) {
            (Some(d), Some(p)) => p.new_docs.contains_key(d) || !p.resolve(d).is_file(),
            _ => false,
        };
        self.compare_versions = CompareVersions {
            choose: Some(Chooser {
                new_open: doc.is_some(),
                old_saved: doc.is_some() && !unsaved,
                doc,
                unsaved,
                ..Default::default()
            }),
            ..Default::default()
        };
    }

    /// Compare `doc` as it is in the editor with its saved file or with the file `other`, without asking.
    pub(crate) fn compare_versions_of(&mut self, doc: &str, other: &str) {
        self.compare_versions = CompareVersions {
            choose: Some(Chooser {
                doc: Some(doc.to_string()),
                new_open: true,
                old_saved: other.trim().is_empty(),
                old_path: other.to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.compare_try();
    }

    /// Start the comparison; a reason why not goes into the window of the choice.
    fn compare_try(&mut self) {
        if let Err(e) = self.compare_versions_start() {
            if let Some(c) = self.compare_versions.choose.as_mut() {
                c.error = Some(e);
            }
        }
    }

    /// The menu item (Project menu).
    pub(crate) fn compare_versions_menu(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("Compare Versions…")
            .on_hover_text(
                "Draw two versions of a sheet or a board over each other and list what was added, removed or changed",
            )
            .clicked()
        {
            self.compare_versions_command();
            ui.close();
        }
    }

    /// A path typed into the window: absolute, or relative to the project folder.
    fn compare_path(&self, typed: &str) -> Result<PathBuf, String> {
        let clean = crate::open_input::clean_input(typed).ok_or("Type the path of a file.")?;
        let path = PathBuf::from(clean);
        match &self.project {
            _ if path.is_absolute() => Ok(path),
            Some(p) => Ok(p.dir.join(path)),
            None => Err("Type the whole path: no project is open.".to_string()),
        }
    }

    /// The open document as it is in the editor.
    fn compare_open(&mut self, doc: &str) -> Result<Side, String> {
        let p = self.project.as_mut().ok_or("No project is open.")?;
        let path = p.resolve(doc);
        let source = match Kind::of(doc) {
            Some(Kind::Board) => {
                let lb = p.load_board(doc).as_ref().map_err(Clone::clone)?;
                Source::Board(Box::new(lb.board().clone()))
            }
            Some(Kind::Sheet) => Source::Sheet(Box::new(p.load(doc)?.clone())),
            None => return Err(format!("{doc} is no sheet or board.")),
        };
        Ok(Side {
            name: format!("{} (in the editor)", crate::tab_name(doc)),
            path,
            source,
            edited: p.is_dirty(doc),
        })
    }

    /// Compare in the Compare Versions window: start the comparison. `Err`: why it cannot start.
    pub fn compare_versions_start(&mut self) -> Result<(), String> {
        let c = self
            .compare_versions
            .choose
            .clone()
            .ok_or("The Compare Versions window is not open.")?;
        if let Some(why) = c.missing() {
            return Err(format!("{why}."));
        }
        let doc = c.doc.clone().unwrap_or_default();
        let file = |path: PathBuf, note: &str| Side {
            name: format!("{}{note}", file_name(&path)),
            path,
            source: Source::File,
            edited: false,
        };
        let new = if c.new_open {
            self.compare_open(&doc)?
        } else {
            file(self.compare_path(&c.new_path)?, "")
        };
        let old = if c.old_saved {
            let p = self.project.as_ref().ok_or("No project is open.")?;
            file(p.resolve(&doc), " (saved)")
        } else {
            file(self.compare_path(&c.old_path)?, "")
        };
        let kind = |s: &Side| {
            Kind::of(&s.path.to_string_lossy())
                .ok_or_else(|| format!("{} is no schematic sheet or board.", file_name(&s.path)))
        };
        let (a, b) = (kind(&old)?, kind(&new)?);
        if a != b {
            return Err(format!(
                "{} is {}, {} is {}. Only two documents of one kind can be compared.",
                file_name(&old.path),
                a.word(),
                file_name(&new.path),
                b.word()
            ));
        }
        let (tx, rx) = mpsc::channel();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("compare-versions".into())
            .spawn(move || {
                let _ = tx.send(compare(old, new));
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            })
            .map_err(|e| format!("The comparison could not start ({e})."))?;
        self.compare_versions = CompareVersions {
            job: Some(Job { rx, chooser: c }),
            ..Default::default()
        };
        Ok(())
    }

    /// Take the result of a finished comparison; `wait`: stay until it is there (tests, the UI driver).
    pub fn compare_versions_take(&mut self, wait: bool) {
        let Some(job) = self.compare_versions.job.take() else {
            return;
        };
        let stopped = || Err("The comparison stopped without a result.".to_string());
        let result = if wait {
            job.rx.recv().unwrap_or_else(|_| stopped())
        } else {
            match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => {
                    self.compare_versions.job = Some(job);
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => stopped(),
            }
        };
        match result {
            Ok(c) => {
                self.messages.push(format!(
                    "Compare Versions: {} and {}: {}",
                    c.old.name,
                    c.new.name,
                    c.counted()
                ));
                let gaps = c.incomplete().into_iter();
                self.messages
                    .extend(gaps.map(|g| format!("[Warning] Compare Versions: {g}")));
                self.compare_versions.window = Some(CompareWindow::new(c, job.chooser));
            }
            Err(e) => {
                self.messages.push(format!("[Error] Compare Versions: {e}"));
                self.compare_versions.choose = Some(Chooser {
                    error: Some(e),
                    ..job.chooser
                });
            }
        }
    }

    /// The window of the command: the choice, the wait, the result.
    pub(crate) fn compare_versions_window(&mut self, ui: &mut egui::Ui) {
        self.compare_versions_take(false);
        self.compare_choose_window(ui);
        self.compare_wait_window(ui);
        self.compare_result_window(ui);
    }

    fn compare_choose_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut c) = self.compare_versions.choose.take() else {
            return;
        };
        let can_browse = self.file_picker.is_some();
        let (mut open, mut go, mut cancel) = (true, false, false);
        let mut browse = None;
        let dlg = crate::dialog_window(ui.ctx(), "Compare Versions")
            .id(egui::Id::new("compare_versions_choose"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(620.0)
            .show(ui.ctx(), |ui| {
                ui.label("Two versions of one schematic sheet or one board:");
                ui.add_space(4.0);
                let name = c.doc.as_deref().map(crate::tab_name).unwrap_or_default();
                let no_doc = "Open a sheet or a board to compare it as it is in the editor";
                ui.strong("Old version");
                let saved = if name.is_empty() {
                    "Saved file of the open document".to_string()
                } else {
                    format!("Saved file of {name}")
                };
                let why = if c.unsaved {
                    "The document was not saved yet"
                } else {
                    no_doc
                };
                let can = c.doc.is_some() && !c.unsaved;
                source_rows(ui, &saved, can, why, &mut c.old_saved);
                if path_row(ui, "old", &mut c.old_saved, &mut c.old_path, can_browse) {
                    browse = Some(false);
                }
                ui.add_space(6.0);
                ui.strong("New version");
                let editor = if name.is_empty() {
                    "Open document as it is in the editor".to_string()
                } else {
                    format!("{name} as it is in the editor")
                };
                let can = c.doc.is_some();
                source_rows(ui, &editor, can, no_doc, &mut c.new_open);
                if path_row(ui, "new", &mut c.new_open, &mut c.new_path, can_browse) {
                    browse = Some(true);
                }
                if let Some(e) = &c.error {
                    ui.add_space(4.0);
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.separator();
                let missing = c.missing();
                ui.horizontal(|ui| {
                    go |= ui
                        .add_enabled(missing.is_none(), egui::Button::new("Compare"))
                        .on_disabled_hover_text(missing.unwrap_or_default())
                        .clicked();
                    cancel |= ui.button("Cancel").clicked();
                    ui.weak(missing.unwrap_or("Nothing is saved or changed."));
                });
                go |= missing.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if let (Some(new), Some(pick)) = (browse, self.file_picker) {
            let start = self.project.as_ref().map(|p| p.dir.clone());
            match pick(start.as_deref()) {
                Ok(Some(f)) => {
                    let to = if new {
                        &mut c.new_path
                    } else {
                        &mut c.old_path
                    };
                    *to = f.to_string_lossy().to_string();
                    c.error = None;
                }
                Ok(None) => {}
                Err(e) => c.error = Some(e),
            }
        }
        self.compare_versions.choose = Some(c);
        if go {
            self.compare_try();
        }
    }

    fn compare_wait_window(&mut self, ui: &mut egui::Ui) {
        if self.compare_versions.job.is_none() {
            return;
        }
        let (mut open, mut cancel) = (true, false);
        let dlg = crate::dialog_window(ui.ctx(), "Compare Versions")
            .id(egui::Id::new("compare_versions_wait"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Comparing the two versions…");
                });
                cancel = ui.button("Cancel").clicked();
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if cancel || !open {
            // the thread ends by itself, nobody takes its result
            self.compare_versions.job = None;
        }
    }
}

/// The two radio rows of one version: the open document (or its file), or another file.
fn source_rows(ui: &mut egui::Ui, own: &str, can: bool, why: &str, picked: &mut bool) {
    *picked &= can;
    ui.add_enabled_ui(can, |ui| {
        ui.radio_value(picked, true, own)
            .on_disabled_hover_text(why);
    });
}

/// The radio row of a file with its path; a click into the path picks the row. Returns true for Browse….
fn path_row(
    ui: &mut egui::Ui,
    side: &str,
    own: &mut bool,
    path: &mut String,
    can_browse: bool,
) -> bool {
    let mut browse = false;
    ui.horizontal(|ui| {
        ui.radio_value(own, false, "File:");
        let field = egui::TextEdit::singleline(path)
            .id(egui::Id::new(("compare_path", side)))
            .desired_width(430.0)
            .hint_text("Path of a sheet or a board");
        let r = ui
            .add(field)
            .on_hover_text(format!("File of the {side} version"));
        browse = can_browse && ui.button("Browse…").clicked();
        if r.gained_focus() || browse {
            *own = false;
        }
    });
    browse
}

/// "3 differences (1 removed, 2 changed)".
fn counted(rows: &[Row]) -> String {
    if rows.is_empty() {
        return "no differences".to_string();
    }
    let parts: Vec<String> = Change::ALL
        .into_iter()
        .filter_map(|k| {
            let n = rows.iter().filter(|r| r.diff.change == k).count();
            (n > 0).then(|| format!("{n} {}", k.label().to_lowercase()))
        })
        .collect();
    let s = if rows.len() == 1 { "" } else { "s" };
    format!("{} difference{s} ({})", rows.len(), parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet with one embedded picture of 1 × 1 pixel.
    fn version(pixel: [u8; 4]) -> Version {
        let blank = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
        let mut sheet = tr_io_refeda::schdoc::read_schdoc_bytes("A.SchDoc", &blank).unwrap();
        let id = SchId(sheet.objects.len() as u32);
        let mut o = tr_model::sch::SchObject::new(id, SchKind::Image);
        o.props.set("FileName", "logo.png");
        sheet.objects.push(o);
        Version {
            name: String::new(),
            path: PathBuf::new(),
            content: Content::Sheet(Box::new(sheet)),
            images: vec![("LOGO.png".to_string(), 1, 1, pixel.to_vec())],
            unreadable: Vec::new(),
            gaps: Vec::new(),
        }
    }

    #[test]
    fn a_picture_replaced_under_its_name_is_one_change() {
        let found = |old: &Version, new: &Version| {
            let (Content::Sheet(a), Content::Sheet(b)) = (&old.content, &new.content) else {
                unreachable!()
            };
            let mut v = Vec::new();
            replaced_pictures(a, b, old, new, &mut v);
            v.iter().map(Difference::summary).collect::<Vec<_>>()
        };
        let (red, blue) = (version([255, 0, 0, 255]), version([0, 0, 255, 255]));
        assert!(found(&red, &red).is_empty());
        assert_eq!(found(&red, &blue), ["Image logo.png picture replaced"]);
    }
}
