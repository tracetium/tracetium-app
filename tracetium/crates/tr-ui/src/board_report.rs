//! Q-503: Reports › Board Information… and Reports › Net Lengths…, two windows of tables that only read the board.
//!
//! A click on a row shows its objects on the board, a click on a head sorts, Export CSV and Export Excel write every table of the
//! window into `Project Outputs for <project>/`. The tables follow the board: an edit, an undo and a change of the
//! length unit (Q) read them again. Which tables, columns and states there are is our own choice; how the reference
//! tool reports the same things is UNVERIFIED.
use std::collections::BTreeSet;
use std::path::PathBuf;

use egui::{Align2, RichText, Sense, TextStyle, Ui};
use tr_model::units::{mm, Point, Rect};
use tr_model::{Board, NetId, ObjectId, PolygonId};

use crate::spreadsheet_csv::marked;
use crate::theme::palette;

mod board_info;
mod net_lengths;
mod table;

pub use board_info::Unrouted;
pub use table::{Cell, Place, Row, Table, Unit};

/// Which of the two windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    BoardInformation,
    NetLengths,
}

/// What the tables of a window are written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Excel,
}

impl Report {
    pub fn title(self) -> &'static str {
        match self {
            Report::BoardInformation => "Board Information",
            Report::NetLengths => "Net Lengths",
        }
    }

    /// The tables of `board`; `modified` = the pours changed since they were poured.
    pub fn tables(
        self,
        board: &Board,
        unrouted: &Unrouted,
        modified: &BTreeSet<PolygonId>,
        unit: Unit,
    ) -> Vec<Table> {
        let source = board_info::Source {
            board,
            unrouted,
            modified,
            unit,
        };
        match self {
            Report::BoardInformation => board_info::tables(&source),
            Report::NetLengths => net_lengths::tables(&source),
        }
    }
}

/// What the tables were read from: they are read again when it differs.
#[derive(Clone, Debug, PartialEq)]
struct ReadFrom {
    revision: u64,
    /// Differs when the file was loaded again (the revision starts anew then).
    next_id: u64,
    unrouted: usize,
    /// A drag under way and its frames so far: the connections follow the dragged copper.
    drag: (bool, u64),
    modified: BTreeSet<PolygonId>,
    unit: Unit,
}

/// State of one report window.
#[derive(Clone, Debug)]
pub struct ReportWindow {
    /// The board it shows.
    pub doc: String,
    pub report: Report,
    pub tables: Vec<Table>,
    /// The table shown.
    pub tab: usize,
    /// Column and direction (true = the largest first) of the shown table.
    pub sort: Option<(usize, bool)>,
    /// The clicked row of the shown table.
    pub row: Option<usize>,
    /// Text the shown rows contain.
    pub filter: String,
    read: Option<ReadFrom>,
}

impl ReportWindow {
    fn new(doc: &str, report: Report) -> ReportWindow {
        ReportWindow {
            doc: doc.into(),
            report,
            tables: Vec::new(),
            tab: 0,
            sort: None,
            row: None,
            filter: String::new(),
            read: None,
        }
    }
}

/// What the user asked for in one frame.
#[derive(Default)]
struct Asked {
    place: Option<Place>,
    export: Option<Format>,
}

/// Why the two commands are not available without a board.
pub const NO_BOARD: &str = "Open a board first";

impl crate::TracetiumApp {
    /// The two entries of the Reports menu.
    pub(crate) fn board_report_menu(&mut self, ui: &mut Ui) {
        for report in [Report::BoardInformation, Report::NetLengths] {
            let button = egui::Button::new(format!("{}…", report.title()));
            let r = ui.add_enabled(self.active_board.is_some(), button);
            if r.on_disabled_hover_text(NO_BOARD).clicked() {
                if let Some(doc) = self.active_board.clone() {
                    self.open_board_report(&doc, report);
                }
                ui.close();
            }
        }
    }

    /// Open the window `report` for board `doc`.
    pub fn open_board_report(&mut self, doc: &str, report: Report) {
        let mut w = ReportWindow::new(doc, report);
        if self.read_board_report(&mut w) {
            *self.board_report_slot(report) = Some(w);
        }
    }

    fn board_report_slot(&mut self, report: Report) -> &mut Option<ReportWindow> {
        match report {
            Report::BoardInformation => &mut self.board_info,
            Report::NetLengths => &mut self.net_lengths,
        }
    }

    /// Bring the tables in line with the board; false when the board is not loaded.
    fn read_board_report(&mut self, w: &mut ReportWindow) -> bool {
        if self.connections_now(&w.doc).is_none() {
            return false;
        }
        let mil = self.egui_ctx.as_ref().is_some_and(crate::board_units_mil);
        let Some(p) = self.project.as_ref() else {
            return false;
        };
        let (Some(Ok(lb)), Some(lines)) = (p.boards.get(&w.doc), p.connections.get(&w.doc)) else {
            return false;
        };
        let now = ReadFrom {
            revision: lb.ed.revision,
            next_id: lb.board().next_id(),
            unrouted: lines.total(),
            drag: match w.report {
                Report::BoardInformation => (lines.live(), lines.live_frames),
                // the length of a net comes from the board itself, which a drag has not changed yet
                Report::NetLengths => (false, 0),
            },
            modified: lb.modified_pours.clone(),
            unit: Unit { mil },
        };
        if w.read.as_ref() == Some(&now) {
            return true;
        }
        let read = w.read.as_ref().map(|r| (r.revision, r.next_id));
        if read != Some((now.revision, now.next_id)) {
            // the rows may stand for other objects now
            w.row = None;
        }
        w.tables = w
            .report
            .tables(lb.board(), lines.lines(), &now.modified, now.unit);
        w.read = Some(now);
        true
    }

    pub(crate) fn board_report_windows(&mut self, ui: &mut Ui) {
        for report in [Report::BoardInformation, Report::NetLengths] {
            let Some(mut w) = self.board_report_slot(report).take() else {
                continue;
            };
            if !self.read_board_report(&mut w) {
                continue;
            }
            let mut open = true;
            let mut asked = Asked::default();
            let title = format!("{} – {}", report.title(), crate::tab_name(&w.doc));
            let shown = crate::dialog_window(ui.ctx(), title)
                .id(egui::Id::new(("board_report", report.title())))
                .open(&mut open)
                .collapsible(false)
                .default_width(720.0)
                .default_height(420.0)
                .show(ui.ctx(), |ui| contents(ui, &mut w, &mut asked));
            crate::esc_closes(ui.ctx(), &shown, &mut open);
            if let Some(place) = &asked.place {
                self.show_report_place(&w.doc, place);
            }
            if let Some(format) = asked.export {
                self.export_board_report(&w, format);
            }
            if open {
                *self.board_report_slot(report) = Some(w);
            }
        }
    }

    /// Select the objects of a row on its board and bring them into view.
    fn show_report_place(&mut self, doc: &str, place: &Place) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return;
        };
        let b = lb.board();
        let (ids, bbox) = match place {
            Place::Layer(layer) => {
                let present = lb.scene.present_layers();
                let defaults = p.conn_defaults;
                let state = p.layers.entry(doc.to_string()).or_insert_with(|| {
                    crate::project::LayerState::for_layers(&present).with_conn(defaults)
                });
                if present.contains(layer) {
                    state.hidden.remove(layer);
                    state.current = Some(*layer);
                }
                self.open_document(doc);
                return;
            }
            Place::Objects(ids, bbox) => (ids.clone(), *bbox),
            Place::Nets(nets) => (objects_of(b, nets), Rect::EMPTY),
        };
        let boxes = ids
            .iter()
            .map(|id| tr_render::board_pick::object_box(b, *id));
        let bbox = boxes.fold(bbox, Rect::union);
        p.board_selection.insert(doc.to_string(), ids);
        p.board_dim_selection.remove(doc);
        // the place is shown in the 2D view
        if let Some(v) = p.view3d.get_mut(doc) {
            v.on = false;
        }
        if let (Some(ctx), false) = (&self.egui_ctx, bbox.is_empty()) {
            let m = mm(2.0);
            let (lo, hi) = (bbox.min - Point::new(m, m), bbox.max + Point::new(m, m));
            ctx.memory_mut(|mem| {
                let id = egui::Id::new(("zoom_request", doc));
                mem.data.insert_temp(id, [lo.x, lo.y, hi.x, hi.y]);
            });
        }
        self.open_document(doc);
    }

    /// Write the tables of the window: as CSV one file each, `<report> - <board> - <table>.csv`, or as one Excel
    /// workbook with a sheet for each, `<report> - <board>.xlsx`. The written files.
    pub fn export_board_report(&mut self, w: &ReportWindow, format: Format) -> Vec<PathBuf> {
        let Some(p) = self.project.as_ref() else {
            return Vec::new();
        };
        let stem = |path: &std::path::Path| {
            let stem = path.file_stem().unwrap_or_default();
            stem.to_string_lossy().to_string()
        };
        let dir = p.dir.join(format!("Project Outputs for {}", stem(&p.file)));
        let board = stem(std::path::Path::new(crate::tab_name(&w.doc)));
        let title = w.report.title();
        let name = format!("{title} - {board}");
        let files: Vec<(String, Result<Vec<u8>, String>)> = match format {
            Format::Csv => {
                let csv = |t: &Table| Ok(marked(t.csv().as_bytes()));
                let file = |t: &Table| (format!("{name} - {}.csv", t.name), csv(t));
                w.tables.iter().map(file).collect()
            }
            Format::Excel => {
                let sheets: Vec<_> = w.tables.iter().map(Table::sheet).collect();
                vec![(format!("{name}.xlsx"), tr_out::workbook::workbook(&sheets))]
            }
        };
        let mut written = Vec::new();
        for (name, bytes) in files {
            let path = dir.join(name);
            let done = bytes.and_then(|bytes| {
                std::fs::create_dir_all(&dir)
                    .and_then(|_| std::fs::write(&path, bytes))
                    .map_err(|e| e.to_string())
            });
            match done {
                Ok(()) => {
                    self.messages.push(format!("{title} → {}", path.display()));
                    written.push(path);
                }
                Err(e) => {
                    let line = format!("[Error] {}: {e}", path.display());
                    self.messages.push(line);
                }
            }
        }
        self.toast = Some(crate::toast::files_written(title, &written));
        written
    }
}

/// The routed objects of `nets`: pads, tracks, arcs and vias.
fn objects_of(b: &Board, nets: &[NetId]) -> Vec<ObjectId> {
    let nets: BTreeSet<NetId> = nets.iter().copied().collect();
    let of = |n: Option<NetId>| n.is_some_and(|n| nets.contains(&n));
    let pads = b.pads().iter().filter(|x| of(x.net)).map(|x| x.id.into());
    let tracks = b.tracks().iter().filter(|x| of(x.net) && x.pour.is_none());
    let arcs = b.arcs().iter().filter(|x| of(x.net)).map(|x| x.id.into());
    let vias = b.vias().iter().filter(|x| of(x.net)).map(|x| x.id.into());
    pads.chain(tracks.map(|x| x.id.into()))
        .chain(arcs)
        .chain(vias)
        .collect()
}

fn contents(ui: &mut Ui, w: &mut ReportWindow, asked: &mut Asked) {
    ui.horizontal_wrapped(|ui| {
        for (i, t) in w.tables.iter().enumerate() {
            let on = w.tab == i;
            let r = ui.selectable_label(on, format!("{} ({})", t.name, t.rows.len()));
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, t.name)
            });
            if r.clicked() && !on {
                (w.tab, w.sort, w.row) = (i, None, None);
            }
        }
    });
    ui.horizontal(|ui| {
        let field = egui::TextEdit::singleline(&mut w.filter)
            .hint_text("Filter")
            .desired_width(200.0);
        let r = ui.add(field);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Filter"));
        if ui
            .button("Export CSV")
            .on_hover_text(
                "Write all tables of this window: Project Outputs for <project>, one file each",
            )
            .clicked()
        {
            asked.export = Some(Format::Csv);
        }
        if ui
            .button("Export Excel")
            .on_hover_text(
                "Write all tables of this window: Project Outputs for <project>, one .xlsx file with a sheet each",
            )
            .clicked()
        {
            asked.export = Some(Format::Excel);
        }
        let table = w.tables.get(w.tab);
        if table.is_some_and(|t| t.rows.iter().any(|r| r.place.is_some())) {
            ui.weak("Click a row to show it on the board");
        }
    });
    ui.separator();
    let Some(table) = w.tables.get(w.tab) else {
        return;
    };
    let order = table.order(w.sort, &w.filter);
    if order.is_empty() {
        let none = "No row contains the filter text";
        ui.label(if table.rows.is_empty() {
            table.empty
        } else {
            none
        });
        return;
    }
    let widths = widths(ui, table, &order);
    egui::ScrollArea::horizontal()
        .id_salt("board_report_across")
        .auto_shrink(false)
        .show(ui, |ui| {
            let whole: f32 = widths.iter().sum();
            ui.set_min_width(whole);
            heads(ui, table, &mut w.sort, &widths);
            egui::ScrollArea::vertical()
                .id_salt(("board_report_rows", w.tab))
                .auto_shrink(false)
                .show_rows(ui, ROW, order.len(), |ui, range| {
                    for &i in &order[range] {
                        if row(ui, &table.rows[i], w.row == Some(i), &widths) {
                            w.row = Some(i);
                            asked.place = table.rows[i].place.clone();
                        }
                    }
                });
        });
}

const ROW: f32 = 21.0;
const PAD: f32 = 7.0;

/// Column widths for the longest texts by their number of characters.
fn widths(ui: &Ui, table: &Table, order: &[usize]) -> Vec<f32> {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let measure = |t: &str| {
        let galley = ui
            .painter()
            .layout_no_wrap(t.to_string(), font.clone(), color);
        galley.size().x
    };
    let column = |(c, head): (usize, &String)| {
        let texts = order.iter().filter_map(|&i| table.rows[i].cells.get(c));
        let longest = texts.max_by_key(|c| c.text.len());
        // room for the mark of the sorted column
        let head = measure(head) + 16.0;
        head.max(longest.map_or(0.0, |c| measure(&c.text) * 1.08)) + 2.0 * PAD
    };
    table.heads.iter().enumerate().map(column).collect()
}

fn heads(ui: &mut Ui, table: &Table, sort: &mut Option<(usize, bool)>, widths: &[f32]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (c, (head, w)) in table.heads.iter().zip(widths).enumerate() {
            let mark = match *sort {
                Some((s, true)) if s == c => " ⏷",
                Some((s, false)) if s == c => " ⏶",
                _ => "",
            };
            let text = RichText::new(format!("{head}{mark}")).strong();
            let button = egui::Button::new(text).frame(false).truncate();
            let r = ui.add_sized([*w, ROW], button);
            let name = format!("Sort by {head}");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            if r.on_hover_text("Click: sort by this column (again: reverse)")
                .clicked()
            {
                *sort = match *sort {
                    Some((s, down)) if s == c => Some((c, !down)),
                    _ => Some((c, false)),
                };
            }
        }
    });
}

/// Paint one row; true when it was clicked.
fn row(ui: &mut Ui, row: &Row, on: bool, widths: &[f32]) -> bool {
    let pal = palette(ui.ctx());
    let whole: f32 = widths.iter().sum();
    let size = egui::vec2(whole.max(ui.available_width()), ROW);
    let sense = if row.place.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    if on {
        ui.painter().rect_filled(rect, 0.0, pal.bg3);
    } else if r.hovered() && row.place.is_some() {
        ui.painter().rect_filled(rect, 0.0, pal.bg2);
    }
    let font = TextStyle::Body.resolve(ui.style());
    let mut x = rect.left();
    for (c, w) in row.cells.iter().zip(widths) {
        let (at, align) = match c.number {
            Some(_) => (x + w - PAD, Align2::RIGHT_CENTER),
            None => (x + PAD, Align2::LEFT_CENTER),
        };
        let at = egui::pos2(at, rect.center().y);
        ui.painter().text(at, align, &c.text, font.clone(), pal.tx);
        x += w;
    }
    let texts: Vec<&str> = row.cells.iter().map(|c| c.text.as_str()).collect();
    let name = texts.join(" | ");
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &name)
    });
    let clicked = r.clicked();
    r.context_menu(|ui| {
        if ui.button("Copy Row").clicked() {
            ui.ctx().copy_text(texts.join("\t"));
            ui.close();
        }
    });
    clicked
}
