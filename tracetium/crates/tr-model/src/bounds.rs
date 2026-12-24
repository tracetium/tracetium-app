//! Places and sizes of a damaged file (QUEUE Q-434). Lengths are `i64`, and a reader hands out whatever number the
//! file holds; adding a size to a place near the end of `i64` overflows, and the polygon engine (`tr_geom::boolean`)
//! reaches 1.07 m from the origin only. A consumer that computes with a whole board asks for [`Board::bounded`]
//! first: what is beyond [`LIMIT`] or [`REACH`] is left out of the copy and named, and the rest can be summed,
//! doubled and grown by a rule limit.

use crate::board::{Board, ObjKind};
use crate::ids::*;
use crate::pcb::*;
use crate::rules::{Range3, RuleKind};
use crate::shape::Contour;
use crate::units::{from_refeda, Coord, Point, Rect};
use crate::{HasId, StackEntry};
use serde::ser::{self, Serialize};
use std::borrow::Cow;

/// The largest place or size used: all a PcbDoc can store (32 bits of 1e-4 mil, 5.45 m).
pub const LIMIT: Coord = from_refeda(1 << 31);

/// How far from the origin an object may reach (0.95 m): grown by [`GAP`] it still lies inside the polygon engine. The
/// centre of a flat arc may lie outside: only its copper counts.
pub const REACH: Coord = 950 * crate::units::UNITS_PER_MM;

/// The largest distance a rule may keep between objects (0.1 m).
const GAP: Coord = 100 * crate::units::UNITS_PER_MM;

/// Is every length in `v` within ±[`LIMIT`] and every angle or factor a finite number? Looks at every `i64` and
/// float `v` serializes, so a new field of a model type is covered without a change here.
pub fn fits<T: Serialize + ?Sized>(v: &T) -> bool {
    v.serialize(Scan).is_ok()
}

/// Does the box stay within [`REACH`] (an empty one does)?
pub fn reachable(r: Rect) -> bool {
    r.is_empty()
        || [r.min.x, r.min.y, r.max.x, r.max.y]
            .iter()
            .all(|v| v.unsigned_abs() <= REACH.unsigned_abs())
}

/// Can a check compute with the object: its numbers [`fits`] and the object is [`reachable`]?
fn sound<T: Extent>(o: &T) -> bool {
    o.numbers_fit() && o.extent().is_some_and(reachable)
}

/// The box of an object whose numbers fit, with what grows it; `None`: a setting of its own is too large.
trait Extent: Serialize {
    fn numbers_fit(&self) -> bool {
        fits(self)
    }
    fn extent(&self) -> Option<Rect>;
}

fn within_gap(v: Coord) -> bool {
    v.unsigned_abs() <= GAP.unsigned_abs()
}

fn grown(r: Rect, e: &Expansion) -> Rect {
    match e {
        Expansion::Manual(v) => r.inflate((*v).max(0)),
        _ => r,
    }
}

impl Extent for Pad {
    fn extent(&self) -> Option<Rect> {
        let r = grown(self.bbox(), &self.solder_mask).union(grown(self.bbox(), &self.paste_mask));
        self.clearance.is_none_or(within_gap).then_some(r)
    }
}
impl Extent for Track {
    fn extent(&self) -> Option<Rect> {
        Some(self.bbox())
    }
}
impl Extent for Arc {
    fn extent(&self) -> Option<Rect> {
        let mut r = Rect::new(self.start_point(), self.end_point());
        let sweep = crate::units::norm_deg(self.end_angle - self.start_angle);
        for quarter in [0.0, 90.0, 180.0, 270.0] {
            let turned = crate::units::norm_deg(quarter - self.start_angle);
            if sweep == 0.0 || turned <= sweep {
                r.include(self.point_at(quarter));
            }
        }
        Some(r.inflate(self.width / 2))
    }
}
impl Extent for Via {
    fn extent(&self) -> Option<Rect> {
        let r = self
            .bbox()
            .union(Rect::new(self.position, self.position).inflate(self.hole / 2));
        Some(grown(r, &self.solder_mask))
    }
}
impl Extent for Fill {
    fn extent(&self) -> Option<Rect> {
        Some(self.contour().bbox())
    }
}
impl Extent for Region {
    fn extent(&self) -> Option<Rect> {
        Some(self.shape.bbox())
    }
}
impl Extent for Polygon {
    /// Without the settings: they are held within the range ([`held_settings`]) and the pour stays.
    fn numbers_fit(&self) -> bool {
        fits(&self.outline) && fits(&self.fill)
    }
    fn extent(&self) -> Option<Rect> {
        let mut r = self.outline.bbox();
        for f in self.fill.iter().flatten() {
            r = r.union(f.bbox());
        }
        Some(r)
    }
}

/// The pour settings with every length held within ±[`GAP`]; `None`: they are already.
fn held_settings(s: &PourSettings) -> Option<PourSettings> {
    let mut h = s.clone();
    let mut hold = |v: &mut Coord| *v = (*v).clamp(-GAP, GAP);
    hold(&mut h.min_neck);
    hold(&mut h.arc_tolerance);
    hold(&mut h.outline_width);
    h.clearance.iter_mut().for_each(&mut hold);
    h.connect
        .iter_mut()
        .for_each(|c| connect_lengths(c, &mut hold));
    if !h.min_island_area.is_finite() {
        h.min_island_area = 0.0;
    }
    (h != *s).then_some(h)
}

fn connect_lengths(s: &mut ConnectStyle, f: &mut dyn FnMut(&mut Coord)) {
    if let ConnectStyle::Relief {
        conductor_width,
        air_gap,
        ..
    } = s
    {
        f(conductor_width);
        f(air_gap);
    }
}

impl Extent for Text {
    fn extent(&self) -> Option<Rect> {
        // the longest line and all lines, in every direction: a text turns and is aligned around its place
        let line = self
            .text
            .lines()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0);
        let most = i64::try_from(line.max(2 * self.text.lines().count())).ok()?;
        let long = self.height.checked_mul(most + 1)?;
        let reach = long
            .saturating_abs()
            .max(self.stroke_width.saturating_abs());
        (reach <= REACH).then(|| Rect::new(self.position, self.position).inflate(reach))
    }
}
impl Extent for Keepout {
    fn extent(&self) -> Option<Rect> {
        Some(match &self.geom {
            KeepoutGeom::Track { start, end, width } => Rect::new(*start, *end).inflate(width / 2),
            // the full circle: a keep-out arc is drawn by hand on the board
            KeepoutGeom::Arc {
                center,
                radius,
                width,
                ..
            } => Rect::new(*center, *center).inflate(radius + width / 2),
            KeepoutGeom::Area(s) => s.bbox(),
        })
    }
}
impl Extent for ComponentBody {
    fn extent(&self) -> Option<Rect> {
        Some(Rect::new(self.position, self.position).union(self.outline.bbox()))
    }
}

/// A length, held within ±[`LIMIT`].
pub fn clamp(v: Coord) -> Coord {
    v.clamp(-LIMIT, LIMIT)
}

impl Board {
    /// Would [`Board::bounded`] keep the board object `id` as it is? `true` also when there is no such object.
    pub fn object_fits(&self, id: ObjectId) -> bool {
        let i = id.0;
        match self.kinds.get(&i) {
            Some(ObjKind::Component) => self.components.get(ComponentId(i)).is_none_or(fits),
            Some(ObjKind::Pad) => self.pads.get(PadId(i)).is_none_or(sound),
            Some(ObjKind::Track) => self.tracks.get(TrackId(i)).is_none_or(sound),
            Some(ObjKind::Arc) => self.arcs.get(ArcId(i)).is_none_or(sound),
            Some(ObjKind::Via) => self.vias.get(ViaId(i)).is_none_or(sound),
            Some(ObjKind::Fill) => self.fills.get(FillId(i)).is_none_or(sound),
            Some(ObjKind::Region) => self.regions.get(RegionId(i)).is_none_or(sound),
            Some(ObjKind::Polygon) => self
                .polygons
                .get(PolygonId(i))
                .is_none_or(|p| sound(p) && held_settings(&p.settings).is_none()),
            Some(ObjKind::Text) => self.texts.get(TextId(i)).is_none_or(sound),
            Some(ObjKind::Keepout) => self.keepouts.get(KeepoutId(i)).is_none_or(sound),
            Some(ObjKind::Body) => self.bodies.get(BodyId(i)).is_none_or(sound),
            _ => true,
        }
    }

    /// The board for a check that computes with every object, and what is not the same in it (one sentence each).
    /// Objects that reach beyond [`REACH`], with a size beyond [`LIMIT`] or an angle that is no number are left out;
    /// rule limits, layer thicknesses and component places are held within the range. A sound board is lent as it is.
    ///
    /// The copy keeps all ids. It is for computing only: never write it to a file.
    pub fn bounded(&self) -> (Cow<'_, Board>, Vec<String>) {
        let mut said = Vec::new();
        let mut out = Cow::Borrowed(self);
        macro_rules! leave_out {
            ($($store:ident $what:literal),*) => {$(
                let bad: Vec<_> = self.$store.iter().filter(|o| !sound(*o)).map(HasId::id).collect();
                if !bad.is_empty() {
                    let b = out.to_mut();
                    b.$store.retain(|o| bad.binary_search(&o.id()).is_err());
                    for id in &bad {
                        b.kinds.remove(&id.0);
                    }
                    said.push(format!(
                        "{} {}(s) left out – a place, size or angle is outside the coordinate range",
                        bad.len(),
                        $what
                    ));
                }
            )*};
        }
        leave_out!(
            pads "pad", tracks "track", arcs "arc", vias "via", fills "fill", regions "region",
            polygons "polygon", texts "text", keepouts "keep-out", bodies "3D body"
        );
        for p in self.polygons.iter() {
            let Some(held) = held_settings(&p.settings) else {
                continue;
            };
            if let Some(x) = out.to_mut().polygons.get_mut(p.id) {
                x.settings = held;
                said.push(format!(
                    "Polygon {}: a setting is outside the coordinate range; the largest usable value was taken",
                    p.name
                ));
            }
        }
        for c in self.components.iter().filter(|c| !fits(*c)) {
            let Some(c) = out.to_mut().components.get_mut(c.id) else {
                continue;
            };
            c.position = Point::new(clamp(c.position.x), clamp(c.position.y));
            c.height = clamp(c.height);
            if !c.rotation.is_finite() {
                c.rotation = 0.0;
            }
            said.push(format!(
                "Component {}: its place, height or angle is outside the coordinate range",
                c.designator
            ));
        }
        for r in self.rules.iter() {
            let mut kind = r.kind.clone();
            let mut changed = false;
            // what copper is grown by; a width, a height or a length along a net may be any length
            let max = match kind {
                RuleKind::Clearance { .. }
                | RuleKind::ClearanceObjects { .. }
                | RuleKind::PlaneClearance { .. }
                | RuleKind::HoleToHoleClearance { .. }
                | RuleKind::BoardOutlineClearance { .. }
                | RuleKind::PolygonConnect { .. }
                | RuleKind::PolygonConnectFull { .. }
                | RuleKind::PlaneConnect { .. }
                | RuleKind::PlaneConnectFull { .. }
                | RuleKind::SolderMaskExpansion { .. }
                | RuleKind::PasteMaskExpansion { .. } => GAP,
                _ => LIMIT,
            };
            kind.each_length(&mut |v| {
                let held = (*v).clamp(-max, max);
                changed |= *v != held;
                *v = held;
            });
            if changed {
                if let Some(x) = out.to_mut().rules.get_mut(r.id) {
                    x.kind = kind;
                }
                said.push(format!(
                    "Rule {}: a limit is outside the coordinate range; the largest usable value was taken",
                    r.name
                ));
            }
        }
        let thick = |e: &StackEntry| match e {
            StackEntry::Copper { thickness, .. } | StackEntry::Dielectric { thickness, .. } => {
                *thickness
            }
        };
        let st = &self.stackup;
        if st.entries.iter().any(|e| thick(e) != clamp(thick(e)))
            || st.plane_pullback.values().any(|v| !within_gap(*v))
        {
            let st = &mut out.to_mut().stackup;
            for e in &mut st.entries {
                match e {
                    StackEntry::Copper { thickness, .. }
                    | StackEntry::Dielectric { thickness, .. } => *thickness = clamp(*thickness),
                }
            }
            st.plane_pullback
                .values_mut()
                .for_each(|v| *v = (*v).clamp(-GAP, GAP));
            said.push("Layer stack: a thickness is outside the coordinate range".into());
        }
        let gone = |c: &Contour| !fits(c) || !reachable(c.bbox());
        if gone(&self.shape.outline) {
            out.to_mut().shape.outline = Contour::default();
            said.push("Board outline left out – it is outside the coordinate range".into());
        }
        if self.shape.cutouts.iter().any(|(_, c)| gone(c)) {
            let b = out.to_mut();
            for (id, _) in b.shape.cutouts.iter().filter(|(_, c)| gone(c)) {
                b.kinds.remove(&id.0);
            }
            b.shape.cutouts.retain(|(_, c)| !gone(c));
            said.push("Board cut-out(s) left out – outside the coordinate range".into());
        }
        if !fits(&self.origin) {
            out.to_mut().origin = Point::ORIGIN;
            said.push("Board origin: outside the coordinate range, 0 / 0 was taken".into());
        }
        (out, said)
    }
}

impl RuleKind {
    /// Every length the rule holds, in no promised order.
    pub(crate) fn each_length(&mut self, f: &mut dyn FnMut(&mut Coord)) {
        fn range(r: &mut Range3, f: &mut dyn FnMut(&mut Coord)) {
            f(&mut r.min);
            f(&mut r.preferred);
            f(&mut r.max);
        }
        use connect_lengths as style;
        match self {
            RuleKind::Clearance { gap }
            | RuleKind::PlaneClearance { gap }
            | RuleKind::HoleToHoleClearance { gap }
            | RuleKind::BoardOutlineClearance { gap }
            | RuleKind::SilkToSolderMask { gap }
            | RuleKind::SilkToSilk { gap } => f(gap),
            RuleKind::Width { width } => range(width, f),
            RuleKind::ViaStyle { diameter, hole } => {
                range(diameter, f);
                range(hole, f);
            }
            RuleKind::DiffPair {
                width,
                gap,
                max_uncoupled,
            } => {
                range(width, f);
                range(gap, f);
                f(max_uncoupled);
            }
            RuleKind::PolygonConnect { style: s } | RuleKind::PlaneConnect { style: s } => {
                style(s, f)
            }
            RuleKind::SolderMaskExpansion { expansion }
            | RuleKind::PasteMaskExpansion { expansion } => f(expansion),
            RuleKind::HoleSize { min, max } | RuleKind::Length { min, max } => {
                f(min);
                f(max);
            }
            RuleKind::MinAnnularRing { ring } => f(ring),
            RuleKind::PolygonConnectFull {
                th_pad,
                smd_pad,
                via,
                ..
            } => {
                style(th_pad, f);
                style(smd_pad, f);
                style(via, f);
            }
            RuleKind::PlaneConnectFull {
                pad,
                via,
                pad_expansion,
                via_expansion,
                ..
            } => {
                style(pad, f);
                style(via, f);
                f(pad_expansion);
                f(via_expansion);
            }
            RuleKind::MatchedLengths { tolerance } | RuleKind::NetAntennae { tolerance } => {
                f(tolerance)
            }
            RuleKind::MinSolderMaskSliver { width } => f(width),
            RuleKind::ComponentClearance {
                gap, vertical_gap, ..
            } => {
                f(gap);
                f(vertical_gap);
            }
            RuleKind::Height { height } => range(height, f),
            RuleKind::SmdToCorner { distance }
            | RuleKind::SmdToPlane { distance }
            | RuleKind::Creepage { distance } => f(distance),
            RuleKind::RoutingCorners {
                min_setback,
                max_setback,
                ..
            } => {
                f(min_setback);
                f(max_setback);
            }
            RuleKind::FanoutControl { via_grid, .. } => f(via_grid),
            RuleKind::TestpointStyle {
                size,
                hole,
                grid,
                grid_tolerance,
                ..
            } => {
                range(size, f);
                range(hole, f);
                f(grid);
                f(grid_tolerance);
            }
            RuleKind::WidthLayers { layers } => layers.iter_mut().for_each(|(_, w)| range(w, f)),
            RuleKind::DiffPairLayers { layers } => {
                for (_, w, g) in layers {
                    range(w, f);
                    range(g, f);
                }
            }
            RuleKind::ClearanceObjects { pairs } => pairs.iter_mut().for_each(|(_, _, g)| f(g)),
            RuleKind::RoutingLayers { .. }
            | RuleKind::ShortCircuit { .. }
            | RuleKind::UnRoutedNet { .. }
            | RuleKind::UnConnectedPin
            | RuleKind::ModifiedPolygon
            | RuleKind::ViasUnderSmd { .. }
            | RuleKind::SilkToBoardRegion
            | RuleKind::LayerPairs { .. }
            | RuleKind::SmdEntry { .. }
            | RuleKind::AcuteAngle { .. }
            | RuleKind::SmdNeckDown { .. }
            | RuleKind::RoutingPriority { .. }
            | RuleKind::RoutingTopology { .. }
            | RuleKind::SupplyNets { .. }
            | RuleKind::TestpointUsage { .. }
            | RuleKind::HoleSizePercent { .. }
            | RuleKind::Other { .. } => {}
        }
    }
}

/// A value outside the range was met.
#[derive(Debug)]
struct Outside;

impl std::fmt::Display for Outside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("outside the coordinate range")
    }
}
impl std::error::Error for Outside {}
impl ser::Error for Outside {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Outside
    }
}

/// Serializer without an output: visits every value and stops at the first length or float out of range. Lengths are
/// the only `i64` of the model; ids are `u64`, counts and layers narrower.
#[derive(Clone, Copy)]
struct Scan;

type Seen = Result<(), Outside>;

macro_rules! no_length {
    ($($f:ident $t:ty),*) => {$( fn $f(self, _: $t) -> Seen { Ok(()) } )*};
}

impl ser::Serializer for Scan {
    type Ok = ();
    type Error = Outside;
    type SerializeSeq = Scan;
    type SerializeTuple = Scan;
    type SerializeTupleStruct = Scan;
    type SerializeTupleVariant = Scan;
    type SerializeMap = Scan;
    type SerializeStruct = Scan;
    type SerializeStructVariant = Scan;

    fn serialize_i64(self, v: i64) -> Seen {
        (v == clamp(v)).then_some(()).ok_or(Outside)
    }
    fn serialize_f64(self, v: f64) -> Seen {
        v.is_finite().then_some(()).ok_or(Outside)
    }
    fn serialize_f32(self, v: f32) -> Seen {
        self.serialize_f64(v.into())
    }
    no_length!(
        serialize_bool bool, serialize_i8 i8, serialize_i16 i16, serialize_i32 i32, serialize_u8 u8,
        serialize_u16 u16, serialize_u32 u32, serialize_u64 u64, serialize_char char, serialize_str &str,
        serialize_bytes &[u8], serialize_unit_struct &'static str
    );
    fn serialize_none(self) -> Seen {
        Ok(())
    }
    fn serialize_unit(self) -> Seen {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Seen {
        v.serialize(self)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Seen {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, v: &T) -> Seen {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> Seen {
        v.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Scan, Outside> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Scan, Outside> {
        Ok(self)
    }
}

macro_rules! compound {
    ($($tr:ident $f:ident),*) => {$(
        impl ser::$tr for Scan {
            type Ok = ();
            type Error = Outside;
            fn $f<T: Serialize + ?Sized>(&mut self, v: &T) -> Seen { v.serialize(*self) }
            fn end(self) -> Seen { Ok(()) }
        }
    )*};
}
compound!(SerializeSeq serialize_element, SerializeTuple serialize_element, SerializeTupleStruct serialize_field,
    SerializeTupleVariant serialize_field);

macro_rules! named {
    ($($tr:ident),*) => {$(
        impl ser::$tr for Scan {
            type Ok = ();
            type Error = Outside;
            fn serialize_field<T: Serialize + ?Sized>(&mut self, _: &'static str, v: &T) -> Seen { v.serialize(*self) }
            fn end(self) -> Seen { Ok(()) }
        }
    )*};
}
named!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for Scan {
    type Ok = ();
    type Error = Outside;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> Seen {
        k.serialize(*self)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Seen {
        v.serialize(*self)
    }
    fn end(self) -> Seen {
        Ok(())
    }
}
