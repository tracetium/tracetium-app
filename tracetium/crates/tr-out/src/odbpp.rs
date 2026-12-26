//! ODB++ (v8.1 structure) writer (DESIGN §4).
//!
//! Produces the job tree as a list of `(path, bytes)` files – `matrix/matrix`, `misc/info`, `steps/pcb/stephdr`,
//! `steps/pcb/profile`, `steps/pcb/eda/data` (nets with pin / feature references, packages),
//! `steps/pcb/layers/<layer>/features` for every copper / mask / paste / silk / drill layer,
//! `steps/pcb/layers/comp_+_top|bot/components`, and `symbols/<name>/features` for custom pad shapes – plus a
//! ustar container ([`tar`]) and, with the `tgz` feature, the usual `.tgz`.
//!
//! Geometry comes from the same layer images and drill sets as the Gerber / Excellon files. Units `MM` (coordinates
//! in mm, standard symbol sizes in µm), numbers exact from integer nm. Rotations are clockwise (ODB++ convention),
//! arbitrary angles use orientation 8. Surface islands are written clockwise, holes counter-clockwise.

use std::collections::{BTreeMap, HashMap};

use tr_model::{Board, PadId, Side};

use crate::excellon::{drill_sets, DrillFunc, Hit, Span};
use crate::fmt::push_mm;
use crate::geom::{mdeg, pt, Nm, Pt};
use crate::gerber::{ApFunc, LayerImage, Prim, RVert};
use crate::image::OutLayer;
use crate::ipc2581::{build_packages, entry_extent, std_entry, Dict, StdEntry};

/// One ODB++ layer of the job.
#[derive(Clone, Debug)]
pub struct OdbLayer {
    pub name: String,
    /// Matrix `TYPE`.
    pub kind: &'static str,
    pub source: OdbSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OdbSource {
    Image(OutLayer),
    Drill(Span),
    Components(Side),
    /// Dielectric of the stack-up: index into `Stackup::entries` (empty feature file, matrix row only).
    Dielectric(usize),
    /// The milling lines of a board with cut-outs ([`crate::odbpp_rout`]).
    Rout,
}

/// Copper layer name: `top`, `l2` … `bottom` (IPC-2581 layer names; ODB++ uses [`odb_copper_name`]).
pub fn copper_name(i: u8, n: u8) -> String {
    if i == 0 {
        "top".into()
    } else if i + 1 == n {
        "bottom".into()
    } else {
        format!("l{}", i + 1)
    }
}

/// ODB++ layer (directory) name like RefEDA's own export (oracle R20261103T2107): the layer's display name in lower
/// case, every character other than `a-z 0-9 _ + - .` → `_` (`Top Layer 1` → `top_layer_1`, `Top Overlay` →
/// `top_overlay`); the matrix carries it in upper case.
pub fn odb_layer_name(display: &str) -> String {
    let s: String = display
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "layer".into()
    } else {
        s
    }
}

/// ODB++ name of copper layer `i` = its stack-up name (see [`odb_layer_name`]).
pub fn odb_copper_name(board: &Board, i: u8) -> String {
    odb_layer_name(&board.stackup().layer_name(tr_model::Layer::Copper(i)))
}

/// Drill layer name like RefEDA's: `drill_plated_<end copper>-<start copper>` / `drill_non-plated_…` (through
/// drills seen in the oracle: `drill_plated_bottom_layer-top_layer_1`; blind / buried spans follow the same pattern –
/// UNPROVEN, no RefEDA export with blind vias yet).
fn drill_name(board: &Board, s: Span) -> String {
    let n = board.copper_count();
    let (a, b) = s.layers(n);
    let kind = if s == Span::Npth {
        "non-plated"
    } else {
        "plated"
    };
    format!(
        "drill_{kind}_{}-{}",
        odb_copper_name(board, b - 1),
        odb_copper_name(board, a - 1)
    )
}

/// Layers in matrix order like RefEDA's own export: top components, paste, silk, mask, copper with the stack-up
/// dielectrics between, mask, silk, paste (bottom), drills (unplated first), bottom components.
/// True when `side` carries at least one component that is written to its component layer – one with package pins
/// (pads with copper), the same filter as the `components` file (RefEDA leaves pad-less parts out).
pub fn side_has_components(board: &Board, side: Side) -> bool {
    let mut scratch = Dict::default();
    board
        .components()
        .iter()
        .any(|c| c.side == side && !crate::ipc2581::package_pins(board, c, &mut scratch).is_empty())
}

pub fn odb_layers(board: &Board) -> Vec<OdbLayer> {
    use tr_model::Layer;
    let n = board.copper_count();
    let st = board.stackup();
    let mut v = Vec::new();
    let named = |l: Layer| odb_layer_name(&st.layer_name(l));
    let side = |s: Side, v: &mut Vec<OdbLayer>, top: bool| {
        let mut l = vec![
            OdbLayer {
                name: named(Layer::Paste(s)),
                kind: "SOLDER_PASTE",
                source: OdbSource::Image(OutLayer::Paste(s)),
            },
            OdbLayer {
                name: named(Layer::Overlay(s)),
                kind: "SILK_SCREEN",
                source: OdbSource::Image(OutLayer::Silk(s)),
            },
            OdbLayer {
                name: named(Layer::SolderMask(s)),
                kind: "SOLDER_MASK",
                source: OdbSource::Image(OutLayer::Mask(s)),
            },
        ];
        if !top {
            l.reverse();
        }
        v.extend(l);
    };
    if side_has_components(board, Side::Top) {
        v.push(OdbLayer {
            name: "comp_+_top".into(),
            kind: "COMPONENT",
            source: OdbSource::Components(Side::Top),
        });
    }
    side(Side::Top, &mut v, true);
    let copper = |i: u8| OdbLayer {
        name: odb_copper_name(board, i),
        kind: match st.copper_kind(i) {
            Some(tr_model::CopperKind::Plane) => "POWER_GROUND",
            _ => "SIGNAL",
        },
        source: OdbSource::Image(OutLayer::Copper(i)),
    };
    // copper in stack order with the dielectrics between (only those between two copper layers); a stack without
    // entries for every copper layer falls back to the plain copper list
    let stack_cu = st
        .entries
        .iter()
        .filter(|e| matches!(e, tr_model::StackEntry::Copper { .. }))
        .count();
    if stack_cu == n as usize && n > 0 {
        let mut seen = 0u8;
        for (k, e) in st.entries.iter().enumerate() {
            match e {
                tr_model::StackEntry::Copper { index, .. } => {
                    v.push(copper(*index));
                    seen += 1;
                }
                tr_model::StackEntry::Dielectric { name, .. } if seen > 0 && seen < n => {
                    v.push(OdbLayer {
                        name: odb_layer_name(name),
                        kind: "DIELECTRIC",
                        source: OdbSource::Dielectric(k),
                    });
                }
                _ => {}
            }
        }
    } else {
        for i in 0..n {
            v.push(copper(i));
        }
    }
    side(Side::Bottom, &mut v, false);
    let mut ds: Vec<Span> = drill_sets(board).iter().map(|d| d.span).collect();
    ds.sort_by_key(|s| *s != Span::Npth);
    for s in ds {
        v.push(OdbLayer {
            name: drill_name(board, s),
            kind: "DRILL",
            source: OdbSource::Drill(s),
        });
    }
    // RefEDA's own ODB++ export leaves out the component layer of a side without components (oracle: top-only
    // board → no comp_+_bot in the matrix nor the step)
    if side_has_components(board, Side::Bottom) {
        v.push(OdbLayer {
            name: "comp_+_bot".into(),
            kind: "COMPONENT",
            source: OdbSource::Components(Side::Bottom),
        });
    }
    if !crate::regions::board_profile(board).cutouts.is_empty() {
        v.push(OdbLayer {
            name: crate::odbpp_rout::NAME.into(),
            kind: "ROUT",
            source: OdbSource::Rout,
        });
    }
    // layer names must be unique (two stack entries may share a display name)
    let mut used = std::collections::HashSet::new();
    for l in &mut v {
        let base = l.name.clone();
        let mut k = 1;
        while !used.insert(l.name.clone()) {
            l.name = format!("{base}_{k}");
            k += 1;
        }
    }
    v
}

// ---------------------------------------------------------------- number / text helpers

fn mm(out: &mut Vec<u8>, v: Nm) {
    out.push(b' ');
    push_mm(out, v);
}

/// nm → µm text (symbol sizes), exact.
fn um(v: Nm) -> String {
    let mut b = Vec::new();
    push_mm(&mut b, v * 1000);
    String::from_utf8(b).unwrap()
}

/// Millidegrees CCW → decimal degrees CW.
fn cw_deg(mdeg_ccw: i32) -> String {
    let cw = (360_000 - mdeg_ccw.rem_euclid(360_000)) % 360_000;
    let mut b = Vec::new();
    push_mm(&mut b, cw as i64 * 1000);
    String::from_utf8(b).unwrap()
}

/// Pin name like RefEDA writes it (oracle R20261103T2107): the k-th pin without a name of a package /
/// component is `empty-k` (k from 1, in pin order); any other name as [`odb_token`].
fn pin_token(name: &str, unnamed: &mut usize) -> String {
    if name.trim().is_empty() {
        *unnamed += 1;
        format!("empty-{unnamed}")
    } else {
        odb_token(name)
    }
}

/// ODB++ `PRP` property name the way RefEDA's export writes a component parameter name (oracle R20261103T2107, 2568
/// spaces / 50 commas / 33 percent signs → `_`; `()-./@°` kept). Other replacements (`;`, `'`, `=`) UNPROVEN – kept
/// safe for the line format.
pub fn prp_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() || matches!(c, ',' | '%' | ';' | '\'') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if t.is_empty() {
        "_".into()
    } else {
        t
    }
}

/// Windows-1252 bytes of `s` (RefEDA's ODB++ text is single-byte: `155°C` → `155 0xB0 C`); a char with no
/// Windows-1252 form becomes `?` (RefEDA's form for those UNPROVEN).
pub fn cp1252_bytes(s: &str) -> Vec<u8> {
    const HI: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    s.chars()
        .map(|c| {
            let u = c as u32;
            if u < 0x80 || (0xA0..=0xFF).contains(&u) {
                u as u8
            } else {
                HI.iter()
                    .position(|&h| h as u32 == u)
                    .map_or(b'?', |i| 0x80 + i as u8)
            }
        })
        .collect()
}

/// RefEDA's package order in ODB++ `eda/data` (oracle R20261103T2107, 41 packages): case-insensitive, `-` and `'`
/// skipped (`SOD323_Nexperia` < `SOD-323-2_by_Nexperia`, `PTC_2920` < `P-TC2030`), other symbols before digits before
/// letters, digits one by one (`1881448…` < `26-01…`); ties by the plain name.
pub fn refeda_pkg_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| -> Vec<(u8, char)> {
        s.chars()
            .filter(|c| *c != '-' && *c != '\'')
            .map(|c| {
                let l = c.to_lowercase().next().unwrap_or(c);
                let class = if l.is_ascii_digit() {
                    1
                } else if l.is_alphabetic() {
                    2
                } else {
                    0
                };
                (class, l)
            })
            .collect()
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// Net order of RefEDA's ODB++ export: characters compared case-insensitively, runs of ASCII digits by their value
/// (one corpus board, 91 nets – ties / leading zeros UNPROVEN; a full tie falls back to plain string order).
pub fn refeda_net_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (i0, j0) = (i, j);
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let num = |v: &[char]| {
                let t: String = v.iter().skip_while(|c| **c == '0').collect();
                (t.len(), t)
            };
            match num(&x[i0..i]).cmp(&num(&y[j0..j])) {
                Ordering::Equal => continue,
                o => return o,
            }
        }
        let (p, q) = (x[i].to_lowercase().next(), y[j].to_lowercase().next());
        if p != q {
            return p.cmp(&q);
        }
        i += 1;
        j += 1;
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

/// ODB++ names: no white space, no `;` (record separator); empty → `_`.
pub fn odb_token(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_whitespace() || c == ';' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if t.is_empty() {
        "_".into()
    } else {
        t
    }
}

/// The part name of a `CMP` record: the comment, `empty_part_name` when there is none (measured in RefEDA 26).
fn part_name(comment: &str) -> String {
    if comment.is_empty() {
        "empty_part_name".into()
    } else {
        odb_token(comment)
    }
}

// ---------------------------------------------------------------- contours

/// Signed doubled area of a region contour, arcs included (positive = counter-clockwise).
pub fn signed_area2(v: &[RVert]) -> f64 {
    let n = v.len();
    let mut a = 0.0;
    for i in 0..n {
        let (p, q) = (v[i].p, v[(i + 1) % n].p);
        a += p.x as f64 * q.y as f64 - q.x as f64 * p.y as f64;
        if let Some((c, ccw)) = v[i].arc {
            let (sx, sy) = ((p.x - c.x) as f64, (p.y - c.y) as f64);
            let (ex, ey) = ((q.x - c.x) as f64, (q.y - c.y) as f64);
            let r2 = sx * sx + sy * sy;
            let mut th = (sx * ey - sy * ex).atan2(sx * ex + sy * ey); // (-π, π]
            if ccw {
                if th <= 0.0 {
                    th += std::f64::consts::TAU;
                }
            } else if th >= 0.0 {
                th -= std::f64::consts::TAU;
            }
            // Circular segment between chord and arc (signed with the sweep), doubled.
            a += r2 * (th - th.sin());
        }
    }
    a
}

/// Reverse a contour's direction (arcs move to the preceding vertex and flip direction).
pub fn reverse_rverts(v: &[RVert]) -> Vec<RVert> {
    let n = v.len();
    (0..n)
        .map(|j| RVert {
            p: v[(n - j) % n].p,
            arc: v[(2 * n - j - 1) % n].arc.map(|(c, ccw)| (c, !ccw)),
        })
        .collect()
}

/// `OB … OE` with the requested orientation (island = clockwise, hole = counter-clockwise).
/// `o` is subtracted from every vertex (board origin for board-space contours, [`Pt::default`] for local ones).
fn poly_record(out: &mut Vec<u8>, v: &[RVert], island: bool, o: Pt) {
    if v.is_empty() {
        return;
    }
    let ccw = signed_area2(v) > 0.0;
    let owned;
    let v = if ccw == island {
        owned = reverse_rverts(v);
        &owned[..]
    } else {
        v
    };
    out.extend_from_slice(b"OB");
    mm(out, v[0].p.x - o.x);
    mm(out, v[0].p.y - o.y);
    out.extend_from_slice(if island { b" I\n" } else { b" H\n" });
    for i in 0..v.len() {
        let q = v[(i + 1) % v.len()].p;
        match v[i].arc {
            None => {
                out.extend_from_slice(b"OS");
                mm(out, q.x - o.x);
                mm(out, q.y - o.y);
            }
            Some((c, ccw)) => {
                out.extend_from_slice(b"OC");
                mm(out, q.x - o.x);
                mm(out, q.y - o.y);
                mm(out, c.x - o.x);
                mm(out, c.y - o.y);
                out.extend_from_slice(if ccw { b" N" } else { b" Y" });
            }
        }
        out.push(b'\n');
    }
    out.extend_from_slice(b"OE\n");
}

// ---------------------------------------------------------------- symbols

#[derive(Default)]
struct Symbols {
    /// Symbol name → index in this file's table.
    names: Vec<String>,
    index: HashMap<String, usize>,
}

impl Symbols {
    fn id(&mut self, name: String) -> usize {
        let n = self.names.len();
        *self.index.entry(name).or_insert_with_key(|k| {
            self.names.push(k.clone());
            n
        })
    }
}

/// Job-wide user symbols (custom pad outlines).
#[derive(Default)]
struct UserSymbols {
    list: Vec<Vec<Vec<Pt>>>,
    map: HashMap<Vec<Vec<Pt>>, usize>,
}

impl UserSymbols {
    fn name(&mut self, c: &[Vec<Pt>]) -> String {
        let n = self.list.len();
        let k = *self.map.entry(c.to_vec()).or_insert_with(|| {
            self.list.push(c.to_vec());
            n
        });
        format!("tr_sym_{}", k + 1)
    }
}

/// Pads with a rounded-rectangle shape of 100 % corner radius on any copper layer.
fn full_round_pads(board: &Board) -> std::collections::HashSet<PadId> {
    use tr_model::{PadShape, PadShapeKind};
    let n = board.copper_count();
    board
        .pads()
        .iter()
        .filter(|p| {
            (0..n).any(|i| {
                matches!(
                    p.shape_on(i, n),
                    Some(PadShape::Simple {
                        kind: PadShapeKind::RoundedRect { radius_pct },
                        ..
                    }) if *radius_pct >= 100
                )
            })
        })
        .map(|p| p.id)
        .collect()
}

/// nm length → RefEDA 1e-4 mil units (2.54 nm, nearest) → nearest whole µm (half away from zero), as nm.
fn refeda_units(v: Nm) -> i64 {
    tr_model::units::to_refeda(v * tr_model::units::UNITS_PER_NM)
}
fn refeda_um(v: Nm) -> Nm {
    let u = refeda_units(v) as i128 * 254; // 10 pm
    let q = (u.abs() + 50_000) / 100_000; // whole µm, half away from zero
    (q as i64 * u.signum() as i64) * 1000
}

fn symbol_name(e: &StdEntry, user: &mut UserSymbols) -> String {
    match e {
        StdEntry::Circle(d) => format!("r{}", um(*d)),
        StdEntry::RectCenter(w, h) if w == h => format!("s{}", um(*w)),
        StdEntry::RectCenter(w, h) => format!("rect{}x{}", um(*w), um(*h)),
        StdEntry::Oval(w, h) if w == h => format!("r{}", um(*w)),
        StdEntry::Oval(w, h) => format!("oval{}x{}", um(*w), um(*h)),
        // RefEDA's own ODB++ export: the radius (integer 1e-4 mil units, see `pads::pad_geom`) rounded to the nearest
        // whole µm (oracle: 11 pads, e.g. 191 929 u = 487.4997 µm → xr487, 113 189 u = 287.5001 µm → xr288); the
        // symbol is defined by its name, so the geometry follows it
        StdEntry::RectRound(w, h, r) => {
            format!("rect{}x{}xr{}", um(*w), um(*h), um(refeda_um(*r)))
        }
        StdEntry::Contour(c) => user.name(c),
        StdEntry::Donut(o, i) => format!("donut_r{}x{}", um(*o), um(*i)),
    }
}

// ---------------------------------------------------------------- features

const ATTR_SMD: usize = 0;
const ATTR_PAD_USAGE: usize = 1;
const ATTR_DRILL: usize = 2;
const ATTR_HEADER: &str = "#\n#Feature attribute names\n#\n@0 .smd\n@1 .pad_usage\n@2 .drill\n";

/// Per written feature: (net, pad) – for eda/data.
struct FeatInfo {
    net: Option<tr_model::NetId>,
    pad: Option<PadId>,
    /// Via pad flash position (groups the via's pads across layers into one `SNT VIA`).
    via: Option<crate::geom::Pt>,
    /// Surface (copper region / pour) – its own `SNT PLN` like RefEDA's export.
    surface: bool,
    /// Position of a pad flash (also a fill flashed as a pad) – groups a free pad's features into one `SNT VIA`.
    flash: Option<crate::geom::Pt>,
}

fn write_header(out: &mut Vec<u8>, syms: &Symbols) {
    out.extend_from_slice(b"UNITS=MM\n#\n#Feature symbol names\n#\n");
    for (i, s) in syms.names.iter().enumerate() {
        out.extend_from_slice(format!("${i} {s}\n").as_bytes());
    }
    out.extend_from_slice(ATTR_HEADER.as_bytes());
    out.extend_from_slice(b"#\n#Layer features\n#\n");
}

/// Copper surfaces of one copper layer written like RefEDA's own ODB++ export (oracle R20261103T2107): the poured
/// polygons and copper regions of a net form ONE surface per net + layer – their union, all islands first, then all
/// holes (straight edges, arcs flattened at [`crate::pads::ARC_TOL`]) – 141 `SNT PLN` on the oracle board (fills stay
/// one feature each). The layer image holds one region per fill island / region piece (Gerber needs single
/// contours); they are recognised by their exact vertices and replaced by the net's surface at the first of them.
/// Region vertices of one contour.
type Ring = Vec<RVert>;
/// Image regions indexed by (first vertex, vertex count) → [(region vertices, value)].
type RegionIndex<T> = HashMap<(Pt, usize), Vec<(Ring, T)>>;
/// Union input of one net: (image regions it replaces, contours as float points).
type NetUnion = (Vec<Ring>, Vec<Vec<[f64; 2]>>);

#[derive(Default)]
pub(crate) struct PourSurfaces {
    /// (first vertex, vertex count) → [(region vertices, surface number)]
    pub(crate) by_region: RegionIndex<usize>,
    /// Every connected piece of every net surface: (surface number, net, outer contour, its holes) – the Gerber
    /// writer uses the same per-net union (RefEDA's copper files, R20261105T0508).
    pub(crate) shapes: Vec<(usize, tr_model::NetId, Ring, Vec<Ring>)>,
    /// surface number → (islands, holes)
    surfaces: Vec<(Vec<Ring>, Vec<Ring>)>,
    /// Fills at 0 / 90 / 180 / 270°: RefEDA flashes them (`P` with a `rect<w>x<h>` symbol at the centre, their own
    /// `SNT PLN`) – (first vertex, vertex count) → [(region vertices, centre, width, height)]
    fills: RegionIndex<(Pt, Nm, Nm)>,
}

impl PourSurfaces {
    /// The net surfaces of a copper layer without the copper regions in `skip` (custom pad shapes – flashed as an
    /// outline macro in Gerber and a user symbol in ODB++, [`crate::image::custom_pad_regions`]).
    pub(crate) fn of_layer_excluding(
        board: &Board,
        copper: u8,
        skip: &std::collections::HashSet<tr_model::RegionId>,
    ) -> PourSurfaces {
        use i_overlay::core::fill_rule::FillRule;
        use i_overlay::float::simplify::SimplifyShape;
        let layer = tr_model::Layer::Copper(copper);
        // net → (image regions it replaces, union input contours)
        let mut by_net: BTreeMap<tr_model::NetId, NetUnion> = BTreeMap::new();
        let flat = |c: &tr_model::Contour, outer: bool| -> Vec<[f64; 2]> {
            let mut v: Vec<[f64; 2]> = c
                .flatten(crate::pads::ARC_TOL)
                .into_iter()
                .map(|p| {
                    let q = pt(p);
                    [q.x as f64, q.y as f64]
                })
                .collect();
            let n = v.len();
            let a: f64 = (0..n)
                .map(|i| v[i][0] * v[(i + 1) % n][1] - v[(i + 1) % n][0] * v[i][1])
                .sum();
            // non-zero union: outer counter-clockwise, holes clockwise
            if (a > 0.0) != outer {
                v.reverse();
            }
            v
        };
        let mut add = |net, pieces: Vec<Vec<RVert>>, sh: &tr_model::Shape| {
            let e = by_net.entry(net).or_default();
            e.0.extend(pieces);
            e.1.push(flat(&sh.outer, true));
            e.1.extend(sh.holes.iter().map(|h| flat(h, false)));
        };
        for poly in board.polygons().iter().filter(|p| p.layer == layer) {
            let (Some(net), Some(shapes)) = (poly.net, poly.fill.as_ref()) else {
                continue;
            };
            for sh in shapes {
                add(net, vec![crate::image::shape_region(sh)], sh);
            }
        }
        for r in board.regions().iter().filter(|r| {
            r.layer == layer
                && r.kind == tr_model::RegionKind::Copper
                && !r.flags.keepout
                && !skip.contains(&r.id)
        }) {
            let Some(net) = r.net else { continue };
            add(net, crate::regions::region_contours(&r.shape).0, &r.shape);
        }
        let mut ps = PourSurfaces::fills_on(board, layer);
        for (net, (pieces, contours)) in by_net {
            let k = ps.surfaces.len();
            for r in pieces {
                if let Some(f) = r.first() {
                    ps.by_region.entry((f.p, r.len())).or_default().push((r, k));
                }
            }
            let to_rv = |c: &Vec<[f64; 2]>| -> Vec<RVert> {
                let mut v: Vec<Pt> = c
                    .iter()
                    .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
                    .collect();
                v.dedup();
                while v.len() > 1 && v.first() == v.last() {
                    v.pop();
                }
                v.into_iter().map(RVert::line).collect()
            };
            let (mut islands, mut holes) = (Vec::new(), Vec::new());
            for sh in contours.simplify_shape(FillRule::NonZero) {
                let (mut outer, mut own): (Option<Ring>, Vec<Ring>) = (None, Vec::new());
                for (i, c) in sh.iter().enumerate() {
                    let v = to_rv(c);
                    if v.len() < 3 {
                        continue;
                    }
                    if i == 0 {
                        islands.push(v.clone());
                        outer = Some(v);
                    } else {
                        holes.push(v.clone());
                        own.push(v);
                    }
                }
                if let Some(o) = outer {
                    ps.shapes.push((k, net, o, own));
                }
            }
            ps.surfaces.push((islands, holes));
        }
        ps
    }

    /// Only the fill flashes of a layer (index of its 0 / 90 / 180 / 270° fills) – also used for the paste and
    /// solder-mask layers: RefEDA's own ODB++ export flashes a fill on a paste layer as `rect<w>x<h>` at its centre
    /// like on copper (oracle R20261103T2107: the paste windows of one footprint).
    fn fills_on(board: &Board, layer: tr_model::Layer) -> PourSurfaces {
        let mut ps = PourSurfaces::default();
        for fl in board
            .fills()
            .iter()
            .filter(|f| f.layer == layer && !f.flags.keepout)
        {
            let q = (fl.rotation.rem_euclid(360.0) / 90.0).round();
            if (fl.rotation.rem_euclid(360.0) - q * 90.0).abs() > 1e-6 {
                continue; // arbitrary angle: stays a surface
            }
            let (a, b) = (pt(fl.corner1), pt(fl.corner2));
            let (mut w, mut h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
            if w == 0 || h == 0 {
                continue;
            }
            if q as i64 % 2 == 1 {
                std::mem::swap(&mut w, &mut h);
            }
            let c = tr_model::Shape::new(fl.contour());
            let centre = pt(tr_model::Rect::new(fl.corner1, fl.corner2).center());
            for r in crate::regions::region_contours(&c).0 {
                if let Some(f) = r.first() {
                    ps.fills
                        .entry((f.p, r.len()))
                        .or_default()
                        .push((r, (centre, w, h)));
                }
            }
        }
        ps
    }

    fn fill_of(&self, pts: &[RVert]) -> Option<(Pt, Nm, Nm)> {
        let f = pts.first()?;
        self.fills
            .get(&(f.p, pts.len()))?
            .iter()
            .find(|(r, _)| r[..] == pts[..])
            .map(|(_, v)| *v)
    }

    fn polygon_of(&self, pts: &[RVert]) -> Option<usize> {
        let f = pts.first()?;
        self.by_region
            .get(&(f.p, pts.len()))?
            .iter()
            .find(|(r, _)| r[..] == pts[..])
            .map(|(_, k)| *k)
    }
}

/// A copper flash the Gerber image leaves out but RefEDA's ODB++ export writes: the pad of an unplated hole whose
/// copper the hole swallows (oracle R20261103T2107: 12 mounting-hole pads on top, in toeprint subnets of `$NONE$`).
pub(crate) struct ExtraFlash {
    entry: StdEntry,
    rot: i32,
    at: Pt,
    pad: PadId,
}

/// Unplated-hole pads of copper layer `i` without Gerber copper (see [`ExtraFlash`]); zero-size lands are left out,
/// custom (outline) shapes are counted in the second value and left out.
fn npth_flashes(board: &Board, i: u8) -> (Vec<ExtraFlash>, usize) {
    let n = board.copper_count();
    let unused = crate::unused::removed_on_layer(board, i);
    let mut out = Vec::new();
    let mut skipped = 0;
    for p in board.pads().iter() {
        let Some(shape) = p.shape_on(i, n) else {
            continue;
        };
        if unused.contains(&p.id) || !crate::image::npth_without_copper(p, shape) {
            continue;
        }
        let g = crate::pads::pad_geom(shape, p.rotation, 0);
        // a zero-size land (hole only) has no copper: RefEDA writes no pad for it (a reference board: 27 bottom /
        // 25 top unplated holes with a 0 land – RefEDA lists only their mask openings and drill hits)
        if g.ap.is_empty() {
            continue;
        }
        match g.ap {
            crate::pads::PadAp::Std(ap) => {
                let (entry, rot) = std_entry(ap, &[]);
                out.push(ExtraFlash {
                    entry,
                    rot,
                    at: pt(p.position) + g.offset,
                    pad: p.id,
                });
            }
            _ => skipped += 1,
        }
    }
    (out, skipped)
}

/// ODB++ only: the paste opening of a custom-shaped pad whose paste expansion is NOT manual. The shared image (and
/// RefEDA's Gerber X2) takes the footprint's own paste region as that pad's paste, but RefEDA's ODB++ export writes the
/// region AND flashes the pad's shape (grown / eroded by the rule expansion) as a user symbol at the pad position
/// (a reference board top paste: 465 pads incl. one `shape…` pad at the custom pad, 13 surfaces; its Gerber X2 paste:
/// 464 flashes + the same 13 regions). A pad with a manual paste expansion already has its eroded shape in the image
/// (a reference board) and is left alone. The regions carry the pad, so [`layer_features`] flashes them as user symbols.
/// Pads of the parts in `omit` (not fitted) get none.
fn custom_pad_paste(
    img: &mut LayerImage,
    board: &Board,
    s: Side,
    omit: &std::collections::HashSet<tr_model::ComponentId>,
) {
    let n = board.copper_count();
    let li = match s {
        Side::Top => 0,
        Side::Bottom => n.saturating_sub(1),
    };
    let cl = tr_model::Layer::Copper(li);
    let mut custom: HashMap<PadId, Vec<&tr_model::Region>> = HashMap::new();
    for r in board.regions().iter() {
        if let (Some(pid), true) = (r.pad, r.layer == cl) {
            custom.entry(pid).or_default().push(r);
        }
    }
    for p in board.pads().iter() {
        let Some(rs) = custom.get(&p.id) else {
            continue;
        };
        if p.shape_on(li, n).is_none()
            || p.hole.is_some()
            || p.component.is_some_and(|c| omit.contains(&c))
            || matches!(p.paste_mask, tr_model::Expansion::Manual(_))
        {
            continue;
        }
        let Some(grow) =
            crate::expansion::pad_expansion(board, p, crate::expansion::Mask::Paste, s)
        else {
            continue;
        };
        for r in rs {
            let (pieces, _) = crate::regions::region_contours(&r.shape);
            for piece in pieces {
                let c: Vec<Pt> = piece.iter().map(|v| v.p).collect();
                let shapes = match grow.cmp(&0) {
                    std::cmp::Ordering::Equal => vec![vec![c]],
                    std::cmp::Ordering::Greater => {
                        crate::pads::grow_outline(&[c], crate::geom::nm(grow))
                    }
                    std::cmp::Ordering::Less => {
                        crate::pads::shrink_outline(&[c], crate::geom::nm(-grow))
                    }
                };
                for sh in shapes {
                    let Some((outer, holes)) = sh.split_first() else {
                        continue;
                    };
                    let pts = if holes.is_empty() {
                        outer.clone()
                    } else {
                        crate::cutin::cut_in(outer, holes)
                    };
                    img.prims.push(Prim::Region {
                        pts: pts.into_iter().map(RVert::line).collect(),
                        net: None,
                        pad: Some(p.id),
                    });
                }
            }
        }
    }
}

/// Feature class of a copper layer in RefEDA's export order (oracle R20261103T2107, top + bottom layer): all lines
/// (and arcs – none on the oracle's copper, position UNPROVEN), then pads + fill flashes, then surfaces, then vias.
const CLS_LINE: u8 = 0;
const CLS_PAD: u8 = 1;
const CLS_SURFACE: u8 = 2;
const CLS_VIA: u8 = 3;

/// Stroke-font and outlined TrueType texts of an image as surfaces: RefEDA's ODB++ export writes every text of an overlay
/// layer as ONE surface – the union of its strokes with round caps (islands = glyph blobs, holes = counters; oracle
/// a reference board bottom overlay: 14 texts → 14 surfaces, no stroke lines). Returns per text run its range and the union
/// shapes (outer contour first, then holes). A run whose prims are not all lines of one round aperture is skipped.
/// One text run (prim index range) with its union shapes (each: outer contour first, then holes).
type TextSurface = ((usize, usize), Vec<Vec<Vec<Pt>>>);

fn text_surfaces(img: &LayerImage) -> Vec<TextSurface> {
    use i_overlay::mesh::float::stroke::offset::StrokeOffset;
    use i_overlay::mesh::float::style::{LineCap, LineJoin, StrokeStyle};
    let mut out = Vec::new();
    for &(a, b) in &img.text_runs {
        let Some(seg) = img.prims.get(a..b) else {
            continue;
        };
        // inverted TrueType text (image: dark box, clear glyph outlines, dark counters – see image::push_text): ONE
        // surface = the box as island with the glyph outlines as holes + every counter as an island (RefEDA's export)
        if let (
            Some(Prim::Region {
                pts: bx,
                net: None,
                pad: None,
            }),
            Some(Prim::Polarity { dark: false }),
        ) = (seg.first(), seg.get(1))
        {
            let mut first: Vec<Vec<Pt>> = vec![bx.iter().map(|v| v.p).collect()];
            let mut counters: Vec<Vec<Vec<Pt>>> = Vec::new();
            let mut dark = false;
            let mut ok = true;
            for p in &seg[2..] {
                match p {
                    Prim::Polarity { dark: d } => dark = *d,
                    Prim::Region {
                        pts,
                        net: None,
                        pad: None,
                    } if pts.len() >= 3 && pts.iter().all(|v| v.arc.is_none()) => {
                        let c: Vec<Pt> = pts.iter().map(|v| v.p).collect();
                        if dark {
                            counters.push(vec![c]);
                        } else {
                            first.push(c);
                        }
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && dark {
                let mut shapes = vec![first];
                shapes.extend(counters);
                out.push(((a, b), shapes));
            }
            continue;
        }
        // TrueType text drawn from the font's outlines: its glyph regions become ONE surface, like RefEDA's export
        // (oracle refout: one surface per TrueType text on the overlays); the image's cut-in contours are split back
        // into glyph outlines (islands) and counters (holes)
        if !seg.is_empty()
            && seg.iter().all(|p| {
                matches!(p, Prim::Region { net: None, pad: None, pts } if pts.iter().all(|v| v.arc.is_none()))
            })
        {
            let shapes: Vec<Vec<Vec<Pt>>> = seg
                .iter()
                .filter_map(|p| match p {
                    Prim::Region { pts, .. } if pts.len() >= 3 => {
                        // the glyph's cut-in contour back to outline + counters (ODB++ `H` records like RefEDA)
                        let c: Vec<Pt> = pts.iter().map(|v| v.p).collect();
                        Some(crate::cutin::uncut(&c, |p| *p, |_| true))
                    }
                    _ => None,
                })
                .collect();
            if !shapes.is_empty() {
                out.push(((a, b), shapes));
            }
            continue;
        }
        let mut ap0 = None;
        let mut paths: Vec<Vec<[f64; 2]>> = Vec::with_capacity(seg.len());
        let mut ok = !seg.is_empty();
        for p in seg {
            match p {
                Prim::Line {
                    ap,
                    a,
                    b,
                    net: None,
                } if ap0.is_none_or(|x| x == *ap) => {
                    ap0 = Some(*ap);
                    paths.push(vec![[a.x as f64, a.y as f64], [b.x as f64, b.y as f64]]);
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(ap) = ap0.filter(|_| ok) else {
            continue;
        };
        let crate::gerber::ApShape::Circle(w) = img.apertures.list[ap as usize].0 else {
            continue;
        };
        if w <= 0 {
            continue;
        }
        // round caps / joins with a chord error of ~0.5 µm (same tolerance as the pad outlines)
        let r = w as f64 / 2.0;
        let tol = (crate::pads::ARC_TOL / 100) as f64; // nm
        let step = 2.0 * (2.0 * tol / r).sqrt().min(0.5);
        let style = StrokeStyle::new(w as f64)
            .start_cap(LineCap::Round(step))
            .end_cap(LineCap::Round(step))
            .line_join(LineJoin::Round(step));
        let shapes = paths.stroke(style, false);
        let shapes: Vec<Vec<Vec<Pt>>> = shapes
            .into_iter()
            .map(|sh| {
                sh.into_iter()
                    .map(|c| {
                        c.into_iter()
                            .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
                            .collect::<Vec<_>>()
                    })
                    .filter(|c| c.len() >= 3)
                    .collect::<Vec<_>>()
            })
            .filter(|sh: &Vec<Vec<Pt>>| !sh.is_empty())
            .collect();
        if !shapes.is_empty() {
            out.push(((a, b), shapes));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn layer_features(
    img: &LayerImage,
    user: &mut UserSymbols,
    pours: &PourSurfaces,
    extra: &[ExtraFlash],
    unconnected: &std::collections::HashSet<(Pt, bool)>,
    o: Pt,
    full_round: &std::collections::HashSet<PadId>,
    pad_at: &HashMap<PadId, Pt>,
) -> (Vec<u8>, Vec<FeatInfo>) {
    let mut pour_done = vec![false; pours.surfaces.len()];
    let mut syms = Symbols::default();
    let mut body = Vec::with_capacity(img.prims.len() * 48);
    let mut info = Vec::with_capacity(img.prims.len());
    // per feature: (class, sort key, byte range in `body`) – copper layers are re-ordered like RefEDA's export
    let mut order: Vec<(u8, [Nm; 4], usize, usize)> = Vec::with_capacity(img.prims.len());
    let mut start = 0usize;
    let mut last_info = 0usize;
    macro_rules! mark {
        ($cls:expr, $key:expr) => {
            if info.len() > last_info {
                order.push(($cls, $key, start, body.len()));
                last_info = info.len();
            }
            start = body.len();
        };
    }
    let ap_sym = |ap: u32, syms: &mut Symbols, user: &mut UserSymbols| -> (usize, i32) {
        let (e, rot) = std_entry(img.apertures.list[ap as usize].0, &img.apertures.outlines);
        (syms.id(symbol_name(&e, user)), rot)
    };
    // a flash of a 100 % rounded-rectangle pad: the shared aperture normalisation made it an oval, RefEDA's own
    // ODB++ export keeps `rect<w>x<h>xr<min/2>` (oracle: 1100x1350 → rect1100x1350xr550) – same geometry
    let pad_sym = |ap: u32, pad: Option<PadId>, syms: &mut Symbols, user: &mut UserSymbols| {
        let (e, rot) = std_entry(img.apertures.list[ap as usize].0, &img.apertures.outlines);
        let e = match e {
            StdEntry::Oval(w, h) if w != h && pad.is_some_and(|p| full_round.contains(&p)) => {
                // radius = round(min / 2) half to even in RefEDA units (oracle: 520x720 → 102 362 u → xr260)
                let r_u = crate::pads::div_half_even(refeda_units(w.min(h)) as i128, 2) as i64;
                StdEntry::RectRound(
                    w,
                    h,
                    tr_model::units::from_refeda(r_u) / tr_model::units::UNITS_PER_NM,
                )
            }
            e => e,
        };
        (syms.id(symbol_name(&e, user)), rot)
    };
    let mut pol = "P";
    // stroke-font texts: one surface per text (below), their stroke lines left out here – overlays and copper alike
    // (oracle refout: copper texts are surfaces in RefEDA's export too, e.g. 6 strokes → 1 surface)
    let texts = if img.negative {
        Vec::new()
    } else {
        text_surfaces(img)
    };
    let in_text: std::collections::HashSet<usize> =
        texts.iter().flat_map(|t| t.0 .0..t.0 .1).collect();
    let kept: Vec<Prim>;
    let base: &[Prim] = if in_text.is_empty() {
        &img.prims
    } else {
        kept = img
            .prims
            .iter()
            .enumerate()
            .filter(|(i, _)| !in_text.contains(i))
            .map(|(_, p)| p.clone())
            .collect();
        &kept
    };
    let prims = crate::image::merge_full_circles(base);
    for p in prims.iter() {
        match p {
            Prim::Polarity { dark } => pol = if *dark { "P" } else { "N" },
            Prim::Flash { ap, at, net, pad } => {
                if !unconnected.is_empty() {
                    let f = img.apertures.list[*ap as usize].1;
                    let is_via = f == ApFunc::ViaPad;
                    if (is_via || f == ApFunc::ComponentPad) && unconnected.contains(&(*at, is_via))
                    {
                        continue; // RefEDA's ODB++ drops unconnected inner lands (see odb_unconnected_on_layer)
                    }
                }
                let (s, rot) = pad_sym(*ap, *pad, &mut syms, user);
                body.push(b'P');
                mm(&mut body, at.x - o.x);
                mm(&mut body, at.y - o.y);
                body.extend_from_slice(format!(" {s} {pol} 0").as_bytes());
                if rot == 0 {
                    body.extend_from_slice(b" 0");
                } else {
                    body.extend_from_slice(format!(" 8 {}", cw_deg(rot)).as_bytes());
                }
                if img.copper {
                    match img.apertures.list[*ap as usize].1 {
                        ApFunc::SmdPad => body.extend_from_slice(
                            format!(";{ATTR_SMD},{ATTR_PAD_USAGE}=0").as_bytes(),
                        ),
                        ApFunc::ComponentPad => {
                            body.extend_from_slice(format!(";{ATTR_PAD_USAGE}=0").as_bytes())
                        }
                        ApFunc::ViaPad => {
                            body.extend_from_slice(format!(";{ATTR_PAD_USAGE}=1").as_bytes())
                        }
                        _ => {}
                    }
                }
                body.push(b'\n');
                let via = (img.copper && img.apertures.list[*ap as usize].1 == ApFunc::ViaPad)
                    .then_some(*at);
                info.push(FeatInfo {
                    net: *net,
                    pad: *pad,
                    via,
                    surface: false,
                    flash: Some(*at),
                });
                let cls = if via.is_some() { CLS_VIA } else { CLS_PAD };
                mark!(cls, [at.x, at.y, 0, 0]);
            }
            Prim::Line { ap, a, b, net } => {
                let (s, _) = ap_sym(*ap, &mut syms, user);
                // RefEDA writes a copper line from its lexicographically smaller end (x, then y)
                let (a, b) = if img.copper && (b.x, b.y) < (a.x, a.y) {
                    (b, a)
                } else {
                    (a, b)
                };
                body.push(b'L');
                for v in [a.x - o.x, a.y - o.y, b.x - o.x, b.y - o.y] {
                    mm(&mut body, v);
                }
                body.extend_from_slice(format!(" {s} {pol} 0\n").as_bytes());
                info.push(FeatInfo {
                    net: *net,
                    pad: None,
                    via: None,
                    surface: false,
                    flash: None,
                });
                mark!(CLS_LINE, [a.x, a.y, b.x, b.y]);
            }
            Prim::Arc {
                ap,
                start,
                end,
                center,
                ccw,
                net,
            } => {
                let (s, _) = ap_sym(*ap, &mut syms, user);
                body.push(b'A');
                for v in [
                    start.x - o.x,
                    start.y - o.y,
                    end.x - o.x,
                    end.y - o.y,
                    center.x - o.x,
                    center.y - o.y,
                ] {
                    mm(&mut body, v);
                }
                body.extend_from_slice(
                    format!(" {s} {pol} 0 {}\n", if *ccw { "N" } else { "Y" }).as_bytes(),
                );
                info.push(FeatInfo {
                    net: *net,
                    pad: None,
                    via: None,
                    surface: false,
                    flash: None,
                });
                let (lo, hi) = if (end.x, end.y) < (start.x, start.y) {
                    (end, start)
                } else {
                    (start, end)
                };
                mark!(CLS_LINE, [lo.x, lo.y, hi.x, hi.y]);
            }
            Prim::Region { pts, net, pad } => {
                // the solder-mask / paste opening of a custom-shaped pad: RefEDA's ODB++ export flashes a USER symbol
                // (the opening around the pad's position) instead of writing a surface (a reference board
                // top paste / top solder: one `shape…` symbol pad each; its name is RefEDA's own hash – ours tr_sym_N)
                if let (false, Some(pid)) = (img.copper, pad) {
                    if let Some(&at) = pad_at.get(pid) {
                        let c: Vec<Pt> = pts.iter().map(|v| v.p - at).collect();
                        let s = syms.id(user.name(&[c]));
                        body.push(b'P');
                        mm(&mut body, at.x - o.x);
                        mm(&mut body, at.y - o.y);
                        body.extend_from_slice(format!(" {s} {pol} 0 0\n").as_bytes());
                        info.push(FeatInfo {
                            net: *net,
                            pad: Some(*pid),
                            via: None,
                            surface: false,
                            flash: None,
                        });
                        mark!(CLS_PAD, [at.x, at.y, 0, 0]);
                        continue;
                    }
                }
                if let Some((c, w, h)) = pours.fill_of(pts) {
                    let sym = syms.id(symbol_name(&StdEntry::RectCenter(w, h), user));
                    body.push(b'P');
                    mm(&mut body, c.x - o.x);
                    mm(&mut body, c.y - o.y);
                    body.extend_from_slice(format!(" {sym} {pol} 0 0\n").as_bytes());
                    info.push(FeatInfo {
                        net: *net,
                        pad: None,
                        via: None,
                        surface: true,
                        flash: Some(c),
                    });
                    mark!(CLS_PAD, [c.x, c.y, 0, 0]);
                    continue;
                }
                let pour = pours.polygon_of(pts);
                if let Some(k) = pour {
                    if std::mem::replace(&mut pour_done[k], true) {
                        continue; // another island of a pour already written as part of its surface
                    }
                }
                body.extend_from_slice(format!("S {pol} 0\n").as_bytes());
                match pour {
                    Some(k) => {
                        let (islands, holes) = &pours.surfaces[k];
                        for v in islands {
                            poly_record(&mut body, v, true, o);
                        }
                        for v in holes {
                            poly_record(&mut body, v, false, o);
                        }
                    }
                    // a region with holes is one cut-in contour in the image: ODB++ carries the holes as `H` contours
                    // (RefEDA's export), so split it back at its bridges
                    None => {
                        for (k, v) in crate::cutin::uncut(pts, |v| v.p, |v| v.arc.is_none())
                            .iter()
                            .enumerate()
                        {
                            poly_record(&mut body, v, k == 0, o);
                        }
                    }
                }
                body.extend_from_slice(b"SE\n");
                info.push(FeatInfo {
                    net: *net,
                    pad: None,
                    via: None,
                    surface: true,
                    flash: None,
                });
                // RefEDA sorts surfaces by their first vertex; its vertices come from its own pour geometry, so ours
                // (first vertex of our first island) only approximates that order – UNPROVEN
                let first = match pour {
                    Some(k) => pours.surfaces[k]
                        .0
                        .first()
                        .and_then(|v| v.first())
                        .map(|v| v.p),
                    None => pts.first().map(|v| v.p),
                }
                .unwrap_or_default();
                mark!(CLS_SURFACE, [first.x, first.y, 0, 0]);
            }
        }
        if !matches!(p, Prim::Polarity { .. }) {
            start = body.len();
        }
    }
    for (_, shapes) in &texts {
        let Some(first) = shapes
            .first()
            .and_then(|sh| sh.first())
            .and_then(|c| c.first())
        else {
            continue;
        };
        body.extend_from_slice(b"S P 0\n");
        // every island first, then every hole (RefEDA's order on the oracle overlays, e.g. a reference board top overlay
        // I×10 then H×6)
        for hole in [false, true] {
            for sh in shapes {
                for (k, c) in sh.iter().enumerate() {
                    if (k > 0) == hole {
                        let v: Vec<RVert> = c.iter().map(|p| RVert::line(*p)).collect();
                        poly_record(&mut body, &v, !hole, o);
                    }
                }
            }
        }
        body.extend_from_slice(b"SE\n");
        info.push(FeatInfo {
            net: None,
            pad: None,
            via: None,
            surface: true,
            flash: None,
        });
        mark!(CLS_SURFACE, [first.x, first.y, 0, 0]);
    }
    for e in extra {
        let s = syms.id(symbol_name(&e.entry, user));
        body.push(b'P');
        mm(&mut body, e.at.x - o.x);
        mm(&mut body, e.at.y - o.y);
        body.extend_from_slice(format!(" {s} P 0").as_bytes());
        if e.rot == 0 {
            body.extend_from_slice(b" 0");
        } else {
            body.extend_from_slice(format!(" 8 {}", cw_deg(e.rot)).as_bytes());
        }
        body.extend_from_slice(format!(";{ATTR_PAD_USAGE}=0\n").as_bytes());
        info.push(FeatInfo {
            net: None,
            pad: Some(e.pad),
            via: None,
            surface: false,
            flash: None,
        });
        mark!(CLS_PAD, [e.at.x, e.at.y, 0, 0]);
    }
    let mut out = Vec::with_capacity(body.len() + 64 * syms.names.len() + 256);
    write_header(&mut out, &syms);
    let negative = img
        .prims
        .iter()
        .any(|p| matches!(p, Prim::Polarity { dark: false }));
    if img.copper && !negative && order.len() == info.len() {
        // stable: equal keys keep the image order
        let mut idx: Vec<usize> = (0..order.len()).collect();
        idx.sort_by_key(|&k| (order[k].0, order[k].1));
        let mut new_info = Vec::with_capacity(info.len());
        let mut slots: Vec<Option<FeatInfo>> = info.into_iter().map(Some).collect();
        for &k in &idx {
            let (_, _, a, b) = order[k];
            out.extend_from_slice(&body[a..b]);
            new_info.push(slots[k].take().expect("feature info"));
        }
        (out, new_info)
    } else {
        out.extend_from_slice(&body);
        (out, info)
    }
}

fn drill_features(set: &crate::excellon::DrillSet, o: Pt) -> Vec<u8> {
    let mut syms = Symbols::default();
    let mut body = Vec::new();
    for ((dia, func), hits) in &set.tools {
        let s = syms.id(format!("r{}", um(*dia)));
        let drill = match (set.plated(), func) {
            (false, _) => 1,
            (true, DrillFunc::ViaDrill) => 2,
            (true, _) => 0,
        };
        for h in hits {
            match h {
                Hit::Drill(p) => {
                    body.push(b'P');
                    mm(&mut body, p.x - o.x);
                    mm(&mut body, p.y - o.y);
                    body.extend_from_slice(format!(" {s} P 0 0;{ATTR_DRILL}={drill}\n").as_bytes());
                }
                Hit::Slot(a, b) => {
                    body.push(b'L');
                    for v in [a.x - o.x, a.y - o.y, b.x - o.x, b.y - o.y] {
                        mm(&mut body, v);
                    }
                    body.extend_from_slice(format!(" {s} P 0;{ATTR_DRILL}={drill}\n").as_bytes());
                }
            }
        }
    }
    let mut out = Vec::new();
    write_header(&mut out, &syms);
    out.extend_from_slice(&body);
    out
}

fn rc(out: &mut Vec<u8>, at: Pt, w: f64, h: f64) {
    let (w, h) = (w.round() as Nm, h.round() as Nm);
    out.extend_from_slice(b"RC");
    mm(out, at.x - w / 2);
    mm(out, at.y - h / 2);
    mm(out, w);
    mm(out, h);
    out.push(b'\n');
}

// ---------------------------------------------------------------- job

/// Options for the ODB++ job.
#[derive(Clone, Debug, Default)]
pub struct OdbOptions {
    /// Job (top directory) name; `None` = sanitised board name.
    pub job_name: Option<String>,
    /// `yyyymmdd.hhmmss`; `None` writes a fixed epoch (deterministic tests).
    pub date: Option<String>,
    /// Library footprints (run 12, [`crate::footprint`]): `PKG` outline fallback.
    pub footprints: Option<std::sync::Arc<crate::footprint::FootprintLib>>,
    /// Clip the silkscreen layers at the solder-mask openings like the Gerber set does with
    /// [`crate::FabOptions::silk_clip`] (run 23); `None` = silk as drawn.
    pub silk_clip: Option<crate::silk_clip::ClipOptions>,
    /// The paste layers leave out the parts this variant does not fit, as in the Gerber files, and the
    /// component layers mark them. Everything else lists every part.
    pub variant: crate::assembly::Variant,
}

/// Result: files (paths relative to the job's parent, `<job>/…`) and everything not represented.
pub struct OdbJob {
    pub job: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub skipped: BTreeMap<&'static str, usize>,
}

fn job_name(board: &Board, opts: &OdbOptions) -> String {
    let raw = opts
        .job_name
        .clone()
        .unwrap_or_else(|| board.name().to_string());
    // a board named after its source file ("Sample.PcbDoc") gives the job "sample", like the reference
    let raw = match raw.len().checked_sub(7) {
        Some(k) if raw.is_char_boundary(k) && raw[k..].eq_ignore_ascii_case(".pcbdoc") && k > 0 => {
            raw[..k].to_string()
        }
        _ => raw,
    };
    let s: String = raw
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_-.+".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || s.starts_with('.') {
        format!("job{s}")
    } else {
        s
    }
}

/// Build the ODB++ job of `board`.
pub fn odbpp(board: &Board, opts: &OdbOptions) -> OdbJob {
    odbpp_cached(board, opts, None)
}

pub(crate) fn odbpp_cached(
    board: &Board,
    opts: &OdbOptions,
    cache: Option<&crate::ImageCache>,
) -> OdbJob {
    let n = board.copper_count();
    let job = job_name(board, opts);
    let date = opts
        .date
        .clone()
        .unwrap_or_else(|| "19700101.000000".into());
    let layers = odb_layers(board);
    let omit = opts.variant.not_fitted_ids(board);
    let drills = drill_sets(board);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut user = UserSymbols::default();
    let step = format!("{job}/steps/pcb");
    // board origin: subtracted from every board-space coordinate (see stephdr)
    let o = pt(board.origin());
    // pads drawn as a 100 % rounded rectangle on some copper layer (see `layer_features`)
    let full_round = full_round_pads(board);
    let pad_at: HashMap<PadId, Pt> = board
        .pads()
        .iter()
        .map(|p| (p.id, pt(p.position)))
        .collect();

    // matrix
    let mut m = String::from("STEP {\n   COL=1\n   NAME=PCB\n}\n\n");
    for (i, l) in layers.iter().enumerate() {
        let (start, end) = match l.source {
            OdbSource::Drill(s) => {
                let (a, b) = s.layers(n);
                (
                    odb_copper_name(board, a - 1).to_uppercase(),
                    odb_copper_name(board, b - 1).to_uppercase(),
                )
            }
            OdbSource::Rout => (
                odb_copper_name(board, 0).to_uppercase(),
                odb_copper_name(board, n.saturating_sub(1)).to_uppercase(),
            ),
            _ => (String::new(), String::new()),
        };
        // dielectric rows like RefEDA's: DIELECTRIC_TYPE (PREPREG / CORE) + DIELECTRIC_NAME (the material)
        let diel = match l.source {
            OdbSource::Dielectric(k) => match board.stackup().entries.get(k) {
                Some(tr_model::StackEntry::Dielectric { kind, material, .. }) => format!(
                    "   DIELECTRIC_TYPE={}\n   DIELECTRIC_NAME={}\n",
                    match kind {
                        tr_model::DielectricKind::Core => "CORE",
                        _ => "PREPREG",
                    },
                    material.trim()
                ),
                _ => String::new(),
            },
            _ => String::new(),
        };
        m.push_str(&format!(
            "LAYER {{\n   ROW={row}\n   CONTEXT=BOARD\n   TYPE={}\n   ID={row}\n   NAME={}\n   POLARITY=POSITIVE\n   START_NAME={start}\n   END_NAME={end}\n   OLD_NAME=\n{diel}}}\n\n",
            l.kind,
            if l.source == OdbSource::Rout {
                l.name.clone()
            } else {
                l.name.to_uppercase()
            },
            row = i + 1,
        ));
    }
    files.push((format!("{job}/matrix/matrix"), m.into_bytes()));
    files.push((
        format!("{job}/misc/info"),
        format!(
            "JOB_NAME={job}\nODB_VERSION_MAJOR=8\nODB_VERSION_MINOR=1\nODB_SOURCE=Tracetium\nCREATION_DATE={date}\n\
             SAVE_DATE={date}\nSAVE_APP=Tracetium tr-out {}\nSAVE_USER=tracetium\nUNITS=MM\nMAX_UID=0\n",
            env!("CARGO_PKG_VERSION")
        )
        .into_bytes(),
    ));
    // every board-space coordinate of the job is written relative to the board origin with datum / origin 0, like
    // RefEDA's own ODB++ export (oracle: board with its origin at 50/50 mm writes X_DATUM=0 and origin-relative
    // features, profile, components and drills)
    let mut hdr = b"UNITS=MM\nX_DATUM=".to_vec();
    push_mm(&mut hdr, 0);
    hdr.extend_from_slice(b"\nY_DATUM=");
    push_mm(&mut hdr, 0);
    hdr.extend_from_slice(b"\nX_ORIGIN=");
    push_mm(&mut hdr, 0);
    hdr.extend_from_slice(b"\nY_ORIGIN=");
    push_mm(&mut hdr, 0);
    hdr.extend_from_slice(
        b"\nTOP_ACTIVE=0\nBOTTOM_ACTIVE=0\nRIGHT_ACTIVE=0\nLEFT_ACTIVE=0\nAFFECTING_BOM=\nAFFECTING_BOM_CHANGED=0\n",
    );
    files.push((format!("{step}/stephdr"), hdr));

    // profile
    let mut prof = b"UNITS=MM\n#\n#Layer features\n#\nS P 0\n".to_vec();
    let profile = crate::regions::board_profile(board);
    for k in &profile.report {
        *skipped.entry(k).or_default() += 1;
    }
    poly_record(&mut prof, &profile.outer, true, o);
    for c in &profile.cutouts {
        poly_record(&mut prof, c, false, o);
    }
    prof.extend_from_slice(b"SE\n");
    files.push((format!("{step}/profile"), prof));

    // layer features; remember copper feature info for eda/data
    let mut copper_info: Vec<Vec<FeatInfo>> = (0..n).map(|_| Vec::new()).collect();
    let mut drill_lyr: Vec<String> = Vec::new();
    // paste / solder-mask layers: (name, feature info) – their pad openings join the pad's TOP subnet like RefEDA's
    // own export (oracle R20261103T2107: TOP subnets reference copper, paste, mask and drill features)
    let mut mp_info: Vec<(String, Vec<FeatInfo>)> = Vec::new();
    // every other matrix layer except the component layers (overlays, dielectrics, …): listed in LYR after the
    // others like RefEDA's export, which names every layer of the matrix there (no FID references them)
    let mut other_lyr: Vec<String> = Vec::new();
    let mut drill_at: HashMap<Pt, Vec<(usize, usize)>> = HashMap::new();
    for l in &layers {
        let path = format!("{step}/layers/{}/features", l.name);
        match l.source {
            OdbSource::Image(ol) => {
                let mut img = crate::fab_layer_image_cached(
                    board,
                    ol,
                    &crate::FabOptions {
                        silk_clip: opts.silk_clip,
                    },
                    &omit,
                    cache,
                );
                if let OutLayer::Paste(sd) = ol {
                    custom_pad_paste(&mut img, board, sd, &omit);
                }
                for (k, v) in &img.skipped {
                    *skipped.entry(k).or_default() += v;
                }
                let pours = match ol {
                    // custom pad shapes are flashed as user symbols, so (like the Gerber writer) their copper regions are
                    // not part of the net surfaces – a reference board top copper: a free custom pad was an extra pour island
                    OutLayer::Copper(i) => {
                        let skip: std::collections::HashSet<tr_model::RegionId> =
                            crate::image::custom_pad_regions(board, i)
                                .into_values()
                                .collect();
                        PourSurfaces::of_layer_excluding(board, i, &skip)
                    }
                    OutLayer::Paste(sd) => {
                        PourSurfaces::fills_on(board, tr_model::Layer::Paste(sd))
                    }
                    OutLayer::Mask(sd) => {
                        PourSurfaces::fills_on(board, tr_model::Layer::SolderMask(sd))
                    }
                    _ => PourSurfaces::default(),
                };
                let extra = match ol {
                    OutLayer::Copper(i) => {
                        let (v, n_skip) = npth_flashes(board, i);
                        if n_skip > 0 {
                            *skipped
                                .entry("unplated-hole pad with a custom shape (ODB++)")
                                .or_default() += n_skip;
                        }
                        v
                    }
                    _ => Vec::new(),
                };
                let unconnected = match ol {
                    OutLayer::Copper(i) => crate::unused::odb_unconnected_on_layer(board, i),
                    _ => Default::default(),
                };
                let extra: Vec<ExtraFlash> = extra
                    .into_iter()
                    .filter(|e| !unconnected.contains(&(e.at, false)))
                    .collect();
                let (bytes, info) = layer_features(
                    &img,
                    &mut user,
                    &pours,
                    &extra,
                    &unconnected,
                    o,
                    &full_round,
                    &pad_at,
                );
                match ol {
                    OutLayer::Copper(i) => copper_info[i as usize] = info,
                    OutLayer::Paste(_) | OutLayer::Mask(_) => mp_info.push((l.name.clone(), info)),
                    _ => other_lyr.push(l.name.clone()),
                }
                files.push((path, bytes));
            }
            OdbSource::Drill(span) => {
                let set = drills.iter().find(|d| d.span == span).expect("drill set");
                {
                    // eda/data LYR index of this drill layer (after the copper layers) and its feature numbers,
                    // in drill_features order, keyed by the hole centre (unplated sets too: RefEDA's TOP subnet of
                    // an unplated-hole pad references its drill feature).
                    let li = n as usize + drill_lyr.len();
                    drill_lyr.push(l.name.clone());
                    let mut fi = 0;
                    for (_, hits) in &set.tools {
                        for h in hits {
                            let c = match h {
                                Hit::Drill(p) => *p,
                                Hit::Slot(a, b) => Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                            };
                            drill_at.entry(c).or_default().push((li, fi));
                            fi += 1;
                        }
                    }
                }
                for (k, v) in &set.skipped {
                    *skipped.entry(k).or_default() += v;
                }
                files.push((path, drill_features(set, o)));
            }
            OdbSource::Rout => {
                other_lyr.push(l.name.clone());
                files.push((
                    format!("{step}/layers/{}/tools", l.name),
                    crate::odbpp_rout::tools(),
                ));
                files.push((path, crate::odbpp_rout::features(&profile, o)));
            }
            OdbSource::Components(_) | OdbSource::Dielectric(_) => {
                if matches!(l.source, OdbSource::Dielectric(_)) {
                    other_lyr.push(l.name.clone());
                }
                let mut b = Vec::new();
                write_header(&mut b, &Symbols::default());
                files.push((path, b));
            }
        }
    }

    // packages, components, nets
    let mut dict = Dict::default();
    let (packages, mut comp_pkg) =
        build_packages(board, &mut dict, opts.footprints.as_deref(), false);
    // RefEDA's package list (oracle R20261103T2107): only packages of components with pads (the pad-less ones are left
    // out like their components), sorted by name (`refeda_pkg_cmp`); CMP package numbers index that list
    let packages = {
        let used: std::collections::HashSet<usize> = comp_pkg
            .iter()
            .filter(|(_, _, pins)| !pins.is_empty())
            .map(|(_, k, _)| *k)
            .collect();
        let mut order: Vec<usize> = (0..packages.len()).filter(|k| used.contains(k)).collect();
        order.sort_by(|a, b| {
            refeda_pkg_cmp(
                &odb_token(&packages[*a].name),
                &odb_token(&packages[*b].name),
            )
        });
        let mut new_index = vec![usize::MAX; packages.len()];
        for (n, k) in order.iter().enumerate() {
            new_index[*k] = n;
        }
        for e in comp_pkg.iter_mut() {
            e.1 = new_index[e.1];
        }
        let mut slots: Vec<Option<_>> = packages.into_iter().map(Some).collect();
        order
            .iter()
            .map(|k| slots[*k].take().expect("package"))
            .collect::<Vec<_>>()
    };
    // (side, comp number on that side, toeprint index) per pad
    let mut pad_toeprint: HashMap<PadId, (Side, usize, usize)> = HashMap::new();
    let mut side_count = [0usize; 2];
    for (c, _, pins) in &comp_pkg {
        let si = (c.side == Side::Bottom) as usize;
        for (t, p) in pins.iter().enumerate() {
            pad_toeprint.insert(p.pad, (c.side, side_count[si], t));
        }
        side_count[si] += 1;
    }
    // Nets like RefEDA's own export (oracle R20261103T2107, 91 nets): $NONE$ (unconnected pins) first, then the board
    // nets sorted by name – case-insensitive, digit runs by value (`NetC8_2` < `NetC19_1`, `+5` < `3V3/2`).
    let mut nets: Vec<(Option<tr_model::NetId>, String)> = board
        .nets()
        .iter()
        .map(|nt| (Some(nt.id), odb_token(&nt.name)))
        .collect();
    nets.sort_by(|a, b| refeda_net_cmp(&a.1, &b.1));
    nets.insert(0, (None, "$NONE$".to_string()));
    let net_index: HashMap<Option<tr_model::NetId>, usize> = nets
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    // Pins per net (in pad store order) and feature references per net.
    let mut pins_of: Vec<Vec<PadId>> = vec![Vec::new(); nets.len()];
    for p in board.pads().iter() {
        if pad_toeprint.contains_key(&p.id) {
            pins_of[net_index[&p.net]].push(p.id);
        }
    }
    let mut pad_feats: HashMap<PadId, Vec<(usize, usize)>> = HashMap::new();
    let mut trc_feats: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nets.len()];
    let mut pln_feats: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nets.len()];
    // via pads grouped per (net, position) in first-seen order → one SNT VIA each
    let mut via_feats: Vec<Vec<Vec<(usize, usize)>>> = vec![Vec::new(); nets.len()];
    let mut via_slot: HashMap<(usize, crate::geom::Pt), usize> = HashMap::new();
    let mut via_pos: Vec<Vec<Pt>> = vec![Vec::new(); nets.len()];
    // free pads (no component): position → (key position, net)
    let free_pads: HashMap<Pt, Option<tr_model::NetId>> = board
        .pads()
        .iter()
        .filter(|p| p.component.is_none())
        .map(|p| (pt(p.position), p.net))
        .collect();
    let free_pad = |at: Pt| -> Option<(Pt, Option<tr_model::NetId>)> {
        for dx in [0, -1, 1] {
            for dy in [0, -1, 1] {
                let k = Pt::new(at.x + dx, at.y + dy);
                if let Some(net) = free_pads.get(&k) {
                    return Some((k, *net));
                }
            }
        }
        None
    };
    // per net: free pad position → its features (layer, kind, feature) – written as `SNT VIA` after the vias
    #[allow(clippy::type_complexity)]
    let mut free_feats: Vec<BTreeMap<Pt, Vec<(usize, char, usize)>>> =
        vec![BTreeMap::new(); nets.len()];
    for (k, (_, info)) in mp_info.iter().enumerate() {
        let li = n as usize + drill_lyr.len() + k;
        for (fi, f) in info.iter().enumerate() {
            if let Some(pid) = f.pad.filter(|p| pad_toeprint.contains_key(p)) {
                pad_feats.entry(pid).or_default().push((li, fi));
            } else if let Some((key, net)) = f
                .flash
                .filter(|_| f.pad.is_none() && !f.surface)
                .and_then(free_pad)
            {
                free_feats[net_index[&net]]
                    .entry(key)
                    .or_default()
                    .push((li, 'C', fi));
            }
        }
    }
    for (li, info) in copper_info.iter().enumerate() {
        for (fi, f) in info.iter().enumerate() {
            match f.pad {
                Some(pid) if pad_toeprint.contains_key(&pid) => {
                    pad_feats.entry(pid).or_default().push((li, fi))
                }
                _ => {
                    // a free pad (no component) is grouped like a via: its copper, paste, mask and drill features form
                    // one `SNT VIA` (a reference board: 7 net-less free pads = 7 `SNT VIA` of $NONE$, 29 FIDs)
                    if let Some(at) = f
                        .flash
                        .filter(|_| f.pad.is_none() && !f.surface && f.via.is_none())
                    {
                        if let Some((key, net)) = free_pad(at) {
                            let ni = net_index[&net];
                            free_feats[ni].entry(key).or_default().push((li, 'C', fi));
                            continue;
                        }
                    }
                    // net-less copper goes into $NONE$ like RefEDA's export only as vias, free pads and fills flashed
                    // as pads (a reference board: one net-less `SNT PLN` = a fill); net-less surfaces, lines and texts
                    // are not listed (two reference boards: 5 / 4 net-less surfaces RefEDA does not list)
                    if f.net.is_some() || f.via.is_some() || f.flash.is_some() {
                        let ni = net_index[&f.net];
                        if let Some(at) = f.via {
                            let k = *via_slot.entry((ni, at)).or_insert_with(|| {
                                via_feats[ni].push(Vec::new());
                                via_pos[ni].push(at);
                                via_feats[ni].len() - 1
                            });
                            via_feats[ni][k].push((li, fi));
                        } else if f.surface {
                            pln_feats[ni].push((li, fi))
                        } else {
                            trc_feats[ni].push((li, fi))
                        }
                    }
                }
            }
        }
    }
    // keepout tracks / arcs and keepout regions / fills on copper: RefEDA lists each as an EMPTY `SNT TRC` / `SNT PLN`
    // of $NONE$ (no feature – keepouts are not plotted; a reference board 6 empty TRC, a reference board 2 empty PLN)
    let copper_layer = |l: tr_model::Layer| matches!(l, tr_model::Layer::Copper(_));
    let keepout_trc = board
        .tracks()
        .iter()
        .filter(|t| t.flags.keepout && copper_layer(t.layer))
        .count()
        + board
            .arcs()
            .iter()
            .filter(|t| t.flags.keepout && copper_layer(t.layer))
            .count();
    let keepout_pln = board
        .regions()
        .iter()
        .filter(|t| t.flags.keepout && copper_layer(t.layer))
        .count()
        + board
            .fills()
            .iter()
            .filter(|t| t.flags.keepout && copper_layer(t.layer))
            .count();
    // pad → (net number, subnet number)
    let mut pad_subnet: HashMap<PadId, (usize, usize)> = HashMap::new();
    let mut eda = b"HDR Tracetium tr-out\nUNITS=MM\nLYR".to_vec();
    for i in 0..n {
        eda.push(b' ');
        eda.extend_from_slice(odb_copper_name(board, i).as_bytes());
    }
    for d in &drill_lyr {
        eda.push(b' ');
        eda.extend_from_slice(d.as_bytes());
    }
    for (d, _) in &mp_info {
        eda.push(b' ');
        eda.extend_from_slice(d.as_bytes());
    }
    for d in &other_lyr {
        eda.push(b' ');
        eda.extend_from_slice(d.as_bytes());
    }
    // Plated drill features of a hole centre (each taken once; slot centres may be off by 1 nm from rounding).
    let mut take_drill = |c: Pt| -> Vec<(usize, usize)> {
        for dx in [0, -1, 1] {
            for dy in [0, -1, 1] {
                if let Some(v) = drill_at.remove(&Pt::new(c.x + dx, c.y + dy)) {
                    return v;
                }
            }
        }
        Vec::new()
    };
    eda.extend_from_slice(b"\n#\n#Net attribute names\n#\n#\n");
    for (ni, (_, name)) in nets.iter().enumerate() {
        let none = id_is_none(&nets[ni].0);
        if none
            && pins_of[ni].is_empty()
            && pln_feats[ni].is_empty()
            && trc_feats[ni].is_empty()
            && via_feats[ni].is_empty()
            && free_feats[ni].is_empty()
            && keepout_trc + keepout_pln == 0
        {
            continue;
        }
        eda.extend_from_slice(format!("NET {name}\n").as_bytes());
        // subnet order like RefEDA's export (oracle R20261103T2107): one PLN per surface, the pins (TOP), one TRC
        // per track / arc feature, the vias
        for (li, fi) in &pln_feats[ni] {
            eda.extend_from_slice(format!("SNT PLN S C 0.00\nFID C {li} {fi}\n").as_bytes());
        }
        let n_empty_pln = if none { keepout_pln } else { 0 };
        for _ in 0..n_empty_pln {
            eda.extend_from_slice(b"SNT PLN S C 0.00\n");
        }
        let first_top = pln_feats[ni].len() + n_empty_pln;
        for (sub, pid) in pins_of[ni].iter().enumerate() {
            let sub = first_top + sub;
            let (side, cn, tn) = pad_toeprint[pid];
            let s = if side == Side::Top { "T" } else { "B" };
            eda.extend_from_slice(format!("SNT TOP {s} {cn} {tn}\n").as_bytes());
            // copper, paste, mask and drill features in LYR order like RefEDA
            let mut fids: Vec<(usize, char, usize)> = pad_feats
                .get(pid)
                .into_iter()
                .flatten()
                .map(|&(li, fi)| (li, 'C', fi))
                .collect();
            let pad = board.pads().get(*pid).expect("pad");
            if let Some(h) = pad.hole.as_ref() {
                for (li, fi) in take_drill(crate::image::hole_geometry(pad, h).0) {
                    fids.push((li, 'H', fi));
                }
            }
            fids.sort();
            for (li, t, fi) in fids {
                eda.extend_from_slice(format!("FID {t} {li} {fi}\n").as_bytes());
            }
            pad_subnet.insert(*pid, (ni, sub));
        }
        for (li, fi) in &trc_feats[ni] {
            eda.extend_from_slice(format!("SNT TRC\nFID C {li} {fi}\n").as_bytes());
        }
        if none {
            for _ in 0..keepout_trc {
                eda.extend_from_slice(b"SNT TRC\n");
            }
        }
        for (fs, at) in via_feats[ni].iter().zip(&via_pos[ni]) {
            eda.extend_from_slice(b"SNT VIA\n");
            for (li, fi) in fs {
                eda.extend_from_slice(format!("FID C {li} {fi}\n").as_bytes());
            }
            for (li, fi) in take_drill(*at) {
                eda.extend_from_slice(format!("FID H {li} {fi}\n").as_bytes());
            }
        }
        // free pads: features in LYR order like a component pin's TOP subnet (position order – RefEDA's order of
        // these subnets UNVERIFIED)
        for (at, fs) in &free_feats[ni] {
            eda.extend_from_slice(b"SNT VIA\n");
            let mut fids = fs.clone();
            for (li, fi) in take_drill(*at) {
                fids.push((li, 'H', fi));
            }
            fids.sort();
            for (li, t, fi) in fids {
                eda.extend_from_slice(format!("FID {t} {li} {fi}\n").as_bytes());
            }
        }
        eda.extend_from_slice(b"#\n");
    }
    for p in &packages {
        let mut pitch = f64::INFINITY;
        for (i, q) in p.pins.iter().enumerate() {
            for r in &p.pins[i + 1..] {
                let d = (((q.at.x - r.at.x) as f64).powi(2) + ((q.at.y - r.at.y) as f64).powi(2))
                    .sqrt();
                if d > 0.0 {
                    pitch = pitch.min(d);
                }
            }
        }
        let pitch = if pitch.is_finite() {
            pitch.round() as Nm
        } else {
            0
        };
        let (x0, y0, x1, y1) = p.pin_box(&dict);
        let (mut bx0, mut by0, mut bx1, mut by1) = (x0, y0, x1, y1);
        if let Some(ol) = &p.outline {
            for q in ol {
                bx0 = bx0.min(q.x);
                by0 = by0.min(q.y);
                bx1 = bx1.max(q.x);
                by1 = by1.max(q.y);
            }
        }
        eda.extend_from_slice(format!("PKG {}", odb_token(&p.name)).as_bytes());
        for v in [pitch, bx0, by0, bx1, by1] {
            mm(&mut eda, v);
        }
        eda.extend_from_slice(b";\n");
        match &p.outline {
            // body outline as a contour (island clockwise, like surface islands)
            Some(ol) => {
                eda.extend_from_slice(b"CT\nOB");
                let cw: Vec<Pt> = ol.iter().rev().copied().collect();
                mm(&mut eda, cw[0].x);
                mm(&mut eda, cw[0].y);
                eda.extend_from_slice(b" I\n");
                for q in cw[1..].iter().chain(std::iter::once(&cw[0])) {
                    eda.extend_from_slice(b"OS");
                    mm(&mut eda, q.x);
                    mm(&mut eda, q.y);
                    eda.push(b'\n');
                }
                eda.extend_from_slice(b"OE\nCE\n");
            }
            None => rc(
                &mut eda,
                Pt::new((x0 + x1) / 2, (y0 + y1) / 2),
                (x1 - x0) as f64,
                (y1 - y0) as f64,
            ),
        }
        let mut unnamed = 0;
        for q in &p.pins {
            eda.extend_from_slice(
                format!(
                    "PIN {} {}",
                    pin_token(&q.name, &mut unnamed),
                    if q.thru { "T" } else { "S" }
                )
                .as_bytes(),
            );
            mm(&mut eda, q.at.x);
            mm(&mut eda, q.at.y);
            // electrical / mount type: RefEDA writes U U (undefined) on every pin (oracle R20261103T2107, 199 pins)
            eda.extend_from_slice(b" 0 U U\n");
            let (w, h) = entry_extent(&dict.std[q.std], q.rot);
            rc(&mut eda, q.at, w, h);
        }
        eda.extend_from_slice(b"#\n");
    }
    files.push((format!("{step}/eda/data"), eda));

    // components files
    for side in [Side::Top, Side::Bottom] {
        // a side without components has no layer in the matrix (see `odb_layers`) and no components file
        if !layers
            .iter()
            .any(|l| matches!(l.source, OdbSource::Components(s) if s == side))
        {
            continue;
        }
        let sn = if side == Side::Top { "top" } else { "bot" };
        // attribute sets like RefEDA's own ODB++ export (oracle R20261103T2107): the same six system attribute names
        // in the same order, one text string = the copper layer the side's parts sit on (`.placement_layer`, our
        // own layer name); every CMP carries `0` (.comp_mount_type: 1 SMT, 2 through-hole), `1` (.comp_height,
        // mm, 4 decimals, 0 when unknown) and `5` (.placement_layer = &0)
        let n = board.copper_count();
        let place = odb_copper_name(
            board,
            if side == Side::Top {
                0
            } else {
                n.saturating_sub(1)
            },
        );
        let mut b = format!(
            "UNITS=MM\n#\n#Component attribute names\n#\n@0 .comp_mount_type\n@1 .comp_height\n@2 .no_pop\n\
             @3 .comp_ignore\n@4 .comp_variant_list\n@5 .placement_layer\n#\n#Component attribute text strings\n#\n\
             &0 {place}\n#\n"
        )
        .into_bytes();
        let mut k = 0;
        // RefEDA (oracle R20261103T2107) leaves out components without pads (mechanical parts with a body only)
        for (c, pk, pins) in comp_pkg
            .iter()
            .filter(|(c, _, pins)| c.side == side && !pins.is_empty())
        {
            // RefEDA's form (oracle R20261103T2107): the mirror field is `N` on both layers – comp_+_bot itself
            // implies the mirror (rotate clockwise, then mirror X)
            let mirror = "N";
            b.extend_from_slice(format!("# CMP {k}\nCMP {pk}").as_bytes());
            let cp = pt(c.position) - o;
            mm(&mut b, cp.x);
            mm(&mut b, cp.y);
            b.extend_from_slice(
                format!(
                    " {} {mirror} {} {}",
                    // packages are library footprints; bottom rotation (clockwise) = θ + 180° like RefEDA
                    // (oracle R20261103T2107, 21 bottom parts), top = −θ
                    cw_deg(mdeg(if side == Side::Bottom {
                        180.0 - c.rotation
                    } else {
                        c.rotation
                    })),
                    odb_token(&c.designator),
                    // part name = the Comment like RefEDA's own export (oracle R20261103T2107, 206 components)
                    part_name(&c.comment)
                )
                .as_bytes(),
            );
            let h = match crate::geom::nm(c.height) {
                0 => opts
                    .footprints
                    .as_deref()
                    .and_then(|l| l.get(&c.footprint))
                    .map_or(0, |p| p.height),
                h => h,
            };
            // mount type: a PLATED through pin = through-hole; SMD pads with non-plated holes (a Tag-Connect footprint's
            // mounting holes) stay SMT – RefEDA: 11 of 206 parts through-hole
            let thru = pins.iter().any(|q| {
                q.thru
                    && board
                        .pad(q.pad)
                        .and_then(|p| p.hole.as_ref())
                        .is_some_and(|h| h.plated)
            });
            b.extend_from_slice(if thru { b";0=2,1=" } else { b";0=1,1=" });
            crate::fmt::push_mm_fixed(&mut b, h.max(0), 4);
            // `.no_pop` and `.comp_ignore`, both without a value: a part the variant leaves out (measured in RefEDA 26)
            if omit.contains(&c.id) {
                b.extend_from_slice(b",2,3");
            }
            b.extend_from_slice(b",5=0\n");
            match &c.user_parameters {
                // the file's own parameter list (RefEDA PcbDoc): RefEDA writes exactly these, in file order
                Some(list) => {
                    for (key, v) in list {
                        b.extend_from_slice(b"PRP ");
                        b.extend(cp1252_bytes(&prp_name(key)));
                        b.extend_from_slice(b" '");
                        b.extend(cp1252_bytes(&v.replace(['\'', '\n', '\r'], " ")));
                        b.extend_from_slice(b"'\n");
                    }
                }
                None => {
                    b.extend_from_slice(
                        format!("PRP Value '{}'\n", c.comment.replace('\'', "")).as_bytes(),
                    );
                    for (key, v) in &c.parameters {
                        b.extend_from_slice(
                            format!(
                                "PRP {} '{}'\n",
                                odb_token(key),
                                v.replace(['\'', '\n', '\r'], " ")
                            )
                            .as_bytes(),
                        );
                    }
                }
            }
            let mut unnamed = 0;
            for (t, q) in pins.iter().enumerate() {
                let Some(pad) = board.pad(q.pad) else {
                    continue;
                };
                let (ni, si) = pad_subnet.get(&q.pad).copied().unwrap_or((usize::MAX, 0));
                b.extend_from_slice(format!("TOP {t}").as_bytes());
                let pp = q.board_at - o;
                mm(&mut b, pp.x);
                mm(&mut b, pp.y);
                let net = if ni == usize::MAX { -1 } else { ni as i64 };
                b.extend_from_slice(
                    format!(
                        " {} {mirror} {net} {si} {}\n",
                        cw_deg(mdeg(pad.rotation)),
                        pin_token(&q.name, &mut unnamed)
                    )
                    .as_bytes(),
                );
            }
            b.extend_from_slice(b"#\n");
            k += 1;
        }
        files.push((format!("{step}/layers/comp_+_{sn}/components"), b));
    }

    // user symbols
    for (k, cs) in user.list.iter().enumerate() {
        let mut b = b"UNITS=MM\n#\n#Layer features\n#\nS P 0\n".to_vec();
        for (i, c) in cs.iter().enumerate() {
            let v: Vec<RVert> = c.iter().copied().map(RVert::line).collect();
            poly_record(&mut b, &v, i == 0, Pt::default());
        }
        b.extend_from_slice(b"SE\n");
        files.push((format!("{job}/symbols/tr_sym_{}/features", k + 1), b));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    OdbJob {
        job,
        files,
        skipped,
    }
}

fn id_is_none(id: &Option<tr_model::NetId>) -> bool {
    id.is_none()
}

// ---------------------------------------------------------------- containers

/// POSIX ustar archive of `files` (directories implied by the paths are added; mtime 0, mode 644/755).
pub fn tar(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    fn header(out: &mut Vec<u8>, path: &str, size: usize, dir: bool) {
        let mut h = [0u8; 512];
        let (prefix, name) = if path.len() <= 100 {
            ("", path)
        } else {
            let cut = path[..path.len().min(155)]
                .rfind('/')
                .expect("path too long for ustar");
            (&path[..cut], &path[cut + 1..])
        };
        assert!(
            name.len() <= 100 && prefix.len() <= 155,
            "path too long for ustar: {path}"
        );
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..108].copy_from_slice(if dir { b"0000755\0" } else { b"0000644\0" });
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        h[136..148].copy_from_slice(b"00000000000\0");
        h[148..156].copy_from_slice(b"        ");
        h[156] = if dir { b'5' } else { b'0' };
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&h);
    }
    let mut out = Vec::new();
    let mut dirs: std::collections::BTreeSet<String> = Default::default();
    for (p, _) in files {
        let mut acc = String::new();
        for part in p.split('/').collect::<Vec<_>>().iter().rev().skip(1).rev() {
            acc.push_str(part);
            acc.push('/');
            dirs.insert(acc.clone());
        }
    }
    for d in &dirs {
        header(&mut out, d, 0, true);
    }
    for (p, b) in files {
        header(&mut out, p, b.len(), false);
        out.extend_from_slice(b);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

/// The job as `<job>.tgz` (gzip via `flate2`, pure-Rust backend).
#[cfg(feature = "tgz")]
pub fn odbpp_tgz(board: &Board, opts: &OdbOptions) -> crate::OutFile {
    odbpp_tgz_cached(board, opts, None)
}

#[cfg(feature = "tgz")]
pub(crate) fn odbpp_tgz_cached(
    board: &Board,
    opts: &OdbOptions,
    cache: Option<&crate::ImageCache>,
) -> crate::OutFile {
    use std::io::Write;
    let j = odbpp_cached(board, opts, cache);
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(&tar(&j.files)).expect("in-memory gzip");
    crate::OutFile {
        name: format!("{}.tgz", j.job),
        bytes: e.finish().expect("in-memory gzip"),
        skipped: j.skipped.into_iter().collect(),
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn job_names() {
        let name = |n: &str| {
            let mut b = Board::builder(2, tr_model::mm(1.6));
            b.name(n);
            job_name(&b.build(), &Default::default())
        };
        assert_eq!(name("Sample.PcbDoc"), "sample");
        assert_eq!(name("Rev 1.2"), "rev_1.2");
        assert_eq!(name(".PcbDoc"), "job.pcbdoc");
        assert_eq!(name(""), "job");
        assert_eq!(name("Ü.pcbdoc"), "_");
    }

    #[test]
    fn orientation_and_reverse() {
        let sq = [
            RVert::line(Pt::new(0, 0)),
            RVert::line(Pt::new(10, 0)),
            RVert::line(Pt::new(10, 10)),
            RVert::line(Pt::new(0, 10)),
        ];
        assert!(signed_area2(&sq) > 0.0);
        let r = reverse_rverts(&sq);
        assert!(signed_area2(&r) < 0.0);
        assert_eq!(r[0].p, Pt::new(0, 0));
        assert_eq!(r[1].p, Pt::new(0, 10));
        // full circle as one vertex: CCW arc has positive area, reversed is CW
        let c = [RVert {
            p: Pt::new(10, 0),
            arc: Some((Pt::new(0, 0), true)),
        }];
        let a = signed_area2(&c);
        assert!((a - 2.0 * std::f64::consts::PI * 100.0).abs() < 1e-6, "{a}");
        assert!(signed_area2(&reverse_rverts(&c)) < 0.0);
        // half disc: straight diameter + arc; area sign follows the arc
        let h = [
            RVert {
                p: Pt::new(10, 0),
                arc: Some((Pt::new(0, 0), true)),
            },
            RVert::line(Pt::new(-10, 0)),
        ];
        assert!((signed_area2(&h) - std::f64::consts::PI * 100.0).abs() < 1e-6);
        let hr = reverse_rverts(&h);
        assert_eq!(hr[0].p, Pt::new(10, 0));
        assert_eq!(hr[0].arc, None);
        assert_eq!(hr[1].p, Pt::new(-10, 0));
        assert_eq!(hr[1].arc, Some((Pt::new(0, 0), false)));
        assert!((signed_area2(&hr) + std::f64::consts::PI * 100.0).abs() < 1e-6);
    }

    fn u_syms() -> UserSymbols {
        UserSymbols::default()
    }

    #[test]
    fn symbols_and_angles() {
        let mut u = UserSymbols::default();
        assert_eq!(symbol_name(&StdEntry::Circle(254_000), &mut u), "r254");
        assert_eq!(
            symbol_name(&StdEntry::RectCenter(1_000_000, 500_500), &mut u),
            "rect1000x500.5"
        );
        assert_eq!(symbol_name(&StdEntry::RectCenter(7, 7), &mut u), "s0.007");
        assert_eq!(symbol_name(&StdEntry::Oval(2, 2), &mut u), "r0.002");
        assert_eq!(
            symbol_name(&StdEntry::RectRound(2_000_000, 1_000_000, 250_000), &mut u),
            "rect2000x1000xr250"
        );
        // RefEDA (oracle, 15 pads): radius in 1e-4 mil units = round-half-even(pct/100 × trunc(min/2)) (+ mask expansion), named
        // rounded to whole µm. (size µm, pct, expansion µm per side, expected radius)
        let ru = |um: f64| (um / 0.00254).round() as i64; // µm → RefEDA units
        let cases = [
            (1950.0, 1950.0, 50, 0.0, "487"),
            (2050.0, 2050.0, 50, 50.0, "537"), // 1950 base + 50 µm mask expansion
            (2300.0, 2300.0, 25, 0.0, "288"),
            (1500.0, 450.0, 50, 0.0, "112"),
            (520.0, 720.0, 100, 0.0, "260"),
            (1800.0, 1350.0, 25, 0.0, "169"),
            (1150.0, 1450.0, 50, 0.0, "288"),
            (900.0, 900.0, 15, 0.0, "68"), // 26 574.8 u → 26 575 (round, not floor)
            (1000.0, 1000.0, 15, 50.0, "118"), // its mask: 900 base + 50 µm
            (4650.0, 4150.0, 50, 0.0, "1037"), // 408 464.5 u → 408 464 (tie to even, not away)
            (4750.0, 4250.0, 50, 50.0, "1087"), // its mask: 4650x4150 base + 50 µm
            // R20261107T0508 (oracle refout two reference boards): min / 2 is truncated first – 137 795 u / 2 = 68 897 → 34 448.5
            // → 34 448 u = 87.498 µm
            (350.0, 500.0, 50, 0.0, "87"),
            (450.0, 600.0, 50, 50.0, "137"), // its solder opening: 350x500 base + 50 µm
            (750.0, 350.0, 50, 0.0, "87"),
            (850.0, 450.0, 50, 50.0, "137"),
        ];
        for (w, h, pct, grow, want) in cases {
            let base = |v: f64| v - 2.0 * grow;
            let r_u = crate::pads::div_half_even(
                (ru(base(w)).min(ru(base(h))).div_euclid(2) * pct) as i128,
                100,
            ) as i64
                + ru(grow);
            let r = tr_model::units::from_refeda(r_u) / tr_model::units::UNITS_PER_NM;
            let (wn, hn) = ((w * 1000.0) as Nm, (h * 1000.0) as Nm);
            assert_eq!(
                symbol_name(&StdEntry::RectRound(wn, hn, r), &mut u_syms()),
                format!("rect{w}x{h}xr{want}"),
                "{w}x{h} {pct}%"
            );
        }
        // the 100 % path (`layer_features`): radius = round(min / 2) half to even in RefEDA units → rect520x720xr260
        let r_u = crate::pads::div_half_even(refeda_units(520_000) as i128, 2) as i64;
        assert_eq!(r_u, 102_362);
        let r = tr_model::units::from_refeda(r_u) / tr_model::units::UNITS_PER_NM;
        assert_eq!(
            symbol_name(&StdEntry::RectRound(520_000, 720_000, r), &mut u),
            "rect520x720xr260"
        );
        // end to end through the pad geometry: 1.95 mm, 50 %, +0.05 mm mask expansion → rect2050x2050xr537
        let g = crate::pads::pad_geom(
            &tr_model::PadShape::Simple {
                kind: tr_model::PadShapeKind::RoundedRect { radius_pct: 50 },
                size_x: tr_model::units::um(1950.0),
                size_y: tr_model::units::um(1950.0),
                offset: tr_model::Point::ORIGIN,
            },
            0.0,
            tr_model::units::um(50.0),
        );
        let crate::pads::PadAp::Std(crate::gerber::ApShape::RoundRect { w, h, r, .. }) = g.ap
        else {
            panic!("{:?}", g.ap)
        };
        assert_eq!(
            symbol_name(&StdEntry::RectRound(w, h, r), &mut u),
            "rect2050x2050xr537"
        );
        assert_eq!(cw_deg(90_000), "270");
        assert_eq!(cw_deg(0), "0");
        assert_eq!(cw_deg(30_500), "329.5");
        assert_eq!(odb_token("A B;C"), "A_B_C");
    }

    #[test]
    fn tar_layout() {
        let t = tar(&[("j/a/b".into(), b"hello".to_vec())]);
        assert_eq!(t.len() % 512, 0);
        // dirs j/, j/a/, then the file header + one data block + 2 end blocks
        assert_eq!(t.len(), 512 * 6);
        assert_eq!(&t[..2], b"j/");
        assert_eq!(&t[512..516], b"j/a/");
        assert_eq!(&t[1024..1029], b"j/a/b");
        assert_eq!(&t[1024 + 257..1024 + 262], b"ustar");
        assert_eq!(&t[1536..1541], b"hello");
    }
}
