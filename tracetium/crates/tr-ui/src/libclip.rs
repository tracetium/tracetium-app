//! What placing a library part does to its Comment (Q-329, measured): a comment that is not set (`*` or empty) becomes
//! the name of the part, and a Comment with automatic position (no `NotAutoPosition=T`) leaves the place it has in the
//! library for the one computed from the part's graphics and pins as they lie after turning and mirroring. Parts that
//! are already on a sheet are never touched. A part with no Comment record gets none here.
use tr_io_refeda::schlib::LibComponent;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Coord, Point, Rect};

/// The objects of a library part as they hang on the cursor: a Comment that is not set shows the part's name.
pub fn library_clip(part: &LibComponent) -> Vec<SchObject> {
    let mut clip = part.objects.clone();
    if let Some(c) = comment_mut(&mut clip) {
        if matches!(c.text.trim(), "" | "*") {
            c.text = part.name.clone();
            c.touch();
        }
    }
    settle_comment(&mut clip);
    clip
}

fn comment_mut(clip: &mut [SchObject]) -> Option<&mut SchObject> {
    clip.iter_mut()
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"))
}

/// Put the Comment of the part on the cursor where its automatic position is; call it after every turn, mirror or
/// change of the shown part. A Comment placed by hand (`NotAutoPosition=T`) and a part without body graphics (not
/// measured) stay as they are.
pub fn settle_comment(clip: &mut [SchObject]) {
    let Some(at) = automatic_position(clip) else {
        return;
    };
    let Some(c) = comment_mut(clip) else {
        return;
    };
    let by_hand = c
        .props
        .get("NotAutoPosition")
        .is_some_and(|v| v.eq_ignore_ascii_case("T"));
    if by_hand || (c.location == at && c.orientation == 0 && c.justification == 0) {
        return;
    }
    c.location = at;
    c.orientation = 0;
    c.justification = 0;
    c.touch();
}

/// Measured with a 10-point font; other fonts and hidden pins are UNVERIFIED (hidden pins do not count here). The
/// edges are those of the body graphics without pins; the pin length is the longest one of the side.
fn automatic_position(clip: &[SchObject]) -> Option<Point> {
    let part = clip.first().filter(|c| c.kind == SchKind::Component)?;
    let shown = || {
        clip.iter().skip(1).filter(|o| {
            (o.owner_part <= 0 || o.owner_part == part.current_part.max(1))
                && o.owner_display_mode == part.display_mode
                && !o.hidden
        })
    };
    let body = shown().filter_map(body_box).reduce(|mut a, b| {
        a.include(b.min);
        a.include(b.max);
        a
    })?;
    // longest pin that points right / up / left / down
    let mut pins: [Option<Coord>; 4] = [None; 4];
    for p in shown().filter(|o| o.kind == SchKind::Pin) {
        let side = &mut pins[usize::from(p.orientation % 4)];
        *side = (*side).max(Some(p.pin_length));
    }
    let [right, up, _, down] = pins;
    let (l, r, b, t) = (body.min.x, body.max.x, body.min.y, body.max.y);
    let at = |x: Coord, dx: Coord, y: Coord, dy: Coord| {
        Point::new(x.saturating_add(dx), y.saturating_add(dy))
    };
    Some(match (up, down, right) {
        (None, None, _) => at(l, 0, b, -mil(100.0)),
        (None, Some(pin), _) => at(l, 0, b, (-mil(120.0)).saturating_sub(pin)),
        (Some(_), None, _) => at(l, 0, b, -mil(200.0)),
        (Some(_), Some(_), None) => at(r, 0, t, -mil(200.0)),
        (Some(_), Some(_), Some(pin)) => at(r, pin.saturating_add(mil(20.0)), t, -mil(100.0)),
    })
}

/// The box of one body graphic; `None` for pins, texts and everything that draws no body.
fn body_box(o: &SchObject) -> Option<Rect> {
    let around = |a0: f64, a1: f64| {
        let ry = if o.radius2 > 0 { o.radius2 } else { o.radius };
        let at = |deg: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            Point::new(
                o.location
                    .x
                    .saturating_add((o.radius as f64 * c).round() as Coord),
                o.location
                    .y
                    .saturating_add((ry as f64 * s).round() as Coord),
            )
        };
        let sweep = match (a1 - a0).rem_euclid(360.0) {
            0.0 => 360.0,
            s => s,
        };
        let mut b = Rect::new(at(a0), at(a0));
        b.include(at(a1));
        for quarter in [0.0, 90.0, 180.0, 270.0] {
            if (quarter - a0).rem_euclid(360.0) <= sweep {
                b.include(at(quarter));
            }
        }
        b
    };
    Some(match o.kind {
        SchKind::Ellipse => around(0.0, 360.0),
        SchKind::Arc | SchKind::EllipticalArc => around(o.start_angle, o.end_angle),
        SchKind::Piechart => {
            let mut b = around(o.start_angle, o.end_angle);
            b.include(o.location);
            b
        }
        SchKind::Rectangle | SchKind::RoundRect | SchKind::Image => {
            let mut b = Rect::new(o.location, o.location);
            b.include(o.corner?);
            b
        }
        // measured: a line reaches 10 mil further on the sides it defines (one slanted line; whether polylines, polygons
        // and arcs do the same, or whether the line width counts, is UNVERIFIED, so they are not enlarged)
        SchKind::Line => {
            let (a, c, by) = (o.location, o.corner?, mil(10.0));
            let low = Point::new(
                a.x.min(c.x).saturating_sub(by),
                a.y.min(c.y).saturating_sub(by),
            );
            let high = Point::new(
                a.x.max(c.x).saturating_add(by),
                a.y.max(c.y).saturating_add(by),
            );
            Rect::new(low, high)
        }
        SchKind::Polyline | SchKind::Polygon | SchKind::Bezier => {
            let first = *o.points.first()?;
            let mut b = Rect::new(first, first);
            for p in &o.points {
                b.include(*p);
            }
            b
        }
        _ => return None,
    })
}
