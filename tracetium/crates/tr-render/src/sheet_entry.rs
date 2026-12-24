//! The look of a sheet entry (record 16 on a sheet symbol; QUEUE Q-228 phase 3, owner click-through 2026-11-21:
//! "sheet entries do not look like the reference").
//!
//! Measured in the reference (scratch sheet of five sheet symbols: I/O type 0…3 on all four sides, Style 0…3, the
//! four arrow kinds on Input / Bidirectional entries, colours, a harness type; vector export + captures agree,
//! ±0.3 mil):
//! - The body is drawn INSIDE the symbol from its edge: 150 mil long, 80 mil across, centred on the line through
//!   the hot spot. An arrow tip is 40 mil long. Fill first, then the hairline outline.
//! - Block & Triangle (the default, written on every entry): Unspecified = rectangle; Output = a tip on the OUTER
//!   end (on the edge, pointing out of the symbol); Input = a tip on the INNER end; Bidirectional = both (hexagon).
//!   Same rule on all four sides. `Style` 0…3 does not change the drawing.
//! - Triangle: Input = only the triangle (base 80 on the edge, tip 40 inward); Bidirectional = a diamond 80 long
//!   touching the edge.
//! - Arrow: 120 long, shaft 20 thick, head 80 wide with small rounded barbs, tip inward (Input); a double arrow
//!   (Bidirectional).
//! - Arrow Tail: Input = a chevron (40 mil notch at the outer end, point at the inner end, 150 long); Bidirectional =
//!   the hexagon of Block & Triangle.
//! - `HarnessType` set: the hexagon whatever the I/O type, light blue with a grey shadow copy offset (+5, −10) mil
//!   drawn first – the entry's own colours are ignored.
//! - Name: TextColor, the text font; on the body's centre line, 50 mil after the body's inner end – 200 mil from the
//!   edge for Block & Triangle / Arrow Tail, 170 for Arrow, 130 for Triangle (its body counted as 80); right side
//!   right-aligned the same way; top / bottom: turned to read bottom → top.
//! - Unspecified: the rectangle of Block & Triangle; Triangle = a square 80 long; Arrow = the bare shaft, 120 long and
//!   20 thick; Arrow Tail = 150 long with a 40 mil notch in both ends. The name position follows the kind.
//! - Output is the Input shape turned round so that its tip lies on the edge, for every kind. All kinds and the
//!   harness look are the same on the four sides; the harness shadow keeps its offset on the sheet.
//!
//! The second measurement (±3 mil) has the name of a Triangle entry 126 mil from the edge and right-side names ending
//! 187 to 193 mil from it; the positions above come from the finer first one and are kept.
use tr_model::sch::SchObject;
use tr_model::units::{mil, Point};

/// Body length and width of the measured entry (mil).
pub const BODY_LEN_MIL: f64 = 150.0;
pub const BODY_WIDTH_MIL: f64 = 80.0;
/// Length of an arrow tip (mil).
pub const TIP_MIL: f64 = 40.0;
/// Offset of the harness shadow copy (mil, sheet axes).
pub const HARNESS_SHADOW_MIL: (f64, f64) = (5.0, -10.0);
/// Colours of a harness-type entry (fill, outline) and of its shadow (fill, outline), RGB.
pub const HARNESS_COLOURS: [[u8; 3]; 4] = [
    [0xD5, 0xE4, 0xFF],
    [0x71, 0x80, 0x9B],
    [0xBA, 0xC0, 0xCA],
    [0xA6, 0xAC, 0xB6],
];

/// The stored `ArrowKind` of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowKind {
    BlockTriangle,
    Triangle,
    Arrow,
    ArrowTail,
}

impl ArrowKind {
    /// From the record's text (absent or unknown = the default Block & Triangle).
    pub fn of(o: &SchObject) -> ArrowKind {
        match o.props.get("ArrowKind").map(str::trim) {
            Some("Triangle") => ArrowKind::Triangle,
            Some("Arrow") => ArrowKind::Arrow,
            Some("Arrow Tail") => ArrowKind::ArrowTail,
            _ => ArrowKind::BlockTriangle,
        }
    }
    /// Index for the paint stats (0 Block & Triangle, 1 Triangle, 2 Arrow, 3 Arrow Tail).
    pub fn index(self) -> usize {
        match self {
            ArrowKind::BlockTriangle => 0,
            ArrowKind::Triangle => 1,
            ArrowKind::Arrow => 2,
            ArrowKind::ArrowTail => 3,
        }
    }
}

/// A closed shape: its outline (stroked) and convex pieces covering it (filled; the painter fills only convex
/// polygons).
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub outline: Vec<Point>,
    pub pieces: Vec<Vec<Point>>,
}

/// What is drawn for a sheet entry.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryLook {
    pub kind: ArrowKind,
    pub body: Shape,
    /// The harness shadow copy (drawn first), only for a harness-type entry.
    pub shadow: Option<Shape>,
    pub harness: bool,
    /// A pointed end on the edge (outer) / inside the symbol (inner).
    pub tips: (bool, bool),
    /// Anchor of the name, its orientation (0 along X, 1 upwards) and justification (3 left, 5 right of the text's
    /// own reading direction; always the vertical middle).
    pub text_at: Point,
    pub text_orient: u8,
    pub text_just: u8,
}

/// Inward direction into the symbol, name orientation and justification for side 0 left, 1 right, 2 top,
/// 3 bottom.
pub fn layout(side: i32) -> (Point, u8, u8) {
    match side {
        1 => (Point::new(-1, 0), 0, 5),
        2 => (Point::new(0, -1), 1, 5),
        3 => (Point::new(0, 1), 1, 3),
        _ => (Point::new(1, 0), 0, 3),
    }
}

type Local = Vec<(f64, f64)>;

/// One rounded barb of the measured arrow head (upper side), from the shaft join towards the tip.
const BARB: [(f64, f64); 10] = [
    (69.0, 23.0),
    (67.0, 25.0),
    (66.0, 28.0),
    (66.0, 32.0),
    (67.0, 35.0),
    (69.0, 37.0),
    (71.0, 39.0),
    (74.0, 40.0),
    (78.0, 39.0),
    (81.0, 38.0),
];
const ARROW_LEN: f64 = 120.0;
const ARROW_JOIN: f64 = 82.0;
const SHAFT_HALF: f64 = 10.0;

fn mir_d(pts: &[(f64, f64)], len: f64) -> Local {
    pts.iter().map(|(d, a)| (len - d, *a)).collect()
}
fn mir_a(pts: &[(f64, f64)]) -> Local {
    pts.iter().map(|(d, a)| (*d, -a)).collect()
}
fn rev(mut v: Local) -> Local {
    v.reverse();
    v
}

/// (outline, convex pieces) in local mils: `d` inward from the edge, `a` across.
fn local_shape(kind: ArrowKind, io: i64, harness: bool) -> (Local, Vec<Local>, (bool, bool)) {
    let (l, w, t) = (BODY_LEN_MIL, BODY_WIDTH_MIL / 2.0, TIP_MIL);
    let hexagon = vec![
        (0.0, 0.0),
        (t, w),
        (l - t, w),
        (l, 0.0),
        (l - t, -w),
        (t, -w),
    ];
    let one = |v: Local| (v.clone(), vec![v]);
    if harness {
        let (o, p) = one(hexagon);
        return (o, p, (true, true));
    }
    if !(1..=3).contains(&io) {
        let bar =
            |len: f64, half: f64| one(vec![(0.0, half), (len, half), (len, -half), (0.0, -half)]);
        let (o, p) = match kind {
            ArrowKind::BlockTriangle => bar(l, w),
            ArrowKind::Triangle => bar(2.0 * t, w),
            ArrowKind::Arrow => bar(ARROW_LEN, SHAFT_HALF),
            ArrowKind::ArrowTail => {
                let upper = vec![(0.0, w), (l, w), (l - t, 0.0), (t, 0.0)];
                let lower = rev(mir_a(&upper));
                let outline = vec![(0.0, w), (l, w), (l - t, 0.0), (l, -w), (0.0, -w), (t, 0.0)];
                (outline, vec![upper, lower])
            }
        };
        return (o, p, (false, false));
    }
    let output = io == 1;
    let tips = match io {
        1 => (true, false),
        2 => (false, true),
        _ => (true, true),
    };
    let (outline, pieces) = match (kind, io) {
        (ArrowKind::BlockTriangle, _) | (ArrowKind::ArrowTail, 3) => match io {
            1 => one(vec![(0.0, 0.0), (t, w), (l, w), (l, -w), (t, -w)]),
            2 => one(vec![(0.0, w), (l - t, w), (l, 0.0), (l - t, -w), (0.0, -w)]),
            _ => one(hexagon),
        },
        (ArrowKind::Triangle, 3) => one(vec![(0.0, 0.0), (t, w), (2.0 * t, 0.0), (t, -w)]),
        (ArrowKind::Triangle, _) => {
            let input = vec![(0.0, w), (t, 0.0), (0.0, -w)];
            one(if output { mir_d(&input, t) } else { input })
        }
        (ArrowKind::ArrowTail, _) => {
            let outline = vec![
                (0.0, w),
                (l - t, w),
                (l, 0.0),
                (l - t, -w),
                (0.0, -w),
                (t, 0.0),
            ];
            let pieces = vec![
                vec![(0.0, w), (l - t, w), (l, 0.0), (t, 0.0)],
                vec![(t, 0.0), (l, 0.0), (l - t, -w), (0.0, -w)],
            ];
            if output {
                (
                    mir_d(&outline, l),
                    pieces.iter().map(|p| mir_d(p, l)).collect(),
                )
            } else {
                (outline, pieces)
            }
        }
        (ArrowKind::Arrow, _) => arrow(io),
    };
    (outline, pieces, tips)
}

/// The measured arrow (Input: head inward; Bidirectional: two heads; Output: the Input arrow turned round).
fn arrow(io: i64) -> (Local, Vec<Local>) {
    let (j, s, len) = (ARROW_JOIN, SHAFT_HALF, ARROW_LEN);
    let barb: Local = BARB.to_vec();
    let tip = (len, 0.0);
    let head_pieces = |barb: &Local| -> Vec<Local> {
        let mut top = vec![(j, s)];
        top.extend(barb.iter().copied());
        top.push(tip);
        vec![vec![(j, s), tip, (j, -s)], top.clone(), rev(mir_a(&top))]
    };
    let inner_pieces = head_pieces(&barb);
    let outer_pieces: Vec<Local> = inner_pieces.iter().map(|p| mir_d(p, len)).collect();
    let mut input = vec![(0.0, s), (j, s)];
    input.extend(barb.iter().copied());
    input.push(tip);
    input.extend(rev(mir_a(&barb)));
    input.extend([(j, -s), (0.0, -s)]);
    let mut input_pieces = vec![vec![(0.0, s), (j, s), (j, -s), (0.0, -s)]];
    input_pieces.extend(inner_pieces.iter().cloned());
    match io {
        2 => (input, input_pieces),
        1 => (
            mir_d(&input, len),
            input_pieces.iter().map(|p| mir_d(p, len)).collect(),
        ),
        _ => {
            let k = len - j;
            let mut o = vec![(0.0, 0.0)];
            o.extend(rev(mir_d(&barb, len)));
            o.extend([(k, s), (j, s)]);
            o.extend(barb.iter().copied());
            o.push(tip);
            o.extend(rev(mir_a(&barb)));
            o.extend([(j, -s), (k, -s)]);
            o.extend(mir_a(&mir_d(&barb, len)));
            let mut p = vec![vec![(k, s), (j, s), (j, -s), (k, -s)]];
            p.extend(inner_pieces);
            p.extend(outer_pieces);
            (o, p)
        }
    }
}

/// Distance of the name's start from the edge (mil): 50 mil after the body, whatever the I/O type.
fn text_offset_mil(kind: ArrowKind, harness: bool) -> f64 {
    match kind {
        _ if harness => 200.0,
        ArrowKind::Arrow => 170.0,
        ArrowKind::Triangle => 130.0,
        ArrowKind::BlockTriangle | ArrowKind::ArrowTail => 200.0,
    }
}

/// The look of entry `o` whose hot spot on the symbol's edge is `at`.
pub fn look(o: &SchObject, at: Point) -> EntryLook {
    let kind = ArrowKind::of(o);
    let io = o.props.get_i64("IOType").unwrap_or(0);
    let harness = o
        .props
        .get("HarnessType")
        .is_some_and(|h| !h.trim().is_empty());
    let (inward, orient, just) = layout(o.style);
    // across = inward turned a quarter (left / right: up the sheet; top / bottom: along X)
    let across = Point::new(inward.y.abs(), inward.x.abs());
    let map = |(d, a): (f64, f64)| -> Point {
        at + Point::new(
            inward.x * mil(d) + across.x * mil(a),
            inward.y * mil(d) + across.y * mil(a),
        )
    };
    let (outline, pieces, tips) = local_shape(kind, io, harness);
    let body = Shape {
        outline: outline.iter().copied().map(map).collect(),
        pieces: pieces
            .iter()
            .map(|p| p.iter().copied().map(map).collect())
            .collect(),
    };
    let shadow = harness.then(|| {
        let off = Point::new(mil(HARNESS_SHADOW_MIL.0), mil(HARNESS_SHADOW_MIL.1));
        Shape {
            outline: body.outline.iter().map(|p| *p + off).collect(),
            pieces: body
                .pieces
                .iter()
                .map(|q| q.iter().map(|p| *p + off).collect())
                .collect(),
        }
    });
    let text_at = map((text_offset_mil(kind, harness), 0.0));
    EntryLook {
        kind,
        body,
        shadow,
        harness,
        tips,
        text_at,
        text_orient: orient,
        text_just: just,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, SchKind};

    fn entry(side: i32, io: i64, kind: Option<&str>) -> SchObject {
        let mut o = SchObject::new(SchId(1), SchKind::SheetEntry);
        o.style = side;
        if io != 0 {
            o.props.set("IOType", io.to_string());
        }
        if let Some(k) = kind {
            o.props.set("ArrowKind", k);
        }
        o
    }

    /// Corners in whole mils.
    type Corners = &'static [(i64, i64)];

    fn mils(pts: &[Point]) -> Vec<(i64, i64)> {
        pts.iter()
            .map(|p| (p.x / mil(1.0), p.y / mil(1.0)))
            .collect()
    }

    fn same_set(got: &[Point], want: &[(i64, i64)]) -> bool {
        let mut g = mils(got);
        let mut w = want.to_vec();
        g.sort();
        w.sort();
        g == w
    }

    /// Symbol SA (left edge x = 1000): L0 rectangle, L1 output tip on the edge, L2 input tip inside, L3 hexagon –
    /// the corners of the reference export (rounded to the mil).
    #[test]
    fn block_and_triangle_on_the_left_side() {
        let at = |y: f64| Point::new(mil(1000.0), mil(y));
        let l0 = look(&entry(0, 0, None), at(6300.0));
        assert!(same_set(
            &l0.body.outline,
            &[(1000, 6340), (1150, 6340), (1150, 6260), (1000, 6260)]
        ));
        assert_eq!(l0.tips, (false, false));
        let l1 = look(&entry(0, 1, Some("Block & Triangle")), at(6100.0));
        assert!(same_set(
            &l1.body.outline,
            &[
                (1150, 6140),
                (1150, 6060),
                (1040, 6060),
                (1000, 6100),
                (1040, 6140)
            ]
        ));
        assert_eq!(l1.tips, (true, false));
        let l2 = look(&entry(0, 2, None), at(5900.0));
        assert!(same_set(
            &l2.body.outline,
            &[
                (1000, 5940),
                (1110, 5940),
                (1150, 5900),
                (1110, 5860),
                (1000, 5860)
            ]
        ));
        let l3 = look(&entry(0, 3, None), at(5700.0));
        assert_eq!(l3.body.outline.len(), 6);
        assert_eq!(l3.tips, (true, true));
        // the name starts 200 mil from the edge on the centre line
        assert_eq!(mils(&[l2.text_at]), vec![(1200, 5900)]);
        assert_eq!((l2.text_orient, l2.text_just), (0, 3));
    }

    /// Symbol SC: top edge y = 6500, bottom 5400; T1 output tip on the top edge, T2 input tip 150 mil down; the
    /// names read upwards.
    #[test]
    fn top_and_bottom_entries() {
        let t1 = look(&entry(2, 1, None), Point::new(mil(7600.0), mil(6500.0)));
        assert!(same_set(
            &t1.body.outline,
            &[
                (7600, 6500),
                (7640, 6460),
                (7640, 6350),
                (7560, 6350),
                (7560, 6460)
            ]
        ));
        let t2 = look(&entry(2, 2, None), Point::new(mil(7900.0), mil(6500.0)));
        assert!(same_set(
            &t2.body.outline,
            &[
                (7860, 6500),
                (7940, 6500),
                (7940, 6390),
                (7900, 6350),
                (7860, 6390)
            ]
        ));
        assert_eq!((t2.text_orient, t2.text_just), (1, 5));
        assert_eq!(mils(&[t2.text_at]), vec![(7900, 6300)]);
        let b2 = look(&entry(3, 2, None), Point::new(mil(7900.0), mil(5400.0)));
        assert!(same_set(
            &b2.body.outline,
            &[
                (7900, 5550),
                (7940, 5510),
                (7940, 5400),
                (7860, 5400),
                (7860, 5510)
            ]
        ));
        assert_eq!((b2.text_orient, b2.text_just), (1, 3));
    }

    /// Symbol SE (left edge x = 4000, right edge x = 5500): the four kinds on Input (left) and Bidirectional
    /// (right) entries.
    #[test]
    fn the_four_arrow_kinds() {
        let left = |y: f64| Point::new(mil(4000.0), mil(y));
        let right = |y: f64| Point::new(mil(5500.0), mil(y));
        // Triangle: input = triangle on the edge, bidirectional = diamond touching it
        let k1 = look(&entry(0, 2, Some("Triangle")), left(3600.0));
        assert!(same_set(
            &k1.body.outline,
            &[(4000, 3560), (4000, 3640), (4040, 3600)]
        ));
        assert_eq!(mils(&[k1.text_at]), vec![(4130, 3600)]);
        let k1b = look(&entry(1, 3, Some("Triangle")), right(3600.0));
        assert!(same_set(
            &k1b.body.outline,
            &[(5460, 3560), (5460, 3640), (5500, 3600), (5420, 3600)]
        ));
        // Arrow: head tip 120 mil inside, shaft 20 thick from the edge to the head
        let k2 = look(&entry(0, 2, Some("Arrow")), left(3400.0));
        let o = mils(&k2.body.outline);
        assert!(
            o.contains(&(4120, 3400)) && o.contains(&(4000, 3410)) && o.contains(&(4000, 3390))
        );
        let xs: Vec<i64> = o.iter().map(|p| p.0).collect();
        let ys: Vec<i64> = o.iter().map(|p| p.1).collect();
        assert_eq!(
            (xs.iter().min(), xs.iter().max()),
            (Some(&4000), Some(&4120))
        );
        assert_eq!(
            (ys.iter().min(), ys.iter().max()),
            (Some(&3360), Some(&3440))
        );
        assert_eq!(mils(&[k2.text_at]), vec![(4170, 3400)]);
        // double arrow: tips on the edge and 120 mil inside
        let k2b = look(&entry(1, 3, Some("Arrow")), right(3400.0));
        let o = mils(&k2b.body.outline);
        assert!(o.contains(&(5500, 3400)) && o.contains(&(5380, 3400)));
        assert_eq!(k2b.tips, (true, true));
        // Arrow Tail: chevron, notch 40 mil deep at the edge; bidirectional = the hexagon
        let k3 = look(&entry(0, 2, Some("Arrow Tail")), left(3200.0));
        assert!(same_set(
            &k3.body.outline,
            &[
                (4110, 3240),
                (4150, 3200),
                (4110, 3160),
                (4000, 3160),
                (4040, 3200),
                (4000, 3240)
            ]
        ));
        assert_eq!(k3.body.pieces.len(), 2);
        let k3b = look(&entry(1, 3, Some("Arrow Tail")), right(3200.0));
        assert!(same_set(
            &k3b.body.outline,
            &[
                (5460, 3240),
                (5500, 3200),
                (5460, 3160),
                (5390, 3160),
                (5350, 3200),
                (5390, 3240)
            ]
        ));
    }

    /// Unspecified entries of the four kinds on all four sides, in mils (inward from the edge, across): rectangle
    /// 0..150, square 0..80, bar 0..120 ±10, both ends notched 40. Names 198 / 126 / 169 / 199 from the edge ±4.
    #[test]
    fn unspecified_entries_follow_the_arrow_kind() {
        let cases: [(&str, Corners, i64); 4] = [
            (
                "Block & Triangle",
                &[(0, 40), (150, 40), (150, -40), (0, -40)],
                198,
            ),
            ("Triangle", &[(0, 40), (80, 40), (80, -40), (0, -40)], 126),
            ("Arrow", &[(0, 10), (120, 10), (120, -10), (0, -10)], 169),
            (
                "Arrow Tail",
                &[(0, 40), (150, 40), (110, 0), (150, -40), (0, -40), (40, 0)],
                199,
            ),
        ];
        let at = Point::new(mil(1000.0), mil(1000.0));
        for (kind, want, name) in cases {
            for side in 0..4 {
                let l = look(&entry(side, 0, Some(kind)), at);
                let place = |(d, a): (i64, i64)| match side {
                    0 => (1000 + d, 1000 + a),
                    1 => (1000 - d, 1000 + a),
                    2 => (1000 + a, 1000 - d),
                    _ => (1000 + a, 1000 + d),
                };
                let want: Vec<(i64, i64)> = want.iter().map(|p| place(*p)).collect();
                assert_eq!(mils(&l.body.outline), want, "{kind} side {side}");
                assert_eq!(l.tips, (false, false), "{kind}");
                let d = l.text_at - at;
                let gap = (d.x.abs() + d.y.abs()) / mil(1.0);
                assert!((gap - name).abs() <= 4, "{kind}: name {gap} from the edge");
            }
        }
    }

    /// Output of every kind = Input turned round: the tip on the edge, the tail inside.
    #[test]
    fn output_is_input_turned_round() {
        let at = Point::ORIGIN;
        for (kind, len) in [
            ("Block & Triangle", 150),
            ("Triangle", 40),
            ("Arrow", 120),
            ("Arrow Tail", 150),
        ] {
            let input = look(&entry(0, 2, Some(kind)), at);
            let turned: Vec<(i64, i64)> = mils(&input.body.outline)
                .iter()
                .map(|(x, y)| (len - x, *y))
                .collect();
            let output = look(&entry(0, 1, Some(kind)), at);
            assert!(same_set(&output.body.outline, &turned), "{kind}");
            assert!(mils(&output.body.outline).contains(&(0, 0)), "{kind}");
        }
    }

    /// Symbol SD: HARN (Input, HarnessType set) is the hexagon with a shadow offset (+5, −10) mil.
    #[test]
    fn a_harness_entry_is_a_hexagon_with_a_shadow() {
        let mut o = entry(0, 2, None);
        o.props.set("HarnessType", "HT1");
        let l = look(&o, Point::new(mil(1000.0), mil(3500.0)));
        assert!(l.harness);
        assert!(same_set(
            &l.body.outline,
            &[
                (1000, 3500),
                (1040, 3540),
                (1110, 3540),
                (1150, 3500),
                (1110, 3460),
                (1040, 3460)
            ]
        ));
        let s = l.shadow.expect("shadow");
        assert!(mils(&s.outline).contains(&(1155, 3490)));
        assert_eq!(l.tips, (true, true));
    }

    /// Every piece of every look is convex and lies inside the 150 × 80 body box.
    #[test]
    fn pieces_are_convex_and_inside_the_body() {
        let at = Point::new(mil(1000.0), mil(1000.0));
        for kind in [None, Some("Triangle"), Some("Arrow"), Some("Arrow Tail")] {
            for io in 0..4 {
                let l = look(&entry(0, io, kind), at);
                for p in &l.body.pieces {
                    let n = p.len();
                    assert!(n >= 3, "{kind:?} {io}");
                    let mut sign = 0i128;
                    for i in 0..n {
                        let (a, b, c) = (p[i], p[(i + 1) % n], p[(i + 2) % n]);
                        let cr = (b.x - a.x) as i128 * (c.y - b.y) as i128
                            - (b.y - a.y) as i128 * (c.x - b.x) as i128;
                        if cr != 0 {
                            assert!(
                                sign == 0 || sign.signum() == cr.signum(),
                                "{kind:?} {io} {p:?}"
                            );
                            sign = cr;
                        }
                    }
                    for q in p {
                        assert!(q.x >= mil(1000.0) && q.x <= mil(1150.0), "{kind:?} {io}");
                        assert!((q.y - mil(1000.0)).abs() <= mil(40.0), "{kind:?} {io}");
                    }
                }
            }
        }
    }
}
