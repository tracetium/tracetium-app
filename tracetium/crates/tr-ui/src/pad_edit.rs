//! Layer, shape, size, rotation and hole of pads: the rows Properties shows for a free pad, for several of them and for the pad
//! Place › Pad is about to place, and the edits they make.
use crate::propfield;
use crate::BoardPlaceDefaults;
use tr_model::units::{mil, mm, Point};
use tr_model::{
    Board, BoardBuilder, Coord, Expansion, Hole, HoleKind, Layer, Pad, PadId, PadShape,
    PadShapeKind, PadStack, Side,
};

/// Corner radius a pad gets with the shape Rounded Rectangle, in percent (0 = square corners, 100 = round ends).
const CORNER_RADIUS: u8 = 50;
/// Hole of a surface pad that becomes a through-hole pad, when the pad is large enough.
const NEW_HOLE_MIL: f64 = 30.0;

/// One changed field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEdit {
    /// The copper layer of a surface pad; `None` = Multi-Layer, a through-hole pad.
    Layer(Option<Layer>),
    Shape(PadShapeKind),
    SizeX(Coord),
    SizeY(Coord),
    /// Corner radius of a rounded rectangle in percent.
    Radius(u8),
    /// Turned against the board, in degrees.
    Rotation(f64),
    Hole(Coord),
    HoleShape(HoleShape),
    /// Length of a slot from end to end.
    SlotLength(Coord),
    /// Angle of a slot against its pad, in degrees.
    SlotRotation(f64),
    Plated(bool),
}

/// What the list Hole Shape offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoleShape {
    Round,
    Square,
    Slot,
}

impl HoleShape {
    const ALL: [HoleShape; 3] = [HoleShape::Round, HoleShape::Square, HoleShape::Slot];

    fn of(h: &Hole) -> HoleShape {
        match h.kind {
            HoleKind::Round => HoleShape::Round,
            HoleKind::Square => HoleShape::Square,
            HoleKind::Slot { .. } => HoleShape::Slot,
        }
    }

    fn name(self) -> &'static str {
        match self {
            HoleShape::Round => "Round",
            HoleShape::Square => "Square",
            HoleShape::Slot => "Slot",
        }
    }
}

impl PadEdit {
    /// The name of the undo step.
    pub fn label(&self) -> &'static str {
        match self {
            PadEdit::Layer(_) => "Change Pad Layer",
            PadEdit::Shape(_) => "Change Pad Shape",
            PadEdit::SizeX(_) | PadEdit::SizeY(_) => "Change Pad Size",
            PadEdit::Radius(_) => "Change Pad Corner Radius",
            PadEdit::Rotation(_) => "Rotate Pad",
            PadEdit::Hole(_) => "Change Pad Hole Size",
            PadEdit::HoleShape(_) => "Change Pad Hole Shape",
            PadEdit::SlotLength(_) => "Change Pad Slot Length",
            PadEdit::SlotRotation(_) => "Change Pad Slot Rotation",
            PadEdit::Plated(_) => "Change Pad Plating",
        }
    }

    /// Makes the change in `p`. A field the pad does not have stays as it is.
    pub fn apply(self, p: &mut Pad) {
        match self {
            PadEdit::Layer(to) => set_layer(p, to),
            PadEdit::Hole(d) => {
                if let Some(h) = &mut p.hole {
                    h.diameter = d;
                }
            }
            PadEdit::Rotation(a) => p.rotation = tr_model::units::norm_deg(a),
            PadEdit::HoleShape(s) => set_hole_shape(p, s),
            PadEdit::SlotLength(v) => {
                if let Some(HoleKind::Slot { length, .. }) = p.hole.as_mut().map(|h| &mut h.kind) {
                    *length = v;
                }
            }
            PadEdit::SlotRotation(a) => {
                if let Some(HoleKind::Slot { rotation, .. }) = p.hole.as_mut().map(|h| &mut h.kind)
                {
                    *rotation = tr_model::units::norm_deg(a);
                }
            }
            PadEdit::Plated(on) => {
                if let Some(h) = &mut p.hole {
                    h.plated = on;
                }
            }
            _ => each_shape(p, |kind, x, y| match self {
                PadEdit::Shape(k) => *kind = k,
                PadEdit::SizeX(v) => *x = v,
                PadEdit::SizeY(v) => *y = v,
                PadEdit::Radius(v) => {
                    if let PadShapeKind::RoundedRect { radius_pct } = kind {
                        *radius_pct = v;
                    }
                }
                _ => {}
            }),
        }
    }
}

fn each_shape(p: &mut Pad, f: impl Fn(&mut PadShapeKind, &mut Coord, &mut Coord)) {
    let shapes: Vec<&mut PadShape> = match &mut p.stack {
        PadStack::Smd { shape, .. } => vec![shape],
        PadStack::Through {
            top, mid, bottom, ..
        } => vec![top, mid, bottom],
    };
    for s in shapes {
        if let PadShape::Simple {
            kind,
            size_x,
            size_y,
            ..
        } = s
        {
            f(kind, size_x, size_y);
        }
    }
}

/// A new slot is twice as long as it is wide and lies along the longer side of its pad.
fn set_hole_shape(p: &mut Pad, to: HoleShape) {
    let along_y = plain_shape(p).is_some_and(|(_, x, y)| y > x);
    let Some(h) = p.hole.as_mut().filter(|h| HoleShape::of(h) != to) else {
        return;
    };
    h.kind = match to {
        HoleShape::Round => HoleKind::Round,
        HoleShape::Square => HoleKind::Square,
        HoleShape::Slot => HoleKind::Slot {
            length: h.diameter.saturating_mul(2),
            rotation: if along_y { 90.0 } else { 0.0 },
        },
    };
}

fn set_layer(p: &mut Pad, to: Option<Layer>) {
    let shape = match (&mut p.stack, to) {
        (PadStack::Smd { layer, .. }, Some(l)) => {
            *layer = l;
            return;
        }
        (PadStack::Through { .. }, None) => return,
        (PadStack::Smd { shape, .. }, None) => shape.clone(),
        (PadStack::Through { top, .. }, Some(_)) => top.clone(),
    };
    match to {
        Some(layer) => {
            p.stack = PadStack::Smd { layer, shape };
            p.hole = None;
        }
        None => {
            let side = match &shape {
                PadShape::Simple { size_x, size_y, .. } => *size_x.min(size_y),
                PadShape::Custom { .. } => 0,
            };
            let usual = mil(NEW_HOLE_MIL);
            let d = if side > usual { usual } else { side / 2 };
            p.hole = Some(Hole::round(crate::route::file_len(d), true));
            p.stack = PadStack::Through {
                top: shape.clone(),
                mid: shape.clone(),
                bottom: shape,
                per_layer: Default::default(),
                remove_unused_inner: false,
            };
        }
    }
    // a surface pad has paste, a pad with a hole has none unless a rule says so
    p.paste_mask = Expansion::FromRules;
    p.read_sides = Default::default();
}

/// Makes `edit` in the pads `ids`. An opening closed by a mask rule goes on following the rules.
pub fn edit_pads(b: &mut BoardBuilder, ids: &[PadId], edit: PadEdit) {
    let mut by_rule = false;
    for id in ids {
        let ruled = b.board().rule_tented_pads().contains(id);
        if let Some(p) = b.pad_mut(*id) {
            edit.apply(p);
            if ruled {
                p.solder_mask = Expansion::FromRules;
                by_rule = true;
            }
        }
    }
    if by_rule {
        b.refresh_rule_tenting();
    }
}

/// The shape a pad has on all its layers, if the rows can edit it: kind and size.
fn plain_shape(p: &Pad) -> Option<(PadShapeKind, Coord, Coord)> {
    let shape = match &p.stack {
        PadStack::Smd { shape, .. } => shape,
        PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => (top == mid && top == bottom && per_layer.is_empty()).then_some(top)?,
    };
    match shape {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            ..
        } if !matches!(kind, PadShapeKind::Chamfered { .. }) => Some((*kind, *size_x, *size_y)),
        _ => None,
    }
}

fn layer_of(p: &Pad) -> Option<Layer> {
    match p.stack {
        PadStack::Smd { layer, .. } => Some(layer),
        PadStack::Through { .. } => None,
    }
}

fn layer_name(b: &Board, l: Option<Layer>) -> String {
    b.stackup().layer_name(l.unwrap_or(Layer::MultiLayer))
}

fn shape_name(k: &PadShapeKind) -> &'static str {
    match k {
        PadShapeKind::Round => "Round",
        PadShapeKind::Rect => "Rectangular",
        PadShapeKind::Octagon => "Octagonal",
        PadShapeKind::RoundedRect { .. } => "Rounded Rectangle",
        PadShapeKind::Chamfered { .. } => "Chamfered",
    }
}

fn length_text(v: Coord) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(v));
    format!("{}mm", s.trim_end_matches('0').trim_end_matches('.'))
}

/// The value all of `v` have; `None` = they differ.
fn common<T: PartialEq>(mut v: impl Iterator<Item = T>) -> Option<T> {
    let first = v.next()?;
    v.all(|x| x == first).then_some(first)
}

fn size_in(text: &str) -> Result<Coord, String> {
    propfield::width_reason(text)
}

fn radius_in(text: &str) -> Result<u8, String> {
    let t = text.trim().trim_end_matches('%').trim();
    t.parse::<u8>()
        .ok()
        .filter(|v| *v <= 100)
        .ok_or_else(|| "must be a whole number from 0 to 100".to_string())
}

/// A length row; `None` = the pads differ ("*").
fn length_row(
    ui: &mut egui::Ui,
    key: (&str, u64),
    label: &str,
    cur: Option<Coord>,
    check: impl Fn(Coord) -> Result<Coord, String>,
) -> Option<Coord> {
    ui.label(label);
    let shown = cur.map_or("*".to_string(), length_text);
    let typed = propfield::prop_value(ui, ("pad", key), &shown, label, |t| {
        propfield::unless_star(t, |t| size_in(t).and_then(&check))
    });
    ui.end_row();
    typed.flatten().filter(|v| Some(*v) != cur)
}

fn angle_text(a: f64) -> String {
    let s = format!("{:.3}", tr_model::units::norm_deg(a));
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// An angle row in degrees; `None` = the pads differ ("*").
fn angle_row(ui: &mut egui::Ui, key: (&str, u64), label: &str, cur: Option<f64>) -> Option<f64> {
    ui.label(label);
    let shown = cur.map_or("*".to_string(), angle_text);
    let typed = propfield::prop_value(ui, ("pad", key), &shown, label, |t| {
        propfield::unless_star(t, propfield::angle_reason)
    });
    ui.end_row();
    // the field shows three decimals: the same text again is no change
    let new = typed.flatten().map(|v| (v * 1000.0).round() / 1000.0)?;
    (angle_text(new) != shown).then_some(new)
}

/// The rows Layer, Shape, X Size, Y Size, Corner Radius, Rotation, Hole Size, Hole Shape, those of a slot and Plated of
/// `pads`, inside a grid of two columns. Gives the field that was changed. `key` tells the fields of different pads apart.
pub(crate) fn rows(ui: &mut egui::Ui, board: &Board, key: u64, pads: &[&Pad]) -> Option<PadEdit> {
    let mut out = None;
    let shapes: Option<Vec<_>> = pads.iter().map(|p| plain_shape(p)).collect();
    let layer = common(pads.iter().map(|p| layer_of(p)));
    ui.label("Layer");
    let sided = pads.iter().any(|p| p.mask_sides() != Default::default());
    let bottom = Layer::Copper(board.copper_count().saturating_sub(1));
    ui.add_enabled_ui(shapes.is_some() && !sided, |ui| {
        egui::ComboBox::from_id_salt(("pad_layer", key))
            .selected_text(layer.map_or("*".to_string(), |l| layer_name(board, l)))
            .show_ui(ui, |ui| {
                for l in [None, Some(Layer::Copper(0)), Some(bottom)] {
                    let on = layer == Some(l);
                    if ui.selectable_label(on, layer_name(board, l)).clicked() && !on {
                        out = Some(PadEdit::Layer(l));
                    }
                }
            });
    })
    .response
    .on_disabled_hover_text(if shapes.is_some() {
        "The masks of this pad differ between top and bottom, so it stays a through-hole pad."
    } else {
        "This pad has a free shape or other shapes on other layers. They cannot be edited here yet."
    });
    ui.end_row();
    match &shapes {
        Some(shapes) => {
            let kind = common(shapes.iter().map(|s| std::mem::discriminant(&s.0)));
            ui.label("Shape");
            let shown = shapes.first().filter(|_| kind.is_some());
            egui::ComboBox::from_id_salt(("pad_shape", key))
                .selected_text(shown.map_or("*", |s| shape_name(&s.0)))
                .show_ui(ui, |ui| {
                    for k in [
                        PadShapeKind::Round,
                        PadShapeKind::Rect,
                        PadShapeKind::Octagon,
                        PadShapeKind::RoundedRect {
                            radius_pct: CORNER_RADIUS,
                        },
                    ] {
                        let on = kind == Some(std::mem::discriminant(&k));
                        if ui.selectable_label(on, shape_name(&k)).clicked() && !on {
                            out = Some(PadEdit::Shape(k));
                        }
                    }
                });
            ui.end_row();
            let x = common(shapes.iter().map(|s| s.1));
            if let Some(v) = length_row(ui, ("x", key), "X Size", x, Ok) {
                out = Some(PadEdit::SizeX(v));
            }
            let y = common(shapes.iter().map(|s| s.2));
            if let Some(v) = length_row(ui, ("y", key), "Y Size", y, Ok) {
                out = Some(PadEdit::SizeY(v));
            }
            let radii: Option<Vec<u8>> = shapes
                .iter()
                .map(|s| match s.0 {
                    PadShapeKind::RoundedRect { radius_pct } => Some(radius_pct),
                    _ => None,
                })
                .collect();
            if let Some(radii) = radii {
                let cur = common(radii.into_iter());
                ui.label("Corner Radius");
                let shown = cur.map_or("*".to_string(), |v| format!("{v}%"));
                let salt = ("pad", ("r", key));
                let typed = propfield::prop_value(ui, salt, &shown, "Corner Radius", |t| {
                    propfield::unless_star(t, radius_in)
                });
                if let Some(v) = typed.flatten().filter(|v| Some(*v) != cur) {
                    out = Some(PadEdit::Radius(v));
                }
                ui.end_row();
            }
        }
        None => {
            ui.label("Shape");
            ui.label("Free, or by layer")
                .on_hover_text("This shape cannot be edited here yet.");
            ui.end_row();
        }
    }
    let turned = common(pads.iter().map(|p| p.rotation));
    if let Some(a) = angle_row(ui, ("a", key), "Rotation", turned) {
        out = Some(PadEdit::Rotation(a));
    }
    let holes: Option<Vec<Hole>> = pads.iter().map(|p| p.hole).collect();
    if let Some(holes) = holes {
        // a slot is at least as long as it is wide
        let longest = holes.iter().filter_map(|h| match h.kind {
            HoleKind::Slot { length, .. } => Some(length),
            _ => None,
        });
        let longest = longest.min();
        let fits = |v: Coord| match longest {
            Some(l) if v > l => Err(format!(
                "the slot is {} long and cannot be wider",
                length_text(l)
            )),
            _ => Ok(v),
        };
        let d = common(holes.iter().map(|h| h.diameter));
        if let Some(v) = length_row(ui, ("h", key), "Hole Size", d, fits) {
            out = Some(PadEdit::Hole(v));
        }
        let shape = common(holes.iter().map(HoleShape::of));
        ui.label("Hole Shape");
        egui::ComboBox::from_id_salt(("pad_hole_shape", key))
            .selected_text(shape.map_or("*", HoleShape::name))
            .show_ui(ui, |ui| {
                for s in HoleShape::ALL {
                    let on = shape == Some(s);
                    if ui.selectable_label(on, s.name()).clicked() && !on {
                        out = Some(PadEdit::HoleShape(s));
                    }
                }
            });
        ui.end_row();
        if shape == Some(HoleShape::Slot) {
            let slots = holes.iter().filter_map(|h| match h.kind {
                HoleKind::Slot { length, rotation } => Some((length, rotation)),
                _ => None,
            });
            let widest = holes.iter().map(|h| h.diameter).max().unwrap_or(0);
            let long = |v: Coord| {
                if v < widest {
                    Err(format!(
                        "the slot is {} wide and cannot be shorter",
                        length_text(widest)
                    ))
                } else {
                    Ok(v)
                }
            };
            let cur = common(slots.clone().map(|s| s.0));
            if let Some(v) = length_row(ui, ("sl", key), "Slot Length", cur, long) {
                out = Some(PadEdit::SlotLength(v));
            }
            let cur = common(slots.map(|s| s.1));
            if let Some(a) = angle_row(ui, ("sr", key), "Slot Rotation", cur) {
                out = Some(PadEdit::SlotRotation(a));
            }
        }
        let plated = common(holes.iter().map(|h| h.plated));
        let mut on = plated.unwrap_or(false);
        ui.label("");
        let text = if plated.is_some() {
            "Plated"
        } else {
            "Plated *"
        };
        if ui.checkbox(&mut on, text).changed() {
            out = Some(PadEdit::Plated(on));
        }
        ui.end_row();
    }
    out
}

/// The same facts as plain text, for a pad that belongs to a component.
pub(crate) fn read_only_rows(ui: &mut egui::Ui, board: &Board, p: &Pad) {
    let mut row = |label: &str, value: String| {
        ui.label(label);
        ui.label(value);
        ui.end_row();
    };
    row("Layer", layer_name(board, layer_of(p)));
    match plain_shape(p) {
        Some((kind, x, y)) => {
            row("Shape", shape_name(&kind).to_string());
            row(
                "X / Y Size",
                format!("{} / {}", length_text(x), length_text(y)),
            );
        }
        None => row("Shape", "Free, or by layer".to_string()),
    }
    row("Rotation", angle_text(p.rotation));
    if let Some(h) = p.hole {
        let plated = if h.plated { "" } else { ", not plated" };
        row("Hole Size", format!("{}{plated}", length_text(h.diameter)));
        let shape = HoleShape::of(&h).name();
        let slot = match h.kind {
            HoleKind::Slot { length, rotation } => {
                format!(
                    ", {} long at {}°",
                    length_text(length),
                    angle_text(rotation)
                )
            }
            _ => String::new(),
        };
        row("Hole Shape", format!("{shape}{slot}"));
    }
}

/// The pad Place › Pad places on a board or as the first one of an empty footprint: the placement defaults, else a
/// round through-hole pad of 60 / 30 mil. `copper_count` = copper layers of the board.
pub fn default_pad(d: &BoardPlaceDefaults, copper_count: u8) -> Pad {
    let len = |v: Option<Coord>, or: f64| crate::route::file_len(v.unwrap_or(mil(or)));
    let x = len(d.pad_size, 60.0);
    let y = d.pad_size_y.map_or(x, crate::route::file_len);
    let shape = PadShape::Simple {
        kind: d.pad_shape.unwrap_or(PadShapeKind::Round),
        size_x: x,
        size_y: y,
        offset: Point::ORIGIN,
    };
    let hole = len(d.pad_hole, 30.0).min(x.min(y));
    let mut b = BoardBuilder::new(2, mm(1.6));
    let mut hole = Hole::round(hole, !d.pad_unplated);
    hole.kind = match d.pad_hole_kind {
        Some(HoleKind::Slot { length, rotation }) => HoleKind::Slot {
            length: crate::route::file_len(length).max(hole.diameter),
            rotation,
        },
        k => k.unwrap_or(HoleKind::Round),
    };
    let id = b.add_th_pad(None, "", Point::ORIGIN, shape, hole, None);
    let layer = d.pad_side.map(|s| match s {
        Side::Top => Layer::Copper(0),
        Side::Bottom => Layer::Copper(copper_count.saturating_sub(1)),
    });
    if let Some(p) = b.pad_mut(id) {
        p.rotation = d.pad_rotation;
        if layer.is_some() {
            set_layer(p, layer);
        }
    }
    let b = b.build();
    b.pad(id).cloned().expect("the pad was just added")
}

/// The free pad of a footprint that was placed last.
pub fn last_free_pad(b: &Board) -> Option<&Pad> {
    let free = b.pads().iter().filter(|p| p.component.is_none());
    free.max_by_key(|p| tr_model::ObjectId::from(p.id).0)
}

/// The pad the next click of Place › Pad places in the footprint document `doc`: the one Properties changed for it,
/// else one like the last pad, else the default pad.
pub fn next_footprint_pad(d: &BoardPlaceDefaults, doc: &str, b: &Board) -> Pad {
    let last = last_free_pad(b);
    let changed = d.pad_next.as_ref().filter(|(of, _)| of == doc);
    match (last, changed) {
        (Some(_), Some((_, p))) => p.clone(),
        (Some(p), None) => p.clone(),
        (None, _) => default_pad(d, b.copper_count()),
    }
}

/// Keeps a field typed while the placement is paused for every later pad. `next` = the pad as it was shown.
pub fn keep_default(d: &mut BoardPlaceDefaults, next: &Pad, edit: PadEdit) {
    match edit {
        PadEdit::HoleShape(_) | PadEdit::SlotLength(_) | PadEdit::SlotRotation(_) => {
            let mut p = next.clone();
            edit.apply(&mut p);
            d.pad_hole_kind = p.hole.map(|h| h.kind);
        }
        PadEdit::Rotation(a) => d.pad_rotation = tr_model::units::norm_deg(a),
        PadEdit::Layer(l) => {
            d.pad_side = l.map(|l| match l {
                Layer::Copper(0) => Side::Top,
                _ => Side::Bottom,
            })
        }
        PadEdit::Shape(k) => d.pad_shape = Some(k),
        PadEdit::Radius(r) => d.pad_shape = Some(PadShapeKind::RoundedRect { radius_pct: r }),
        PadEdit::SizeX(v) => {
            // the other side was the same until now: it stays at its value
            d.pad_size_y = d.pad_size_y.or(Some(d.pad_size.unwrap_or(mil(60.0))));
            d.pad_size = Some(v);
        }
        PadEdit::SizeY(v) => d.pad_size_y = Some(v),
        PadEdit::Hole(v) => d.pad_hole = Some(v),
        PadEdit::Plated(on) => d.pad_unplated = !on,
    }
}
