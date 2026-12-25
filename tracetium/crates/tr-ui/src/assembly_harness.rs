//! The harnesses of a multi-board assembly in its tab: the harness files (`.TrHar`) the entries refer to, as read
//! last. They are read with the boards – when the tab opens and by Reload Boards – and never written from here.

use crate::assembly_doc::AssemblyDoc;
use std::collections::BTreeMap;
use std::path::Path;
use tr_model::assembly_check::Harnesses;
use tr_model::harness::Harness;
use tr_model::our_id::OurId;

/// The harness document `file`, or the reason it cannot be read in a sentence (without the path of the folder).
pub fn read_harness(file: &Path) -> Result<Harness, String> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !file.is_file() {
        return Err(format!("the harness file {name} is not there"));
    }
    let bytes = std::fs::read(file).map_err(|e| crate::open_input::readable_io_error(&e, file))?;
    Harness::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))
}

impl AssemblyDoc {
    /// The harness files as read last, by entry.
    pub fn harnesses_read(&self) -> &Harnesses {
        &self.harness_read
    }

    /// The harness of entry `id` as read last.
    pub fn harness_read(&self, id: OurId) -> Result<&Harness, String> {
        match self.harness_read.get(&id) {
            Some(Ok(h)) => Ok(h),
            Some(Err(e)) => Err(e.clone()),
            None => Err("harness not read".to_string()),
        }
    }

    /// Reads the harness files again – all with `reread`, else only those not read yet. True: a reading is not the
    /// one it was.
    pub(crate) fn refresh_harnesses(&mut self, reread: bool) -> bool {
        let mut fresh: BTreeMap<String, Result<Harness, String>> = BTreeMap::new();
        let mut now = Harnesses::new();
        for h in self.ed.assembly().harnesses() {
            let read = match self.harness_read.get(&h.id()) {
                Some(Ok(before)) if !reread => Ok(before.clone()),
                _ => fresh
                    .entry(h.file.clone())
                    .or_insert_with(|| read_harness(&self.project_path(&h.file)))
                    .clone(),
            };
            now.insert(h.id(), read);
        }
        let changed = now != self.harness_read;
        self.harness_read = now;
        changed
    }
}
