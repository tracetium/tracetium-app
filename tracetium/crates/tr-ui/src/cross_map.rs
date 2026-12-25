//! The sheet ↔ board mapping of the open project (QUEUE Q-233), kept between uses: compiling every sheet for each
//! probe or selection change would be too slow on a large project.
//!
//! The compiled sheets are kept on their own: an edit of the board alone does not compile them again.
//!
//! A kept mapping is used only while everything it was made from is unchanged – the edit revisions of every sheet
//! and of the board, the documents themselves (one read again from disk starts at the revision it had before) and the
//! project's connectivity options, the board-level designators included.
use std::sync::Arc;
use tr_conn::cross::CrossMap;
use tr_model::sch::DocKind;

/// What the kept compiled sheets were made from.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    /// Schematic documents in project order with their edit revisions.
    sheets: Vec<(String, u64)>,
    /// [`crate::project::OpenProject::loads`].
    loads: u64,
    options: tr_conn::Options,
}

/// The compiled sheets and the mapping made last (one board at a time).
#[derive(Debug, Default)]
pub struct CrossCache {
    design: Option<(Key, tr_conn::Netlist)>,
    /// Counts the compiled designs.
    designs: u64,
    /// The mapping with its board document and the edit revision of that. Goes with the design.
    map: Option<(String, u64, Arc<CrossMap>)>,
}

impl crate::project::OpenProject {
    /// The counterparts between the project's sheets and its PCB document `board`, as both are in the editors
    /// (unsaved edits included). Loads what is not loaded yet. `Err`: a sheet or the board does not load – a mapping
    /// without it would call its parts missing.
    pub fn cross_map(&mut self, board: &str) -> Result<Arc<CrossMap>, String> {
        self.compiled_design()?;
        if let Err(e) = self.load_board(board) {
            return Err(e.clone());
        }
        // a board read just now can change the key
        self.compiled_design()?;
        let Some(Ok(lb)) = self.boards.get(board) else {
            return Err(format!("{board} is not loaded"));
        };
        let kept = &mut self.cross;
        if let Some((b, revision, map)) = &kept.map {
            if b == board && *revision == lb.ed.revision {
                return Ok(map.clone());
            }
        }
        let Some((_, design)) = &kept.design else {
            return Err("the sheets are not compiled".into());
        };
        let map = Arc::new(CrossMap::build(design, lb.board()));
        kept.map = Some((board.to_string(), lb.ed.revision, map.clone()));
        Ok(map)
    }

    /// The compiled sheets of the project as they are in the editors, with a number that changes with every new
    /// compilation. Loads what is not loaded yet.
    pub fn compiled_design(&mut self) -> Result<(u64, &tr_conn::Netlist), String> {
        let docs: Vec<String> = self
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        if docs.is_empty() {
            return Err("the project has no schematic document".into());
        }
        for d in &docs {
            self.load(d)?;
        }
        let mut options = self.conn_options();
        options.board_designators = std::fs::read(crate::syncopts::annotation_file_of(&self.file))
            .map(|b| tr_conn::parse_board_designators(&String::from_utf8_lossy(&b)))
            .unwrap_or_default();
        options.board_designators = self.board_designators();
        let Some(Ok(lb)) = self.boards.get(board) else {
            return Err(format!("{board} is not loaded"));
        };
        let sheets: Vec<(&str, &tr_edit::SheetEditor)> = docs
            .iter()
            .filter_map(|d| Some((d.as_str(), self.sheets.get(d)?.as_ref().ok()?)))
            .collect();
        let key = Key {
            sheets: sheets
                .iter()
                .map(|(d, ed)| (d.to_string(), ed.revision))
                .collect(),
            loads: self.loads,
            options,
        };
        let kept = &mut self.cross;
        if kept.design.as_ref().is_none_or(|(k, _)| *k != key) {
            kept.map = None;
            let ins: Vec<tr_conn::SheetIn> = sheets
                .iter()
                .map(|(doc, ed)| tr_conn::SheetIn {
                    doc,
                    sheet: &ed.sheet,
                })
                .collect();
            let design = tr_conn::compile(&ins, &key.options);
            kept.design = Some((key, design));
            kept.designs += 1;
        }
        match &kept.design {
            Some((_, design)) => Ok((kept.designs, design)),
            None => Err("the sheets are not compiled".into()),
        }
    }
}
