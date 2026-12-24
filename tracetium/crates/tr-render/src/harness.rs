//! The look of the harness objects of a sheet (QUEUE Q-230, owner click-through 2026-11-21 §2: "signal harnesses,
//! harness connectors / entries and harness-type ports are not drawn at all").
//!
//! Measured in the reference (scratch sheet "Kind 4": connectors with 1–4 entries on all four sides, a signal harness
//! from a connector to a harness-type port, free harnesses of every line width; vector export + captures agree, ±1 mil;
//! reports/refeda-session/README.md Kind 4). The records live in the file's second list (`Sheet::additional`).
//! - Connector (record 215): `Location` = top-left corner, `XSize` × `YSize` (10-mil units). `HarnessConnectorSide`
//!   1 (default) = entries on the LEFT edge, the bracket on the RIGHT; 0 = mirrored; 2 = bracket on the TOP, entries on
//!   the bottom edge; 3 = bracket at the bottom, entries on the top edge. The box keeps XSize × YSize on every side.
//!   Fill #EDF2FB (AreaColor): a rectangle whose two bracket-side corners are rounded (radius 50) and that stops 50 mil
//!   before the bracket edge, plus a rounded bump reaching 12.5 mil from that edge at the primary position. The bracket
//!   (Color #8F9EC9, 10 mil for LineWidth 1): a 45° chamfer of 50 from the corner, a line 50 mil inside the edge, a
//!   triangular peak touching the edge at `PrimaryConnectionPosition` (10-mil units from the top / from the left), the
//!   chamfer at the other end.
//! - Entry (record 216, child of a connector): a 20-mil diamond (±10, Color) on the entry edge, `DistanceFromTop`
//!   100-mil units from the top (from the left on sides 2 / 3); the name (TextColor, TextFontID) 47 mil inside the edge,
//!   vertically centred on the entry line (baseline 31 mil below it for the 10-point default); sides 2 / 3 read bottom
//!   → top.
//! - Connector type (record 217, child of a connector): its `Text` at its stored location (the measured labels had
//!   none and were drawn at the sheet origin).
//! - Signal harness (record 218): per segment an outer stroke #CBDAFF 20 / 30 / 50 / 70 mil for LineWidth 0 / 1 / 2 / 3,
//!   hatch strokes in Color (16.6 mil) every 100 mil starting 20 mil from the segment's lower-coordinate end, each 40 mil
//!   along and (outer width − 15) across, then the centre stroke in Color, 10 mil.
//! - Harness-type port (record 18 with `HarnessType`): tips on both ends whatever the I/O type, the harness-entry colours
//!   and shadow copy (+5, −10) – see [`port_look`].
//!
//! UNVERIFIED (the nearest measured rule is applied): a harness-type port of `Height` below 100 mil (drawn 100 mil
//! high like any port), `PrimaryConnectionPosition` other than 10 and 50 (a peak of 50 mil
//! below 300 mil, of 100 mil from there – measured: 50 at 100 mil, 100 at 500 mil), the bracket width for LineWidth
//! 0 / 2 / 3 (10 mil like 1), the corner joins of a bent harness (plain segment ends), the screen look of the bracket (a
//! smooth brace in RefEDA; drawn here as in its vector export).
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point};

/// Record numbers of the harness objects.
pub const CONNECTOR: u32 = 215;
pub const ENTRY: u32 = 216;
pub const CONNECTOR_TYPE: u32 = 217;
pub const SIGNAL_HARNESS: u32 = 218;

/// Outer stroke of a signal harness (RGB) and its width per LineWidth 0…3 (mil).
pub const HARNESS_OUTER: [u8; 3] = [0xCB, 0xDA, 0xFF];
pub const HARNESS_OUTER_MIL: [f64; 4] = [20.0, 30.0, 50.0, 70.0];
/// Centre stroke and hatch stroke widths (mil).
pub const HARNESS_CENTRE_MIL: f64 = 10.0;
pub const HATCH_WIDTH_MIL: f64 = 16.6;
/// Hatch pitch, first hatch offset and length along the segment (mil).
pub const HATCH_PITCH_MIL: f64 = 100.0;
pub const HATCH_START_MIL: f64 = 20.0;
pub const HATCH_LEN_MIL: f64 = 40.0;
/// Bracket stroke width (mil) and the entry diamond's half size (mil).
pub const BRACKET_MIL: f64 = 10.0;
pub const ENTRY_DOT_MIL: f64 = 10.0;
/// Where an entry's name starts, from the entry edge (mil).
pub const ENTRY_TEXT_INSET_MIL: f64 = 47.0;
/// Where a harness-type port's name starts, from its Location end (mil).
pub const PORT_TEXT_INSET_MIL: f64 = 100.0;

/// An RGB triple in the file's colour encoding (0x00BBGGRR, as `crate::sheet::color` reads it).
pub fn file_colour(c: [u8; 3]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

/// Is `o` one of the harness kinds this module draws?
pub fn is_harness(o: &SchObject) -> bool {
    matches!(
        o.kind,
        SchKind::Other(CONNECTOR | ENTRY | CONNECTOR_TYPE | SIGNAL_HARNESS)
    )
}

/// The connector frame: `side`, the box, and a map from (along the bracket edge, depth inward from it) in mil to the
/// sheet. `len` = length of the bracket edge, `depth` = the box size across it.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub side: i64,
    start: Point,
    along: (i64, i64),
    inward: (i64, i64),
    pub len_mil: f64,
    pub depth_mil: f64,
    /// Primary connection position along the bracket edge (mil).
    pub primary_mil: f64,
}

impl Frame {
    pub fn of(o: &SchObject) -> Frame {
        let p = &o.props;
        let xs = p.get_i64("XSize").unwrap_or(0).max(0) as f64 * 10.0;
        let ys = p.get_i64("YSize").unwrap_or(0).max(0) as f64 * 10.0;
        let side = p.get_i64("HarnessConnectorSide").unwrap_or(1);
        let primary_mil = p.get_i64("PrimaryConnectionPosition").unwrap_or(10) as f64 * 10.0;
        let (x, y) = (o.location.x, o.location.y);
        let (start, along, inward, len_mil, depth_mil) = match side {
            0 => (Point::new(x, y), (0, -1), (1, 0), ys, xs),
            2 => (Point::new(x, y), (1, 0), (0, -1), xs, ys),
            3 => (Point::new(x, y - mil(ys)), (1, 0), (0, 1), xs, ys),
            _ => (Point::new(x + mil(xs), y), (0, -1), (-1, 0), ys, xs),
        };
        Frame {
            side,
            start,
            along,
            inward,
            len_mil,
            depth_mil,
            primary_mil,
        }
    }

    /// Sheet point of (along, depth) in mil.
    pub fn at(&self, t: f64, d: f64) -> Point {
        let (t, d) = (mil(t), mil(d));
        self.start
            + Point::new(
                self.along.0 * t + self.inward.0 * d,
                self.along.1 * t + self.inward.1 * d,
            )
    }

    /// Size of the chamfer / peak (mil): measured 50 at a primary position of 100 mil, 100 at 500 mil.
    pub fn peak_mil(&self) -> f64 {
        if self.primary_mil >= 300.0 {
            100.0
        } else {
            50.0
        }
    }

    /// The bracket as polylines (sheet points).
    pub fn bracket(&self) -> Vec<Vec<Point>> {
        let (s, p, l) = (self.peak_mil(), self.primary_mil, self.len_mil);
        let mut main = vec![self.at(0.0, 2.0 * s), self.at(s, s)];
        if p - s > s {
            main.push(self.at(p - s, s));
        }
        main.push(self.at(p, 0.0));
        main.push(self.at(p + s, s));
        main.push(self.at(l - s, s));
        main.push(self.at(l, 2.0 * s));
        vec![main]
    }

    /// The fill as convex pieces (sheet points): the body with its two rounded bracket-side corners, and the bump at
    /// the primary position as triangles around the middle of its base.
    pub fn fill(&self) -> Vec<Vec<Point>> {
        let (s, p, l, dd) = (
            self.peak_mil(),
            self.primary_mil,
            self.len_mil,
            self.depth_mil,
        );
        let k = s / 50.0;
        // measured corner arc (radius 50) and bump (5 points), scaled with the peak size
        let corner = [(0.0, 100.0), (6.2, 75.0), (25.0, 56.2), (50.0, 50.0)];
        let mut body = vec![self.at(0.0, dd)];
        body.extend(corner.iter().map(|&(t, d)| self.at(t * k, d * k)));
        body.extend(corner.iter().rev().map(|&(t, d)| self.at(l - t * k, d * k)));
        body.push(self.at(l, dd));
        let bump = [
            (-37.5, 50.0),
            (-16.8, 37.5),
            (0.0, 12.5),
            (16.7, 37.5),
            (37.5, 50.0),
        ];
        let base = self.at(p, s);
        let pts: Vec<Point> = bump
            .iter()
            .map(|&(t, d)| self.at(p + t * k, d * k))
            .collect();
        let mut out = vec![body];
        out.extend(pts.windows(2).map(|w| vec![base, w[0], w[1]]));
        out
    }

    /// Hot spot and text anchor of an entry `distance_mil` from the start of the entry edge, with the text's
    /// orientation and justification (3 = left, 5 = right of its reading direction; vertically centred).
    pub fn entry(&self, distance_mil: f64) -> EntryLook {
        let d = self.depth_mil;
        // the entry edge is the far side of the frame; on sides 0 / 1 entries count from the top (= along), on 2 / 3
        // from the left (= along too)
        let at = self.at(distance_mil, d);
        let text_at = self.at(distance_mil, d - ENTRY_TEXT_INSET_MIL);
        let (orient, just) = match self.side {
            0 => (0, 5),
            2 => (1, 3),
            3 => (1, 5),
            _ => (0, 3),
        };
        let e = mil(ENTRY_DOT_MIL);
        EntryLook {
            at,
            dot: vec![
                at + Point::new(-e, 0),
                at + Point::new(0, e),
                at + Point::new(e, 0),
                at + Point::new(0, -e),
            ],
            text_at,
            text_orient: orient,
            text_just: just,
        }
    }
}

/// What is drawn for one harness entry.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryLook {
    pub at: Point,
    pub dot: Vec<Point>,
    pub text_at: Point,
    pub text_orient: u8,
    pub text_just: u8,
}

/// The connector that owns `o` (an entry or a type label) in `sheet.additional`.
pub fn owner<'a>(sheet: &'a Sheet, o: &SchObject) -> Option<&'a SchObject> {
    let w = o.owner?;
    sheet
        .additional
        .get(w.0 as usize)
        .filter(|c| c.kind == SchKind::Other(CONNECTOR))
}

/// Distance of an entry from the start of its connector's entry edge (mil).
pub fn entry_distance_mil(o: &SchObject) -> f64 {
    let p = &o.props;
    p.get_i64("DistanceFromTop").unwrap_or(0) as f64 * 100.0
        + p.get_i64("DistanceFromTop_Frac1").unwrap_or(0) as f64 / 100_000.0 * 10.0
}

/// One drawn piece of a signal harness segment.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentLook {
    pub a: Point,
    pub b: Point,
    pub outer_mil: f64,
    pub hatches: Vec<(Point, Point)>,
}

/// The segments of signal harness `o`.
pub fn signal_harness(o: &SchObject) -> Vec<SegmentLook> {
    let w = o.props.get_i64("LineWidth").unwrap_or(0).clamp(0, 3) as usize;
    let outer = HARNESS_OUTER_MIL[w];
    let across = outer - 15.0;
    o.points
        .windows(2)
        .filter(|s| s[0] != s[1])
        .map(|s| {
            // from the lower-coordinate end
            let (a, b) = if (s[0].x, s[0].y) <= (s[1].x, s[1].y) {
                (s[0], s[1])
            } else {
                (s[1], s[0])
            };
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let len = dx.hypot(dy);
            let (ux, uy) = (dx / len, dy / len);
            // across: +Y on a horizontal segment, +X on a vertical one (measured "\" lean)
            let (nx, ny) = (uy.abs(), ux.abs());
            let len_mil = len / mil(1.0) as f64;
            let p = |t: f64, c: f64| {
                let (t, c) = (t * mil(1.0) as f64, c * mil(1.0) as f64);
                Point::new(
                    a.x + (ux * t + nx * c).round() as Coord,
                    a.y + (uy * t + ny * c).round() as Coord,
                )
            };
            let mut hatches = Vec::new();
            let mut t = HATCH_START_MIL;
            while t + HATCH_LEN_MIL <= len_mil + 1e-6 {
                hatches.push((p(t, across / 2.0), p(t + HATCH_LEN_MIL, -across / 2.0)));
                t += HATCH_PITCH_MIL;
            }
            SegmentLook {
                a,
                b,
                outer_mil: outer,
                hatches,
            }
        })
        .collect()
}

/// Does port `o` carry a harness type (drawn with the harness look)?
pub fn harness_port(o: &SchObject) -> bool {
    o.props
        .get("HarnessType")
        .is_some_and(|h| !h.trim().is_empty())
}

/// The look of a harness-type port: tips of half the height on BOTH ends whatever the I/O type, the name starting
/// 100 mil from the Location end (vertically centred), the shadow copy offset (+5, −10) mil.
pub fn port_look(o: &SchObject) -> (crate::port::PortLook, Vec<Point>) {
    let mut look = crate::port::look(o, (false, false));
    let up = crate::port::vertical(o);
    let (a, b) = crate::port::ends(o);
    let len = (b.x - a.x) + (b.y - a.y);
    let h = crate::port::height(o) / 2;
    let t = h.min(len / 2);
    let u = |d: Coord| {
        if up {
            Point::new(0, d)
        } else {
            Point::new(d, 0)
        }
    };
    let n = |d: Coord| {
        if up {
            Point::new(-d, 0)
        } else {
            Point::new(0, d)
        }
    };
    look.outline = vec![
        a + u(t) + n(h),
        b - u(t) + n(h),
        b,
        b - u(t) - n(h),
        a + u(t) - n(h),
        a,
    ];
    look.tips = (true, true);
    look.text_at = a + u(mil(PORT_TEXT_INSET_MIL).min(len / 2));
    look.text_just = 3;
    let off = Point::new(
        mil(crate::sheet_entry::HARNESS_SHADOW_MIL.0),
        mil(crate::sheet_entry::HARNESS_SHADOW_MIL.1),
    );
    let shadow = look.outline.iter().map(|p| *p + off).collect();
    (look, shadow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchId;

    fn mils(p: Point) -> (f64, f64) {
        (p.x as f64 / mil(1.0) as f64, p.y as f64 / mil(1.0) as f64)
    }

    fn connector(x: i64, y: i64, xs: i64, ys: i64, side: Option<i64>, primary: i64) -> SchObject {
        let mut o = SchObject::new(SchId(0), SchKind::Other(CONNECTOR));
        o.location = Point::new(mil(x as f64 * 10.0), mil(y as f64 * 10.0));
        o.props.set("XSize", xs.to_string());
        o.props.set("YSize", ys.to_string());
        o.props
            .set("PrimaryConnectionPosition", primary.to_string());
        if let Some(s) = side {
            o.props.set("HarnessConnectorSide", s.to_string());
        }
        o
    }

    /// Connector C0 of the measured sheet (Location 100/600, 80×100, side 1, primary 10): the bracket of the vector
    /// export – (1700,6000) → (1750,5950) → (1800,5900) → (1750,5850) → (1750,5050) → (1700,5000).
    #[test]
    fn default_connector_bracket_is_the_measured_one() {
        let f = Frame::of(&connector(100, 600, 80, 100, None, 10));
        let b: Vec<(f64, f64)> = f.bracket()[0].iter().map(|p| mils(*p)).collect();
        assert_eq!(
            b,
            vec![
                (1700.0, 6000.0),
                (1750.0, 5950.0),
                (1800.0, 5900.0),
                (1750.0, 5850.0),
                (1750.0, 5050.0),
                (1700.0, 5000.0)
            ]
        );
    }

    /// The measured fill of C0: from (1000,6000) along the top to 1700, rounded into x 1750 at 5950, the bump's tip at
    /// (1787.5, 5900), down to 5050, rounded back to (1700,5000) and (1000,5000).
    #[test]
    fn default_connector_fill_follows_the_measured_outline() {
        let f = Frame::of(&connector(100, 600, 80, 100, None, 10));
        let pieces = f.fill();
        let body: Vec<(f64, f64)> = pieces[0].iter().map(|p| mils(*p)).collect();
        assert_eq!(body.first(), Some(&(1000.0, 6000.0)));
        assert!(body.contains(&(1700.0, 6000.0)));
        assert!(body.contains(&(1750.0, 5950.0)));
        assert!(body.contains(&(1750.0, 5050.0)));
        assert!(body.contains(&(1700.0, 5000.0)));
        assert_eq!(body.last(), Some(&(1000.0, 5000.0)));
        let tip = pieces[1..]
            .iter()
            .flatten()
            .map(|p| mils(*p))
            .fold(0.0f64, |m, p| m.max(p.0));
        assert!((tip - 1787.5).abs() < 0.01, "bump tip {tip}");
        // the bump spans 5862.5 … 5937.5 around the primary position 5900
        assert_eq!(pieces.len(), 5);
    }

    /// Sides 0 / 2 / 3 (the patched copy of the measured sheet): mirrored bracket with the peak on Location.X; on
    /// top with the peak on Location.Y 100 mil from the left; at the bottom on Location.Y − YSize.
    #[test]
    fn connector_sides_put_the_peak_on_the_measured_edge() {
        let peak = |side| {
            let f = Frame::of(&connector(100, 600, 80, 100, Some(side), 10));
            mils(f.bracket()[0][2])
        };
        assert_eq!(peak(1), (1800.0, 5900.0));
        assert_eq!(peak(0), (1000.0, 5900.0));
        assert_eq!(peak(2), (1100.0, 6000.0));
        assert_eq!(peak(3), (1100.0, 5000.0));
    }

    /// Primary position 50 (500 mil): the peak at 500 mil, chamfer and peak 100 (measured on C2 of the sides sheet).
    #[test]
    fn primary_position_moves_the_peak() {
        let f = Frame::of(&connector(100, 600, 80, 100, None, 50));
        let b: Vec<(f64, f64)> = f.bracket()[0].iter().map(|p| mils(*p)).collect();
        assert_eq!(b[0], (1600.0, 6000.0));
        assert_eq!(b[1], (1700.0, 5900.0));
        assert!(b.contains(&(1800.0, 5500.0)));
    }

    /// Entries: a ±10 mil diamond on the entry edge at DistanceFromTop × 100 mil; the name 47 mil inside.
    #[test]
    fn entries_sit_on_the_entry_edge() {
        let f = Frame::of(&connector(100, 600, 80, 100, None, 10));
        let e = f.entry(200.0);
        assert_eq!(mils(e.at), (1000.0, 5800.0));
        assert_eq!(mils(e.text_at), (1047.0, 5800.0));
        assert_eq!((e.text_orient, e.text_just), (0, 3));
        let m = Frame::of(&connector(100, 600, 80, 100, Some(0), 10)).entry(200.0);
        assert_eq!(mils(m.at), (1800.0, 5800.0));
        assert_eq!((m.text_orient, m.text_just), (0, 5));
        let b = Frame::of(&connector(100, 600, 80, 100, Some(2), 10)).entry(200.0);
        assert_eq!(mils(b.at), (1200.0, 5000.0));
        assert_eq!(b.text_orient, 1);
    }

    /// The measured free harness (100,240)–(300,240), LineWidth 1: outer 30 mil, hatches from x 1020 every 100 mil,
    /// the last one 2920–2960, each from +7.5 to −7.5 across ("\" lean).
    #[test]
    fn signal_harness_hatches_are_the_measured_ones() {
        let mut o = SchObject::new(SchId(0), SchKind::Other(SIGNAL_HARNESS));
        o.props.set("LineWidth", "1");
        o.points = vec![
            Point::new(mil(1000.0), mil(2400.0)),
            Point::new(mil(3000.0), mil(2400.0)),
        ];
        let s = signal_harness(&o);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].outer_mil, 30.0);
        assert_eq!(s[0].hatches.len(), 20);
        assert_eq!(
            (mils(s[0].hatches[0].0), mils(s[0].hatches[0].1)),
            ((1020.0, 2407.5), (1060.0, 2392.5))
        );
        assert_eq!(mils(s[0].hatches[19].0).0, 2920.0);
        // no LineWidth key = 0 → 20 mil; 2 / 3 → 50 / 70
        o.props.remove("LineWidth");
        assert_eq!(signal_harness(&o)[0].outer_mil, 20.0);
        o.props.set("LineWidth", "3");
        assert_eq!(signal_harness(&o)[0].outer_mil, 70.0);
    }

    /// The vertical leg (400,430)–(400,350) of the measured bent harness: hatches from the lower end y 3520, leaning
    /// from +x to −x.
    #[test]
    fn vertical_harness_segment_hatches_from_its_lower_end() {
        let mut o = SchObject::new(SchId(0), SchKind::Other(SIGNAL_HARNESS));
        o.props.set("LineWidth", "1");
        o.points = vec![
            Point::new(mil(4000.0), mil(4300.0)),
            Point::new(mil(4000.0), mil(3500.0)),
        ];
        let s = signal_harness(&o);
        assert_eq!(
            (mils(s[0].hatches[0].0), mils(s[0].hatches[0].1)),
            ((4007.5, 3520.0), (3992.5, 3560.0))
        );
    }

    /// Port PH_BUS of the measured sheet (Location 600/350, Width 100, IOType 0, wired): hexagon with tips on both
    /// ends, (6050,3550) … (7000,3500) … (6000,3500); shadow +5/−10; name 100 mil from the left end.
    #[test]
    fn harness_port_is_a_hexagon_with_a_shadow() {
        let mut o = SchObject::new(SchId(0), SchKind::Port);
        o.location = Point::new(mil(6000.0), mil(3500.0));
        o.radius = mil(1000.0);
        o.radius2 = mil(100.0);
        o.justification = 1;
        o.props.set("HarnessType", "BUS_T");
        assert!(harness_port(&o));
        let (look, shadow) = port_look(&o);
        let pts: Vec<(f64, f64)> = look.outline.iter().map(|p| mils(*p)).collect();
        assert_eq!(
            pts,
            vec![
                (6050.0, 3550.0),
                (6950.0, 3550.0),
                (7000.0, 3500.0),
                (6950.0, 3450.0),
                (6050.0, 3450.0),
                (6000.0, 3500.0)
            ]
        );
        assert_eq!(mils(shadow[0]), (6055.0, 3540.0));
        assert_eq!(mils(look.text_at), (6100.0, 3500.0));
    }
}
