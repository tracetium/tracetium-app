//! Gerber X2 writer (Ucamco Gerber Layer Format Specification rev. 2024.05).
//!
//! Coordinates: `%MOMM*%` + `%FSLAX46Y46*%`, so the integer written is exactly the nm value.

use std::collections::HashMap;

use crate::fmt::{push_i64, push_mm};
use crate::gerber_names::GerberNames;
use tr_model::{Board, NetId, PadId};

use crate::geom::{Nm, Pt};

/// X2 aperture function (spec 5.6.10). Only the subset the prototype emits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ApFunc {
    SmdPad,
    ComponentPad,
    ViaPad,
    Conductor,
    /// Copper that is not a conductor (text on copper).
    NonConductor,
    Profile,
    /// Drill / rout tools of a Gerber drill file (spec: drill and rout files in Gerber format).
    ViaDrill,
    ComponentDrill,
    MechanicalDrill,
    /// No `.AperFunction` emitted (mask, paste, legend in the prototype).
    None,
}

impl ApFunc {
    fn text(self) -> Option<&'static str> {
        Some(match self {
            ApFunc::SmdPad => "SMDPad,CuDef",
            ApFunc::ComponentPad => "ComponentPad",
            ApFunc::ViaPad => "ViaPad",
            ApFunc::Conductor => "Conductor",
            ApFunc::NonConductor => "NonConductor",
            ApFunc::Profile => "Profile",
            ApFunc::ViaDrill => "ViaDrill",
            ApFunc::ComponentDrill => "ComponentDrill",
            ApFunc::MechanicalDrill => "MechanicalDrill",
            ApFunc::None => return None,
        })
    }
}

/// Aperture template after normalisation. Rotation in millidegrees in [0, 360000).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ApShape {
    Circle(Nm),
    Rect(Nm, Nm),
    Obround(Nm, Nm),
    RoundRect {
        w: Nm,
        h: Nm,
        r: Nm,
        rot: i32,
    },
    RotRect {
        w: Nm,
        h: Nm,
        rot: i32,
    },
    /// w ≥ h guaranteed.
    RotObround {
        w: Nm,
        h: Nm,
        rot: i32,
    },
    /// Outline macro `OUT<k>` (index into [`ApertureTable::outlines`]).
    Outline(u32),
    /// Circle with a round hole (`C,<outer>X<inner>`): the hole is transparent, so a clear-polarity donut cuts a
    /// ring (thermal-relief air gap on plane layers).
    Donut {
        outer: Nm,
        inner: Nm,
    },
}

impl ApShape {
    fn macro_name(self) -> Option<&'static str> {
        match self {
            ApShape::RoundRect { .. } => Some("RoundRect"),
            ApShape::RotRect { .. } => Some("RotRect"),
            ApShape::RotObround { .. } => Some("RotObround"),
            _ => None,
        }
    }
}

// Circle primitives are placed with pre-rotated centre modifiers instead of the circle's own rotation modifier:
// the circle rotation (6th modifier) came late to the format and some readers ignore it (pygerber 2.4.3 does –
// `tests/pygerber_check.py --quirk`); centre lines (21) have always carried a rotation. `$4 $5` / `$6 $7` are the
// corner (or end) centres rotated by the aperture rotation, rounded to 1 nm; the opposite corners are negated.
const MACRO_ROUNDRECT: &str =
    "%AMRoundRect*\n0 RoundRect: $1 width, $2 height, $3 corner radius, $4 rotation, \
$5 $6 and $7 $8 rotated corner centres*\n\
21,1,$1,$2-$3-$3,0,0,$4*\n21,1,$1-$3-$3,$2,0,0,$4*\n\
1,1,$3+$3,$5,$6*\n1,1,$3+$3,$7,$8*\n1,1,$3+$3,0-$5,0-$6*\n1,1,$3+$3,0-$7,0-$8*%\n";
const MACRO_ROTRECT: &str =
    "%AMRotRect*\n0 RotRect: $1 width, $2 height, $3 rotation*\n21,1,$1,$2,0,0,$3*%\n";
const MACRO_ROTOBROUND: &str = "%AMRotObround*\n0 RotObround: $1 length, $2 width, $3 rotation, \
$4 $5 rotated end centre*\n21,1,$1-$2,$2,0,0,$3*\n1,1,$2,$4,$5*\n1,1,$2,0-$4,0-$5*%\n";

/// `(x, y)` rotated by `mdeg` millidegrees CCW, rounded to 1 nm; exact for multiples of 90°.
pub fn rotate_nm(x: Nm, y: Nm, mdeg: i32) -> (Nm, Nm) {
    match mdeg.rem_euclid(360_000) {
        0 => (x, y),
        90_000 => (-y, x),
        180_000 => (-x, -y),
        270_000 => (y, -x),
        m => {
            let (sn, cs) = (m as f64 / 1000.0).to_radians().sin_cos();
            let (xf, yf) = (x as f64, y as f64);
            (
                (xf * cs - yf * sn).round() as Nm,
                (xf * sn + yf * cs).round() as Nm,
            )
        }
    }
}

/// Region vertex: the edge from this vertex to the next is straight or an arc `(centre, ccw)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RVert {
    pub p: Pt,
    pub arc: Option<(Pt, bool)>,
}

impl RVert {
    pub fn line(p: Pt) -> RVert {
        RVert { p, arc: None }
    }
}

/// One graphical object of a layer image.
#[derive(Clone, Debug)]
pub enum Prim {
    Flash {
        ap: u32,
        at: Pt,
        net: Option<NetId>,
        /// Component pad (gets `.P` / `.C`); `None` for vias and free pads.
        pad: Option<PadId>,
    },
    Line {
        ap: u32,
        a: Pt,
        b: Pt,
        net: Option<NetId>,
    },
    Arc {
        ap: u32,
        start: Pt,
        end: Pt,
        center: Pt,
        ccw: bool,
        net: Option<NetId>,
    },
    Region {
        pts: Vec<RVert>,
        net: Option<NetId>,
        /// Mask / paste opening of a custom-shape pad (IPC-2581 writes it as that pin's contour pad, like RefEDA);
        /// `None` for every other region.
        pad: Option<PadId>,
    },
    /// Switch polarity for the following objects (`%LPD*%` dark / `%LPC*%` clear). Writers keep the object order
    /// across polarity switches (they only reorder within one polarity run).
    Polarity { dark: bool },
}

impl Prim {
    fn net(&self) -> Option<NetId> {
        match self {
            Prim::Flash { net, .. }
            | Prim::Line { net, .. }
            | Prim::Arc { net, .. }
            | Prim::Region { net, .. } => *net,
            Prim::Polarity { .. } => None,
        }
    }
    fn ap(&self) -> u32 {
        match self {
            Prim::Flash { ap, .. } | Prim::Line { ap, .. } | Prim::Arc { ap, .. } => *ap,
            Prim::Region { .. } | Prim::Polarity { .. } => u32::MAX,
        }
    }
}

/// Deduplicating aperture table. D-codes start at 10.
#[derive(Default, Debug, Clone)]
pub struct ApertureTable {
    map: HashMap<(ApShape, ApFunc), u32>,
    pub list: Vec<(ApShape, ApFunc)>,
    /// Outline macro bodies: contours relative to the flash point (first dark, rest clear).
    pub outlines: Vec<Vec<Vec<Pt>>>,
    outline_map: HashMap<Vec<Vec<Pt>>, u32>,
}

impl ApertureTable {
    pub fn get(&mut self, s: ApShape, f: ApFunc) -> u32 {
        let n = self.list.len() as u32;
        *self.map.entry((s, f)).or_insert_with(|| {
            self.list.push((s, f));
            n
        })
    }
    /// Register a pad aperture (standard shape or outline macro).
    pub fn get_pad(&mut self, ap: crate::pads::PadAp, f: ApFunc) -> u32 {
        match ap {
            crate::pads::PadAp::Std(s) => self.get(s, f),
            crate::pads::PadAp::Outline(c) => {
                let k = self.outlines.len() as u32;
                let k = *self.outline_map.entry(c).or_insert_with_key(|c| {
                    self.outlines.push(c.clone());
                    k
                });
                self.get(ApShape::Outline(k), f)
            }
        }
    }
}

/// A complete layer image, ready to serialise.
#[derive(Debug, Clone)]
pub struct LayerImage {
    pub file_function: String,
    pub negative: bool,
    /// Whether objects carry `.N` (copper only).
    pub copper: bool,
    pub apertures: ApertureTable,
    pub prims: Vec<Prim>,
    /// Model objects this layer could not represent (kind → count); reported, never silently dropped.
    pub skipped: std::collections::BTreeMap<&'static str, usize>,
    /// Free text emitted as `G04` comments after the header (e.g. drill-map legend).
    pub comments: Vec<String>,
    /// Prim index ranges `[start, end)` that are the stroke lines of ONE non-inverted stroke-font text (ODB++ writes
    /// such a text as one surface like RefEDA), of one outlined TrueType text, or the pieces of ONE net-less region that
    /// had to be repaired into several regions. Steps that rebuild `prims` (silk clip) clear it.
    pub text_runs: Vec<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct GerberOptions {
    pub software_version: String,
    /// ISO 8601; `None` omits `.CreationDate` (deterministic tests).
    pub creation_date: Option<String>,
    pub project_id: Option<String>,
    /// X2 attributes (`%TF`, `%TA`, `%TO`, `%TD`: file function, net, pin and component of every object). `false` =
    /// plain RS-274X for readers that stop at attributes: the same objects and apertures, only without those lines.
    pub attributes: bool,
    /// How the files of the layers are called. Drill files and component layers keep their names.
    pub names: GerberNames,
}

impl Default for GerberOptions {
    fn default() -> Self {
        GerberOptions {
            software_version: env!("CARGO_PKG_VERSION").into(),
            creation_date: None,
            project_id: None,
            attributes: true,
            names: GerberNames::default(),
        }
    }
}

/// `gerber` (written by this module: every attribute command is a line of its own) without its attribute commands.
fn without_attributes(gerber: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(gerber.len());
    for line in gerber.split_inclusive(|b| *b == b'\n') {
        if !line.starts_with(b"%T") {
            out.extend_from_slice(line);
        }
    }
    out
}

/// Escape an attribute field value (spec 5.1: `%`, `*`, `,`, `\` are not allowed literally).
pub fn push_attr_field(out: &mut Vec<u8>, s: &str) {
    for ch in s.chars() {
        match ch {
            '%' | '*' | ',' | '\\' => {
                out.extend_from_slice(format!("\\u{:04X}", ch as u32).as_bytes());
            }
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04X}", c as u32).as_bytes());
            }
            c => {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
        }
    }
}

fn push_rot(out: &mut Vec<u8>, mdeg: i32) {
    push_mm(out, mdeg as i64 * 1000);
}

fn push_xy(out: &mut Vec<u8>, p: Pt) {
    out.push(b'X');
    crate::fmt::push_coord(out, p.x);
    out.push(b'Y');
    crate::fmt::push_coord(out, p.y);
}

fn push_aperture_def(out: &mut Vec<u8>, d: u32, s: ApShape) {
    out.extend_from_slice(b"%ADD");
    push_i64(out, d as i64 + 10);
    let x = |o: &mut Vec<u8>| o.push(b'X');
    match s {
        ApShape::Circle(dia) => {
            out.extend_from_slice(b"C,");
            push_mm(out, dia);
        }
        ApShape::Donut { outer, inner } => {
            out.extend_from_slice(b"C,");
            push_mm(out, outer);
            x(out);
            push_mm(out, inner);
        }
        ApShape::Rect(w, h) | ApShape::Obround(w, h) => {
            out.extend_from_slice(if matches!(s, ApShape::Rect(..)) {
                b"R,"
            } else {
                b"O,"
            });
            push_mm(out, w);
            x(out);
            push_mm(out, h);
        }
        ApShape::RoundRect { w, h, r, rot } => {
            out.extend_from_slice(b"RoundRect,");
            push_mm(out, w);
            x(out);
            push_mm(out, h);
            x(out);
            push_mm(out, r);
            x(out);
            push_rot(out, rot);
            let (ax, ay) = rotate_nm(w / 2 - r, h / 2 - r, rot);
            let (bx, by) = rotate_nm(r - w / 2, h / 2 - r, rot);
            for v in [ax, ay, bx, by] {
                x(out);
                push_mm(out, v);
            }
        }
        ApShape::RotRect { w, h, rot } => {
            out.extend_from_slice(b"RotRect,");
            push_mm(out, w);
            x(out);
            push_mm(out, h);
            x(out);
            push_rot(out, rot);
        }
        ApShape::RotObround { w, h, rot } => {
            out.extend_from_slice(b"RotObround,");
            push_mm(out, w);
            x(out);
            push_mm(out, h);
            x(out);
            push_rot(out, rot);
            let (ex, ey) = rotate_nm((w - h) / 2, 0, rot);
            x(out);
            push_mm(out, ex);
            x(out);
            push_mm(out, ey);
        }
        ApShape::Outline(k) => {
            out.extend_from_slice(b"OUT");
            push_i64(out, k as i64);
        }
    }
    out.extend_from_slice(b"*%\n");
}

/// Serialise a layer image. `board` supplies net names and pad identities.
pub fn write_gerber(img: &mut LayerImage, board: &Board, opts: &GerberOptions) -> Vec<u8> {
    // Group: regions first (pours under pads), then by net, then aperture – fewer attribute and D-code switches.
    // Sorting happens within polarity runs only (clear objects must stay after the dark ones they cut).
    crate::fmt::take_clamped(); // count this file's clamped coordinates only
    let mut run = 0;
    for i in 0..=img.prims.len() {
        if i == img.prims.len() || matches!(img.prims[i], Prim::Polarity { .. }) {
            img.prims[run..i].sort_by_key(|p| (!matches!(p, Prim::Region { .. }), p.net(), p.ap()));
            run = i + 1;
        }
    }
    let mut out = Vec::with_capacity(64 + img.prims.len() * 40);
    out.extend_from_slice(if opts.attributes {
        b"G04 Tracetium tr-out Gerber X2*\n" as &[u8]
    } else {
        b"G04 Tracetium tr-out Gerber*\n"
    });
    out.extend_from_slice(b"%TF.GenerationSoftware,Tracetium,tr-out,");
    push_attr_field(&mut out, &opts.software_version);
    out.extend_from_slice(b"*%\n");
    if let Some(d) = &opts.creation_date {
        out.extend_from_slice(b"%TF.CreationDate,");
        push_attr_field(&mut out, d);
        out.extend_from_slice(b"*%\n");
    }
    if let Some(p) = &opts.project_id {
        out.extend_from_slice(b"%TF.ProjectId,");
        push_attr_field(&mut out, p);
        out.extend_from_slice(b",,*%\n");
    }
    out.extend_from_slice(b"%TF.SameCoordinates,Original*%\n%TF.FileFunction,");
    out.extend_from_slice(img.file_function.as_bytes());
    out.extend_from_slice(b"*%\n%TF.FilePolarity,");
    out.extend_from_slice(if img.negative {
        b"Negative" as &[u8]
    } else {
        b"Positive"
    });
    out.extend_from_slice(b"*%\n");
    for c in &img.comments {
        // G04 text must not contain `*` or `%`.
        out.extend_from_slice(b"G04 ");
        out.extend(
            c.bytes()
                .map(|b| if b == b'*' || b == b'%' { b'_' } else { b }),
        );
        out.extend_from_slice(b"*\n");
    }
    out.extend_from_slice(b"%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG75*\n");

    // Macros, only those used.
    let used = |n: &str| {
        img.apertures
            .list
            .iter()
            .any(|(s, _)| s.macro_name() == Some(n))
    };
    for (n, text) in [
        ("RoundRect", MACRO_ROUNDRECT),
        ("RotRect", MACRO_ROTRECT),
        ("RotObround", MACRO_ROTOBROUND),
    ] {
        if used(n) {
            out.extend_from_slice(text.as_bytes());
        }
    }
    for (k, cs) in img.apertures.outlines.iter().enumerate() {
        push_outline_macro(&mut out, k, cs);
    }
    // Aperture dictionary, each with its function.
    let mut cur_fn: Option<ApFunc> = None;
    for (i, (s, f)) in img.apertures.list.iter().enumerate() {
        if cur_fn != Some(*f) {
            match f.text() {
                Some(t) => {
                    out.extend_from_slice(b"%TA.AperFunction,");
                    out.extend_from_slice(t.as_bytes());
                    out.extend_from_slice(b"*%\n");
                }
                None => {
                    if cur_fn.and_then(|c| c.text()).is_some() {
                        out.extend_from_slice(b"%TD.AperFunction*%\n");
                    }
                }
            }
            cur_fn = Some(*f);
        }
        push_aperture_def(&mut out, i as u32, *s);
    }
    if cur_fn.and_then(|c| c.text()).is_some() {
        out.extend_from_slice(b"%TD.AperFunction*%\n");
    }

    let mut cur_ap: Option<u32> = None;
    let mut cur_pt: Option<Pt> = None;
    // Interpolation mode is undefined until set; `mode_set` forces an explicit G01/G02/G03 first.
    let mut linear = true;
    let mut mode_set = false;
    let mut cur_net: Option<Option<NetId>> = None;
    let mut cur_pad: Option<PadId> = None;

    // a full circle (two half arcs in the image) is written as ONE multi-quadrant arc with start = end, like RefEDA
    let prims = crate::image::merge_full_circles(&img.prims);
    for p in prims.iter() {
        if let Prim::Polarity { dark } = p {
            out.extend_from_slice(if *dark { b"%LPD*%\n" } else { b"%LPC*%\n" });
            continue;
        }
        // Object attributes.
        if img.copper && cur_net != Some(p.net()) {
            out.extend_from_slice(b"%TO.N,");
            if let Some(n) = board.net_name(p.net()) {
                push_attr_field(&mut out, n);
            }
            out.extend_from_slice(b"*%\n");
            cur_net = Some(p.net());
        }
        let pad = if let Prim::Flash { pad, .. } = p {
            *pad
        } else {
            None
        };
        if img.copper && pad != cur_pad {
            match pad {
                Some(i) => {
                    let (refdes, pin) = pad_ident(board, i);
                    out.extend_from_slice(b"%TO.P,");
                    push_attr_field(&mut out, refdes);
                    out.push(b',');
                    push_attr_field(&mut out, pin);
                    out.extend_from_slice(b"*%\n");
                    if cur_pad
                        .map(|c| pad_ident(board, c).0 != refdes)
                        .unwrap_or(true)
                    {
                        out.extend_from_slice(b"%TO.C,");
                        push_attr_field(&mut out, refdes);
                        out.extend_from_slice(b"*%\n");
                    }
                }
                None => out.extend_from_slice(b"%TD.P*%\n%TD.C*%\n"),
            }
            cur_pad = pad;
        }
        match p {
            Prim::Polarity { .. } => {}
            Prim::Flash { ap, at, .. } => {
                if cur_ap != Some(*ap) {
                    out.push(b'D');
                    push_i64(&mut out, *ap as i64 + 10);
                    out.extend_from_slice(b"*\n");
                    cur_ap = Some(*ap);
                }
                push_xy(&mut out, *at);
                out.extend_from_slice(b"D03*\n");
                cur_pt = Some(*at);
            }
            Prim::Line { ap, a, b, .. } => {
                if cur_ap != Some(*ap) {
                    out.push(b'D');
                    push_i64(&mut out, *ap as i64 + 10);
                    out.extend_from_slice(b"*\n");
                    cur_ap = Some(*ap);
                }
                if a == b {
                    // Zero-length draw → flash (spec recommendation).
                    push_xy(&mut out, *a);
                    out.extend_from_slice(b"D03*\n");
                    cur_pt = Some(*a);
                    continue;
                }
                if !mode_set || !linear {
                    out.extend_from_slice(b"G01*\n");
                    linear = true;
                    mode_set = true;
                }
                if cur_pt != Some(*a) {
                    push_xy(&mut out, *a);
                    out.extend_from_slice(b"D02*\n");
                }
                push_xy(&mut out, *b);
                out.extend_from_slice(b"D01*\n");
                cur_pt = Some(*b);
            }
            Prim::Arc {
                ap,
                start,
                end,
                center,
                ccw,
                ..
            } => {
                if cur_ap != Some(*ap) {
                    out.push(b'D');
                    push_i64(&mut out, *ap as i64 + 10);
                    out.extend_from_slice(b"*\n");
                    cur_ap = Some(*ap);
                }
                if cur_pt != Some(*start) {
                    push_xy(&mut out, *start);
                    out.extend_from_slice(b"D02*\n");
                }
                out.extend_from_slice(if *ccw { b"G03" } else { b"G02" });
                linear = false;
                mode_set = true;
                push_xy(&mut out, *end);
                out.push(b'I');
                crate::fmt::push_coord(&mut out, center.x - start.x);
                out.push(b'J');
                crate::fmt::push_coord(&mut out, center.y - start.y);
                out.extend_from_slice(b"D01*\n");
                cur_pt = Some(*end);
            }
            Prim::Region { pts, .. } => {
                if pts.len() < 2 && pts.first().map(|v| v.arc.is_none()).unwrap_or(true) {
                    continue;
                }
                if img.copper {
                    out.extend_from_slice(b"%TA.AperFunction,Conductor*%\n");
                }
                out.extend_from_slice(b"G36*\n");
                push_xy(&mut out, pts[0].p);
                out.extend_from_slice(b"D02*\n");
                for i in 0..pts.len() {
                    let v = pts[i];
                    let next = pts[(i + 1) % pts.len()].p;
                    match v.arc {
                        None => {
                            if !mode_set || !linear {
                                out.extend_from_slice(b"G01*\n");
                                linear = true;
                                mode_set = true;
                            }
                            push_xy(&mut out, next);
                            out.extend_from_slice(b"D01*\n");
                        }
                        Some((c, ccw)) => {
                            out.extend_from_slice(if ccw { b"G03" } else { b"G02" });
                            linear = false;
                            mode_set = true;
                            push_xy(&mut out, next);
                            out.push(b'I');
                            crate::fmt::push_coord(&mut out, c.x - v.p.x);
                            out.push(b'J');
                            crate::fmt::push_coord(&mut out, c.y - v.p.y);
                            out.extend_from_slice(b"D01*\n");
                        }
                    }
                }
                out.extend_from_slice(b"G37*\n");
                if img.copper {
                    out.extend_from_slice(b"%TD.AperFunction*%\n");
                }
                cur_pt = Some(pts[0].p);
            }
        }
    }
    if img.copper {
        out.extend_from_slice(b"%TD*%\n");
    }
    out.extend_from_slice(b"M02*\n");
    let clamped = crate::fmt::take_clamped();
    if clamped > 0 {
        *img.skipped.entry(crate::fmt::CLAMPED_WHAT).or_default() += clamped;
    }
    if opts.attributes {
        out
    } else {
        without_attributes(&out)
    }
}

fn pad_ident(board: &Board, id: PadId) -> (&str, &str) {
    let pd = board.pad(id).expect("pad id from this board");
    let refdes = pd
        .component
        .and_then(|c| board.component(c))
        .map(|c| c.designator.as_str())
        .unwrap_or("");
    (refdes, pd.name.as_str())
}

/// `%AMOUT<k>*` with one primitive 4 per contour (first exposure on, holes exposure off), rotation 0
/// (coordinates are pre-rotated).
fn push_outline_macro(out: &mut Vec<u8>, k: usize, cs: &[Vec<Pt>]) {
    out.extend_from_slice(b"%AMOUT");
    push_i64(out, k as i64);
    out.extend_from_slice(b"*\n");
    for (i, c) in cs.iter().enumerate() {
        out.extend_from_slice(if i == 0 { b"4,1," } else { b"4,0," });
        push_i64(out, c.len() as i64);
        for p in c.iter().chain(std::iter::once(&c[0])) {
            out.push(b',');
            push_mm(out, p.x);
            out.push(b',');
            push_mm(out, p.y);
        }
        out.extend_from_slice(b",0*\n");
    }
    out.pop(); // last primitive ends the command: `...*%`
    out.extend_from_slice(b"%\n");
}

/// Emit the macro text only (tests).
#[doc(hidden)]
pub fn outline_macro_text(k: usize, cs: &[Vec<Pt>]) -> String {
    let mut v = Vec::new();
    push_outline_macro(&mut v, k, cs);
    String::from_utf8(v).expect("ascii")
}

/// Whether `bytes` are a Gerber file with absolute coordinates: its format statement `%FSLA` is there.
pub fn is_gerber(bytes: &[u8]) -> bool {
    bytes.windows(5).any(|w| w == b"%FSLA")
}

/// Gerber X2 coordinates relative to the board origin, as RefEDA writes its "Gerber X2" output (R20261106T2109,
/// REFEDA_STANDING refout of a board whose origin is not 0/0: every coordinate = absolute − origin, header comment
/// `G04 Board_Origin=…` in 1/10000 mil). `origin` in nm; works on files written by this module (`%FSLAX46Y46%`, absolute coordinates):
/// every `X` / `Y` value of an operation statement is shifted, `I` / `J` offsets, aperture macros and attributes stay.
pub fn relative_to_origin(bytes: &[u8], origin: (i64, i64)) -> Vec<u8> {
    if origin == (0, 0) {
        return bytes.to_vec();
    }
    let text = String::from_utf8_lossy(bytes);
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 64);
    let (mut in_ext, mut in_comment, mut stmt_start) = (false, false, true);
    let mut j = 0;
    while j < b.len() {
        let c = b[j] as char;
        if c == '%' {
            in_ext = !in_ext;
            stmt_start = true;
            out.push(c);
            j += 1;
            continue;
        }
        if !in_ext && stmt_start && !c.is_ascii_whitespace() {
            in_comment = text[j..].starts_with("G04");
            stmt_start = false;
        }
        if c == '*' {
            in_comment = false;
            stmt_start = true;
            out.push(c);
            j += 1;
            continue;
        }
        if !in_ext && !in_comment && (c == 'X' || c == 'Y') {
            let mut k = j + 1;
            if k < b.len() && b[k] == b'-' {
                k += 1;
            }
            while k < b.len() && b[k].is_ascii_digit() {
                k += 1;
            }
            if let Ok(v) = text[j + 1..k].parse::<i64>() {
                let o = if c == 'X' { origin.0 } else { origin.1 };
                out.push(c);
                let v = crate::fmt::clamp_coord(v.saturating_sub(o));
                out.push_str(&v.to_string());
                j = k;
                continue;
            }
        }
        out.push(c);
        j += 1;
    }
    // RefEDA's header comment, right after the format statement
    if let Some(p) = out.find("%FSLA") {
        if let Some(e) = out[p..].find("*%") {
            let at = p + e + 2;
            // in RefEDA's internal unit (1/10000 mil = 2.54 nm), like its own header
            let iu = |v: i64| (v as f64 / 2.54).round() as i64;
            out.insert_str(
                at,
                &format!("\nG04 Board_Origin={}|{}*", iu(origin.0), iu(origin.1)),
            );
        }
    }
    out.into_bytes()
}

#[cfg(test)]
mod t {
    use super::*;
    use crate::image::{layer_image, OutLayer};
    use tr_model::{mm, Contour, Layer, PadShape, Point, Rect, RegionKind, Shape, Side};

    #[test]
    fn macro_circles_have_prerotated_centres() {
        assert_eq!(rotate_nm(3, 1, 90_000), (-1, 3));
        assert_eq!(rotate_nm(3, 1, -90_000), (1, -3));
        assert_eq!(rotate_nm(1_000_000, 0, 30_000), (866_025, 500_000));
        let ad = |s| {
            let mut o = Vec::new();
            push_aperture_def(&mut o, 0, s);
            String::from_utf8(o).unwrap()
        };
        assert_eq!(
            ad(ApShape::RotObround {
                w: 1_500_000,
                h: 500_000,
                rot: 30_000
            }),
            "%ADD10RotObround,1.5X0.5X30X0.433013X0.25*%\n"
        );
        assert_eq!(
            ad(ApShape::RoundRect {
                w: 2_000_000,
                h: 1_000_000,
                r: 200_000,
                rot: 90_000
            }),
            "%ADD10RoundRect,2X1X0.2X90X-0.3X0.8X-0.3X-0.8*%\n"
        );
        // no circle primitive carries its own rotation modifier (6 fields)
        for m in [MACRO_ROUNDRECT, MACRO_ROTOBROUND] {
            for prim in m.split('*').map(str::trim) {
                assert!(
                    !(prim.starts_with("1,") && prim.split(',').count() >= 6),
                    "{prim}"
                );
            }
        }
    }

    fn opts0() -> GerberOptions {
        GerberOptions {
            software_version: "0".into(),
            ..Default::default()
        }
    }

    #[test]
    fn escape() {
        let mut v = Vec::new();
        push_attr_field(&mut v, "A,B*C%D\\E\u{e9}");
        assert_eq!(
            String::from_utf8(v).unwrap(),
            "A\\u002CB\\u002AC\\u0025D\\u005CE\u{e9}"
        );
    }

    #[test]
    fn dedup() {
        let mut t = ApertureTable::default();
        let a = t.get(ApShape::Circle(5), ApFunc::ViaPad);
        let b = t.get(ApShape::Circle(5), ApFunc::Conductor);
        let c = t.get(ApShape::Circle(5), ApFunc::ViaPad);
        assert_eq!((a, b, c), (0, 1, 0));
        let o = vec![vec![Pt::new(0, 0), Pt::new(1, 0), Pt::new(0, 1)]];
        let d = t.get_pad(crate::pads::PadAp::Outline(o.clone()), ApFunc::SmdPad);
        let e = t.get_pad(crate::pads::PadAp::Outline(o), ApFunc::SmdPad);
        assert_eq!((d, e, t.outlines.len()), (2, 2, 1));
    }

    #[test]
    fn small_file_exact() {
        let mut b = tr_model::Board::builder(2, mm(1.6));
        b.net("GND");
        let ab = b.net("A,B");
        b.add_track(
            Layer::Copper(0),
            Point::ORIGIN,
            Point::mm(1.0, 0.0),
            mm(0.25),
            Some(ab),
        );
        // CCW quarter from (1,0) to (2,1) around (1,1): start angle 270, end 360.
        b.add_arc(
            Layer::Copper(0),
            Point::mm(1.0, 1.0),
            mm(1.0),
            270.0,
            360.0,
            mm(0.25),
            Some(ab),
        );
        let board = b.build();
        let mut img = layer_image(&board, OutLayer::Copper(0));
        let s = String::from_utf8(write_gerber(&mut img, &board, &opts0())).unwrap();
        let expect = "G04 Tracetium tr-out Gerber X2*\n%TF.GenerationSoftware,Tracetium,tr-out,0*%\n\
%TF.SameCoordinates,Original*%\n%TF.FileFunction,Copper,L1,Top,Signal*%\n%TF.FilePolarity,Positive*%\n\
%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG75*\n%TA.AperFunction,Conductor*%\n%ADD10C,0.25*%\n%TD.AperFunction*%\n\
%TO.N,A\\u002CB*%\nD10*\nG01*\nX0Y0D02*\nX1000000Y0D01*\nG03X2000000Y1000000I0J1000000D01*\n%TD*%\nM02*\n";
        assert_eq!(s, expect);
    }

    #[test]
    fn region_hole_cut_in_and_pad_attributes() {
        let mut b = tr_model::Board::builder(2, mm(1.6));
        let gnd = b.net("GND");
        let mut sh = Shape::new(Contour::rect(Rect::new(
            Point::ORIGIN,
            Point::mm(10.0, 10.0),
        )));
        sh.holes.push(Contour::rect(Rect::new(
            Point::mm(4.0, 4.0),
            Point::mm(6.0, 6.0),
        )));
        b.add_region(Layer::Copper(1), sh, RegionKind::Copper, Some(gnd));
        let u1 = b.add_component("U1", "BGA", Point::mm(1.0, 1.0), 0.0, Side::Bottom);
        b.add_smd_pad(
            Some(u1),
            "A1",
            Point::mm(1.0, 1.0),
            Layer::Copper(1),
            PadShape::round(mm(1.0)),
            Some(gnd),
        );
        let board = b.build();
        let mut img = layer_image(&board, OutLayer::Copper(1));
        assert_eq!(img.file_function, "Copper,L2,Bot,Signal");
        let s =
            String::from_utf8(write_gerber(&mut img, &board, &GerberOptions::default())).unwrap();
        let body = s.split("%TD.AperFunction*%\n").nth(1).unwrap();
        // Outer CCW, bridge from hole's rightmost-lowest vertex (6,4) to the split point (10,4), hole CW.
        assert_eq!(
            body,
            "%TO.N,GND*%\n%TA.AperFunction,Conductor*%\nG36*\nX0Y0D02*\nG01*\nX10000000Y0D01*\n\
X10000000Y4000000D01*\nX6000000Y4000000D01*\nX4000000Y4000000D01*\nX4000000Y6000000D01*\n\
X6000000Y6000000D01*\nX6000000Y4000000D01*\nX10000000Y4000000D01*\nX10000000Y10000000D01*\n\
X0Y10000000D01*\nX0Y0D01*\nG37*\n"
        );
        assert!(s.ends_with(
            "%TD.AperFunction*%\n%TO.P,U1,A1*%\n%TO.C,U1*%\nD10*\nX1000000Y1000000D03*\n%TD*%\nM02*\n"
        ));
    }

    #[test]
    fn outline_macro() {
        let c = vec![
            vec![
                Pt::new(-500_000, -500_000),
                Pt::new(500_000, -500_000),
                Pt::new(0, 500_000),
            ],
            vec![Pt::new(0, 0), Pt::new(0, 100_000), Pt::new(100_000, 0)],
        ];
        assert_eq!(
            outline_macro_text(3, &c),
            "%AMOUT3*\n4,1,3,-0.5,-0.5,0.5,-0.5,0,0.5,-0.5,-0.5,0*\n4,0,3,0,0,0,0.1,0.1,0,0,0,0*%\n"
        );
    }

    #[test]
    fn arc_region_and_profile() {
        let mut b = tr_model::Board::builder(2, mm(1.6));
        b.outline(crate::synth::rounded_rect(
            Rect::new(Point::ORIGIN, Point::mm(10.0, 10.0)),
            mm(1.0),
        ));
        b.add_cutout(Contour::circle(Point::mm(5.0, 5.0), mm(1.0)));
        let board = b.build();
        let mut img = layer_image(&board, OutLayer::Profile);
        let s = String::from_utf8(write_gerber(&mut img, &board, &opts0())).unwrap();
        assert!(s.contains("%TF.FileFunction,Profile,NP*%"));
        assert!(s.contains("%TA.AperFunction,Profile*%\n%ADD10C,0.1*%"));
        // 4 corner arcs + the cut-out circle, 4 straight edges: the image holds the circle as 2 half arcs, the
        // writer writes it as ONE full-circle arc (start = end) like RefEDA
        assert_eq!(s.matches("G03").count(), 5);
        assert_eq!(img.prims.len(), 10);
    }

    #[test]
    fn relative_to_origin_shifts_operations_only() {
        let g = b"%FSLAX46Y46*%\n%MOMM*%\nG04 X5Y5 comment*\n%ADD10C,0.100000*%\n%TO.N,X1Y2*%\nD10*\nX1000Y2000D02*\n%TO.P,U1,4*%X1500Y2500D03*\nX3000D01*\nY-500D01*\nX4000Y4000I100J200D01*\nM02*\n";
        let r = String::from_utf8(super::relative_to_origin(g, (1000, 2000))).unwrap();
        assert!(r.contains("%FSLAX46Y46*%\nG04 Board_Origin=394|787*"));
        assert!(r.contains("G04 X5Y5 comment*"));
        assert!(r.contains("%TO.N,X1Y2*%"));
        assert!(r.contains("X0Y0D02*"));
        // an operation right after an attribute on the same line (tr-out writes `%TO…*%` then the flash)
        assert!(r.contains("%TO.P,U1,4*%X500Y500D03*"));
        assert!(r.contains("X2000D01*"));
        assert!(r.contains("Y-2500D01*"));
        assert!(r.contains("X3000Y2000I100J200D01*"));
        assert_eq!(super::relative_to_origin(g, (0, 0)), g.to_vec());
    }
}
