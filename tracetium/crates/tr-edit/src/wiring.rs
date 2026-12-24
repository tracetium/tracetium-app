//! Wire placement modes (QUEUE Q-017, P-schematic-0054): 90 Degree, 45 Degree, Any Angle and Auto Wire, the
//! Start / End corner sub-mode of the first two (Space) and the point-to-point router behind Auto Wire.
//!
//! [`click_points`] answers "which vertices does one click add" for every mode; the editor keeps the vertices of each
//! click together so Backspace removes the whole last segment ([`undo_segment`]).
//!
//! The Auto Wire router ([`auto_route`]) is a grid A* search on the snap grid: component bodies (body graphics + pins
//! of the shown part) and sheet symbols are obstacles, other electrical hot spots are never touched (that would make
//! a connection), running along an existing wire or bus is forbidden (it would merge nets) and crossing one costs
//! extra (the reference tool's "avoid cutting wires" slider – its scale is UNVERIFIED, one middle value is used).
//! Bends cost extra so the route has few corners. The search gives up after `timeout` (reference default 3 s);
//! the caller then falls back to a 90° corner.
//!
//! Licence: MIT OR Apache-2.0.

use crate::{connection_points, on_segment};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::time::{Duration, Instant};
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{Coord, Point, Rect};

/// Wire / bus placement mode, cycled by Shift+Space while placing (status bar shows it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WireMode {
    /// Horizontal + vertical segments (factory default).
    #[default]
    Ortho90,
    /// One orthogonal and one 45° segment per click.
    Diag45,
    /// One straight segment per click, any direction.
    AnyAngle,
    /// The point-to-point router finds the path ([`auto_route`]).
    Auto,
}

impl WireMode {
    /// Shift+Space order: 90 → 45 → Any Angle → Auto Wire → 90.
    pub fn next(self) -> WireMode {
        match self {
            WireMode::Ortho90 => WireMode::Diag45,
            WireMode::Diag45 => WireMode::AnyAngle,
            WireMode::AnyAngle => WireMode::Auto,
            WireMode::Auto => WireMode::Ortho90,
        }
    }
    /// Name shown in the status bar / Properties.
    pub fn label(self, corner_end: bool) -> &'static str {
        match (self, corner_end) {
            (WireMode::Ortho90, false) => "90 Degree Start",
            (WireMode::Ortho90, true) => "90 Degree End",
            (WireMode::Diag45, false) => "45 Degree Start",
            (WireMode::Diag45, true) => "45 Degree End",
            (WireMode::AnyAngle, _) => "Any Angle",
            (WireMode::Auto, _) => "Auto Wire",
        }
    }
    /// Space switches Start / End only in the 90 and 45 degree modes.
    pub fn has_sub_mode(self) -> bool {
        matches!(self, WireMode::Ortho90 | WireMode::Diag45)
    }
}

/// The corner between `from` and `to` for the 90 / 45 degree modes (`None` = straight, no corner needed).
/// `corner_end = false` (Start): the horizontal (90) / orthogonal (45) leg comes first; `true` (End): it comes last.
pub fn corner(mode: WireMode, corner_end: bool, from: Point, to: Point) -> Option<Point> {
    let c = match mode {
        WireMode::Ortho90 => {
            if corner_end {
                Point::new(from.x, to.y)
            } else {
                Point::new(to.x, from.y)
            }
        }
        WireMode::Diag45 => {
            if corner_end {
                diag_corner(to, from)
            } else {
                diag_corner(from, to)
            }
        }
        WireMode::AnyAngle | WireMode::Auto => return None,
    };
    (c != from && c != to).then_some(c)
}

/// From `a`, the orthogonal leg that leaves exactly a 45° (or straight) leg to `b`.
fn diag_corner(a: Point, b: Point) -> Point {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax >= ay {
        Point::new(a.x + dx.signum() * (ax - ay), a.y)
    } else {
        Point::new(a.x, a.y + dy.signum() * (ay - ax))
    }
}

/// Vertices one click adds after `from` (the last placed vertex) when the cursor is at `to`. Auto Wire routes with
/// [`auto_route`] on `sheet` (`timeout` – reference default 3 s) and falls back to a 90° Start corner when no route is
/// found. Empty when the click adds nothing (`to == from`).
pub fn click_points(
    mode: WireMode,
    corner_end: bool,
    from: Point,
    to: Point,
    sheet: &Sheet,
    timeout: Duration,
) -> Vec<Point> {
    if from == to {
        return Vec::new();
    }
    if mode == WireMode::Auto {
        if let Some(r) = auto_route(sheet, from, to, timeout) {
            return r.into_iter().skip(1).collect();
        }
        return click_points(WireMode::Ortho90, false, from, to, sheet, timeout);
    }
    let mut v = Vec::new();
    if let Some(c) = corner(mode, corner_end, from, to) {
        v.push(c);
    }
    v.push(to);
    v
}

/// One click of Place › Wire (`bus`: Place › Bus) at `to`: the vertices it adds after `from` and whether it ends the
/// line ([`ends_line`]). A click that ends nothing fixes only the first of the two shown segments, the second one
/// follows the cursor on (measured in RefEDA in the 90° mode, Q-477; UNVERIFIED for 45°).
pub fn place_click(
    (mode, corner_end): (WireMode, bool),
    from: Point,
    to: Point,
    sheet: &Sheet,
    bus: bool,
    timeout: Duration,
) -> (Vec<Point>, bool) {
    let mut add = click_points(mode, corner_end, from, to, sheet, timeout);
    let ends = !add.is_empty() && ends_line(sheet, to, bus);
    if !ends && mode.has_sub_mode() {
        add.truncate(1);
    }
    (add, ends)
}

/// Does a click at `p` end the wire (`bus`: the bus) being placed? Measured in RefEDA (Q-477): a wire ends on every
/// electrical point of another object – anywhere on a wire or bus, the end of a shown pin, a port end, sheet entry,
/// power port, net label, No ERC marker, bus entry and harness entry; a bus ends on another bus, a bus label and a port
/// with a bus name, not on a wire. The command itself goes on. UNVERIFIED: a sheet entry with a bus name as the end of
/// a bus.
pub fn ends_line(sheet: &Sheet, p: Point, bus: bool) -> bool {
    let at = |o: &SchObject| connection_points(sheet, o).contains(&p);
    let on = |o: &SchObject| o.points.windows(2).any(|w| on_segment(p, w[0], w[1]));
    let many = |name: &str| !bus || tr_conn::bus_elements(name).is_some();
    sheet.live().any(|o| match o.kind {
        SchKind::Bus => on(o),
        SchKind::Wire => !bus && on(o),
        SchKind::NetLabel => at(o) && many(&o.text),
        SchKind::Port => at(o) && many(&o.name),
        SchKind::Pin | SchKind::SheetEntry | SchKind::PowerPort | SchKind::BusEntry => {
            !bus && at(o)
        }
        SchKind::NoErc => !bus && o.location == p,
        _ => false,
    }) || (!bus && tr_conn::harness_entry_points(sheet).contains(&p))
}

/// Backspace while placing: drop the vertices of the last click (`marks` = vertex counts before each click). The
/// start point always stays. Returns true when something was removed.
pub fn undo_segment(pts: &mut Vec<Point>, marks: &mut Vec<usize>) -> bool {
    if pts.len() <= 1 {
        marks.clear();
        return false;
    }
    let keep = loop {
        match marks.pop() {
            Some(m) if m >= 1 && m < pts.len() => break m,
            Some(_) => continue,
            None => break pts.len() - 1,
        }
    };
    pts.truncate(keep.max(1));
    true
}

/// Obstacles the router keeps out of: the box of each component's shown body graphics and pins, and sheet symbols.
pub fn route_obstacles(sheet: &Sheet) -> Vec<Rect> {
    let mut boxes: HashMap<tr_model::sch::SchId, Rect> = HashMap::new();
    let mut out = Vec::new();
    for o in sheet.live() {
        if o.kind == SchKind::SheetSymbol {
            if let Some(c) = o.corner {
                // location and corner = two opposite corners (as the painter draws it)
                out.push(Rect::new(o.location, c));
            }
            continue;
        }
        let Some(owner) = o.owner else { continue };
        if !sheet
            .get(owner)
            .is_some_and(|p| p.kind == SchKind::Component)
            || !sheet.child_visible(o)
        {
            continue;
        }
        let mut pts: Vec<Point> = Vec::new();
        match o.kind {
            SchKind::Pin => {
                pts.push(o.location);
                pts.push(o.pin_end());
            }
            SchKind::Rectangle | SchKind::RoundRect | SchKind::Line => {
                pts.push(o.location);
                pts.extend(o.corner);
            }
            SchKind::Polyline | SchKind::Polygon | SchKind::Bezier => pts.extend(&o.points),
            SchKind::Ellipse | SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart => {
                let r = o.radius.max(o.radius2);
                pts.push(Point::new(o.location.x - r, o.location.y - r));
                pts.push(Point::new(o.location.x + r, o.location.y + r));
            }
            _ => {}
        }
        if pts.is_empty() {
            continue;
        }
        let e = boxes
            .entry(owner)
            .or_insert_with(|| Rect::new(pts[0], pts[0]));
        for p in pts {
            e.include(p);
        }
    }
    out.extend(boxes.into_values());
    out
}

const STEP_COST: u64 = 10;
const BEND_COST: u64 = 30;
/// Crossing an existing wire / bus (the middle of the reference "avoid cutting wires" slider – UNVERIFIED scale).
const CROSS_COST: u64 = 60;
/// More cells than this and the search uses a coarser multiple of the snap grid.
const MAX_CELLS: i64 = 400_000;

/// Point-to-point router (Auto Wire): an orthogonal path `from` → `to` (both included, only the corner points in
/// between) around component bodies and sheet symbols, never along an existing wire / bus, never through another
/// electrical hot spot. `None` when there is no such path in the search window or `timeout` ran out.
pub fn auto_route(sheet: &Sheet, from: Point, to: Point, timeout: Duration) -> Option<Vec<Point>> {
    if from == to {
        return Some(vec![from]);
    }
    let deadline = Instant::now() + timeout;
    let obstacles = route_obstacles(sheet);
    // the sheet's snap grid (100 mil when the file has none – as the editor snaps)
    let mut grid = if sheet.snap_grid > 0 {
        sheet.snap_grid
    } else {
        tr_model::units::mil(100.0)
    };
    // the search works on a lattice through `from`; `to` must be on it
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let g = gcd(gcd(dx.abs(), dy.abs()), grid);
    grid = if g > 0 { g } else { grid };
    // search window: both ends and the obstacles near them, with a margin
    let mut win = Rect::new(from, to);
    let margin0 = (dx.abs().max(dy.abs()) / 2).max(grid * 10);
    let near = win.inflate(margin0);
    for r in &obstacles {
        if near.intersects(r) {
            win = win.union(*r);
        }
    }
    let margin = grid * 4;
    win = win.inflate(margin);
    // coarser lattice for very large windows, as long as both ends stay on it
    let mut step = grid;
    while ((win.max.x - win.min.x) / step + 1) * ((win.max.y - win.min.y) / step + 1) > MAX_CELLS {
        let s2 = step * 2;
        if dx % s2 != 0 || dy % s2 != 0 {
            break;
        }
        step = s2;
    }
    if ((win.max.x - win.min.x) / step + 1) * ((win.max.y - win.min.y) / step + 1) > MAX_CELLS * 4 {
        return None;
    }
    let ix0 = (win.min.x - from.x).div_euclid(step);
    let iy0 = (win.min.y - from.y).div_euclid(step);
    let ix1 = (win.max.x - from.x).div_euclid(step) + 1;
    let iy1 = (win.max.y - from.y).div_euclid(step) + 1;
    let at = |i: i64, j: i64| Point::new(from.x + i * step, from.y + j * step);
    let goal = (dx / step, dy / step);

    let blocked_pt =
        |p: Point| -> bool { p != from && p != to && obstacles.iter().any(|r| r.contains(p)) };
    // other electrical hot spots (pin ends, labels, ports, wire vertices …) – never visit them
    let hot: HashSet<(Coord, Coord)> = crate::electrical_hotspots(sheet)
        .into_iter()
        .filter(|p| *p != from && *p != to)
        .map(|p| (p.x, p.y))
        .collect();
    let segs: Vec<(Point, Point)> = sheet
        .live()
        .filter(|o| matches!(o.kind, SchKind::Wire | SchKind::Bus))
        .flat_map(|o| {
            o.points
                .windows(2)
                .map(|w| (w[0], w[1]))
                .collect::<Vec<_>>()
        })
        .collect();
    let on_seg = |p: Point, a: Point, b: Point| -> bool {
        let cross =
            (b.x - a.x) as i128 * (p.y - a.y) as i128 - (b.y - a.y) as i128 * (p.x - a.x) as i128;
        cross == 0
            && p.x >= a.x.min(b.x)
            && p.x <= a.x.max(b.x)
            && p.y >= a.y.min(b.y)
            && p.y <= a.y.max(b.y)
    };
    // moving p → q: forbidden when both lie on one existing segment (overlap = connection); a crossing costs extra
    let move_cost = |p: Point, q: Point| -> Option<u64> {
        let mut c = 0;
        for (a, b) in &segs {
            let (pp, qq) = (on_seg(p, *a, *b), on_seg(q, *a, *b));
            if pp && qq {
                return None;
            }
            if qq && q != to {
                c += CROSS_COST;
            }
        }
        Some(c)
    };

    // A* over (cell, incoming direction)
    type Node = (i64, i64, u8);
    // (estimated total, cost so far, cell x, cell y, incoming direction – 4 = none)
    type OpenEntry = (u64, u64, i64, i64, u8);
    let h = |i: i64, j: i64| ((i - goal.0).abs() + (j - goal.1).abs()) as u64 * STEP_COST;
    let dirs: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let mut open: BinaryHeap<Reverse<OpenEntry>> = BinaryHeap::new();
    let mut best: HashMap<Node, u64> = HashMap::new();
    let mut prev: HashMap<Node, Node> = HashMap::new();
    for d in 0..4u8 {
        best.insert((0, 0, d), 0);
    }
    open.push(Reverse((h(0, 0), 0, 0, 0, 4)));
    let mut found: Option<Node> = None;
    let mut n = 0u64;
    while let Some(Reverse((_, g0, i, j, d))) = open.pop() {
        n += 1;
        if n.is_multiple_of(4096) && Instant::now() > deadline {
            return None;
        }
        if (i, j) == goal {
            found = Some((i, j, d));
            break;
        }
        if d < 4 && best.get(&(i, j, d)).is_some_and(|b| *b < g0) {
            continue;
        }
        let p = at(i, j);
        for (k, (ddx, ddy)) in dirs.iter().enumerate() {
            let (ni, nj) = (i + ddx, j + ddy);
            if ni < ix0 || ni > ix1 || nj < iy0 || nj > iy1 {
                continue;
            }
            let q = at(ni, nj);
            if blocked_pt(q) || hot.contains(&(q.x, q.y)) {
                continue;
            }
            // a step of a coarse lattice must not jump over an obstacle edge or a hot spot either
            if step > grid && blocked_between(p, q, grid, &blocked_pt, &hot) {
                continue;
            }
            let Some(mc) = move_cost(p, q) else { continue };
            let bend = if d < 4 && d as usize != k {
                BEND_COST
            } else {
                0
            };
            let ng = g0 + STEP_COST + bend + mc;
            let key = (ni, nj, k as u8);
            if best.get(&key).is_none_or(|b| ng < *b) {
                best.insert(key, ng);
                prev.insert(key, (i, j, d));
                open.push(Reverse((ng + h(ni, nj), ng, ni, nj, k as u8)));
            }
        }
    }
    let mut node = found?;
    let mut cells = vec![(node.0, node.1)];
    while let Some(p) = prev.get(&node) {
        cells.push((p.0, p.1));
        node = *p;
    }
    cells.reverse();
    // keep the ends and the corners
    let mut out = vec![at(cells[0].0, cells[0].1)];
    for w in cells.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        if (b.0 - a.0, b.1 - a.1) != (c.0 - b.0, c.1 - b.1) {
            out.push(at(b.0, b.1));
        }
    }
    let last = cells[cells.len() - 1];
    out.push(at(last.0, last.1));
    Some(out)
}

fn blocked_between(
    p: Point,
    q: Point,
    grid: Coord,
    blocked: &impl Fn(Point) -> bool,
    hot: &HashSet<(Coord, Coord)>,
) -> bool {
    let (sx, sy) = ((q.x - p.x).signum() * grid, (q.y - p.y).signum() * grid);
    let mut r = Point::new(p.x + sx, p.y + sy);
    while r != q {
        if blocked(r) || hot.contains(&(r.x, r.y)) {
            return true;
        }
        r = Point::new(r.x + sx, r.y + sy);
    }
    false
}

fn gcd(a: Coord, b: Coord) -> Coord {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
