//! Tools › Annotation › Back Annotate Schematics… (QUEUE Q-106): read a WAS-IS file – the `<old> <new>` designator
//! list PCB Re-Annotate writes – and propose its changes in the Annotate window, where Accept Changes (Create ECO)
//! writes them into the sheets as usual. The file rules are `tr_edit::was` (measured in RefEDA, D-106).
//!
//! The window "Choose WAS-IS File for Back-Annotation from PCB" lists the .WAS / .ECO files of the project folder
//! (one click reads it), has a path field and Browse… (the system dialog with the measured filters when the host has
//! one). ECO files are listed and accepted by the dialog filter like in RefEDA, but their syntax is not known: reading
//! one says so and changes nothing (never guessed, RUNBOOK 0.7).

use std::path::{Path, PathBuf};
use tr_edit::was;

/// The open "Choose WAS-IS File" window.
#[derive(Debug, Clone, Default)]
pub struct BackAnnotateWindow {
    /// The path field.
    pub path: String,
    /// Why the last file was not read (shown in the window).
    pub error: Option<String>,
    /// .WAS / .ECO files in the project folder (newest first).
    pub found: Vec<PathBuf>,
}

/// Window title (the RefEDA dialog's).
pub const TITLE: &str = "Choose WAS-IS File for Back-Annotation from PCB";

/// The file kinds the dialog offers, in RefEDA's order (description, extensions).
pub const FILTERS: [(&str, &[&str]); 4] = [
    ("ECO and WAS-IS file (*.was;*.eco)", &["was", "eco"]),
    ("ECO file (*.eco)", &["eco"]),
    ("WAS-IS file (*.was)", &["was"]),
    ("All files (*.*)", &["*"]),
];

fn ext_is(p: &Path, e: &str) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case(e))
}

/// The .WAS / .ECO files directly in `dir`, newest first (then by name).
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && (ext_is(p, "was") || ext_is(p, "eco")))
        .map(|p| {
            let t = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (t, p)
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().map(|(_, p)| p).collect()
}

/// The result line of a back annotation (also written to Messages), RefEDA's counts in its wording.
pub fn summary(file: &str, f: &was::WasFile, o: &was::Outcome) -> String {
    let mut s = String::new();
    if !f.invalid.is_empty() || !o.locked.is_empty() || !o.missing.is_empty() {
        s.push_str(&format!(
            "Errors found during WAS-IS processing: {} Invalid Records / {} Attempts to change locked designators / {} \
             Missing Parts. ",
            f.invalid.len(),
            o.locked.len(),
            o.missing.len()
        ));
    }
    if o.changed == 0 {
        s.push_str(&format!("Back Annotate from {file}: no changes were made."));
    } else {
        s.push_str(&format!(
            "Back Annotate from {file}: {} change(s) proposed – check them and press Accept Changes (Create ECO).",
            o.changed
        ));
    }
    s
}

impl crate::TracetiumApp {
    /// The folder of the open project.
    pub(crate) fn project_folder(&self) -> Option<PathBuf> {
        self.project
            .as_ref()
            .and_then(|p| p.file.parent().map(Path::to_path_buf))
    }

    /// Tools › Annotation › Back Annotate Schematics…: open the file window.
    pub fn open_back_annotate(&mut self) {
        let found = self
            .project_folder()
            .map(|d| files_in(&d))
            .unwrap_or_default();
        self.back_annotate = Some(BackAnnotateWindow {
            path: found
                .first()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            error: None,
            found,
        });
    }

    /// Read the WAS-IS file `path` and open the Annotate window with its changes proposed. `Err` = why nothing was
    /// read (the window shows it). The window's buttons and the MCP / test code call this.
    pub fn back_annotate_file(&mut self, path: &Path) -> Result<(), String> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        if ext_is(path, "eco") {
            return Err(format!(
                "{name}: ECO files are not read yet – their format is not known (only WAS-IS files are). Nothing \
                 was changed."
            ));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        // ASCII files; any other byte is kept as its Latin-1 character (old designators then simply do not match)
        let text: String = String::from_utf8(bytes.clone())
            .unwrap_or_else(|_| bytes.iter().map(|&c| c as char).collect());
        let f = was::parse(&text);
        self.open_annotate();
        let Some(mut w) = self.annotate.take() else {
            return Err("The open project has no schematic document".into());
        };
        let locked: Vec<bool> = w.parts.iter().map(|p| p.designator_locked).collect();
        let o = was::apply(&f, &w.original, &locked);
        for l in &f.invalid {
            self.messages
                .push(format!("[Back-Annotate] {name} line {l}: invalid record"));
        }
        for r in &o.locked {
            self.messages.push(format!(
                "[Back-Annotate] {name} line {}: {} has a locked designator – not changed",
                r.line, r.old
            ));
        }
        for r in &o.missing {
            self.messages.push(format!(
                "[Back-Annotate] {name} line {}: no part {} in the schematics",
                r.line, r.old
            ));
        }
        let line = summary(&name, &f, &o);
        self.messages.push(format!("[Back-Annotate] {line}"));
        w.previous = w.original.clone();
        w.proposed = o.proposed;
        w.info = Some(line);
        self.annotate = Some(w);
        Ok(())
    }

    /// The Choose WAS-IS File window.
    pub(crate) fn back_annotate_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.back_annotate.take() else {
            return;
        };
        let mut open = true;
        let mut read: Option<PathBuf> = None;
        let mut browse = false;
        let mut cancel = false;
        let can_browse = self.was_picker.is_some() && self.was_picker_unavailable.is_none();
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .default_pos(egui::pos2(300.0, 180.0))
            .show(ui.ctx(), |ui| {
                ui.label(
                    "A WAS-IS file lists designator changes made on the board (one line \"old new\", as PCB \
                     Re-Annotate writes it). The changes are proposed in the Annotate window; nothing is written \
                     before Accept Changes.",
                );
                ui.add_space(4.0);
                if w.found.is_empty() {
                    ui.label("No .WAS or .ECO file in the project folder.");
                } else {
                    ui.label("Files in the project folder (a click reads it):");
                    for p in w.found.clone() {
                        let n = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let kind = if ext_is(&p, "eco") { "ECO file" } else { "WAS-IS file" };
                        if ui
                            .button(format!("{kind} {n}"))
                            .on_hover_text(p.to_string_lossy())
                            .clicked()
                        {
                            read = Some(p.clone());
                        }
                    }
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("File name:");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut w.path)
                            .desired_width(330.0)
                            .hint_text("path of a .WAS file"),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        read = Some(PathBuf::from(w.path.trim()));
                    }
                    let b = ui.add_enabled(can_browse, egui::Button::new("Browse…"));
                    let b = match &self.was_picker_unavailable {
                        Some(why) => b.on_disabled_hover_text(format!("Browse… is off: {why}")),
                        None => b.on_disabled_hover_text("No system file dialog here – type the path"),
                    };
                    if b.clicked() {
                        browse = true;
                    }
                });
                if let Some(e) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!w.path.trim().is_empty(), egui::Button::new("Open"))
                        .on_disabled_hover_text("Type a path or pick a file above")
                        .clicked()
                    {
                        read = Some(PathBuf::from(w.path.trim()));
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if browse {
            if let Some(pick) = self.was_picker {
                let start = self.project_folder();
                match pick(start.as_deref()) {
                    Ok(Some(p)) => read = Some(p),
                    Ok(None) => {}
                    Err(why) => self.was_picker_unavailable = Some(why),
                }
            }
        }
        if let Some(p) = read {
            w.path = p.to_string_lossy().into_owned();
            match self.back_annotate_file(&p) {
                Ok(()) => return,
                Err(e) => {
                    self.messages.push(format!("[Back-Annotate] {e}"));
                    w.error = Some(e);
                }
            }
        }
        self.back_annotate = Some(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_names_the_counts_like_refeda() {
        let f = was::parse("r1 r2\r\nR2 R1\r\nX9 X10\r\nR3\r\n");
        let cur = vec![
            tr_edit::annotate::Change {
                designator: "R1".into(),
                part: 1,
            },
            tr_edit::annotate::Change {
                designator: "R2".into(),
                part: 1,
            },
        ];
        let o = was::apply(&f, &cur, &[false, false]);
        let s = summary("varB.WAS", &f, &o);
        assert!(s.starts_with(
            "Errors found during WAS-IS processing: 1 Invalid Records / 0 Attempts to change locked designators / 1 \
             Missing Parts."
        ));
        assert!(
            s.ends_with("2 change(s) proposed – check them and press Accept Changes (Create ECO).")
        );
        let none = was::apply(&was::parse("R1\tR2\n"), &cur, &[false, false]);
        assert!(summary("a.WAS", &was::parse("R1\tR2\n"), &none).ends_with("no changes were made."));
    }

    #[test]
    fn folder_lists_was_and_eco_only() {
        let d = std::env::temp_dir().join(format!("tr-ui-backannot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["PCB1 22.11.2026 12-45-38.WAS", "x.eco", "y.txt", "z.SchDoc"] {
            std::fs::write(d.join(n), "R1 R2\r\n").unwrap();
        }
        let mut names: Vec<String> = files_in(&d)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec!["PCB1 22.11.2026 12-45-38.WAS", "x.eco"]);
    }
}
