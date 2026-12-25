//! Open Board Project: from a board entry of a multi-board assembly to the project it comes from. The assembly tab
//! stays open; another open project is left the usual way, with the question about unsaved documents.

use crate::assembly_doc::{board_file, clean_path};
use crate::open_input::{self, Resolved};
use std::path::{Path, PathBuf};
use tr_model::our_id::OurId;

fn absolute(p: &Path) -> PathBuf {
    clean_path(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}

impl crate::TracetiumApp {
    /// Opens the project of the board entry `id` of the assembly `key` with that board in front. A project that is open
    /// already keeps its state. What does not work is told in Messages.
    pub fn assembly_open_board(&mut self, key: &str, id: OurId) {
        let Some((project, board)) = self.assembly_docs.get(key).and_then(|d| {
            let b = d.assembly().board(id)?;
            Some((absolute(&d.project_path(&b.project)), b.board.clone()))
        }) else {
            return;
        };
        if self.has_open(&project) {
            if !self.show_board_of_open_project(&board) {
                let file = project.display();
                self.messages
                    .push(format!("{file} does not list the board document {board}"));
            }
            return;
        }
        // the board's own path carries the wish "with this board in front" through the question about unsaved
        // documents; it is used when it leads to this project (another project beside it may list the board too)
        let file = board_file(&project, &board).to_string_lossy().into_owned();
        let ours = |r: &Resolved| matches!(r, Resolved::Project { file, doc: Some(_) } if absolute(file) == project);
        let input = match open_input::resolve(&file) {
            Ok(r) if ours(&r) => file,
            _ => project.to_string_lossy().into_owned(),
        };
        match self.open_input(&input) {
            Err(e) => self.messages.push(e),
            Ok(()) if self.has_open(&project) => {
                self.show_board_of_open_project(&board);
            }
            Ok(()) => {} // the question about unsaved documents is open
        }
    }

    fn has_open(&self, project: &Path) -> bool {
        let open = self.project.as_ref();
        open.is_some_and(|p| absolute(&p.file) == project)
    }

    /// Brings the board document to the front; false when the open project does not list it.
    fn show_board_of_open_project(&mut self, board: &str) -> bool {
        let doc = self.project.as_ref().and_then(|p| {
            let mut docs = p.project.documents.iter().map(|d| &d.path);
            docs.find(|d| d.replace('\\', "/").eq_ignore_ascii_case(board))
                .cloned()
        });
        if let Some(d) = &doc {
            self.open_document(d);
        }
        doc.is_some()
    }
}
