//! The Snippets panel: the files of the snippets folder with their pictures, in their folders, and a search.
use super::file::Kind;
use super::library::{Entry, Picture, Shown};
use super::{insert_refusal, open_refusal, save_refusal, Cmd, Snippets, SAVE_LABEL};
use crate::project::OpenProject;
use egui::{Rect, Sense, Vec2};
use std::sync::Arc;
use tr_render::View;

/// Hint of the search field.
pub const PANEL_HINT: &str = "Search the snippets";

const PICTURE: Vec2 = Vec2::new(96.0, 64.0);

/// Why the commands on a snippet cannot run now, `None` = they can.
struct Refused {
    save: Option<&'static str>,
    sheet: Option<&'static str>,
    board: Option<&'static str>,
    open: Option<&'static str>,
}

impl Refused {
    fn insert(&self, kind: Kind) -> Option<&'static str> {
        match kind {
            Kind::Sheet => self.sheet,
            Kind::Board => self.board,
        }
    }
}

/// Does the search text find `e`: every word is in its name or its folder.
fn found(e: &Entry, search: &str) -> bool {
    let text = format!("{}/{}", e.folder, e.name).to_lowercase();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|w| text.contains(w))
}

impl Snippets {
    /// Draw the panel; `doc` is the document in front.
    pub(crate) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        project: Option<&OpenProject>,
        doc: Option<&str>,
    ) -> Option<Cmd> {
        let refused = Refused {
            save: save_refusal(project, doc),
            sheet: insert_refusal(project, doc, Kind::Sheet),
            board: insert_refusal(project, doc, Kind::Board),
            open: open_refusal(project),
        };
        let mut cmd = self.buttons(ui, &refused);
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(PANEL_HINT)
                .desired_width(f32::INFINITY),
        )
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, PANEL_HINT));
        let Some(folder) = self.folder.clone() else {
            ui.weak("No snippets folder is chosen.");
            if ui.button("Choose Folder…").clicked() {
                cmd = Some(Cmd::ChooseFolder);
            }
            return cmd;
        };
        // taken out while the rows ask for pictures
        let Some(listing) = self.listing.take() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!("Reading {}", folder.display()));
            });
            return cmd;
        };
        for n in &listing.notes {
            ui.colored_label(ui.visuals().warn_fg_color, n);
        }
        let rows: Vec<&Entry> = (listing.entries.iter())
            .filter(|e| found(e, &self.search))
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("snippets_list")
            .auto_shrink(false)
            .show(ui, |ui| {
                if listing.entries.is_empty() {
                    ui.weak("No snippets yet. Select objects on a sheet or board and save them:");
                    if ui
                        .add_enabled(refused.save.is_none(), egui::Button::new(SAVE_LABEL))
                        .on_disabled_hover_text(refused.save.unwrap_or_default())
                        .clicked()
                    {
                        cmd = Some(Cmd::Save);
                    }
                } else if rows.is_empty() {
                    ui.weak(format!("Nothing found for \"{}\".", self.search.trim()));
                    if ui.button("Clear Search").clicked() {
                        self.search.clear();
                    }
                }
                // the files of the snippets folder itself, then one folder after the other
                for e in rows.iter().filter(|e| e.folder.is_empty()) {
                    cmd = self.row(ui, e, &refused).or(cmd.take());
                }
                for f in &listing.folders {
                    let inside: Vec<_> = rows.iter().filter(|e| e.folder == *f).collect();
                    if inside.is_empty() && !self.search.trim().is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("{f} ({})", inside.len()))
                        .id_salt(("snippets_folder", f))
                        .default_open(true)
                        .show(ui, |ui| {
                            for e in inside {
                                cmd = self.row(ui, e, &refused).or(cmd.take());
                            }
                        });
                }
            });
        self.listing = Some(listing);
        cmd
    }

    /// The commands on the selected snippet and on the folder.
    fn buttons(&self, ui: &mut egui::Ui, refused: &Refused) -> Option<Cmd> {
        let mut cmd = None;
        let selected = self.selected.as_ref();
        let kind = selected.and_then(|s| Kind::of(s));
        ui.horizontal_wrapped(|ui| {
            let why = match kind {
                None => Some("Pick a snippet below first."),
                Some(k) => refused.insert(k),
            };
            let insert = ui
                .add_enabled(why.is_none(), egui::Button::new("Insert"))
                .on_hover_text(INSERT_HOVER)
                .on_disabled_hover_text(why.unwrap_or_default());
            let save = ui
                .add_enabled(refused.save.is_none(), egui::Button::new("Save Selection…"))
                .on_hover_text("Keep the selected objects as a new snippet.")
                .on_disabled_hover_text(refused.save.unwrap_or_default());
            let delete = ui
                .add_enabled(selected.is_some(), egui::Button::new("Delete…"))
                .on_hover_text("Move the snippet to the recycle bin (asks first).")
                .on_disabled_hover_text("Pick a snippet below first.");
            let refresh = ui.button("Refresh").on_hover_text("Read the folder again.");
            let folder = self
                .folder
                .as_ref()
                .map_or(String::new(), |f| f.display().to_string());
            let choose = ui
                .button("Folder…")
                .on_hover_text(format!("Use another snippets folder. Now: {folder}"));
            for (r, c) in [
                (insert, selected.cloned().map(Cmd::Insert)),
                (save, Some(Cmd::Save)),
                (delete, selected.cloned().map(Cmd::Delete)),
                (refresh, Some(Cmd::Refresh)),
                (choose, Some(Cmd::ChooseFolder)),
            ] {
                if r.clicked() {
                    cmd = c;
                }
            }
        });
        cmd
    }

    /// One snippet: its picture, name and what is in it.
    fn row(&mut self, ui: &mut egui::Ui, e: &Entry, refused: &Refused) -> Option<Cmd> {
        let size = Vec2::new(ui.available_width().max(PICTURE.x), PICTURE.y + 6.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let selected = self.selected.as_ref() == Some(&e.path);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &e.name)
        });
        if ui.is_rect_visible(rect) {
            self.want(ui.ctx(), e);
            self.draw_row(ui, e, rect, &resp, selected);
        }
        let mut cmd = None;
        if resp.clicked() || resp.secondary_clicked() {
            self.selected = Some(e.path.clone());
        }
        let why = refused.insert(e.kind);
        if resp.double_clicked() {
            // refused: the command says why in Messages
            cmd = Some(Cmd::Insert(e.path.clone()));
        }
        let about = match self.shown(&e.path) {
            Some(Err(why)) => format!("{}\nCannot be read: {why}", e.path.display()),
            _ => e.path.display().to_string(),
        };
        resp.context_menu(|ui| {
            for (label, why, c) in [
                ("Insert", why, Cmd::Insert(e.path.clone())),
                ("Open as Document", refused.open, Cmd::Open(e.path.clone())),
                (
                    "Show in Folder",
                    None,
                    Cmd::OpenFolder(e.path.parent().unwrap_or(&e.path).to_path_buf()),
                ),
                ("Delete…", None, Cmd::Delete(e.path.clone())),
            ] {
                if ui
                    .add_enabled(why.is_none(), egui::Button::new(label))
                    .on_disabled_hover_text(why.unwrap_or_default())
                    .clicked()
                {
                    cmd = Some(c);
                    ui.close();
                }
            }
        });
        resp.on_hover_text(about);
        cmd
    }

    fn draw_row(
        &mut self,
        ui: &egui::Ui,
        e: &Entry,
        rect: Rect,
        resp: &egui::Response,
        selected: bool,
    ) {
        let look = ui.style().interact_selectable(resp, selected);
        if selected || resp.hovered() {
            ui.painter().rect_filled(rect, 3.0, look.weak_bg_fill);
        }
        let frame = Rect::from_min_size(rect.min + Vec2::splat(3.0), PICTURE);
        let mut damaged = false;
        let (about, bad) = match self.shown(&e.path) {
            None => ("reading…".to_string(), false),
            Some(Err(why)) => (format!("cannot be read: {why}"), true),
            Some(Ok(s)) => {
                // a file the reader took can still hold what no painter expects
                let drawn = std::panic::AssertUnwindSafe(|| draw(ui, frame, s));
                damaged = std::panic::catch_unwind(drawn).is_err();
                (s.about.clone(), false)
            }
        };
        if damaged {
            let why = "the file is damaged and cannot be drawn".to_string();
            self.shown.insert(e.path.clone(), (e.stamp, Some(Err(why))));
        }
        let visuals = ui.visuals();
        let line = visuals.widgets.noninteractive.bg_stroke;
        ui.painter()
            .rect_stroke(frame, 0.0, line, egui::StrokeKind::Outside);
        let text = Rect::from_min_max(egui::pos2(frame.right() + 8.0, rect.top()), rect.max);
        let painter = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
        let put = |y: f32, s: &str, style: egui::TextStyle, color| {
            let font = style.resolve(ui.style());
            let g = painter.layout(s.to_string(), font, color, text.width().max(20.0));
            let h = g.size().y;
            painter.galley(egui::pos2(text.left(), y), g, color);
            y + h
        };
        let y = put(
            rect.top() + 4.0,
            &e.name,
            egui::TextStyle::Body,
            look.text_color(),
        );
        let color = if bad {
            visuals.warn_fg_color
        } else {
            visuals.weak_text_color()
        };
        put(y + 2.0, &about, egui::TextStyle::Small, color);
    }
}

const INSERT_HOVER: &str =
    "Hang the snippet on the cursor: a click places it, Esc cancels. Ctrl+V places it again.";

/// Draw the picture of a snippet into `frame`.
fn draw(ui: &egui::Ui, frame: Rect, s: &Arc<Shown>) {
    let painter = ui.painter().with_clip_rect(frame.intersect(ui.clip_rect()));
    let mut view = View::new(frame);
    match &s.picture {
        Picture::Sheet(sheet, area) => {
            view.fit(*area, 0.03);
            tr_render::sheet::paint_sheet(&painter, &view, sheet);
        }
        Picture::Board(scene, area) => {
            view.fit(*area, 0.03);
            let shown = tr_render::board::visible_by_default;
            tr_render::board::paint_board(&painter, &view, scene, &shown, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_of_the_search_is_in_the_name_or_the_folder() {
        let e = Entry {
            path: "Power/Buck 3V3.SchDoc".into(),
            folder: "Power".into(),
            name: "Buck 3V3".into(),
            kind: Kind::Sheet,
            stamp: (None, 0),
        };
        for s in ["", " ", "buck", "3v3 BUCK", "pow buck"] {
            assert!(found(&e, s), "{s}");
        }
        for s in ["boost", "buck 5v", "schdoc"] {
            assert!(!found(&e, s), "{s}");
        }
    }
}
