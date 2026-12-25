//! Geometry-side object store: every copper object of an `tr_model::Board`
//! as normalized shapes per layer (with cached cores), plus the spatial index
//! kept in sync. Built by [`crate::model::from_model`] and updated per edited
//! object by [`crate::model::sync`]; tests and benches may also fill it
//! directly.

use crate::dist::{core_of, Core};
use crate::index::{LayerId, LayerMask, ObjId, Placement, SpatialIndex};
use crate::pour::PadConnect;
use crate::shape::*;
pub use tr_model::NetId;
use tr_model::{ComponentId, PadId};

/// The pad a piece of pad copper belongs to: the pad itself, or the parent
/// pad of a custom pad shape region ([`crate::model::apply_pad_role`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin {
    pub pad: PadId,
    /// Component of that pad, `None` = free pad. Not [`Obj::comp`]: a shape
    /// region may carry a component of its own.
    pub comp: Option<ComponentId>,
}

impl Pin {
    pub fn of(p: &tr_model::Pad) -> Self {
        Pin {
            pad: p.id,
            comp: p.component,
        }
    }
}

/// What kind of model object a geometry object came from (pour connection
/// styles and rules depend on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pad,
    Via,
    Track,
    Arc,
    Fill,
    Region,
    /// Computed copper of a polygon pour (`Polygon::fill`).
    Pour,
    /// Copper text (strokes / outlines from a [`crate::model::TextGeometry`]
    /// provider; no net).
    Text,
}

/// The shape of an object on a set of copper layers.
#[derive(Clone, Debug)]
pub struct Part {
    pub layers: LayerMask,
    pub shape: Shape,
    pub core: Core,
    /// Non-plated drill on layers without a copper land (DESIGN.md §6b): not
    /// copper (never connects, never anchors a pour), but needs clearance from
    /// all copper including the object's own net.
    pub npth: bool,
    /// The shape is a drill hole, not a land (RefEDA object kind "Hole",
    /// DESIGN.md §6v): every `npth` part, and the plated barrel of a pad / via
    /// on a layer without a land. Hole parts take the per object-kind "Hole"
    /// clearance ([`crate::drc::ClearanceRule::required_hole`]) and never
    /// connect to or anchor a pour – a pour of the hole's own net keeps clear
    /// of it.
    pub hole: bool,
}

impl Part {
    pub fn new(layers: LayerMask, shape: Shape) -> Self {
        let core = core_of(&shape, DEFAULT_CHORD_TOL);
        Part {
            layers,
            shape,
            core,
            npth: false,
            hole: false,
        }
    }
    /// Non-plated hole part (see [`Part::npth`]).
    pub fn npth(layers: LayerMask, shape: Shape) -> Self {
        Part {
            npth: true,
            hole: true,
            ..Part::new(layers, shape)
        }
    }
    /// Plated barrel on a layer without a land (see [`Part::hole`]).
    pub fn barrel(layers: LayerMask, shape: Shape) -> Self {
        Part {
            hole: true,
            ..Part::new(layers, shape)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Obj {
    pub id: ObjId,
    pub kind: Kind,
    /// `None` = no net (clears against everything, including other no-net objects).
    pub net: Option<NetId>,
    /// Per-object clearance override (pad clearance), `None` = rules.
    pub clearance: Option<Coord>,
    /// Per-object pour connection override (pad connect style), `None` = pour settings / rules.
    pub connect: Option<PadConnect>,
    /// What that override says beyond its mode: spoke angle, Conductors Auto, width of a closed gap.
    pub connect_detail: tr_model::ConnectDetail,
    /// Its relief conductors where they were moved by hand; empty = not moved.
    pub conductor_points: Vec<tr_model::ConductorPoint>,
    /// Overrides for single layers; read where `connect` is `None` ([`Obj::connect_on`]).
    pub layer_connects: std::collections::BTreeMap<LayerId, (PadConnect, tr_model::ConnectDetail)>,
    /// Owning component (raw `ComponentId`), for component-scoped rules.
    pub comp: Option<u64>,
    /// The pad this copper is part of (pads and custom pad shape regions);
    /// `None` for every other object. [`obj_shorts`] reads it when a net is
    /// missing.
    pub pin: Option<Pin>,
    /// Surface-mount pad (no drill): `IsSMDPad` rules and the SMD pour connect style.
    pub smd: bool,
    /// Pad rotation in degrees, board frame (component rotation included);
    /// 0 for every other kind. Only the relief spoke frame reads it
    /// ([`crate::pour::SpokeFrame::Pad`]) – a round pad's rotation is not in
    /// its shape.
    pub rot_deg: f64,
    /// Anchor (pad position) of a custom pad shape region (tr-model
    /// `Region::pad`); `None` for every other object. Only the relief spoke
    /// origin reads it ([`crate::pour::SpokeOrigin::Anchor`], probe P5).
    pub anchor: Option<Pt>,
    /// Shapes with disjoint layer masks.
    pub parts: Vec<Part>,
}

impl Obj {
    /// The object's own pour connection on `layer` and what it says beyond the mode.
    pub fn connect_on(&self, layer: LayerId) -> (Option<PadConnect>, tr_model::ConnectDetail) {
        match self.layer_connects.get(&layer) {
            Some((c, detail)) if self.connect.is_none() => (Some(*c), *detail),
            _ => (self.connect, self.connect_detail),
        }
    }
    /// Object with one shape on `layers`.
    pub fn single(
        id: ObjId,
        kind: Kind,
        layers: LayerMask,
        net: Option<NetId>,
        shape: Shape,
    ) -> Self {
        Obj {
            id,
            kind,
            net,
            clearance: None,
            connect: None,
            connect_detail: Default::default(),
            conductor_points: Vec::new(),
            layer_connects: Default::default(),
            comp: None,
            pin: None,
            smd: false,
            rot_deg: 0.0,
            anchor: None,
            parts: vec![Part::new(layers, shape)],
        }
    }
    pub fn layers(&self) -> LayerMask {
        LayerMask(self.parts.iter().fold(0, |a, p| a | p.layers.0))
    }
    pub fn part_on(&self, l: LayerId) -> Option<&Part> {
        self.parts.iter().find(|p| p.layers.has(l))
    }
    pub fn placement(&self) -> Placement {
        Placement(
            self.parts
                .iter()
                .map(|p| (p.layers, p.core.bbox()))
                .collect(),
        )
    }
    pub fn bbox(&self) -> BBox {
        self.parts
            .iter()
            .map(|p| p.core.bbox())
            .reduce(|a, b| a.union(b))
            .expect("object without parts")
    }
    /// Light copy with no net and no parts, for rule look-ups that must treat
    /// the object as "no net" (non-plated holes need clearance from their own net).
    pub fn rule_view_no_net(&self) -> Obj {
        Obj {
            id: self.id,
            kind: self.kind,
            net: None,
            clearance: self.clearance,
            connect: None,
            connect_detail: Default::default(),
            conductor_points: Vec::new(),
            layer_connects: Default::default(),
            comp: self.comp,
            pin: self.pin,
            smd: self.smd,
            rot_deg: self.rot_deg,
            anchor: self.anchor,
            parts: Vec::new(),
        }
    }
    /// The object moved by (dx, dy): every part's shape (cores rebuilt) and
    /// the anchor; everything else unchanged.
    pub fn translated(&self, dx: Coord, dy: Coord) -> Obj {
        let parts = self
            .parts
            .iter()
            .map(|p| Part {
                npth: p.npth,
                hole: p.hole,
                ..Part::new(p.layers, translate(&p.shape, dx, dy))
            })
            .collect();
        Obj {
            anchor: self.anchor.map(|a| Pt::new(a.x + dx, a.y + dy)),
            parts,
            ..self.clone()
        }
    }
    /// Shape on the first layer (single-part objects).
    pub fn shape(&self) -> &Shape {
        &self.parts[0].shape
    }
}

/// Is a touching pair a short circuit? Two different nets; or (probe T1e,
/// RefEDA R20261106T0407: "Short-Circuit Text – Via") a copper text – which
/// has no net – touching copper of any net. `ta` / `tb`: the object is a
/// [`Kind::Text`]. Two no-net objects never short by their nets; surface-mount
/// pads with a missing net have their own rule in [`ShortKey::shorts`].
#[inline]
pub fn shorts(na: Option<NetId>, ta: bool, nb: Option<NetId>, tb: bool) -> bool {
    match (na, nb) {
        (Some(p), Some(q)) => p != q,
        (None, Some(_)) => ta,
        (Some(_), None) => tb,
        (None, None) => false,
    }
}

/// What [`obj_shorts`] reads of an object, for callers that test many pairs
/// and look the objects up once.
#[derive(Clone, Copy, Debug)]
pub struct ShortKey {
    net: Option<NetId>,
    text: bool,
    /// Surface-mount pads only: drilled pads without a net are not measured.
    pin: Option<Pin>,
}

impl ShortKey {
    pub fn of(o: &Obj) -> Self {
        ShortKey {
            net: o.net,
            text: o.kind == Kind::Text,
            pin: o.pin.filter(|_| o.smd),
        }
    }
    /// Is a touching pair a short circuit? [`shorts`], and for two
    /// surface-mount pads with a missing net the measured rule (Q-285): both
    /// without a net short when their owners differ (two components, or a
    /// component and a free pad) – two pads of one component do not, whatever
    /// their names, nor do two free pads; a pad with a net shorts any other
    /// pad without one. The copper of one pad never shorts itself here.
    #[inline]
    pub fn shorts(&self, o: &ShortKey) -> bool {
        match (self.pin, o.pin) {
            (Some(a), Some(b)) if self.net.is_none() && o.net.is_none() => a.comp != b.comp,
            (Some(a), Some(b)) if self.net.is_none() || o.net.is_none() => a.pad != b.pad,
            _ => shorts(self.net, self.text, o.net, o.text),
        }
    }
}

/// [`ShortKey::shorts`] of two objects: the one short predicate of the fresh
/// connectivity, the online graph and the clearance shortcut of the check.
#[inline]
pub fn obj_shorts(a: &Obj, b: &Obj) -> bool {
    ShortKey::of(a).shorts(&ShortKey::of(b))
}

/// `net` values equal and not "no net".
#[inline]
pub fn same_net(a: Option<NetId>, b: Option<NetId>) -> bool {
    a.is_some() && a == b
}

/// Store with cached cores and the spatial index kept in sync. Slots are
/// indexed by the model's object id (ids are dense per board); computed plane
/// pieces ([`crate::plane`], ids ≥ [`crate::plane::PLANE_BASE`]) live in a map.
pub struct GeomBoard {
    pub n_layers: u8,
    pub outline: BBox,
    objs: Vec<Option<Box<Obj>>>,
    planes: std::collections::BTreeMap<ObjId, Box<Obj>>,
    pub index: SpatialIndex,
    /// Glyph geometry of copper texts (`None` = texts are not copper here;
    /// see [`crate::model::from_model_with_text`]). [`crate::model::sync`]
    /// uses it for text edits.
    pub text: Option<std::sync::Arc<dyn crate::model::TextGeometry>>,
}

impl GeomBoard {
    pub fn new(n_layers: u8, outline: BBox, objs: Vec<Obj>) -> Self {
        let mut v: Vec<Option<Box<Obj>>> = Vec::new();
        let mut pl = std::collections::BTreeMap::new();
        for o in objs {
            if crate::plane::is_plane_id(o.id) {
                pl.insert(o.id, Box::new(o));
                continue;
            }
            let i = o.id as usize;
            if v.len() <= i {
                v.resize_with(i + 1, || None);
            }
            v[i] = Some(Box::new(o));
        }
        let index = SpatialIndex::bulk(
            n_layers,
            v.iter()
                .flatten()
                .chain(pl.values())
                .map(|o| (o.id, o.placement())),
        );
        Self {
            n_layers,
            outline,
            objs: v,
            planes: pl,
            index,
            text: None,
        }
    }

    #[inline]
    pub fn get(&self, id: ObjId) -> Option<&Obj> {
        if crate::plane::is_plane_id(id) {
            return self.planes.get(&id).map(|o| &**o);
        }
        self.objs.get(id as usize).and_then(|o| o.as_deref())
    }

    #[inline]
    fn get_mut(&mut self, id: ObjId) -> Option<&mut Box<Obj>> {
        if crate::plane::is_plane_id(id) {
            return self.planes.get_mut(&id);
        }
        self.objs.get_mut(id as usize).and_then(|o| o.as_mut())
    }

    /// Core of `id` on `layer` (panics if the object has no copper there).
    #[inline]
    pub fn core(&self, id: ObjId, layer: LayerId) -> &Core {
        &self
            .get(id)
            .and_then(|o| o.part_on(layer))
            .expect("object part on layer")
            .core
    }

    /// Insert or replace an object; returns (old bbox, new bbox).
    pub fn upsert(&mut self, o: Obj) -> (Option<BBox>, BBox) {
        let nb = o.bbox();
        self.index.update(o.id, o.placement());
        if crate::plane::is_plane_id(o.id) {
            let old = self.planes.insert(o.id, Box::new(o)).map(|x| x.bbox());
            return (old, nb);
        }
        let i = o.id as usize;
        if self.objs.len() <= i {
            self.objs.resize_with(i + 1, || None);
        }
        let old = self.objs[i].as_ref().map(|x| x.bbox());
        self.objs[i] = Some(Box::new(o));
        (old, nb)
    }

    /// Replace some chunks (pour tiles) of a single-part polygon object whose
    /// core is a chunked area ([`crate::dist::Core::area_chunked`]): its
    /// shape and core keep the same flat ring order, only the changed
    /// chunks' edge grids are rebuilt, the index entry is updated. `false`
    /// (nothing changed) if the object is missing, not chunked, or would be
    /// left without rings – the caller rebuilds it then.
    pub fn splice_area(&mut self, id: ObjId, changes: Vec<(usize, Vec<Vec<Pt>>)>) -> bool {
        let Some(o) = self.get_mut(id) else {
            return false;
        };
        if o.parts.len() != 1 {
            return false;
        }
        let part = &mut o.parts[0];
        let Some(ranges) = part.core.chunk_ranges() else {
            return false;
        };
        if !matches!(part.shape, Shape::Polygon(_))
            || changes.iter().any(|(k, _)| *k >= ranges.len())
        {
            return false;
        }
        let mut sorted = changes.clone();
        if !part.core.splice_chunks(changes) {
            return false;
        }
        let Shape::Polygon(poly) = &mut part.shape else {
            unreachable!()
        };
        let mut flat = Vec::with_capacity(poly.holes.len() + 1);
        flat.push(std::mem::take(&mut poly.outer));
        flat.append(&mut poly.holes);
        sorted.sort_by_key(|c| std::cmp::Reverse(c.0));
        for (k, new) in sorted {
            let (r0, n) = ranges[k];
            flat.splice(r0..r0 + n, new);
        }
        let mut it = flat.into_iter();
        poly.outer = it.next().expect("rings left");
        poly.holes = it.collect();
        let p = o.placement();
        self.index.update(id, p);
        true
    }

    /// Take the objects `gone` out and put `new` in (no plane pieces). The index of a layer that loses or gets one is
    /// built again as [`GeomBoard::new`] builds it, the others stay: every query answers in the order of a new board.
    pub(crate) fn exchange(&mut self, gone: impl Iterator<Item = ObjId>, new: Vec<Obj>) {
        let mut changed = LayerMask(0);
        for id in gone {
            let slot = self.objs.get_mut(id as usize);
            if let Some(o) = slot.and_then(Option::take) {
                changed.0 |= o.placement().mask().0;
                self.index.forget(id);
            }
        }
        for o in new {
            let (i, p) = (o.id as usize, o.placement());
            changed.0 |= p.mask().0;
            self.index.note(o.id, p);
            if self.objs.len() <= i {
                self.objs.resize_with(i + 1, || None);
            }
            self.objs[i] = Some(Box::new(o));
        }
        let all = self.objs.iter().flatten().chain(self.planes.values());
        let parts = all.flat_map(|o| o.parts.iter().map(|p| (o.id, p.layers, p.core.bbox())));
        self.index.rebuild_layers(changed, parts);
    }

    /// Remove an object; returns its bbox.
    pub fn remove(&mut self, id: ObjId) -> Option<BBox> {
        let o = if crate::plane::is_plane_id(id) {
            self.planes.remove(&id)?
        } else {
            self.objs.get_mut(id as usize)?.take()?
        };
        self.index.remove(id);
        Some(o.bbox())
    }

    /// Replace the shape of a single-part object (keeps layers); updates the
    /// core cache and the index. Returns the old bbox.
    pub fn set_shape(&mut self, id: ObjId, shape: Shape) -> BBox {
        let o = self.get_mut(id).expect("object");
        let old = o.bbox();
        let layers = o.parts[0].layers;
        o.parts = vec![Part::new(layers, shape)];
        let p = o.placement();
        self.index.update(id, p);
        old
    }

    /// All objects: model objects by id, then plane pieces by id.
    pub fn iter(&self) -> impl Iterator<Item = &Obj> {
        self.objs
            .iter()
            .flatten()
            .map(|b| &**b)
            .chain(self.planes.values().map(|b| &**b))
    }

    /// Plane piece objects ([`crate::plane`]).
    pub fn plane_objs(&self) -> impl Iterator<Item = &Obj> {
        self.planes.values().map(|b| &**b)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
}

/// Translate a shape by (dx, dy).
pub fn translate(s: &Shape, dx: Coord, dy: Coord) -> Shape {
    let m = |p: Pt| Pt::new(p.x.saturating_add(dx), p.y.saturating_add(dy));
    match s {
        Shape::Circle { c, r } => Shape::Circle { c: m(*c), r: *r },
        Shape::Capsule { a, b, hw } => Shape::Capsule {
            a: m(*a),
            b: m(*b),
            hw: *hw,
        },
        Shape::Arc {
            c,
            radius,
            start_deg,
            sweep_deg,
            hw,
        } => Shape::Arc {
            c: m(*c),
            radius: *radius,
            start_deg: *start_deg,
            sweep_deg: *sweep_deg,
            hw: *hw,
        },
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner,
        } => Shape::Rect {
            c: m(*c),
            hx: *hx,
            hy: *hy,
            rot_deg: *rot_deg,
            corner: *corner,
        },
        Shape::Octagon { c, hx, hy, rot_deg } => Shape::Octagon {
            c: m(*c),
            hx: *hx,
            hy: *hy,
            rot_deg: *rot_deg,
        },
        Shape::Polygon(p) => Shape::Polygon(Poly {
            outer: p.outer.iter().map(|q| m(*q)).collect(),
            holes: p
                .holes
                .iter()
                .map(|h| h.iter().map(|q| m(*q)).collect())
                .collect(),
        }),
    }
}
