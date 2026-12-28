//! Place › Image… on a board (Q-504): a PNG, JPG or BMP picture – a logo, a mark – becomes solid regions on one layer.
//! The window shows the areas it will place (not the picture), the click on the board puts them down as ONE undo step.
//!
//! OUR choices, UNVERIFIED against the reference tool (it was not measured how its own command does this): the options
//! and their defaults, the click that sets the middle of the picture, the limits below, solid regions without a net as
//! the kind of object. Reading and following the edges: [`trace`].

pub mod trace;

use std::path::Path;
use std::sync::Arc;
use tr_model::units::{mm, to_mil, to_mm, Coord, Point, UNITS_PER_MIL, UNITS_PER_MM};
use tr_model::{Board, Contour, CopperKind, Layer, RegionKind, Shape, Side};
use trace::{Area, Art, Options, Picture, MAX_AREAS, MAX_CORNERS};

/// The command's name: tool, undo step and the head of its Messages lines.
pub const NAME: &str = "Place Image";
/// Hover text of the command in the menu.
pub const HINT: &str =
    "A PNG, JPG or BMP picture as solid regions on one layer, for example a logo on the overlay";
/// The file kinds the system dialog offers (description, extensions).
pub const FILTERS: [(&str, &[&str]); 2] = [
    (
        "Pictures (*.png;*.jpg;*.jpeg;*.bmp)",
        &["png", "jpg", "jpeg", "bmp"],
    ),
    ("All files (*.*)", &["*"]),
];
/// Width and height of the picture on the board, in mm.
const SIZE_MM: std::ops::RangeInclusive<f64> = 0.1..=1_000.0;
/// Start values.
const WIDTH_MM: f64 = 20.0;
const MIN_LINE_MM: f64 = 0.15;
/// Longer side of the preview in screen points.
const PREVIEW: usize = 320;
/// Only so many corners are drawn at the pointer while the picture is being placed.
const GHOST_CORNERS: usize = 4_000;

/// The open window.
#[derive(Clone)]
pub struct PlaceImageWindow {
    /// The board it was opened for.
    pub doc: String,
    /// The path field.
    pub path: String,
    /// Why the file was not read.
    pub error: Option<String>,
    pub layer: Layer,
    pub options: Options,
    picture: Option<Arc<Picture>>,
    /// The text fields: width, height, smallest line.
    texts: [String; 3],
    /// The areas for the options they were made with, and their picture.
    made: Option<(Options, Arc<Art>)>,
    shown: Option<egui::TextureHandle>,
    /// Making the areas takes long: wait until the slider is let go.
    slow: bool,
}

impl PlaceImageWindow {
    /// The areas the window shows.
    pub fn art(&self) -> Option<&Art> {
        self.made.as_ref().map(|(_, a)| &**a)
    }

    /// Why Place is off (`None` = it is on).
    pub fn blocked(&self) -> Option<String> {
        if self.picture.is_none() {
            return Some("Open a picture first".into());
        }
        if let Some(why) = self.bad_field() {
            return Some(why);
        }
        let (areas, corners) = self.art().map_or((0, 0), |a| (a.areas.len(), a.corners()));
        if areas == 0 {
            return Some(
                "Nothing is left of the picture – change the threshold, the smallest line or the size".into(),
            );
        }
        (areas > MAX_AREAS || corners > MAX_CORNERS).then(|| {
            format!(
                "{areas} regions with {corners} corners are too many (at most {MAX_AREAS} and {MAX_CORNERS}) – raise \
                 the smallest line, or use a picture with plain areas"
            )
        })
    }

    /// A text field that holds no usable value.
    fn bad_field(&self) -> Option<String> {
        let o = &self.options;
        let height = self.picture.as_ref().map_or(o.width, |p| p.height(o.width));
        if self
            .texts
            .iter()
            .any(|t| crate::parse_length(t, UNITS_PER_MM).is_none())
        {
            return Some("Type a length, for example 20mm or 500mil".into());
        }
        if !SIZE_MM.contains(&to_mm(o.width)) || !SIZE_MM.contains(&to_mm(height)) {
            return Some(format!(
                "Width and height go from {} to {} mm",
                SIZE_MM.start(),
                SIZE_MM.end()
            ));
        }
        (o.min_line < 0).then(|| "The smallest line cannot be negative".into())
    }

    /// Read the file of the path field.
    fn open(&mut self) {
        self.picture = None;
        self.made = None;
        self.shown = None;
        self.error = None;
        match read_file(Path::new(self.path.trim())) {
            Ok(p) => self.picture = Some(Arc::new(p)),
            Err(e) => self.error = Some(e),
        }
    }

    /// The other layer: a picture for the bottom side is mirrored, as it is read from below.
    fn set_layer(&mut self, layer: Layer, board: &Board) {
        self.layer = layer;
        self.options.mirror = is_bottom(layer, board);
    }

    /// Make the areas again when an option changed.
    fn update(&mut self, ctx: &egui::Context) {
        let Some(p) = self.picture.clone() else {
            return;
        };
        if self.bad_field().is_some() || self.made.as_ref().is_some_and(|(o, _)| *o == self.options)
        {
            return;
        }
        if self.slow && ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint();
            return;
        }
        let start = std::time::Instant::now();
        let art = Arc::new(p.trace(&self.options));
        self.shown = (art.areas.len() <= MAX_AREAS).then(|| {
            let ink = ctx.global_style().visuals.strong_text_color();
            let paper = ctx.global_style().visuals.extreme_bg_color;
            let picture = preview(&art, PREVIEW * 2, ink, paper);
            ctx.load_texture("place_image", picture, egui::TextureOptions::LINEAR)
        });
        self.made = Some((self.options, art));
        self.slow = start.elapsed().as_millis() > 60;
        ctx.request_repaint(); // the window of this frame still shows the old areas
    }
}

/// Read a picture file.
fn read_file(path: &Path) -> Result<Picture, String> {
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
    let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: this is not a file"));
    }
    if meta.len() > trace::MAX_FILE {
        return Err(format!(
            "{name}: the file is larger than {} MB",
            trace::MAX_FILE / 1_000_000
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    trace::read(&bytes).map_err(|e| format!("{name}: {e}"))
}

/// Does the layer belong to the bottom side of the board?
fn is_bottom(layer: Layer, board: &Board) -> bool {
    match layer {
        Layer::Overlay(s) | Layer::Paste(s) | Layer::SolderMask(s) => s == Side::Bottom,
        Layer::Copper(i) => i > 0 && i + 1 == board.copper_count(),
        _ => false,
    }
}

/// The layers a picture can go to: those of a solid region without the keep-out layer and the internal planes (what is
/// drawn on a plane is taken out of its copper).
pub fn layers(board: &Board) -> Vec<Layer> {
    let mut v = crate::placement_layers(board, false);
    v.retain(|l| match l {
        Layer::KeepOut => false,
        Layer::Copper(i) => board.stackup().copper_kind(*i) != Some(CopperKind::Plane),
        _ => true,
    });
    v
}

/// The layer the window starts with: the current one, but the overlay of its side instead of copper.
fn first_layer(current: Option<Layer>, board: &Board) -> Layer {
    match current {
        Some(l) if !matches!(l, Layer::Copper(_)) && layers(board).contains(&l) => l,
        Some(l) if is_bottom(l, board) => Layer::Overlay(Side::Bottom),
        _ => Layer::Overlay(Side::Top),
    }
}

/// What the layer means for the picture, when that is easy to miss.
fn layer_note(layer: Layer) -> Option<&'static str> {
    match layer {
        Layer::Copper(_) => Some(
            "On a copper layer the picture is a conductive object without a net. Keep it away from tracks and pads and \
             run the Design Rule Check afterwards.",
        ),
        Layer::SolderMask(_) => Some("On a solder mask layer the picture is an opening in the mask."),
        Layer::Paste(_) => Some("On a paste layer the picture is an opening in the stencil."),
        _ => None,
    }
}

/// The areas as a picture: what will be on the board, `long` pixels on the longer side.
pub fn preview(
    art: &Art,
    long: usize,
    ink: egui::Color32,
    paper: egui::Color32,
) -> egui::ColorImage {
    let scale = long as f64 / art.width.max(art.height).max(1) as f64;
    let side = |v: Coord| ((v as f64 * scale).round() as usize).clamp(1, long);
    let (w, h) = (side(art.width), side(art.height));
    // where the lines cross the middle of each pixel row
    let mut cross: Vec<Vec<f64>> = vec![Vec::new(); h];
    for ring in art.rings() {
        let at = |p: &Point| {
            (
                (p.x as f64 + art.width as f64 / 2.0) * scale,
                (art.height as f64 / 2.0 - p.y as f64) * scale,
            )
        };
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = (at(a), at(b));
            let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
            let rows =
                (a.1 - 0.5).ceil().max(0.0) as usize..((b.1 - 0.5).ceil().max(0.0) as usize).min(h);
            for y in rows {
                let t = (y as f64 + 0.5 - a.1) / (b.1 - a.1);
                cross[y].push(a.0 + t * (b.0 - a.0));
            }
        }
    }
    let mut img = egui::ColorImage::filled([w, h], paper);
    for (y, row) in cross.iter_mut().enumerate() {
        row.sort_by(f64::total_cmp);
        for x in row.chunks_exact(2) {
            let col = |v: f64| ((v - 0.5).ceil().max(0.0) as usize).min(w);
            img.pixels[y * w + col(x[0])..y * w + col(x[1]).max(col(x[0]))].fill(ink);
        }
    }
    img
}

/// The areas on their way to the board: what the tool holds.
#[derive(Clone, PartialEq, Eq)]
pub struct Stamp {
    pub doc: String,
    pub art: Arc<Art>,
    pub layer: Layer,
    /// Quarter turns counter-clockwise.
    pub turns: u8,
}

/// Short: the areas of a picture have thousands of corners.
impl std::fmt::Debug for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let areas = self.art.areas.len();
        write!(f, "{areas} regions, {:?}, {} turns", self.layer, self.turns)
    }
}

impl Stamp {
    fn moved(&self, ring: &[Point], at: Point) -> Vec<Point> {
        ring.iter()
            .map(|p| {
                let (x, y) = match self.turns % 4 {
                    0 => (p.x, p.y),
                    1 => (-p.y, p.x),
                    2 => (-p.x, -p.y),
                    _ => (p.y, -p.x),
                };
                Point::new(at.x + x, at.y + y)
            })
            .collect()
    }

    /// Put the areas on the board with the middle of the picture at `at`: one undo step.
    pub fn place(&self, ed: &mut tr_edit::BoardEditor, at: Point) -> String {
        let file_len = tr_model::units::file_len;
        let at = Point::new(file_len(at.x), file_len(at.y));
        // the direction a saved board has: outer line clockwise, holes counter-clockwise
        let ring = |r: &Vec<Point>| {
            let mut pts = self.moved(r, at);
            pts.reverse();
            Contour::from_points(pts)
        };
        ed.edit_with(NAME, |b| {
            for Area { outer, holes } in &self.art.areas {
                let shape = Shape {
                    outer: ring(outer),
                    holes: holes.iter().map(ring).collect(),
                };
                b.add_region(self.layer, shape, RegionKind::Copper, None);
            }
        });
        let mut text = format!(
            "{NAME}: {} on {}",
            counted(self.art.areas.len(), "region"),
            ed.board.stackup().layer_name(self.layer)
        );
        if matches!(self.layer, Layer::Copper(_)) {
            text += " – conductive, without a net";
        }
        text
    }

    /// The outlines at the pointer.
    pub(crate) fn draw(
        &self,
        pt: &egui::Painter,
        view: &tr_render::View,
        at: Point,
        col: egui::Color32,
    ) {
        let stroke = egui::Stroke::new(1.5, col);
        let (w, h) = (self.art.width / 2, self.art.height / 2);
        let frame = [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| Point::new(x, y));
        let line = |ring: &[Point], stroke: egui::Stroke| {
            let pts = self.moved(ring, at).into_iter().map(|p| view.to_screen(p));
            pt.add(egui::Shape::closed_line(pts.collect(), stroke));
        };
        line(&frame, egui::Stroke::new(1.0, col.gamma_multiply(0.5)));
        let mut left = GHOST_CORNERS;
        for ring in self.art.rings() {
            let Some(rest) = left.checked_sub(ring.len()) else {
                break;
            };
            left = rest;
            line(ring, stroke);
        }
    }
}

/// One frame of the tool: Space / Shift+Space turn, a click places and ends, Esc / right-click ends. `true` = leave.
pub(crate) fn tool_input(
    ui: &egui::Ui,
    stamp: &mut Stamp,
    lb: &mut crate::project::LoadedBoard,
    doc: &str,
    (cursor, click, esc): (Option<Point>, bool, bool),
    actions: &mut Vec<crate::Action>,
) -> bool {
    // made for another board (its holes and lengths fit that file)
    if stamp.doc != doc {
        return true;
    }
    if esc {
        let text = format!("{NAME}: cancelled – nothing placed");
        actions.push(crate::Action::Message(text));
        return true;
    }
    let (left, right) = ui.input(|i| {
        let space = i.key_pressed(egui::Key::Space);
        (
            space && !i.modifiers.any(),
            space && i.modifiers.shift_only(),
        )
    });
    stamp.turns = (stamp.turns + u8::from(left) + 3 * u8::from(right)) % 4;
    let Some(at) = cursor.filter(|_| click) else {
        return false;
    };
    let text = stamp.place(&mut lb.ed, at);
    actions.push(crate::Action::Message(text));
    true
}

/// "1 region", "2 regions".
fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A length for a text field.
fn text_of(v: Coord, mil: bool) -> String {
    if mil {
        format!("{}mil", (to_mil(v) * 100.0).round() / 100.0)
    } else {
        format!("{}mm", (to_mm(v) * 1000.0).round() / 1000.0)
    }
}

impl crate::TracetiumApp {
    /// Why Place › Image… cannot run on the active document (`None` = it can).
    pub fn place_image_refused(&self) -> Option<String> {
        let doc = self
            .active_board
            .as_ref()
            .filter(|b| self.active_doc.as_ref() == Some(*b));
        let (Some(doc), Some(p)) = (doc, self.project.as_ref()) else {
            return Some("Open a board first".into());
        };
        if crate::project::footprint_key(doc).is_some() {
            return Some("Pictures are placed on a board, not yet in a footprint".into());
        }
        (!matches!(p.boards.get(doc), Some(Ok(_)))).then(|| "Open a board first".into())
    }

    /// The menu item.
    pub(crate) fn place_image_item(&mut self, ui: &mut egui::Ui) {
        let why = self.place_image_refused();
        let r = ui
            .add_enabled(why.is_none(), egui::Button::new("Image…"))
            .on_hover_text(HINT)
            .on_disabled_hover_text(why.unwrap_or_default());
        if r.clicked() {
            self.open_place_image(ui.ctx());
            ui.close();
        }
    }

    /// Place › Image…: open the window.
    pub fn open_place_image(&mut self, ctx: &egui::Context) {
        if let Some(why) = self.place_image_refused() {
            self.messages.push(format!("{NAME}: {why}"));
            return;
        }
        let (Some(doc), Some(p)) = (self.active_board.clone(), self.project.as_ref()) else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get(&doc) else {
            return;
        };
        let layer = first_layer(p.layers.get(&doc).and_then(|s| s.current), lb.board());
        let mil = crate::board_units_mil(ctx);
        let (width, min_line) = (mm(WIDTH_MM), mm(MIN_LINE_MM));
        self.place_image = Some(PlaceImageWindow {
            layer,
            options: Options {
                width,
                threshold: 128,
                invert: false,
                mirror: is_bottom(layer, lb.board()),
                min_line,
                no_holes: p.is_kicad(),
            },
            path: String::new(),
            error: None,
            picture: None,
            texts: [width, width, min_line].map(|v| text_of(v, mil)),
            made: None,
            shown: None,
            slow: false,
            doc,
        });
    }

    /// The Place Image window.
    pub(crate) fn place_image_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.place_image.take() else {
            return;
        };
        let names: Vec<(Layer, String)> =
            match self.project.as_ref().and_then(|p| p.boards.get(&w.doc)) {
                Some(Ok(lb)) => layers(lb.board())
                    .into_iter()
                    .map(|l| (l, lb.board().stackup().layer_name(l)))
                    .collect(),
                _ => return,
            };
        let mil = crate::board_units_mil(ui.ctx());
        let (mut open, mut read, mut browse, mut cancel, mut place) =
            (true, false, false, false, false);
        let mut layer = w.layer;
        let can_browse = self.image_picker.is_some() && self.image_picker_unavailable.is_none();
        let dlg = crate::dialog_window(ui.ctx(), NAME)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .default_pos(egui::pos2(300.0, 120.0))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Picture:");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut w.path)
                            .desired_width(260.0)
                            .hint_text("path of a PNG, JPG or BMP file"),
                    );
                    read |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    read |= ui
                        .add_enabled(!w.path.trim().is_empty(), egui::Button::new("Open"))
                        .on_disabled_hover_text("Type a path first")
                        .clicked();
                    let why = match &self.image_picker_unavailable {
                        Some(why) => format!("Browse… is off: {why}"),
                        None => "No system file dialog here – type the path".into(),
                    };
                    browse = ui
                        .add_enabled(can_browse, egui::Button::new("Browse…"))
                        .on_disabled_hover_text(why)
                        .clicked();
                });
                if let Some(e) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.add_space(4.0);
                w.options_ui(ui, &names, &mut layer, mil);
                if let Some(note) = layer_note(layer) {
                    ui.colored_label(ui.visuals().warn_fg_color, note);
                }
                ui.add_space(4.0);
                w.preview_ui(ui);
                ui.add_space(4.0);
                let why = w.blocked();
                ui.horizontal(|ui| {
                    place = ui
                        .add_enabled(why.is_none(), egui::Button::new("Place on Board"))
                        .on_hover_text("Then click where the middle of the picture goes")
                        .on_disabled_hover_text(why.unwrap_or_default())
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if browse {
            let start = self
                .project
                .as_ref()
                .and_then(|p| p.file.parent().map(Path::to_path_buf));
            match self.image_picker.map(|pick| pick(start.as_deref())) {
                Some(Ok(Some(p))) => {
                    w.path = p.to_string_lossy().into_owned();
                    read = true;
                }
                Some(Err(why)) => self.image_picker_unavailable = Some(why),
                Some(Ok(None)) | None => {}
            }
        }
        if read {
            w.open();
            if let Some(p) = &w.picture {
                w.texts[1] = text_of(p.height(w.options.width), mil);
            }
        }
        if layer != w.layer {
            if let Some(Ok(lb)) = self.project.as_ref().and_then(|p| p.boards.get(&w.doc)) {
                w.set_layer(layer, lb.board());
            }
        }
        // the areas may belong to options changed in this very frame: then the click counts for nothing
        let current = w.made.as_ref().is_some_and(|(o, _)| *o == w.options);
        if place && current && w.blocked().is_none() {
            self.start_image_tool(w);
            return;
        }
        w.update(ui.ctx());
        self.place_image = Some(w);
    }

    /// Place: the areas go to the pointer; their layer becomes the current, visible one.
    fn start_image_tool(&mut self, w: PlaceImageWindow) {
        let (Some((_, art)), Some(p)) = (w.made, self.project.as_mut()) else {
            return;
        };
        let conn = p.conn_defaults;
        let st = p
            .layers
            .entry(w.doc.clone())
            .or_insert_with(|| crate::project::LayerState::default().with_conn(conn));
        st.current = Some(w.layer);
        st.hidden.remove(&w.layer);
        self.open_document(&w.doc);
        self.tool = Some(crate::Tool::BoardImage(Stamp {
            doc: w.doc,
            art,
            layer: w.layer,
            turns: 0,
        }));
    }
}

impl PlaceImageWindow {
    fn options_ui(
        &mut self,
        ui: &mut egui::Ui,
        names: &[(Layer, String)],
        layer: &mut Layer,
        mil: bool,
    ) {
        let unit = if mil { UNITS_PER_MIL } else { UNITS_PER_MM };
        let length = |ui: &mut egui::Ui, text: &mut String| {
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(80.0));
            r.changed()
                .then(|| crate::parse_length(text, unit))
                .flatten()
        };
        egui::Grid::new("place_image_options")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Layer");
                let shown = names
                    .iter()
                    .find(|(l, _)| l == layer)
                    .map_or("—", |(_, n)| n.as_str());
                egui::ComboBox::from_id_salt("place_image_layer")
                    .selected_text(shown)
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        for (l, n) in names {
                            ui.selectable_value(layer, *l, n);
                        }
                    });
                ui.end_row();
                ui.label("Width");
                if let Some(v) = length(ui, &mut self.texts[0]) {
                    self.options.width = v;
                    let height = self.picture.as_ref().map_or(v, |p| p.height(v));
                    self.texts[1] = text_of(height, mil);
                }
                ui.end_row();
                ui.label("Height");
                if let Some(v) = length(ui, &mut self.texts[1]) {
                    self.options.width = self.picture.as_ref().map_or(v, |p| p.width(v));
                    self.texts[0] = text_of(self.options.width, mil);
                }
                ui.end_row();
                ui.label("Threshold");
                ui.add(egui::Slider::new(&mut self.options.threshold, 1..=255))
                    .on_hover_text("Everything darker than this grey is taken: 1 = only black, 255 = all but white");
                ui.end_row();
                ui.label("Smallest line");
                if let Some(v) = length(ui, &mut self.texts[2]) {
                    self.options.min_line = v;
                }
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.options.invert, "Invert")
                        .on_hover_text("Take the white parts instead of the black ones");
                    ui.checkbox(&mut self.options.mirror, "Mirror").on_hover_text(
                        "Left and right change places. On for a bottom layer, so that the picture reads right from below.",
                    );
                });
                ui.end_row();
            });
        ui.label(
            egui::RichText::new(
                "Lines thinner than the smallest line are left out; gaps are not widened. What the board maker can \
                 print is in their rules.",
            )
            .weak(),
        );
    }

    fn preview_ui(&self, ui: &mut egui::Ui) {
        let (Some(art), true) = (self.art(), self.picture.is_some()) else {
            ui.label(
                "The preview shows the regions as they will be on the board, seen from the top.",
            );
            return;
        };
        if let Some(t) = &self.shown {
            let size = t.size_vec2();
            let size = size * (PREVIEW as f32 / size.max_elem().max(1.0));
            ui.add(egui::Image::new((t.id(), size)))
                .on_hover_text("The regions as they will be on the board, seen from the top");
        }
        ui.label(format!(
            "{}, {}, {}",
            counted(art.areas.len(), "region"),
            counted(art.holes(), "hole"),
            counted(art.corners(), "corner")
        ));
        if let Some(why) = self.blocked() {
            ui.colored_label(ui.visuals().warn_fg_color, why);
        }
    }
}
