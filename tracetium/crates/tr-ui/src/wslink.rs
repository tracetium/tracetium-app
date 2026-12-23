//! D-080 (Q-163): a project linked to a Workspace of the reference tool – its project file names a managed project
//! (non-empty `ManagedProjectGUID=` or `VaultGUID=` in the `[Design]` section). Such a folder may be a working copy
//! that the reference tool synchronises; saving into it can conflict with that synchronisation. Tracetium warns –
//! when the project is opened and before the first save of the session – and never refuses: the user may go on.
//! A plain copy of such a folder carries the same keys, so the warning also appears for copies (it cannot tell them
//! apart). MCP: `open_project` and the first `save` answer the same sentence in a `warning` field.

use crate::TracetiumApp;
use std::path::Path;

/// Title of the warning window.
pub const TITLE: &str = "Project Linked to a Workspace";

/// The warning (window, Messages, MCP `warning`).
pub const WARNING: &str = "This project is linked to a Workspace of the reference tool (its project file names a managed project). Saving into a Workspace working copy can cause conflicts when the reference tool synchronises it – work on a copy of the project folder. A copy of such a folder carries the same mark, so the warning appears for copies too.";

/// Does this project file text name a managed project? `[Design]` section, key `ManagedProjectGUID` or `VaultGUID`
/// with a non-empty value (keys compared without case; a byte-order mark and CR line ends are ignored).
pub fn linked_text(text: &str) -> bool {
    let mut in_design = false;
    for raw in text.lines() {
        let l = raw.trim_start_matches('\u{feff}').trim();
        if l.starts_with('[') {
            in_design = l.eq_ignore_ascii_case("[Design]");
            continue;
        }
        if !in_design {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let k = k.trim();
            if (k.eq_ignore_ascii_case("ManagedProjectGUID") || k.eq_ignore_ascii_case("VaultGUID"))
                && !v.trim().is_empty()
            {
                return true;
            }
        }
    }
    false
}

/// [`linked_text`] of a project file on disk (a file that cannot be read is not linked; KiCad projects never are).
pub fn linked_file(path: &Path) -> bool {
    if crate::kicad::is_kicad_file(path) {
        return false;
    }
    std::fs::read(path)
        .map(|b| linked_text(&String::from_utf8_lossy(&b)))
        .unwrap_or(false)
}

/// What the warning window is shown for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsAsk {
    /// The project was just opened: a notice with Continue (it does not block anything).
    Open,
    /// The first save of the session: Save Anyway runs the save, Cancel saves nothing.
    Save(PendingSave),
}

/// The save waiting for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingSave {
    /// File › Save of one document.
    One(String),
    /// File › Save All.
    All,
}

impl TracetiumApp {
    /// Is the open project linked to a Workspace?
    pub fn workspace_linked(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.workspace_linked)
    }

    /// Before a save the user started in the window: `true` = go ahead now. The first save of a linked project in
    /// this session opens the warning window instead (`false`); its Save Anyway runs `pending`.
    pub(crate) fn ws_before_save(&mut self, pending: PendingSave) -> bool {
        let Some(p) = self.project.as_ref() else {
            return true;
        };
        if !p.workspace_linked || p.workspace_save_warned {
            return true;
        }
        self.ws_ask = Some(WsAsk::Save(pending));
        false
    }

    /// A save that does not ask (the close question's Save, Save As, an MCP save): the warning, once per session,
    /// goes to Messages and is returned (MCP answers it in `warning`). `None` = not linked or already warned.
    pub fn ws_save_warning_once(&mut self) -> Option<String> {
        let p = self.project.as_mut()?;
        if !p.workspace_linked || p.workspace_save_warned {
            return None;
        }
        p.workspace_save_warned = true;
        self.messages.push(format!("[Warning] {WARNING}"));
        Some(WARNING.to_string())
    }

    /// The answer of the warning window: `Some(true)` = Continue / Save Anyway, `Some(false)` = Cancel (Esc).
    pub fn answer_ws_ask(&mut self, go: bool) {
        let Some(ask) = self.ws_ask.take() else {
            return;
        };
        let WsAsk::Save(pending) = ask else {
            return;
        };
        if !go {
            self.messages.push(
                "Not saved – the project is linked to a Workspace (save again to see the warning)"
                    .to_string(),
            );
            return;
        }
        if let Some(p) = self.project.as_mut() {
            p.workspace_save_warned = true;
        }
        match pending {
            PendingSave::One(doc) => self.save_interactive(&doc),
            PendingSave::All => {
                self.save_all();
            }
        }
    }

    /// The warning window (Open: Continue; Save: Save Anyway / Cancel).
    pub(crate) fn ws_window(&mut self, ui: &mut egui::Ui) {
        let Some(ask) = self.ws_ask.clone() else {
            return;
        };
        let mut open = true;
        let mut answer = None;
        let dlg = crate::prompt_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .default_pos(egui::pos2(340.0, 200.0))
            .show(ui.ctx(), |ui| {
                ui.label(WARNING);
                ui.horizontal(|ui| match &ask {
                    WsAsk::Open => {
                        if ui.button("Continue").clicked() {
                            answer = Some(true);
                        }
                    }
                    WsAsk::Save(_) => {
                        if ui.button("Save Anyway").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open && answer.is_none() {
            answer = Some(matches!(ask, WsAsk::Open));
        }
        if let Some(go) = answer {
            self.answer_ws_ask(go);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-080: the mark is a non-empty ManagedProjectGUID / VaultGUID in [Design]; empty values, other sections and
    /// files without the keys are not linked.
    #[test]
    fn the_workspace_mark_is_a_non_empty_guid_in_the_design_section() {
        let linked = "\u{feff}[Design]\r\nVersion=1.0\r\nManagedProjectGUID={1234-ABCD}\r\nVaultGUID=\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n";
        assert!(linked_text(linked));
        assert!(linked_text(
            "[Design]\nmanagedprojectguid=\nVaultGUID= {9}\n"
        ));
        assert!(!linked_text("[Design]\nManagedProjectGUID=\nVaultGUID=\n"));
        assert!(!linked_text("[Design]\nVersion=1.0\n"));
        assert!(!linked_text(
            "[Design]\nVersion=1.0\n[Generic_SmartPDF]\nVaultGUID={1}\n"
        ));
        assert!(!linked_text(""));
    }
}
