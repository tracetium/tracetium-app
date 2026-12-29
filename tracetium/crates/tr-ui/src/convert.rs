//! Tools › Convert › Create … from Selected Primitives and Design › Board Shape › Define Board Shape from Selected
//! Objects (QUEUE Q-053 spec §4.2): the CENTRE LINES of the selected tracks and arcs, joined where their ends meet
//! within 1 µm, become the outline of a polygon pour, a solid region, a polygon pour cutout, a board cutout or the
//! board shape. The source primitives stay and stay selected; the new object is not selected.
//!
//! An outline that does not close is never guessed: the command stops, the view centres on the place and a window
//! offers to build the object from the OUTER EDGES of the selected copper instead (round ends and arcs stay arcs).
//!
//! [`run`] is the whole command without any window (the MCP tools and the tests call it); the methods on
//! [`crate::TracetiumApp`] are the menu glue and the window.

use crate::pour_edit;
use tr_model::outline::{trace, Seg, TraceError};
use tr_model::units::{to_mm, Coord, Point, UNITS_PER_UM};
use tr_model::{Board, Contour, Layer, ObjKind, ObjectId, PourFill, PourSettings, RegionKind};

/// What a convert command makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertKind {
    /// A polygon pour per closed outline on the current copper layer: no net, Fill Mode None, Auto Naming, poured at
    /// once.
    Polygon,
    /// A solid copper region per closed outline on the current layer, no net.
    Region,
    /// A polygon pour cutout per closed outline on the current copper layer.
    Cutout,
    /// A board cutout per closed outline (Multi-Layer).
    BoardCutout,
    /// The ONE closed outline replaces the board shape.
    BoardShape,
}

impl ConvertKind {
    /// The commands of Tools › Convert, in menu order.
    pub const CONVERT_MENU: [ConvertKind; 4] = [
        ConvertKind::Polygon,
        ConvertKind::Region,
        ConvertKind::Cutout,
        ConvertKind::BoardCutout,
    ];
    /// Menu text = command name = undo label.
    pub fn label(self) -> &'static str {
        match self {
            ConvertKind::Polygon => "Create Polygon from Selected Primitives",
            ConvertKind::Region => "Create Region from Selected Primitives",
            ConvertKind::Cutout => "Create Cutout from Selected Primitives",
            ConvertKind::BoardCutout => "Create Board Cutout from Selected Primitives",
            ConvertKind::BoardShape => "Define Board Shape from Selected Objects",
        }
    }
    /// The object needs a copper layer as the current layer.
    pub fn needs_copper(self) -> bool {
        matches!(self, ConvertKind::Polygon | ConvertKind::Cutout)
    }
    fn noun(self, n: usize) -> String {
        let (one, many) = match self {
            ConvertKind::Polygon => ("polygon pour", "polygon pours"),
            ConvertKind::Region => ("region", "regions"),
            ConvertKind::Cutout => ("polygon pour cutout", "polygon pour cutouts"),
            ConvertKind::BoardCutout => ("board cutout", "board cutouts"),
            ConvertKind::BoardShape => ("board shape", "board shapes"),
        };
        format!("{n} {}", if n == 1 { one } else { many })
    }
}

/// Ends of centre lines closer than this are one corner (spec §4.2).
pub const JOIN_TOL: Coord = UNITS_PER_UM;
/// Chord tolerance of the outer-edge fallback (round track ends and arcs become chords within it).
pub const OUTER_TOL: Coord = 5 * UNITS_PER_UM;

/// The tracks and arcs of a selection (pour fill pieces are not user geometry) and how many other objects it holds.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub tracks: Vec<tr_model::Track>,
    pub arcs: Vec<tr_model::Arc>,
    pub ignored: usize,
}

impl Source {
    pub fn of(board: &Board, sel: &[ObjectId]) -> Source {
        let mut s = Source::default();
        for id in sel {
            match board.kind_of(*id) {
                Some(ObjKind::Track) => match board.track(tr_model::TrackId(id.0)) {
                    Some(t) if !t.flags.polygon_fill => s.tracks.push(t.clone()),
                    _ => s.ignored += 1,
                },
                Some(ObjKind::Arc) => match board.arcs().get(tr_model::ArcId(id.0)) {
                    Some(a) if !a.flags.polygon_fill => s.arcs.push(a.clone()),
                    _ => s.ignored += 1,
                },
                Some(_) => s.ignored += 1,
                None => {}
            }
        }
        s
    }
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.arcs.is_empty()
    }
    /// The centre lines, tracks first.
    pub fn segs(&self) -> Vec<Seg> {
        self.tracks
            .iter()
            .map(Seg::of_track)
            .chain(self.arcs.iter().map(Seg::of_arc))
            .collect()
    }
}

/// How a convert command ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Made; the Messages line.
    Done(String),
    /// The centre lines do not make closed outlines: the place (if any) and the sentence of the window. Nothing was
    /// changed.
    Open { at: Option<Point>, text: String },
    /// Not possible; why. Nothing was changed.
    Refused(String),
}

/// A point as the status bar shows it: millimetres from the board origin.
fn at_mm(board: &Board, p: Point) -> String {
    let o = board.origin();
    format!("({:.3}, {:.3}) mm", to_mm(p.x - o.x), to_mm(p.y - o.y))
}

fn open_text(board: &Board, e: &TraceError) -> String {
    const HEAD: &str = "The selected primitives do not form a closed outline";
    match e {
        TraceError::Empty => format!("{HEAD}."),
        TraceError::Gap { at, gap } => match gap {
            Some(g) => format!(
                "{HEAD} – open end at {}, {:.3} mm from the nearest other open end.",
                at_mm(board, *at),
                to_mm(*g)
            ),
            None => format!("{HEAD} – open end at {}.", at_mm(board, *at)),
        },
        TraceError::Branch { at } => format!(
            "{HEAD} – more than two primitives meet at {}.",
            at_mm(board, *at)
        ),
        TraceError::NotSimple { at } => format!(
            "{HEAD} – the outline crosses itself at {}.",
            at_mm(board, *at)
        ),
    }
}

/// Why `kind` cannot run on this selection and layer at all (`None` = it can): nothing to trace, or the object
/// needs a copper layer.
pub fn refused(
    board: &Board,
    kind: ConvertKind,
    sel: &[ObjectId],
    current: Layer,
) -> Option<String> {
    if Source::of(board, sel).is_empty() {
        return Some("Select the tracks and arcs of a closed outline first.".to_string());
    }
    if kind.needs_copper() && !matches!(current, Layer::Copper(_)) {
        return Some(format!(
            "Make a copper layer the current layer first – the {} is made on the current layer.",
            if kind == ConvertKind::Polygon {
                "polygon pour"
            } else {
                "cutout"
            }
        ));
    }
    None
}

/// One convert command (spec §4.2) on the selection `sel` of a board, ONE undo step named after the command:
/// `outer_edges` false = the closed chains of the centre lines (arcs kept where the object can hold them: pour
/// outline and board shape; a region stores chords), true = the outer boundary of the selected copper. The cutouts'
/// pours follow through the cutout watch; a new pour is poured at once; the board shape repours by the Q-043 rule.
pub fn run(
    lb: &mut crate::project::LoadedBoard,
    kind: ConvertKind,
    sel: &[ObjectId],
    current: Layer,
    auto_repour: bool,
    outer_edges: bool,
) -> Outcome {
    if let Some(why) = refused(lb.board(), kind, sel, current) {
        return Outcome::Refused(why);
    }
    let src = Source::of(lb.board(), sel);
    if outer_edges {
        let line = |t: &tr_model::Track| tr_model::Rect::new(t.start, t.end).inflate(t.width);
        let mut boxes = src.tracks.iter().map(line);
        let mut arcs = src.arcs.iter().map(|a| a.drawn_bbox());
        let near = tr_geom::reach::in_reach;
        if !boxes.all(near) || !arcs.all(near) {
            return Outcome::Refused(format!(
                "The selected primitives reach farther than {}.",
                tr_geom::reach::REACH_TEXT
            ));
        }
    }
    let contours: Vec<Contour> = if outer_edges {
        let tracks: Vec<&tr_model::Track> = src.tracks.iter().collect();
        let arcs: Vec<&tr_model::Arc> = src.arcs.iter().collect();
        tr_geom::outline_ops::outer_edge(&tracks, &arcs, OUTER_TOL)
    } else {
        match trace(&src.segs(), JOIN_TOL) {
            Ok(c) => c,
            Err(e) => {
                return Outcome::Open {
                    at: e.at(),
                    text: open_text(lb.board(), &e),
                }
            }
        }
    };
    if contours.is_empty() {
        return Outcome::Refused("The selected primitives have no outline.".to_string());
    }
    let n = contours.len();
    let label = kind.label();
    let mut tail = String::new();
    if outer_edges {
        tail.push_str(" from the outer edges of the selection");
    }
    if src.ignored > 0 {
        tail.push_str(&format!(
            "; {} other selected object(s) ignored",
            src.ignored
        ));
    }
    if kind == ConvertKind::BoardShape {
        if n != 1 {
            return Outcome::Refused(format!(
                "{n} closed outlines are selected – the board shape is exactly one."
            ));
        }
        let c = contours.into_iter().next().expect("one");
        let touched = pour_edit::commit_board_shape(&mut lb.ed, c, auto_repour, label);
        if !auto_repour {
            lb.modified_pours.extend(touched);
        }
        let outside = pour_edit::outside_message(lb.board())
            .map(|m| format!(" {m}"))
            .unwrap_or_default();
        return Outcome::Done(format!(
            "{label}: the board shape is the outline{tail}.{outside}"
        ));
    }
    let layer = if kind == ConvertKind::BoardCutout {
        Layer::MultiLayer
    } else {
        current
    };
    let layer_name = lb.board().stackup().layer_name(layer);
    lb.ed.edit_with(label, |b| {
        let mut pours = Vec::new();
        for c in &contours {
            match kind {
                ConvertKind::Polygon => {
                    let name = b.board().free_polygon_name(layer, None);
                    let priority = b
                        .board()
                        .polygons()
                        .iter()
                        .map(|p| p.settings.priority + 1)
                        .max()
                        .unwrap_or(0);
                    let settings = PourSettings {
                        fill: PourFill::None,
                        priority,
                        ..Default::default()
                    };
                    let outline = crate::outline_edit::on_file_grid(c);
                    let id = b.add_polygon(&name, layer, outline, None, settings);
                    if let Some(p) = b.polygon_mut(id) {
                        p.auto_name = true;
                    }
                    pours.push(id);
                }
                ConvertKind::Region | ConvertKind::Cutout | ConvertKind::BoardCutout => {
                    let rk = match kind {
                        ConvertKind::Region => RegionKind::Copper,
                        ConvertKind::Cutout => RegionKind::PolygonCutout,
                        _ => RegionKind::BoardCutout,
                    };
                    b.add_region(
                        layer,
                        tr_model::Shape::new(pour_edit::region_ring(c)),
                        rk,
                        None,
                    );
                }
                ConvertKind::BoardShape => {}
            }
        }
        // a new pour is poured at once (Fill Mode None = the band along its outline)
        pour_edit::repour_in(b, &pours);
    });
    // Q-121: an outline-only pour is saved as its border tracks (N-051); one with arc edges is refused at File › Save
    let note = if kind == ConvertKind::Polygon {
        " (No Net, Fill Mode None: assign a net in its Properties to get copper)"
    } else {
        ""
    };
    Outcome::Done(format!(
        "{label}: {} made on {layer_name}{note}{tail}.",
        kind.noun(n)
    ))
}

/// The open-outline question waiting for its answer (the window of spec §4.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub doc: String,
    pub kind: ConvertKind,
    pub text: String,
}

impl crate::TracetiumApp {
    /// Why the convert command is not offered now (`None` = it is): no board, nothing to trace, wrong layer, or –
    /// for the board shape – a rigid-flex board.
    pub fn convert_refused(&self, kind: ConvertKind) -> Option<String> {
        let Some(doc) = self.active_board.clone() else {
            return Some("Open a board first.".to_string());
        };
        let p = self.project.as_ref()?;
        let Some(Ok(lb)) = p.boards.get(&doc) else {
            return Some("Open a board first.".to_string());
        };
        if kind == ConvertKind::BoardShape {
            if let Some(why) = self.board_shape_refused(&doc) {
                return Some(why);
            }
        }
        let sel = p.board_selection.get(&doc).cloned().unwrap_or_default();
        let current = p
            .layers
            .get(&doc)
            .and_then(|st| st.current)
            .unwrap_or(Layer::Copper(0));
        refused(lb.board(), kind, &sel, current)
    }

    /// Run a convert command on the active board's selection; `outer_edges` = the answer "Use Outer Edges" of the
    /// open-outline window. An open outline opens that window and centres the view on the place.
    pub fn convert_command(&mut self, kind: ConvertKind, outer_edges: bool) {
        let label = kind.label();
        if let Some(why) = self.convert_refused(kind) {
            self.messages.push(format!("{label}: {why}"));
            return;
        }
        let Some(doc) = self.active_board.clone() else {
            return;
        };
        let auto = !self.board_defaults.no_auto_repour;
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let sel = p.board_selection.get(&doc).cloned().unwrap_or_default();
        let current = p
            .layers
            .get(&doc)
            .and_then(|st| st.current)
            .unwrap_or(Layer::Copper(0));
        let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
            return;
        };
        match run(lb, kind, &sel, current, auto, outer_edges) {
            Outcome::Done(m) => self.messages.push(m),
            Outcome::Refused(why) => self.messages.push(format!("{label}: {why}")),
            Outcome::Open { at, text } => {
                if let (Some(at), Some(v)) = (at, p.views.get_mut(&doc)) {
                    v.center = (at.x as f64, at.y as f64);
                }
                self.convert_pending = Some(Pending { doc, kind, text });
            }
        }
    }

    /// The open-outline window: the sentence with the place, Use Outer Edges (Enter) and Cancel (Esc).
    pub(crate) fn convert_window(&mut self, ui: &mut egui::Ui) {
        let Some(pend) = self.convert_pending.clone() else {
            return;
        };
        let mut open = true;
        let mut answer = None;
        let dlg = crate::prompt_window(ui.ctx(), pend.kind.label())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(&pend.text);
                ui.label(
                    "Use Outer Edges builds it from the outer boundary of the selected tracks and arcs instead (round ends and arcs stay arcs).",
                );
                ui.horizontal(|ui| {
                    if ui.button("Use Outer Edges").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    answer = Some(true);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || answer.is_some() {
            self.convert_pending = None;
        }
        if answer == Some(true) && self.active_board.as_deref() == Some(pend.doc.as_str()) {
            self.convert_command(pend.kind, true);
        } else if !open || answer == Some(false) {
            self.messages.push(format!(
                "{}: cancelled – nothing changed",
                pend.kind.label()
            ));
        }
    }
}
