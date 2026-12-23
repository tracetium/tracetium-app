//! Library generators (R5): the IPC-7351B land-pattern maths behind **Tools › IPC Compliant Footprint Wizard…** in a
//! PCB library tab, as plain geometry in millimetres (no file format, no model types – the caller turns the result
//! into a footprint).
//!
//! Land maths (IPC-7351B, root-sum-square tolerancing), all in mm:
//!
//! ```text
//! S_min = L_min − 2 T_max,  S_max = L_max − 2 T_min,  C_L = L_max − L_min, C_W = W_max − W_min, C_T = T_max − T_min
//! C_S = √(C_L² + 2 C_T²);  S_max' = S_max − ((S_max − S_min) − C_S) / 2
//! Z = L_min  + 2 J_T + √(C_L² + F² + P²)    outer edge to outer edge
//! G = S_max' − 2 J_H − √(C_S² + F² + P²)    inner edge to inner edge
//! X = W_min  + 2 J_S + √(C_W² + F² + P²)    pad width
//! pad length = (Z − G) / 2, pad centre = ±(Z + G) / 4
//! ```
//!
//! L = terminal span, T = terminal (foot) length, W = terminal width, F / P = fabrication / placement tolerance,
//! J_T / J_H / J_S = toe / heel / side fillet goals of the package family and density level.
//!
//! [`Profile::RefEda`] (default) uses the tolerances, rounding and heel goals the reference tool's own IPC wizard
//! applies – fitted on its batch output (123 footprints, see `tests/refeda_wizard.rs`, local oracle); [`Profile::Ipc`]
//! is the plain table maths (Z / X rounded up, G down to 0.05 mm). [`to_board`] turns a result into the free
//! primitives of a library footprint (top pads, silkscreen, Mechanical 13 assembly, Mechanical 15 courtyard – the
//! reference wizard's layers).

pub mod batch;
pub mod validate;
pub use batch::{parse_batch_csv, BatchRow};
pub use validate::{try_generate, try_land, validate_package, DimError, MAX_DIM};

/// A dimension with its tolerance (mm). `Range::nom(v)` = no tolerance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub fn new(a: f64, b: f64) -> Range {
        Range {
            min: a.min(b),
            max: a.max(b),
        }
    }
    pub fn nom(v: f64) -> Range {
        Range { min: v, max: v }
    }
    pub fn mid(&self) -> f64 {
        (self.min + self.max) / 2.0
    }
    pub fn tol(&self) -> f64 {
        self.max - self.min
    }
}

/// IPC density level: M (most material), N (nominal), L (least).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    Most,
    #[default]
    Nominal,
    Least,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Most, Density::Nominal, Density::Least];
    fn ix(self) -> usize {
        match self {
            Density::Most => 0,
            Density::Nominal => 1,
            Density::Least => 2,
        }
    }
    /// IPC name suffix letter.
    pub fn letter(self) -> char {
        ['M', 'N', 'L'][self.ix()]
    }
    pub fn label(self) -> &'static str {
        ["Most (M)", "Nominal (N)", "Least (L)"][self.ix()]
    }
    /// From the IPC letter (M / N / L, also the reference's batch files).
    pub fn from_letter(s: &str) -> Option<Density> {
        match s.trim().to_ascii_uppercase().as_str() {
            "M" | "A" => Some(Density::Most),
            "N" | "B" => Some(Density::Nominal),
            "L" | "C" => Some(Density::Least),
            _ => None,
        }
    }
}

/// Fillet-goal family (IPC-7351B tables 3-2 … 3-22, values as commonly published – UNVERIFIED against the standard
/// text; the reference wizard's output is the proof that matters, see the tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilletFamily {
    /// Rectangular / square-end chips 1608 (0603) and larger.
    ChipGe0603,
    /// Chips smaller than 1608.
    ChipLt0603,
    /// SOIC, SOP, SOT, QFP (gull-wing leads).
    GullWing,
    /// QFN, SON, DFN (bottom-only terminations).
    NoLead,
    Melf,
}

/// Toe / heel / side fillet goals (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fillets {
    pub toe: f64,
    pub heel: f64,
    pub side: f64,
}

pub fn fillets(f: FilletFamily, d: Density, pitch: Option<f64>) -> Fillets {
    let i = d.ix();
    let (toe, heel, side): ([f64; 3], [f64; 3], [f64; 3]) = match f {
        FilletFamily::ChipGe0603 => ([0.55, 0.35, 0.15], [0.0; 3], [0.05, 0.0, -0.05]),
        FilletFamily::ChipLt0603 => ([0.30, 0.20, 0.10], [0.0; 3], [0.05, 0.0, -0.05]),
        FilletFamily::GullWing => {
            let side = if pitch.is_some_and(|p| p <= 0.625) {
                [0.01, -0.02, -0.04]
            } else {
                [0.05, 0.03, 0.01]
            };
            ([0.55, 0.35, 0.15], [0.45, 0.35, 0.25], side)
        }
        FilletFamily::NoLead => ([0.40, 0.30, 0.20], [0.0; 3], [-0.04; 3]),
        FilletFamily::Melf => ([0.60, 0.40, 0.20], [0.20, 0.10, 0.02], [0.10, 0.05, 0.01]),
    };
    Fillets {
        toe: toe[i],
        heel: heel[i],
        side: side[i],
    }
}

/// Courtyard excess around pads and body per density (IPC-7351B: 0.5 / 0.25 / 0.1 mm; chips smaller than 0603:
/// 0.2 / 0.15 / 0.1 – both as the reference wizard writes them).
pub fn courtyard_excess(d: Density) -> f64 {
    [0.5, 0.25, 0.1][d.ix()]
}

fn courtyard_excess_small_chip(d: Density) -> f64 {
    [0.2, 0.15, 0.1][d.ix()]
}

/// Which maths: the reference wizard's (default) or the plain IPC table maths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    #[default]
    RefEda,
    Ipc,
}

/// Rounding of Z / G / X to `step` mm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rounding {
    /// Z, G, X to the nearest step.
    Nearest,
    /// Raw value to 0.01 first, then Z / X up, G down.
    TwoStepUpDown,
    /// Z / X up, G down.
    UpDown,
    /// Z / X: raw value to the nearest 0.01 first, then up; G: raw value up to 0.01 first, then down.
    TwoStepUpCeilDown,
    /// Z, G, X to the nearest 0.01 mm (no 0.05 grid).
    Nearest001,
    /// Z, G, X to the nearest 0.02 mm.
    Nearest002,
}

/// Wizard settings of one package kind (the reference wizard's batch output fitted, R20261026T1941 W54).
#[derive(Debug, Clone, Copy)]
struct WizardSet {
    f: f64,
    p: f64,
    round: Rounding,
    heel: Option<f64>,
    /// Fabrication tolerance used for the pad width X only (`None` = `f`).
    fx: Option<f64>,
}

/// Package kind as the land maths sees it (selects fillets and the wizard settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandKind {
    ChipResistor,
    /// Every other two-terminal chip (capacitor, diode, LED, fuse) 0603 and larger.
    Chip,
    /// Chip inductors 0603 and larger (the reference wizard: F = P = 0.1, to 0.01 mm).
    ChipFine,
    /// Every non-resistor chip smaller than 0603, inductors included (F = P = 0.1, to 0.02 mm – RefEDA held-out
    /// C0201: G 0.168 -> 0.16; the earlier set's 0402-size C / L rows land on the 0.02 grid as well).
    ChipSmall,
    Melf,
    GullWing,
    /// Gull-wing SOT-23-family packages with a pitch below 0.95 mm (SC-70 / SOT-363): heel goal 0.05.
    GullWingSmallSot,
    NoLead,
}

fn wizard_set(k: LandKind) -> WizardSet {
    match k {
        LandKind::ChipResistor => WizardSet {
            f: 0.05,
            p: 0.025,
            round: Rounding::Nearest,
            heel: None,
            fx: None,
        },
        // RefEDA held-out 2 (C1812 N: G 3.0919 -> 3.10) while the fit set keeps 1.7304 -> 1.70: G is ceiled to 0.01
        // before it is rounded down
        LandKind::Chip => WizardSet {
            f: 0.05,
            p: 0.025,
            round: Rounding::TwoStepUpCeilDown,
            heel: None,
            fx: None,
        },
        // RefEDA MELF pad width: F = 0.1 in X (Z / G keep 0.05). Fits all 13 MELF rows (W54 fit, held-out 1 + 2);
        // only MiniMELF L (D 1.5-1.6, X 1.70 not 1.65) tells it apart from 0.05 – UNVERIFIED beyond that row
        LandKind::Melf => WizardSet {
            f: 0.05,
            p: 0.025,
            round: Rounding::TwoStepUpDown,
            heel: None,
            fx: Some(0.1),
        },
        LandKind::ChipFine => WizardSet {
            f: 0.1,
            p: 0.1,
            round: Rounding::Nearest001,
            heel: None,
            fx: None,
        },
        LandKind::ChipSmall => WizardSet {
            f: 0.1,
            p: 0.1,
            round: Rounding::Nearest002,
            heel: None,
            fx: None,
        },
        LandKind::GullWing => WizardSet {
            f: 0.1,
            p: 0.1,
            round: Rounding::Nearest,
            heel: Some(0.25),
            fx: None,
        },
        // RefEDA held-out 2 (SC70-6 N: G 0.95 instead of 0.55) – single sample, UNVERIFIED
        LandKind::GullWingSmallSot => WizardSet {
            f: 0.1,
            p: 0.1,
            round: Rounding::Nearest,
            heel: Some(0.05),
            fx: None,
        },
        LandKind::NoLead => WizardSet {
            f: 0.05,
            p: 0.025,
            round: Rounding::Nearest,
            heel: Some(0.0),
            fx: None,
        },
    }
}

/// Result of the land maths for one pair of opposite terminals (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Land {
    pub z: f64,
    pub g: f64,
    pub x: f64,
    /// Unrounded Z / G / X.
    pub raw: (f64, f64, f64),
    pub fillets: Fillets,
}

impl Land {
    /// Pad length along the terminal axis.
    pub fn pad_length(&self) -> f64 {
        r4((self.z - self.g) / 2.0)
    }
    pub fn pad_width(&self) -> f64 {
        self.x
    }
    /// Distance between the two pad centres.
    pub fn centre_distance(&self) -> f64 {
        r4((self.z + self.g) / 2.0)
    }
}

fn r4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

fn up(v: f64, step: f64) -> f64 {
    r4(((v / step * 1e6).round() / 1e6).ceil() * step)
}

fn down(v: f64, step: f64) -> f64 {
    r4(((v / step * 1e6).round() / 1e6).floor() * step)
}

fn nearest(v: f64, step: f64) -> f64 {
    r4((v / step).round() * step)
}

const STEP: f64 = 0.05;

/// Length of a MELF diode's cathode band (assembly fill) as a fraction of the body length L max – the reference wizard's
/// fit set: 0.49765 / 3.7, 0.807 / 6.0, 0.2959 / 2.2 = 0.1345 exactly.
pub const MELF_BAND: f64 = 0.1345;

/// Exposed-pad side (mm) above which the reference wizard splits the paste into two openings along that axis. Seen:
/// 1.6 / 1.7 / 2.1 mm → one, 2.15 … 7.15 mm → two (held-out sets 1–3 + fit QFN16: 17 pads); the threshold lies
/// between 2.1 and 2.15 – 2.125 is the middle of that gap, UNVERIFIED (as is "never more than two").
pub const EP_PASTE_SPLIT_ABOVE: f64 = 2.125;

/// The reference wizard's paste array on an exposed pad of extent `w` × `h` (mm, as placed): `nx` × `ny` rectangular
/// openings (two along a side longer than [`EP_PASTE_SPLIT_ABOVE`], else one) with ONE gap `m` between the openings
/// and to the pad edge on every side, together 40 % of the pad area: (w − (nx+1)m)(h − (ny+1)m) = 0.4·w·h. Order as
/// RefEDA writes them: columns from +x to −x, in each column −y to +y. `None` = a single opening (the pad's own paste
/// expansion, [`exposed_pad_paste`]). Fits all 15 array pads of the held-out sets 1–3 to 1e-4 mm.
pub fn exposed_pad_paste_array(w: f64, h: f64) -> Option<Vec<GenFill>> {
    let n = |s: f64| if s > EP_PASTE_SPLIT_ABOVE { 2usize } else { 1 };
    let (nx, ny) = (n(w), n(h));
    if nx == 1 && ny == 1 {
        return None;
    }
    let (a, b) = ((nx + 1) as f64, (ny + 1) as f64);
    let k = a * h + b * w;
    let m = (k - (k * k - 4.0 * a * b * 0.6 * w * h).sqrt()) / (2.0 * a * b);
    let (sx, sy) = ((w - a * m) / nx as f64, (h - b * m) / ny as f64);
    let mut out = Vec::with_capacity(nx * ny);
    for i in (0..nx).rev() {
        let x1 = -w / 2.0 + m + i as f64 * (sx + m);
        for j in 0..ny {
            let y1 = -h / 2.0 + m + j as f64 * (sy + m);
            out.push(GenFill {
                layer: FillLayer::Paste,
                x1,
                y1,
                x2: x1 + sx,
                y2: y1 + sy,
            });
        }
    }
    Some(out)
}

/// Minimum copper gap between the peripheral pads and the exposed pad of a no-lead package (RefEDA wizard).
pub const EP_CLEARANCE: f64 = 0.2;

/// Largest distance from the body edge (E max) to the inner edge of a dual-row gull-wing pad (RefEDA wizard,
/// single-sample fit).
pub const WIDE_BODY_HEEL: f64 = 0.075;

/// The land for terminal span `l`, terminal length `t`, terminal width `w`.
#[allow(clippy::too_many_arguments)]
pub fn land(
    l: Range,
    t: Range,
    w: Range,
    kind: LandKind,
    family: FilletFamily,
    d: Density,
    pitch: Option<f64>,
    profile: Profile,
) -> Land {
    let mut j = fillets(family, d, pitch);
    let (f, p, round, fx) = match profile {
        Profile::RefEda => {
            let s = wizard_set(kind);
            if let Some(h) = s.heel {
                j.heel = h;
            }
            // RefEDA held-out 3 (SOT-363 L: G 0.70, i.e. heel 0.25 like every other gull wing) while the M / N rows
            // (SC70-6 N, SC70-5 N, SC70-3 M) keep 0.05 – 4 samples, UNVERIFIED beyond them
            if kind == LandKind::GullWingSmallSot && d == Density::Least {
                j.heel = 0.25;
            }
            (s.f, s.p, s.round, s.fx.unwrap_or(s.f))
        }
        Profile::Ipc => (0.05, 0.025, Rounding::UpDown, 0.05),
    };
    let (cl, ct, cw) = (l.tol(), t.tol(), w.tol());
    let (smin, smax) = (l.min - 2.0 * t.max, l.max - 2.0 * t.min);
    let cs = (cl * cl + 2.0 * ct * ct).sqrt();
    let smax_r = smax - ((smax - smin) - cs) / 2.0;
    let z = l.min + 2.0 * j.toe + (cl * cl + f * f + p * p).sqrt();
    let g = smax_r - 2.0 * j.heel - (cs * cs + f * f + p * p).sqrt();
    let x = w.min + 2.0 * j.side + (cw * cw + fx * fx + p * p).sqrt();
    let (zr, gr, xr) = match round {
        Rounding::Nearest => (nearest(z, STEP), nearest(g, STEP), nearest(x, STEP)),
        Rounding::TwoStepUpDown => {
            let c = |v: f64| (v * 100.0).round() / 100.0;
            (up(c(z), STEP), down(c(g), STEP), up(c(x), STEP))
        }
        Rounding::UpDown => (up(z, STEP), down(g, STEP), up(x, STEP)),
        Rounding::TwoStepUpCeilDown => {
            let c = |v: f64| (v * 100.0).round() / 100.0;
            (up(c(z), STEP), down(up(g, 0.01), STEP), up(c(x), STEP))
        }
        Rounding::Nearest001 => (nearest(z, 0.01), nearest(g, 0.01), nearest(x, 0.01)),
        Rounding::Nearest002 => (nearest(z, 0.02), nearest(g, 0.02), nearest(x, 0.02)),
    };
    Land {
        z: zr,
        g: gr.max(0.0),
        x: xr,
        raw: (z, g, x),
        fillets: j,
    }
}

/// Copper shape of a generated pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadForm {
    /// Circle, or obround when the sides differ.
    Round,
    Rect,
    /// Corner radius in percent of half the shorter side.
    RoundedRect(u8),
}

/// One generated SMD pad (top layer), mm / degrees. `size_x` / `size_y` are the pad's own axes before `rotation` –
/// the way the reference wizard stores them (side pads: width × length, rotated 90° on the left / right rows).
#[derive(Debug, Clone, PartialEq)]
pub struct GenPad {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub size_x: f64,
    pub size_y: f64,
    pub rotation: f64,
    pub form: PadForm,
    /// Manual paste-mask expansion (mm, negative = smaller opening); `None` = from the rules.
    pub paste: Option<f64>,
}

/// Paste-mask expansion of an exposed pad as the reference wizard writes it: the opening keeps 40 % of the pad area,
/// shrunk by the same amount on every side – (X + 2e)(Y + 2e) = 0.4 X Y (fitted on its QFN-16 1.7 × 1.7 pad:
/// −0.31241 mm; non-square pads UNVERIFIED).
pub fn exposed_pad_paste(x: f64, y: f64) -> f64 {
    let s = x + y;
    (-s + (s * s - 4.0 * 0.6 * x * y).sqrt()) / 4.0
}

impl GenPad {
    /// Extent along X / Y after the rotation (90° steps).
    pub fn extent(&self) -> (f64, f64) {
        if ((self.rotation / 90.0).round() as i64).rem_euclid(2) == 1 {
            (self.size_y, self.size_x)
        } else {
            (self.size_x, self.size_y)
        }
    }
}

/// Layer of a generated line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineLayer {
    /// Top overlay (silkscreen).
    Silk,
    /// Assembly outline (the reference wizard: Mechanical 13).
    Assembly,
    /// Courtyard (the reference wizard: Mechanical 15).
    Courtyard,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenLine {
    pub layer: LineLayer,
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub width: f64,
}

/// A full circle (pin-1 marker), mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenArc {
    pub layer: LineLayer,
    pub centre: (f64, f64),
    pub radius: f64,
    pub width: f64,
}

/// Layer of a generated fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillLayer {
    /// Top paste (exposed-pad paste array).
    #[default]
    Paste,
    /// Assembly drawing, Mechanical 13 (MELF diode cathode band).
    Assembly,
}

/// A rectangular fill record, mm – the reference wizard's paste array on a large exposed pad (top paste) and the
/// cathode band of a MELF diode (assembly layer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenFill {
    pub layer: FillLayer,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// Shape of a generated 3D body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyShape {
    /// Extruded rectangle `rect` between `standoff` and `overall`.
    Box,
    /// Cylinder lying along X over `rect.0 ..= rect.2` (MELF parts); radius = half the rectangle's Y extent, axis at
    /// `standoff + radius` above the board.
    CylinderX,
}

/// A simple 3D body as the reference wizard writes it (mechanical 13, no STEP model), mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenBody {
    pub shape: BodyShape,
    /// x0, y0, x1, y1 (x0 < x1, y0 < y1).
    pub rect: (f64, f64, f64, f64),
    pub standoff: f64,
    pub overall: f64,
    /// 0xBBGGRR like the reference tool stores colours.
    pub colour: u32,
}

impl GenBody {
    fn boxed(x0: f64, y0: f64, x1: f64, y1: f64, standoff: f64, overall: f64, colour: u32) -> Self {
        GenBody {
            shape: BodyShape::Box,
            rect: (r4(x0), r4(y0), r4(x1), r4(y1)),
            standoff,
            overall,
            colour,
        }
    }
    fn cylinder(x0: f64, x1: f64, radius: f64, standoff: f64, colour: u32) -> Self {
        GenBody {
            shape: BodyShape::CylinderX,
            rect: (r4(x0), r4(-radius), r4(x1), r4(radius)),
            standoff,
            overall: standoff + 2.0 * radius,
            colour,
        }
    }
    /// Cylinder radius (0 for a box).
    pub fn radius(&self) -> f64 {
        match self.shape {
            BodyShape::Box => 0.0,
            BodyShape::CylinderX => (self.rect.3 - self.rect.1) / 2.0,
        }
    }
}

/// Body colours of the reference wizard (0xBBGGRR): metal terminals, chip body, MELF glass body, IC body / band.
const COL_METAL: u32 = 0xC0C0C0;
const COL_CHIP: u32 = 0xB5C9CF;
const COL_GLASS: u32 = 0xFFFFF0;
const COL_IC: u32 = 0x808080;

/// A generated footprint (origin = body centre).
#[derive(Debug, Clone, PartialEq)]
pub struct GenFootprint {
    pub name: String,
    pub description: String,
    pub pads: Vec<GenPad>,
    pub lines: Vec<GenLine>,
    /// Pin-1 markers (silkscreen dot, assembly circle) of multi-pin packages.
    pub arcs: Vec<GenArc>,
    /// 3D bodies (extruded boxes / MELF cylinders) as the reference wizard adds them.
    pub bodies: Vec<GenBody>,
    /// Separate top-paste openings (exposed-pad paste array); empty for most packages.
    pub fills: Vec<GenFill>,
    /// Body extent X × Y (mm, maximum).
    pub body: (f64, f64),
    /// Height (mm, maximum).
    pub height: f64,
    pub land: Land,
}

/// The package forms of the wizard.
#[derive(Debug, Clone, PartialEq)]
pub enum Package {
    /// Two-terminal chip. `l` = body length (= terminal span), `w` = body width, `t` = end-cap length.
    Chip {
        kind: ChipKind,
        l: Range,
        w: Range,
        t: Range,
        h: Range,
    },
    /// MELF: `l` length, `d` diameter, `t` end-cap length.
    Melf {
        kind: ChipKind,
        l: Range,
        d: Range,
        t: Range,
    },
    /// Two rows of gull-wing leads (SOIC / SOP / TSSOP / SOT-23). `span` = lead tip to lead tip, `foot` = foot
    /// length, `lead` = lead width, `body_len` = body along the rows, `body_wid` = body across, `positions` =
    /// pin positions present in the 2 × n frame (`None` = all; SOT-23-3 = [1, 3, 5]).
    DualRow {
        pins: usize,
        pitch: f64,
        span: Range,
        foot: Range,
        lead: Range,
        body_len: Range,
        body_wid: Range,
        h: Range,
        /// Standoff A1 (body bottom above the board), mm.
        standoff: f64,
        positions: Option<Vec<usize>>,
        prefix: String,
    },
    /// Square quad package: QFP (gull-wing) or QFN (no lead, optional exposed pad `ep` X × Y).
    Quad {
        pins: usize,
        pitch: f64,
        span: Range,
        foot: Range,
        lead: Range,
        body: Range,
        h: Range,
        /// Standoff A1 (body bottom above the board), mm.
        standoff: f64,
        no_lead: bool,
        ep: Option<(f64, f64)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipKind {
    Resistor,
    Capacitor,
    Inductor,
    Diode,
    Led,
    Fuse,
}

impl ChipKind {
    pub const ALL: [ChipKind; 6] = [
        ChipKind::Resistor,
        ChipKind::Capacitor,
        ChipKind::Inductor,
        ChipKind::Diode,
        ChipKind::Led,
        ChipKind::Fuse,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ChipKind::Resistor => "Resistor",
            ChipKind::Capacitor => "Capacitor",
            ChipKind::Inductor => "Inductor",
            ChipKind::Diode => "Diode",
            ChipKind::Led => "LED",
            ChipKind::Fuse => "Fuse",
        }
    }
    fn chip_prefix(self) -> &'static str {
        match self {
            ChipKind::Resistor => "RESC",
            ChipKind::Capacitor => "CAPC",
            ChipKind::Inductor => "INDC",
            ChipKind::Diode => "DIOC",
            ChipKind::Led => "LEDC",
            ChipKind::Fuse => "FUSC",
        }
    }
}

fn hund(v: f64) -> String {
    format!("{}", (v * 100.0).round() as i64)
}

/// Line widths and gaps of the generated graphics (mm) – the reference wizard's batch output (W54): silk 0.127 on the
/// body outline, assembly 0.1 = body (maximum), courtyard 0.05 around pads + body plus the excess, a 0.1 centre cross
/// on the courtyard layer (half length min(0.5, half the smaller body side)).
const SILK_W: f64 = 0.127;
const ASSY_W: f64 = 0.1;
const CY_W: f64 = 0.05;
const CROSS_W: f64 = 0.1;
/// Silkscreen keeps this far from copper (pad edge to line edge).
const SILK_GAP: f64 = 0.2;

fn rect_lines(layer: LineLayer, hx: f64, hy: f64, width: f64) -> Vec<GenLine> {
    let c = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
    (0..4)
        .map(|i| GenLine {
            layer,
            a: c[i],
            b: c[(i + 1) % 4],
            width,
        })
        .collect()
}

/// Segments of an axis-aligned rectangle outline that stay `gap` away from every pad (line edge to pad edge).
fn silk_outline(hx: f64, hy: f64, pads: &[GenPad], corner_min: f64) -> Vec<GenLine> {
    let boxes: Vec<(f64, f64, f64, f64)> = pads
        .iter()
        .map(|p| {
            let (ex, ey) = p.extent();
            let m = SILK_GAP + SILK_W / 2.0;
            (
                p.x - ex / 2.0 - m,
                p.y - ey / 2.0 - m,
                p.x + ex / 2.0 + m,
                p.y + ey / 2.0 + m,
            )
        })
        .collect();
    let mut out = Vec::new();
    let edges = [
        ((-hx, -hy), (hx, -hy)),
        ((hx, -hy), (hx, hy)),
        ((hx, hy), (-hx, hy)),
        ((-hx, hy), (-hx, -hy)),
    ];
    for (a, b) in edges {
        // parameter intervals along a→b blocked by pad boxes
        let mut cuts: Vec<(f64, f64)> = Vec::new();
        for &(x0, y0, x1, y1) in &boxes {
            if a.1 == b.1 {
                // horizontal
                if a.1 >= y0 && a.1 <= y1 {
                    let (t0, t1) = ((x0 - a.0) / (b.0 - a.0), (x1 - a.0) / (b.0 - a.0));
                    cuts.push((t0.min(t1), t0.max(t1)));
                }
            } else if a.0 >= x0 && a.0 <= x1 {
                let (t0, t1) = ((y0 - a.1) / (b.1 - a.1), (y1 - a.1) / (b.1 - a.1));
                cuts.push((t0.min(t1), t0.max(t1)));
            }
        }
        cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let mut t = 0.0f64;
        // the reference wizard keeps every piece between the two terminals of a 2-pad part; on multi-pin packages it
        // drops pieces shorter than 0.3 mm between neighbouring pins (0.143–0.19 dropped, 0.77 kept); corner pieces
        // stay (0.055–0.095 kept on SOIC) except on SOT-23 (0.07 dropped) – `corner_min`
        let multi = pads.len() > 2;
        let mut push = |t0: f64, t1: f64| {
            let interior = t0 > 0.0 && t1 < 1.0;
            let min = match (multi, interior) {
                (false, _) => 0.001,
                (true, true) => 0.3,
                (true, false) => corner_min,
            };
            if (t1 - t0) * len >= min {
                let p = |t: f64| (r4(a.0 + (b.0 - a.0) * t), r4(a.1 + (b.1 - a.1) * t));
                out.push(GenLine {
                    layer: LineLayer::Silk,
                    a: p(t0),
                    b: p(t1),
                    width: SILK_W,
                });
            }
        };
        for (c0, c1) in cuts {
            if c0 > t {
                push(t, c0.min(1.0));
            }
            t = t.max(c1);
            if t >= 1.0 {
                break;
            }
        }
        if t < 1.0 {
            push(t, 1.0);
        }
    }
    out
}

fn graphics(body: (f64, f64), pads: &[GenPad], excess: f64) -> Vec<GenLine> {
    graphics_with(body, pads, excess, 0.001)
}

fn graphics_with(body: (f64, f64), pads: &[GenPad], excess: f64, corner_min: f64) -> Vec<GenLine> {
    let (bx, by) = (body.0 / 2.0, body.1 / 2.0);
    let mut lines = silk_outline(
        r4(bx + SILK_W / 2.0),
        r4(by + SILK_W / 2.0),
        pads,
        corner_min,
    );
    lines.extend(rect_lines(LineLayer::Assembly, bx, by, ASSY_W));
    // courtyard: pads + body plus the excess
    let (mut x1, mut y1) = (bx, by);
    for p in pads {
        let (ex, ey) = p.extent();
        x1 = x1.max(p.x.abs() + ex / 2.0);
        y1 = y1.max(p.y.abs() + ey / 2.0);
    }
    let e = excess;
    lines.extend(rect_lines(
        LineLayer::Courtyard,
        r4(x1 + e),
        r4(y1 + e),
        CY_W,
    ));
    let c = r4(0.5f64.min(bx.min(by)));
    lines.push(GenLine {
        layer: LineLayer::Courtyard,
        a: (0.0, -c),
        b: (0.0, c),
        width: CROSS_W,
    });
    lines.push(GenLine {
        layer: LineLayer::Courtyard,
        a: (-c, 0.0),
        b: (c, 0.0),
        width: CROSS_W,
    });
    lines
}

/// Cathode mark of a polarised two-terminal part (the reference wizard, MELF diodes): a silkscreen triangle above the
/// outer end of pad 1 (the cathode), pointing outwards – apex at the pad's outer edge, base 0.19 mm inside, 0.38 high.
fn cathode_mark(p1: &GenPad) -> Vec<GenLine> {
    let (ex, ey) = p1.extent();
    let w2 = SILK_W / 2.0;
    let outer = p1.x - ex / 2.0;
    let (ax, bx) = (r4(outer + w2), r4(outer + w2 + 0.19));
    let cy = r4(p1.y + ey / 2.0 + SILK_GAP + w2 + 0.19);
    let (lo, hi) = (r4(cy - 0.19), r4(cy + 0.19));
    [
        ((ax, cy), (bx, lo)),
        ((bx, lo), (bx, hi)),
        ((ax, cy), (bx, hi)),
    ]
    .into_iter()
    .map(|(a, b)| GenLine {
        layer: LineLayer::Silk,
        a,
        b,
        width: SILK_W,
    })
    .collect()
}

/// Assembly pin-1 circle of the reference wizard: inside the body corner of pin 1, its outer edge 0.35 mm from both
/// body edges; size by the smaller body side (fitted on the oracle: < 2 mm → dot r 0.0625 / w 0.125 (sides 0.9 – 1.75
/// seen), < 6 mm → circle r 0.25 / w 0.1 (2.7 – 5.0 seen), else r 0.5 / w 0.1 (7.1 seen); the thresholds between
/// the seen sizes are UNVERIFIED).
fn assembly_mark(body: (f64, f64)) -> GenArc {
    let side = body.0.min(body.1);
    let (r, w) = if side < 2.0 {
        (0.0625, 0.125)
    } else if side < 6.0 {
        (0.25, ASSY_W)
    } else {
        (0.5, ASSY_W)
    };
    let inset = r + w / 2.0 + 0.35;
    GenArc {
        layer: LineLayer::Assembly,
        centre: (r4(-body.0 / 2.0 + inset), r4(body.1 / 2.0 - inset)),
        radius: r,
        width: w,
    }
}

/// Pin-1 markers of multi-pin packages (the reference wizard's look, fitted on its output): a silkscreen dot above the
/// outer end of pad 1 – r 0.0625 / w 0.125 with a 0.2 gap to the pad, on bodies ≥ 6 mm r 0.125 / w 0.25 with a 0.3
/// gap (QFP); on no-lead packages (the pad reaches past the silkscreen corner) the dot sits 0.15 outside the silkscreen
/// outline instead – and the assembly circle ([`assembly_mark`]).
fn pin1_marks(body: (f64, f64), pads: &[GenPad], no_lead: bool) -> Vec<GenArc> {
    let Some(p1) = pads.iter().find(|p| p.name == "1") else {
        return Vec::new();
    };
    let (ex, ey) = p1.extent();
    let big = body.0.min(body.1) >= 6.0;
    let (r, w, gap) = if big {
        (0.125, 0.25, SILK_GAP + 0.1)
    } else {
        (0.0625, 0.125, SILK_GAP)
    };
    let outer = r + w / 2.0;
    let x = if no_lead {
        -(body.0 / 2.0 + SILK_W) - 0.15 - outer
    } else {
        p1.x - ex / 2.0 + outer
    };
    vec![
        GenArc {
            layer: LineLayer::Silk,
            centre: (r4(x), r4(p1.y + ey / 2.0 + gap + outer)),
            radius: r,
            width: w,
        },
        assembly_mark(body),
    ]
}

fn pad(name: String, x: f64, y: f64, sx: f64, sy: f64, rot: f64, form: PadForm) -> GenPad {
    GenPad {
        name,
        x: r4(x),
        y: r4(y),
        size_x: sx,
        size_y: sy,
        rotation: rot,
        form,
        paste: None,
    }
}

/// The reference wizard's rounded corners on chip / MELF pads (percent).
pub const CHIP_CORNER_PCT: u8 = 25;

/// Generate a footprint. `name` = `None` → the IPC-7351B name.
pub fn generate(pkg: &Package, d: Density, profile: Profile, name: Option<&str>) -> GenFootprint {
    match pkg {
        Package::Chip { kind, l, w, t, h } => {
            let fam = if l.max >= 1.45 {
                FilletFamily::ChipGe0603
            } else {
                FilletFamily::ChipLt0603
            };
            let lk = if *kind == ChipKind::Resistor {
                LandKind::ChipResistor
            } else if l.max < 1.45 {
                LandKind::ChipSmall
            } else if *kind == ChipKind::Inductor {
                LandKind::ChipFine
            } else {
                LandKind::Chip
            };
            let ld = land(*l, *t, *w, lk, fam, d, None, profile);
            let c = ld.centre_distance() / 2.0;
            let f = PadForm::RoundedRect(CHIP_CORNER_PCT);
            let pads = vec![
                pad("1".into(), -c, 0.0, ld.pad_length(), ld.x, 0.0, f),
                pad("2".into(), c, 0.0, ld.pad_length(), ld.x, 0.0, f),
            ];
            let ipc = format!(
                "{}{:02}{:02}X{}{}",
                kind.chip_prefix(),
                (l.mid() * 10.0).round() as i64,
                (w.mid() * 10.0).round() as i64,
                hund(h.max),
                d.letter()
            );
            let body = (l.max, w.max);
            let excess = if fam == FilletFamily::ChipLt0603 {
                courtyard_excess_small_chip(d)
            } else {
                courtyard_excess(d)
            };
            GenFootprint {
                name: name.map(str::to_string).unwrap_or(ipc),
                description: format!(
                    "Chip {}, 2-Leads, Body {:.2}x{:.2}mm, IPC-7351B density {}",
                    kind.label(),
                    l.mid(),
                    w.mid(),
                    d.letter()
                ),
                lines: graphics(body, &pads, excess),
                // the reference wizard marks chip inductors from 0603 up (assembly layer only)
                arcs: if *kind == ChipKind::Inductor && fam == FilletFamily::ChipGe0603 {
                    vec![assembly_mark(body)]
                } else {
                    Vec::new()
                },
                pads,
                // end caps (T nominal) + the body between them, full height (the reference wizard's three boxes)
                bodies: {
                    let (x, y, ti) = (l.max / 2.0, w.max / 2.0, l.max / 2.0 - t.mid());
                    vec![
                        GenBody::boxed(ti, -y, x, y, 0.0, h.max, COL_METAL),
                        GenBody::boxed(-x, -y, -ti, y, 0.0, h.max, COL_METAL),
                        GenBody::boxed(-ti, -y, ti, y, 0.0, h.max, COL_CHIP),
                    ]
                },
                body,
                height: h.max,
                land: ld,
                fills: Vec::new(),
            }
        }
        Package::Melf { kind, l, d: dia, t } => {
            let ld = land(
                *l,
                *t,
                *dia,
                LandKind::Melf,
                FilletFamily::Melf,
                d,
                None,
                profile,
            );
            let c = ld.centre_distance() / 2.0;
            let f = PadForm::RoundedRect(CHIP_CORNER_PCT);
            // the reference stores MELF pads as width × length rotated 90°
            let pads = vec![
                pad("1".into(), -c, 0.0, ld.x, ld.pad_length(), 90.0, f),
                pad("2".into(), c, 0.0, ld.x, ld.pad_length(), 90.0, f),
            ];
            let pre = if *kind == ChipKind::Resistor {
                "RES"
            } else {
                "DIO"
            };
            let ipc = format!(
                "{pre}MELF{:02}{:02}{}",
                (l.mid() * 10.0).round() as i64,
                (dia.mid() * 10.0).round() as i64,
                d.letter()
            );
            let body = (l.max, dia.max);
            let mut lines = graphics(body, &pads, courtyard_excess(d));
            if *kind != ChipKind::Resistor {
                lines.extend(cathode_mark(&pads[0]));
            }
            GenFootprint {
                name: name.map(str::to_string).unwrap_or(ipc),
                description: format!(
                    "MELF {}, 2-Leads, Body {:.2}x{:.2}mm, IPC-7351B density {}",
                    kind.label(),
                    l.mid(),
                    dia.mid(),
                    d.letter()
                ),
                lines,
                arcs: Vec::new(),
                // end caps (T max, full diameter), glass body 0.03 thinner standing 0.045 up, diodes: a band 0.6 long
                // starting 0.6 into the body on the pad-1 side (the reference wizard's cylinders)
                bodies: {
                    let (x, r, ti) = (l.max / 2.0, dia.max / 2.0, l.max / 2.0 - t.max);
                    let mut v = vec![
                        GenBody::cylinder(ti, x, r, 0.0, COL_METAL),
                        GenBody::cylinder(-ti, ti, r - 0.03, 0.045, COL_GLASS),
                    ];
                    if *kind != ChipKind::Resistor {
                        v.push(GenBody::cylinder(
                            -ti + 0.6,
                            -ti + 1.2,
                            r - 0.029,
                            0.0435,
                            COL_IC,
                        ));
                    }
                    v.push(GenBody::cylinder(-x, -ti, r, 0.0, COL_METAL));
                    v
                },
                pads,
                body,
                height: dia.max,
                land: ld,
                // diodes: the cathode band on the assembly layer – a fill from the pad-1 body end, MELF_BAND × L max
                // long, full diameter (RefEDA fit set M0 / M1 / M2 D at every density)
                fills: if *kind == ChipKind::Resistor {
                    Vec::new()
                } else {
                    let (x, r) = (l.max / 2.0, dia.max / 2.0);
                    vec![GenFill {
                        layer: FillLayer::Assembly,
                        x1: -x,
                        y1: -r,
                        x2: -x + MELF_BAND * l.max,
                        y2: r,
                    }]
                },
            }
        }
        Package::DualRow {
            pins,
            pitch,
            span,
            foot,
            lead,
            body_len,
            body_wid,
            h,
            standoff,
            positions,
            prefix,
        } => {
            let lk = if prefix == "SOT" && *pitch < 0.9 {
                LandKind::GullWingSmallSot
            } else {
                LandKind::GullWing
            };
            let mut ld = land(
                *span,
                *foot,
                *lead,
                lk,
                FilletFamily::GullWing,
                d,
                Some(*pitch),
                profile,
            );
            // RefEDA: on a wide body the inner pad edges stay within WIDE_BODY_HEEL of the body (G <= E max + 2 x
            // 0.075; toe edge Z unchanged, the pad gets longer) – fitted on one held-out row (SOP-8 wide), UNVERIFIED
            if profile == Profile::RefEda {
                let g_max = r4(body_wid.max + 2.0 * WIDE_BODY_HEEL);
                if ld.g > g_max {
                    ld.g = g_max;
                }
            }
            let want: Vec<usize> = positions.clone().unwrap_or_else(|| (1..=*pins).collect());
            let frame = want.iter().copied().max().unwrap_or(0).max(*pins);
            let rows = frame.div_ceil(2);
            let c = ld.centre_distance() / 2.0;
            let pos = |n: usize| -> (f64, f64) {
                if n <= rows {
                    let i = (n - 1) as f64;
                    (-c, (rows as f64 - 1.0) / 2.0 * pitch - i * pitch)
                } else {
                    let i = (2 * rows - n) as f64;
                    (c, (rows as f64 - 1.0) / 2.0 * pitch - i * pitch)
                }
            };
            let pads: Vec<GenPad> = want
                .iter()
                .enumerate()
                .map(|(k, &n)| {
                    let (x, y) = pos(n);
                    pad(
                        (k + 1).to_string(),
                        x,
                        y,
                        ld.x,
                        ld.pad_length(),
                        90.0,
                        PadForm::Round,
                    )
                })
                .collect();
            let ipc = format!(
                "{prefix}{}P{}X{}-{}{}",
                hund(*pitch),
                hund(span.mid()),
                hund(h.max),
                pads.len(),
                d.letter()
            );
            let body = (body_wid.max, body_len.max);
            GenFootprint {
                name: name.map(str::to_string).unwrap_or(ipc),
                description: format!(
                    "{prefix}, {}-Leads, Pitch {pitch}mm, Body {:.2}x{:.2}mm, IPC-7351B density {}",
                    pads.len(),
                    body_len.mid(),
                    body_wid.mid(),
                    d.letter()
                ),
                lines: graphics_with(
                    body,
                    &pads,
                    courtyard_excess(d),
                    if prefix == "SOT" { 0.3 } else { 0.001 },
                ),
                arcs: pin1_marks(body, &pads, false),
                bodies: vec![GenBody::boxed(
                    -body.0 / 2.0,
                    -body.1 / 2.0,
                    body.0 / 2.0,
                    body.1 / 2.0,
                    *standoff,
                    h.max,
                    COL_IC,
                )],
                pads,
                body,
                height: h.max,
                land: ld,
                fills: Vec::new(),
            }
        }
        Package::Quad {
            pins,
            pitch,
            span,
            foot,
            lead,
            body,
            h,
            standoff,
            no_lead,
            ep,
        } => {
            let (lk, fam) = if *no_lead {
                (LandKind::NoLead, FilletFamily::NoLead)
            } else {
                (LandKind::GullWing, FilletFamily::GullWing)
            };
            let mut ld = land(*span, *foot, *lead, lk, fam, d, Some(*pitch), profile);
            // RefEDA: "Peripheral pad is trimmed to maintain pads clearance" – the inner edge of the peripheral pads
            // keeps EP_CLEARANCE to the exposed pad (toe edge Z unchanged, the pad gets shorter)
            if let (Some((ex, ey)), Profile::RefEda) = (ep, profile) {
                let g_min = r4(ex.max(*ey) + 2.0 * EP_CLEARANCE);
                if ld.g < g_min {
                    ld.g = g_min;
                }
            }
            let n = pins / 4;
            let c = ld.centre_distance() / 2.0;
            let (w, l) = (ld.x, ld.pad_length());
            let mut pads = Vec::with_capacity(pins + 1);
            for side in 0..4 {
                for i in 0..n {
                    let o = (n as f64 - 1.0) / 2.0 * pitch - i as f64 * pitch;
                    let num = (1 + side * n + i).to_string();
                    pads.push(match side {
                        0 => pad(num, -c, o, w, l, 90.0, PadForm::Round), // left, top → bottom
                        1 => pad(num, -o, -c, w, l, 0.0, PadForm::Round), // bottom, left → right
                        2 => pad(num, c, -o, w, l, 90.0, PadForm::Round), // right, bottom → top
                        _ => pad(num, o, c, w, l, 0.0, PadForm::Round),   // top, right → left
                    });
                }
            }
            let mut fills_out = Vec::new();
            if let Some((ex, ey)) = ep {
                // RefEDA writes a rectangular exposed pad as D2 x E2 rotated 90° (D2 runs along y), so its extent is
                // E2 in x and D2 in y. A pad with a paste ARRAY (exposed_pad_paste_array) is rotated 90° also when
                // square; a square pad with one opening (the 1.7 mm pads of the fit QFN16 / held-out 2 QFN12) is not.
                let array = exposed_pad_paste_array(*ey, *ex);
                let rot = if (ex - ey).abs() > 1e-9 || array.is_some() {
                    90.0
                } else {
                    0.0
                };
                let mut p = pad(
                    (pins + 1).to_string(),
                    0.0,
                    0.0,
                    *ex,
                    *ey,
                    rot,
                    PadForm::Rect,
                );
                match array {
                    // the pad's own opening is closed (expansion −E2 / 2) and the openings are separate fills
                    Some(f) => {
                        p.paste = Some(-ey / 2.0);
                        fills_out = f;
                    }
                    None => p.paste = Some(exposed_pad_paste(*ex, *ey)),
                }
                pads.push(p);
            }
            let prefix = if *no_lead { "QFN" } else { "QFP" };
            let ipc = format!(
                "{prefix}{}P{}X{}X{}-{}{}",
                hund(*pitch),
                hund(span.mid()),
                hund(span.mid()),
                hund(h.max),
                pads.len(),
                d.letter()
            );
            let b = (body.max, body.max);
            GenFootprint {
                name: name.map(str::to_string).unwrap_or(ipc),
                description: format!(
                    "{prefix}, {}-Leads, Pitch {pitch}mm, Body {:.2}x{:.2}mm, IPC-7351B density {}",
                    pads.len(),
                    body.mid(),
                    body.mid(),
                    d.letter()
                ),
                lines: graphics(b, &pads, courtyard_excess(d)),
                arcs: pin1_marks(b, &pads, *no_lead),
                bodies: vec![GenBody::boxed(
                    -b.0 / 2.0,
                    -b.1 / 2.0,
                    b.0 / 2.0,
                    b.1 / 2.0,
                    *standoff,
                    h.max,
                    COL_IC,
                )],
                pads,
                body: b,
                height: h.max,
                land: ld,
                fills: fills_out,
            }
        }
    }
}

/// Footprint primitives as a board (everything free, footprint origin = board origin), coordinates on the file grid.
pub fn to_board(fp: &GenFootprint) -> tr_model::Board {
    use tr_model::pcb::{PadShape, PadShapeKind};
    use tr_model::units::{from_refeda, mm, to_refeda};
    use tr_model::{Layer, Point, Side};
    let g = |v: f64| from_refeda(to_refeda(mm(v)));
    let mut b = tr_model::BoardBuilder::new(2, mm(1.6));
    b.name(&fp.name);
    for p in &fp.pads {
        let kind = match p.form {
            PadForm::Round => PadShapeKind::Round,
            PadForm::Rect => PadShapeKind::Rect,
            PadForm::RoundedRect(pct) => PadShapeKind::RoundedRect { radius_pct: pct },
        };
        let id = b.add_smd_pad(
            None,
            &p.name,
            Point::new(g(p.x), g(p.y)),
            Layer::Copper(0),
            PadShape::Simple {
                kind,
                size_x: g(p.size_x),
                size_y: g(p.size_y),
                offset: Point::ORIGIN,
            },
            None,
        );
        if let Some(q) = b.pad_mut(id) {
            q.rotation = p.rotation;
            if let Some(e) = p.paste {
                q.paste_mask = tr_model::Expansion::Manual(g(e));
            }
        }
    }
    let layer_of = |l: LineLayer| match l {
        LineLayer::Silk => Layer::Overlay(Side::Top),
        LineLayer::Assembly => Layer::Mechanical(13),
        LineLayer::Courtyard => Layer::Mechanical(15),
    };
    for l in &fp.lines {
        let layer = layer_of(l.layer);
        b.add_track(
            layer,
            Point::new(g(l.a.0), g(l.a.1)),
            Point::new(g(l.b.0), g(l.b.1)),
            g(l.width),
            None,
        );
    }
    for a in &fp.arcs {
        b.add_arc(
            layer_of(a.layer),
            Point::new(g(a.centre.0), g(a.centre.1)),
            g(a.radius),
            0.0,
            360.0,
            g(a.width),
            None,
        );
    }
    for f in &fp.fills {
        b.add_fill(
            match f.layer {
                FillLayer::Paste => Layer::Paste(Side::Top),
                FillLayer::Assembly => Layer::Mechanical(13),
            },
            Point::new(g(f.x1), g(f.y1)),
            Point::new(g(f.x2), g(f.y2)),
            0.0,
            None,
        );
    }
    // 3D bodies as extruded outlines on Mechanical 13 (a MELF cylinder becomes its bounding box here; the library
    // writer gets the exact shapes through `GenBody`)
    for body in &fp.bodies {
        let (x0, y0, x1, y1) = body.rect;
        let id = b.add_body(
            None,
            Layer::Mechanical(13),
            Side::Top,
            tr_model::BodyModel::Extruded,
            Point::new(g((x0 + x1) / 2.0), g((y0 + y1) / 2.0)),
            [0.0; 3],
            0,
        );
        if let Some(x) = b.body_mut(id) {
            x.outline = tr_model::Contour::from_points(vec![
                Point::new(g(x0), g(y1)),
                Point::new(g(x0), g(y0)),
                Point::new(g(x1), g(y0)),
                Point::new(g(x1), g(y1)),
            ]);
            x.standoff = g(body.standoff);
            x.overall = g(body.overall);
        }
    }
    b.build()
}

/// The generated bodies in the library writer's form.
pub fn lib_bodies(fp: &GenFootprint) -> Vec<tr_io_refeda::pcblib::LibBody> {
    use tr_model::units::{from_refeda, mm, to_refeda};
    let g = |v: f64| from_refeda(to_refeda(mm(v)));
    fp.bodies
        .iter()
        .map(|b| tr_io_refeda::pcblib::LibBody {
            rect: (g(b.rect.0), g(b.rect.1), g(b.rect.2), g(b.rect.3)),
            standoff: g(b.standoff),
            overall: g(b.overall),
            colour: b.colour,
            cylinder: b.shape == BodyShape::CylinderX,
        })
        .collect()
}

/// Wizard › Finish: write `fp` (pads, silkscreen / mechanical lines, pin-1 arcs, 3D bodies, parameters) as a new
/// footprint into the PCB library at `path`, whose current bytes are `template` (temp file + read-back check + rename).
pub fn add_to_library(
    fp: &GenFootprint,
    template: &[u8],
    path: &std::path::Path,
) -> Result<(), tr_io_refeda::Error> {
    tr_io_refeda::pcblib::add_pcblib_footprint_with_bodies(
        template,
        &fp.name,
        &fp.description,
        tr_model::units::mm(fp.height),
        &to_board(fp),
        &lib_bodies(fp),
        path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn land_by_hand_ipc_profile() {
        // SOIC-8: span 5.8–6.2, foot 0.4–1.27, lead 0.31–0.51, gull-wing nominal (J_T .35, J_H .35, J_S .03)
        let r = land(
            Range::new(5.8, 6.2),
            Range::new(0.4, 1.27),
            Range::new(0.31, 0.51),
            LandKind::GullWing,
            FilletFamily::GullWing,
            Density::Nominal,
            Some(1.27),
            Profile::Ipc,
        );
        let tol = (0.05f64.powi(2) + 0.025f64.powi(2)).sqrt();
        assert!((r.raw.0 - (5.8 + 0.7 + (0.16 + tol * tol).sqrt())).abs() < 1e-9);
        let cs = (0.4f64.powi(2) + 2.0 * 0.87f64.powi(2)).sqrt();
        let smax = (6.2 - 0.8) - ((6.2 - 0.8) - (5.8 - 2.54) - cs) / 2.0;
        assert!((r.raw.1 - (smax - 0.7 - (cs * cs + tol * tol).sqrt())).abs() < 1e-9);
        assert_eq!((r.z, r.g, r.x), (6.95, 2.95, 0.6));
        assert_eq!((r.pad_length(), r.centre_distance()), (2.0, 4.95));
    }

    #[test]
    fn fine_pitch_side_goal_and_density_order() {
        assert_eq!(
            fillets(FilletFamily::GullWing, Density::Nominal, Some(0.5)).side,
            -0.02
        );
        assert_eq!(
            fillets(FilletFamily::GullWing, Density::Nominal, Some(1.27)).side,
            0.03
        );
        let a = generate(&chip(1.45, 1.75), Density::Most, Profile::RefEda, None);
        let b = generate(&chip(1.45, 1.75), Density::Least, Profile::RefEda, None);
        assert!(a.land.z > b.land.z && a.land.x > b.land.x);
    }

    fn chip(lmin: f64, lmax: f64) -> Package {
        Package::Chip {
            kind: ChipKind::Resistor,
            l: Range::new(lmin, lmax),
            w: Range::new(0.65, 0.95),
            t: Range::new(0.15, 0.45),
            h: Range::new(0.35, 0.55),
        }
    }

    #[test]
    fn names_numbering_and_graphics() {
        let r = generate(&chip(1.45, 1.75), Density::Nominal, Profile::RefEda, None);
        assert_eq!(r.name, "RESC1608X55N");
        let sot = generate(
            &Package::DualRow {
                pins: 3,
                pitch: 0.95,
                span: Range::new(2.1, 2.64),
                foot: Range::new(0.3, 0.55),
                lead: Range::new(0.3, 0.5),
                body_len: Range::new(2.8, 3.04),
                body_wid: Range::new(1.2, 1.4),
                h: Range::nom(1.12),
                standoff: 0.1,
                positions: Some(vec![1, 3, 5]),
                prefix: "SOT".into(),
            },
            Density::Nominal,
            Profile::RefEda,
            None,
        );
        let p: Vec<(f64, f64)> = sot.pads.iter().map(|p| (p.x, p.y)).collect();
        assert!(p[0].0 < 0.0 && p[0].1 > 0.0 && p[1].0 < 0.0 && p[1].1 < 0.0);
        assert!(p[2].0 > 0.0 && p[2].1 == 0.0);
        let qfn = generate(
            &Package::Quad {
                pins: 16,
                pitch: 0.5,
                span: Range::new(2.9, 3.1),
                foot: Range::new(0.3, 0.5),
                lead: Range::new(0.18, 0.3),
                body: Range::new(2.9, 3.1),
                h: Range::nom(1.0),
                standoff: 0.1,
                no_lead: true,
                ep: Some((1.7, 1.7)),
            },
            Density::Nominal,
            Profile::RefEda,
            None,
        );
        assert_eq!(qfn.name, "QFN50P300X300X100-17N");
        assert_eq!(qfn.pads.len(), 17);
        // pin 1 top of the left row, counter-clockwise
        assert!(qfn.pads[0].x < 0.0 && qfn.pads[0].y > 0.0 && qfn.pads[4].y < 0.0);
        // silk never closer than the gap to copper; courtyard encloses all pads
        for l in qfn.lines.iter().filter(|l| l.layer == LineLayer::Silk) {
            for p in &qfn.pads {
                let (ex, ey) = p.extent();
                let near = |q: (f64, f64)| {
                    (q.0 - p.x).abs() < ex / 2.0 + SILK_GAP
                        && (q.1 - p.y).abs() < ey / 2.0 + SILK_GAP
                };
                assert!(
                    !near(l.a) && !near(l.b),
                    "silk {l:?} touches pad {}",
                    p.name
                );
            }
        }
        let cy: Vec<&GenLine> = qfn
            .lines
            .iter()
            .filter(|l| l.layer == LineLayer::Courtyard)
            .collect();
        assert_eq!(cy.len(), 6, "rectangle + centre cross");
        let cx = cy.iter().map(|l| l.a.0.abs()).fold(0.0, f64::max);
        assert!(qfn.pads.iter().all(|p| p.x.abs() + p.extent().0 / 2.0 < cx));
    }

    /// RefEDA held-out 2, C1812 N: raw G 3.0919 is ceiled to 3.10 before the 0.05 round-down (old code: 3.05).
    #[test]
    fn chip_g_ceils_to_001_before_round_down() {
        let c = Package::Chip {
            kind: ChipKind::Capacitor,
            l: Range::new(4.3, 4.7),
            w: Range::new(3.0, 3.4),
            t: Range::new(0.25, 0.75),
            h: Range::nom(1.8),
        };
        let f = generate(&c, Density::Nominal, Profile::RefEda, None);
        assert_eq!((f.land.z, f.land.g, f.land.x), (5.4, 3.1, 3.4));
        assert_eq!((f.pads[1].x, f.pads[1].size_x), (2.125, 1.15));
        // the fit set's 1.7304 still goes down to 1.70
        let c = Package::Chip {
            kind: ChipKind::Capacitor,
            l: Range::new(3.0, 3.2),
            w: Range::new(1.45, 1.75),
            t: Range::new(0.25, 0.75),
            h: Range::nom(0.65),
        };
        assert_eq!(
            generate(&c, Density::Nominal, Profile::RefEda, None).land.g,
            1.7
        );
    }

    /// RefEDA held-out 2, SC70-6 N: SOT family below 0.95 pitch uses heel goal 0.05 (G 0.95; old code 0.55).
    /// Single sample – UNVERIFIED.
    #[test]
    fn small_pitch_sot_heel() {
        let p = Package::DualRow {
            pins: 6,
            pitch: 0.65,
            span: Range::new(1.8, 2.4),
            foot: Range::new(0.26, 0.46),
            lead: Range::new(0.15, 0.3),
            body_len: Range::new(1.8, 2.2),
            body_wid: Range::new(1.15, 1.35),
            h: Range::nom(1.1),
            standoff: 0.0,
            positions: None,
            prefix: "SOT".into(),
        };
        let f = generate(&p, Density::Nominal, Profile::RefEda, None);
        assert_eq!((f.land.z, f.land.g), (3.1, 0.95));
        assert_eq!((f.pads[0].x, f.pads[0].size_y), (-1.0125, 1.075));
    }

    /// RefEDA held-out 2, QFN32 with a 3.1 x 2.1 exposed pad: D2 x E2 rotated 90° (old code: rotation 0).
    #[test]
    fn rectangular_exposed_pad_rotated() {
        let q = |ep: (f64, f64)| {
            generate(
                &Package::Quad {
                    pins: 32,
                    pitch: 0.5,
                    span: Range::new(4.9, 5.1),
                    foot: Range::new(0.35, 0.45),
                    lead: Range::new(0.2, 0.3),
                    body: Range::new(4.9, 5.1),
                    h: Range::nom(1.0),
                    standoff: 0.0,
                    no_lead: true,
                    ep: Some(ep),
                },
                Density::Nominal,
                Profile::RefEda,
                None,
            )
        };
        let f = q((3.1, 2.1));
        let e = f.pads.last().unwrap();
        assert_eq!((e.size_x, e.size_y, e.rotation), (3.1, 2.1, 90.0));
        assert_eq!(e.extent(), (2.1, 3.1));
        // held-out 3: square pads with a paste array are rotated 90° too, the 1.7 mm ones (one opening) are not
        assert_eq!(q((3.1, 3.1)).pads.last().unwrap().rotation, 90.0);
        assert_eq!(q((1.7, 1.7)).pads.last().unwrap().rotation, 0.0);
        assert!(q((1.7, 1.7)).fills.is_empty());
    }

    /// RefEDA held-out 1–3: exposed pads above 2.125 mm get a paste array of fills (40 % area, one gap everywhere) and
    /// a closed pad opening (−E2 / 2). Values from RefEDA's libraries (H12 QFN20 2.7 mm, J21 QFN32 3.1 x 2.1,
    /// K17 QFN24 1.6 x 2.6), 1e-4 mm.
    #[test]
    fn exposed_pad_paste_array_like_refeda() {
        let r = |v: f64| (v * 10000.0).round() / 10000.0;
        let f = exposed_pad_paste_array(2.7, 2.7).unwrap();
        let c: Vec<_> = f
            .iter()
            .map(|f| (r(f.x1), r(f.y1), r(f.x2), r(f.y2)))
            .collect();
        assert_eq!(
            c,
            [
                (0.1654, -1.0192, 1.0192, -0.1654),
                (0.1654, 0.1654, 1.0192, 1.0192),
                (-1.0192, -1.0192, -0.1654, -0.1654),
                (-1.0192, 0.1654, -0.1654, 1.0192)
            ]
        );
        // J21: D2 3.1 x E2 2.1 → extent 2.1 x 3.1, one column of two
        let f = exposed_pad_paste_array(2.1, 3.1).unwrap();
        let c: Vec<_> = f
            .iter()
            .map(|f| (r(f.x1), r(f.y1), r(f.x2), r(f.y2)))
            .collect();
        assert_eq!(
            c,
            [
                (-0.6672, -1.1672, 0.6672, -0.1914),
                (-0.6672, 0.1914, 0.6672, 1.1672)
            ]
        );
        // K17: D2 1.6 x E2 2.6 → extent 2.6 x 1.6, two columns
        let f = exposed_pad_paste_array(2.6, 1.6).unwrap();
        let c: Vec<_> = f
            .iter()
            .map(|f| (r(f.x1), r(f.y1), r(f.x2), r(f.y2)))
            .collect();
        assert_eq!(
            c,
            [
                (0.1528, -0.4943, 0.9943, 0.4943),
                (-0.9943, -0.4943, -0.1528, 0.4943)
            ]
        );
        assert!(exposed_pad_paste_array(1.7, 1.7).is_none());
        assert!(exposed_pad_paste_array(2.1, 1.6).is_none());
    }

    /// RefEDA held-out 3, SOT-363 L (E 2.0-2.2, L 0.26-0.46, pitch 0.65): heel 0.25 → G 0.70, pads 0.4 x 0.925 at
    /// ±0.8125 (old code: heel 0.05 → G 1.10, 0.725 at ±0.9125). The N row of the same family keeps G 0.95.
    #[test]
    fn small_pitch_sot_least_density_heel() {
        let p = Package::DualRow {
            pins: 6,
            pitch: 0.65,
            span: Range::new(2.0, 2.2),
            foot: Range::new(0.26, 0.46),
            lead: Range::new(0.15, 0.3),
            body_len: Range::new(1.9, 2.1),
            body_wid: Range::new(1.15, 1.35),
            h: Range::nom(1.0),
            standoff: 0.0,
            positions: None,
            prefix: "SOT".into(),
        };
        let f = generate(&p, Density::Least, Profile::RefEda, None);
        assert_eq!((f.land.z, f.land.g), (2.55, 0.7));
        assert_eq!((f.pads[0].x, f.pads[0].size_y), (-0.8125, 0.925));
    }

    /// MELF diode cathode band = Mechanical 13 fill from the pad-1 body end, 0.1345 × L max long, full diameter (RefEDA
    /// fit set M0 D: -1.85 … -1.35235 × ±0.8); resistors have none.
    #[test]
    fn melf_diode_cathode_band_fill() {
        let m = |kind| {
            generate(
                &Package::Melf {
                    kind,
                    l: Range::new(3.3, 3.7),
                    d: Range::new(1.4, 1.6),
                    t: Range::new(0.25, 0.5),
                },
                Density::Nominal,
                Profile::RefEda,
                None,
            )
        };
        let f = m(ChipKind::Diode).fills;
        assert_eq!(f.len(), 1);
        let r = |v: f64| (v * 100000.0).round() / 100000.0;
        assert_eq!(f[0].layer, FillLayer::Assembly);
        assert_eq!(
            (r(f[0].x1), r(f[0].y1), r(f[0].x2), r(f[0].y2)),
            (-1.85, -0.8, -1.35235, 0.8)
        );
        assert!(m(ChipKind::Resistor).fills.is_empty());
    }

    /// RefEDA held-out 2, MiniMELF diode L (D 1.5-1.6): X 1.70 (old code 1.65); the fit set's MELF L 1.4-1.6 stays 1.65.
    #[test]
    fn melf_width_uses_f_01() {
        let m = |w: Range| {
            generate(
                &Package::Melf {
                    kind: ChipKind::Diode,
                    l: Range::new(3.4, 3.6),
                    d: w,
                    t: Range::new(0.3, 0.5),
                },
                Density::Least,
                Profile::RefEda,
                None,
            )
            .land
        };
        let l = m(Range::new(1.5, 1.6));
        assert_eq!((l.z, l.g, l.x), (4.05, 2.45, 1.7));
        assert_eq!(m(Range::new(1.4, 1.6)).x, 1.65);
    }
}
