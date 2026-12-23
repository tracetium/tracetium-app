//! Q-442: a project file whose last section is the `[DocumentN]` of a sheet (projects written by earlier versions). The
//! reference tool leaves that sheet out when it compiles the project, without a message, and a board update there
//! removes its parts. Opening such a project says so (Messages, toast) and the Messages panel offers Repair Project
//! File; the file is never rewritten without that click. The offer goes away as soon as the file is in order,
//! whoever changed it.

use crate::TracetiumApp;

/// The button of the offer.
pub const REPAIR: &str = "Repair Project File";

/// Seconds between two looks at the project file while the offer is shown.
const RECHECK_S: f64 = 1.0;

/// The offer for the open project.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The project file's name.
    project: String,
    /// The sheet of its last section, as the file names it.
    sheet: String,
    /// `egui` time of the last look at the file.
    checked: f64,
}

impl Offer {
    /// What is wrong and what follows from it (Messages line and the Messages panel).
    pub fn notice(&self) -> String {
        format!(
            "{} ends with the sheet {} – the reference tool leaves this sheet out when it compiles the project, and a board update there removes its parts",
            self.project, self.sheet
        )
    }
}

impl TracetiumApp {
    /// A project was opened: the warning when its file ends with a sheet, nothing for every other project.
    pub(crate) fn prj_end_opened(&mut self) {
        self.prj_end = self.prj_end_look();
        if let Some(o) = &self.prj_end {
            self.messages
                .push(format!("[Warning] {} – use {REPAIR}", o.notice()));
            self.toast = Some(
                crate::toast::Toast::new(
                    format!("{} needs a repair", o.project),
                    crate::toast::ToastKind::Warning,
                )
                .with_action("Show", crate::toast::ToastAction::ShowMessages),
            );
        }
    }

    fn prj_end_look(&self) -> Option<Offer> {
        let p = self.project.as_ref().filter(|p| !p.is_kicad())?;
        let sheet = tr_io_refeda::project::last_sheet_file(&p.file)?;
        Some(Offer {
            project: p.file.file_name()?.to_string_lossy().into_owned(),
            sheet,
            checked: 0.0,
        })
    }

    /// While the offer is shown: look at the file again now and then – another change of the project (a document
    /// added, Project Options) or another program may have put it in order.
    pub(crate) fn prj_end_refresh(&mut self, now: f64) {
        if self
            .prj_end
            .as_ref()
            .is_some_and(|o| (now - o.checked).abs() >= RECHECK_S)
        {
            self.prj_end = self.prj_end_look().map(|o| Offer { checked: now, ..o });
        }
    }

    /// Repair Project File: an empty section goes to the end of the file, every other byte stays. A file that cannot
    /// be written is named in Messages and the offer stays.
    pub fn repair_project_file(&mut self) {
        let Some(o) = self.prj_end_look() else {
            self.prj_end = None;
            self.messages
                .push("The project file needs no repair".to_string());
            return;
        };
        let Some(file) = self.project.as_ref().map(|p| p.file.clone()) else {
            return;
        };
        // every rewrite of a project file closes it after the last document
        match tr_io_refeda::project::rewrite_project_file(&file, |t| Ok(t.to_string())) {
            Ok(()) => {
                self.prj_end = None;
                self.messages.push(format!(
                    "Repaired {} – {} is compiled in the reference tool again",
                    file.display(),
                    o.sheet
                ));
                self.toast = Some(crate::toast::Toast::new(
                    format!("{} repaired", o.project),
                    crate::toast::ToastKind::Ok,
                ));
            }
            Err(e) => self
                .messages
                .push(format!("[Error] The project file was not repaired – {e}")),
        }
    }
}

/// The offer above the Messages rows: the notice and its button. `true` = the button was clicked.
pub(crate) fn strip(ui: &mut egui::Ui, offer: &Offer) -> bool {
    let pal = crate::theme::palette(ui.ctx());
    let mut clicked = false;
    egui::Frame::new()
        .fill(pal.bg2)
        .stroke(egui::Stroke::new(1.0, pal.wrn))
        .inner_margin(6.0)
        .show(ui, |ui| {
            ui.add(egui::Label::new(offer.notice()).wrap());
            clicked = ui
                .button(REPAIR)
                .on_hover_text(
                    "Adds an empty section at the end of the project file; nothing else in it changes",
                )
                .clicked();
        });
    clicked
}
