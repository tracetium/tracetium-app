//! Outline editor (QUEUE Q-043, spec §3): the shared state machine behind placing a closed outline corner by corner –
//! polygon pours today, the board shape and other outline objects next. No egui in here: the board canvas feeds it
//! clicks and keys and draws what [`OutlinePlace::preview`] returns, so every corner mode is testable as geometry.
//!
//! A click at the cursor adds the CORNER PIECES from the last placed corner to the cursor. What the pieces are is
//! the corner mode (Shift+Space): one bend of 45° or 90°, the same with a tangent arc in the bend, or a straight
//! edge at any angle. Space flips which leg comes first. With look-ahead on (key 1) a click places only the first
//! leg (with the arc in arc modes); the second leg stays a dashed proposal that follows the cursor.

use tr_model::contour_edit::fillet;
use tr_model::units::{mil, Coord, Point};
use tr_model::{ArcEdge, Contour, Vertex};

/// Corner behaviour while placing an outline, in the order Shift+Space cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerMode {
    #[default]
    Deg45,
    Deg45Arc,
    Deg90,
    Deg90Arc,
    Any,
}

impl CornerMode {
    pub const ALL: [CornerMode; 5] = [
        CornerMode::Deg45,
        CornerMode::Deg45Arc,
        CornerMode::Deg90,
        CornerMode::Deg90Arc,
        CornerMode::Any,
    ];
    pub fn next(self) -> CornerMode {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            CornerMode::Deg45 => "45°",
            CornerMode::Deg45Arc => "45° with arc",
            CornerMode::Deg90 => "90°",
            CornerMode::Deg90Arc => "90° with arc",
            CornerMode::Any => "Any Angle",
        }
    }
    pub fn has_arc(self) -> bool {
        matches!(self, CornerMode::Deg45Arc | CornerMode::Deg90Arc)
    }
}

/// Why an outline cannot be closed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseError {
    /// Fewer than three corners, or corners without an area.
    TooFew,
    /// The outline crosses or touches itself; the edges (indices into the closed contour) to draw red.
    SelfIntersecting(Vec<usize>),
}

impl CloseError {
    pub fn text(&self) -> &'static str {
        match self {
            CloseError::TooFew => "an outline needs at least three corners that enclose an area",
            CloseError::SelfIntersecting(_) => {
                "the outline crosses itself – move the cursor or press Backspace (the red edges)"
            }
        }
    }
}

/// The pointer after the alignment guides of [`OutlinePlace::align`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aligned {
    pub point: Point,
    /// Index of the placed corner whose X the point took.
    pub x_of: Option<usize>,
    /// Index of the placed corner whose Y the point took.
    pub y_of: Option<usize>,
}

impl Aligned {
    /// The guide lines to draw: (corner, aligned point) per held axis.
    pub fn guides(&self, op: &OutlinePlace) -> Vec<(Point, Point)> {
        [self.x_of, self.y_of]
            .into_iter()
            .flatten()
            .filter_map(|i| op.corners.get(i))
            .map(|v| (v.p, self.point))
            .collect()
    }
    pub fn any(&self) -> bool {
        self.x_of.is_some() || self.y_of.is_some()
    }
}

/// A free point on the length grid of the board's file ([`crate::route::file_len`]: 1e-4 mil – what a PcbDoc record
/// can hold –, 1 nm on a KiCad board) – the unsnapped pointer of Ctrl.
pub fn file_grid_point(p: Point) -> Point {
    let g = |v: Coord| crate::route::file_len(v);
    Point::new(g(p.x), g(p.y))
}

/// The pieces a click would add after the last corner.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pieces {
    /// Arc to put on the LAST PLACED corner (the corner's arc starts right there: the first leg has no length).
    pub last_arc: Option<ArcEdge>,
    /// Placed by a click in every mode.
    pub first: Vec<Vertex>,
    /// Placed by the same click unless look-ahead is on.
    pub second: Vec<Vertex>,
}

/// What the canvas draws while an outline is being placed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preview {
    /// Placed corners + the pieces to the cursor; the closing edge is the contour's last edge.
    pub contour: Contour,
    /// Edges from this index on are proposals (look-ahead leg, closing edge): drawn dashed.
    pub dashed_from: usize,
    /// Edges that cross or touch another one (red); empty = closing here is allowed.
    pub bad: Vec<usize>,
}

impl Preview {
    /// Is edge `i` (vertex i → i + 1) a proposal, drawn dashed? (R-Q-126: the same test for the closed outline tools and
    /// the open chain of Modify Board Shape.)
    pub fn is_dashed(&self, i: usize) -> bool {
        i >= self.dashed_from
    }
}

/// Tolerance for splitting arcs when an outline is tested for self-intersection.
pub const SIMPLE_TOL: Coord = tr_model::units::UNITS_PER_UM;
/// One `,` / `.` step of the corner arc radius (Shift = ten steps).
pub const RADIUS_STEP: Coord = 5 * tr_model::units::UNITS_PER_MIL;

/// An outline being placed.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinePlace {
    /// Corners placed so far (an arc sits on the corner it leaves).
    pub corners: Vec<Vertex>,
    pub mode: CornerMode,
    /// Space: the other leg first (diagonal before straight in 45°, vertical before horizontal in 90°).
    pub flip: bool,
    /// Radius of the corner arc in the arc modes.
    pub radius: Coord,
    /// Key 1: a click places one leg only.
    pub look_ahead: bool,
    /// State before each click (corner count, arc of the then-last corner) – Backspace steps back one click.
    steps: Vec<(usize, Option<ArcEdge>)>,
}

impl Default for OutlinePlace {
    fn default() -> Self {
        OutlinePlace {
            corners: Vec::new(),
            mode: CornerMode::default(),
            flip: false,
            radius: mil(100.0),
            look_ahead: false,
            steps: Vec::new(),
        }
    }
}

/// The bend point of a 45° / 90° corner from `a` to `b` (`a` or `b` itself when the two lie on one such line).
fn bend(mode: CornerMode, flip: bool, a: Point, b: Point) -> Point {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (ax, ay) = (dx.abs(), dy.abs());
    match mode {
        CornerMode::Any => b,
        CornerMode::Deg90 | CornerMode::Deg90Arc => {
            if flip {
                Point::new(a.x, b.y)
            } else {
                Point::new(b.x, a.y)
            }
        }
        CornerMode::Deg45 | CornerMode::Deg45Arc => {
            // straight part along the longer axis, diagonal for the rest
            let straight = if ax >= ay {
                Point::new(dx.signum() * (ax - ay), 0)
            } else {
                Point::new(0, dy.signum() * (ay - ax))
            };
            if flip {
                // diagonal first: the bend is the straight part before the end
                b - straight
            } else {
                a + straight
            }
        }
    }
}

impl OutlinePlace {
    pub fn is_empty(&self) -> bool {
        self.corners.is_empty()
    }
    pub fn len(&self) -> usize {
        self.corners.len()
    }
    pub fn first(&self) -> Option<Point> {
        self.corners.first().map(|v| v.p)
    }
    pub fn last(&self) -> Option<Point> {
        self.corners.last().map(|v| v.p)
    }
    /// Forget the corners (the tool repeats); mode, flip, radius and look-ahead stay as the user set them.
    pub fn clear(&mut self) {
        self.corners.clear();
        self.steps.clear();
    }
    /// Shift+Space.
    pub fn cycle_mode(&mut self) {
        self.mode = self.mode.next();
    }
    /// Space (no effect in Any Angle – there is one leg only).
    pub fn toggle_flip(&mut self) {
        if self.mode != CornerMode::Any {
            self.flip = !self.flip;
        }
    }
    /// `,` (shrink) / `.` (grow) by `steps` × [`RADIUS_STEP`]; never below one step.
    pub fn step_radius(&mut self, grow: bool, steps: Coord) {
        let d = RADIUS_STEP * steps.max(1);
        self.radius = if grow {
            self.radius + d
        } else {
            (self.radius - d).max(RADIUS_STEP)
        };
    }
    /// Key 1.
    pub fn toggle_look_ahead(&mut self) {
        self.look_ahead = !self.look_ahead;
    }

    /// The pieces from the last corner to `to` in the current mode (empty before the first corner and at the last
    /// corner itself).
    pub fn pieces(&self, to: Point) -> Pieces {
        let Some(a) = self.last() else {
            return Pieces::default();
        };
        if a == to {
            return Pieces::default();
        }
        let k = bend(self.mode, self.flip, a, to);
        if k == a || k == to {
            return Pieces {
                last_arc: None,
                first: vec![Vertex::line(to)],
                second: Vec::new(),
            };
        }
        if self.mode.has_arc() {
            // tangent length of the wanted radius, no longer than the shorter leg
            let (l1, l2) = ((k - a).len(), (to - k).len());
            let half_turn = match self.mode {
                CornerMode::Deg90Arc => std::f64::consts::FRAC_PI_4,
                _ => std::f64::consts::FRAC_PI_8,
            };
            let t = (self.radius as f64 * half_turn.tan()).min(l1).min(l2);
            if let Some((pa, pb, arc)) = fillet(a, k, to, t) {
                let mut first = Vec::new();
                let last_arc = if pa == a {
                    Some(arc)
                } else {
                    first.push(Vertex {
                        p: pa,
                        arc: Some(arc),
                    });
                    None
                };
                let second = if pb == to {
                    first.push(Vertex::line(to));
                    Vec::new()
                } else {
                    first.push(Vertex::line(pb));
                    vec![Vertex::line(to)]
                };
                return Pieces {
                    last_arc,
                    first,
                    second,
                };
            }
        }
        Pieces {
            last_arc: None,
            first: vec![Vertex::line(k)],
            second: vec![Vertex::line(to)],
        }
    }

    /// A click (or Enter) at `at`: the first corner, or the corner pieces up to `at`.
    pub fn click(&mut self, at: Point) {
        if self.corners.is_empty() {
            self.corners.push(Vertex::line(at));
            return;
        }
        let pc = self.pieces(at);
        if pc.first.is_empty() {
            return;
        }
        let n = self.corners.len();
        self.steps.push((n, self.corners[n - 1].arc));
        if pc.last_arc.is_some() {
            self.corners[n - 1].arc = pc.last_arc;
        }
        self.corners.extend(pc.first);
        if !self.look_ahead {
            self.corners.extend(pc.second);
        }
    }

    /// Backspace: back to the state before the last click (the first corner goes last). `false` = nothing left.
    pub fn backspace(&mut self) -> bool {
        match self.steps.pop() {
            Some((n, arc)) => {
                self.corners.truncate(n);
                if let Some(l) = self.corners.last_mut() {
                    l.arc = arc;
                }
                true
            }
            None => {
                let had = !self.corners.is_empty();
                self.corners.clear();
                had
            }
        }
    }

    /// What to draw with the cursor at `cursor` (`None` = the pointer is outside: the placed corners only).
    pub fn preview(&self, cursor: Option<Point>) -> Preview {
        let mut v = self.corners.clone();
        let mut dashed_from = v.len().saturating_sub(1);
        if let Some(c) = cursor {
            let pc = self.pieces(c);
            if let (Some(arc), Some(l)) = (pc.last_arc, v.last_mut()) {
                l.arc = Some(arc);
            }
            v.extend(pc.first);
            dashed_from = if self.look_ahead {
                v.len().saturating_sub(1)
            } else {
                (v.len() + pc.second.len()).saturating_sub(1)
            };
            v.extend(pc.second);
        }
        let contour = Contour { vertices: v };
        let bad = if contour.len() >= 3 {
            contour.bad_edges(SIMPLE_TOL)
        } else {
            Vec::new()
        };
        Preview {
            dashed_from: dashed_from.min(contour.len().saturating_sub(1)),
            contour,
            bad,
        }
    }

    /// The closed outline of the placed corners (right-click / Esc / double-click), cleaned of doubled and collinear
    /// points – or why it cannot be closed. Never returns an outline that is not simple.
    pub fn close(&self) -> Result<Contour, CloseError> {
        let c = Contour {
            vertices: self.corners.clone(),
        }
        .normalised();
        let enough = if c.has_arcs() {
            c.len() >= 2
        } else {
            c.len() >= 3
        };
        if !enough {
            return Err(CloseError::TooFew);
        }
        // the crossing is reported before the area: a bow tie has three corners and an area that cancels out
        if !c.is_simple(SIMPLE_TOL) {
            let raw = Contour {
                vertices: self.corners.clone(),
            };
            return Err(CloseError::SelfIntersecting(raw.bad_edges(SIMPLE_TOL)));
        }
        if c.signed_area().abs() < 1.0 {
            return Err(CloseError::TooFew);
        }
        Ok(c)
    }

    /// Alignment guides (Q-099, Q-043 spec §3.1): the pointer `at` pulled onto the X and / or the Y of a corner
    /// already placed when it is within `range` of it (the nearest corner per axis wins; both axes can hold at once).
    pub fn align(&self, at: Point, range: Coord) -> Aligned {
        let mut out = Aligned {
            point: at,
            x_of: None,
            y_of: None,
        };
        let (mut best_x, mut best_y) = (range + 1, range + 1);
        for (i, v) in self.corners.iter().enumerate() {
            let (dx, dy) = ((v.p.x - at.x).abs(), (v.p.y - at.y).abs());
            if dx <= range && dx < best_x {
                best_x = dx;
                out.point.x = v.p.x;
                out.x_of = Some(i);
            }
            if dy <= range && dy < best_y {
                best_y = dy;
                out.point.y = v.p.y;
                out.y_of = Some(i);
            }
        }
        out
    }

    /// Status-bar / HUD text of the placement state.
    pub fn hud(&self) -> String {
        let mut s = self.mode.label().to_string();
        if self.mode.has_arc() {
            s.push_str(&format!(
                " · radius {:.3} mm",
                tr_model::units::to_mm(self.radius)
            ));
        }
        if self.flip && self.mode != CornerMode::Any {
            s.push_str(" · flipped");
        }
        if self.look_ahead {
            s.push_str(" · look-ahead");
        }
        s
    }
}

/// `c` with every point and arc centre on the length grid of the board's file ([`crate::route::file_len`]: 1e-4 mil –
/// what a PcbDoc outline record can hold –, 1 nm on a KiCad board).
pub fn on_file_grid(c: &Contour) -> Contour {
    let g = |p: Point| Point::new(crate::route::file_len(p.x), crate::route::file_len(p.y));
    Contour {
        vertices: c
            .vertices
            .iter()
            .map(|v| Vertex {
                p: g(v.p),
                arc: v.arc.map(|a| ArcEdge {
                    center: g(a.center),
                    ccw: a.ccw,
                }),
            })
            .collect(),
    }
}

// ───────────────────────────── editing an existing outline (spec §3.2) ─────────────────────────────

/// What a press on a selected outline grabbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// The solid square on corner `i`.
    Vertex(usize),
    /// The hollow square in the middle of edge `i`.
    EdgeMid(usize),
    /// Edge `i` away from its handles: always slides (Move).
    EdgeBody(usize),
}

/// Corner drag behaviour, in the order Shift+Space cycles while dragging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VertexMode {
    #[default]
    Move,
    MitreLine,
    MitreArc,
}

/// Edge-handle drag behaviour, in the order Shift+Space cycles while dragging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeMode {
    #[default]
    Move,
    Break,
    Incurvate,
}

impl VertexMode {
    pub fn next(self) -> Self {
        match self {
            VertexMode::Move => VertexMode::MitreLine,
            VertexMode::MitreLine => VertexMode::MitreArc,
            VertexMode::MitreArc => VertexMode::Move,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            VertexMode::Move => "Move Vertex",
            VertexMode::MitreLine => "Mitre to Segment",
            VertexMode::MitreArc => "Mitre to Arc",
        }
    }
}

impl EdgeMode {
    pub fn next(self) -> Self {
        match self {
            EdgeMode::Move => EdgeMode::Break,
            EdgeMode::Break => EdgeMode::Incurvate,
            EdgeMode::Incurvate => EdgeMode::Move,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            EdgeMode::Move => "Move Edge",
            EdgeMode::Break => "Break Edge",
            EdgeMode::Incurvate => "Incurvate",
        }
    }
}

/// The handles of an outline: every corner, then the middle of every edge.
pub fn handles(c: &Contour) -> Vec<(Handle, Point)> {
    let n = c.len();
    let mut h: Vec<(Handle, Point)> = (0..n)
        .map(|i| (Handle::Vertex(i), c.vertices[i].p))
        .collect();
    if n >= 2 {
        h.extend((0..n).map(|i| (Handle::EdgeMid(i), c.edge_mid(i))));
    }
    h
}

/// What is under `p` within `tol`: a corner handle first, then an edge handle, then an edge itself.
pub fn hit(c: &Contour, p: Point, tol: f64) -> Option<Handle> {
    let near = |q: Point| (q - p).len() <= tol;
    let hs = handles(c);
    if let Some((h, _)) = hs
        .iter()
        .filter(|(h, q)| matches!(h, Handle::Vertex(_)) && near(*q))
        .min_by(|a, b| (a.1 - p).len().total_cmp(&(b.1 - p).len()))
    {
        return Some(*h);
    }
    if let Some((h, _)) = hs
        .iter()
        .filter(|(h, q)| matches!(h, Handle::EdgeMid(_)) && near(*q))
        .min_by(|a, b| (a.1 - p).len().total_cmp(&(b.1 - p).len()))
    {
        return Some(*h);
    }
    c.nearest_edge(p)
        .filter(|(_, _, d)| *d <= tol)
        .map(|(i, _, _)| Handle::EdgeBody(i))
}

/// A drag of one handle of an outline. The outline at the press is kept; every pointer position gives a whole new
/// outline from it ([`OutlineDrag::at`]), so a drag never accumulates rounding and Esc is simply "forget it".
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineDrag {
    pub handle: Handle,
    pub vertex_mode: VertexMode,
    pub edge_mode: EdgeMode,
    /// The outline when the button went down.
    pub start: Contour,
    /// Where the button went down (world).
    pub grab: Point,
}

impl OutlineDrag {
    pub fn new(start: Contour, handle: Handle, grab: Point) -> OutlineDrag {
        OutlineDrag {
            handle,
            vertex_mode: VertexMode::default(),
            edge_mode: EdgeMode::default(),
            start,
            grab,
        }
    }
    /// Shift+Space while dragging.
    pub fn cycle_mode(&mut self) {
        match self.handle {
            Handle::Vertex(_) => self.vertex_mode = self.vertex_mode.next(),
            Handle::EdgeMid(_) => self.edge_mode = self.edge_mode.next(),
            Handle::EdgeBody(_) => {}
        }
    }
    pub fn mode_label(&self) -> &'static str {
        match self.handle {
            Handle::Vertex(_) => self.vertex_mode.label(),
            Handle::EdgeMid(_) => self.edge_mode.label(),
            Handle::EdgeBody(_) => EdgeMode::Move.label(),
        }
    }
    /// The outline with the pointer at `cursor` – `None` when this position gives no valid outline: the edit is
    /// refused by the geometry, the result would cross itself, or it would turn the outline inside out (an edge
    /// dragged past the opposite one). The canvas keeps the last valid outline then.
    pub fn at(&self, cursor: Point) -> Option<Contour> {
        let mut c = self.start.clone();
        let ok = match self.handle {
            Handle::Vertex(i) => match self.vertex_mode {
                VertexMode::Move => c.move_vertex(i, cursor),
                m => {
                    // cut depth = how far the pointer was pulled from the corner, at most what both edges allow
                    let n = c.len();
                    let v = c.vertices[i].p;
                    let lim = c.edge_len((i + n - 1) % n).min(c.edge_len(i)) - 2.0;
                    let d = (cursor - v).len().min(lim);
                    if d < 1.0 {
                        true
                    } else {
                        c.mitre_vertex(i, d as Coord, m == VertexMode::MitreArc)
                    }
                }
            },
            Handle::EdgeBody(i) => c.move_edge(i, cursor - self.grab),
            Handle::EdgeMid(i) => match self.edge_mode {
                EdgeMode::Move => c.move_edge(i, cursor - self.grab),
                EdgeMode::Break => {
                    let mid = c.edge_mid(i);
                    if cursor == mid {
                        true
                    } else {
                        // a broken edge is two straight edges through the pointer
                        c.set_edge_line(i);
                        match c.insert_vertex(i, mid) {
                            Some(k) => c.move_vertex(k, cursor),
                            None => false,
                        }
                    }
                }
                EdgeMode::Incurvate => c.set_edge_arc(i, cursor),
            },
        };
        if !ok {
            return None;
        }
        let c = c.normalised();
        if !c.is_simple(SIMPLE_TOL) || c.signed_area() * self.start.signed_area() <= 0.0 {
            return None;
        }
        Some(c)
    }
}

/// Ctrl+click on an edge: the outline with a new corner at the edge's point nearest to `p` (`None` when `p` is not
/// within `tol` of an edge or sits on a corner).
pub fn insert_at(c: &Contour, p: Point, tol: f64) -> Option<(Contour, usize)> {
    let (i, q, d) = c.nearest_edge(p)?;
    if d > tol {
        return None;
    }
    let mut out = c.clone();
    let k = out.insert_vertex(i, q)?;
    Some((out, k))
}

/// Delete on a selected corner: the outline without it (`None` when fewer than three corners would stay or the rest
/// would cross itself).
pub fn remove_at(c: &Contour, i: usize) -> Option<Contour> {
    let mut out = c.clone();
    if !out.remove_vertex(i) {
        return None;
    }
    let out = out.normalised();
    out.is_simple(SIMPLE_TOL).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q-099: alignment guides – the nearest placed corner per axis within the range; none outside it.
    #[test]
    fn align_takes_x_and_y_of_placed_corners() {
        let mut op = OutlinePlace {
            mode: CornerMode::Any,
            ..Default::default()
        };
        for (x, y) in [(0.0, 0.0), (1000.0, 0.0), (1000.0, 600.0)] {
            op.click(Point::new(mil(x), mil(y)));
        }
        let r = mil(6.0);
        // near the X of corner 0 and the Y of corner 2: both axes hold
        let a = op.align(Point::new(mil(4.0), mil(595.0)), r);
        assert_eq!(a.point, Point::new(0, mil(600.0)));
        assert_eq!((a.x_of, a.y_of), (Some(0), Some(2)));
        assert_eq!(
            a.guides(&op),
            vec![
                (Point::new(0, 0), a.point),
                (Point::new(mil(1000.0), mil(600.0)), a.point)
            ]
        );
        // two corners share X = 1000: the nearer distance decides, equal distances keep the first
        let a = op.align(Point::new(mil(997.0), mil(300.0)), r);
        assert_eq!((a.point.x, a.x_of, a.y_of), (mil(1000.0), Some(1), None));
        // outside the range: untouched
        let free = Point::new(mil(500.0), mil(300.0));
        let a = op.align(free, r);
        assert!(!a.any());
        assert_eq!(a.point, free);
        // nothing placed: nothing to align with
        assert!(!OutlinePlace::default().align(free, r).any());
        // the unsnapped pointer lands on the file grid
        let p = file_grid_point(Point::new(123_456_789, -987_654_321));
        assert_eq!(p, file_grid_point(p));
        assert!((p.x - 123_456_789).abs() <= tr_model::units::from_refeda(1));
    }
    use tr_model::units::mm;

    fn p(x: f64, y: f64) -> Point {
        Point::mm(x, y)
    }
    fn xy(c: &[Vertex]) -> Vec<(f64, f64)> {
        c.iter()
            .map(|v| (tr_model::units::to_mm(v.p.x), tr_model::units::to_mm(v.p.y)))
            .collect()
    }
    fn placed(mode: CornerMode, flip: bool, clicks: &[(f64, f64)]) -> OutlinePlace {
        let mut o = OutlinePlace {
            mode,
            flip,
            radius: mm(2.0),
            ..Default::default()
        };
        for (x, y) in clicks {
            o.click(p(*x, *y));
        }
        o
    }

    #[test]
    fn mode_cycle_and_labels() {
        let mut o = OutlinePlace::default();
        let mut seen = vec![o.mode.label()];
        for _ in 0..5 {
            o.cycle_mode();
            seen.push(o.mode.label());
        }
        assert_eq!(
            seen,
            [
                "45°",
                "45° with arc",
                "90°",
                "90° with arc",
                "Any Angle",
                "45°"
            ]
        );
    }

    #[test]
    fn deg45_straight_then_diagonal_and_flipped() {
        // 10 right, 4 up: straight 6 then the diagonal
        let o = placed(CornerMode::Deg45, false, &[(0.0, 0.0), (10.0, 4.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (6.0, 0.0), (10.0, 4.0)]);
        let o = placed(CornerMode::Deg45, true, &[(0.0, 0.0), (10.0, 4.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (4.0, 4.0), (10.0, 4.0)]);
        // taller than wide, going down-left
        let o = placed(CornerMode::Deg45, false, &[(0.0, 0.0), (-3.0, -8.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (0.0, -5.0), (-3.0, -8.0)]);
        // on one line: a single edge, in either order
        for flip in [false, true] {
            let o = placed(
                CornerMode::Deg45,
                flip,
                &[(0.0, 0.0), (5.0, 5.0), (5.0, 9.0)],
            );
            assert_eq!(xy(&o.corners), [(0.0, 0.0), (5.0, 5.0), (5.0, 9.0)]);
        }
    }

    #[test]
    fn deg90_horizontal_first_or_vertical_first() {
        let o = placed(CornerMode::Deg90, false, &[(0.0, 0.0), (10.0, 4.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (10.0, 0.0), (10.0, 4.0)]);
        let o = placed(CornerMode::Deg90, true, &[(0.0, 0.0), (10.0, 4.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (0.0, 4.0), (10.0, 4.0)]);
    }

    #[test]
    fn any_angle_is_one_edge() {
        let mut o = placed(
            CornerMode::Any,
            false,
            &[(0.0, 0.0), (10.0, 4.0), (3.0, 9.0)],
        );
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (10.0, 4.0), (3.0, 9.0)]);
        // Space does nothing here
        o.toggle_flip();
        assert!(!o.flip);
    }

    #[test]
    fn deg90_arc_is_a_tangent_quarter_circle() {
        let o = placed(CornerMode::Deg90Arc, false, &[(0.0, 0.0), (10.0, 6.0)]);
        // 0,0 → 8,0 → arc → 10,2 → 10,6 ; centre 8,2 ; left turn = ccw
        assert_eq!(
            xy(&o.corners),
            [(0.0, 0.0), (8.0, 0.0), (10.0, 2.0), (10.0, 6.0)]
        );
        let a = o.corners[1].arc.unwrap();
        assert_eq!((a.center, a.ccw), (p(8.0, 2.0), true));
        assert!(o.corners[0].arc.is_none() && o.corners[2].arc.is_none());
        // flipped: up first, the corner turns right = clockwise
        let o = placed(CornerMode::Deg90Arc, true, &[(0.0, 0.0), (10.0, 6.0)]);
        assert_eq!(
            xy(&o.corners),
            [(0.0, 0.0), (0.0, 4.0), (2.0, 6.0), (10.0, 6.0)]
        );
        let a = o.corners[1].arc.unwrap();
        assert_eq!((a.center, a.ccw), (p(2.0, 4.0), false));
    }

    #[test]
    fn arc_radius_is_limited_by_the_shorter_leg() {
        // legs 10 and 1, radius 2: the arc uses the whole short leg and ends in the clicked point
        let o = placed(CornerMode::Deg90Arc, false, &[(0.0, 0.0), (10.0, 1.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (9.0, 0.0), (10.0, 1.0)]);
        assert_eq!(o.corners[1].arc.unwrap().center, p(9.0, 1.0));
        // first leg is the short one: the arc starts in the last placed corner itself
        let o = placed(CornerMode::Deg90Arc, false, &[(0.0, 0.0), (1.0, 10.0)]);
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (1.0, 1.0), (1.0, 10.0)]);
        assert_eq!(o.corners[0].arc.unwrap().center, p(0.0, 1.0));
        // Backspace takes that arc off the first corner again
        let mut o = o;
        assert!(o.backspace());
        assert_eq!(o.corners, vec![Vertex::line(p(0.0, 0.0))]);
    }

    #[test]
    fn deg45_arc_turns_45_degrees() {
        let o = placed(CornerMode::Deg45Arc, false, &[(0.0, 0.0), (20.0, 8.0)]);
        // bend at (12, 0); tangent length = 2 · tan 22.5° = 0.828 mm
        let t = 2.0 * std::f64::consts::FRAC_PI_8.tan();
        let c = xy(&o.corners);
        assert_eq!(c.len(), 4);
        assert!((c[1].0 - (12.0 - t)).abs() < 1e-5 && c[1].1 == 0.0, "{c:?}");
        let d = t * std::f64::consts::FRAC_1_SQRT_2;
        assert!(
            (c[2].0 - (12.0 + d)).abs() < 1e-5 && (c[2].1 - d).abs() < 1e-5,
            "{c:?}"
        );
        let a = o.corners[1].arc.unwrap();
        assert!(a.ccw);
        // centre straight above the tangent point, one radius away
        assert!((a.center - p(12.0 - t, 2.0)).len() < 3.0);
        let sweep = Contour {
            vertices: o.corners.clone(),
        }
        .edge_sweep(1)
        .unwrap();
        assert!((sweep - std::f64::consts::FRAC_PI_4).abs() < 1e-6);
    }

    #[test]
    fn radius_keys() {
        let mut o = OutlinePlace::default();
        let r0 = o.radius;
        o.step_radius(true, 1);
        assert_eq!(o.radius, r0 + RADIUS_STEP);
        o.step_radius(false, 10);
        assert_eq!(o.radius, r0 - 9 * RADIUS_STEP);
        o.step_radius(false, 1000);
        assert_eq!(o.radius, RADIUS_STEP);
        assert_eq!(RADIUS_STEP, mil(5.0));
    }

    #[test]
    fn look_ahead_places_one_leg_per_click() {
        let mut o = placed(CornerMode::Deg90, false, &[(0.0, 0.0)]);
        o.toggle_look_ahead();
        o.click(p(10.0, 4.0));
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (10.0, 0.0)]);
        // the preview holds the proposed leg and marks it (and the closing edge) dashed
        let pv = o.preview(Some(p(10.0, 4.0)));
        assert_eq!(
            xy(&pv.contour.vertices),
            [(0.0, 0.0), (10.0, 0.0), (10.0, 4.0)]
        );
        assert_eq!(pv.dashed_from, 2);
        let pv = o.preview(Some(p(14.0, 4.0)));
        assert_eq!(
            xy(&pv.contour.vertices),
            [(0.0, 0.0), (10.0, 0.0), (14.0, 0.0), (14.0, 4.0)]
        );
        assert_eq!(pv.dashed_from, 2);
        // off: both legs are solid, only the closing edge is a proposal
        o.toggle_look_ahead();
        let pv = o.preview(Some(p(14.0, 4.0)));
        assert_eq!(pv.dashed_from, 3);
        // with an arc the first click places the leg and the arc
        let mut o = placed(CornerMode::Deg90Arc, false, &[(0.0, 0.0)]);
        o.toggle_look_ahead();
        o.click(p(10.0, 6.0));
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (8.0, 0.0), (10.0, 2.0)]);
        assert!(o.corners[1].arc.is_some());
    }

    #[test]
    fn backspace_steps_back_one_click() {
        let mut o = placed(
            CornerMode::Deg45,
            false,
            &[(0.0, 0.0), (10.0, 4.0), (10.0, 12.0)],
        );
        assert_eq!(o.len(), 4);
        assert!(o.backspace());
        assert_eq!(xy(&o.corners), [(0.0, 0.0), (6.0, 0.0), (10.0, 4.0)]);
        assert!(o.backspace());
        assert_eq!(xy(&o.corners), [(0.0, 0.0)]);
        assert!(o.backspace());
        assert!(o.is_empty());
        assert!(!o.backspace());
        // a click on the last corner adds nothing and leaves nothing to step back
        let mut o = placed(CornerMode::Any, false, &[(0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(o.len(), 1);
        assert!(o.backspace());
        assert!(o.is_empty());
    }

    #[test]
    fn close_needs_an_area_and_a_simple_outline() {
        let o = placed(CornerMode::Any, false, &[(0.0, 0.0), (10.0, 0.0)]);
        assert_eq!(o.close(), Err(CloseError::TooFew));
        let o = placed(
            CornerMode::Any,
            false,
            &[(0.0, 0.0), (5.0, 0.0), (10.0, 0.0)],
        );
        assert_eq!(o.close(), Err(CloseError::TooFew));
        let o = placed(
            CornerMode::Any,
            false,
            &[
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (5.0, 10.0),
                (0.0, 10.0),
            ],
        );
        // the point in the middle of the top edge is no corner
        assert_eq!(
            xy(&o.close().unwrap().vertices),
            [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
        );
        // bow tie: refused, the crossing edges named; the preview shows the same before the click
        let o = placed(
            CornerMode::Any,
            false,
            &[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)],
        );
        assert_eq!(o.close(), Err(CloseError::SelfIntersecting(vec![0, 2])));
        let o3 = placed(
            CornerMode::Any,
            false,
            &[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0)],
        );
        assert!(o3.preview(Some(p(5.0, 1.0))).bad.is_empty());
        assert_eq!(o3.preview(Some(p(0.0, 10.0))).bad, vec![0, 2]);
        // an outline with arcs closes with its arcs
        let o = placed(
            CornerMode::Deg90Arc,
            false,
            &[(0.0, 0.0), (10.0, 6.0), (0.0, 6.0)],
        );
        let c = o.close().unwrap();
        assert!(c.has_arcs());
        assert!(c.is_simple(SIMPLE_TOL));
    }

    #[test]
    fn file_grid_and_hud() {
        let c = Contour {
            vertices: vec![
                Vertex {
                    p: Point::new(1_000_100, 255),
                    arc: Some(ArcEdge {
                        center: Point::new(127, -127),
                        ccw: true,
                    }),
                },
                Vertex::line(Point::new(254, 508)),
            ],
        };
        let g = on_file_grid(&c);
        assert!((g.vertices[0].p.x - 1_000_100).abs() <= 127 && g.vertices[0].p.y == 254);
        assert!(g
            .vertices
            .iter()
            .all(|v| v.p.x % 254 == 0 && v.p.y % 254 == 0));
        assert!(g.vertices[0].arc.unwrap().center.x % 254 == 0);
        let mut o = OutlinePlace::default();
        assert_eq!(o.hud(), "45°");
        o.cycle_mode();
        o.toggle_flip();
        o.toggle_look_ahead();
        assert_eq!(
            o.hud(),
            "45° with arc · radius 2.540 mm · flipped · look-ahead"
        );
    }

    fn sq10() -> Contour {
        Contour::from_points([p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)])
    }

    #[test]
    fn handles_and_hits() {
        let c = sq10();
        let hs = handles(&c);
        assert_eq!(hs.len(), 8);
        assert_eq!(hs[1], (Handle::Vertex(1), p(10.0, 0.0)));
        assert_eq!(hs[4], (Handle::EdgeMid(0), p(5.0, 0.0)));
        let tol = mm(0.3) as f64;
        assert_eq!(hit(&c, p(10.1, 0.1), tol), Some(Handle::Vertex(1)));
        assert_eq!(hit(&c, p(5.1, -0.1), tol), Some(Handle::EdgeMid(0)));
        assert_eq!(hit(&c, p(2.0, 0.2), tol), Some(Handle::EdgeBody(0)));
        assert_eq!(hit(&c, p(5.0, 5.0), tol), None);
    }

    #[test]
    fn drag_a_corner_in_its_three_modes() {
        let mut d = OutlineDrag::new(sq10(), Handle::Vertex(1), p(10.0, 0.0));
        assert_eq!(d.mode_label(), "Move Vertex");
        assert_eq!(xy(&d.at(p(12.0, -1.0)).unwrap().vertices)[1], (12.0, -1.0));
        // over the far side: the outline would cross itself – no outline for this position
        assert_eq!(d.at(p(-5.0, 5.0)), None);
        // past the opposite corner it stays simple but turns inside out: refused too
        assert_eq!(d.at(p(-5.0, 20.0)), None);
        d.cycle_mode();
        assert_eq!(d.mode_label(), "Mitre to Segment");
        // pulled 2 mm inwards along the diagonal (2.83 mm away): the corner is cut 2.83 mm back on both edges
        let c = d.at(p(8.0, 2.0)).unwrap();
        let k = 10.0 - 8f64.sqrt();
        let v = xy(&c.vertices);
        assert_eq!(v.len(), 5);
        assert!((v[1].0 - k).abs() < 1e-5 && v[1].1 == 0.0, "{v:?}");
        assert!(
            v[2].0 == 10.0 && (v[2].1 - (10.0 - k)).abs() < 1e-5,
            "{v:?}"
        );
        assert!(!c.has_arcs());
        d.cycle_mode();
        assert_eq!(d.mode_label(), "Mitre to Arc");
        let c = d.at(p(8.0, 2.0)).unwrap();
        assert!(c.vertices[1].arc.is_some_and(|a| a.ccw));
        // never deeper than the edges are long; on the corner itself nothing changes
        assert!(d.at(p(-30.0, 40.0)).is_some());
        assert_eq!(d.at(p(10.0, 0.0)).unwrap(), sq10());
        d.cycle_mode();
        assert_eq!(d.vertex_mode, VertexMode::Move);
    }

    #[test]
    fn drag_an_edge_handle_move_break_incurvate() {
        let mut d = OutlineDrag::new(sq10(), Handle::EdgeMid(0), p(5.0, 0.0));
        assert_eq!(d.mode_label(), "Move Edge");
        assert_eq!(
            xy(&d.at(p(7.0, -3.0)).unwrap().vertices),
            [(0.0, -3.0), (10.0, -3.0), (10.0, 10.0), (0.0, 10.0)]
        );
        // pushed through the opposite edge (the outline would turn inside out): refused
        assert_eq!(d.at(p(5.0, 11.0)), None);
        d.cycle_mode();
        assert_eq!(d.mode_label(), "Break Edge");
        assert_eq!(
            xy(&d.at(p(5.0, -2.0)).unwrap().vertices),
            [
                (0.0, 0.0),
                (5.0, -2.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (0.0, 10.0)
            ]
        );
        assert_eq!(d.at(p(5.0, 0.0)).unwrap(), sq10());
        d.cycle_mode();
        assert_eq!(d.mode_label(), "Incurvate");
        let c = d.at(p(5.0, -2.0)).unwrap();
        assert_eq!(c.len(), 4);
        assert!(c.vertices[0].arc.is_some_and(|a| a.ccw));
        // back onto the chord: a straight edge again
        assert_eq!(d.at(p(3.0, 0.0)).unwrap(), sq10());
        // an edge grabbed away from its handle slides whatever the mode
        let mut b = OutlineDrag::new(sq10(), Handle::EdgeBody(1), p(10.0, 2.0));
        b.cycle_mode();
        assert_eq!(b.mode_label(), "Move Edge");
        assert_eq!(xy(&b.at(p(13.0, 9.0)).unwrap().vertices)[1], (13.0, 0.0));
    }

    #[test]
    fn insert_and_remove_corners() {
        let c = sq10();
        let tol = mm(0.3) as f64;
        let (c2, k) = insert_at(&c, p(4.0, 0.1), tol).unwrap();
        assert_eq!((k, c2.len(), c2.vertices[1].p), (1, 5, p(4.0, 0.0)));
        assert!(insert_at(&c, p(4.0, 3.0), tol).is_none());
        assert!(insert_at(&c, p(0.0, 0.0), tol).is_none());
        // the new corner is collinear: removing it gives the square back; a square may lose a corner, a triangle not
        assert_eq!(remove_at(&c2, 1).unwrap(), c);
        let tri = remove_at(&c, 2).unwrap();
        assert_eq!(tri.len(), 3);
        assert!(remove_at(&tri, 0).is_none());
    }
}
