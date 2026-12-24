//! The sheet ↔ board mapping of the open project (QUEUE Q-233), kept between uses: compiling every sheet for each
//! probe or selection change would be too slow on a large project.
//!
//! A kept mapping is used only while everything it was made from is unchanged – the edit revisions of every sheet
//! and of the board, the documents themselves (one read again from disk starts at the revision it had before) and the
//! project's connectivity options, the board-level designators included.
use std::sync::Arc;
use tr_conn::cross::CrossMap;
use tr_model::sch::DocKind;

/// What a kept mapping was made from.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    board: String,
    board_revision: u64,
    /// Schematic documents in project order with their edit revisions.
    sheets: Vec<(String, u64)>,
    /// [`crate::project::OpenProject::loads`].
    loads: u64,
    options: tr_conn::Options,
}

/// The mapping made last (one board at a time).
#[derive(Debug, Default)]
pub struct CrossCache(Option<(Key, Arc<CrossMap>)>);

impl crate::project::OpenProject {
    /// The counterparts between the project's sheets and its PCB document `board`, as both are in the editors
    /// (unsaved edits included). Loads what is not loaded yet. `Err`: a sheet or the board does not load – a mapping
    /// without it would call its parts missing.
    pub fn cross_map(&mut self, board: &str) -> Result<Arc<CrossMap>, String> {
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
        if let Err(e) = self.load_board(board) {
            return Err(e.clone());
        }
        let mut options = self.conn_options();
        options.board_designators = std::fs::read(crate::syncopts::annotation_file_of(&self.file))
            .map(|b| tr_conn::parse_board_designators(&String::from_utf8_lossy(&b)))
            .unwrap_or_default();
        let Some(Ok(lb)) = self.boards.get(board) else {
            return Err(format!("{board} is not loaded"));
        };
        let sheets: Vec<(&str, &tr_edit::SheetEditor)> = docs
            .iter()
            .filter_map(|d| Some((d.as_str(), self.sheets.get(d)?.as_ref().ok()?)))
            .collect();
        let key = Key {
            board: board.to_string(),
            board_revision: lb.ed.revision,
            sheets: sheets
                .iter()
                .map(|(d, ed)| (d.to_string(), ed.revision))
                .collect(),
            loads: self.loads,
            options,
        };
        if let Some((k, map)) = &self.cross.0 {
            if *k == key {
                return Ok(map.clone());
            }
        }
        let ins: Vec<tr_conn::SheetIn> = sheets
            .iter()
            .map(|(doc, ed)| tr_conn::SheetIn {
                doc,
                sheet: &ed.sheet,
            })
            .collect();
        let design = tr_conn::compile(&ins, &key.options);
        let map = Arc::new(CrossMap::build(&design, lb.board()));
        self.cross.0 = Some((key, map.clone()));
        Ok(map)
    }
}
