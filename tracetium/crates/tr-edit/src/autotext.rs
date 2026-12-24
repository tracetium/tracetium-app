//! The automatic positions of a schematic part's Designator and Comment (no `NotAutoPosition=T`), as measured: they
//! follow the edges of the body and the sides that have pins. Used for a part on the cursor and for a part on a sheet
//! that is turned. UNVERIFIED: after a mirror with X or Y, other fonts than 10 points, a hidden Designator, hidden pins,
//! and an elliptical arc in a part turned by 180° (measured 50 mil lower than its section, not copied here).
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Coord, Point, Rect};

/// The Comment parameter of a part.
pub fn is_comment(o: &SchObject) -> bool {
    o.kind == SchKind::Parameter && !o.deleted && o.name.eq_ignore_ascii_case("Comment")
}

/// `NotAutoPosition=T`: the text was placed by hand.
fn by_hand(o: &SchObject) -> bool {
    o.props
        .get("NotAutoPosition")
        .is_some_and(|v| v.eq_ignore_ascii_case("T"))
}

/// A Designator or Comment that was moved without its part is placed by hand from then on (the tool's help: moving a
/// designator turns its automatic position off), or the next turn of the part would throw the place away. UNVERIFIED:
/// the place of the key in the record.
pub fn placed_by_hand(o: &mut SchObject) {
    if (o.kind == SchKind::Designator || is_comment(o)) && !by_hand(o) {
        o.props.set("NotAutoPosition", "T");
        o.touch();
    }
}

/// Put the Designator and the Comment of a part (`part[0]` = the component, then its children) where their automatic
/// positions are. A text placed by hand and a part without body graphics (not measured) stay as they are. The
/// Designator stands on its own place only when the Comment is visible and automatic; when it is hidden or placed by
/// hand, the Designator takes the automatic place of the Comment. `turned`: the part was turned just now – a hidden
/// Comment keeps the point of the library until the first turn.
pub fn settle_texts(part: &mut [SchObject], turned: bool) {
    let Some(places) = places(part) else {
        return;
    };
    let mut free = false;
    if let Some(c) = part.iter_mut().find(|o| is_comment(o)) {
        free = c.hidden || by_hand(c);
        if !c.hidden {
            settle(c, places.comment);
        } else if turned {
            settle(c, places.hidden_comment);
        }
    }
    if let Some(d) = part.iter_mut().find(|o| o.kind == SchKind::Designator) {
        settle(
            d,
            if free {
                places.comment
            } else {
                places.designator
            },
        );
    }
}

fn settle(o: &mut SchObject, at: Point) {
    if by_hand(o) || (o.location == at && o.orientation == 0 && o.justification == 0) {
        return;
    }
    o.location = at;
    o.orientation = 0;
    o.justification = 0;
    o.touch();
}

struct Places {
    designator: Point,
    comment: Point,
    hidden_comment: Point,
}

/// Measured with a 10-point font; other fonts and hidden pins are
/// UNVERIFIED (hidden pins do not count here). The edges are those of the body graphics without pins; the pin length
/// is the longest one of the side.
fn places(objects: &[SchObject]) -> Option<Places> {
    let part = objects.first().filter(|c| c.kind == SchKind::Component)?;
    let shown = || {
        objects.iter().skip(1).filter(|o| {
            (o.owner_part <= 0 || o.owner_part == part.current_part.max(1))
                && o.owner_display_mode == part.display_mode
                && !o.hidden
                && !o.deleted
        })
    };
    let body = shown().filter_map(body_box).reduce(|mut a, b| {
        a.include(b.min);
        a.include(b.max);
        a
    })?;
    // longest pin that points right / up / left / down
    let mut pins: [Option<Coord>; 4] = [None; 4];
    let mut hidden = Point::new(body.min.x, body.max.y);
    for p in shown().filter(|o| o.kind == SchKind::Pin) {
        let side = &mut pins[usize::from(p.orientation % 4)];
        *side = (*side).max(Some(p.pin_length));
        let out = p.pin_length.saturating_add(mil(20.0));
        match p.orientation % 4 {
            1 => hidden.y = hidden.y.max(p.location.y.saturating_add(out)),
            2 => hidden.x = hidden.x.min(p.location.x.saturating_sub(out)),
            _ => {}
        }
    }
    let [right, up, _, down] = pins;
    let (l, r, b, t) = (body.min.x, body.max.x, body.min.y, body.max.y);
    let at = |x: Coord, dx: Coord, y: Coord, dy: Coord| {
        Point::new(x.saturating_add(dx), y.saturating_add(dy))
    };
    let own = at(l, 0, t, 0);
    let (designator, comment) = match (up, down, right) {
        (None, None, _) => (own, at(l, 0, b, -mil(100.0))),
        (None, Some(pin), _) => (own, at(l, 0, b, (-mil(120.0)).saturating_sub(pin))),
        (Some(_), None, _) => (at(l, 0, b, -mil(100.0)), at(l, 0, b, -mil(200.0))),
        (Some(_), Some(_), None) => (at(r, 0, t, -mil(100.0)), at(r, 0, t, -mil(200.0))),
        (Some(_), Some(_), Some(pin)) => {
            let dx = pin.saturating_add(mil(20.0));
            (at(r, dx, t, 0), at(r, dx, t, -mil(100.0)))
        }
    };
    Some(Places {
        designator,
        comment,
        hidden_comment: hidden,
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
        SchKind::Line => {
            let mut b = Rect::new(o.location, o.location);
            b.include(o.corner?);
            grown(b, o.line_width)
        }
        SchKind::Polyline | SchKind::Polygon | SchKind::Bezier => {
            let first = *o.points.first()?;
            let mut b = Rect::new(first, first);
            for p in &o.points {
                b.include(*p);
            }
            grown(b, o.line_width)
        }
        _ => return None,
    })
}

/// Measured: the outline of a line, polyline or polygon (and of a Bezier, taken by its control points) reaches further
/// than its vertices by an amount that depends on the line width. Arcs, pies, ellipses and rectangles add nothing.
/// For a Bezier only Smallest and Large were measured.
fn grown(b: Rect, line_width: u8) -> Rect {
    let by = mil(match line_width {
        0 => 0.0,
        1 => 10.0,
        2 => 30.0,
        _ => 50.0,
    });
    let low = Point::new(b.min.x.saturating_sub(by), b.min.y.saturating_sub(by));
    let high = Point::new(b.max.x.saturating_add(by), b.max.y.saturating_add(by));
    Rect::new(low, high)
}
