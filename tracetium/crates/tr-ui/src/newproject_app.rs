//! Create Project › Create on the app (moved out of lib.rs for its G23 size ceiling; Q-353 step 2 adds the template
//! note and the session Description).
use crate::{closecmd, newproject, TracetiumApp};
use std::path::PathBuf;

impl TracetiumApp {
    /// Create Project › Create: write the empty project, open it, remember the location. Errors stay in the window.
    pub fn create_new_project(&mut self) -> Result<PathBuf, String> {
        let Some(np) = self.new_project.as_mut() else {
            return Err("The Create Project window is not open".to_string());
        };
        let kind = np.kind;
        let desc = np.description.trim().to_string();
        match newproject::create_with_note(np) {
            // Q-215 ph2 (spec §7b.3): a multi-board project is an assembly of our format – it opens as its own tab
            // and the open board project stays open
            Ok((file, _)) if kind == newproject::ProjectType::MultiBoard => {
                let loc = np.location.clone();
                self.new_project = None;
                if let Err(e) = newproject::save_location(self.config_dir.as_deref(), &loc) {
                    self.messages
                        .push(format!("New project location not saved: {e}"));
                }
                self.open_assembly(&file)?;
                self.messages
                    .push(format!("Created assembly {}", file.display()));
                Ok(file)
            }
            Ok((file, note)) => {
                let loc = np.location.clone();
                self.new_project = None;
                // QUEUE Q-014: the new project replaces the open one – modified documents and windows with
                // unapplied changes are asked about first
                if !self.asks_before_leaving() {
                    self.open_project(&file)?;
                    if let Some(p) = self.project.as_mut() {
                        p.description = desc;
                    }
                } else {
                    self.pending_description = (!desc.is_empty()).then(|| (file.clone(), desc));
                    self.close_documents(
                        Vec::new(),
                        closecmd::CloseThen::Open(file.to_string_lossy().to_string()),
                    );
                }
                if let Err(e) = newproject::save_location(self.config_dir.as_deref(), &loc) {
                    self.messages
                        .push(format!("New project location not saved: {e}"));
                }
                self.messages
                    .push(format!("Created project {}", file.display()));
                // after the open (opening a project starts its own Messages)
                self.messages.extend(note);
                Ok(file)
            }
            Err(e) => {
                np.error = Some(e.clone());
                Err(e)
            }
        }
    }
}
