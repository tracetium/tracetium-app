//! What a reader could not use of a library, or of the images and harness objects of a sheet, said in Messages (QUEUE Q-250): one line
//! for each file, again only when it changes. A board says it when it is opened (`inventory::board_message`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tr_io_refeda::{pcblib::LibFootprint, schlib::LibComponent};

/// So many notes of a file are quoted, the others are counted.
const QUOTED: usize = 3;

/// What is read of a file.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Symbols,
    Footprints,
    Images,
    Harness,
}

#[derive(Default)]
struct Inner {
    /// The notes last said for what was read of a file (an integrated library has symbols and footprints).
    said: HashMap<(String, Part), Vec<String>>,
    /// Lines that Messages does not have yet.
    lines: Vec<String>,
}

/// The notes of the files a project reads. A clone shares them: libraries are read in many places, Messages takes the
/// lines with [`ReaderNotes::take`].
#[derive(Clone, Default)]
pub struct ReaderNotes(Arc<Mutex<Inner>>);

impl ReaderNotes {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `notes` = what the reader could not use of `part` of the file `path` this time.
    pub fn add(&self, path: &Path, part: Part, notes: Vec<String>) {
        let mut all = self.inner();
        let key = (path.to_string_lossy().to_string(), part);
        if all.said.get(&key).map_or(&[][..], Vec::as_slice) == notes {
            return;
        }
        all.lines.extend(line(&key.0, &notes));
        all.said.insert(key, notes);
    }

    /// The lines not taken yet.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.inner().lines)
    }

    /// The footprints of the library file `path`; its notes, or why it cannot be read, are added.
    pub fn footprints(&self, path: &Path) -> Result<Vec<LibFootprint>, String> {
        self.noted(path, Part::Footprints, read_footprints(path))
    }

    /// The components of the library file `path`, as [`ReaderNotes::footprints`].
    pub fn components(&self, path: &Path) -> Result<Vec<LibComponent>, String> {
        self.noted(path, Part::Symbols, read_components(path))
    }

    /// An error is the caller's to say.
    fn noted<T>(&self, path: &Path, part: Part, r: Read<T>) -> Result<Vec<T>, String> {
        let (all, notes) = r.map_err(|e| e.to_string())?;
        self.add(path, part, notes);
        Ok(all)
    }
}

/// What a library holds, and the notes of its reader.
pub type Read<T> = tr_io_refeda::Result<(Vec<T>, Vec<String>)>;

fn is_intlib(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("IntLib"))
}

/// The components of a schematic library, or of the ones in an integrated library.
pub fn read_components(path: &Path) -> Read<LibComponent> {
    if is_intlib(path) {
        tr_io_refeda::schlib::read_intlib_components_reported(path)
    } else {
        tr_io_refeda::schlib::read_schlib_reported(&std::fs::read(path)?)
    }
}

/// The footprints of a footprint library, or of the ones in an integrated library.
pub fn read_footprints(path: &Path) -> Read<LibFootprint> {
    if is_intlib(path) {
        tr_io_refeda::pcblib::read_intlib_footprints_reported(path)
    } else {
        tr_io_refeda::pcblib::read_pcblib_reported(&std::fs::read(path)?)
    }
}

/// The Messages line for the notes of the file `path`, damage before the limits of the reader; None without notes.
fn line(path: &str, notes: &[String]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (limits, damage): (Vec<&str>, Vec<&str>) = notes
        .iter()
        .map(String::as_str)
        .partition(|n| tr_io_refeda::pcblib::is_limit(n));
    let what = if damage.is_empty() {
        "not everything is shown"
    } else {
        "damaged, not everything could be read"
    };
    let all = [damage, limits].concat();
    let quoted = all[..all.len().min(QUOTED)].join("; ");
    let more = match notes.len().saturating_sub(QUOTED) {
        0 => String::new(),
        n => format!("; and {n} more"),
    };
    Some(format!("[Warning] {file}: {what} – {quoted}{more}"))
}

impl crate::TracetiumApp {
    /// Messages takes the lines of the files read since the last frame.
    pub(crate) fn say_reader_notes(&mut self) {
        if let Some(p) = &self.project {
            self.messages.extend(p.reader_notes.take());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_once_until_its_notes_change() {
        let notes = ReaderNotes::default();
        let path = Path::new("/lib/A.SchLib");
        let of = |n: usize| -> Vec<String> { (1..=n).map(|k| format!("n{k}")).collect() };
        notes.add(path, Part::Symbols, of(0));
        assert!(notes.take().is_empty());
        let head = "[Warning] A.SchLib: damaged, not everything could be read – n1";
        notes.clone().add(path, Part::Symbols, of(1));
        assert_eq!(notes.take(), [head]);
        notes.add(path, Part::Symbols, of(1));
        assert!(notes.take().is_empty());
        notes.add(path, Part::Symbols, of(5));
        assert_eq!(notes.take(), [format!("{head}; n2; n3; and 2 more")]);
        // sound again, then damaged as before
        notes.add(path, Part::Symbols, of(0));
        notes.add(path, Part::Symbols, of(1));
        assert_eq!(notes.take(), [head]);
        // the sound footprints of the same file do not make its symbols new again
        for _ in 0..2 {
            notes.add(path, Part::Footprints, of(0));
            notes.add(path, Part::Symbols, of(1));
            assert!(notes.take().is_empty());
        }
    }
}
