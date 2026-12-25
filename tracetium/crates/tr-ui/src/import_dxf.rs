//! File › Import › DXF…: a drawing of a mechanical CAD program placed on the board in front. The window asks for the
//! unit, the scale, the place and a board layer for every layer of the drawing; a layer can give the board shape and
//! its cutouts. One undo step. The file is read by `tr_io_dxf`; what it does not read or place is counted in the window
//! and in Messages.
//!
//! Own choices, UNVERIFIED against the reference tool: the layers offered first ([`first_target`]), the width of lines
//! without one, a paragraph text as one text per line, and that the board cutouts are replaced with the shape.
use crate::project::LoadedBoard;
use crate::{pour_edit, FilePicker, TracetiumApp};
use std::path::{Path, PathBuf};
use tr_io_dxf::{Drawing, Options, Place, Plan, Target, Unit};
use tr_model::units::{file_len, mil, to_mm, Coord, UNITS_PER_MIL, UNITS_PER_MM};
use tr_model::{Board, Layer, ObjectId, Point};

/// Title of the window and name of the undo step.
pub const LABEL: &str = "Import DXF";
/// The filters of the system file dialog.
pub const FILTERS: [(&str, &[&str]); 2] =
    [("DXF drawing (*.dxf)", &["dxf"]), ("All files", &["*"])];
/// Width of lines the drawing gives none: the width of a new line of the program.
const LINE_WIDTH: &str = "10mil";
/// More new objects than this are not selected after the import.
const SELECT_MAX: usize = 5_000;

/// The command's part of the application.
#[derive(Default)]
pub struct ImportDxf {
    /// The open window.
    pub window: Option<Window>,
    /// The system file dialog of the host.
    pub picker: Option<FilePicker>,
    /// Why Browse… does not work here.
    unavailable: Option<String>,
}

/// The window.
pub struct Window {
    /// The board document.
    pub doc: String,
    pub path: String,
    pub error: Option<String>,
    pub drawing: Option<Drawing>,
    pub unit: Unit,
    pub scale: String,
    pub place: Place,
    pub x: String,
    pub y: String,
    pub line_width: String,
    /// One per layer of the drawing.
    pub targets: Vec<Target>,
    /// The board shape also takes away the board cutouts there are now.
    pub replace_cutouts: bool,
    /// The plan of the last options and the board revision it was made for.
    plan: Option<(Options, u64, Plan)>,
}

impl Window {
    fn new(doc: &str) -> Window {
        Window {
            doc: doc.to_string(),
            path: String::new(),
            error: None,
            drawing: None,
            unit: Unit::Millimetre,
            scale: "1".into(),
            place: Place::DrawingZero,
            x: "0".into(),
            y: "0".into(),
            line_width: LINE_WIDTH.into(),
            targets: Vec::new(),
            replace_cutouts: true,
            plan: None,
        }
    }

    /// The options as typed, or what is wrong with them.
    fn options(&self, board: &Board, metric: bool) -> Result<Options, String> {
        let unit = if metric { UNITS_PER_MM } else { UNITS_PER_MIL };
        let length = |name: &str, text: &str| {
            crate::propfield::length_reason(text, unit).map_err(|e| format!("{name}: {e}"))
        };
        let scale = self.scale.trim().replace(',', ".").parse::<f64>().ok();
        let scale = scale
            .filter(|s| (1e-6..=1e6).contains(s))
            .ok_or("Scale: type a number above 0, e.g. 1 or 0.5")?;
        let line_width = file_len(length("Line width", &self.line_width)?);
        if line_width <= 0 || line_width > mil(1000.0) {
            return Err("Line width: type a width up to 1000 mil".into());
        }
        let by = Point::new(length("X", &self.x)?, length("Y", &self.y)?);
        Ok(Options {
            unit: self.unit,
            scale,
            place: self.place,
            at: board.origin() + by,
            line_width,
            targets: self.targets.clone(),
        })
    }

    fn wants_shape(&self) -> bool {
        self.targets.contains(&Target::BoardShape)
    }
}

/// Width of a line of text of the board's stroke font.
fn text_width(text: &str, height: Coord) -> Coord {
    let nm = tr_model::units::UNITS_PER_NM;
    tr_out::font::box_size(text, height / nm, height / 10 / nm).0 * nm
}

/// A name without what the DXF export replaces in it, in small letters.
fn plain_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " _-.".contains(c) {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The board layer a layer of the drawing gets first: the one of the same name, the board shape for the names CAD
/// programs give an outline, else the first mechanical layer of the board. A layer that is off is not imported.
fn first_target(name: &str, hidden: bool, layers: &[(Layer, String)], shape: bool) -> Target {
    if hidden {
        return Target::None;
    }
    let name = plain_name(name.trim());
    let outline = [
        "board outline",
        "board_outline",
        "board shape",
        "boardoutline",
        "outline",
        "edge.cuts",
        "edge_cuts",
    ];
    if shape && outline.contains(&name.as_str()) {
        return Target::BoardShape;
    }
    let same = layers.iter().find(|(_, n)| plain_name(n) == name);
    let mechanical = || {
        layers
            .iter()
            .find(|(l, _)| matches!(l, Layer::Mechanical(_)))
    };
    same.or_else(mechanical)
        .map_or(Target::None, |(l, _)| Target::Layer(*l))
}

/// The layers a drawing can go to, with their names: those a free line can be saved on. Not the keep-out layer: every
/// line on it in files of the reference tool is marked as a keep-out, and the board writer does not write that mark for
/// a new line.
fn board_layers(b: &Board) -> Vec<(Layer, String)> {
    let used: Vec<u16> = b.stackup().mechanical.iter().map(|m| m.0).collect();
    crate::placing_ui::placement_layers(b, false)
        .into_iter()
        .filter(|l| *l != Layer::KeepOut)
        .filter(|l| !matches!(l, Layer::Mechanical(n) if !used.is_empty() && !used.contains(n)))
        .map(|l| (l, b.stackup().layer_name(l)))
        .collect()
}

/// Place a plan on the board, one undo step [`LABEL`]; returns the new objects. The caller has checked that the plan
/// can be placed ([`refused`]).
pub fn place(
    lb: &mut LoadedBoard,
    plan: &Plan,
    replace_cutouts: bool,
    auto_repour: bool,
) -> Vec<ObjectId> {
    let mut new = Vec::with_capacity(plan.objects());
    let mut add = |b: &mut tr_model::BoardBuilder| {
        if let Ok(Some(s)) = &plan.shape {
            for c in &s.cutouts {
                b.add_region(
                    Layer::MultiLayer,
                    tr_model::Shape::new(pour_edit::region_ring(c)),
                    tr_model::RegionKind::BoardCutout,
                    None,
                );
            }
        }
        for t in &plan.tracks {
            let id = b.add_track(t.layer, t.start, t.end, t.width, None);
            new.push(id.into());
        }
        for a in &plan.arcs {
            let id = b.add_arc(a.layer, a.center, a.radius, a.start, a.end, a.width, None);
            new.push(id.into());
        }
        for t in &plan.texts {
            let id = b.add_text(t.layer, t.at, t.height, &t.text);
            if let Some(x) = b.text_mut(id) {
                x.stroke_width = file_len(t.height / 10);
                x.rotation = t.rotation;
                x.mirrored = t.mirrored;
            }
            new.push(id.into());
        }
    };
    let Ok(Some(s)) = &plan.shape else {
        lb.ed.edit_with(LABEL, &mut add);
        return new;
    };
    let old: Vec<ObjectId> = if replace_cutouts {
        free_cutouts(lb.board())
    } else {
        Vec::new()
    };
    let touched = pour_edit::commit_board_shape_removing(
        &mut lb.ed,
        s.outline.clone(),
        auto_repour,
        LABEL,
        &old,
    );
    if !auto_repour {
        lb.modified_pours.extend(touched);
    }
    lb.ed.amend_last(add);
    new
}

/// The board cutouts that belong to no component.
fn free_cutouts(b: &Board) -> Vec<ObjectId> {
    b.board_cutouts()
        .map(|(id, _)| id)
        .filter(|id| {
            b.region(tr_model::RegionId(id.0))
                .is_none_or(|r| r.component.is_none())
        })
        .collect()
}

/// Why a plan cannot be placed.
pub fn refused(plan: &Plan) -> Option<String> {
    if plan.too_many {
        return Some("The drawing has too many objects for a board. Import fewer layers.".into());
    }
    match &plan.shape {
        Err(p) => Some(p.text.clone()),
        Ok(_) if plan.is_empty() => {
            Some("There is nothing to import: choose a board layer for a drawing layer.".into())
        }
        Ok(_) => None,
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a plan holds, in words.
fn contents(p: &Plan) -> String {
    let mut v = Vec::new();
    if let Ok(Some(s)) = &p.shape {
        v.push(match s.cutouts.len() {
            0 => "the board shape".to_string(),
            n => format!(
                "the board shape with {}",
                count(n, "board cutout", "board cutouts")
            ),
        });
    }
    for (n, one, many) in [
        (p.tracks.len(), "line", "lines"),
        (p.arcs.len(), "arc", "arcs"),
        (p.texts.len(), "text", "texts"),
    ] {
        if n > 0 {
            v.push(count(n, one, many));
        }
    }
    v.join(", ")
}

/// What does not come to the board, one entry per reason.
fn losses(d: &Drawing, p: &Plan) -> Vec<String> {
    let read = d.left_out.iter().map(|(k, n)| (k.as_str(), *n));
    let placed = p.left_out.iter().map(|(k, n)| (*k, *n));
    read.chain(placed)
        .map(|(k, n)| format!("{k}: {n}"))
        .collect()
}

impl TracetiumApp {
    /// Why File › Import › DXF… is not available for the document in front.
    pub fn import_dxf_refused(&self) -> Option<&'static str> {
        let doc = match (&self.active_doc, &self.active_board) {
            (Some(d), Some(b)) if d == b => d,
            _ => return Some("Open a board document first – the drawing is placed on a board."),
        };
        if crate::project::footprint_key(doc).is_some() {
            return Some("A drawing is placed on a board, not in a footprint.");
        }
        let read = self.project.as_ref().and_then(|p| p.boards.get(doc));
        (!matches!(read, Some(Ok(_)))).then_some("The board in front could not be read.")
    }

    /// Why a drawing cannot give the board shape of `doc`.
    fn import_shape_refused(&self, doc: &str) -> Option<String> {
        if crate::kicad::is_kicad_document(doc) {
            return Some("The board shape of a KiCad board is not saved by this version.".into());
        }
        self.board_shape_refused(doc)
    }

    /// File › Import.
    pub(crate) fn import_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Import", |ui| {
            let why = self.import_dxf_refused();
            if ui
                .add_enabled(why.is_none(), egui::Button::new("DXF…"))
                .on_hover_text(
                    "Place a DXF drawing on the board: lines, arcs, circles, polylines and texts on the layers you choose, a closed outline as the board shape",
                )
                .on_disabled_hover_text(why.unwrap_or_default())
                .clicked()
            {
                self.import_dxf_open();
                ui.close();
            }
        });
    }

    /// Open the window, with the system file dialog first where there is one.
    pub fn import_dxf_open(&mut self) {
        if let Some(why) = self.import_dxf_refused() {
            self.messages.push(format!("{LABEL}: {why}"));
            return;
        }
        let Some(doc) = self.active_board.clone() else {
            return;
        };
        let has_dialog = self.import_dxf.picker.is_some() && self.import_dxf.unavailable.is_none();
        let file = self.import_dxf_browse();
        if file.is_none() && has_dialog && self.import_dxf.unavailable.is_none() {
            return; // cancelled there
        }
        self.import_dxf.window = Some(Window::new(&doc));
        if let Some(f) = file {
            self.import_dxf_read(&f);
        }
    }

    /// The system file dialog; `None` = cancelled or not there.
    fn import_dxf_browse(&mut self) -> Option<PathBuf> {
        if self.import_dxf.unavailable.is_some() {
            return None;
        }
        let pick = self.import_dxf.picker?;
        match pick(self.project_folder().as_deref()) {
            Ok(file) => file,
            Err(why) => {
                self.import_dxf.unavailable = Some(why);
                None
            }
        }
    }

    /// Read file `path` into the open window.
    pub fn import_dxf_read(&mut self, path: &Path) {
        let Some(mut w) = self.import_dxf.window.take() else {
            return;
        };
        w.path = path.to_string_lossy().into_owned();
        w.drawing = None;
        w.plan = None;
        w.targets.clear();
        let no_shape = self.import_shape_refused(&w.doc).is_some();
        let board = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&w.doc)?.as_ref().ok());
        match (tr_io_dxf::read_file(path), board) {
            (Ok(d), Some(lb)) => {
                let layers = board_layers(lb.board());
                w.targets = d
                    .layers
                    .iter()
                    .map(|l| first_target(&l.name, l.hidden, &layers, !no_shape))
                    .collect();
                w.unit = d.unit.unwrap_or(Unit::Millimetre);
                w.error = d.entities.is_empty().then(|| {
                    let what: Vec<String> = d
                        .left_out
                        .iter()
                        .map(|(k, n)| format!("{k}: {n}"))
                        .collect();
                    format!(
                        "The drawing has no lines, arcs or texts that can be imported{}.",
                        if what.is_empty() {
                            String::new()
                        } else {
                            format!(" (not read: {})", what.join(", "))
                        }
                    )
                });
                w.drawing = Some(d).filter(|d| !d.entities.is_empty());
            }
            (Err(e), _) => w.error = Some(e.to_string()),
            (Ok(_), None) => w.error = Some("The board is not open any more.".into()),
        }
        self.import_dxf.window = Some(w);
    }

    /// The window.
    pub(crate) fn import_dxf_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.import_dxf.window.take() else {
            return;
        };
        let no_shape = self.import_shape_refused(&w.doc);
        let can_browse = self.import_dxf.picker.is_some() && self.import_dxf.unavailable.is_none();
        let Some(Ok(lb)) = self.project.as_ref().and_then(|p| p.boards.get(&w.doc)) else {
            return;
        };
        let metric = !crate::board_units_mil(ui.ctx());
        let layers = board_layers(lb.board());
        let options = w.options(lb.board(), metric);
        if let (Some(d), Ok(o)) = (&w.drawing, &options) {
            let now = lb.ed.revision;
            if w.plan
                .as_ref()
                .is_none_or(|(p, rev, _)| p != o || *rev != now)
            {
                w.plan = Some((o.clone(), now, tr_io_dxf::plan(d, o, &text_width)));
            }
        }
        let why = match (&w.drawing, &options, &w.plan) {
            (None, _, _) => Some("Choose a DXF file first.".to_string()),
            (_, Err(e), _) => Some(e.clone()),
            (_, Ok(_), Some((_, _, p))) => refused(p),
            _ => None,
        };
        let cutouts = free_cutouts(lb.board()).len();
        let (mut open, mut ok, mut cancel) = (true, false, false);
        let (mut browse, mut read) = (false, None);
        let title = format!("{LABEL} – {}", crate::tab_name(&w.doc));
        let dlg = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("tr_import_dxf"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label("DXF file");
                    let field = ui
                        .add(
                            egui::TextEdit::singleline(&mut w.path)
                                .id(egui::Id::new("tr_import_dxf_file"))
                                .desired_width(400.0)
                                .hint_text("path of a .dxf file"),
                        )
                        .labelled_by(label.id);
                    let enter =
                        field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if enter && !w.path.trim().is_empty() {
                        read = Some(PathBuf::from(w.path.trim()));
                    }
                    let b = ui.add_enabled(can_browse, egui::Button::new("Browse…"));
                    browse = match &self.import_dxf.unavailable {
                        Some(why) => b.on_disabled_hover_text(format!("Browse… is off: {why}")),
                        None => {
                            b.on_disabled_hover_text("No system file dialog here – type the path")
                        }
                    }
                    .clicked();
                    if w.drawing.is_none()
                        && ui
                            .add_enabled(!w.path.trim().is_empty(), egui::Button::new("Read"))
                            .on_disabled_hover_text("Type the path of a file or browse for it")
                            .clicked()
                    {
                        read = Some(PathBuf::from(w.path.trim()));
                    }
                });
                if let Some(e) = &w.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                if w.drawing.is_some() {
                    place_ui(ui, &mut w, metric);
                    ui.separator();
                    layers_ui(ui, &mut w, &layers, no_shape.as_deref());
                    if w.wants_shape() && cutouts > 0 {
                        ui.checkbox(
                            &mut w.replace_cutouts,
                            format!(
                                "Remove the {} of the board",
                                count(cutouts, "present cutout", "present cutouts")
                            ),
                        )
                        .on_hover_text(
                            "The new board shape brings its own cutouts. Cutouts of components stay.",
                        );
                    }
                    ui.separator();
                    result_ui(ui, &w, metric);
                }
                if let Some(e) = why.as_ref().filter(|_| w.drawing.is_some()) {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                ui.horizontal(|ui| {
                    ok = ui
                        .add_enabled(why.is_none(), egui::Button::new("Import"))
                        .on_disabled_hover_text(why.clone().unwrap_or_default())
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if ok {
            self.import_dxf_place(w);
            return;
        }
        self.import_dxf.window = Some(w);
        if browse {
            read = self.import_dxf_browse();
        }
        if let Some(f) = read {
            self.import_dxf_read(&f);
        }
    }

    /// Import: the window's plan onto its board.
    fn import_dxf_place(&mut self, w: Window) {
        let auto = !self.board_defaults.no_auto_repour;
        let (Some(d), Some((_, _, plan))) = (&w.drawing, &w.plan) else {
            return;
        };
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get_mut(&w.doc) else {
            return;
        };
        if refused(plan).is_some() {
            return;
        }
        let new = place(lb, plan, w.replace_cutouts, auto);
        let outside = matches!(plan.shape, Ok(Some(_)))
            .then(|| pour_edit::outside_message(lb.board()))
            .flatten()
            .map(|m| format!(" {m}"))
            .unwrap_or_default();
        if new.len() <= SELECT_MAX {
            p.board_selection.insert(w.doc.clone(), new);
        }
        let name = Path::new(&w.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.messages
            .push(format!("{LABEL}: {} from {name}.{outside}", contents(plan)));
        let lost = losses(d, plan);
        if !lost.is_empty() {
            self.messages
                .push(format!("{LABEL}: not imported – {}.", lost.join(", ")));
        }
        for n in &d.notes {
            self.messages.push(format!("{LABEL}: {n}"));
        }
    }
}

/// Unit, scale, place and line width.
fn place_ui(ui: &mut egui::Ui, w: &mut Window, metric: bool) {
    let field = |ui: &mut egui::Ui, name: &str, text: &mut String| {
        let label = ui.label(name);
        ui.add(
            egui::TextEdit::singleline(text)
                .id(egui::Id::new(("tr_import_dxf", name)))
                .desired_width(80.0),
        )
        .labelled_by(label.id)
    };
    let named = w.drawing.as_ref().is_some_and(|d| d.unit_named);
    ui.horizontal(|ui| {
        ui.label("Unit of the drawing");
        egui::ComboBox::from_id_salt("import_dxf_unit")
            .selected_text(w.unit.label())
            .show_ui(ui, |ui| {
                for u in Unit::ALL {
                    ui.selectable_value(&mut w.unit, u, u.label());
                }
            });
        if named {
            ui.weak("as the file says");
        } else {
            ui.colored_label(
                crate::theme::palette(ui.ctx()).wrn,
                "The file names no unit: compare the size below.",
            );
        }
    });
    ui.horizontal(|ui| {
        field(ui, "Scale", &mut w.scale).on_hover_text("1 = as drawn, 0.5 = half the size");
        field(ui, "Line width", &mut w.line_width)
            .on_hover_text("For lines the drawing gives no width");
    });
    ui.horizontal(|ui| {
        ui.label("Put");
        ui.radio_value(&mut w.place, Place::DrawingZero, "0, 0 of the drawing");
        ui.radio_value(&mut w.place, Place::LowerLeft, "its lower left corner");
        ui.label("at");
        field(ui, "X", &mut w.x);
        field(ui, "Y", &mut w.y);
        ui.weak(if metric { "mm" } else { "mil" }).on_hover_text(
            "From the origin of the board. Another unit can be typed: 2.54mm, 100mil",
        );
    });
}

/// The table of the layers.
fn layers_ui(
    ui: &mut egui::Ui,
    w: &mut Window,
    layers: &[(Layer, String)],
    no_shape: Option<&str>,
) {
    let Some(d) = &w.drawing else {
        return;
    };
    let name = |t: Target| match t {
        Target::None => "Not imported".to_string(),
        Target::BoardShape => "Board shape".to_string(),
        Target::Layer(l) => layers
            .iter()
            .find(|(x, _)| *x == l)
            .map_or_else(|| l.default_name(0), |(_, n)| n.clone()),
    };
    let choose = |ui: &mut egui::Ui, now: &mut Target, shape: bool| {
        ui.selectable_value(now, Target::None, name(Target::None));
        if shape {
            ui.add_enabled_ui(no_shape.is_none(), |ui| {
                ui.selectable_value(now, Target::BoardShape, name(Target::BoardShape))
                    .on_hover_text("The largest closed outline becomes the board shape, those inside it board cutouts")
                    .on_disabled_hover_text(no_shape.unwrap_or_default());
            });
        }
        for (l, n) in layers {
            ui.selectable_value(now, Target::Layer(*l), n);
        }
    };
    ui.horizontal(|ui| {
        ui.strong("Layers of the drawing");
        let mut all = None;
        ui.menu_button("Set All…", |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut t = Target::Layer(Layer::MultiLayer); // none of those offered
                choose(ui, &mut t, false);
                if t != Target::Layer(Layer::MultiLayer) {
                    all = Some(t);
                    ui.close();
                }
            });
        })
        .response
        .on_hover_text("The same board layer for every layer of the drawing");
        if let Some(t) = all {
            w.targets.fill(t);
        }
    });
    let row = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt("import_dxf_layers")
        .max_height(260.0)
        .show_rows(ui, row, d.layers.len(), |ui, rows| {
            egui::Grid::new("import_dxf_grid")
                .num_columns(3)
                .min_col_width(150.0)
                .start_row(rows.start)
                .striped(true)
                .show(ui, |ui| {
                    for i in rows {
                        let (Some(l), Some(t)) = (d.layers.get(i), w.targets.get_mut(i)) else {
                            continue;
                        };
                        let label = ui
                            .add(egui::Label::new(&l.name).truncate())
                            .on_hover_text(&l.name);
                        let mut what = Vec::new();
                        if l.lines > 0 {
                            what.push(count(l.lines, "line or arc", "lines and arcs"));
                        }
                        if l.texts > 0 {
                            what.push(count(l.texts, "text", "texts"));
                        }
                        if l.hidden {
                            what.push("off in the drawing".into());
                        }
                        ui.label(what.join(", "));
                        egui::ComboBox::from_id_salt(("import_dxf_layer", i))
                            .selected_text(name(*t))
                            .width(170.0)
                            .show_ui(ui, |ui| choose(ui, t, true))
                            .response
                            .labelled_by(label.id);
                        ui.end_row();
                    }
                });
        });
}

/// What the import will make, and what it will not.
fn result_ui(ui: &mut egui::Ui, w: &Window, metric: bool) {
    let (Some(d), Some((_, _, p))) = (&w.drawing, &w.plan) else {
        return;
    };
    if !p.is_empty() && !p.bounds.is_empty() {
        let size = |v: Coord| {
            if metric {
                format!("{:.2}", to_mm(v))
            } else {
                format!("{:.0}", tr_model::units::to_mil(v))
            }
        };
        ui.label(format!(
            "Size on the board: {} × {} {}",
            size(p.bounds.width()),
            size(p.bounds.height()),
            if metric { "mm" } else { "mil" }
        ));
        ui.label(format!("Imports {}.", contents(p)));
    }
    let lost = losses(d, p);
    if !lost.is_empty() {
        ui.colored_label(
            crate::theme::palette(ui.ctx()).wrn,
            format!("Not imported: {}.", lost.join(", ")),
        );
    }
    for n in &d.notes {
        ui.colored_label(crate::theme::palette(ui.ctx()).wrn, n);
    }
}
