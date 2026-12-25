//! Netlist exports: IPC-D-356A (bare-board test, fixed 80-column records) and a simple CSV pin list.
//!
//! IPC-D-356A layout used (1-based columns): 1–3 record code (317 through, 327 SMD, 367 non-plated hole, 307 blind or
//! buried via), 4–17 net name (`N/C` = unconnected, also a net of a single pad or via, as RefEDA writes it; longer
//! names and names with a space or comma via `P  NNAME<k>` aliases), 21–26 designator (`VIA` for
//! vias), 27 `-`, 28–31 pin, 32 `M` (mid-net point: vias), 33 `D` + 34–37 hole diameter, 38 `P`/`U` plating,
//! 39 `A` + 40–41 access layer (00 = both sides, else copper layer 1..n), 42 `X` + 43–49 signed X, 50 `Y` + 51–57
//! signed Y, 58 `X` + 59–62 width, 63 `Y` + 64–67 height, 68 `R` + 69–71 rotation (degrees), 73 `S` + 74 mask
//! (0 none, 1 primary / top, 2 secondary / bottom, 3 both), 75–80 `L<first>L<last>` of a 307 record. Units
//! `P  UNITS CUST 1`: mm, lengths in 0.001 mm.
//!
//! The size as RefEDA writes it (measured, `tests/it/ipc356_measured.rs`): a rectangular land has width, height and
//! rotation; a round, oval or octagonal one only its smaller side as the width; a drilled land has the width 0000. A
//! 307 record has no size, a second line 027 tells it for the outer layer the via reaches. A buried via reaches none
//! and has no such line (UNPROVEN: no reference file has one).
//!
//! A fabrication test point has a line 099 behind its record: net, position and `T` with the layer it is reached from
//! (00 = both sides).
//!
//! Field overflow (designators > 6 or pins > 4 characters, sizes ≥ 10 mm) cannot be expressed: such fields are
//! clamped / truncated and counted in [`Ipc356::clamped`] so the caller can report it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use tr_model::{Board, NetId, Pad, PadShape, PadShapeKind, Side};

use crate::assembly::natural_cmp;
use crate::expansion::Mask;
use crate::geom::{mdeg, nm, pt, Nm};
use crate::image::hole_geometry;
use crate::test_points::TestSides;

/// Result of the IPC-D-356A export.
#[derive(Debug, Clone)]
pub struct Ipc356 {
    pub bytes: Vec<u8>,
    pub records: usize,
    /// Fields that had to be truncated or clamped (field → count).
    pub clamped: BTreeMap<&'static str, usize>,
}

struct Rec {
    code: u16,
    net: String,
    refdes: String,
    pin: String,
    mid: bool,
    hole: Option<(Nm, bool)>,
    access: u8,
    x: Nm,
    y: Nm,
    size: Size,
    mask: u8,
    /// First and last layer (1-based) of a blind or buried via.
    span: Option<(u8, u8)>,
    /// The layer the test point is reached from (0 = from both sides), when the object is one.
    test: Option<u8>,
}

/// The size columns 58–71 of a record.
#[derive(Clone, Copy)]
enum Size {
    /// A drilled land: the tester reaches the hole.
    Drilled,
    /// Round, oval or octagonal: the smaller side.
    Round(Nm),
    /// Width, height and rotation (thousandths of a degree).
    Rect(Nm, Nm, i32),
    /// A blind or buried via; the diameter on the outer layer it reaches goes to the line 027.
    Span(Option<Nm>),
}

/// Length in µm (CUST 1), rounded half away from zero.
fn um(v: Nm) -> i64 {
    // without a sum that could overflow at the ends of the range
    v / 1000 + v % 1000 / 500
}

fn field(
    out: &mut String,
    s: &str,
    width: usize,
    clamped: &mut BTreeMap<&'static str, usize>,
    what: &'static str,
) {
    let n = s.chars().count();
    if n > width {
        *clamped.entry(what).or_default() += 1;
    }
    let t: String = s.chars().take(width).collect();
    let _ = write!(out, "{t:<width$}");
}

fn num(
    out: &mut String,
    v: i64,
    digits: u32,
    clamped: &mut BTreeMap<&'static str, usize>,
    what: &'static str,
) {
    let max = 10i64.pow(digits) - 1;
    if v.abs() > max {
        *clamped.entry(what).or_default() += 1;
    }
    let _ = write!(out, "{:0>w$}", v.abs().min(max), w = digits as usize);
}

fn net_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 14
        && s.is_ascii()
        && !s.contains([' ', ','])
        && s != "N/C"
        && !s.starts_with("NNAME")
}

fn mask_code(top: bool, bottom: bool) -> u8 {
    match (top, bottom) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

/// Unrotated feature size of a pad shape (nm).
fn shape_size(s: &PadShape) -> (Nm, Nm) {
    match s {
        PadShape::Simple { size_x, size_y, .. } => (nm(*size_x), nm(*size_y)),
        PadShape::Custom { shape } => {
            let b = shape.bbox();
            if b.is_empty() {
                (0, 0)
            } else {
                (nm(b.width()), nm(b.height()))
            }
        }
    }
}

/// The size of an undrilled land. Rounded and chamfered rectangles and free shapes were not measured; their box is
/// told.
fn land_size(s: &PadShape, rot: i32) -> Size {
    let (w, h) = shape_size(s);
    match s {
        PadShape::Simple {
            kind: PadShapeKind::Round | PadShapeKind::Octagon,
            ..
        } => Size::Round(w.min(h)),
        _ => Size::Rect(w, h, rot),
    }
}

fn pad_mask_open(board: &Board, p: &Pad, side: Side) -> bool {
    let n = board.copper_count();
    let li = if side == Side::Top {
        0
    } else {
        n.saturating_sub(1)
    };
    if p.shape_on(li, n).is_none() {
        return false;
    }
    crate::expansion::pad_expansion(board, p, Mask::Solder, side).is_some()
}

/// Columns 40–57: a layer and the position of the record.
fn place(
    out: &mut String,
    layer: u8,
    r: &Rec,
    origin: (Nm, Nm),
    clamped: &mut BTreeMap<&'static str, usize>,
) {
    num(out, i64::from(layer), 2, clamped, "access");
    for (k, v, o) in [('X', r.x, origin.0), ('Y', r.y, origin.1)] {
        let v = v.saturating_sub(o);
        out.push(k);
        out.push(if v < 0 { '-' } else { '+' });
        num(out, um(v), 6, clamped, "coordinate");
    }
}

/// Has the pad a record: it has a hole or lies on copper?
fn listed(p: &Pad) -> bool {
    p.hole.is_some()
        || matches!(
            p.stack,
            tr_model::PadStack::Smd {
                layer: tr_model::Layer::Copper(_),
                ..
            }
        )
}

/// IPC-D-356A netlist of all pads and vias.
pub fn ipc356(board: &Board) -> Ipc356 {
    ipc356_from(board, (0, 0))
}

/// [`ipc356`] with its coordinates counted from `origin` (nm).
pub fn ipc356_from(board: &Board, origin: (Nm, Nm)) -> Ipc356 {
    ipc356_with(board, origin, TestSides::BOTH)
}

/// [`ipc356_from`] with a line 099 behind the record of every test point of the given sides.
pub fn ipc356_with(board: &Board, origin: (Nm, Nm), sides: TestSides) -> Ipc356 {
    let n = board.copper_count();
    let mut clamped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let test_layer = |(top, bottom): (bool, bool)| match (top, bottom) {
        (true, true) => Some(0),
        (true, false) => Some(1),
        (false, true) => Some(n),
        (false, false) => None,
    };
    // A net of a single pad or via connects nothing: N/C.
    let mut points: BTreeMap<NetId, usize> = BTreeMap::new();
    let pads = board.pads().iter().filter(|p| listed(p)).map(|p| p.net);
    let vias = board.vias().iter();
    let vias = vias.filter(|v| crate::excellon::via_span(v, n).is_some());
    for id in pads.chain(vias.map(|v| v.net)).flatten() {
        *points.entry(id).or_default() += 1;
    }
    // Net names / aliases.
    let mut alias: BTreeMap<NetId, String> = BTreeMap::new();
    let mut alias_lines = Vec::new();
    for net in board.nets().iter() {
        if points.get(&net.id).is_none_or(|k| *k < 2) {
            continue;
        }
        if net_ok(&net.name) {
            alias.insert(net.id, net.name.clone());
        } else {
            let a = format!("NNAME{}", alias_lines.len() + 1);
            alias_lines.push(format!("P  {a:<10} {}", net.name));
            alias.insert(net.id, a);
        }
    }
    let net_of = |id: Option<NetId>| -> String {
        id.and_then(|i| alias.get(&i).cloned())
            .unwrap_or_else(|| "N/C".into())
    };

    let mut recs: Vec<Rec> = Vec::new();
    for p in board.pads().iter() {
        let refdes = p
            .component
            .and_then(|c| board.component(c))
            .map(|c| c.designator.clone())
            .unwrap_or_default();
        let (top, bot) = (
            pad_mask_open(board, p, Side::Top),
            pad_mask_open(board, p, Side::Bottom),
        );
        match &p.hole {
            Some(h) => {
                let (c, _) = hole_geometry(p, h);
                recs.push(Rec {
                    code: if h.plated { 317 } else { 367 },
                    net: net_of(p.net),
                    refdes,
                    pin: p.name.clone(),
                    mid: false,
                    hole: Some((nm(h.diameter), h.plated)),
                    access: 0,
                    x: c.x,
                    y: c.y,
                    size: Size::Drilled,
                    mask: mask_code(top, bot),
                    span: None,
                    test: test_layer(sides.of(&p.flags)),
                });
            }
            None => {
                let tr_model::PadStack::Smd { layer, shape } = &p.stack else {
                    continue;
                };
                let tr_model::Layer::Copper(li) = *layer else {
                    continue;
                };
                let g = crate::pads::pad_geom(shape, p.rotation, 0);
                let at = pt(p.position) + g.offset;
                recs.push(Rec {
                    code: 327,
                    net: net_of(p.net),
                    refdes,
                    pin: p.name.clone(),
                    mid: false,
                    hole: None,
                    access: li + 1,
                    x: at.x,
                    y: at.y,
                    size: land_size(shape, mdeg(p.rotation)),
                    mask: mask_code(top, bot),
                    span: None,
                    test: test_layer(sides.of(&p.flags)),
                });
            }
        }
    }
    for v in board.vias().iter() {
        use crate::excellon::Span;
        let d = nm(v.diameter);
        let (access, size, span) = match crate::excellon::via_span(v, n) {
            None => continue, // wholly outside the stack: not a feature of this board
            Some((Span::Pth | Span::Npth, _)) => (0, Size::Drilled, None),
            Some((Span::Blind(a, b), _)) => {
                let outer = if a == 0 { 1 } else { n };
                (outer, Size::Span(Some(d)), Some((a + 1, b + 1)))
            }
            Some((Span::Buried(a, b), _)) => (a + 1, Size::Span(None), Some((a + 1, b + 1))),
        };
        let open = |side: Side, tented: bool| -> bool {
            let li = if side == Side::Top {
                0
            } else {
                n.saturating_sub(1)
            };
            !tented && v.spans(li) && crate::expansion::via_expansion(board, v, side).is_some()
        };
        recs.push(Rec {
            code: if span.is_some() { 307 } else { 317 },
            net: net_of(v.net),
            refdes: "VIA".into(),
            pin: String::new(),
            mid: true,
            hole: Some((nm(v.hole), true)),
            access,
            x: nm(v.position.x),
            y: nm(v.position.y),
            size,
            span,
            test: test_layer(sides.of(&v.flags)),
            mask: mask_code(
                open(Side::Top, v.tented_top),
                open(Side::Bottom, v.tented_bottom),
            ),
        });
    }
    // Grouped by net, then designator / pin in natural order (vias last within a net).
    recs.sort_by(|a, b| {
        a.net
            .cmp(&b.net)
            .then((a.refdes == "VIA").cmp(&(b.refdes == "VIA")))
            .then_with(|| natural_cmp(&a.refdes, &b.refdes))
            .then_with(|| natural_cmp(&a.pin, &b.pin))
            .then(a.x.cmp(&b.x))
            .then(a.y.cmp(&b.y))
    });

    let mut s = String::with_capacity(96 * (recs.len() + 8));
    s.push_str("C  IPC-D-356A netlist generated by Tracetium tr-out\n");
    let job: String = board
        .name()
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect();
    let _ = writeln!(s, "P  JOB {}", if job.is_empty() { "board" } else { &job });
    s.push_str("P  UNITS CUST 1\n");
    for l in &alias_lines {
        s.push_str(l);
        s.push('\n');
    }
    for r in &recs {
        let start = s.len();
        let _ = write!(s, "{}", r.code);
        field(&mut s, &r.net, 14, &mut clamped, "net");
        s.push_str("   ");
        field(&mut s, &r.refdes, 6, &mut clamped, "designator");
        s.push('-');
        field(&mut s, &r.pin, 4, &mut clamped, "pin");
        s.push(if r.mid { 'M' } else { ' ' });
        match r.hole {
            Some((d, plated)) => {
                s.push('D');
                num(&mut s, um(d), 4, &mut clamped, "hole diameter");
                s.push(if plated { 'P' } else { 'U' });
            }
            None => s.push_str("      "),
        }
        s.push('A');
        place(&mut s, r.access, r, origin, &mut clamped);
        match r.size {
            Size::Drilled => s.push_str("X0000         "),
            Size::Round(d) => {
                s.push('X');
                num(&mut s, um(d), 4, &mut clamped, "feature size");
                s.push_str("         ");
            }
            Size::Rect(w, h, rot) => {
                s.push('X');
                num(&mut s, um(w), 4, &mut clamped, "feature size");
                s.push('Y');
                num(&mut s, um(h), 4, &mut clamped, "feature size");
                s.push('R');
                let degrees = (i64::from(rot) + 500) / 1000 % 360;
                num(&mut s, degrees, 3, &mut clamped, "rotation");
            }
            Size::Span(_) => s.push_str("              "),
        }
        let _ = write!(s, " S{}", r.mask);
        match r.span {
            Some((a, b)) => {
                let _ = write!(s, "L{a:02}L{b:02}");
            }
            None => s.push_str("      "),
        }
        s.push('\n');
        debug_assert_eq!(s.len() - start, 81, "{}", &s[start..]);
        if let Size::Span(Some(d)) = r.size {
            let _ = write!(s, "027{:17}{:<6}-{:11}", "", r.refdes, "");
            s.push('A');
            place(&mut s, r.access, r, origin, &mut clamped);
            s.push('X');
            num(&mut s, um(d), 4, &mut clamped, "feature size");
            let _ = writeln!(s, "{:18}", "");
            debug_assert_eq!(s.len() - start, 162, "{}", &s[start..]);
        }
        if let Some(layer) = r.test {
            s.push_str("099");
            field(&mut s, &r.net, 14, &mut BTreeMap::new(), "net");
            let _ = write!(s, "    P{:16}T", "");
            place(&mut s, layer, r, origin, &mut BTreeMap::new());
            let _ = writeln!(s, "{:23}", "");
            debug_assert_eq!((s.len() - start) % 81, 0, "{}", &s[start..]);
        }
    }
    s.push_str("999\n");
    Ipc356 {
        bytes: s.into_bytes(),
        records: recs.len(),
        clamped,
    }
}

/// CSV pin list: `Net,Designator,Pin` (one row per component pad, natural order; unconnected pads have an empty net).
pub fn netlist_csv(board: &Board) -> Vec<u8> {
    let mut rows: Vec<(String, String, String)> = board
        .pads()
        .iter()
        .filter_map(|p| {
            let c = board.component(p.component?)?;
            Some((
                board.net_name(p.net).unwrap_or("").to_string(),
                c.designator.clone(),
                p.name.clone(),
            ))
        })
        .collect();
    rows.sort_by(|a, b| {
        natural_cmp(&a.0, &b.0)
            .then_with(|| natural_cmp(&a.1, &b.1))
            .then_with(|| natural_cmp(&a.2, &b.2))
    });
    let mut s = String::from("Net,Designator,Pin\r\n");
    for (n, d, p) in rows {
        crate::assembly::csv_field(&mut s, &n);
        s.push(',');
        crate::assembly::csv_field(&mut s, &d);
        s.push(',');
        crate::assembly::csv_field(&mut s, &p);
        s.push_str("\r\n");
    }
    s.into_bytes()
}

/// Protel netlist (`.NET`, CRLF), the classic public layout – the same as tr-conn's schematic-side writer: one
/// `[` … `]` block per component (designator, footprint, comment and three empty lines), then one `(` … `)` block
/// per net with at least one component pin (net name, then `DESIGNATOR-PIN` lines). Components, nets and pins in
/// natural order, duplicate pins (several pads with one name) listed once. The frozen reference writes two empty
/// lines per component block; otherwise its output is byte-identical (`tests/reference.rs`).
pub fn protel_netlist(board: &Board) -> Vec<u8> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut comps: Vec<_> = board.components().iter().collect();
    comps.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
    let mut s = String::new();
    for c in comps {
        for l in [
            "[",
            &c.designator,
            &c.footprint,
            &c.comment,
            "",
            "",
            "",
            "]",
        ] {
            s.push_str(l);
            s.push_str("\r\n");
        }
    }
    let mut nets: BTreeMap<&str, BTreeSet<(String, String)>> = BTreeMap::new();
    for p in board.pads().iter() {
        let (Some(cid), Some(name)) = (p.component, board.net_name(p.net)) else {
            continue;
        };
        let Some(c) = board.component(cid) else {
            continue;
        };
        nets.entry(name)
            .or_default()
            .insert((c.designator.clone(), p.name.clone()));
    }
    let mut names: Vec<&str> = nets.keys().copied().collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    for n in names {
        let mut pins: Vec<&(String, String)> = nets[n].iter().collect();
        pins.sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| natural_cmp(&a.1, &b.1)));
        s.push_str("(\r\n");
        s.push_str(n);
        s.push_str("\r\n");
        for (d, p) in pins {
            s.push_str(d);
            s.push('-');
            s.push_str(p);
            s.push_str("\r\n");
        }
        s.push_str(")\r\n");
    }
    s.into_bytes()
}

#[cfg(test)]
mod t {
    use super::*;
    use tr_model::{mm, Hole, Layer, PadShape, Point};

    #[test]
    fn protel_layout() {
        let mut b = Board::builder(2, mm(1.6));
        let gnd = b.net("GND");
        let n10 = b.net("N10");
        let n2 = b.net("N2");
        let _empty = b.net("UNUSED");
        for (d, x) in [("R10", 1.0), ("R2", 5.0), ("C1", 9.0)] {
            let c = b.add_component(d, "FP", Point::mm(x, 1.0), 0.0, Side::Top);
            b.component_mut(c).unwrap().comment = format!("v{d}");
            for (pin, net) in [
                ("2", Some(gnd)),
                ("1", Some(if d == "R2" { n2 } else { n10 })),
                ("10", None),
            ] {
                b.add_smd_pad(
                    Some(c),
                    pin,
                    Point::mm(x, 1.0),
                    Layer::Copper(0),
                    PadShape::round(mm(0.5)),
                    net,
                );
            }
            // a second pad with the same name (split land): listed once
            b.add_smd_pad(
                Some(c),
                "2",
                Point::mm(x, 2.0),
                Layer::Copper(0),
                PadShape::round(mm(0.5)),
                Some(gnd),
            );
        }
        let t = String::from_utf8(protel_netlist(&b.build())).unwrap();
        let want = "[\r\nC1\r\nFP\r\nvC1\r\n\r\n\r\n\r\n]\r\n[\r\nR2\r\nFP\r\nvR2\r\n\r\n\r\n\r\n]\r\n\
[\r\nR10\r\nFP\r\nvR10\r\n\r\n\r\n\r\n]\r\n\
(\r\nGND\r\nC1-2\r\nR2-2\r\nR10-2\r\n)\r\n(\r\nN2\r\nR2-1\r\n)\r\n(\r\nN10\r\nC1-1\r\nR10-1\r\n)\r\n";
        assert_eq!(t, want);
    }

    #[test]
    fn exact_records() {
        let mut b = Board::builder(4, mm(1.6));
        b.name("t1");
        let gnd = b.net("GND");
        let long = b.net("VERY_LONG_NET_NAME_X");
        let u1 = b.add_component("U1", "QFN", Point::mm(10.0, 5.0), 90.0, Side::Top);
        let p = b.add_smd_pad(
            Some(u1),
            "1",
            Point::mm(10.0, 5.0),
            Layer::Copper(0),
            PadShape::rect(mm(0.3), mm(0.8)),
            Some(long),
        );
        b.pad_mut(p).unwrap().rotation = 90.0;
        let mut oval = PadShape::round(mm(0.3));
        if let PadShape::Simple { size_y, .. } = &mut oval {
            *size_y = mm(0.8);
        }
        let at = Point::mm(10.0, 7.0);
        b.add_smd_pad(Some(u1), "2", at, Layer::Copper(0), oval, Some(long));
        let j1 = b.add_component("J1", "HDR", Point::mm(-1.5, 2.0), 0.0, Side::Top);
        b.add_th_pad(
            Some(j1),
            "2",
            Point::mm(-1.5, 2.0),
            PadShape::round(mm(1.7)),
            Hole::round(mm(1.0), true),
            Some(gnd),
        );
        let v = b.add_via_span(Point::mm(1.0, 1.0), mm(0.45), mm(0.2), 3, 2, Some(gnd));
        b.via_mut(v).unwrap().tented_top = true;
        let board = b.build();
        let r = ipc356(&board);
        let s = String::from_utf8(r.bytes).unwrap();
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(
            lines,
            [
                "C  IPC-D-356A netlist generated by Tracetium tr-out",
                "P  JOB t1",
                "P  UNITS CUST 1",
                "P  NNAME1     VERY_LONG_NET_NAME_X",
                "317GND              J1    -2    D1000PA00X-001500Y+002000X0000          S3      ",
                "307GND              VIA   -    MD0200PA04X+001000Y+001000               S2L03L04",
                "027                 VIA   -           A04X+001000Y+001000X0450                  ",
                "327NNAME1           U1    -1          A01X+010000Y+005000X0300Y0800R090 S1      ",
                "327NNAME1           U1    -2          A01X+010000Y+007000X0300          S1      ",
                "999",
            ]
        );
        assert!(r.clamped.is_empty());
        assert_eq!(r.records, 4);
    }

    #[test]
    fn csv_pins() {
        let mut b = Board::builder(2, mm(1.6));
        let n = b.net("N1");
        let r = b.add_component("R10", "R", Point::ORIGIN, 0.0, Side::Top);
        let r2 = b.add_component("R2", "R", Point::ORIGIN, 0.0, Side::Top);
        for (c, pin) in [(r, "2"), (r, "1"), (r2, "1")] {
            b.add_smd_pad(
                Some(c),
                pin,
                Point::ORIGIN,
                Layer::Copper(0),
                PadShape::round(mm(1.0)),
                Some(n),
            );
        }
        b.add_smd_pad(
            Some(r2),
            "2",
            Point::ORIGIN,
            Layer::Copper(0),
            PadShape::round(mm(1.0)),
            None,
        );
        let s = String::from_utf8(netlist_csv(&b.build())).unwrap();
        assert_eq!(
            s,
            "Net,Designator,Pin\r\n,R2,2\r\nN1,R2,1\r\nN1,R10,1\r\nN1,R10,2\r\n"
        );
    }

    #[test]
    fn an_origin_at_the_ends_of_the_range_clamps_the_coordinates() {
        assert_eq!(um(i64::MAX), i64::MAX / 1000 + 1);
        assert_eq!(um(i64::MIN), i64::MIN / 1000 - 1);
        for (nm, want) in [(499, 0), (500, 1), (1499, 1), (1500, 2)] {
            assert_eq!((um(nm), um(-nm)), (want, -want), "{nm}");
        }
        let mut b = Board::builder(2, mm(1.6));
        let land = PadShape::round(mm(1.0));
        b.add_smd_pad(None, "1", Point::mm(1.0, 2.0), Layer::Copper(0), land, None);
        let board = b.build();
        for o in [i64::MIN, i64::MAX] {
            let r = ipc356_from(&board, (o, o));
            assert_eq!((r.records, r.clamped["coordinate"]), (1, 2));
        }
    }
}
