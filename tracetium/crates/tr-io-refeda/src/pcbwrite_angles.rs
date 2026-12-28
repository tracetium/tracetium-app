//! Angles that differ by rounding only. An angle such as 308.8° + 90° + 90° ends in another last digit than
//! 308.8° + 180°, and the file keeps 15 digits of a component's rotation. The writer turns the records of the file
//! once, by the whole turn, so it compares its result with the edited board through [`like`].
//!
//! The same goes for places: the editor rounds what a component owns to whole file units after every turn that is no
//! quarter, the writer rounds once. The file gets the places rounded once, which are the closer ones.
//!
//! The file holds the angle of a 3D model with three decimals only ([`body_angle`]).
use std::collections::HashMap;

use super::{refresh_len, set_key, u32_at, Framing};
use tr_model::shape::Contour;
use tr_model::units::{from_refeda, norm_deg};
use tr_model::{
    Angle, Arc, Board, BoardBuilder, Component, ComponentBody, ComponentId, ComponentParts, Fill,
    HoleKind, Pad, Point, Region, Text, Track, Via,
};

/// Largest difference that counts as rounding, in degrees. One turn is off by less than 1e-13°; an angle typed in a
/// window has three decimals.
const ROUNDING: Angle = 1e-9;

/// Half of the last decimal of `MODEL.3D.ROTZ`, and [`ROUNDING`].
const MODEL_ROUNDING: Angle = 0.0005 + ROUNDING;

/// Largest difference along an axis that counts as the rounding of many turns: 9 file units, just under the 0.001 mil
/// that is the smallest step of a coordinate in a window. Some fifty turns stay below it.
const DRIFT: u64 = from_refeda(9) as u64;

/// `a` and `b` are one angle but for rounding. 0° and 359.999…° are neighbours, 0° and 360° are not: an arc from 0°
/// to 360° is a circle.
fn near(a: Angle, b: Angle) -> bool {
    within(ROUNDING, a, b)
}

fn within(rounding: Angle, a: Angle, b: Angle) -> bool {
    let d = (a - b).abs();
    let turn = |x: Angle| (0.0..360.0).contains(&x);
    d <= rounding || (d >= 360.0 - rounding && turn(a) && turn(b))
}

/// Makes `a` the angle `b` when only rounding is between them. Returns whether `a` changed.
fn settle(a: &mut Angle, b: Angle) -> bool {
    let differs = *a != b && near(*a, b);
    if differs {
        *a = b;
    }
    differs
}

/// Both ends of an arc or none: a circle and an arc of no length have the same ends and are not the same.
fn settle_arc(a: &mut Arc, b: &Arc) -> bool {
    let full = |x: &Arc| norm_deg(x.end_angle - x.start_angle) == 0.0;
    full(a) == full(b)
        && near(a.start_angle, b.start_angle)
        && near(a.end_angle, b.end_angle)
        && settle(&mut a.start_angle, b.start_angle) | settle(&mut a.end_angle, b.end_angle)
}

/// No more than the rounding of many turns is between the two places.
pub(super) fn same_place(p: Point, q: Point) -> bool {
    p.x.abs_diff(q.x) <= DRIFT && p.y.abs_diff(q.y) <= DRIFT
}

/// Makes the points `a` the points `b` when the rounding of turns is between every two of them; all or none.
fn settle_points<const N: usize>(a: [&mut Point; N], b: [Point; N]) -> bool {
    let mut differs = false;
    for (p, q) in a.iter().zip(&b) {
        if !same_place(**p, *q) {
            return false;
        }
        differs |= **p != *q;
    }
    for (p, q) in a.into_iter().zip(b) {
        *p = q;
    }
    differs
}

fn settle_contour(a: &mut Contour, b: &Contour) -> bool {
    if a.vertices.len() != b.vertices.len() {
        return false;
    }
    let mut changed = false;
    for (x, y) in a.vertices.iter_mut().zip(&b.vertices) {
        changed |= settle_points([&mut x.p], [y.p]);
        if let (Some(x), Some(y)) = (x.arc.as_mut(), y.arc) {
            changed |= settle_points([&mut x.center], [y.center]);
        }
    }
    changed
}

/// An object that turns with a component. Both ways return whether `self` changed.
trait Turned {
    fn owner(&self) -> Option<ComponentId>;
    /// The angles of `b` where only rounding is between the two.
    fn settle_angles(&mut self, _b: &Self) -> bool {
        false
    }
    /// The places of `b` where only the rounding of turns is between the two.
    fn settle_places(&mut self, _b: &Self) -> bool {
        false
    }
}

impl Turned for Component {
    /// Its own place is the pivot of a turn or moves by a whole step: it is always the one that is asked for.
    fn owner(&self) -> Option<ComponentId> {
        None
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        settle(&mut self.rotation, b.rotation)
    }
}

impl Turned for Pad {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        let mut changed = settle(&mut self.rotation, b.rotation);
        if let (Some(x), Some(y)) = (self.hole.as_mut(), b.hole.as_ref()) {
            if let (HoleKind::Slot { rotation: x, .. }, HoleKind::Slot { rotation: y, .. }) =
                (&mut x.kind, &y.kind)
            {
                changed |= settle(x, *y);
            }
        }
        changed
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.position], [b.position])
    }
}

impl Turned for Track {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.start, &mut self.end], [b.start, b.end])
    }
}

impl Turned for Arc {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        settle_arc(self, b)
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.center], [b.center])
    }
}

impl Turned for Fill {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        settle(&mut self.rotation, b.rotation)
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        let corners = [&mut self.corner1, &mut self.corner2];
        settle_points(corners, [b.corner1, b.corner2])
    }
}

impl Turned for Region {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        let mut changed = settle_contour(&mut self.shape.outer, &b.shape.outer);
        for (x, y) in self.shape.holes.iter_mut().zip(&b.shape.holes) {
            changed |= settle_contour(x, y);
        }
        changed
    }
}

impl Turned for Text {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        settle(&mut self.rotation, b.rotation)
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.position], [b.position])
    }
}

impl Turned for ComponentBody {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_angles(&mut self, b: &Self) -> bool {
        let ([x, y, z], [bx, by, bz]) = (&mut self.rotation, b.rotation);
        let turned = *z != bz && within(MODEL_ROUNDING, *z, bz);
        if turned {
            *z = bz;
        }
        settle(x, bx) | settle(y, by) | turned
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.position], [b.position])
            | settle_contour(&mut self.outline, &b.outline)
    }
}

impl Turned for Via {
    fn owner(&self) -> Option<ComponentId> {
        self.component
    }
    fn settle_places(&mut self, b: &Self) -> bool {
        settle_points([&mut self.position], [b.position])
    }
}

/// The turn from the angle `from` to `to`, without the rounding of the subtraction: 137.2° − 47.2° is 90°.
pub(super) fn turn(from: Angle, to: Angle) -> Angle {
    let t = norm_deg(to - from);
    let short = (t * 1e9).round() / 1e9;
    // 1e-11°: a turn with more decimals than nine stays as it is
    if (short - t).abs() < 1e-11 {
        norm_deg(short)
    } else {
        t
    }
}

/// The angle of the model of every body record of the file, by the number of the record, as the edited board has it.
pub(super) fn of_body_records(b: &Board, map: &crate::pcbdoc::SourceMap) -> HashMap<usize, Angle> {
    let of = |x: &ComponentBody| {
        let (_, ix) = map.recs.get(&x.id.0)?;
        Some((*ix, x.rotation[2]))
    };
    b.bodies().iter().filter_map(of).collect()
}

/// The writer has turned the framed body record `r` from the angle in the file, which was rounded already. It gets the
/// angle `to` of the edited board, rounded once: else the two part a little more with every save of a session.
pub(super) fn body_angle(r: &mut Vec<u8>, to: Option<Angle>) -> crate::Result<()> {
    let from = 5 + 22;
    let end = u32_at(r, 5 + 18)?.saturating_add(from);
    let (Some(props), Some(to)) = (r.get(from..end), to) else {
        return Ok(());
    };
    let mut props = props.to_vec();
    // (359.9996° is 0.000)
    let text = format!("{:.3}", norm_deg((to * 1000.0).round() / 1000.0));
    let own = |v: &str| match v.trim().parse::<Angle>() {
        // rounded once and from a rounded angle: at most the whole last decimal apart
        Ok(a) if within(2.0 * MODEL_ROUNDING, norm_deg(a), norm_deg(to)) => text.clone(),
        _ => v.to_string(),
    };
    if set_key(&mut props, "MODEL.3D.ROTZ", own).is_ok() {
        r[5 + 18..from].copy_from_slice(&(props.len() as u32).to_le_bytes());
        r.splice(from..end, props);
        refresh_len(r, Framing::Bin);
    }
    Ok(())
}

/// `a` with the angles of `b`, and with the places of `b` for what a component owns, where the two differ by rounding
/// only; the objects are paired by their order. The place of a free object is never touched. `None`: nothing differs so.
pub(super) fn like(a: &Board, b: &Board) -> Option<Board> {
    let mut out: Option<BoardBuilder> = None;
    macro_rules! each {
        ($($store:ident, $change:ident;)*) => {$(
            for (x, y) in a.$store().iter().zip(b.$store().iter()) {
                if x == y {
                    continue;
                }
                let mut x = x.clone();
                let owned = x.owner().is_some() && y.owner().is_some();
                if x.settle_angles(y) | (owned && x.settle_places(y)) {
                    let out = out.get_or_insert_with(|| BoardBuilder::from_board(a.clone()));
                    if let Some(o) = out.$change(x.id) {
                        *o = x;
                    }
                }
            }
        )*};
    }
    each! {
        components, component_mut;
        pads, pad_mut;
        tracks, track_mut;
        arcs, arc_mut;
        fills, fill_mut;
        regions, region_mut;
        texts, text_mut;
        bodies, body_mut;
        vias, via_mut;
    }
    out.map(BoardBuilder::build)
}

/// [`like`] for the objects of one component.
pub(super) fn parts_like(mut a: ComponentParts, b: &ComponentParts) -> ComponentParts {
    fn each<T: Turned>(a: &mut [T], b: &[T]) {
        for (x, y) in a.iter_mut().zip(b) {
            x.settle_angles(y);
            x.settle_places(y);
        }
    }
    each(&mut a.pads, &b.pads);
    each(&mut a.tracks, &b.tracks);
    each(&mut a.arcs, &b.arcs);
    each(&mut a.fills, &b.fills);
    each(&mut a.regions, &b.regions);
    each(&mut a.texts, &b.texts);
    each(&mut a.bodies, &b.bodies);
    each(&mut a.vias, &b.vias);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{mil, Layer, Point, Side};

    fn arc(start: Angle, end: Angle) -> Arc {
        let mut b = BoardBuilder::new(2, 0);
        let silk = Layer::Overlay(Side::Top);
        let id = b.add_arc(silk, Point::ORIGIN, mil(40.0), start, end, mil(8.0), None);
        b.build().arc(id).unwrap().clone()
    }

    #[test]
    fn only_rounding_is_let_through() {
        let third = 33.3 + 90.0 + 90.0 + 90.0;
        for (a, b, same) in [
            (third, 303.3, true),
            (359.999_999_999_999_9, 0.0, true),
            (360.0, 0.0, false),
            (45.0, 45.000_001, false),
            (45.0, 45.000_000_01, false),
            (-0.000_000_01, 0.0, false),
        ] {
            let mut x = a;
            settle(&mut x, b);
            assert_eq!(x == b, same, "{a} and {b}");
        }
    }

    #[test]
    fn a_circle_is_no_arc_without_length() {
        let circle = arc(33.3, 33.3);
        let mut dot = arc(33.3, 33.300_000_000_000_01);
        assert!(!settle_arc(&mut dot, &circle));
        assert_ne!(dot.end_angle, circle.end_angle);
        // one end turned for real: the other one is not touched
        let mut half = arc(10.100_000_000_000_001, 90.0);
        assert!(!settle_arc(&mut half, &arc(10.1, 91.0)));
        assert_ne!(half.start_angle, 10.1);
        assert!(settle_arc(&mut half, &arc(10.1, 90.0)));
        assert_eq!(half.start_angle, 10.1);
    }

    #[test]
    fn a_turn_comes_without_the_rounding_of_the_subtraction() {
        assert_ne!(137.2 - 47.2, 90.0);
        assert_eq!(turn(47.2, 137.2), 90.0);
        assert_eq!(turn(308.8, 38.8), 90.0);
        assert_eq!(turn(33.3 + 90.0 + 90.0 + 90.0, 33.3), 90.0);
        assert_eq!(turn(0.0, 12.345_678_901_23), 12.345_678_901_23);
    }

    #[test]
    fn places_settle_within_nine_units_and_only_together() {
        let at = |x: i64, y: i64| Point::new(from_refeda(x), from_refeda(y));
        for (first, same) in [
            (at(9, -9), true),
            (at(10, 0), false),
            (at(0, -10), false),
            (Point::new(i64::MAX, i64::MIN), false),
        ] {
            // the other end is one unit off: it stays so when the first one really moved
            let (mut p, mut q) = (first, at(100, 1));
            let target = [Point::ORIGIN, at(100, 0)];
            assert_eq!(settle_points([&mut p, &mut q], target), same);
            let expected = if same { target } else { [first, at(100, 1)] };
            assert_eq!([p, q], expected);
        }
    }

    #[test]
    fn the_angle_of_a_model_settles_to_three_decimals() {
        let mut b = BoardBuilder::new(2, 0);
        let mech = Layer::Mechanical(1);
        let model = tr_model::BodyModel::Extruded;
        let id = b.add_body(None, mech, Side::Top, model, Point::ORIGIN, [0.0; 3], 0);
        let body = b.build().bodies().get(id).unwrap().clone();
        let with = |x: Angle, z: Angle| ComponentBody {
            rotation: [x, 0.0, z],
            ..body.clone()
        };
        for (file, shown, same) in [
            (with(0.0, 33.333), with(0.0, 33.3333), true),
            (with(0.0, 0.0), with(0.0, 359.9996), true),
            (with(0.0, 33.333), with(0.0, 33.334), false),
            (with(0.0, 33.333), with(0.0, 33.3336), false),
            (with(33.333, 0.0), with(33.3333, 0.0), false),
        ] {
            let mut x = file;
            assert_eq!(x.settle_angles(&shown), same);
            assert_eq!(x == shown, same);
        }
    }

    #[test]
    fn a_body_settles_with_its_outline() {
        let mut b = BoardBuilder::new(2, 0);
        let mech = Layer::Mechanical(1);
        let model = tr_model::BodyModel::Extruded;
        let id = b.add_body(None, mech, Side::Top, model, Point::ORIGIN, [0.0; 3], 0);
        b.body_mut(id).unwrap().outline = Contour::circle(Point::ORIGIN, mil(20.0));
        let body = b.build().bodies().get(id).unwrap().clone();
        let mut drifted = body.clone();
        let by = Point::new(from_refeda(2), from_refeda(-1));
        drifted.position = by;
        for v in &mut drifted.outline.vertices {
            v.p = v.p + by;
            v.arc.as_mut().unwrap().center = by;
        }
        assert!(drifted.settle_places(&body));
        assert_eq!(drifted, body);
    }
}
