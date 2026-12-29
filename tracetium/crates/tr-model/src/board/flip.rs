//! Flip to the other side of the board: a component with everything it owns, or a free object.

use super::*;
use crate::units::{mirrored_arc, norm_deg};

/// The vertical line an object is mirrored about, and where its layers go.
struct Mirror {
    axis_x: Coord,
    /// Copper layers of the board.
    copper: u8,
    /// The mechanical layers of the two sides that belong together: what lies on one goes to the other.
    pairs: Vec<(u16, u16)>,
}

impl Mirror {
    fn of(b: &Board, axis_x: Coord) -> Self {
        Self {
            axis_x,
            copper: b.copper_count(),
            pairs: b.stackup().mechanical_pairs.clone(),
        }
    }

    fn point(&self, p: Point) -> Point {
        p.mirrored_x(self.axis_x)
    }

    fn layer(&self, l: Layer) -> Layer {
        let Layer::Mechanical(k) = l else {
            return l.flipped(self.copper);
        };
        let partner = self.pairs.iter().find_map(|&(a, b)| match k {
            _ if a == k => Some(b),
            _ if b == k => Some(a),
            _ => None,
        });
        partner.map_or(l, Layer::Mechanical)
    }
}

impl Board {
    /// The solder mask set for a pad of this board: an opening the mask rule closes is "from the rules".
    pub fn own_solder_mask(&self, p: &Pad) -> Expansion {
        if p.solder_mask == Expansion::None && self.rule_tented_pads.contains(&p.id) {
            Expansion::FromRules
        } else {
            p.solder_mask
        }
    }

    /// [`Board::component_parts`] to be copied or compared: each pad with [`Board::own_solder_mask`], since a copy does
    /// not know what closed the opening. [`BoardBuilder::retent_component_by_rule`] asks the rule again.
    pub fn own_component_parts(&self, c: ComponentId) -> ComponentParts {
        let mut parts = self.component_parts(c);
        for p in &mut parts.pads {
            p.solder_mask = self.own_solder_mask(p);
        }
        parts
    }
}

impl BoardBuilder {
    /// Flip a component to the other board side (RefEDA `L`): everything it owns is mirrored in X about the vertical
    /// line through `axis_x` and moved to the opposite layer (copper top ↔ bottom, overlay / paste / mask sides,
    /// a mechanical layer of a pair of `Stackup::mechanical_pairs` ↔ its partner – tracks, arcs, fills, regions,
    /// texts and 3D bodies; through-hole stacks swap top / bottom), texts toggle `mirrored`, angles become their mirror
    /// images, the component's side flips and its rotation becomes `180 − rotation` (RefEDA's own flip; see
    /// [`Component::rotation`], since 0.13.1 – was `360 − rotation`); 3D bodies are turned over
    /// (`rotation[2] + 180°`, see [`ComponentBody`], since 0.13.1); an extruded body only mirrors its outline and
    /// keeps `rotation` ([`ComponentBody::extruded_origin`], Q-319).
    /// Flipping twice restores every value; pad-only custom shapes go along (Q-289). Since 0.11.0 (additive).
    pub fn flip_component(&mut self, id: ComponentId, axis_x: Coord) -> bool {
        if self.b.kind_of(id) != Some(ObjKind::Component) {
            return false;
        }
        let m = Mirror::of(&self.b, axis_x);
        macro_rules! owned {
            ($store:ident) => {
                self.b
                    .$store
                    .iter()
                    .filter(|o| o.component == Some(id))
                    .map(|o| o.id)
                    .collect::<Vec<_>>()
            };
        }
        if let Some(x) = self.component_mut(id) {
            x.position = m.point(x.position);
            // RefEDA stores a flipped part as 180° − θ (its own flip, oracle R20261103T0108: 180→0, 0→180, 90→90,
            // 270→270): bottom placement = T · Rz(θ) · MirrorY (see `Component::rotation`). Was 360° − θ before 0.13.1.
            x.rotation = norm_deg(180.0 - x.rotation);
            x.side = x.side.flip();
        }
        for i in owned!(pads) {
            self.flip_pad(i, &m);
        }
        for i in owned!(tracks) {
            self.flip_track(i, &m);
        }
        for i in owned!(arcs) {
            self.flip_arc(i, &m);
        }
        for i in owned!(fills) {
            self.flip_fill(i, &m);
        }
        for i in self.part_regions(id) {
            self.flip_region(i, &m);
        }
        for i in owned!(texts) {
            self.flip_text(i, &m);
        }
        for i in owned!(bodies) {
            self.flip_body(i, &m);
        }
        for i in owned!(vias) {
            self.flip_via(i, &m);
        }
        true
    }

    /// Flip one selected object about the vertical line through `axis_x`: a component as a whole
    /// ([`Self::flip_component`]), a free pad, via, track, arc, fill, region or text alone. `false` for anything else,
    /// a part of a component or of a pad too. Flipping twice restores every value.
    pub fn flip_object(&mut self, id: ObjectId, axis_x: Coord) -> bool {
        let m = Mirror::of(&self.b, axis_x);
        macro_rules! free {
            ($store:ident, $id:expr, $flip:ident) => {{
                let i = $id;
                let free = self.b.$store.get(i).is_some_and(|x| x.component.is_none());
                if free {
                    self.$flip(i, &m);
                }
                free
            }};
        }
        match self.b.kind_of(id) {
            Some(ObjKind::Component) => self.flip_component(ComponentId(id.0), axis_x),
            Some(ObjKind::Pad) => free!(pads, PadId(id.0), flip_pad),
            Some(ObjKind::Via) => free!(vias, ViaId(id.0), flip_via),
            Some(ObjKind::Track) => free!(tracks, TrackId(id.0), flip_track),
            Some(ObjKind::Arc) => free!(arcs, ArcId(id.0), flip_arc),
            Some(ObjKind::Fill) => free!(fills, FillId(id.0), flip_fill),
            Some(ObjKind::Text) => free!(texts, TextId(id.0), flip_text),
            Some(ObjKind::Region) => {
                let i = RegionId(id.0);
                let of_pad = self.b.region(i).is_none_or(|r| r.pad.is_some());
                !of_pad && free!(regions, i, flip_region)
            }
            _ => false,
        }
    }

    fn flip_pad(&mut self, i: PadId, m: &Mirror) {
        let n = m.copper;
        if let Some(x) = self.pad_mut(i) {
            x.position = m.point(x.position);
            // world = T · R(θ) · local; its mirror image is T' · R(−θ) · Mx · local = T' · R(180° − θ) · My · local.
            // RefEDA stores the second form (its own flip: pad 270° → 270°, i.e. 180° − θ; oracle R20261103T0108),
            // so the pad-local frame is mirrored in Y (offset lands, chamfered corners, custom shapes, hole offset /
            // slot angle – LGEO #21; 0.13.1, was R(−θ) · Mx – the same world geometry).
            x.rotation = norm_deg(180.0 - x.rotation);
            x.read_sides = x.read_sides.flipped();
            if let Some(h) = x.hole.as_mut() {
                h.offset.y = -h.offset.y;
                if let HoleKind::Slot { rotation, .. } = &mut h.kind {
                    *rotation = norm_deg(-*rotation);
                }
            }
            let own = &mut x.layer_connects;
            std::mem::swap(&mut own.top, &mut own.bottom);
            own.inner = std::mem::take(&mut own.inner)
                .into_iter()
                .map(|(k, v)| (n.saturating_sub(1).saturating_sub(k), v))
                .collect();
            match &mut x.stack {
                PadStack::Smd { layer, shape } => {
                    *layer = layer.flipped(n);
                    mirror_pad_local_y(shape);
                }
                PadStack::Through {
                    top,
                    mid,
                    bottom,
                    per_layer,
                    ..
                } => {
                    for s in [&mut *top, &mut *mid, &mut *bottom] {
                        mirror_pad_local_y(s);
                    }
                    for s in per_layer.values_mut() {
                        mirror_pad_local_y(s);
                    }
                    std::mem::swap(top, bottom);
                    if n > 0 {
                        *per_layer = std::mem::take(per_layer)
                            .into_iter()
                            .map(|(k, v)| (n - 1 - k.min(n - 1), v))
                            .collect();
                    }
                }
            }
        }
        self.retent_by_rule(i);
    }

    /// A "from rule" pad that went to another layer takes the tenting the rule gives it there (what a file reader
    /// gives the pad when the saved file is read again): one pad of [`Self::refresh_rule_tenting`]. A pad with a mask
    /// of its own keeps it.
    pub fn retent_by_rule(&mut self, i: PadId) {
        let Some(p) = self.b.pads.get(i) else {
            return;
        };
        let was = self.b.rule_tented_pads.contains(&i);
        let by_rule =
            p.solder_mask == Expansion::FromRules || p.solder_mask == Expansion::None && was;
        let tented = self.b.pad_tented_by_rule(p);
        if !by_rule || tented == was {
            return;
        }
        if let Some(p) = self.b.pads.get_mut(i) {
            p.solder_mask = if tented {
                Expansion::None
            } else {
                Expansion::FromRules
            };
        }
        if tented {
            self.b.rule_tented_pads.insert(i);
        } else {
            self.b.rule_tented_pads.remove(&i);
        }
    }

    /// [`Self::retent_by_rule`] for every pad of a component that was added or copied.
    pub fn retent_component_by_rule(&mut self, c: ComponentId) {
        let pads: Vec<PadId> = self.b.pads_of(c).map(|p| p.id).collect();
        for p in pads {
            self.retent_by_rule(p);
        }
    }

    fn flip_track(&mut self, i: TrackId, m: &Mirror) {
        if let Some(x) = self.track_mut(i) {
            x.start = m.point(x.start);
            x.end = m.point(x.end);
            x.layer = m.layer(x.layer);
        }
    }

    fn flip_arc(&mut self, i: ArcId, m: &Mirror) {
        if let Some(x) = self.arc_mut(i) {
            x.center = m.point(x.center);
            (x.start_angle, x.end_angle) = mirrored_arc(x.start_angle, x.end_angle);
            x.layer = m.layer(x.layer);
        }
    }

    fn flip_fill(&mut self, i: FillId, m: &Mirror) {
        if let Some(x) = self.fill_mut(i) {
            let mid = Point::new(
                (x.corner1.x + x.corner2.x) / 2,
                (x.corner1.y + x.corner2.y) / 2,
            );
            let to = m.point(mid);
            x.corner1 = to + (x.corner1 - mid);
            x.corner2 = to + (x.corner2 - mid);
            x.rotation = norm_deg(-x.rotation);
            x.layer = m.layer(x.layer);
        }
    }

    fn flip_region(&mut self, i: RegionId, m: &Mirror) {
        if let Some(x) = self.region_mut(i) {
            x.shape = Shape {
                outer: x.shape.outer.mirrored_x(m.axis_x),
                holes: x
                    .shape
                    .holes
                    .iter()
                    .map(|h| h.mirrored_x(m.axis_x))
                    .collect(),
            };
            x.layer = m.layer(x.layer);
        }
    }

    fn flip_text(&mut self, i: TextId, m: &Mirror) {
        if let Some(x) = self.text_mut(i) {
            x.position = m.point(x.position);
            x.rotation = norm_deg(-x.rotation);
            x.mirrored = !x.mirrored;
            x.layer = m.layer(x.layer);
        }
    }

    fn flip_body(&mut self, i: BodyId, m: &Mirror) {
        if let Some(x) = self.body_mut(i) {
            let extruded = x.model == crate::BodyModel::Extruded;
            x.position = m.point(x.position);
            // A 3D body is turned over, not mirrored: the flipped body is the half turn of the unflipped one about
            // the line x = axis in the board mid-plane. With the bottom convention S = Rx(180°) (see
            // `ComponentBody`) and Rx(180°)·Ry(180°) = Rz(180°) that is rotation[2] + 180° in both directions,
            // tilt angles unchanged (L3D 8; 0.13.1 – was 360° − r, which left the body turned 180° on its pads).
            // An extruded body is no model: its outline is mirrored, ROTZ stays and the origin is the centre of
            // the mirrored outline's box (RefEDA session Item 6i, Q-319).
            if !extruded {
                x.rotation[2] = norm_deg(x.rotation[2] + 180.0);
            }
            x.outline = x.outline.mirrored_x(m.axis_x);
            if let Some(o) = x.extruded_origin() {
                x.position = o;
            }
            x.side = x.side.flip();
            x.layer = m.layer(x.layer);
        }
    }

    /// A mirrored place, the span and the per-layer lands counted from the other side.
    fn flip_via(&mut self, i: ViaId, m: &Mirror) {
        let n = m.copper;
        if let Some(x) = self.via_mut(i) {
            x.position = m.point(x.position);
            if n > 0 {
                let f = |k: u8| n - 1 - k.min(n - 1);
                let (a, b) = (f(x.to), f(x.from));
                x.from = a;
                x.to = b;
                x.per_layer = std::mem::take(&mut x.per_layer)
                    .into_iter()
                    .map(|(k, v)| (f(k), v))
                    .collect();
            }
            // a manual mask opening goes over with the via; a "from rule" via keeps what the rules give each side
            if x.solder_mask != Expansion::FromRules {
                std::mem::swap(&mut x.tented_top, &mut x.tented_bottom);
            }
        }
    }
}
