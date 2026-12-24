//! The values of the special strings no file stores (`=CurrentDate`, `=ProjectName`, …; QUEUE Q-383), for the window, the
//! Smart PDF, the pictures and the design export alike. Formats as measured in RefEDA 26.10.1; it takes them from the
//! system's regional settings (UNVERIFIED), here they are the same on every computer.
use crate::project::OpenProject;
use chrono::{DateTime, Local};
use std::rc::Rc;
use tr_render::sheet::{SystemText, SystemValues};

/// What `=VariantName` shows without a variant.
const NO_VARIANT: &str = "[No Variations]";

/// Day.month.year, two digits each.
fn date(t: DateTime<Local>) -> String {
    t.format("%d.%m.%Y").to_string()
}

/// 24 hours, the hour without a leading zero.
fn time(t: DateTime<Local>) -> String {
    t.format("%-H:%M:%S").to_string()
}

impl OpenProject {
    /// The values for the sheet `doc` as they are now, with the current `variant`; None = `doc` is no sheet of the
    /// project (a library symbol). `=ModifiedDate` is the date of the last save of the sheet's file (UNVERIFIED: only
    /// measured on the day of the save) and has no value before the first one.
    pub fn system_texts(&self, doc: &str, variant: Option<&str>) -> Option<SystemValues> {
        let of_project = |d: &tr_model::sch::ProjectDoc| {
            d.path == doc && d.kind == tr_model::sch::DocKind::Schematic
        };
        if !self.project.documents.iter().any(of_project) {
            return None;
        }
        let path = self.resolve(doc);
        let saved = !self.new_docs.contains_key(doc);
        let project = self.file_label();
        let variant = variant.unwrap_or(NO_VARIANT).to_string();
        let now = Local::now();
        Some(Rc::new(move |text| {
            Some(match text {
                SystemText::CurrentDate => date(now),
                SystemText::CurrentTime => time(now),
                SystemText::ModifiedDate => {
                    let about = std::fs::metadata(&path).ok().filter(|_| saved)?;
                    date(about.modified().ok()?.into())
                }
                SystemText::DocumentFullPathAndName => path.display().to_string(),
                SystemText::ProjectName => project.clone(),
                SystemText::ApplicationBuildNumber => crate::VERSION.to_string(),
                SystemText::VariantName => variant.clone(),
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn date_and_time_look_as_measured() {
        let t = Local.with_ymd_and_hms(2026, 11, 2, 3, 49, 1).unwrap();
        assert_eq!((date(t), time(t)), ("02.11.2026".into(), "3:49:01".into()));
        let t = Local.with_ymd_and_hms(2026, 11, 22, 15, 5, 9).unwrap();
        assert_eq!((date(t), time(t)), ("22.11.2026".into(), "15:05:09".into()));
    }
}
