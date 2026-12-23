//! Deterministic mutation of STEP text for robustness tests.
//!
//! Third-party component models are untrusted input. The mutators produce the
//! kinds of damage seen in practice (truncated downloads, hand-edited files,
//! exporter bugs): truncation, byte noise, extreme / non-finite-looking
//! numbers, deleted records, references redirected to the wrong type, to
//! themselves (cycles) or to nothing, emptied lists, duplicated ids.
//! Used by `tests/robust.rs`; no randomness source besides the seed.

/// Small xorshift64* generator (deterministic, no dependency).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

/// Mutation kinds (index = `Mutation as usize`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    Truncate,
    ByteNoise,
    ExtremeNumber,
    DeleteRecord,
    RedirectRef,
    SelfRef,
    DanglingRef,
    EmptyList,
    DuplicateId,
    SwapRecords,
    /// Every reference of one record redirected to one target – the record
    /// itself or another record (run 13: self-listing sets / styles).
    FanOut,
    /// One record copied 2–8 times under new ids, next to the original
    /// (run 14: parallel relationships / instances – representation
    /// diamonds); half the time a product-structure record is picked.
    CloneRecord,
}

pub const ALL: [Mutation; 10] = [
    Mutation::Truncate,
    Mutation::ByteNoise,
    Mutation::ExtremeNumber,
    Mutation::DeleteRecord,
    Mutation::RedirectRef,
    Mutation::SelfRef,
    Mutation::DanglingRef,
    Mutation::EmptyList,
    Mutation::DuplicateId,
    Mutation::SwapRecords,
];

/// [`ALL`] plus the mutations added later (run 13). Kept separate so the
/// seeding of [`ALL`]-based sweeps (stacked picks use `ALL.len()`) and the
/// recorded regression seeds stay reproducible.
pub const ALL_V2: [Mutation; 12] = [
    Mutation::Truncate,
    Mutation::ByteNoise,
    Mutation::ExtremeNumber,
    Mutation::DeleteRecord,
    Mutation::RedirectRef,
    Mutation::SelfRef,
    Mutation::DanglingRef,
    Mutation::EmptyList,
    Mutation::DuplicateId,
    Mutation::SwapRecords,
    Mutation::FanOut,
    Mutation::CloneRecord,
];

const EXTREMES: [&str; 10] = [
    "0.",
    "-0.",
    "1.E300",
    "-1.E300",
    "1.E-300",
    "1.E308",
    "-1.",
    "1.E20",
    "3.E-12",
    "100000000.",
];

/// Byte ranges of the DATA section records (`#n = ... ;` lines).
fn record_lines(t: &str) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut pos = 0;
    for line in t.split_inclusive('\n') {
        if line.starts_with('#') {
            v.push((pos, pos + line.len()));
        }
        pos += line.len();
    }
    v
}

/// Positions of `#digits` occurrences after the `=` of a record (references).
fn ref_spans(t: &str) -> Vec<(usize, usize)> {
    let b = t.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        if b[i] == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if b[i] == b'#' && !line_start {
            let s = i + 1;
            let mut e = s;
            while e < b.len() && b[e].is_ascii_digit() {
                e += 1;
            }
            if e > s {
                v.push((s, e));
            }
            i = e;
            continue;
        }
        line_start = false;
        i += 1;
    }
    v
}

/// Spans of real literals (digits with a `.`) outside strings.
fn real_spans(t: &str) -> Vec<(usize, usize)> {
    let b = t.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if c == b'\'' {
            in_str = !in_str;
            i += 1;
            continue;
        }
        if in_str
            || !(c.is_ascii_digit() || c == b'-')
            || (i > 0 && (b[i - 1] == b'#' || b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
        {
            i += 1;
            continue;
        }
        let s = i;
        let mut e = i + 1;
        while e < b.len()
            && (b[e].is_ascii_digit() || matches!(b[e], b'.' | b'E' | b'e' | b'+' | b'-'))
        {
            e += 1;
        }
        if t[s..e].contains('.') {
            v.push((s, e));
        }
        i = e;
    }
    v
}

fn ids(t: &str) -> Vec<u64> {
    record_lines(t)
        .iter()
        .filter_map(|&(s, e)| t[s + 1..e].split('=').next()?.trim().parse().ok())
        .collect()
}

fn replace(t: &str, (s, e): (usize, usize), with: &str) -> String {
    let mut o = String::with_capacity(t.len() + with.len());
    o.push_str(&t[..s]);
    o.push_str(with);
    o.push_str(&t[e..]);
    o
}

/// Apply one mutation of kind `m` to `t`. The result may or may not parse.
pub fn mutate(t: &str, m: Mutation, rng: &mut Rng) -> String {
    match m {
        Mutation::Truncate => {
            let mut cut = rng.below(t.len());
            while !t.is_char_boundary(cut) {
                cut -= 1;
            }
            t[..cut].to_string()
        }
        Mutation::ByteNoise => {
            const NOISE: &[u8] = b"#()=;,.'$*-+0123456789EeTFXAZ_ \n";
            let mut b = t.as_bytes().to_vec();
            for _ in 0..1 + rng.below(4) {
                let i = rng.below(b.len());
                b[i] = NOISE[rng.below(NOISE.len())];
            }
            String::from_utf8(b).unwrap_or_else(|_| t.to_string())
        }
        Mutation::ExtremeNumber => {
            let r = real_spans(t);
            if r.is_empty() {
                return t.to_string();
            }
            let mut o = t.to_string();
            // several numbers of one file, last span first so earlier spans stay valid
            let mut pick: Vec<(usize, usize)> = (0..1 + rng.below(3))
                .map(|_| r[rng.below(r.len())])
                .collect();
            pick.sort();
            pick.dedup();
            for sp in pick.into_iter().rev() {
                o = replace(&o, sp, EXTREMES[rng.below(EXTREMES.len())]);
            }
            o
        }
        Mutation::DeleteRecord => {
            let l = record_lines(t);
            if l.is_empty() {
                return t.to_string();
            }
            replace(t, l[rng.below(l.len())], "")
        }
        Mutation::RedirectRef | Mutation::SelfRef | Mutation::DanglingRef => {
            let r = ref_spans(t);
            let all = ids(t);
            if r.is_empty() || all.is_empty() {
                return t.to_string();
            }
            let sp = r[rng.below(r.len())];
            let to = match m {
                Mutation::RedirectRef => all[rng.below(all.len())],
                Mutation::SelfRef => {
                    // id of the record that contains this reference
                    let line_start = t[..sp.0].rfind('\n').map_or(0, |i| i + 1);
                    t[line_start + 1..]
                        .split('=')
                        .next()
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(1)
                }
                _ => all.iter().max().copied().unwrap_or(0) + 1 + rng.below(1000) as u64,
            };
            replace(t, sp, &to.to_string())
        }
        Mutation::FanOut => {
            let l = record_lines(t);
            let all = ids(t);
            if l.is_empty() || all.is_empty() {
                return t.to_string();
            }
            let (s, e) = l[rng.below(l.len())];
            let line = &t[s..e];
            let own: u64 = line[1..]
                .split('=')
                .next()
                .and_then(|x| x.trim().parse().ok())
                .unwrap_or(1);
            let to = if rng.below(2) == 0 {
                own
            } else {
                all[rng.below(all.len())]
            };
            let spans = ref_spans(line);
            if spans.is_empty() {
                return t.to_string();
            }
            let mut nl = line.to_string();
            for sp in spans.into_iter().rev() {
                nl = replace(&nl, sp, &to.to_string());
            }
            replace(t, (s, e), &nl)
        }
        Mutation::CloneRecord => {
            let l = record_lines(t);
            let all = ids(t);
            if l.is_empty() || all.is_empty() {
                return t.to_string();
            }
            let structural: Vec<(usize, usize)> = l
                .iter()
                .copied()
                .filter(|&(s, e)| {
                    [
                        "RELATIONSHIP",
                        "MAPPED_ITEM",
                        "USAGE",
                        "REPRESENTATION_MAP",
                        "SHAPE_REPRESENTATION",
                    ]
                    .iter()
                    .any(|k| t[s..e].contains(k))
                })
                .collect();
            let (s, e) = if !structural.is_empty() && rng.below(2) == 0 {
                structural[rng.below(structural.len())]
            } else {
                l[rng.below(l.len())]
            };
            let line = &t[s..e];
            let Some(eq) = line.find('=') else {
                return t.to_string();
            };
            let body = line[eq..].trim_end_matches('\n');
            let first = all.iter().max().copied().unwrap_or(0) + 1;
            let mut add = String::new();
            for next in (first..).take(2 + rng.below(7)) {
                add.push_str(&format!("#{next}{body}\n"));
            }
            let mut o = String::with_capacity(t.len() + add.len());
            o.push_str(&t[..e]);
            if !t[..e].ends_with('\n') {
                o.push('\n');
            }
            o.push_str(&add);
            o.push_str(&t[e..]);
            o
        }
        Mutation::EmptyList => {
            let b = t.as_bytes();
            let opens: Vec<usize> = (0..b.len())
                .filter(|&i| b[i] == b'(' && i > 0 && matches!(b[i - 1], b',' | b'('))
                .collect();
            if opens.is_empty() {
                return t.to_string();
            }
            let s = opens[rng.below(opens.len())];
            let mut depth = 0;
            let mut in_str = false;
            for (k, &c) in b.iter().enumerate().skip(s) {
                match c {
                    b'\'' => in_str = !in_str,
                    b'(' if !in_str => depth += 1,
                    b')' if !in_str => {
                        depth -= 1;
                        if depth == 0 {
                            return replace(t, (s, k + 1), "()");
                        }
                    }
                    _ => {}
                }
            }
            t.to_string()
        }
        Mutation::DuplicateId => {
            let l = record_lines(t);
            let all = ids(t);
            if l.len() < 2 {
                return t.to_string();
            }
            let (s, e) = l[rng.below(l.len())];
            let id = all[rng.below(all.len())];
            let line = &t[s..e];
            let body = line.split_once('=').map_or(line, |x| x.1);
            let mut o = t.to_string();
            o.insert_str(e, &format!("#{id}={body}"));
            o
        }
        Mutation::SwapRecords => {
            // swap the bodies of two records (ids stay, types swap places)
            let l = record_lines(t);
            if l.len() < 2 {
                return t.to_string();
            }
            let (a, b) = (l[rng.below(l.len())], l[rng.below(l.len())]);
            if a == b {
                return t.to_string();
            }
            let (a, b) = if a.0 < b.0 { (a, b) } else { (b, a) };
            let split = |sp: (usize, usize)| {
                let line = &t[sp.0..sp.1];
                let k = line.find('=').unwrap_or(0) + 1;
                (&line[..k], &line[k..])
            };
            let ((ha, ba), (hb, bb)) = (split(a), split(b));
            format!("{}{ha}{bb}{}{hb}{ba}{}", &t[..a.0], &t[a.1..b.0], &t[b.1..])
        }
    }
}

/// Synthetic seed models for mutation runs: the catalog plus files that
/// exercise the lowering passes (degree units, CURVE_BOUNDED_SURFACE,
/// SUBFACE, tessellated geometry, revolution torus, PCURVE edges).
pub fn corpus() -> Vec<(String, String)> {
    use crate::synth;
    let mut v: Vec<(String, String)> = synth::catalog()
        .into_iter()
        .map(|(n, f)| (n.to_string(), f.to_string()))
        .collect();
    v.push((
        "degrees".into(),
        synth::to_degrees(&synth::cone_frustum(2.0, 1.0, 3.0)).to_string(),
    ));
    v.push((
        "cbs".into(),
        synth::curve_bounded_surfaces(true).0.to_string(),
    ));
    v.push((
        "subface".into(),
        synth::with_subfaces(&synth::box_part(2.0, 2.0, 1.0)).to_string(),
    ));
    v.push((
        "tess".into(),
        synth::tessellated_box(2.0, 2.0, 1.0, 0.1).to_string(),
    ));
    v.push((
        "torus".into(),
        synth::revolved_torus(3.0, 1.0, true).to_string(),
    ));
    v.push((
        "pcurve".into(),
        synth::with_pcurve_edges(&synth::cylinder_part(1.0, 2.0)).to_string(),
    ));
    v
}

/// [`corpus`] plus an assembly (run 14): a board with three placements of
/// two parts (one on the bottom) as written by [`crate::assembly::export_assembly`]
/// – product structure, transformed relationships and shared representations
/// for the mutations to work on. Used by V2 sweeps.
pub fn corpus_v2() -> Vec<(String, String)> {
    use crate::assembly::{export_assembly, BoardSpec, Placement, Side};
    let mut v = corpus();
    let cat: std::collections::BTreeMap<String, crate::p21::StepFile> = crate::synth::catalog()
        .into_iter()
        .filter(|(n, _)| matches!(*n, "c0603" | "soic8"))
        .map(|(n, f)| (n.to_string(), f))
        .collect();
    if cat.len() == 2 {
        let board = BoardSpec {
            name: "A".into(),
            outline: crate::brep::rounded_rect(0.0, 0.0, 10.0, 8.0, 0.5),
            cutouts: vec![],
            holes: vec![],
            slots: vec![],
            thickness: 1.6,
            color: None,
        };
        let pl = |r: &str, m: &str, x: f64, side: Side| Placement {
            refdes: r.into(),
            model: m.into(),
            x,
            y: 4.0,
            rotation_deg: 90.0,
            side,
            model_offset: crate::geom::Transform::IDENTITY,
        };
        let p = [
            pl("R1", "c0603", 2.0, Side::Top),
            pl("R2", "c0603", 4.0, Side::Bottom),
            pl("U1", "soic8", 7.0, Side::Top),
        ];
        if let Ok((t, _)) = export_assembly(&board, &cat, &p, "a.step", "2026-10-31T00:00:00") {
            v.push(("assembly".into(), t));
        }
    }
    v
}

/// True if the STEP text references `#0` (never a valid instance id).
fn has_ref_zero(t: &str) -> bool {
    let b = t.as_bytes();
    b.windows(3)
        .any(|w| w[0] == b'#' && w[1] == b'0' && !w[2].is_ascii_digit())
}

/// Run every consumer of an untrusted model on `text`: parse, syntax and
/// topology check, scene resolution, tessellation (with `opts`), .glb write
/// and read back, assembly export with the model placed on the bottom side
/// (and its syntax check). `Ok` with a short outcome for handled input
/// (including clean errors); `Err` for a defect: non-finite mesh, unreadable
/// .glb, an assembly with syntax errors the model did not bring along, or a
/// `#0` reference in the output. Panics are not caught here.
pub fn pipeline(text: &str, opts: &crate::mesh::MeshOptions) -> Result<String, String> {
    use crate::assembly::{export_assembly, BoardSpec, Placement, Side};
    use crate::check::{check_solids, check_syntax};
    let f = match crate::p21::parse(text) {
        Ok(f) => f,
        Err(e) => return Ok(format!("parse error {e}")),
    };
    let _ = check_solids(&f);
    let _ = crate::scene::bodies(&f);
    let r = crate::mesh::tessellate_parsed(text, &f, opts);
    if let Ok((m, _)) = &r {
        if m.positions.iter().any(|p| p.iter().any(|v| !v.is_finite())) {
            return Err("non-finite mesh position".into());
        }
        let g = crate::glb::write_glb(m);
        if crate::glb::read_glb(&g).is_none() {
            return Err("glb does not read back".into());
        }
    }
    let board = BoardSpec {
        name: "B".into(),
        outline: crate::brep::rounded_rect(0.0, 0.0, 20.0, 20.0, 1.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    let mut models = std::collections::BTreeMap::new();
    models.insert("m".to_string(), f);
    let p = Placement {
        refdes: "U1".into(),
        model: "m".into(),
        x: 5.0,
        y: 5.0,
        rotation_deg: 30.0,
        side: Side::Bottom,
        model_offset: crate::geom::Transform::IDENTITY,
    };
    match export_assembly(&board, &models, &[p], "a.step", "2026-10-31T00:00:00") {
        Ok((t, _)) => {
            if has_ref_zero(&t) {
                return Err("assembly references #0".into());
            }
            // errors the model brings along are copied, never new ones
            let r = check_syntax(&t);
            let own = check_syntax(text).errors.len();
            if r.errors.len() > own {
                return Err(format!(
                    "assembly: {} syntax errors (model {own}): {:?}",
                    r.errors.len(),
                    r.errors.iter().take(2).collect::<Vec<_>>()
                ));
            }
        }
        Err(e) => return Err(format!("assembly export failed: {e}")),
    }
    Ok(match r {
        Ok((_, c)) => format!("ok {} triangles", c.triangles),
        Err(e) => format!("mesh error {e:?}"),
    })
}
