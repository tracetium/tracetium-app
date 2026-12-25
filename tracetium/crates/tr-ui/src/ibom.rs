//! Reports › Interactive BOM (HTML): the parts list with a picture of the board in one file for the browser
//! (QUEUE Q-502). The page itself is made by the crate `tr-ibom`; here are the board, the variants and the file.
use std::path::PathBuf;

use tr_io_refeda::project::ProjectVariant;
use tr_out::assembly::Variant;

use crate::{project, tab_name, toast, variant_board, TracetiumApp, VERSION};

/// Name of the first entry of the page's variant list: every part as designed.
pub const NO_VARIATIONS: &str = "[No Variations]";

impl TracetiumApp {
    /// The menu item. Without a board it stays in the menu and says why it cannot be used.
    pub(crate) fn interactive_bom_menu_item(&mut self, ui: &mut egui::Ui) {
        let board = self.active_board.clone();
        let item = egui::Button::new("Interactive BOM (HTML)");
        let clicked = ui
            .add_enabled(board.is_some(), item)
            .on_hover_text(
                "One file for the browser: the board from both sides and its parts list, with ticks for the parts already placed",
            )
            .on_disabled_hover_text("Open a project with a board first")
            .clicked();
        if clicked {
            if let Some(doc) = board {
                let files: Vec<PathBuf> = self.interactive_bom(&doc).into_iter().collect();
                self.toast = Some(toast::files_written("Interactive BOM", &files));
            }
            ui.close();
        }
    }

    /// Write `<board> Interactive BOM.html` into the BOM folder of the project outputs: all variants of the project,
    /// the current one shown first, with the same parts as Reports › Bill of Materials. Returns the written file.
    pub fn interactive_bom(&mut self, doc: &str) -> Option<PathBuf> {
        let current = self.variant.clone();
        let p = self.project.as_mut()?;
        let project = p.file.file_stem()?.to_string_lossy().to_string();
        let dir = p.dir.join(format!("Project Outputs for {project}/BOM"));
        let variants = p.variants();
        let params = p.parameters();
        let (parts, notes) = p.compiled_parts();
        let board = match p.load_board(doc) {
            Ok(lb) => lb.board(),
            Err(e) => {
                self.messages = vec![format!("[Error] {e}")];
                return None;
            }
        };
        let special = tr_out::font::with_special_strings(board, &params);
        let board = special.as_ref().unwrap_or(board);
        let with_parts = project::bom_board(board, &parts);
        let all = with_parts.as_ref().unwrap_or(board);
        let added = all.components().len() - board.components().len();

        let alternates: Vec<Option<tr_model::Board>> = variants
            .iter()
            .map(|v: &ProjectVariant| (!v.params.is_empty()).then(|| variant_board(all, v)))
            .collect();
        let mut pages = vec![tr_ibom::BomVariant {
            name: NO_VARIATIONS,
            board: all,
            fitted: Variant::default(),
        }];
        pages.extend(
            variants
                .iter()
                .zip(&alternates)
                .map(|(v, alternate)| tr_ibom::BomVariant {
                    name: &v.name,
                    board: alternate.as_ref().unwrap_or(all),
                    fitted: Variant {
                        not_fitted: v.not_fitted.clone(),
                    },
                }),
        );
        let first = current.and_then(|c| variants.iter().position(|v| v.name == c));
        let stem = tab_name(doc);
        let stem = stem
            .trim_end_matches(".PcbDoc")
            .trim_end_matches(".pcbdoc")
            .to_string();
        let program = format!("Tracetium {VERSION}");
        let file = tr_ibom::interactive_bom(
            board,
            &pages,
            first.map_or(0, |i| i + 1),
            &tr_ibom::PageInfo {
                project: &project,
                board: &stem,
                program: &program,
            },
            format!("{stem} Interactive BOM.html"),
        );

        let path = dir.join(&file.name);
        let written =
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &file.bytes));
        if let Err(e) = written {
            self.messages = vec![format!("[Error] {}: {e}", path.display())];
            return None;
        }
        let mut messages = vec![format!("Interactive BOM {stem} → {}", path.display())];
        messages.extend(notes.iter().map(|e| format!("[Warning] BOM: {e}")));
        if added > 0 {
            messages.push(format!(
                "[Info] BOM: {added} schematic-only part(s) without a footprint on the board listed (compiled schematic)"
            ));
        }
        messages.extend(file.skipped.iter().map(|(what, n)| {
            format!(
                "[Warning] {}: {n} × {what} not representable – left out",
                file.name
            )
        }));
        self.messages = messages;
        Some(path)
    }
}
