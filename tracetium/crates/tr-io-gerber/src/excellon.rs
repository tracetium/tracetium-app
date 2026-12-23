//! Excellon / XNC drill file reader (header `M48 … %`, tools `T<n>C<d>`, hits, `G85` slots and routed slots
//! `G00 … M15 G01 … M16`), with the X2 attributes the XNC format carries in comments (`; #@! TF.FileFunction,…`,
//! `; #@! TA.AperFunction,…`).

use std::collections::BTreeMap;

use crate::{unescape, Notes};
use tr_model::{units, Coord, Point};

#[derive(Debug, Clone, PartialEq)]
pub struct DrillTool {
    pub diameter: Coord,
    /// `TA.AperFunction` comment before the tool (e.g. "Plated,PTH,ViaDrill").
    pub function: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrillHit {
    Drill { tool: u32, at: Point },
    Slot { tool: u32, a: Point, b: Point },
}

impl DrillHit {
    pub fn tool(&self) -> u32 {
        match self {
            DrillHit::Drill { tool, .. } | DrillHit::Slot { tool, .. } => *tool,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrillFile {
    /// `TF.FileFunction` fields joined by `,` (e.g. "Plated,1,4,PTH").
    pub file_function: Option<String>,
    pub tools: BTreeMap<u32, DrillTool>,
    pub hits: Vec<DrillHit>,
    pub notes: Notes,
}

impl DrillFile {
    /// Plated (`Some(true)`), non-plated (`Some(false)`) or unknown, from the file function.
    pub fn plated(&self) -> Option<bool> {
        let f = self.file_function.as_deref()?;
        if f.starts_with("NonPlated") {
            Some(false)
        } else if f.starts_with("Plated") {
            Some(true)
        } else {
            None
        }
    }
    /// 1-based copper span `(from, to)` of the file function.
    pub fn span(&self) -> Option<(u8, u8)> {
        let f: Vec<&str> = self.file_function.as_deref()?.split(',').collect();
        Some((f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?))
    }
}

/// Read an Excellon drill file.
pub fn read_excellon(bytes: &[u8]) -> DrillFile {
    let text = String::from_utf8_lossy(bytes);
    let mut f = DrillFile::default();
    let mut unit = units::UNITS_PER_INCH;
    let (mut int, mut dec) = (2u32, 4u32);
    // leading zeros present (LZ) = trailing zeros omitted
    let mut lz = false;
    let mut header = false;
    let mut pending_fn: Option<String> = None;
    let mut tool: Option<u32> = None;
    let mut cur = Point::ORIGIN;
    let mut route_start: Option<Point> = None;
    let mut routing = false;
    let mut route_at = Point::ORIGIN;

    let coord = |s: &str, unit: Coord, int: u32, dec: u32, lz: bool| -> Option<Coord> {
        let s = s.trim();
        if s.contains('.') {
            let v: f64 = s.parse().ok()?;
            return Some((v * unit as f64).round() as Coord);
        }
        let (neg, d) = match s.strip_prefix('-') {
            Some(d) => (true, d),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut d = d.to_string();
        if lz {
            while d.len() < (int + dec) as usize {
                d.push('0');
            }
        }
        let v: i128 = d.parse().ok()?;
        let num = v * unit as i128;
        let den = 10i128.pow(dec);
        let r = ((num + den / 2) / den) as Coord;
        Some(if neg { -r } else { r })
    };
    // X / Y of a line (modal: a missing axis keeps the previous value)
    let xy = |l: &str, prev: Point, unit: Coord, int: u32, dec: u32, lz: bool| -> Option<Point> {
        let xi = l.find('X');
        let yi = l.find('Y');
        if xi.is_none() && yi.is_none() {
            return None;
        }
        let num_at = |i: usize| {
            let r = &l[i + 1..];
            let end = r
                .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
                .unwrap_or(r.len());
            &r[..end]
        };
        let x = xi
            .and_then(|i| coord(num_at(i), unit, int, dec, lz))
            .unwrap_or(prev.x);
        let y = yi
            .and_then(|i| coord(num_at(i), unit, int, dec, lz))
            .unwrap_or(prev.y);
        Some(Point::new(x, y))
    };

    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        if let Some(c) = l.strip_prefix(';') {
            let c = c.trim();
            if let Some(a) = c.strip_prefix("#@!") {
                let a = a.trim();
                if let Some(v) = a.strip_prefix("TF.FileFunction,") {
                    f.file_function = Some(unescape(v));
                } else if let Some(v) = a.strip_prefix("TA.AperFunction,") {
                    pending_fn = Some(unescape(v));
                }
            }
            continue;
        }
        if l == "M48" {
            header = true;
            continue;
        }
        if header {
            if l == "%" || l == "M95" {
                header = false;
                continue;
            }
            if l.starts_with("METRIC") || l.starts_with("INCH") {
                let metric = l.starts_with("METRIC");
                unit = if metric {
                    units::UNITS_PER_MM
                } else {
                    units::UNITS_PER_INCH
                };
                (int, dec) = if metric { (3, 3) } else { (2, 4) };
                for p in l.split(',').skip(1) {
                    match p {
                        "LZ" => lz = true,
                        "TZ" => lz = false,
                        fmtp if fmtp.contains('.') => {
                            let (a, b) = fmtp.split_once('.').unwrap_or(("000", "000"));
                            (int, dec) = (a.len() as u32, b.len() as u32);
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if let Some(t) = l.strip_prefix('T') {
                if let Some(ci) = t.find('C') {
                    let n: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
                    let dstr: String = t[ci + 1..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                        .collect();
                    if let (Ok(n), Ok(d)) = (n.parse::<u32>(), dstr.parse::<f64>()) {
                        f.tools.insert(
                            n,
                            DrillTool {
                                diameter: (d * unit as f64).round() as Coord,
                                function: pending_fn.take(),
                            },
                        );
                        continue;
                    }
                }
            }
            // FMAT, ICI, VER … carry nothing the reader needs
            continue;
        }
        // body
        if l == "M30" || l == "M00" {
            break;
        }
        if let Some(t) = l.strip_prefix('T') {
            if t.chars().all(|c| c.is_ascii_digit()) {
                let n: u32 = t.parse().unwrap_or(0);
                tool = (n != 0).then_some(n);
                continue;
            }
            // a tool definition in the body (older files)
            if let Some(ci) = t.find('C') {
                let n: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
                let dstr: String = t[ci + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if let (Ok(n), Ok(d)) = (n.parse::<u32>(), dstr.parse::<f64>()) {
                    f.tools.insert(
                        n,
                        DrillTool {
                            diameter: (d * unit as f64).round() as Coord,
                            function: pending_fn.take(),
                        },
                    );
                    tool = Some(n);
                }
            }
            continue;
        }
        if l.starts_with("METRIC") {
            unit = units::UNITS_PER_MM;
            continue;
        }
        if l.starts_with("INCH") {
            unit = units::UNITS_PER_INCH;
            continue;
        }
        if l == "M71" {
            unit = units::UNITS_PER_MM;
            continue;
        }
        if l == "M72" {
            unit = units::UNITS_PER_INCH;
            continue;
        }
        if l == "G05" || l == "G90" || l == "M17" {
            routing = false;
            continue;
        }
        if l == "G91" {
            f.notes
                .add("incremental drill coordinates (G91) are not read");
            continue;
        }
        if l == "M15" {
            routing = true;
            route_start = Some(route_at);
            continue;
        }
        if l == "M16" {
            routing = false;
            route_start = None;
            continue;
        }
        if let Some(rest) = l.strip_prefix("G00") {
            if let Some(p) = xy(rest, cur, unit, int, dec, lz) {
                route_at = p;
                cur = p;
            }
            continue;
        }
        if let Some(rest) = l.strip_prefix("G01") {
            if let Some(p) = xy(rest, route_at, unit, int, dec, lz) {
                if routing {
                    if let (Some(t), Some(a)) = (tool, route_start) {
                        f.hits.push(DrillHit::Slot { tool: t, a, b: p });
                    }
                    route_start = Some(p);
                }
                route_at = p;
                cur = p;
            }
            continue;
        }
        if l.starts_with("G02") || l.starts_with("G03") {
            f.notes.add("routed arcs (G02 / G03) are not read");
            continue;
        }
        if let Some(i) = l.find("G85") {
            let a = xy(&l[..i], cur, unit, int, dec, lz);
            let b = a.and_then(|a| xy(&l[i + 3..], a, unit, int, dec, lz));
            match (tool, a, b) {
                (Some(t), Some(a), Some(b)) => {
                    f.hits.push(DrillHit::Slot { tool: t, a, b });
                    cur = b;
                }
                _ => f.notes.add("slot (G85) without a tool or coordinates"),
            }
            continue;
        }
        if let Some(p) = xy(l, cur, unit, int, dec, lz) {
            match tool {
                Some(t) => f.hits.push(DrillHit::Drill { tool: t, at: p }),
                None => f.notes.add("hit without a selected tool"),
            }
            cur = p;
            continue;
        }
        if !(l.starts_with('G') || l.starts_with('M')) {
            f.notes.add("drill statement not read");
        }
    }
    let unknown = f
        .hits
        .iter()
        .filter(|h| !f.tools.contains_key(&h.tool()))
        .count();
    for _ in 0..unknown {
        f.notes.add("hit with an undefined tool (not read)");
    }
    let tools = f.tools.clone();
    f.hits.retain(|h| tools.contains_key(&h.tool()));
    f
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn integer_formats() {
        // inch, leading zeros kept (trailing omitted), 2.4: X015 → 01.5000
        let d = b"M48\nINCH,LZ\nT1C0.0236\n%\nT1\nX015Y-0025\nM30\n";
        let f = read_excellon(d);
        assert_eq!(
            f.hits,
            vec![DrillHit::Drill {
                tool: 1,
                at: Point::new(units::inch(1.5), units::inch(-0.25))
            }]
        );
        // metric, trailing zeros kept (leading omitted), 3.3: X1500 → 1.500 mm
        let d = b"M48\nMETRIC,TZ\nT01C0.30\n%\nT01\nX1500Y250\nY500\nM30\n";
        let f = read_excellon(d);
        assert_eq!(f.hits.len(), 2);
        assert_eq!(
            f.hits[1],
            DrillHit::Drill {
                tool: 1,
                at: Point::new(units::mm(1.5), units::mm(0.5))
            }
        );
        assert_eq!(f.tools[&1].diameter, units::mm(0.3));
    }

    #[test]
    fn g85_slot() {
        let d = b"M48\nMETRIC\nT2C1.0\n%\nT2\nX1.0Y1.0G85X3.0Y1.0\nM30\n";
        let f = read_excellon(d);
        assert_eq!(
            f.hits,
            vec![DrillHit::Slot {
                tool: 2,
                a: Point::mm(1.0, 1.0),
                b: Point::mm(3.0, 1.0)
            }]
        );
    }
}
