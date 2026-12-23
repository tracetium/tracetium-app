//! Harness libraries in use (QUEUE Q-216 ph3, spec §5.7): the `.TrHlib` files listed in Preferences › Harness
//! Libraries, read and kept while their file does not change, and what Properties shows for a board connector –
//! its family from a library's board MPN table and the housings that mate with it (verified / suggestion).
//!
//! A missing or unreadable file is a Messages warning (once per file and problem); lookups continue without it.
//! Nothing here writes a file.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

use tr_model::harness_lib::HarnessLibrary;
use tr_model::harness_lookup::{self, BoardLookup, LibRef, MateOption};

/// Seconds between two looks at the files of the list.
const RECHECK_S: f64 = 2.0;

#[derive(Debug, Clone)]
struct Loaded {
    path: String,
    name: String,
    stamp: Option<(SystemTime, u64)>,
    lib: Option<HarnessLibrary>,
}

/// The libraries of the Preferences list, read.
#[derive(Debug, Default)]
pub struct LibsInUse {
    paths: Vec<String>,
    entries: Vec<Loaded>,
    checked: Option<f64>,
    warned: BTreeSet<String>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl LibsInUse {
    /// Re-reads the list when it changed, and a file whose time / size changed, at most every [`RECHECK_S`]
    /// seconds (`now` = egui input time). Problems go to `messages` as `[Warning]` lines, once each.
    pub fn refresh(&mut self, paths: &[String], now: f64, messages: &mut Vec<String>) {
        let same = paths == self.paths.as_slice();
        if same
            && self
                .checked
                .is_some_and(|t| now - t < RECHECK_S && now >= t)
        {
            return;
        }
        self.checked = Some(now);
        let mut next = Vec::with_capacity(paths.len());
        for p in paths {
            let path = Path::new(p);
            let st = stamp(path);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone());
            if let Some(old) = self.entries.iter().find(|e| &e.path == p) {
                if old.stamp == st && st.is_some() {
                    next.push(old.clone());
                    continue;
                }
            }
            let lib = match std::fs::read(path) {
                Err(e) => {
                    self.warn(
                        messages,
                        format!("[Warning] harness library {p} not read ({e}) – the lookups continue without it"),
                    );
                    None
                }
                Ok(bytes) => match HarnessLibrary::from_bytes(&bytes) {
                    Ok(l) => Some(l),
                    Err(e) => {
                        self.warn(
                            messages,
                            format!("[Warning] harness library {p}: {e} – the lookups continue without it"),
                        );
                        None
                    }
                },
            };
            next.push(Loaded {
                path: p.clone(),
                name,
                stamp: st,
                lib,
            });
        }
        self.paths = paths.to_vec();
        self.entries = next;
    }

    fn warn(&mut self, messages: &mut Vec<String>, line: String) {
        if self.warned.insert(line.clone()) {
            messages.push(line);
        }
    }

    /// Paths listed (read or not).
    pub fn listed(&self) -> usize {
        self.paths.len()
    }

    /// The libraries that could be read, in the order of the list.
    pub fn libs(&self) -> Vec<LibRef<'_>> {
        self.entries
            .iter()
            .filter_map(|e| {
                e.lib.as_ref().map(|lib| LibRef {
                    name: e.name.as_str(),
                    lib,
                })
            })
            .collect()
    }
}

/// What Properties shows for a board component: the lookup and, when its family is known, every housing judged.
#[derive(Debug, Clone)]
pub struct ConnectorView {
    pub lookup: BoardLookup,
    pub mates: Vec<MateOption>,
}

/// The board component's lookup over the libraries in use (`None` when no library is listed).
pub fn connector_view(
    libs: &LibsInUse,
    mpn_params: &[String],
    board: &tr_model::Board,
    c: &tr_model::Component,
) -> Option<ConnectorView> {
    if libs.listed() == 0 {
        return None;
    }
    let refs = libs.libs();
    // positions from the footprint: distinct pad designators (unnamed pads – mounting holes – do not count)
    let pads: BTreeSet<&str> = board
        .pads_of(c.id)
        .map(|p| p.name.trim())
        .filter(|n| !n.is_empty())
        .collect();
    let lookup = harness_lookup::board_lookup(
        &refs,
        c.parameters.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        mpn_params,
        (!pads.is_empty()).then_some(pads.len() as u32),
    );
    let mates = lookup
        .found
        .as_ref()
        .map(|m| harness_lookup::mating_parts(&refs, &m.facts))
        .unwrap_or_default();
    Some(ConnectorView { lookup, mates })
}

/// The HARNESS section of a board component's Properties.
pub fn connector_ui(ui: &mut egui::Ui, v: &ConnectorView, id: u64) {
    crate::inspector_section(ui, "HARNESS");
    let warn = ui.visuals().warn_fg_color;
    egui::Grid::new(("bp_harness", id))
        .num_columns(2)
        .show(ui, |ui| match &v.lookup.found {
            Some(m) => {
                ui.label("Family");
                ui.label(&m.facts.family_name)
                    .on_hover_text(format!("board MPN table of {}", m.library_name));
                ui.end_row();
                ui.label("MPN");
                ui.label(format!("{} ({})", v.lookup.mpn, v.lookup.mpn_param));
                ui.end_row();
                ui.label("Role");
                ui.label(m.facts.role.map(|r| r.as_str()).unwrap_or("–"));
                ui.end_row();
                ui.label("Positions");
                ui.label(format!(
                    "{} in {} row(s){}",
                    m.facts.positions,
                    m.facts.rows,
                    if m.facts.keying.is_empty() {
                        String::new()
                    } else {
                        format!(", keying {}", m.facts.keying)
                    }
                ));
                ui.end_row();
            }
            None => {
                ui.label("Family");
                ui.colored_label(warn, "unknown family")
                    .on_hover_text(&v.lookup.reason);
                ui.end_row();
            }
        });
    if v.lookup.found.is_none() {
        ui.label(egui::RichText::new(&v.lookup.reason).small());
    }
    for w in &v.lookup.warnings {
        ui.colored_label(warn, w);
    }
    for n in &v.lookup.notes {
        ui.label(egui::RichText::new(n).small());
    }
    if v.lookup.found.is_some() {
        let offered: Vec<&MateOption> = v.mates.iter().filter(|m| m.compat.offered()).collect();
        ui.label(format!("Mating housings ({})", offered.len()));
        if offered.is_empty() {
            ui.weak("none in the libraries in use");
        }
        for m in offered {
            ui.label(format!("{} – {}", m.mpn, m.compat.word()))
                .on_hover_text(format!("{} ({})", m.reason, m.library_name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_warns_once_and_a_changed_file_is_read_again() {
        let dir = std::env::temp_dir().join(format!("tr_hluse_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("Missing.TrHlib").to_string_lossy().to_string();
        let good = dir.join("Good.TrHlib");
        let mut ids = tr_model::our_id::SeededIds::new(5);
        let lib = HarnessLibrary::new("Good", &mut ids);
        std::fs::write(&good, lib.to_text().unwrap()).unwrap();
        let good_s = good.to_string_lossy().to_string();
        let paths = vec![missing.clone(), good_s.clone()];
        let (mut u, mut msgs) = (LibsInUse::default(), Vec::new());
        u.refresh(&paths, 0.0, &mut msgs);
        assert_eq!(msgs.len(), 1, "{msgs:?}");
        assert!(
            msgs[0].starts_with("[Warning] harness library ") && msgs[0].contains("Missing.TrHlib")
        );
        assert_eq!(u.listed(), 2);
        assert_eq!(u.libs().len(), 1);
        assert_eq!(u.libs()[0].name, "Good.TrHlib");
        // later rounds: no second warning
        u.refresh(&paths, 5.0, &mut msgs);
        assert_eq!(msgs.len(), 1);
        // a broken file
        std::fs::write(&good, "{ not a library").unwrap();
        u.refresh(&paths, 10.0, &mut msgs);
        assert_eq!(u.libs().len(), 0);
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
