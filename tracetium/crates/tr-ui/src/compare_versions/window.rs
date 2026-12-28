//! The window of a comparison: the list of the differences beside the picture, the fade between the two versions, the
//! way from difference to difference.

use super::picture::{self, Look, Picture};
use super::{Chooser, Comparison, Content, Row};
use tr_edit::versions::Change;
use tr_model::layer::Layer;
use tr_model::Rect;
use tr_render::View;

const LIST_WIDTH: f32 = 330.0;
/// Room for what is said about the selected difference.
const DETAILS_HEIGHT: f32 = 120.0;

/// The open comparison.
pub struct CompareWindow {
    pub comparison: Comparison,
    pub look: Look,
    /// The selected difference (index into the rows).
    pub selected: Option<usize>,
    /// Only the rows that contain this text.
    pub filter: String,
    pub(super) picture: Picture,
    /// What was chosen, for Other Versions….
    chooser: Chooser,
    view: Option<View>,
    /// Zoom onto this in the next frame.
    go_to: Option<Rect>,
    /// Bring the selected row into the list.
    scroll: bool,
    started: bool,
}

/// What a frame of the window asks the app for.
#[derive(Default)]
struct Asked {
    export: bool,
    other: bool,
    /// Show this difference in the document's own tab.
    in_editor: Option<usize>,
}

/// A line of the list.
enum Line {
    Head(Change, usize),
    Row(usize),
}

impl CompareWindow {
    pub(super) fn new(comparison: Comparison, chooser: Chooser) -> CompareWindow {
        CompareWindow {
            picture: Picture::new(&comparison),
            comparison,
            chooser,
            look: Look::default(),
            selected: None,
            filter: String::new(),
            view: None,
            go_to: None,
            scroll: false,
            started: false,
        }
    }

    /// The document whose editor state is one of the versions.
    pub fn doc(&self) -> Option<&String> {
        self.chooser.doc.as_ref()
    }

    /// Select a difference and zoom onto it. False: it has no place on the document.
    pub fn go(&mut self, i: usize) -> bool {
        let Some(row) = self.comparison.rows.get(i) else {
            return false;
        };
        self.selected = Some(i);
        self.scroll = true;
        // the fade must show the version that has the object
        let [old, new] = self.look.shares();
        let shown = (row.old_box.is_some() && old > 0.0) || (row.new_box.is_some() && new > 0.0);
        if !shown {
            self.look.fade = Look::default().fade;
        }
        let whole = picture::whole(&self.comparison);
        self.go_to = place(row).map(|b| {
            // with its surroundings, so that the place is recognised
            let near = (whole.width().max(whole.height()) / 40).max(tr_model::mm(2.0));
            b.inflate((b.width().max(b.height()) / 2).max(near))
        });
        self.go_to.is_some()
    }

    /// The rows the filter leaves, in list order.
    fn shown(&self) -> Vec<usize> {
        let want = self.filter.trim().to_lowercase();
        let has = |r: &Row| want.is_empty() || r.diff.summary().to_lowercase().contains(&want);
        let rows = self.comparison.rows.iter().enumerate();
        rows.filter(|(_, r)| has(r)).map(|(i, _)| i).collect()
    }

    /// Next / Previous: the neighbour of the selected row among the shown ones, round the end.
    pub fn step(&mut self, forward: bool) {
        let shown = self.shown();
        let n = shown.len();
        let at = shown.iter().position(|i| Some(*i) == self.selected);
        let next = match (at, forward) {
            _ if n == 0 => return,
            (Some(k), true) => (k + 1) % n,
            (Some(k), false) => (k + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        self.go(shown[next]);
    }

    fn ui(&mut self, ui: &mut egui::Ui) -> Asked {
        if !self.started {
            self.started = true;
            self.picture.load_images(ui.ctx(), &mut self.comparison);
        }
        let mut asked = Asked::default();
        self.bar(ui, &mut asked);
        ui.separator();
        let height = ui.available_height().max(320.0);
        ui.horizontal_top(|ui| {
            let size = egui::vec2(LIST_WIDTH, height);
            let down = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(size, down, |ui| {
                ui.set_width(LIST_WIDTH);
                asked.in_editor = self.list(ui, height);
            });
            ui.separator();
            self.canvas(ui, height);
        });
        asked
    }

    fn bar(&mut self, ui: &mut egui::Ui, asked: &mut Asked) {
        let c = &self.comparison;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Old:");
            ui.label(&c.old.name);
            ui.add_space(10.0);
            ui.strong("New:");
            ui.label(&c.new.name);
            ui.add_space(10.0);
            ui.weak(c.counted());
        });
        for gap in c.incomplete() {
            ui.colored_label(ui.visuals().warn_fg_color, gap);
        }
        ui.horizontal_wrapped(|ui| {
            for (name, fade) in [("Old", 0.0), ("Both", 0.5), ("New", 1.0)] {
                let on = self.look.fade == fade;
                if ui
                    .selectable_label(on, name)
                    .on_hover_text("Which version the picture shows")
                    .clicked()
                {
                    self.look.fade = fade;
                }
            }
            ui.add(egui::Slider::new(&mut self.look.fade, 0.0..=1.0).show_value(false))
                .on_hover_text("Fade from the old version (left) to the new one (right)");
            ui.checkbox(&mut self.look.dim, "Dim What Is the Same")
                .on_hover_text("Only the differences stand out");
            self.layer_choice(ui);
            ui.separator();
            let any = !self.shown().is_empty();
            let none = "There is no difference in the list";
            let step = |ui: &mut egui::Ui, name: &str, tip: &str| {
                ui.add_enabled(any, egui::Button::new(name))
                    .on_hover_text(tip)
                    .on_disabled_hover_text(none)
                    .clicked()
            };
            if step(ui, "Previous", "The difference above in the list (Up)") {
                self.step(false);
            }
            if step(ui, "Next", "The difference below in the list (Down)") {
                self.step(true);
            }
            if ui
                .button("Fit")
                .on_hover_text("Show the whole document")
                .clicked()
            {
                self.view = None;
            }
            ui.separator();
            asked.export = ui
                .button("Export Report…")
                .on_hover_text("Write a page with the picture and the list")
                .clicked();
            asked.other = ui
                .button("Other Versions…")
                .on_hover_text("Choose two versions again")
                .clicked();
        });
    }

    /// Boards: all usual layers or a single one.
    fn layer_choice(&mut self, ui: &mut egui::Ui) {
        let (Content::Board(_, old), Content::Board(b, new)) =
            (&self.comparison.old.content, &self.comparison.new.content)
        else {
            return;
        };
        let name = |l: Layer| b.stackup().layer_name(l);
        let shown = self.look.layer.map_or("All Layers".to_string(), name);
        let mut layers = new.present_layers();
        for l in old.present_layers() {
            if !layers.contains(&l) {
                layers.push(l);
            }
        }
        egui::ComboBox::from_id_salt("compare_layer")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.look.layer, None, "All Layers");
                for l in layers {
                    let mut text = name(l);
                    if self.picture.diff_layers.contains(&l) {
                        text.push_str("  ≠");
                    }
                    ui.selectable_value(&mut self.look.layer, Some(l), text);
                }
            })
            .response
            .on_hover_text("Layers shown; ≠ marks a layer with a difference");
    }

    /// Returns the difference that the document's own tab should show.
    fn list(&mut self, ui: &mut egui::Ui, height: f32) -> Option<usize> {
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter the differences")
                .desired_width(f32::INFINITY),
        );
        let shown = self.shown();
        if self.comparison.rows.is_empty() {
            ui.add_space(8.0);
            ui.label(if self.comparison.incomplete().is_empty() {
                "No differences. The two versions are the same."
            } else {
                "No differences in what could be read. The versions may still differ, see above."
            });
            return None;
        }
        if shown.is_empty() {
            ui.weak("No difference contains this text.");
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let pressed = |k| !typing && ui.input(|i| i.key_pressed(k));
        let (up, down) = (pressed(egui::Key::ArrowUp), pressed(egui::Key::ArrowDown));
        if up || down {
            self.step(down);
        }
        let mut lines: Vec<Line> = Vec::new();
        for k in Change::ALL {
            let of: Vec<usize> = shown
                .iter()
                .copied()
                .filter(|i| self.comparison.rows[*i].diff.change == k)
                .collect();
            if !of.is_empty() {
                lines.push(Line::Head(k, of.len()));
                lines.extend(of.into_iter().map(Line::Row));
            }
        }
        let row_h = ui.spacing().interact_size.y;
        let step = row_h + ui.spacing().item_spacing.y;
        let room = (height - DETAILS_HEIGHT - 2.0 * step).max(80.0);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("compare_list")
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll) {
            let at = lines
                .iter()
                .position(|l| matches!(l, Line::Row(i) if Some(*i) == self.selected));
            if let Some(k) = at {
                area = area.vertical_scroll_offset((k as f32 * step - room / 2.0).max(0.0));
            }
        }
        let (mut go, mut in_editor) = (None, None);
        let editor = self.chooser.new_open;
        area.show_rows(ui, row_h, lines.len(), |ui, range| {
            for l in &lines[range] {
                match l {
                    Line::Head(k, n) => head(ui, *k, *n),
                    Line::Row(i) => {
                        let row = &self.comparison.rows[*i];
                        let on = self.selected == Some(*i);
                        let r = row_line(ui, row, on);
                        if r.clicked() {
                            go = Some(*i);
                        }
                        r.context_menu(|ui| {
                            if ui.button("Show Its Place").clicked() {
                                go = Some(*i);
                                ui.close();
                            }
                            let can = editor && place(row).is_some();
                            let item = egui::Button::new("Show in the Editor");
                            let why = "The new version is a file, or the difference has no place";
                            let b = ui.add_enabled(can, item).on_disabled_hover_text(why);
                            if b.clicked() {
                                in_editor = Some(*i);
                                ui.close();
                            }
                            if ui.button("Copy Text").clicked() {
                                ui.ctx().copy_text(row.diff.summary());
                                ui.close();
                            }
                        });
                    }
                }
            }
        });
        if let Some(i) = go {
            self.go(i);
        }
        ui.separator();
        self.details(ui);
        in_editor
    }

    /// Everything that is known about the selected difference.
    fn details(&self, ui: &mut egui::Ui) {
        let Some(row) = self.selected.and_then(|i| self.comparison.rows.get(i)) else {
            ui.weak("Click a difference to see its place and what changed.");
            return;
        };
        ui.strong(format!("{}: {}", row.diff.change.label(), row.diff.title()));
        egui::ScrollArea::vertical()
            .id_salt("compare_details")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for d in &row.diff.details {
                    ui.label(d.text());
                }
                if place(row).is_none() {
                    ui.weak("A setting of the document: it has no place in the picture.");
                }
            });
    }

    fn canvas(&mut self, ui: &mut egui::Ui, height: f32) {
        let size = egui::vec2(ui.available_width().max(360.0), height);
        let (resp, painter) = ui.allocate_painter(size, egui::Sense::click_and_drag());
        let rect = resp.rect;
        let whole = picture::whole(&self.comparison);
        let mut view = self.view.unwrap_or_else(|| {
            let mut v = View::new(rect);
            v.fit(whole, 0.05);
            v
        });
        view.screen = rect;
        if let Some(b) = self.go_to.take() {
            view.fit(b, 0.05);
        }
        if resp.hovered() {
            let (scroll, ctrl, shift, pinch) = ui.input(|i| {
                let m = i.modifiers;
                (i.smooth_scroll_delta, m.command, m.shift, i.zoom_delta())
            });
            let at = resp.hover_pos().unwrap_or(rect.center());
            // the same as on the documents: the wheel scrolls, with Ctrl it zooms, with Shift it goes sideways
            if pinch != 1.0 {
                view.zoom_at(at, f64::from(pinch));
            } else if ctrl {
                view.zoom_at(at, 1.0015f64.powf(f64::from(scroll.y)));
            } else if shift {
                view.pan(egui::vec2(scroll.x + scroll.y, 0.0));
            } else {
                view.pan(scroll);
            }
        }
        if resp.dragged() {
            view.pan(resp.drag_delta());
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            self.selected = self.under(&view, p);
            self.scroll = self.selected.is_some();
        }
        self.view = Some(view);
        self.picture.paint(
            &painter.with_clip_rect(rect.intersect(ui.clip_rect())),
            &view,
            &self.comparison,
            &self.look,
            self.selected,
            false,
        );
        let said = format!("Comparison picture, {}", self.comparison.counted());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &said));
    }

    /// The difference whose frame is under `p`: the smallest one.
    fn under(&self, view: &View, p: egui::Pos2) -> Option<usize> {
        let size = |r: &Row| {
            [r.old_box, r.new_box]
                .into_iter()
                .flatten()
                .map(|b| picture::frame_rect(view, b))
                .filter(|f| f.contains(p))
                .map(|f| f.area())
                .reduce(f32::min)
        };
        let rows = self.comparison.rows.iter().enumerate();
        rows.filter_map(|(i, r)| Some((i, size(r)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// Where a difference is: the boxes of its object in both versions, else the point it names.
fn place(row: &Row) -> Option<Rect> {
    match (row.old_box, row.new_box) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b).or_else(|| row.diff.at.map(|p| Rect::new(p, p))),
    }
}

fn head(ui: &mut egui::Ui, k: Change, n: usize) {
    ui.horizontal(|ui| {
        // on a light window the colours for paper
        let col = picture::colour(k, !ui.visuals().dark_mode);
        ui.colored_label(col, egui::RichText::new(k.sign()).strong());
        ui.strong(format!("{} ({n})", k.label()));
    });
}

fn row_line(ui: &mut egui::Ui, row: &Row, on: bool) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let text = format!("{} {}", row.diff.change.sign(), row.diff.summary());
        let tip = if place(row).is_some() {
            "Click: show its place"
        } else {
            "A setting of the document, without a place in the picture"
        };
        ui.add(egui::Button::selectable(on, &text).truncate())
            .on_hover_text(format!("{text}\n{tip}"))
    })
    .inner
}

impl crate::TracetiumApp {
    pub(super) fn compare_result_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.compare_versions.window.take() else {
            return;
        };
        let mut open = true;
        let title = format!("Compare Versions – {}", w.comparison.new.name);
        let dlg = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("compare_versions"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([1120.0, 700.0])
            .show(ui.ctx(), |ui| w.ui(ui));
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        let asked = dlg.and_then(|r| r.inner).unwrap_or_default();
        if asked.export {
            self.compare_export(ui.ctx(), &w);
        }
        let row = asked.in_editor.and_then(|i| w.comparison.rows.get(i));
        if let (Some(bbox), Some(doc)) = (row.and_then(place), w.doc().cloned()) {
            let bbox = bbox.inflate(tr_model::mm(2.0));
            self.show_target(match w.comparison.new.content {
                Content::Board(..) => crate::messages::Target::Board {
                    doc,
                    at: bbox.center(),
                    bbox,
                    layer: None,
                    objects: Vec::new(),
                },
                Content::Sheet(_) => crate::messages::Target::Sheet {
                    doc,
                    objects: Vec::new(),
                    bbox,
                },
            });
        }
        if asked.other {
            self.compare_versions.choose = Some(w.chooser);
        } else if open {
            self.compare_versions.window = Some(w);
        }
    }
}
