//! Hit testing and selection overlay for schematic sheets (R2).
//!
//! Selectable = top-level objects: children of a component (pins, parameters, body graphics, designator) select their
//! component, sheet names select their sheet symbol, sheet entries select themselves (they slide along the symbol). Wires, buses, lines and polylines are hit near a
//! segment; everything else by its box.

use crate::view::View;
use egui::{Color32, Painter, Stroke};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};

fn seg_dist2(p: Point, a: Point, b: Point) -> f64 {
    let (px, py, ax, ay, bx, by) = (
        p.x as f64, p.y as f64, a.x as f64, a.y as f64, b.x as f64, b.y as f64,
    );
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (ax + t * dx, ay + t * dy);
    (px - qx).powi(2) + (py - qy).powi(2)
}

/// The top-level object that owns `o` (itself when it has no owner).
pub fn top_level<'a>(sheet: &'a Sheet, mut o: &'a SchObject) -> SchId {
    for _ in 0..8 {
        match o.owner.and_then(|w| sheet.get(w)) {
            Some(parent) => o = parent,
            None => break,
        }
    }
    o.id
}

/// Geometry box of one object (no children).
pub fn own_box(o: &SchObject) -> Rect {
    let from = o.anchor();
    let mut r = Rect::new(from, from);
    if let Some(c) = o.corner {
        r.include(c);
    }
    for p in &o.points {
        r.include(*p);
    }
    if o.kind == SchKind::Pin {
        r.include(o.pin_end());
    }
    if matches!(
        o.kind,
        SchKind::Ellipse | SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart
    ) {
        r = r.inflate(o.radius.max(o.radius2));
    }
    r
}

/// Box of an object with its visible descendants (components, sheet symbols). Every object counts once: in a damaged
/// file objects can own each other in a circle.
pub fn object_box(sheet: &Sheet, id: SchId) -> Rect {
    let Some(o) = sheet.get(id) else {
        return Rect::new(Point::ORIGIN, Point::ORIGIN);
    };
    let mut r = own_box(o);
    let mut seen = std::collections::HashSet::from([id]);
    let mut open = vec![id];
    while let Some(c) = open.pop().map(|id| sheet.children(id)) {
        r = c.fold(r, |r, c| child_box(sheet, c, r, &mut seen, &mut open));
    }
    r
}

/// `r` with the child `c` of an object in it; a child whose own children count is put on `open`.
fn child_box(
    sheet: &Sheet,
    c: &SchObject,
    r: Rect,
    seen: &mut std::collections::HashSet<SchId>,
    open: &mut Vec<SchId>,
) -> Rect {
    if !sheet.child_visible(c) || c.hidden || c.kind.is_non_graphical() {
        return r;
    }
    match c.kind {
        // texts are not part of the body box
        SchKind::Parameter | SchKind::Designator => r,
        // its own location is unused (sheet origin) – the entry sits on the symbol edge
        SchKind::SheetEntry => extent_box(sheet, c).map_or(r, |e| r.union(e)),
        _ if seen.insert(c.id) => {
            open.push(c.id);
            r.union(own_box(c))
        }
        _ => r,
    }
}

/// World box of a text drawn like the painter does: `size` from the font, ~0.6 × height per character, anchor from
/// the justification (0..=8 = bottom-left … top-right, 3 per row), turned `orient` × 90° CCW about `at`.
pub fn text_box(sheet: &Sheet, at: Point, s: &str, font_id: u16, orient: u8, just: u8) -> Rect {
    let size_pt = sheet.font(font_id).map(|f| f.size).unwrap_or(10).max(1) as Coord;
    let h1 = size_pt * mil(10.0);
    let lines: Vec<&str> = s.split("~1").collect();
    let chars = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .max(1) as Coord;
    let (w, h) = (chars * h1 * 6 / 10, h1 * lines.len() as Coord);
    let fx = match just % 3 {
        0 => 0,
        1 => w / 2,
        _ => w,
    };
    let fy = match just / 3 {
        0 => 0,
        1 => h / 2,
        _ => h,
    };
    // unrotated corners relative to the anchor
    let (x0, y0, x1, y1) = (-fx, -fy, w - fx, h - fy);
    let rot = |x: Coord, y: Coord| match orient & 3 {
        0 => Point::new(x, y),
        1 => Point::new(-y, x),
        2 => Point::new(-x, -y),
        _ => Point::new(y, -x),
    };
    let mut r = Rect::new(at + rot(x0, y0), at + rot(x0, y0));
    for (x, y) in [(x1, y0), (x1, y1), (x0, y1)] {
        r.include(at + rot(x, y));
    }
    r
}

/// What the object occupies on the sheet for hit testing and the selection frame – its drawn shape (port body,
/// power-port symbol + name, label text …), not just its anchor point. `None` for objects without such extents.
pub fn extent_box(sheet: &Sheet, o: &SchObject) -> Option<Rect> {
    match o.kind {
        SchKind::PowerPort if o.is_off_sheet_connector() => {
            Some(crate::off_sheet::extent(sheet, o))
        }
        SchKind::PowerPort => {
            // the drawn symbol of the port's Style
            let g = crate::power::glyph(o.style);
            let at = |q: (f64, f64)| {
                let (x, y) = crate::power::to_world(o.orientation, q);
                o.location + Point::new(x, y)
            };
            let mut r = Rect::new(o.location, o.location);
            for st in &g.strokes {
                for q in &st.pts {
                    r.include(at(*q));
                }
            }
            let (name_at, just) = crate::power::name_place(o.style, o.orientation);
            let tp = at(name_at);
            if !o.text.is_empty() {
                r = r.union(text_box(sheet, tp, &o.text, o.font_id, 0, just));
            }
            Some(r)
        }
        SchKind::Port => {
            let (dx, dy) = if o.style >= 4 { (0, 1) } else { (1, 0) };
            let w = if o.radius > 0 { o.radius } else { mil(500.0) };
            // like the painter: a single-point port keeps its stored height, any other is at least 100 mil high
            let h = if o.radius2 > 0 && o.props.flag("SinglePoint") {
                o.radius2
            } else {
                crate::port::height(o)
            } / 2;
            let a = o.location;
            let b = a + Point::new(dx * w, dy * w);
            let (nx, ny) = (-dy * h, dx * h);
            let mut r = Rect::new(a + Point::new(nx, ny), a - Point::new(nx, ny));
            r.include(b + Point::new(nx, ny));
            r.include(b - Point::new(nx, ny));
            Some(r)
        }
        SchKind::SheetEntry => {
            let at = sheet_entry_point(sheet, o)?;
            // the measured body inside the symbol + the name 50 mil after it, like the painter (crate::sheet_entry)
            let look = crate::sheet_entry::look(o, at);
            let mut r = Rect::new(at, at);
            for q in &look.body.outline {
                r.include(*q);
            }
            if !o.name.is_empty() {
                let font = o
                    .props
                    .get_i64("TextFontID")
                    .unwrap_or(1)
                    .clamp(1, u16::MAX as i64) as u16;
                r = r.union(text_box(
                    sheet,
                    look.text_at,
                    &o.name,
                    font,
                    look.text_orient,
                    look.text_just,
                ));
            }
            Some(r)
        }
        SchKind::ParameterSet => {
            // the measured look (crate::directive): strokes + the label of a Large set
            let look = crate::directive::look(sheet, o);
            let mut r = look.bbox;
            if let Some((at, just)) = look.label {
                r = r.union(text_box(sheet, at, &o.name, 1, 0, just));
            }
            Some(r)
        }
        SchKind::NoErc => Some(crate::noerc::look(o).bbox),
        SchKind::CompileMask => o.corner.map(|c| Rect::new(o.location, c)),
        SchKind::Junction => Some(Rect::new(o.location, o.location).inflate(mil(20.0))),
        SchKind::NetLabel => Some(crate::net_label::extent(sheet, o)),
        SchKind::Label
        | SchKind::Designator
        | SchKind::Parameter
        | SchKind::SheetName
        | SchKind::SheetFileName => Some(text_box(
            sheet,
            o.location,
            &sheet.designator_shown(o),
            o.font_id,
            o.orientation,
            o.justification,
        )),
        _ => None,
    }
}

/// Hot spot of a sheet entry on its sheet symbol's edge (side 0 left, 1 right, 2 top, 3 bottom; `radius` =
/// DistanceFromTop). The entry's own location is not used.
pub fn sheet_entry_point(sheet: &Sheet, e: &SchObject) -> Option<Point> {
    let sym = e.owner.and_then(|s| sheet.get(s))?;
    let c = sym.corner?;
    Some(match e.style {
        1 => Point::new(c.x, sym.location.y - e.radius),
        2 => Point::new(sym.location.x + e.radius, sym.location.y),
        3 => Point::new(sym.location.x + e.radius, c.y),
        _ => Point::new(sym.location.x, sym.location.y - e.radius),
    })
}

/// Visible text children of a part / sheet symbol (designator, parameters) – they select themselves.
fn is_own_text(sheet: &Sheet, o: &SchObject) -> bool {
    o.owner.is_some()
        && !o.deleted
        && !o.hidden
        && !o.text.is_empty()
        && matches!(
            o.kind,
            SchKind::Designator | SchKind::Parameter | SchKind::SheetName | SchKind::SheetFileName
        )
        && sheet.child_visible(o)
        && o.owner
            .and_then(|w| sheet.get(w))
            .is_some_and(|w| w.owner.is_none())
}

fn seg_hit(p: Point, pts: &[Point], t2: f64) -> bool {
    pts.windows(2).any(|w| seg_dist2(p, w[0], w[1]) <= t2)
}

/// `p` on the drawn graphics of a part / sheet symbol (body shapes and pins + `tol`; texts excluded).
fn body_hit(sheet: &Sheet, id: SchId, p: Point, tol: Coord, depth: u8) -> bool {
    let t2 = (tol as f64).powi(2);
    for c in sheet.children(id) {
        if c.deleted || c.hidden || c.kind.is_non_graphical() || !sheet.child_visible(c) {
            continue;
        }
        let hit = match c.kind {
            SchKind::Designator
            | SchKind::Parameter
            | SchKind::SheetName
            | SchKind::SheetFileName => false,
            SchKind::Pin => seg_dist2(p, c.location, c.pin_end()) <= t2,
            SchKind::Line | SchKind::Polyline | SchKind::Bezier | SchKind::Wire | SchKind::Bus => {
                let pts: Vec<Point> = if c.points.is_empty() {
                    c.corner.map(|k| vec![c.location, k]).unwrap_or_default()
                } else {
                    c.points.clone()
                };
                seg_hit(p, &pts, t2)
            }
            SchKind::Label => extent_box(sheet, c).is_some_and(|r| r.inflate(tol).contains(p)),
            _ => own_box(c).inflate(tol).contains(p),
        };
        if hit || (depth < 4 && body_hit(sheet, c.id, p, tol, depth + 1)) {
            return true;
        }
    }
    false
}

/// Topmost selectable object under `p` (world), `tol` = pick tolerance (world units).
///
/// Ports, power ports and labels are hit on their drawn shape (not only the anchor
/// point); a part is hit only on its graphics and pins (+ tolerance), not on its bounding box; a visible designator /
/// parameter text selects itself (its id is returned, its part stays put when it is dragged).
/// The root part of a LIBRARY component document (a sheet without a page size whose only top-level part owns every
/// primitive): in the library editor its pins, graphics and texts are edited one by one, so they count as top-level
/// objects for picking and area selection.
pub fn lib_root(sheet: &Sheet) -> Option<SchId> {
    if sheet.width != 0 || sheet.height != 0 {
        return None;
    }
    let mut roots = sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none() && o.kind == SchKind::Component);
    let r = roots.next()?;
    roots.next().is_none().then_some(r.id)
}

pub fn pick(sheet: &Sheet, p: Point, tol: Coord) -> Option<SchId> {
    pick_where(sheet, p, tol, &|_| true)
}

/// [`pick`] limited to objects `allow` accepts (Selection Filter): an object that is not allowed
/// is skipped and the next candidate under `p` wins.
pub fn pick_where(
    sheet: &Sheet,
    p: Point,
    tol: Coord,
    allow: &dyn Fn(&SchObject) -> bool,
) -> Option<SchId> {
    let t2 = (tol as f64).powi(2);
    let root = lib_root(sheet);
    // 1) line-like and point-like objects, topmost (last drawn) first
    for o in sheet.objects.iter().rev() {
        if (o.owner.is_some() && o.owner != root)
            || o.kind.is_non_graphical()
            || o.deleted
            || !allow(o)
        {
            continue;
        }
        let hit = match o.kind {
            SchKind::Wire
            | SchKind::Bus
            | SchKind::Line
            | SchKind::Polyline
            | SchKind::BusEntry => {
                let pts: Vec<Point> = if o.points.is_empty() {
                    o.corner.map(|c| vec![o.location, c]).unwrap_or_default()
                } else {
                    o.points.clone()
                };
                seg_hit(p, &pts, t2)
            }
            SchKind::Component | SchKind::SheetSymbol => false,
            _ => match extent_box(sheet, o) {
                Some(r) => r.inflate(tol).contains(p) || own_box(o).inflate(tol).contains(p),
                None => own_box(o).inflate(tol).contains(p),
            },
        };
        if hit {
            return Some(o.id);
        }
    }
    // 1b) sheet entries select themselves (they drag along their symbol's edge)
    for o in sheet.objects.iter().rev() {
        if o.kind == SchKind::SheetEntry
            && !o.deleted
            && allow(o)
            && extent_box(sheet, o).is_some_and(|r| r.inflate(tol / 2).contains(p))
        {
            return Some(o.id);
        }
    }
    // 2) designator / parameter texts of parts (they select themselves)
    for o in sheet.objects.iter().rev() {
        if is_own_text(sheet, o)
            && allow(o)
            && extent_box(sheet, o).is_some_and(|r| r.inflate(tol / 2).contains(p))
        {
            return Some(o.id);
        }
    }
    // 3) part bodies on their graphics + pins; sheet symbols on their box (smallest wins – nested parts)
    sheet
        .objects
        .iter()
        .filter(|o| {
            !o.deleted
                && o.owner.is_none()
                && Some(o.id) != root
                && matches!(o.kind, SchKind::Component | SchKind::SheetSymbol)
                && allow(o)
        })
        .filter(|o| match o.kind {
            SchKind::Component => body_hit(sheet, o.id, p, tol, 0),
            _ => object_box(sheet, o.id).inflate(tol / 2).contains(p),
        })
        .map(|o| (object_box(sheet, o.id), o.id))
        .min_by_key(|(r, _)| (r.width() as i128) * (r.height() as i128))
        .map(|(_, id)| id)
}

/// Every object under `p` that `allow` accepts, in the order a plain click takes them ([`pick_where`] first, then the
/// next one with the earlier ones left out) – the overlap chooser.
pub fn pick_all_where(
    sheet: &Sheet,
    p: Point,
    tol: Coord,
    allow: &dyn Fn(&SchObject) -> bool,
) -> Vec<SchId> {
    let mut out: Vec<SchId> = Vec::new();
    while out.len() < 64 {
        let seen = out.clone();
        match pick_where(sheet, p, tol, &|o| allow(o) && !seen.contains(&o.id)) {
            Some(id) => out.push(id),
            None => break,
        }
    }
    out
}

/// Grip of a wire / bus under `p`: `[k]` = vertex k (within `tol`), `[k, k + 1]` = segment k; vertices win.
pub fn wire_grip(o: &SchObject, p: Point, tol: Coord) -> Option<Vec<usize>> {
    let t2 = (tol as f64).powi(2);
    let d2 = |a: Point| ((a.x - p.x) as f64).powi(2) + ((a.y - p.y) as f64).powi(2);
    if let Some(k) = (0..o.points.len()).find(|k| d2(o.points[*k]) <= t2) {
        return Some(vec![k]);
    }
    let n = o.points.len();
    o.points
        .windows(2)
        .position(|w| seg_dist2(p, w[0], w[1]) <= t2)
        .map(|k| vec![k, k + 1])
        .or_else(|| {
            // a polygon's closing edge (last → first vertex)
            (o.kind == SchKind::Polygon
                && n >= 3
                && seg_dist2(p, o.points[n - 1], o.points[0]) <= t2)
                .then(|| vec![n - 1, 0])
        })
}

/// Kinds whose vertices are edited by handles when one of them is selected (wire, bus, graphic line, polygon).
pub fn has_vertex_handles(k: SchKind) -> bool {
    matches!(
        k,
        SchKind::Wire | SchKind::Bus | SchKind::Polyline | SchKind::Polygon
    )
}

/// Default pick tolerance: 4 px at the current zoom, at least 2 mil.
pub fn tolerance(view: &View) -> Coord {
    ((4.0 / view.scale) as Coord).max(mil(2.0))
}

/// Selection overlay: dashed-looking box around each selected object.
pub fn paint_selection(painter: &Painter, view: &View, sheet: &Sheet, ids: &[SchId]) {
    for id in ids {
        let r = match sheet.get(*id).and_then(|o| extent_box(sheet, o)) {
            Some(e) => e.union(object_box(sheet, *id)),
            None => object_box(sheet, *id),
        }
        .inflate(mil(10.0));
        let a = view.to_screen(r.min);
        let b = view.to_screen(r.max);
        painter.rect_stroke(
            egui::Rect::from_two_pos(a, b).expand(2.0),
            0.0,
            Stroke::new(1.5, Color32::from_rgb(0, 160, 255)),
            egui::StrokeKind::Outside,
        );
    }
}

/// Segment `a`–`b` crosses or lies in the axis-aligned box `r` (Liang–Barsky clip).
fn seg_touches_rect(a: Point, b: Point, r: &Rect) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let (x0, y0) = (a.x as f64, a.y as f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, x0 - r.min.x as f64),
        (dx, r.max.x as f64 - x0),
        (-dy, y0 - r.min.y as f64),
        (dy, r.max.y as f64 - y0),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// Area selection (RefEDA rubber band): the top-level objects that lie fully inside `area`
/// (`touching` = false – a left→right drag) or touch it (`touching` = true – a right→left "crossing" drag). Wires,
/// buses and lines count on their segments, everything else on the box the selection frame draws (body + shape, no
/// part texts). Sheet entries are not collected on their own – they come with their sheet symbol.
pub fn in_area(sheet: &Sheet, area: Rect, touching: bool) -> Vec<SchId> {
    let inside = |r: &Rect| {
        r.min.x >= area.min.x
            && r.min.y >= area.min.y
            && r.max.x <= area.max.x
            && r.max.y <= area.max.y
    };
    let mut out = Vec::new();
    let root = lib_root(sheet);
    for o in &sheet.objects {
        if o.deleted
            || (o.owner.is_some() && o.owner != root)
            || Some(o.id) == root
            || o.kind.is_non_graphical()
        {
            continue;
        }
        let pts: Vec<Point> = match o.kind {
            SchKind::Wire
            | SchKind::Bus
            | SchKind::Line
            | SchKind::Polyline
            | SchKind::BusEntry => {
                if o.points.is_empty() {
                    o.corner.map(|c| vec![o.location, c]).unwrap_or_default()
                } else {
                    o.points.clone()
                }
            }
            _ => Vec::new(),
        };
        let hit = if !pts.is_empty() {
            if touching {
                pts.len() == 1 && area.contains(pts[0])
                    || pts.windows(2).any(|w| seg_touches_rect(w[0], w[1], &area))
            } else {
                pts.iter().all(|p| area.contains(*p))
            }
        } else {
            let b = match extent_box(sheet, o) {
                Some(e) => e.union(object_box(sheet, o.id)),
                None => object_box(sheet, o.id),
            };
            if touching {
                b.intersects(&area)
            } else {
                inside(&b)
            }
        };
        if hit {
            out.push(o.id);
        }
    }
    out
}
