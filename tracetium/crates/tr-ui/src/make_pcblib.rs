//! Design › Make PCB Library (Q-493): a new PcbLib with every different footprint of the open board once.
//!
//! OUR choices, UNVERIFIED against the reference tool: a footprint is stored at 0° on the top side; components of one
//! name whose primitives differ give `_2`, `_3` …; the library stands beside the project file under the board's name,
//! is written at once, joins the project and opens. The board is only read, unsaved edits included. Window, questions
//! and messages are those of Make Schematic Library (Q-488).
use std::path::{Path, PathBuf};
use tr_io_refeda::pcblib::{make_pcblib_of, MadeLibrary};

pub const MENU: &str = "Make PCB Library…";
const TITLE: &str = "Make PCB Library";

/// State of the open window.
#[derive(Debug, Clone, Default)]
pub struct MakePcbLib {
    /// The board document the footprints are taken from.
    pub board: String,
    /// The library file; a relative path starts in the project folder.
    pub path: String,
    pub error: Option<String>,
}

/// What the user is told about the library besides its size.
fn notes(made: &MadeLibrary) -> Vec<String> {
    [
        ("same name with another look, stored as", &made.other_look),
        ("names a library cannot hold, stored", &made.renamed),
        (
            "heights, descriptions or other settings differ on the board, one component's were taken",
            &made.values_differ,
        ),
        ("left out", &made.left_out),
        ("not carried over", &made.lost),
    ]
    .iter()
    .filter(|(_, list)| !list.is_empty())
    .map(|(what, list)| format!("{what}: {}", short_list(list)))
    .collect()
}

/// The first names of a list and how many more there are.
fn short_list(list: &[String]) -> String {
    const SHOWN: usize = 10;
    let head: Vec<&str> = list.iter().take(SHOWN).map(String::as_str).collect();
    let head = head.join(", ");
    match list.len().saturating_sub(SHOWN) {
        0 => head,
        n => format!("{head} and {n} more"),
    }
}

/// "1 footprint", "2 footprints".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The file the typed path means; the extension may be left out.
fn library_file(dir: &Path, typed: &str) -> Result<PathBuf, String> {
    const NO_NAME: &str = "Type the name of the library";
    let path = crate::adddoc::existing_input(dir, typed).ok_or(NO_NAME)?;
    match path.extension() {
        Some(e) if e.eq_ignore_ascii_case("PcbLib") => Ok(path),
        _ => {
            let mut name = path.file_name().ok_or(NO_NAME)?.to_os_string();
            name.push(".PcbLib");
            Ok(path.with_file_name(name))
        }
    }
}

impl crate::TracetiumApp {
    /// The board the command works on, or why it is not possible now.
    fn make_pcblib_board(&self) -> Result<String, &'static str> {
        const NO_BOARD: &str = "Open a board document first";
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        if p.is_kicad() {
            return Err("This project keeps its footprints in libraries of another format");
        }
        let docs = self.pcb_docs();
        // the board in front, else the one shown last
        let mut shown = [&self.active_doc, &self.active_board].into_iter().flatten();
        let board = shown.find(|d| docs.contains(d)).ok_or(NO_BOARD)?.clone();
        match p.boards.get(&board) {
            Some(Ok(b)) => {
                if b.ed.board.components().is_empty() {
                    return Err("The board holds no component");
                }
                Ok(board)
            }
            _ => Err(NO_BOARD),
        }
    }

    /// Design › Make PCB Library…: the menu entry.
    pub(crate) fn make_pcblib_menu_item(&mut self, ui: &mut egui::Ui) {
        let why = self.make_pcblib_board().err();
        let r = ui
            .add_enabled(why.is_none(), egui::Button::new(MENU))
            .on_hover_text(
                "Writes a new footprint library with every different footprint of the board once",
            )
            .on_disabled_hover_text(why.unwrap_or_default());
        if r.clicked() {
            self.open_make_pcblib();
            ui.close();
        }
    }

    /// Opens the window; the library is proposed in the project folder under the name of the board.
    pub fn open_make_pcblib(&mut self) {
        let board = match self.make_pcblib_board() {
            Ok(b) => b,
            Err(why) => {
                self.messages.push(format!("{TITLE}: {why}"));
                return;
            }
        };
        let file = board.rsplit(['\\', '/']).next().unwrap_or(&board);
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        self.make_pcblib = Some(MakePcbLib {
            path: format!("{stem}.PcbLib"),
            board,
            error: None,
        });
    }

    /// The window, while it is open.
    pub(crate) fn make_pcblib_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.make_pcblib.take() else {
            return;
        };
        let Some(dir) = self.project.as_ref().map(|p| p.dir.clone()) else {
            return;
        };
        let (mut open, mut cancel, mut make) = (true, false, None);
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "Every different footprint of {} goes into the library once. The board does not change.",
                    w.board
                ));
                let mut enter = false;
                ui.horizontal(|ui| {
                    ui.label("Library");
                    let field = egui::TextEdit::singleline(&mut w.path).desired_width(420.0);
                    let r = ui.add(field).on_hover_text(
                        "The new library file; a relative path starts in the project folder",
                    );
                    enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if r.changed() {
                        w.error = None;
                    }
                });
                let file = library_file(&dir, &w.path);
                let exists = file.as_ref().is_ok_and(|f| f.exists());
                if exists {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "This library already exists. Replace it with the footprints of the board?",
                    );
                }
                if let Some(e) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.horizontal(|ui| {
                    let label = if exists { "Replace" } else { "Make Library" };
                    let b = ui
                        .add_enabled(file.is_ok(), egui::Button::new(label))
                        .on_disabled_hover_text("Type the name of the library");
                    // Enter makes a new library, an existing one is replaced only by the button that says so
                    if b.clicked() || (enter && file.is_ok() && !exists) {
                        make = Some(exists);
                    }
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if let Some(replace) = make {
            match self.make_pcblib(&w.board, &w.path, replace) {
                Ok(_) => return,
                Err(e) => w.error = Some(e),
            }
        }
        self.make_pcblib = Some(w);
    }

    /// Makes the library `path` from the board document `board`, adds it to the project and opens it. An existing file
    /// is only written over with `replace`. The result goes to Messages as one line and is returned.
    pub fn make_pcblib(
        &mut self,
        board: &str,
        path: &str,
        replace: bool,
    ) -> Result<String, String> {
        let p = self.project.as_mut().ok_or("no project is open")?;
        let file = library_file(&p.dir, path)?;
        let listed = p.listed_footprint_library(&file);
        if let Some(doc) = &listed {
            let part = format!("{doc}|");
            if p.is_new(doc) || p.boards.keys().any(|d| d.starts_with(&part)) {
                return Err(format!(
                    "{doc} is open for editing – save and close it first"
                ));
            }
        }
        if !replace && file.exists() {
            return Err(format!("{} already exists", file.display()));
        }
        let made = p
            .footprints_of(board, &file)
            .map_err(|e| format!("Not written – {e}"))?;
        if replace && file.exists() {
            made.replace(&file)
                .map_err(|e| format!("Not written – {}: {e}", file.display()))?;
        } else {
            crate::adddoc::create_new_file(&file, &made.bytes)?;
        }
        let mut notes = notes(&made);
        let mut incomplete = !(made.left_out.is_empty() && made.lost.is_empty());
        let doc = match listed.map_or_else(|| p.add_existing(&file), Ok) {
            Ok(d) => {
                p.fplibs.remove(&d);
                p.lib_pick.remove(&d);
                Some(d)
            }
            Err(e) => {
                incomplete = true;
                notes.push(format!("not added to the project – {e}"));
                None
            }
        };
        let mut msg = format!(
            "{TITLE}: {} from {} of {board} in {}",
            count(made.footprints.len(), "footprint"),
            count(made.components, "component"),
            file.display()
        );
        for n in &notes {
            msg += "; ";
            msg += n;
        }
        if incomplete {
            msg.insert_str(0, "[Warning] ");
        }
        self.messages.push(msg.clone());
        if let Some(d) = doc {
            self.open_document(&d);
        }
        Ok(msg)
    }
}

impl crate::project::OpenProject {
    /// The library of the board `doc` as it is in the editor, meant for `file`.
    fn footprints_of(&mut self, doc: &str, file: &Path) -> Result<MadeLibrary, String> {
        let template = self.template_bytes(doc)?;
        let lb = self.load_board(doc).as_ref().map_err(|e| e.clone())?;
        let whole = crate::polyops::file_form(&lb.ed.board)?;
        let board = whole.as_ref().unwrap_or(&lb.ed.board);
        make_pcblib_of(board, &template, file).map_err(|e| e.to_string())
    }

    /// The project document that is the library `file`.
    fn listed_footprint_library(&self, file: &Path) -> Option<String> {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = canon(file);
        let mut docs = self.project.documents.iter();
        docs.find(|d| canon(&self.resolve(&d.path)) == want)
            .map(|d| d.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_name_ten_and_count_the_rest() {
        let names = |n: usize| (1..=n).map(|i| format!("F{i}")).collect::<Vec<_>>();
        let made = MadeLibrary {
            other_look: names(12),
            left_out: names(1),
            ..Default::default()
        };
        assert_eq!(
            notes(&made),
            [
                "same name with another look, stored as: F1, F2, F3, F4, F5, F6, F7, F8, F9, F10 and 2 more",
                "left out: F1"
            ]
        );
    }

    #[test]
    fn the_extension_may_be_left_out() {
        let dir = Path::new("d");
        for (typed, want) in [
            ("A", "A.PcbLib"),
            ("A.pcblib", "A.pcblib"),
            ("A.1", "A.1.PcbLib"),
        ] {
            assert_eq!(library_file(dir, typed).unwrap(), dir.join(want));
        }
        assert!(library_file(dir, " ").is_err());
    }
}
