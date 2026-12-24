//! Excellon / XNC drill writer (Ucamco XNC Format Specification) with X2 attributes in comments.

use std::collections::HashMap;

use crate::fmt::push_mm_fixed;
use crate::gerber::{push_attr_field, GerberOptions};
use tr_model::{Board, HoleKind};

use crate::geom::{nm, pt, Nm, Pt};
use crate::image::hole_geometry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DrillFunc {
    ViaDrill,
    ComponentDrill,
    MechanicalDrill,
}

#[derive(Clone, Debug)]
pub enum Hit {
    Drill(Pt),
    Slot(Pt, Pt),
}

/// Plating class of a drill file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Span {
    /// Through, plated.
    Pth,
    /// Through, non-plated.
    Npth,
    /// Plated, copper `from..=to` (0-based, from < to), touches an outer layer.
    Blind(u8, u8),
    /// Plated, copper `from..=to`, inner layers only.
    Buried(u8, u8),
}

impl Span {
    pub fn plated(self) -> bool {
        self != Span::Npth
    }
    fn kind_text(self) -> &'static str {
        match self {
            Span::Pth => "PTH",
            Span::Npth => "NPTH",
            Span::Blind(..) => "Blind",
            Span::Buried(..) => "Buried",
        }
    }
    /// 1-based layer range for `TF.FileFunction`.
    pub fn layers(self, copper: u8) -> (u8, u8) {
        match self {
            Span::Pth | Span::Npth => (1, copper),
            Span::Blind(a, b) | Span::Buried(a, b) => (a + 1, b + 1),
        }
    }
    pub fn file_name(self) -> String {
        match self {
            Span::Pth => "drill_pth.drl".into(),
            Span::Npth => "drill_npth.drl".into(),
            Span::Blind(a, b) | Span::Buried(a, b) => format!("drill_l{}_l{}.drl", a + 1, b + 1),
        }
    }
}

#[derive(Debug)]
pub struct DrillSet {
    pub span: Span,
    /// (diameter, function) → hits.
    pub tools: Vec<((Nm, DrillFunc), Vec<Hit>)>,
    /// Holes not representable exactly (e.g. square holes, drilled as round), kind → count.
    pub skipped: std::collections::BTreeMap<&'static str, usize>,
}

impl DrillSet {
    pub fn hit_count(&self) -> usize {
        self.tools.iter().map(|t| t.1.len()).sum()
    }
    pub fn plated(&self) -> bool {
        self.span.plated()
    }
}

/// Drill span of a via on a board with `n` copper layers: `Pth` for a through via, else blind / buried, with the
/// span clamped to the stack (`true` when clamping was needed). `None` when the via lies wholly outside the stack.
pub fn via_span(v: &tr_model::Via, n: u8) -> Option<(Span, bool)> {
    let (a, b) = (v.from.min(v.to), v.from.max(v.to));
    let last = n.checked_sub(1)?;
    if a > last {
        return None;
    }
    let bc = b.min(last);
    let span = if a == 0 && bc == last {
        Span::Pth
    } else if a == 0 || bc == last {
        Span::Blind(a, bc)
    } else {
        Span::Buried(a, bc)
    };
    Some((span, bc != b))
}

/// Every drill file the board needs: PTH and NPTH always (possibly empty), one per blind/buried via span.
pub fn drill_sets(board: &Board) -> Vec<DrillSet> {
    let n = board.copper_count();
    let mut map: HashMap<Span, HashMap<(Nm, DrillFunc), Vec<Hit>>> = HashMap::new();
    map.entry(Span::Pth).or_default();
    map.entry(Span::Npth).or_default();
    let mut skipped: HashMap<Span, std::collections::BTreeMap<&'static str, usize>> =
        HashMap::new();
    let mut note = |span: Span, what: &'static str| {
        *skipped.entry(span).or_default().entry(what).or_default() += 1;
    };
    for v in board.vias().iter() {
        let Some((span, clamped)) = via_span(v, n) else {
            note(Span::Pth, "via outside the layer stack (not drilled)");
            continue;
        };
        if clamped {
            note(
                span,
                "via span beyond the layer stack (clamped to the stack)",
            );
        }
        if v.hole <= 0 {
            note(span, "via without a hole (not drilled)");
            continue;
        }
        map.entry(span)
            .or_default()
            .entry((nm(v.hole), DrillFunc::ViaDrill))
            .or_default()
            .push(Hit::Drill(pt(v.position)));
    }
    for p in board.pads().iter() {
        let Some(h) = &p.hole else { continue };
        let span = if h.plated { Span::Pth } else { Span::Npth };
        if h.diameter <= 0 {
            note(span, "pad hole of zero diameter (not drilled)");
            continue;
        }
        let f = if h.plated {
            DrillFunc::ComponentDrill
        } else {
            DrillFunc::MechanicalDrill
        };
        if matches!(h.kind, HoleKind::Square) {
            note(span, "square hole (drilled round)");
        }
        let (c, slot) = hole_geometry(p, h);
        let hit = match slot {
            Some((a, b)) => Hit::Slot(a, b),
            None => Hit::Drill(c),
        };
        map.entry(span)
            .or_default()
            .entry((nm(h.diameter), f))
            .or_default()
            .push(hit);
    }
    let mut sets: Vec<DrillSet> = map
        .into_iter()
        .map(|(span, m)| {
            let mut tools: Vec<_> = m.into_iter().collect();
            tools.sort_by_key(|t| t.0);
            for (_, hits) in &mut tools {
                serpentine(hits);
            }
            DrillSet {
                span,
                tools,
                skipped: skipped.remove(&span).unwrap_or_default(),
            }
        })
        .collect();
    sets.sort_by_key(|s| s.span);
    sets
}

/// Cheap path ordering: 5 mm horizontal bands, alternating x direction. Slots keep their own order at the end.
fn serpentine(hits: &mut [Hit]) {
    const BAND: Nm = 5_000_000;
    let key = |h: &Hit| match h {
        Hit::Drill(p) => {
            let band = p.y.div_euclid(BAND);
            let x = if band % 2 == 0 { p.x } else { -p.x };
            (0u8, band, x)
        }
        Hit::Slot(a, _) => (1, a.y, a.x),
    };
    hits.sort_by_key(key);
}

fn func_text(span: Span, f: DrillFunc) -> String {
    let p = if span.plated() { "Plated" } else { "NonPlated" };
    let f = match f {
        DrillFunc::ViaDrill => "ViaDrill",
        DrillFunc::ComponentDrill => "ComponentDrill",
        DrillFunc::MechanicalDrill => "MechanicalDrill",
    };
    format!("{p},{},{f}", span.kind_text())
}

/// The number format comment, right after `M48`. A CAM editor that reads the digits of a coordinate and not its
/// decimal point (measured with RefEDA's) takes the places from this line; without it, or with a number that has fewer
/// decimals than it says, the holes land elsewhere. To every other reader it is a comment.
const FILE_FORMAT: &str = ";FILE_FORMAT=4:6";

/// Excellon numbers always carry a decimal point, so zero-suppression rules never apply, and always the six decimals
/// of [`FILE_FORMAT`]: whole nanometres, nothing is rounded.
fn push_dec(out: &mut Vec<u8>, nm: Nm) {
    push_mm_fixed(out, nm, 6);
}

/// Coordinates are clamped to ±9999.999999 mm like the Gerber files' (the decimal format itself has no limit, but
/// drill and copper must agree; counted by [`crate::fmt::clamp_coord`]).
fn push_xy(out: &mut Vec<u8>, p: Pt) {
    out.push(b'X');
    push_dec(out, crate::fmt::clamp_coord(p.x));
    out.push(b'Y');
    push_dec(out, crate::fmt::clamp_coord(p.y));
}

/// The Excellon file of `set` as an [`crate::OutFile`]: [`write_excellon`] plus the set's report and clamped
/// coordinates.
pub fn excellon_file(set: &DrillSet, copper_layers: u8, opts: &GerberOptions) -> crate::OutFile {
    crate::fmt::take_clamped();
    let bytes = write_excellon(set, copper_layers, opts);
    let mut skipped: Vec<(&'static str, usize)> =
        set.skipped.iter().map(|(k, v)| (*k, *v)).collect();
    let clamped = crate::fmt::take_clamped();
    if clamped > 0 {
        skipped.push((crate::fmt::CLAMPED_WHAT, clamped));
    }
    crate::OutFile {
        name: set.span.file_name(),
        bytes,
        skipped,
    }
}

pub fn write_excellon(set: &DrillSet, copper_layers: u8, opts: &GerberOptions) -> Vec<u8> {
    let (la, lb) = set.span.layers(copper_layers);
    let mut out = Vec::with_capacity(256 + set.hit_count() * 24);
    out.extend_from_slice(
        format!("M48\n{FILE_FORMAT}\n; #@! TF.GenerationSoftware,Tracetium,tr-out,").as_bytes(),
    );
    push_attr_field(&mut out, &opts.software_version);
    out.push(b'\n');
    if let Some(d) = &opts.creation_date {
        out.extend_from_slice(b"; #@! TF.CreationDate,");
        push_attr_field(&mut out, d);
        out.push(b'\n');
    }
    out.extend_from_slice(
        format!(
            "; #@! TF.FileFunction,{},{la},{lb},{}\n; #@! TF.FilePolarity,Positive\nFMAT,2\nMETRIC\nG90\n",
            if set.plated() { "Plated" } else { "NonPlated" },
            set.span.kind_text()
        )
        .as_bytes(),
    );
    for (i, ((d, f), _)) in set.tools.iter().enumerate() {
        out.extend_from_slice(b"; #@! TA.AperFunction,");
        out.extend_from_slice(func_text(set.span, *f).as_bytes());
        out.extend_from_slice(format!("\nT{}C", i + 1).as_bytes());
        push_dec(&mut out, *d);
        out.push(b'\n');
    }
    out.extend_from_slice(b"%\nG05\n");
    for (i, (_, hits)) in set.tools.iter().enumerate() {
        out.extend_from_slice(format!("T{}\n", i + 1).as_bytes());
        for h in hits {
            match h {
                Hit::Drill(p) => {
                    push_xy(&mut out, *p);
                    out.push(b'\n');
                }
                Hit::Slot(a, b) => {
                    out.extend_from_slice(b"G00");
                    push_xy(&mut out, *a);
                    out.extend_from_slice(b"\nM15\nG01");
                    push_xy(&mut out, *b);
                    out.extend_from_slice(b"\nM16\nG05\n");
                }
            }
        }
    }
    out.extend_from_slice(b"M30\n");
    out
}

/// A decimal of [`push_dec`] (`-0.0254`) in nm; `None` = not one.
fn parse_dec(text: &str) -> Option<Nm> {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, text),
    };
    let (int, frac) = digits.split_once('.')?;
    if frac.len() > 6 || !(int.bytes().chain(frac.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let nm = int.parse::<Nm>().ok()?.checked_mul(1_000_000)?;
    let nm = nm.checked_add(format!("{frac:0<6}").parse().ok()?)?;
    Some(if neg { -nm } else { nm })
}

/// A drill file of [`write_excellon`] with its coordinates counted from `origin` (nm) – the twin of
/// [`crate::gerber::relative_to_origin`], so that the holes and the copper of one set agree.
pub fn relative_to_origin(bytes: &[u8], origin: (Nm, Nm)) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return bytes.to_vec();
    };
    if origin == (0, 0) {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len() + 64);
    for line in text.split_inclusive('\n') {
        // `X…Y…`, `G00X…Y…` or `G01X…Y…`; comments, tools and commands have no such pair
        let hit = line
            .trim_end()
            .split_once('X')
            .filter(|(code, _)| matches!(*code, "" | "G00" | "G01"))
            .and_then(|(code, xy)| {
                let (x, y) = xy.split_once('Y')?;
                Some((code, Pt::new(parse_dec(x)?, parse_dec(y)?)))
            });
        match hit {
            Some((code, p)) => {
                out.extend_from_slice(code.as_bytes());
                let (x, y) = (p.x.saturating_sub(origin.0), p.y.saturating_sub(origin.1));
                push_xy(&mut out, Pt::new(x, y));
                out.push(b'\n');
            }
            None => out.extend_from_slice(line.as_bytes()),
        }
    }
    out
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn a_file_counted_from_an_origin_is_the_file_of_the_moved_holes() {
        let set = |o: (Nm, Nm)| {
            let p = |x: Nm, y: Nm| Pt::new(x - o.0, y - o.1);
            DrillSet {
                span: Span::Pth,
                tools: vec![(
                    (300_000, DrillFunc::ViaDrill),
                    vec![
                        Hit::Drill(p(1_000_000, 2_500_000)),
                        Hit::Drill(p(-254, 7)),
                        Hit::Slot(p(0, 0), p(25_400_000, -12_700_001)),
                    ],
                )],
                skipped: Default::default(),
            }
        };
        let write = |o| write_excellon(&set(o), 4, &GerberOptions::default());
        for o in [(0, 0), (25_400_000, 12_700_000), (-3, 999_999)] {
            let got = String::from_utf8(relative_to_origin(&write((0, 0)), o)).unwrap();
            assert_eq!(got, String::from_utf8(write(o)).unwrap());
        }
    }

    /// An origin far off the board: the move ends at the limit of the format, is reported by the moved file and leaves
    /// no count behind for the next one.
    #[test]
    fn a_far_origin_is_clamped_and_reported() {
        let file = |name: &str, bytes: &[u8]| crate::OutFile {
            name: name.into(),
            bytes: bytes.to_vec(),
            skipped: Vec::new(),
        };
        for far in [-20_000_000_000, i64::MIN] {
            let mut drill = file("drill_pth.drl", b"T1\nX1.0Y2.0\nM30\n");
            crate::count_from_origin(&mut drill, (far, 0));
            let text = String::from_utf8(drill.bytes).unwrap();
            assert_eq!(text, "T1\nX9999.999999Y2.000000\nM30\n");
            assert_eq!(drill.skipped, vec![(crate::fmt::CLAMPED_WHAT, 1)]);
            let mut copper = file("top.gbr", b"%FSLAX46Y46*%\nX1000000Y2000000D03*\n");
            crate::count_from_origin(&mut copper, (far, 0));
            let text = String::from_utf8(copper.bytes).unwrap();
            assert!(text.ends_with("X9999999999Y2000000D03*\n"), "{text}");
            assert_eq!(copper.skipped, vec![(crate::fmt::CLAMPED_WHAT, 1)]);
            assert_eq!(crate::fmt::take_clamped(), 0);
        }
        let mut other = file("job.gbrjob", b"X1Y1");
        crate::count_from_origin(&mut other, (5, 5));
        assert_eq!(other.bytes, b"X1Y1");
    }

    #[test]
    fn small_drill_exact() {
        use tr_model::{mm, Hole, PadShape, Point};
        let mut b = Board::builder(4, mm(1.6));
        b.add_via(Point::mm(1.0, 2.5), mm(0.6), mm(0.3), None);
        b.add_via_span(Point::mm(3.0, 3.0), mm(0.5), mm(0.2), 0, 1, None);
        b.add_via_span(Point::mm(4.0, 3.0), mm(0.5), mm(0.2), 2, 1, None);
        let mut slot = Hole::round(mm(0.8), true);
        slot.kind = HoleKind::Slot {
            length: mm(2.8),
            rotation: 0.0,
        };
        let c = b.add_component("J1", "X", Point::mm(1.0, 0.0), 0.0, tr_model::Side::Top);
        b.add_th_pad(
            Some(c),
            "1",
            Point::mm(1.0, 0.0),
            PadShape::round(mm(1.5)),
            slot,
            None,
        );
        let board = b.build();
        let sets = drill_sets(&board);
        let spans: Vec<Span> = sets.iter().map(|s| s.span).collect();
        assert_eq!(
            spans,
            vec![Span::Pth, Span::Npth, Span::Blind(0, 1), Span::Buried(1, 2)]
        );
        assert_eq!(sets[2].span.file_name(), "drill_l1_l2.drl");
        let opts = GerberOptions {
            software_version: "0".into(),
            ..Default::default()
        };
        let s = String::from_utf8(write_excellon(&sets[0], 4, &opts)).unwrap();
        let expect = "M48\n;FILE_FORMAT=4:6\n; #@! TF.GenerationSoftware,Tracetium,tr-out,0\n; #@! TF.FileFunction,Plated,1,4,PTH\n\
; #@! TF.FilePolarity,Positive\nFMAT,2\nMETRIC\nG90\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\nT1C0.300000\n\
; #@! TA.AperFunction,Plated,PTH,ComponentDrill\nT2C0.800000\n%\nG05\nT1\nX1.000000Y2.500000\nT2\nG00X0.000000Y0.000000\nM15\nG01X2.000000Y0.000000\nM16\nG05\nM30\n";
        assert_eq!(s, expect);
        let s = String::from_utf8(write_excellon(&sets[3], 4, &opts)).unwrap();
        assert!(s.contains("; #@! TF.FileFunction,Plated,2,3,Buried\n"));
        assert!(s.contains("; #@! TA.AperFunction,Plated,Buried,ViaDrill\nT1C0.200000\n"));
    }

    /// Reading only the digits, with the places of the format line, gives the same positions as reading the numbers:
    /// both kinds of reader see every hole where it is, to the nanometre.
    #[test]
    fn digits_alone_give_the_same_positions() {
        let at = [
            (0, 0),
            (94_680_000, 8_500_000),
            (-1, 12_700),
            (-25_412_345, 1),
            (9_999_999_999, -9_999_999_999),
        ];
        let set = DrillSet {
            span: Span::Pth,
            tools: vec![(
                (300_000, DrillFunc::ViaDrill),
                at.iter()
                    .map(|(x, y)| Hit::Drill(Pt::new(*x, *y)))
                    .collect(),
            )],
            skipped: Default::default(),
        };
        let text = String::from_utf8(write_excellon(&set, 2, &Default::default())).unwrap();
        let format = text.lines().nth(1).unwrap();
        let (int, dec) = format
            .strip_prefix(";FILE_FORMAT=")
            .and_then(|f| f.split_once(':'))
            .unwrap();
        let (int, dec): (usize, usize) = (int.parse().unwrap(), dec.parse().unwrap());
        assert_eq!(dec, 6, "one digit = 1 nm");
        let digits = |n: &str| {
            let (whole, frac) = n.trim_start_matches('-').split_once('.').unwrap();
            assert!(whole.len() <= int && frac.len() == dec, "{n}");
            n.replace('.', "").parse::<Nm>().unwrap()
        };
        let got: Vec<(Nm, Nm)> = text
            .lines()
            .filter_map(|l| l.strip_prefix('X')?.split_once('Y'))
            .map(|(x, y)| (digits(x), digits(y)))
            .collect();
        assert_eq!(got, at);
        let tool = text.lines().find_map(|l| l.strip_prefix("T1C")).unwrap();
        assert_eq!(digits(tool), 300_000);
    }

    #[test]
    fn serpentine_order() {
        let mut h = vec![
            Hit::Drill(Pt::new(3, 0)),
            Hit::Drill(Pt::new(1, 0)),
            Hit::Drill(Pt::new(1, 6_000_000)),
            Hit::Drill(Pt::new(3, 6_000_000)),
        ];
        serpentine(&mut h);
        let xs: Vec<_> = h
            .iter()
            .map(|h| {
                if let Hit::Drill(p) = h {
                    (p.x, p.y)
                } else {
                    unreachable!()
                }
            })
            .collect();
        assert_eq!(xs, vec![(1, 0), (3, 0), (3, 6_000_000), (1, 6_000_000)]);
    }
}
