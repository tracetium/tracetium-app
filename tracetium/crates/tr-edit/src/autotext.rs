//! Where the texts of a part with automatic position stand (Q-466, measured on 97 parts; of a component of several
//! parts the shown one decides): the designator, the Comment and the visible parameters form rows beside the body, and
//! the sides that have pins after a turn or mirror decide where the rows are.
//!
//! The sheet editor leaves the parts that were not measured as they turn (see [`measured`]).
use std::collections::BTreeMap;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};

/// Free room between the end of a pin and a text.
const GAP: f64 = 20.0;

/// Is this designator / parameter placed by hand, so that it only turns with its part? A designator says it with
/// another key than a parameter (measured).
pub fn placed_by_hand(o: &SchObject) -> bool {
    let on = |key: &str| {
        o.props
            .get(key)
            .is_some_and(|v| v.eq_ignore_ascii_case("T"))
    };
    on("NotAutoPosition") || (o.kind == SchKind::Designator && on("OverrideNotAutoPosition"))
}

fn named(o: &SchObject, name: &str) -> bool {
    o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case(name)
}

fn is_text(o: &SchObject) -> bool {
    matches!(o.kind, SchKind::Designator | SchKind::Parameter)
}

fn at(x: Coord, dx: Coord, y: Coord, dy: Coord) -> Point {
    Point::new(x.saturating_add(dx), y.saturating_add(dy))
}

/// The body box of the shown part and the longest pin per side.
struct Outline {
    body: Rect,
    /// Longest shown pin that points right / up / left / down.
    pins: [Option<Coord>; 4],
}

fn shown(part: &SchObject, o: &SchObject) -> bool {
    (o.owner_part <= 0 || o.owner_part == part.current_part.max(1))
        && o.owner_display_mode == part.display_mode
        && !o.hidden
}

impl Outline {
    /// `None` for a part without body graphics.
    fn of(part: &SchObject, children: &[&SchObject]) -> Option<Outline> {
        let body = children
            .iter()
            .filter(|o| shown(part, o))
            .filter_map(|o| body_box(o))
            .reduce(|mut a, b| {
                a.include(b.min);
                a.include(b.max);
                a
            })?;
        let mut pins = [None; 4];
        for p in children
            .iter()
            .filter(|o| o.kind == SchKind::Pin && shown(part, o))
        {
            let side: &mut Option<Coord> = &mut pins[usize::from(p.orientation % 4)];
            *side = (*side).max(Some(p.pin_length));
        }
        Some(Outline { body, pins })
    }

    /// Bottom left corners of the rows, the designator first; `heights` are the row heights.
    fn rows(&self, heights: &[Coord]) -> Vec<Point> {
        let [right, up, _, down] = self.pins;
        let (l, r, b, t) = (
            self.body.min.x,
            self.body.max.x,
            self.body.min.y,
            self.body.max.y,
        );
        let beyond = |pin: Coord| pin.saturating_add(mil(GAP));
        let mut out = Vec::with_capacity(heights.len());
        // the next row stands its own height below `y`
        let (x, mut y, rest) = match (up, down, right) {
            (None, _, _) => {
                if !heights.is_empty() {
                    out.push(Point::new(l, t));
                }
                let below = down.map_or(0, beyond);
                (l, b.saturating_sub(below), heights.get(1..))
            }
            (Some(_), None, _) => (l, b, Some(heights)),
            (Some(_), Some(_), None) => (r, t, Some(heights)),
            (Some(_), Some(_), Some(pin)) => {
                let x = r.saturating_add(beyond(pin));
                if !heights.is_empty() {
                    out.push(Point::new(x, t));
                }
                (x, t, heights.get(1..))
            }
        };
        for h in rest.unwrap_or_default() {
            y = y.saturating_sub(*h);
            out.push(Point::new(x, y));
        }
        out
    }

    /// Where every hidden parameter goes: the corner above and left of the whole symbol.
    fn hidden_place(&self) -> Point {
        let [_, up, left, _] = self.pins;
        let beyond = |pin: Option<Coord>| pin.map_or(0, |p| p.saturating_add(mil(GAP)));
        // the pins start on the body, so the end of a pin is its length away from the edge
        at(
            self.body.min.x,
            beyond(left).saturating_neg(),
            self.body.max.y,
            beyond(up),
        )
    }
}

/// The automatic places of the texts of `part`: `(index in children, bottom left corner)`. `height` gives the row
/// height of a text (its font size × 10 mil). `None` when the part has no body graphics.
///
/// Order of the rows: designator, Comment, parameters as in the file. A part with exactly two pins (hidden ones count)
/// and a visible parameter `Value` has the `Value` second and the Comment last. A hidden text and one placed by hand
/// leave no gap; only when the designator would be the single row, it stands where the Comment would.
pub fn places(
    part: &SchObject,
    children: &[&SchObject],
    height: &dyn Fn(&SchObject) -> Coord,
) -> Option<Vec<(usize, Point)>> {
    let outline = Outline::of(part, children)?;
    let auto = |o: &SchObject| is_text(o) && !placed_by_hand(o);
    // measured: a pin that all parts of a component share does not count (two pins of the part and a shared one: not
    // measured); in a component of one part every pin is its own
    let several = part.part_count > 2;
    let own =
        |o: &SchObject| o.owner_part == part.current_part.max(1) || (o.owner_part <= 0 && !several);
    let pins = children
        .iter()
        .filter(|o| o.kind == SchKind::Pin && own(o) && o.owner_display_mode == part.display_mode)
        .count();
    let mut rows: Vec<usize> = (0..children.len())
        .filter(|&k| auto(children[k]) && !children[k].hidden)
        .collect();
    let value_first = pins == 2 && rows.iter().any(|&k| named(children[k], "Value"));
    // stable: the parameters keep the order of the file
    rows.sort_by_key(|&k| {
        let o = children[k];
        match o.kind {
            SchKind::Designator => 0,
            _ if named(o, "Comment") => {
                if value_first {
                    4
                } else {
                    1
                }
            }
            _ if value_first && named(o, "Value") => 2,
            _ => 3,
        }
    });
    let mut heights: Vec<Coord> = rows.iter().map(|&k| height(children[k])).collect();
    let designator_first = rows
        .first()
        .is_some_and(|&k| children[k].kind == SchKind::Designator);
    let has_comment = children.iter().any(|o| named(o, "Comment"));
    // the place of the designator stays empty when it stands alone, and (not measured) when it is not in the rows
    let skip = usize::from(!designator_first || (rows.len() == 1 && has_comment));
    if let (1, Some(h)) = (skip, heights.first().copied()) {
        heights.insert(0, h);
    }
    let mut out: Vec<(usize, Point)> = rows
        .iter()
        .copied()
        .zip(outline.rows(&heights).into_iter().skip(skip))
        .collect();
    out.extend(
        (0..children.len())
            .filter(|&k| {
                let o = children[k];
                o.kind == SchKind::Parameter && o.hidden && auto(o)
            })
            .map(|k| (k, outline.hidden_place())),
    );
    Some(out)
}

/// Put a text at its automatic place: level, held at its bottom left corner. False when it is there already.
pub fn put(o: &mut SchObject, place: Point) -> bool {
    if o.location == place && o.orientation == 0 && o.justification == 0 {
        return false;
    }
    o.location = place;
    o.orientation = 0;
    o.justification = 0;
    o.touch();
    true
}

/// The places the texts of whole parts take after a turn or mirror: `(index in objects, bottom left corner)`. `objects`
/// are the turned objects with all their children, on `sheet` or a clip that is to be placed there (an `owner` is the
/// `id` of another one of them). Only for sheets of the reference format, which carry a file header record: KiCad
/// sheets have their own rule, library symbols none. Parts that were not measured give no places ([`measured`]).
pub fn after_turn(sheet: &Sheet, objects: &[&SchObject]) -> Vec<(usize, Point)> {
    if sheet.header.get("HEADER").is_none() {
        return Vec::new();
    }
    let mut children: BTreeMap<SchId, Vec<usize>> = BTreeMap::new();
    for (k, o) in objects.iter().enumerate() {
        if let Some(owner) = o.owner {
            children.entry(owner).or_default().push(k);
        }
    }
    let height = |o: &SchObject| {
        let size = sheet.font(o.font_id).map_or(10, |f| f.size);
        mil(f64::from(size) * 10.0)
    };
    let mut out = Vec::new();
    for part in objects.iter().filter(|o| o.kind == SchKind::Component) {
        let Some(at) = children.get(&part.id) else {
            continue;
        };
        let kids: Vec<&SchObject> = at.iter().map(|&k| objects[k]).collect();
        if measured(part, &kids) {
            let places = places(part, &kids, &height).unwrap_or_default();
            out.extend(places.into_iter().map(|(k, place)| (at[k], place)));
        }
    }
    out
}

/// Was the automatic position of a part like this one measured on a sheet? One whose
/// designator is hidden or placed by hand was not, nor one with a label that starts outside the body (the label makes
/// the body box larger by its drawn size).
pub fn measured(part: &SchObject, children: &[&SchObject]) -> bool {
    let Some(outline) = Outline::of(part, children) else {
        return false;
    };
    let (lo, hi) = (outline.body.min, outline.body.max);
    children
        .iter()
        .any(|o| o.kind == SchKind::Designator && !o.hidden && !placed_by_hand(o))
        && !children.iter().any(|o| {
            let p = o.location;
            o.kind == SchKind::Label
                && shown(part, o)
                && (p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y)
        })
}

/// Measured: a line, polyline or polygon of width Smallest / Small / Medium / Large reaches 0 / 10 / 30 / 50 mil
/// further on the sides it defines (a Bezier curve: 0 and 50 measured); other shapes do not grow with their width.
fn wider(b: Rect, o: &SchObject) -> Rect {
    let by = mil([0.0, 10.0, 30.0, 50.0][usize::from(o.line_width.min(3))]);
    Rect::new(at(b.min.x, -by, b.min.y, -by), at(b.max.x, by, b.max.y, by))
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
            wider(b, o)
        }
        SchKind::Polyline | SchKind::Polygon | SchKind::Bezier => {
            let first = *o.points.first()?;
            let mut b = Rect::new(first, first);
            for p in &o.points {
                b.include(*p);
            }
            wider(b, o)
        }
        _ => return None,
    })
}
