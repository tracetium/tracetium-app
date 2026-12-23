//! Board snap grids (QUEUE Q-071, P-pcb-0034): the Global Board Snap Grid plus local Cartesian grids.
//!
//! File facts (local corpus, 5 boards, every one has exactly one grid): the board record (`Board6`) holds the grids as
//! `GR<n>_<KEY>` pairs – `GR0_TYPE=CartesianGrid`, `GR0_NAME=Global Board Snap Grid`, `GR0_PRIO=50`, `GR0_OX` /
//! `GR0_OY` (origin, "0mil"), `GR0_GSX` / `GR0_GSY` (step in file units, "50000.000000" = 5 mil), `GR0_QSX` /
//! `GR0_QSY` (quadrant extents, "99999mil"), `GR0_ROT`, `GR0_DRAWMODE` / `GR0_DRAWMODELARGE` (fine / coarse display),
//! `GR0_MULT` / `GR0_MULTLARGE` (coarse multiplier 5), `GR0_COLOR` / `GR0_COLORLGE`, `GR0_ENABLED`, `GR0_COMP`,
//! `GR0_DISPLAYUNIT` (0 on all files) and `GR0_FLAGS=15`. Local grids were measured in RefEDA (N-055): the same keys,
//! `GR<n>` in priority order (the global grid last), `ENABLED` = the Non Comp column, `COMP` = Comp, `DISPLAYUNIT`
//! 0 = metric / 1 = imperial on a local grid (its meaning on the global grid is UNVERIFIED), `FLAGS` the quadrant bits.
//!
//! Polar grids (QUEUE Q-075, P-pcb-0325): [`PolarGrid`] in [`BoardGrid::polar`] – angular step, radial step, angular
//! range (start = end → the full circle), radial range. Snap guides (P-pcb-0330): [`SnapGuide`] – linear (horizontal,
//! vertical, +45°, −45°) and point guides; [`snap_point_guided`] puts the cursor on a linear guide where it crosses the
//! grid and on a point guide in range. Their file keys were measured in RefEDA (N-055, see `tr_io_refeda::pcbgrid`).
use crate::units::{Coord, Point, UNITS_PER_MIL, UNITS_PER_MM};
use serde::{Deserialize, Serialize};

/// How one level (fine / coarse) of a grid is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GridDraw {
    /// Not drawn.
    None,
    /// Lines (file code 0; Lines / Dots / Do Not Draw = 0 / 1 / 2, measured in RefEDA N-055).
    Lines,
    /// Dots (file code 1, the corpus value).
    #[default]
    Dots,
}

impl GridDraw {
    pub fn code(self) -> i64 {
        match self {
            GridDraw::Lines => 0,
            GridDraw::Dots => 1,
            GridDraw::None => 2,
        }
    }
    pub fn from_code(c: i64) -> GridDraw {
        match c {
            0 => GridDraw::Lines,
            2 => GridDraw::None,
            _ => GridDraw::Dots,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GridDraw::Lines => "Lines",
            GridDraw::Dots => "Dots",
            GridDraw::None => "Do Not Draw",
        }
    }
    pub const ALL: [GridDraw; 3] = [GridDraw::Lines, GridDraw::Dots, GridDraw::None];
}

/// One Cartesian grid of a board (index 0 = the Global Board Snap Grid).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardGrid {
    pub name: String,
    pub step_x: Coord,
    pub step_y: Coord,
    pub origin: Point,
    /// Degrees CCW about the origin.
    pub rotation: f64,
    /// Display unit metric (mm) instead of imperial (mil).
    pub metric: bool,
    /// Lower = wins where grids overlap; the global grid is fixed at 50, a new local grid gets 1.
    pub priority: i64,
    pub enabled: bool,
    /// Applies to component actions (moving / placing components).
    pub comp: bool,
    /// Applies to every other action.
    pub non_comp: bool,
    /// Extents of one quadrant (width, height) from the origin.
    pub extent_x: Coord,
    pub extent_y: Coord,
    /// Quadrant mask: bit 0 = Q1 upper right, 1 = Q2 upper left, 2 = Q3 lower left, 3 = Q4 lower right (file `FLAGS`,
    /// measured in RefEDA N-055: Q1=1, Q2=2, Q3=4, Q4=8).
    pub quadrants: u8,
    pub fine: GridDraw,
    pub coarse: GridDraw,
    /// Fine multiplier (file `MULT`, 1).
    pub mult: i64,
    /// Coarse level = this many fine steps (2, 5 or 10).
    pub mult_large: i64,
    pub color: i64,
    pub color_large: i64,
    /// A polar grid (Q-075): the steps / range below replace `step_x` / `step_y`, extents and quadrants (since 0.31.0).
    #[serde(default)]
    pub polar: Option<PolarGrid>,
}

/// The polar part of a grid (Polar Grid Editor): rings every `radial_step` from `radial_min` to `radial_max` around the
/// origin, spokes every `angular_step` degrees from `start_angle` to `end_angle` (CCW; equal = the full circle).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolarGrid {
    pub angular_step: f64,
    pub radial_step: Coord,
    pub start_angle: f64,
    pub end_angle: f64,
    pub radial_min: Coord,
    pub radial_max: Coord,
    /// Show Origin (Polar Grid Editor; file `SHOWORIGIN=TRUE`, the key is absent when off – measured N-055).
    #[serde(default)]
    pub show_origin: bool,
}

impl PolarGrid {
    /// Span of the angular range in degrees (0 < span ≤ 360).
    pub fn span(&self) -> f64 {
        let d = (self.end_angle - self.start_angle).rem_euclid(360.0);
        if d.abs() < 1e-9 {
            360.0
        } else {
            d
        }
    }
    /// Is the direction `a` (degrees) inside the angular range?
    pub fn holds_angle(&self, a: f64) -> bool {
        let span = self.span();
        span >= 360.0 || (a - self.start_angle).rem_euclid(360.0) <= span + 1e-9
    }
}

/// Kind of a snap guide (Guide Manager, Place › Work Guides).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuideKind {
    Horizontal,
    Vertical,
    /// A line at +45° through the guide's point.
    Plus45,
    /// A line at −45° through the guide's point.
    Minus45,
    Point,
}

impl GuideKind {
    pub const ALL: [GuideKind; 5] = [
        GuideKind::Horizontal,
        GuideKind::Vertical,
        GuideKind::Plus45,
        GuideKind::Minus45,
        GuideKind::Point,
    ];
    pub fn label(self) -> &'static str {
        match self {
            GuideKind::Horizontal => "Horizontal",
            GuideKind::Vertical => "Vertical",
            GuideKind::Plus45 => "+45 Degree",
            GuideKind::Minus45 => "-45 Degree",
            GuideKind::Point => "Point",
        }
    }
    /// File / script name ("Horizontal", "Vertical", "Plus45", "Minus45", "Point").
    pub fn key(self) -> &'static str {
        match self {
            GuideKind::Horizontal => "Horizontal",
            GuideKind::Vertical => "Vertical",
            GuideKind::Plus45 => "Plus45",
            GuideKind::Minus45 => "Minus45",
            GuideKind::Point => "Point",
        }
    }
    pub fn from_key(k: &str) -> Option<GuideKind> {
        GuideKind::ALL
            .into_iter()
            .find(|g| g.key().eq_ignore_ascii_case(k.trim()))
    }
    pub fn is_linear(self) -> bool {
        self != GuideKind::Point
    }
    /// The kind turned by 90° (Space while a guide is placed, Q-136 – OUR rule, the reference does not document
    /// it): horizontal ↔ vertical, +45° ↔ −45°; a point guide stays.
    pub fn turned(self) -> GuideKind {
        match self {
            GuideKind::Horizontal => GuideKind::Vertical,
            GuideKind::Vertical => GuideKind::Horizontal,
            GuideKind::Plus45 => GuideKind::Minus45,
            GuideKind::Minus45 => GuideKind::Plus45,
            GuideKind::Point => GuideKind::Point,
        }
    }
    /// The kind mirrored about a vertical or horizontal axis (X / Y while a guide is placed, Q-136 – OUR rule):
    /// +45° ↔ −45°; horizontal, vertical and point guides stay.
    pub fn mirrored(self) -> GuideKind {
        match self {
            GuideKind::Plus45 => GuideKind::Minus45,
            GuideKind::Minus45 => GuideKind::Plus45,
            k => k,
        }
    }
}

/// One snap guide of a board (since 0.31.0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapGuide {
    pub kind: GuideKind,
    /// A point the guide passes through (a horizontal guide uses only `y`, a vertical one only `x`).
    pub at: Point,
    pub enabled: bool,
    pub color: i64,
}

/// Default colour of a new guide (our choice; the reference default is UNVERIFIED).
pub const GUIDE_COLOR: i64 = 0x00a5ff;

impl SnapGuide {
    pub fn new(kind: GuideKind, at: Point) -> SnapGuide {
        SnapGuide {
            kind,
            at,
            enabled: true,
            color: GUIDE_COLOR,
        }
    }
    /// Unit direction of a linear guide.
    fn dir(&self) -> (f64, f64) {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        match self.kind {
            GuideKind::Horizontal => (1.0, 0.0),
            GuideKind::Vertical => (0.0, 1.0),
            GuideKind::Plus45 => (h, h),
            GuideKind::Minus45 => (h, -h),
            GuideKind::Point => (0.0, 0.0),
        }
    }
    /// Distance from `p` to the guide (the line, or the point).
    pub fn distance(&self, p: Point) -> f64 {
        let (dx, dy) = ((p.x - self.at.x) as f64, (p.y - self.at.y) as f64);
        if self.kind == GuideKind::Point {
            return dx.hypot(dy);
        }
        let (ux, uy) = self.dir();
        (dx * uy - dy * ux).abs()
    }
    /// Where the guide crosses the grid near `p`: a horizontal guide keeps its y and takes the grid x of `snapped`, a
    /// vertical one its x and the grid y; a ±45° guide the point of the line at the grid x of `snapped` (or the grid y
    /// when that is nearer to `p`); a point guide is its point.
    pub fn snap_on(&self, p: Point, snapped: Point) -> Point {
        let a = self.at;
        match self.kind {
            GuideKind::Point => a,
            GuideKind::Horizontal => Point::new(snapped.x, a.y),
            GuideKind::Vertical => Point::new(a.x, snapped.y),
            GuideKind::Plus45 | GuideKind::Minus45 => {
                let s = if self.kind == GuideKind::Plus45 {
                    1
                } else {
                    -1
                };
                let by_x = Point::new(snapped.x, a.y + s * (snapped.x - a.x));
                let by_y = Point::new(a.x + s * (snapped.y - a.y), snapped.y);
                let d = |q: Point| ((q.x - p.x) as f64).hypot((q.y - p.y) as f64);
                if d(by_x) <= d(by_y) {
                    by_x
                } else {
                    by_y
                }
            }
        }
    }
}

/// Priority of the Global Board Snap Grid (fixed).
pub const GLOBAL_GRID_PRIORITY: i64 = 50;
/// Display colours of a new grid (the corpus global grid's values).
pub const GRID_COLOR: i64 = 6049101;
pub const GRID_COLOR_LARGE: i64 = 9473425;

impl BoardGrid {
    /// The Global Board Snap Grid with step `step` (both axes).
    pub fn global(step: Coord) -> BoardGrid {
        BoardGrid {
            name: "Global Board Snap Grid".into(),
            step_x: step,
            step_y: step,
            origin: Point::ORIGIN,
            rotation: 0.0,
            metric: false,
            priority: GLOBAL_GRID_PRIORITY,
            enabled: true,
            comp: true,
            non_comp: true,
            extent_x: 99999 * UNITS_PER_MIL,
            extent_y: 99999 * UNITS_PER_MIL,
            quadrants: 15,
            fine: GridDraw::Dots,
            coarse: GridDraw::Dots,
            mult: 1,
            mult_large: 5,
            color: GRID_COLOR,
            color_large: GRID_COLOR_LARGE,
            polar: None,
        }
    }
    /// The global grid of a board without grid records: metric 0.1 mm.
    pub fn default_global() -> BoardGrid {
        BoardGrid {
            metric: true,
            ..BoardGrid::global(UNITS_PER_MM / 10)
        }
    }
    /// Status bar form of the step: metric with 3 decimals ("0.100mm"), imperial trimmed ("5mil"); "X / Y" when
    /// the steps differ.
    pub fn status_text(&self) -> String {
        if self.polar.is_some() {
            return self.step_text();
        }
        let one = |c: Coord| {
            if self.metric {
                format!("{:.3}mm", c as f64 / UNITS_PER_MM as f64)
            } else {
                format_length(c, false)
            }
        };
        if self.step_x == self.step_y {
            one(self.step_x)
        } else {
            format!("{}/{}", one(self.step_x), one(self.step_y))
        }
    }
    /// A new local Cartesian grid (Grid Manager › Add Cartesian Grid): 1 mm metric or 50 mil imperial, 1000 mil
    /// extents in all four quadrants around `origin`, priority 1.
    pub fn local(name: &str, origin: Point, metric: bool) -> BoardGrid {
        let step = if metric {
            UNITS_PER_MM
        } else {
            50 * UNITS_PER_MIL
        };
        BoardGrid {
            name: name.into(),
            origin,
            metric,
            priority: 1,
            extent_x: 1000 * UNITS_PER_MIL,
            extent_y: 1000 * UNITS_PER_MIL,
            ..BoardGrid::global(step)
        }
    }
    /// A new local polar grid (Grid Manager › Add Polar Grid): 15° spokes, 1 mm (metric) / 50 mil rings out to 20 mm
    /// / 1000 mil, the full circle, priority 1; the fine level drawn as lines (our choice – rings and spokes read
    /// better than the dots where they cross; the reference default is UNVERIFIED).
    pub fn local_polar(name: &str, origin: Point, metric: bool) -> BoardGrid {
        let (step, max) = if metric {
            (UNITS_PER_MM, 20 * UNITS_PER_MM)
        } else {
            (50 * UNITS_PER_MIL, 1000 * UNITS_PER_MIL)
        };
        BoardGrid {
            polar: Some(PolarGrid {
                angular_step: 15.0,
                radial_step: step,
                start_angle: 0.0,
                end_angle: 360.0,
                radial_min: 0,
                // the radii are stored as mil text with 4 decimals: on the file resolution
                radial_max: file_res(max),
                show_origin: false,
            }),
            fine: GridDraw::Lines,
            ..BoardGrid::local(name, origin, metric)
        }
    }
    /// Grid kind for the windows ("Cartesian" / "Polar").
    pub fn kind_label(&self) -> &'static str {
        if self.polar.is_some() {
            "Polar"
        } else {
            "Cartesian"
        }
    }
    /// Is `p` inside this grid's area (enabled quadrants, extents; for a polar grid the angular and radial ranges)?
    /// The global grid covers everything.
    pub fn contains(&self, p: Point) -> bool {
        if self.priority == GLOBAL_GRID_PRIORITY {
            return true;
        }
        if let Some(pg) = &self.polar {
            let (dx, dy) = ((p.x - self.origin.x) as f64, (p.y - self.origin.y) as f64);
            let r = dx.hypot(dy);
            let a = dy.atan2(dx).to_degrees();
            return r >= pg.radial_min as f64 - 0.5
                && r <= pg.radial_max as f64 + 0.5
                && (r < 0.5 || pg.holds_angle(a));
        }
        let (dx, dy) = self.local_xy(p);
        let q = match (dx >= 0.0, dy >= 0.0) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        self.quadrants & (1 << q) != 0
            && dx.abs() <= self.extent_x as f64
            && dy.abs() <= self.extent_y as f64
    }
    /// `p` relative to the origin in the grid's own (rotated) axes.
    fn local_xy(&self, p: Point) -> (f64, f64) {
        let (dx, dy) = ((p.x - self.origin.x) as f64, (p.y - self.origin.y) as f64);
        if self.rotation == 0.0 {
            return (dx, dy);
        }
        let (s, c) = (-self.rotation).to_radians().sin_cos();
        (dx * c - dy * s, dx * s + dy * c)
    }
    /// Nearest grid point to `p` (steps along the grid's own axes from its origin; on a polar grid the nearest ring
    /// at the nearest spoke, kept inside the ranges).
    pub fn snap(&self, p: Point) -> Point {
        if let Some(pg) = &self.polar {
            let (dx, dy) = ((p.x - self.origin.x) as f64, (p.y - self.origin.y) as f64);
            let rs = pg.radial_step.max(1) as f64;
            let (rmin, rmax) = (
                pg.radial_min as f64,
                pg.radial_max.max(pg.radial_min) as f64,
            );
            let r = dx.hypot(dy);
            // rings counted from the minimum radius
            let mut rr = rmin + ((r - rmin) / rs).round() * rs;
            if rr > rmax + 0.5 {
                rr = rmin + ((rmax - rmin) / rs).floor() * rs;
            }
            rr = rr.max(rmin);
            if rr < 0.5 {
                return self.origin;
            }
            let st = if pg.angular_step > 1e-6 {
                pg.angular_step
            } else {
                360.0
            };
            let a = dy.atan2(dx).to_degrees();
            let k = ((a - pg.start_angle).rem_euclid(360.0) / st).round();
            let span = pg.span();
            let mut aa = k * st;
            if span < 360.0 && aa > span + 1e-9 {
                // outside the range: the nearer end spoke
                let last = (span / st).floor() * st;
                let rel = (a - pg.start_angle).rem_euclid(360.0);
                aa = if rel - span < 360.0 - rel { last } else { 0.0 };
            }
            let ang = (pg.start_angle + aa).to_radians();
            return Point::new(
                self.origin.x + (rr * ang.cos()).round() as Coord,
                self.origin.y + (rr * ang.sin()).round() as Coord,
            );
        }
        let (dx, dy) = self.local_xy(p);
        let sx = self.step_x.max(1) as f64;
        let sy = self.step_y.max(1) as f64;
        let (gx, gy) = ((dx / sx).round() * sx, (dy / sy).round() * sy);
        let (wx, wy) = if self.rotation == 0.0 {
            (gx, gy)
        } else {
            let (s, c) = self.rotation.to_radians().sin_cos();
            (gx * c - gy * s, gx * s + gy * c)
        };
        Point::new(
            self.origin.x + wx.round() as Coord,
            self.origin.y + wy.round() as Coord,
        )
    }
    /// Does the grid apply to this kind of action?
    pub fn applies(&self, component_action: bool) -> bool {
        self.enabled
            && if component_action {
                self.comp
            } else {
                self.non_comp
            }
    }
    /// Step as text in the grid's unit ("0.5mm", "5mil"; X only when both are equal, else "X/Y"; a polar grid
    /// "15° / 1mm").
    pub fn step_text(&self) -> String {
        let one = |c: Coord| format_length(c, self.metric);
        if let Some(pg) = &self.polar {
            return format!("{}° / {}", trim_num(pg.angular_step), one(pg.radial_step));
        }
        if self.step_x == self.step_y {
            one(self.step_x)
        } else {
            format!("{} / {}", one(self.step_x), one(self.step_y))
        }
    }
}

/// A number with trailing zeros trimmed ("15", "7.5").
pub fn trim_num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// Direction (degrees) a component placed at `p` over a polar grid faces: the direction from the point to the grid's
/// origin – None when no polar grid applies there (component action). UNVERIFIED which edge of a footprint the
/// reference turns towards the origin; ours turns the footprint's +X axis to point away from the origin (rotation =
/// the angle of the radius), so pin 1 of a radial row lies on the inner side for footprints drawn along +X.
pub fn polar_rotation_at(grids: &[BoardGrid], p: Point) -> Option<f64> {
    let g = &grids[grid_index_at(grids, p, true)?];
    g.polar.as_ref()?;
    let (dx, dy) = ((p.x - g.origin.x) as f64, (p.y - g.origin.y) as f64);
    if dx.hypot(dy) < 1.0 {
        return None;
    }
    Some(dy.atan2(dx).to_degrees().rem_euclid(360.0))
}

/// `p` snapped to the grid that applies there and then onto the nearest enabled guide within `range` (a linear guide
/// where it crosses the grid, a point guide at its point), on the file resolution.
pub fn snap_point_guided(
    grids: &[BoardGrid],
    guides: &[SnapGuide],
    p: Point,
    component_action: bool,
    range: Coord,
) -> Point {
    let g = snap_point(grids, p, component_action);
    let best = guides
        .iter()
        .filter(|s| s.enabled)
        .map(|s| (s.distance(p), s))
        .filter(|(d, _)| *d <= range as f64)
        // a point guide wins over a line in range
        .min_by(|a, b| {
            (a.1.kind.is_linear(), a.0)
                .partial_cmp(&(b.1.kind.is_linear(), b.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    match best {
        Some((_, s)) => {
            let q = s.snap_on(p, g);
            Point::new(file_res(q.x), file_res(q.y))
        }
        None => g,
    }
}

/// A length in mm or mil, trailing zeros trimmed ("0.5mm", "25mil").
pub fn format_length(c: Coord, metric: bool) -> String {
    let (v, u) = if metric {
        (c as f64 / UNITS_PER_MM as f64, "mm")
    } else {
        (c as f64 / UNITS_PER_MIL as f64, "mil")
    };
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}{u}", if s == "-0" { "0" } else { s })
}

/// The grid that applies at `p` for an action: the enabled, applicable grid with the lowest priority number whose area
/// holds `p`; the global grid when no other does (index into `grids`). `None` only for an empty list.
pub fn grid_index_at(grids: &[BoardGrid], p: Point, component_action: bool) -> Option<usize> {
    grids
        .iter()
        .enumerate()
        .filter(|(i, g)| (*i == 0 || g.applies(component_action)) && g.contains(p))
        .min_by_key(|(i, g)| {
            (
                if *i == 0 {
                    GLOBAL_GRID_PRIORITY
                } else {
                    g.priority
                },
                *i,
            )
        })
        .map(|(i, _)| i)
}

/// On the length grid of the file being edited ([`crate::units::file_len`]: 1e-4 mil for a PcbDoc, 1 nm for a KiCad
/// board) so a stored coordinate is exact.
fn file_res(v: Coord) -> Coord {
    crate::units::file_len(v)
}

/// `p` snapped to the grid that applies there (default 5 mil global grid for an empty list), then onto the file
/// resolution.
pub fn snap_point(grids: &[BoardGrid], p: Point, component_action: bool) -> Point {
    let g = match grid_index_at(grids, p, component_action) {
        Some(i) => grids[i].snap(p),
        None => BoardGrid::default_global().snap(p),
    };
    Point::new(file_res(g.x), file_res(g.y))
}

/// A move `d` (drag / paste offset) in whole steps of the grid that applies at `at` (rotation ignored), on the file
/// resolution.
pub fn snap_delta(grids: &[BoardGrid], at: Point, d: Point, component_action: bool) -> Point {
    // over a polar grid the moved point itself lands on the grid
    let to = Point::new(at.x + d.x, at.y + d.y);
    if let Some(i) =
        grid_index_at(grids, to, component_action).filter(|&i| grids[i].polar.is_some())
    {
        let q = grids[i].snap(to);
        return Point::new(file_res(q.x - at.x), file_res(q.y - at.y));
    }
    let (sx, sy) = match grid_index_at(grids, at, component_action) {
        Some(i) if grids[i].polar.is_none() => (grids[i].step_x.max(1), grids[i].step_y.max(1)),
        Some(_) => (grids[0].step_x.max(1), grids[0].step_y.max(1)),
        None => (UNITS_PER_MM / 10, UNITS_PER_MM / 10),
    };
    let r = |v: Coord, s: Coord| file_res((v as f64 / s as f64).round() as Coord * s);
    Point::new(r(d.x, sx), r(d.y, sy))
}

/// Standard steps of the G menu: metric ones in mm, imperial ones in mil (the reference tool's G menu lists the
/// common values of the document's unit; this list is our choice of common values).
pub const METRIC_STEPS_MM: [f64; 9] = [0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0];
pub const IMPERIAL_STEPS_MIL: [f64; 10] =
    [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 250.0, 500.0];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{mil, mm};

    #[test]
    fn global_snaps_everywhere() {
        let g = BoardGrid::global(mm(0.5));
        assert_eq!(
            g.snap(Point::new(mm(1.26), mm(-0.74))),
            Point::new(mm(1.5), mm(-0.5))
        );
        assert!(g.contains(Point::new(mm(1e5), 0)));
    }

    #[test]
    fn local_grid_area_and_priority() {
        let mut gl = BoardGrid::local("Local", Point::new(mil(1000.0), mil(1000.0)), false);
        gl.step_x = mil(25.0);
        gl.step_y = mil(25.0);
        gl.extent_x = mil(500.0);
        gl.extent_y = mil(500.0);
        let grids = vec![BoardGrid::global(mil(5.0)), gl.clone()];
        let inside = Point::new(mil(1100.0), mil(1100.0));
        let outside = Point::new(mil(2000.0), mil(1100.0));
        assert_eq!(grid_index_at(&grids, inside, false), Some(1));
        assert_eq!(grid_index_at(&grids, outside, false), Some(0));
        // only the upper-right quadrant enabled
        let mut g2 = grids.clone();
        g2[1].quadrants = 1;
        assert_eq!(
            grid_index_at(&g2, Point::new(mil(900.0), mil(1100.0)), false),
            Some(0)
        );
        assert_eq!(grid_index_at(&g2, inside, false), Some(1));
        // component-only grid does not apply to other actions
        g2[1].non_comp = false;
        assert_eq!(grid_index_at(&g2, inside, false), Some(0));
        assert_eq!(grid_index_at(&g2, inside, true), Some(1));
        // disabled
        g2[1].enabled = false;
        assert_eq!(grid_index_at(&g2, inside, true), Some(0));
        assert_eq!(
            gl.snap(Point::new(mil(1013.0), mil(987.0))),
            Point::new(mil(1025.0), mil(975.0))
        );
    }

    #[test]
    fn rotated_grid_snaps_along_its_axes() {
        let mut g = BoardGrid::local("R", Point::ORIGIN, true);
        g.rotation = 90.0;
        g.step_x = mm(1.0);
        g.step_y = mm(2.0);
        // grid x axis points up: a point 1.1 mm up snaps to 1 mm, 1.2 mm left snaps to 2 mm (the y step)
        let s = g.snap(Point::new(mm(-1.2), mm(1.1)));
        assert!(
            (s.x - mm(-2.0)).abs() <= 1 && (s.y - mm(1.0)).abs() <= 1,
            "{s:?}"
        );
    }

    #[test]
    fn polar_grid_snaps_to_rings_and_spokes_inside_its_ranges() {
        let mut g = BoardGrid::local_polar("P", Point::new(mm(10.0), mm(10.0)), true);
        // 15° spokes, 1 mm rings out to 20 mm
        let p = Point::new(mm(10.0) + mm(3.1), mm(10.0) + mm(0.4)); // r 3.13, 7.4°
        let s = g.snap(p);
        let ex = Point::new(mm(10.0) + mm(3.0), mm(10.0));
        assert!((s.x - ex.x).abs() <= 1 && (s.y - ex.y).abs() <= 1, "{s:?}");
        let p = Point::new(mm(10.0) + mm(2.0), mm(10.0) + mm(2.1)); // 46.4°, r 2.9
        let s = g.snap(p);
        let a = 45f64.to_radians();
        assert!((s.x - (mm(10.0) + (mm(3.0) as f64 * a.cos()).round() as Coord)).abs() <= 1);
        assert!(g.contains(p));
        assert!(!g.contains(Point::new(mm(40.0), mm(10.0))));
        // a quarter range 0..90 with rings 5..10 mm
        let pg = g.polar.as_mut().unwrap();
        pg.start_angle = 0.0;
        pg.end_angle = 90.0;
        pg.radial_min = mm(5.0);
        pg.radial_max = mm(10.0);
        assert!(!g.contains(Point::new(mm(10.0) - mm(6.0), mm(10.0)))); // 180°
        assert!(!g.contains(Point::new(mm(10.0) + mm(2.0), mm(10.0)))); // r 2 < 5
        assert!(g.contains(Point::new(mm(10.0) + mm(6.0), mm(10.0) + mm(1.0))));
        // inside radius snaps up to the first ring
        let s = g.snap(Point::new(mm(10.0) + mm(4.0), mm(10.0) + mm(0.1)));
        assert_eq!(s, Point::new(mm(15.0), mm(10.0)));
        // a direction just past the range end snaps to the 90° spoke
        let s = g.snap(Point::new(mm(10.0) - mm(0.5), mm(10.0) + mm(7.0)));
        assert!(
            (s.x - mm(10.0)).abs() <= 1 && (s.y - mm(17.0)).abs() <= 1,
            "{s:?}"
        );
        assert_eq!(g.step_text(), "15° / 1mm");
        // the polar grid applies only inside its range; component rotation faces it
        let grids = vec![BoardGrid::global(mm(0.5)), g.clone()];
        assert_eq!(
            grid_index_at(&grids, Point::new(mm(16.0), mm(11.0)), true),
            Some(1)
        );
        let r = polar_rotation_at(&grids, Point::new(mm(10.0), mm(17.0))).unwrap();
        assert!((r - 90.0).abs() < 1e-9);
        assert_eq!(
            polar_rotation_at(&grids, Point::new(mm(1.0), mm(1.0))),
            None
        );
        // a drag onto the polar grid lands on it
        let d = snap_delta(
            &grids,
            Point::new(mm(15.2), mm(10.1)),
            Point::new(mm(1.0), mm(0.0)),
            false,
        );
        let end = Point::new(mm(15.2) + d.x, mm(10.1) + d.y);
        assert!(
            (end.x - mm(16.0)).abs() <= 300 && (end.y - mm(10.0)).abs() <= 300,
            "{end:?}"
        );
    }

    #[test]
    fn guides_pull_the_cursor_where_they_cross_the_grid() {
        let grids = vec![BoardGrid::global(mm(1.0))];
        let guides = vec![
            SnapGuide::new(GuideKind::Horizontal, Point::new(0, mm(5.25))),
            SnapGuide::new(GuideKind::Vertical, Point::new(mm(20.3), 0)),
            SnapGuide::new(GuideKind::Plus45, Point::new(mm(30.0), mm(0.5))),
            SnapGuide::new(GuideKind::Point, Point::new(mm(40.33), mm(40.77))),
        ];
        let r = mm(0.4);
        let fp = |x: Coord, y: Coord| Point::new(file_res(x), file_res(y));
        // near the horizontal guide: its y, grid x
        assert_eq!(
            snap_point_guided(&grids, &guides, Point::new(mm(3.2), mm(5.1)), false, r),
            fp(mm(3.0), mm(5.25))
        );
        // near the vertical guide
        assert_eq!(
            snap_point_guided(&grids, &guides, Point::new(mm(20.1), mm(7.7)), false, r),
            fp(mm(20.3), mm(8.0))
        );
        // on the +45 line through (30, 0.5): x on the grid, y = x - 29.5
        assert_eq!(
            snap_point_guided(&grids, &guides, Point::new(mm(33.1), mm(3.5)), false, r),
            fp(mm(33.0), mm(3.5))
        );
        // point guide in range wins
        assert_eq!(
            snap_point_guided(&grids, &guides, Point::new(mm(40.5), mm(40.6)), false, r),
            fp(mm(40.33), mm(40.77))
        );
        // out of range / disabled: plain grid
        assert_eq!(
            snap_point_guided(&grids, &guides, Point::new(mm(10.2), mm(10.2)), false, r),
            fp(mm(10.0), mm(10.0))
        );
        let mut off = guides.clone();
        off[0].enabled = false;
        assert_eq!(
            snap_point_guided(&grids, &off, Point::new(mm(3.2), mm(5.1)), false, r),
            fp(mm(3.0), mm(5.0))
        );
        assert_eq!(GuideKind::from_key("minus45"), Some(GuideKind::Minus45));
    }

    #[test]
    fn texts() {
        assert_eq!(format_length(mm(0.5), true), "0.5mm");
        assert_eq!(format_length(mil(25.0), false), "25mil");
        let mut g = BoardGrid::global(mil(5.0));
        assert_eq!(g.step_text(), "5mil");
        g.step_y = mil(10.0);
        assert_eq!(g.step_text(), "5mil / 10mil");
    }
}
