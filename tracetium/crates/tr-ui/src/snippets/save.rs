//! The window that saves the selection as a snippet.
use super::file::{self, Kind};
use super::{library, selected, shown_name, NOTHING_SELECTED, SAVE_LABEL};
use crate::{toast, Tab, TracetiumApp};
use std::path::{Path, PathBuf};

/// The open window.
#[derive(Clone, Debug)]
pub struct SaveWindow {
    /// The document whose selection is saved.
    pub doc: String,
    pub name: String,
    /// Folder below the snippets folder, `/` between the parts.
    pub folder: String,
    error: Option<String>,
    /// Give the name field the keyboard (once).
    focus: bool,
}

impl SaveWindow {
    pub(super) fn new(doc: String) -> SaveWindow {
        SaveWindow {
            doc,
            name: String::new(),
            folder: String::new(),
            error: None,
            focus: true,
        }
    }

    /// The file it would write, or why not.
    fn target(&self, root: Option<&Path>, kind: Kind) -> Result<PathBuf, String> {
        let root = root.ok_or("Choose the snippets folder first")?;
        let ext = format!(".{}", kind.extension());
        // the extension belongs to the kind; typed all the same it is not doubled
        let mut name = self.name.trim();
        if let Some((stem, end)) = name
            .len()
            .checked_sub(ext.len())
            .and_then(|i| name.split_at_checked(i))
        {
            if end.eq_ignore_ascii_case(&ext) {
                name = stem.trim_end();
            }
        }
        if let Some(why) = library::name_problem(name) {
            return Err(why);
        }
        let folder = library::subfolder(&self.folder)?;
        let path = root.join(folder).join(format!("{name}{ext}"));
        if path.exists() {
            return Err(format!("{} is already there", shown_name(&path)));
        }
        Ok(path)
    }
}

impl TracetiumApp {
    pub(super) fn save_snippet_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.snippets.save.take() else {
            return;
        };
        let Some(p) = self.project.as_ref() else {
            return;
        };
        let kind = if p.boards.contains_key(&w.doc) {
            Kind::Board
        } else {
            Kind::Sheet
        };
        let n = selected(p, &w.doc);
        let root = self.snippets.folder.clone();
        let folders = self
            .snippets
            .listing
            .as_ref()
            .map_or(&[][..], |l| &l.folders);
        let target = w.target(root.as_deref(), kind);
        let (mut open, mut save, mut cancel, mut choose) = (true, false, false, false);
        let dlg = crate::prompt_window(ui.ctx(), SAVE_LABEL.trim_end_matches('…'))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let mut enter = false;
                egui::Grid::new("save_snippet")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let label = ui.label("Name");
                        let name = ui
                            .add(
                                egui::TextEdit::singleline(&mut w.name)
                                    .hint_text("Buck converter 3V3")
                                    .desired_width(260.0),
                            )
                            .labelled_by(label.id);
                        if std::mem::take(&mut w.focus) {
                            name.request_focus();
                        }
                        enter |= name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.end_row();
                        let label = ui.label("Folder");
                        ui.horizontal(|ui| {
                            let folder = ui
                                .add(
                                    egui::TextEdit::singleline(&mut w.folder)
                                        .hint_text("(top folder)")
                                        .desired_width(200.0),
                                )
                                .labelled_by(label.id)
                                .on_hover_text("A folder that is not there yet is made.");
                            enter |= folder.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            ui.add_enabled_ui(!folders.is_empty(), |ui| {
                                ui.menu_button("Pick", |ui| {
                                    egui::ScrollArea::vertical()
                                        .max_height(240.0)
                                        .show(ui, |ui| {
                                            if ui.button("(top folder)").clicked() {
                                                w.folder.clear();
                                                ui.close();
                                            }
                                            for f in folders {
                                                if ui.button(f).clicked() {
                                                    w.folder.clone_from(f);
                                                    ui.close();
                                                }
                                            }
                                        });
                                })
                                .response
                                .on_disabled_hover_text("There are no folders yet.");
                            });
                        });
                        ui.end_row();
                        ui.label("In");
                        ui.horizontal(|ui| {
                            match &root {
                                Some(r) => ui.weak(r.display().to_string()),
                                None => ui.weak("no folder chosen"),
                            };
                            choose = ui.small_button("Change…").clicked();
                        });
                        ui.end_row();
                    });
                // an empty name is no mistake yet
                let typed = !w.name.is_empty();
                match (&target, &w.error) {
                    (_, Some(e)) => ui.colored_label(ui.visuals().error_fg_color, e),
                    (Err(e), _) if typed => ui.colored_label(ui.visuals().warn_fg_color, e),
                    _ => ui.weak(format!(
                        "{n} selected object{}, saved as .{}",
                        if n == 1 { "" } else { "s" },
                        kind.extension()
                    )),
                };
                let why = match &target {
                    Err(e) => Some(e.as_str()),
                    Ok(_) if n == 0 => Some(NOTHING_SELECTED),
                    Ok(_) => None,
                };
                ui.horizontal(|ui| {
                    save = ui
                        .add_enabled(why.is_none(), egui::Button::new("Save Snippet"))
                        .on_disabled_hover_text(why.unwrap_or_default())
                        .clicked();
                    save |= enter && why.is_none();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if let (true, Ok(path)) = (save, target) {
            match self.write_snippet(&w.doc, &path) {
                Ok(()) => return,
                Err(e) => w.error = Some(e),
            }
        }
        if open && !cancel {
            self.snippets.save = Some(w);
        }
        if choose {
            self.choose_snippets_folder();
        }
    }

    /// Write the selection of `doc` to the new file `path` and show it in the panel.
    pub fn write_snippet(&mut self, doc: &str, path: &Path) -> Result<(), String> {
        let Some(p) = self.project.as_ref() else {
            return Ok(());
        };
        let dir = path.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(dir).map_err(|e| crate::open_input::readable_io_error(&e, dir))?;
        if path.exists() {
            return Err(format!("{} is already there", shown_name(path)));
        }
        let notes = match (p.sheets.get(doc), p.boards.get(doc)) {
            (Some(Ok(ed)), _) => {
                let sel = p.selection.get(doc).map_or(&[][..], Vec::as_slice);
                let top = crate::top_level(&ed.sheet, sel);
                file::write_sheet(ed, &top, &p.embedded_images(doc), path)
            }
            (_, Some(Ok(lb))) => {
                let sel = p.board_selection.get(doc).map_or(&[][..], Vec::as_slice);
                let from = p.resolve(doc);
                let bytes = || {
                    std::fs::read(&from)
                        .map_err(|e| crate::open_input::readable_io_error(&e, &from))
                };
                file::write_board(&lb.ed, bytes, sel, &p.dim_selection(doc), path)
            }
            _ => Err("the document is not open".into()),
        }
        .map_err(|e| format!("Not saved: {e}"))?;
        self.messages
            .push(format!("Snippet saved: {}", path.display()));
        for n in notes {
            self.messages
                .push(format!("Snippet {} – {n}", shown_name(path)));
        }
        self.toast = Some(toast::files_written("Snippet", &[path.to_path_buf()]));
        self.snippets.search.clear();
        self.snippets.selected = Some(path.to_path_buf());
        self.snippets.refresh();
        self.show_panel(Tab::Snippets);
        Ok(())
    }
}
