//! Realistic synthetic boards: components placed without overlap, signal
//! nets routed on a grid (A*, Manhattan, layer changes through vias), a GND
//! plane on the first inner layer and GND fan-out vias. Correct by
//! construction for the clearance it was built for ([`RoutedSpec::clearance`]):
//! no clearance violations, no shorts; unroutable connections stay open and
//! are counted. Deterministic for a seed. Used for realistic check / pour
//! numbers (the random [`crate::synth::generate`] board has thousands of
//! crossings).
//!
//! Grid model (pitch `G` = 0.6 mm, tracks 0.2 mm on cell centres):
//! * SMD pad 0.4 × 0.8 mm on one cell, owning its two long-axis neighbours;
//! * through pad ⌀1.0 mm (drill 0.6), via ⌀0.5 mm (drill 0.25): own the 3×3
//!   block around them on every layer (vias: only if no other-net pad / via
//!   is in that block, so a track may still pass next to a via);
//! * a cell is passable for a net if free or owned by that net.
//!
//! Worst cases on the grid: track–track 0.4 mm, track–SMD pad 0.3 mm,
//! track–via 0.25 mm (diagonal neighbour of a via block), pad–pad ≥ 0.4 mm.
//! [`RoutedSpec::clearance`] = 0.2 mm is below all of them.

use crate::synth::{Rng, Synth};
use std::collections::BinaryHeap;
use tr_model::{
    Board, ConnectStyle, Contour, Hole, Layer, NetId, PadShape, PadShapeKind, Point, PourSettings,
    Rect, RuleKind, Scope, Side,
};

/// Grid pitch.
pub const G: i64 = 60_000_000; // 0.6 mm
const UM: i64 = 100_000;
const MM: i64 = 100_000_000;

#[derive(Clone, Debug)]
pub struct RoutedSpec {
    /// Board edge length (square board), 4 copper layers.
    pub size: i64,
    /// Number of pads (components of 10 pads).
    pub pads: usize,
    /// Share of through-hole components.
    pub tht: f64,
    /// Share of SMD components on the bottom side.
    pub bottom: f64,
    /// Share of GND pads.
    pub gnd: f64,
    /// Pads per signal net (min, max).
    pub net_pads: (usize, usize),
    /// Clearance rule written into the board (all pairs).
    pub clearance: i64,
    /// Add GND pours (inner layer 1 whole board, top and bottom).
    pub pours: bool,
    /// Split every run into collinear tracks of at most this length (model
    /// units along the longer axis; 0 = one track per run). Routed boards
    /// carry many short collinear segments; this reaches the lane goal's
    /// 10 000-track board without changing the copper.
    pub seg_len: i64,
    pub seed: u64,
}

impl RoutedSpec {
    /// Budget-sized routed board: 4 layers, 100 × 100 mm, 2 000 pads.
    pub fn budget() -> Self {
        RoutedSpec {
            size: 100 * MM,
            pads: 2000,
            tht: 0.1,
            bottom: 0.4,
            gnd: 0.15,
            net_pads: (2, 4),
            clearance: 200 * UM,
            pours: true,
            seg_len: 0,
            seed: 0x5EED,
        }
    }

    /// The budget board with runs split into ≤ 0.4 mm tracks: > 10 000 track
    /// segments (the lane goal's board), same copper as [`RoutedSpec::budget`].
    pub fn dense() -> Self {
        RoutedSpec {
            seg_len: 2 * G / 3,
            ..Self::budget()
        }
    }
}

/// What the generator built.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteStats {
    pub components: usize,
    pub pads: usize,
    pub nets: usize,
    pub connections: usize,
    pub routed: usize,
    pub failed: usize,
    /// Nets with at least one failed connection (each is open).
    pub failed_nets: usize,
    pub tracks: usize,
    pub vias: usize,
    pub fanouts: usize,
}

/// (layer, from cell, to cell, net key)
type GridTrack = (usize, (i64, i64), (i64, i64), u32);

const LAYERS: usize = 4;
const PLANE: usize = 1; // inner layer reserved for the GND plane
const ROUTE_LAYERS: [usize; 3] = [0, 2, 3];

struct Grid {
    n: i64,
    origin: i64,
    /// owner per (layer, cell): 0 = free, net raw + 1
    own: Vec<u32>,
    /// pad or via (not passable next to a new via of another net)
    fat: Vec<bool>,
    /// through pad or via at the cell (layer changes there need no new via)
    thru: Vec<bool>,
    /// component placement per side (0 top, 1 bottom)
    placed: [Vec<bool>; 2],
}

impl Grid {
    fn idx(&self, l: usize, x: i64, y: i64) -> usize {
        (l as i64 * self.n * self.n + y * self.n + x) as usize
    }
    fn inside(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && x < self.n && y < self.n
    }
    fn pt(&self, x: i64, y: i64) -> Point {
        Point::new(self.origin + x * G, self.origin + y * G)
    }
    fn free_for(&self, l: usize, x: i64, y: i64, net: u32) -> bool {
        self.inside(x, y) && {
            let o = self.own[self.idx(l, x, y)];
            o == 0 || o == net
        }
    }
    fn claim(&mut self, l: usize, x: i64, y: i64, net: u32, fat: bool) {
        if self.inside(x, y) {
            let i = self.idx(l, x, y);
            self.own[i] = net;
            self.fat[i] |= fat;
        }
    }
    /// A via of `net` fits at (x, y): its cell is free or same-net on every
    /// layer and no other-net pad / via lies in its 3×3 block (other-net
    /// tracks orthogonally next to it keep 0.6 − 0.25 − 0.1 = 0.25 mm).
    fn via_ok(&self, x: i64, y: i64, net: u32) -> bool {
        for l in 0..LAYERS {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (cx, cy) = (x + dx, y + dy);
                    if !self.inside(cx, cy) {
                        return false;
                    }
                    let i = self.idx(l, cx, cy);
                    let o = self.own[i];
                    if o != 0 && o != net && (self.fat[i] || (dx == 0 && dy == 0)) {
                        return false;
                    }
                }
            }
        }
        true
    }
    fn claim_via(&mut self, x: i64, y: i64, net: u32) {
        let c = (y * self.n + x) as usize;
        self.thru[c] = true;
        for l in 0..LAYERS {
            self.claim(l, x, y, net, true);
            for (dx, dy) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (cx, cy) = (x + dx, y + dy);
                if self.inside(cx, cy) && self.own[self.idx(l, cx, cy)] == 0 {
                    self.claim(l, cx, cy, net, false);
                }
            }
        }
    }
}

/// Footprint pad: cell offset and whether it is through-hole.
struct Fp {
    w: i64,
    h: i64,
    pads: Vec<(i64, i64)>,
}

fn footprint(tht: bool, vertical: bool) -> Fp {
    // SMD: 2 × 5 pads, pitch 2 cells, rows 4 cells apart (+ long-axis cells);
    // THT: 2 × 5 pads, pitch 3 cells, rows 5 apart (+ 3×3 blocks)
    let (pitch, rows) = if tht { (3, 5) } else { (2, 4) };
    let mut pads = Vec::new();
    for r in 0..2 {
        for i in 0..5 {
            pads.push((1 + i * pitch, 1 + r * rows));
        }
    }
    let (w, h) = (2 + 4 * pitch + 1, 2 + rows + 1);
    if vertical {
        Fp {
            w: h,
            h: w,
            pads: pads.into_iter().map(|(x, y)| (y, x)).collect(),
        }
    } else {
        Fp { w, h, pads }
    }
}

/// Generate a routed board. See the module docs.
pub fn generate_routed(spec: &RoutedSpec) -> (Synth, RouteStats) {
    let mut r = Rng::new(spec.seed);
    let mut st = RouteStats::default();
    let margin = 3 * MM;
    let n = (spec.size - 2 * margin) / G;
    let mut grid = Grid {
        n,
        origin: margin,
        own: vec![0; LAYERS * (n * n) as usize],
        fat: vec![false; LAYERS * (n * n) as usize],
        thru: vec![false; (n * n) as usize],
        placed: [vec![false; (n * n) as usize], vec![false; (n * n) as usize]],
    };
    let mut b = Board::builder(LAYERS as u8, MM * 16 / 10);
    b.outline_rect(Rect::new(
        Point::new(0, 0),
        Point::new(spec.size, spec.size),
    ));
    b.add_rule(
        "clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance {
            gap: spec.clearance,
        },
    );
    let gnd = b.net("GND");

    // ---- placement: first fit over shuffled positions
    struct PadRec {
        cell: (i64, i64),
        layer: Option<usize>, // None = through
        vertical: bool,
        net: Option<NetId>,
        id: tr_model::PadId,
    }
    let mut pads: Vec<PadRec> = Vec::new();
    let mut positions: Vec<(i64, i64)> = (0..n).flat_map(|y| (0..n).map(move |x| (x, y))).collect();
    for i in (1..positions.len()).rev() {
        let j = r.range(0, i as i64) as usize;
        positions.swap(i, j);
    }
    let mut cursor = [0usize; 2];
    let mut comp = 0;
    while pads.len() < spec.pads {
        let tht = r.chance(spec.tht);
        let side = if tht || !r.chance(spec.bottom) { 0 } else { 1 };
        let vertical = r.chance(0.5);
        let fp = footprint(tht, vertical);
        let sides: &[usize] = if tht {
            &[0, 1]
        } else {
            std::slice::from_ref(&side)
        };
        // margin of one cell around the footprint
        let fits = |g: &Grid, x0: i64, y0: i64| {
            if x0 < 1 || y0 < 1 || x0 + fp.w + 1 > n || y0 + fp.h + 1 > n {
                return false;
            }
            sides.iter().all(|&s| {
                (y0 - 1..y0 + fp.h + 1)
                    .all(|y| (x0 - 1..x0 + fp.w + 1).all(|x| !g.placed[s][(y * n + x) as usize]))
            })
        };
        let mut at = None;
        while cursor[side] < positions.len() {
            let (x0, y0) = positions[cursor[side]];
            if fits(&grid, x0, y0) {
                at = Some((x0, y0));
                break;
            }
            cursor[side] += 1;
        }
        let Some((x0, y0)) = at else { break }; // board full
        for &s in sides {
            for y in y0..y0 + fp.h {
                for x in x0..x0 + fp.w {
                    grid.placed[s][(y * n + x) as usize] = true;
                }
            }
        }
        comp += 1;
        let layer = if tht {
            None
        } else {
            Some(if side == 0 { 0 } else { LAYERS - 1 })
        };
        let cid = b.add_component(
            &format!("U{comp}"),
            if tht { "SYN_DIP10" } else { "SYN_SO10" },
            grid.pt(x0, y0),
            if vertical { 90.0 } else { 0.0 },
            if side == 0 { Side::Top } else { Side::Bottom },
        );
        for (k, (dx, dy)) in fp.pads.iter().enumerate() {
            if pads.len() >= spec.pads {
                break;
            }
            let cell = (x0 + dx, y0 + dy);
            let p = grid.pt(cell.0, cell.1);
            let name = format!("{}", k + 1);
            let id = match layer {
                None => {
                    let kind = if k == 0 {
                        PadShapeKind::Rect
                    } else {
                        PadShapeKind::Round
                    };
                    let shape = PadShape::Simple {
                        kind,
                        size_x: MM,
                        size_y: MM,
                        offset: Point::new(0, 0),
                    };
                    b.add_th_pad(
                        Some(cid),
                        &name,
                        p,
                        shape,
                        Hole::round(600 * UM, true),
                        None,
                    )
                }
                Some(l) => {
                    let (sx, sy) = if vertical {
                        (800 * UM, 400 * UM)
                    } else {
                        (400 * UM, 800 * UM)
                    };
                    let kind = if k % 3 == 0 {
                        PadShapeKind::RoundedRect { radius_pct: 25 }
                    } else {
                        PadShapeKind::Rect
                    };
                    b.add_smd_pad(
                        Some(cid),
                        &name,
                        p,
                        Layer::Copper(l as u8),
                        PadShape::Simple {
                            kind,
                            size_x: sx,
                            size_y: sy,
                            offset: Point::new(0, 0),
                        },
                        None,
                    )
                }
            };
            pads.push(PadRec {
                cell,
                layer,
                vertical,
                net: None,
                id,
            });
        }
    }
    st.components = comp;
    st.pads = pads.len();

    // ---- nets: GND share, the rest grouped with near neighbours
    let mut order: Vec<usize> = (0..pads.len()).collect();
    for i in (1..order.len()).rev() {
        let j = r.range(0, i as i64) as usize;
        order.swap(i, j);
    }
    for &i in &order {
        if r.chance(spec.gnd) {
            pads[i].net = Some(gnd);
        }
    }
    let mut nets: Vec<(NetId, Vec<usize>)> = Vec::new();
    for &i in &order {
        if pads[i].net.is_some() {
            continue;
        }
        let k = r.range(spec.net_pads.0 as i64, spec.net_pads.1 as i64) as usize;
        let c = pads[i].cell;
        let mut cand: Vec<(i64, usize)> = (0..pads.len())
            .filter(|&j| j != i && pads[j].net.is_none())
            .map(|j| {
                (
                    (pads[j].cell.0 - c.0).abs() + (pads[j].cell.1 - c.1).abs(),
                    j,
                )
            })
            .filter(|(d, _)| *d <= 60)
            .collect();
        cand.sort_unstable();
        // skip the very nearest few now and then (nets that leave the component)
        let skip = r.range(0, 3) as usize;
        let members: Vec<usize> = std::iter::once(i)
            .chain(cand.into_iter().skip(skip).take(k - 1).map(|x| x.1))
            .collect();
        let net = b.net(&format!("S{}", nets.len() + 1));
        for &m in &members {
            pads[m].net = Some(net);
        }
        nets.push((net, members));
    }
    st.nets = nets.len();
    for p in &pads {
        b.pad_mut(p.id).unwrap().net = p.net;
    }

    // ---- claim pad cells
    let key = |net: Option<NetId>| net.map(|x| x.0 as u32 + 1).unwrap_or(u32::MAX);
    for p in &pads {
        let k = key(p.net);
        let (x, y) = p.cell;
        match p.layer {
            None => {
                grid.thru[(y * n + x) as usize] = true;
                for l in 0..LAYERS {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            grid.claim(l, x + dx, y + dy, k, dx == 0 && dy == 0);
                        }
                    }
                }
            }
            Some(l) => {
                grid.claim(l, x, y, k, true);
                let (ax, ay) = if p.vertical { (1, 0) } else { (0, 1) };
                grid.claim(l, x + ax, y + ay, k, true);
                grid.claim(l, x - ax, y - ay, k, true);
            }
        }
    }

    // ---- GND fan-out: SMD GND pads get a via one or two cells away
    let mut vias: Vec<((i64, i64), u32)> = Vec::new();
    let mut tracks: Vec<GridTrack> = Vec::new();
    let kg = key(Some(gnd));
    for p in pads.iter().filter(|p| p.net == Some(gnd)) {
        let Some(l) = p.layer else { continue };
        let (x, y) = p.cell;
        let (sx, sy) = if p.vertical { (1, 0) } else { (0, 1) }; // long axis, away from the row
        let mut done = false;
        for d in [2i64, 3] {
            for s in [1i64, -1] {
                let (vx, vy) = (x + s * sx * d, y + s * sy * d);
                let path_ok = (1..d).all(|t| grid.free_for(l, x + s * sx * t, y + s * sy * t, kg));
                if !done && path_ok && grid.inside(vx, vy) && grid.via_ok(vx, vy, kg) {
                    for t in 1..d {
                        grid.claim(l, x + s * sx * t, y + s * sy * t, kg, false);
                    }
                    grid.claim_via(vx, vy, kg);
                    tracks.push((l, (x, y), (vx, vy), kg));
                    vias.push(((vx, vy), kg));
                    done = true;
                }
            }
        }
        if done {
            st.fanouts += 1;
        }
    }

    // ---- route signal nets: A* from the routed tree to each further pad
    let cells = (n * n) as usize;
    let mut cost = vec![u32::MAX; LAYERS * cells];
    let mut from = vec![u32::MAX; LAYERS * cells];
    let mut touched: Vec<usize> = Vec::new();
    for (net, members) in &nets {
        let k = key(Some(*net));
        let failed_before = st.failed;
        // tree: (layer, x, y) states belonging to the net
        let pad_states = |p: &PadRec| -> Vec<(usize, i64, i64)> {
            match p.layer {
                Some(l) => vec![(l, p.cell.0, p.cell.1)],
                None => ROUTE_LAYERS
                    .iter()
                    .map(|&l| (l, p.cell.0, p.cell.1))
                    .collect(),
            }
        };
        let mut tree: Vec<(usize, i64, i64)> = pad_states(&pads[members[0]]);
        for &m in &members[1..] {
            st.connections += 1;
            let goal = pad_states(&pads[m]);
            let (gx, gy) = pads[m].cell;
            // bounded A*
            let (bx0, by0, bx1, by1) = {
                let (mut x0, mut y0, mut x1, mut y1) = (gx, gy, gx, gy);
                for &(_, x, y) in &tree {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
                (x0 - 12, y0 - 12, x1 + 12, y1 + 12)
            };
            for i in touched.drain(..) {
                cost[i] = u32::MAX;
                from[i] = u32::MAX;
            }
            let h = |x: i64, y: i64| ((x - gx).abs() + (y - gy).abs()) as u32;
            let mut heap = BinaryHeap::new();
            for &(l, x, y) in &tree {
                let i = grid.idx(l, x, y);
                cost[i] = 0;
                from[i] = i as u32;
                touched.push(i);
                heap.push(std::cmp::Reverse((h(x, y), 0u32, i)));
            }
            let mut found = None;
            let mut expanded = 0;
            while let Some(std::cmp::Reverse((_, c, i))) = heap.pop() {
                if c > cost[i] {
                    continue;
                }
                let l = i / cells;
                let (x, y) = (((i % cells) as i64) % n, ((i % cells) as i64) / n);
                if goal.contains(&(l, x, y)) {
                    found = Some(i);
                    break;
                }
                expanded += 1;
                if expanded > 200_000 {
                    break;
                }
                // preferred direction: top / layer 3 horizontal, layer 2 vertical
                let horiz_pref = l != 2;
                let mut push = |j: usize, nc: u32, heap: &mut BinaryHeap<_>| {
                    if nc < cost[j] {
                        if cost[j] == u32::MAX {
                            touched.push(j);
                        }
                        cost[j] = nc;
                        from[j] = i as u32;
                        let (jx, jy) = (((j % cells) as i64) % n, ((j % cells) as i64) / n);
                        heap.push(std::cmp::Reverse((nc + h(jx, jy), nc, j)));
                    }
                };
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < bx0 || ny < by0 || nx > bx1 || ny > by1 || !grid.free_for(l, nx, ny, k)
                    {
                        continue;
                    }
                    let step = if (dx != 0) == horiz_pref { 2 } else { 3 };
                    push(grid.idx(l, nx, ny), c + step, &mut heap);
                }
                // layer change through a via (all route layers at once)
                let thru = grid.thru[(y * n + x) as usize] && grid.own[i] == k;
                if thru || grid.via_ok(x, y, k) {
                    for &l2 in ROUTE_LAYERS.iter().filter(|&&l2| l2 != l) {
                        if grid.free_for(l2, x, y, k) {
                            push(grid.idx(l2, x, y), c + 16, &mut heap);
                        }
                    }
                }
            }
            let Some(end) = found else {
                st.failed += 1;
                continue;
            };
            st.routed += 1;
            // walk back, claim cells, emit straight runs and vias
            let mut path = vec![end];
            let mut i = end;
            while from[i] as usize != i {
                i = from[i] as usize;
                path.push(i);
            }
            path.reverse();
            let st_of = |i: usize| {
                (
                    i / cells,
                    ((i % cells) as i64) % n,
                    ((i % cells) as i64) / n,
                )
            };
            let mut run_start = st_of(path[0]);
            let mut prev = run_start;
            let mut dir = (0i64, 0i64);
            for &j in &path[1..] {
                let s = st_of(j);
                if s.0 != prev.0 {
                    // via at prev cell (unless a through pad / existing via is there)
                    if (prev.1, prev.2) != (run_start.1, run_start.2) {
                        tracks.push((prev.0, (run_start.1, run_start.2), (prev.1, prev.2), k));
                    }
                    let ci = grid.idx(prev.0, prev.1, prev.2);
                    if !(grid.thru[(prev.2 * n + prev.1) as usize] && grid.own[ci] == k) {
                        grid.claim_via(prev.1, prev.2, k);
                        vias.push(((prev.1, prev.2), k));
                    }
                    run_start = s;
                    dir = (0, 0);
                } else {
                    let d = (s.1 - prev.1, s.2 - prev.2);
                    if dir != (0, 0) && d != dir {
                        tracks.push((prev.0, (run_start.1, run_start.2), (prev.1, prev.2), k));
                        run_start = prev;
                    }
                    dir = d;
                }
                grid.claim(s.0, s.1, s.2, k, false);
                tree.push(s);
                prev = s;
            }
            if (prev.1, prev.2) != (run_start.1, run_start.2) {
                tracks.push((prev.0, (run_start.1, run_start.2), (prev.1, prev.2), k));
            }
            grid.claim(run_start.0, run_start.1, run_start.2, k, false);
        }
        if st.failed > failed_before {
            st.failed_nets += 1;
        }
    }

    // ---- emit tracks and vias
    let net_of = |k: u32| {
        if k == u32::MAX {
            None
        } else {
            Some(NetId(k as u64 - 1))
        }
    };
    let mut n_tracks = 0;
    for (l, a, c, k) in &tracks {
        // split into pieces of at most seg_len (model units, exact on axis /
        // 45° runs: both coordinates use the same fraction)
        let (p0, p1) = (grid.pt(a.0, a.1), grid.pt(c.0, c.1));
        let len = ((p1.x - p0.x).abs()).max((p1.y - p0.y).abs());
        let pieces = if spec.seg_len > 0 && len > 0 {
            ((len + spec.seg_len - 1) / spec.seg_len).max(1)
        } else {
            1
        };
        let at = |i: i64| {
            Point::new(
                p0.x + (p1.x - p0.x) * i / pieces,
                p0.y + (p1.y - p0.y) * i / pieces,
            )
        };
        for i in 0..pieces {
            b.add_track(
                Layer::Copper(*l as u8),
                at(i),
                at(i + 1),
                200 * UM,
                net_of(*k),
            );
            n_tracks += 1;
        }
    }
    for ((x, y), k) in &vias {
        b.add_via(grid.pt(*x, *y), 500 * UM, 250 * UM, net_of(*k));
    }
    st.tracks = n_tracks;
    st.vias = vias.len();

    // ---- GND pours: plane layer whole board (direct), top and bottom with reliefs
    if spec.pours {
        let all = Contour::rect(Rect::new(
            Point::new(MM, MM),
            Point::new(spec.size - MM, spec.size - MM),
        ));
        let plane = PourSettings {
            connect: Some(ConnectStyle::Direct),
            priority: 0,
            ..PourSettings::default()
        };
        b.add_polygon(
            "GND_PLANE",
            Layer::Copper(PLANE as u8),
            all.clone(),
            Some(gnd),
            plane,
        );
        let relief = ConnectStyle::Relief {
            conductor_width: 250 * UM,
            entries: 4,
            air_gap: 250 * UM,
        };
        for l in [0u8, LAYERS as u8 - 1] {
            let s = PourSettings {
                connect: Some(relief),
                priority: 1,
                ..PourSettings::default()
            };
            b.add_polygon(
                &format!("GND_L{l}"),
                Layer::Copper(l),
                all.clone(),
                Some(gnd),
                s,
            );
        }
    }
    (
        Synth {
            board: b.build(),
            gnd,
        },
        st,
    )
}
