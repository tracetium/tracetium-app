//! Drill drawing: a Gerber X2 drawing (`%TF.FileFunction,Drawing*%` – the reference's "Drill Drawing" layer, its
//! Gerber X2 label `Drawing_1`) with one distinct symbol per drill tool at every hit, slots drawn as their centre line
//! with the symbol at the midpoint, plus the board profile. The reference's "Drill Guide" layer is
//! [`drill_guide_image`] (`%TF.FileFunction,Drillmap*%`, label `Drillmap_1`).
//!
//! The legend (symbol → diameter, span, function, hit / slot count) is drawn below the board with the lane stroke
//! font ([`crate::font`]) – one row per tool, title row first – and repeated as `G04` comments.

use tr_model::Board;

use crate::excellon::{drill_sets, DrillFunc, Hit, Span};
use crate::geom::{Nm, Pt};
use crate::gerber::{ApFunc, ApShape, ApertureTable, LayerImage, Prim};
use crate::image::{layer_file_attrs, OutLayer};

/// Stroke width of the profile and of the drawn legend (legend variant only).
pub const STROKE: Nm = 100_000;
/// Number of base symbols; tool mark `m` draws base `m % 8` with `m / 8` inner copies.
pub const BASE_SYMBOLS: usize = 8;
/// Default symbol half size (the reference's DRILLSYMBOLSIZE default on both corpus boards: 20 mil).
pub const DEFAULT_HALF: Nm = 508_000;
/// Scale of each inner copy (0.6: 20 mil → 12 mil on the reference's marks 8 … 15).
pub const INNER_SCALE: f64 = 0.6;

/// Legend text height / stroke width / gap below the board.
pub const LEGEND_H: Nm = 1_500_000;
pub const LEGEND_W: Nm = 150_000;
pub const LEGEND_GAP: Nm = 5_000_000;

/// Base symbol name for tool mark `k` (used in the legend comments).
pub fn symbol_name(k: usize) -> &'static str {
    [
        "square",
        "circle",
        "triangle",
        "double-chevron",
        "star",
        "cross-outline",
        "bowtie",
        "diamond",
    ][k % BASE_SYMBOLS]
}

/// Base symbols as segments in half-units of the symbol half size `h` (value v → v · h / 2), equal to the reference's
/// Drill Drawing on two corpus boards (Gerber X2 Drawing_1, 23 tools, every hit) – base 1 (circle) is drawn as an arc.
const BASE: [&[[i8; 4]]; BASE_SYMBOLS] = [
    // 0 square
    &[
        [-2, -2, -2, 2],
        [-2, -2, 2, -2],
        [-2, 2, 2, 2],
        [2, -2, 2, 2],
    ],
    // 1 circle (arc)
    &[],
    // 2 triangle, apex down
    &[[-2, 2, 0, -2], [-2, 2, 2, 2], [0, -2, 2, 2]],
    // 3 two chevrons
    &[
        [-2, -1, -1, -1],
        [-2, -1, -1, 0],
        [-2, 1, -1, 0],
        [-2, 1, -1, 1],
        [-1, -1, 0, -2],
        [-1, 1, 0, 2],
        [0, -2, 1, -1],
        [0, 2, 1, 1],
        [1, -1, 2, -1],
        [1, 0, 2, -1],
        [1, 0, 2, 1],
        [1, 1, 2, 1],
    ],
    // 4 four-point star, points at the corners
    &[
        [-2, -2, -1, 0],
        [-2, -2, 0, -1],
        [-2, 2, -1, 0],
        [-2, 2, 0, 1],
        [0, -1, 2, -2],
        [0, 1, 2, 2],
        [1, 0, 2, -2],
        [1, 0, 2, 2],
    ],
    // 5 cross outline
    &[
        [-2, -1, -2, 1],
        [-2, -1, -1, -1],
        [-2, 1, -1, 1],
        [-1, -2, -1, -1],
        [-1, -2, 1, -2],
        [-1, 1, -1, 2],
        [-1, 2, 1, 2],
        [1, -2, 1, -1],
        [1, -1, 2, -1],
        [1, 1, 1, 2],
        [1, 1, 2, 1],
        [2, -1, 2, 1],
    ],
    // 6 bow tie with corner ticks
    &[
        [-2, -2, -2, -1],
        [-2, -2, -1, -2],
        [-2, -1, -1, 0],
        [-2, 1, -2, 2],
        [-2, 1, -1, 0],
        [-2, 2, -1, 2],
        [-1, -2, 0, -1],
        [-1, 2, 0, 1],
        [0, -1, 1, -2],
        [0, 1, 1, 2],
        [1, -2, 2, -2],
        [1, 0, 2, -1],
        [1, 0, 2, 1],
        [1, 2, 2, 2],
        [2, -2, 2, -1],
        [2, 1, 2, 2],
    ],
    // 7 diamond
    &[[-2, 0, 0, -2], [-2, 0, 0, 2], [0, -2, 2, 0], [0, 2, 2, 0]],
];

fn line(prims: &mut Vec<Prim>, ap: u32, a: Pt, b: Pt) {
    prims.push(Prim::Line {
        ap,
        a,
        b,
        net: None,
    });
}

/// Apertures of the symbol strokes: lines h / 4 (0.127 mm at 20 mil), circles r / 3 per copy (0.16933 / 0.1016 mm).
pub struct SymbolApertures {
    pub line: u32,
    pub circles: Vec<u32>,
}

impl SymbolApertures {
    pub fn new(t: &mut ApertureTable, half: Nm, copies: usize) -> SymbolApertures {
        let line = t.get(ApShape::Circle(half / 4), ApFunc::NonConductor);
        let circles = (0..=copies)
            .map(|i| {
                let r = copy_half(half, i);
                t.get(ApShape::Circle(r / 3), ApFunc::NonConductor)
            })
            .collect();
        SymbolApertures { line, circles }
    }
}

fn copy_half(half: Nm, i: usize) -> Nm {
    (half as f64 * INNER_SCALE.powi(i as i32)).round() as Nm
}

/// Append the symbol of tool mark `k` (half size `half`) centred at `c`: base `k % 8`, plus `k / 8` inner copies.
pub fn push_symbol(prims: &mut Vec<Prim>, ap: &SymbolApertures, k: usize, half: Nm, c: Pt) {
    let base = k % BASE_SYMBOLS;
    for i in 0..=(k / BASE_SYMBOLS) {
        let h = copy_half(half, i);
        if base == 1 {
            let s = Pt::new(c.x + h, c.y);
            let cap = ap.circles.get(i).copied().unwrap_or(ap.line);
            prims.push(Prim::Arc {
                ap: cap,
                start: s,
                end: s,
                center: c,
                ccw: true,
                net: None,
            });
            continue;
        }
        let q = |v: i8| (v as Nm * h) / 2;
        for s in BASE[base] {
            line(
                prims,
                ap.line,
                Pt::new(c.x + q(s[0]), c.y + q(s[1])),
                Pt::new(c.x + q(s[2]), c.y + q(s[3])),
            );
        }
    }
}

/// The mark of a hole tool: the board's `DrillManager` mark for (size, slot length, plated) when there is one
/// (±1 µm), else the next mark not used by the board (in drill-file / tool order).
fn mark_for(
    board: &Board,
    used: &mut Vec<u32>,
    auto: &mut std::collections::BTreeMap<(Nm, Nm, bool), u32>,
    size: Nm,
    length: Nm,
    plated: bool,
) -> u32 {
    let near = |a: Nm, b: Nm| (a - b).abs() <= 1_000;
    if let Some(m) = board.drill_symbols().marks.iter().find(|m| {
        m.plated == plated
            && near(crate::geom::nm(m.size), size)
            && near(crate::geom::nm(m.length), length)
    }) {
        return m.mark;
    }
    if let Some(m) = auto.get(&(size, length, plated)) {
        return *m;
    }
    let taken: Vec<u32> = board
        .drill_symbols()
        .marks
        .iter()
        .map(|m| m.mark)
        .chain(used.iter().copied())
        .collect();
    let m = (0..).find(|m| !taken.contains(m)).unwrap_or(0);
    used.push(m);
    auto.insert((size, length, plated), m);
    m
}

fn func_name(f: DrillFunc) -> &'static str {
    match f {
        DrillFunc::ViaDrill => "via",
        DrillFunc::ComponentDrill => "component",
        DrillFunc::MechanicalDrill => "mechanical",
    }
}

/// Build the Drill Drawing layer image like the reference: the tool's symbol at every hit (a slot: at its midpoint),
/// nothing else; the legend is repeated as `G04` comments. [`drill_map_image_with_legend`] adds the board profile and
/// a drawn legend below the board.
pub fn drill_map_image(board: &Board) -> LayerImage {
    drill_map_image_opts(board, false)
}

/// [`drill_map_image`] plus the board profile and a drawn legend (symbol, size, span, function, hit count per tool).
pub fn drill_map_image_with_legend(board: &Board) -> LayerImage {
    drill_map_image_opts(board, true)
}

fn drill_map_image_opts(board: &Board, legend_drawn: bool) -> LayerImage {
    let mut img = LayerImage {
        file_function: layer_file_attrs(board, OutLayer::DrillMap).0,
        negative: false,
        copper: false,
        apertures: ApertureTable::default(),
        prims: Vec::new(),
        skipped: Default::default(),
        comments: Vec::new(),
        text_runs: Vec::new(),
    };
    let half = match crate::geom::nm(board.drill_symbols().size) {
        0 => DEFAULT_HALF,
        h => h,
    };
    // marks first (apertures depend on the deepest copy count)
    let (mut used, mut auto) = (Vec::new(), Default::default());
    let mut rows = Vec::new();
    for set in drill_sets(board) {
        let plated = !matches!(set.span, Span::Npth);
        let span = match set.span {
            Span::Pth => "PTH".to_string(),
            Span::Npth => "NPTH".to_string(),
            Span::Blind(a, b) => format!("blind L{}-L{}", a + 1, b + 1),
            Span::Buried(a, b) => format!("buried L{}-L{}", a + 1, b + 1),
        };
        for ((d, f), hits) in &set.tools {
            for h in hits {
                let (c, len) = match h {
                    Hit::Drill(c) => (*c, 0),
                    Hit::Slot(a, b) => {
                        let l = (((b.x - a.x) as f64).hypot((b.y - a.y) as f64)).round() as Nm + d;
                        (Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2), l)
                    }
                };
                let m = mark_for(board, &mut used, &mut auto, *d, len, plated);
                rows.push((m, c, *d, len, span.clone(), *f));
            }
        }
    }
    let copies = rows
        .iter()
        .map(|r| r.0 as usize / BASE_SYMBOLS)
        .max()
        .unwrap_or(0);
    let aps = SymbolApertures::new(&mut img.apertures, half, copies);
    // legend: one entry per (mark, size, length, span, function)
    let mut legend: std::collections::BTreeMap<(u32, Nm, Nm, String, &'static str), usize> =
        Default::default();
    for (m, c, d, len, span, f) in &rows {
        push_symbol(&mut img.prims, &aps, *m as usize, half, *c);
        *legend
            .entry((*m, *d, *len, span.clone(), func_name(*f)))
            .or_default() += 1;
    }
    for ((m, d, len, span, f), n) in &legend {
        let slot = if *len > 0 {
            format!(" slot {} mm", fmt_mm(*len))
        } else {
            String::new()
        };
        img.comments.push(format!(
            "Drillmap symbol {m} {} size={} mm: d={} mm{slot} {span} {f} hits={n}",
            symbol_name(*m as usize),
            fmt_mm(half * 2),
            fmt_mm(*d)
        ));
    }
    if !legend_drawn {
        return img;
    }
    let ap = img.apertures.get(ApShape::Circle(STROKE), ApFunc::None);
    crate::image::push_profile_strokes(&mut img, ap, board);
    // Legend anchor: lower left of the outline; without an outline, of the drawn symbols; else the origin.
    let bb = board.outline().bbox();
    let (left, bottom) = if !bb.is_empty() {
        (crate::geom::nm(bb.min.x), crate::geom::nm(bb.min.y))
    } else {
        img.prims
            .iter()
            .filter_map(|p| match p {
                Prim::Line { a, b, .. } => Some((a.x.min(b.x), a.y.min(b.y))),
                _ => None,
            })
            .reduce(|p, q| (p.0.min(q.0), p.1.min(q.1)))
            .unwrap_or((0, 0))
    };
    let mut row_y = bottom - LEGEND_GAP;
    let tap = img.apertures.get(ApShape::Circle(LEGEND_W), ApFunc::None);
    let text = |img: &mut LayerImage, s: &str, at: Pt| {
        for poly in crate::font::layout(s, at, LEGEND_H, LEGEND_W, 0.0, false).strokes {
            for seg in poly.windows(2) {
                line(&mut img.prims, tap, seg[0], seg[1]);
            }
        }
    };
    text(&mut img, "DRILL MAP", Pt::new(left, row_y - LEGEND_H));
    row_y -= 2 * LEGEND_H;
    for ((m, d, len, span, f), n) in &legend {
        let h = half.max(LEGEND_H / 2);
        let cy = row_y - h;
        push_symbol(
            &mut img.prims,
            &aps,
            *m as usize,
            half,
            Pt::new(left + half, cy),
        );
        let slot = if *len > 0 {
            format!(" x {} mm slot", fmt_mm(*len))
        } else {
            String::new()
        };
        text(
            &mut img,
            &format!("{} mm{slot} {span} {f} {n} hits", fmt_mm(*d)),
            Pt::new(left + 2 * half + 1_000_000, cy - LEGEND_H / 2),
        );
        row_y = cy - h - 700_000;
    }
    img
}

/// Stroke width of the drill guide crosses (0.127 mm = the reference's Drill Guide aperture).
pub const GUIDE_STROKE: Nm = 127_000;

/// Drill guide (the reference's "Drill Guide" layer, `%TF.FileFunction,Drillmap*%`, Gerber X2 label `Drillmap_1`):
/// one axis-aligned cross per drill hit, both arms as long as the hole diameter, centred on the hit, stroke
/// [`GUIDE_STROKE`]; no profile, no legend (reference Gerber X2 release outputs of two corpus boards, main
/// R20261103T0908); a routed slot gets one cross of the slot width at its midpoint (3 slots of one board, reference).
pub fn drill_guide_image(board: &Board) -> LayerImage {
    let mut img = LayerImage {
        file_function: layer_file_attrs(board, OutLayer::DrillGuide).0,
        negative: false,
        copper: false,
        apertures: ApertureTable::default(),
        prims: Vec::new(),
        skipped: Default::default(),
        comments: Vec::new(),
        text_runs: Vec::new(),
    };
    let ap = img
        .apertures
        .get(ApShape::Circle(GUIDE_STROKE), ApFunc::None);
    let cross = |prims: &mut Vec<Prim>, c: Pt, d: Nm| {
        let r = d / 2;
        line(prims, ap, Pt::new(c.x - r, c.y), Pt::new(c.x + r, c.y));
        line(prims, ap, Pt::new(c.x, c.y - r), Pt::new(c.x, c.y + r));
    };
    for set in drill_sets(board) {
        for ((d, _), hits) in &set.tools {
            for h in hits {
                match h {
                    Hit::Drill(c) => cross(&mut img.prims, *c, *d),
                    Hit::Slot(a, b) => cross(
                        &mut img.prims,
                        Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                        *d,
                    ),
                }
            }
        }
    }
    img
}

fn fmt_mm(nm: Nm) -> String {
    let mut v = Vec::new();
    crate::fmt::push_mm(&mut v, nm);
    String::from_utf8(v).expect("ascii")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segs(k: usize) -> usize {
        let mut v = Vec::new();
        let aps = SymbolApertures {
            line: 10,
            circles: vec![11, 12],
        };
        push_symbol(&mut v, &aps, k, DEFAULT_HALF, Pt::new(0, 0));
        v.len()
    }

    #[test]
    fn drill_guide_one_cross_per_hit() {
        let b = crate::synth::synth_board(7, 6, 4000);
        let img = drill_guide_image(&b);
        assert_eq!(img.file_function, "Drillmap");
        let mut want = 0;
        for set in drill_sets(&b) {
            for ((d, _), hits) in &set.tools {
                for h in hits {
                    want += 2;
                    if let Hit::Drill(c) = h {
                        // horizontal arm of this hit: hole diameter long, centred
                        assert!(img.prims.iter().any(|p| matches!(p, Prim::Line { a, b, .. }
                            if a.y == c.y && b.y == c.y && a.x == c.x - d / 2 && b.x == c.x + d / 2)));
                    }
                }
            }
        }
        assert!(want > 0);
        assert_eq!(img.prims.len(), want);
        assert_eq!(drill_map_image(&b).file_function, "Drawing");
    }

    #[test]
    fn symbols_like_the_reference() {
        // segment counts of the reference's eight base symbols; marks 8 … 15 add one inner copy at 0.6
        let counts: Vec<usize> = (0..BASE_SYMBOLS).map(segs).collect();
        assert_eq!(counts, [4, 1, 3, 12, 8, 12, 16, 4]);
        let doubled: Vec<usize> = (BASE_SYMBOLS..2 * BASE_SYMBOLS).map(segs).collect();
        assert_eq!(doubled, [8, 2, 6, 24, 16, 24, 32, 8]);
        // the reference's mark 10 (two triangles): outer apex at (0, -0.508), inner at (0, -0.3048) mm
        let mut v = Vec::new();
        let aps = SymbolApertures {
            line: 10,
            circles: vec![11, 12],
        };
        push_symbol(&mut v, &aps, 10, DEFAULT_HALF, Pt::new(0, 0));
        let pts: Vec<Pt> = v
            .iter()
            .filter_map(|p| match p {
                Prim::Line { a, .. } => Some(*a),
                _ => None,
            })
            .collect();
        assert!(pts.contains(&Pt::new(-508_000, 508_000)));
        assert!(pts.contains(&Pt::new(-304_800, 304_800)));
        // circle mark 9: two full circles, r 0.508 / 0.3048 with their own strokes
        let mut v = Vec::new();
        push_symbol(&mut v, &aps, 9, DEFAULT_HALF, Pt::new(0, 0));
        assert!(
            matches!(v[0], Prim::Arc { ap: 11, start, end, .. } if start == end && start.x == 508_000)
        );
        assert!(matches!(v[1], Prim::Arc { ap: 12, start, .. } if start.x == 304_800));
        let mut t = ApertureTable::default();
        let a = SymbolApertures::new(&mut t, DEFAULT_HALF, 1);
        assert_ne!(a.line, a.circles[0]);
        assert_ne!(a.circles[0], a.circles[1]);
    }

    #[test]
    fn marks_from_the_board_and_next_free() {
        let mut bb = tr_model::BoardBuilder::from_board(crate::synth::synth_board(7, 6, 4000));
        let sets = drill_sets(bb.board());
        let ((d, _), _) = sets[0].tools.first().unwrap();
        bb.drill_symbols(tr_model::DrillSymbols {
            size: 0,
            marks: vec![tr_model::DrillMark {
                size: *d * tr_model::units::UNITS_PER_NM,
                length: 0,
                plated: !matches!(sets[0].span, Span::Npth),
                mark: 0,
            }],
        });
        let b = bb.build();
        let img = drill_map_image(&b);
        assert!(img.comments[0].starts_with("Drillmap symbol 0 square"));
        // the other tools take marks 1, 2, … (0 is the board's)
        assert!(img
            .comments
            .iter()
            .skip(1)
            .all(|c| !c.starts_with("Drillmap symbol 0 ")));
        assert!(img
            .comments
            .iter()
            .any(|c| c.starts_with("Drillmap symbol 1 circle")));
    }

    #[test]
    fn legend_drawn_below_board() {
        let b = crate::synth::synth_board(7, 6, 4000);
        let img = drill_map_image_with_legend(&b);
        let bottom = crate::geom::nm(b.outline().bbox().min.y);
        let tools: usize = drill_sets(&b).iter().map(|s| s.tools.len()).sum();
        let below: Vec<&Prim> = img
            .prims
            .iter()
            .filter(|p| matches!(p, Prim::Line { a, b, .. } if a.y < bottom - LEGEND_GAP + LEGEND_H && b.y < bottom))
            .collect();
        // title + one row per tool, every row has text strokes
        assert!(
            below.len() > 20 * (tools + 1),
            "{} legend strokes",
            below.len()
        );
        let lowest = below
            .iter()
            .map(|p| match p {
                Prim::Line { a, b, .. } => a.y.min(b.y),
                _ => unreachable!(),
            })
            .min()
            .unwrap();
        let rows = (bottom - LEGEND_GAP - lowest) as f64 / (2 * LEGEND_H) as f64;
        assert!(
            rows > tools as f64 * 0.5 && rows < tools as f64 * 1.5 + 2.0,
            "{rows} rows for {tools}"
        );
    }

    #[test]
    fn synth_drill_map() {
        let b = crate::synth::synth_board(7, 6, 4000);
        let img = drill_map_image(&b);
        let tools: usize = drill_sets(&b).iter().map(|s| s.tools.len()).sum();
        // one legend entry per tool, a slot length of its own (the reference gives a slot length its own mark)
        assert!(img.comments.len() >= tools);
        // like the reference: symbols only – nothing outside the hits (no profile, no legend)
        let bb = b.outline().bbox();
        assert!(img.prims.iter().all(|p| match p {
            Prim::Line { a, .. } | Prim::Arc { start: a, .. } =>
                a.y >= crate::geom::nm(bb.min.y) - DEFAULT_HALF,
            _ => true,
        }));
        let mut img = img;
        let g = String::from_utf8(crate::gerber::write_gerber(
            &mut img,
            &b,
            &Default::default(),
        ))
        .unwrap();
        assert!(g.contains("%TF.FileFunction,Drawing*%"));
        assert!(g.contains("G04 Drillmap symbol 0 square size=1.016 mm: d="));
        assert!(g.contains("%TA.AperFunction,NonConductor*%"));
        assert!(g.ends_with("M02*\n"));
    }
}
