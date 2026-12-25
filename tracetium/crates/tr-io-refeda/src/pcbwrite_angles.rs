//! PcbDoc writer: when two angles are the same for the file. A child module of `pcbwrite` (G23 split).
//!
//! 270° + 123.4° is 33.39999999999998 in floating point, the file holds 33.4 (a component's ROTATION has 15
//! digits, a body's MODEL.3D.ROTZ three decimals). The writer's checks compare every other value exactly and the
//! angles as finely as the file stores them.

use std::any::Any;
use tr_model::{units::norm_deg, Angle, ComponentParts};

/// Rounding left over from adding angles: far below anything a file or a user can mean, above the error of a sum.
const SUM_ERROR: f64 = 1e-9;
/// Half of the last decimal of `MODEL.3D.ROTZ`, and the rounding of the sum.
const BODY_STEP: f64 = 0.0005 + SUM_ERROR;

/// The angle of a 3D body as `MODEL.3D.ROTZ` holds it: three decimals, 359.9996° is 0.000.
pub(super) fn rotz_text(a: Angle) -> String {
    format!("{:.3}", norm_deg((a * 1000.0).round() / 1000.0))
}

/// `a` becomes `b` when the two are at most `step` apart around the circle.
fn take(a: &mut Angle, b: Angle, step: f64) {
    let d = norm_deg(*a - b);
    if d.min(360.0 - d) <= step {
        *a = b;
    }
}

/// Equal in everything the file stores: angles as finely as the file holds them, all other values exactly.
pub(super) fn same<T: Any + Clone + PartialEq>(p: &T, q: &T) -> bool {
    if p == q {
        return true;
    }
    let mut p = p.clone();
    let (a, b) = (&mut p as &mut dyn Any, q as &dyn Any);
    macro_rules! turn {
        ($($T:ident: $($f:ident),+;)*) => {$(
            if let (Some(x), Some(y)) = (a.downcast_mut::<tr_model::$T>(), b.downcast_ref::<tr_model::$T>()) {
                $(take(&mut x.$f, y.$f, SUM_ERROR);)+
            }
        )*};
    }
    turn!(
        Component: rotation;
        Pad: rotation;
        Fill: rotation;
        Text: rotation;
        Arc: start_angle, end_angle;
    );
    if let (Some(x), Some(y)) = (
        a.downcast_mut::<tr_model::ComponentBody>(),
        b.downcast_ref::<tr_model::ComponentBody>(),
    ) {
        take(&mut x.rotation[2], y.rotation[2], BODY_STEP);
    }
    &p == q
}

/// [`same`] for the parts of two components, part by part.
pub(super) fn same_parts(p: &ComponentParts, q: &ComponentParts) -> bool {
    fn all<T: Any + Clone + PartialEq>(p: &[T], q: &[T]) -> bool {
        p.len() == q.len() && p.iter().zip(q).all(|(a, b)| same(a, b))
    }
    // every field is named, so that a new one cannot be forgotten here
    let ComponentParts {
        pads,
        tracks,
        arcs,
        fills,
        regions,
        texts,
        bodies,
        vias,
        copper,
    } = p;
    all(pads, &q.pads)
        && all(tracks, &q.tracks)
        && all(arcs, &q.arcs)
        && all(fills, &q.fills)
        && all(regions, &q.regions)
        && all(texts, &q.texts)
        && all(bodies, &q.bodies)
        && all(vias, &q.vias)
        && *copper == q.copper
}
