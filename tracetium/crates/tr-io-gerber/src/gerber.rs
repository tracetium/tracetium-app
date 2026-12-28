//! Gerber layer file reader (Ucamco Gerber Layer Format Specification, RS-274X with X2 attributes).
//!
//! Read: `%FS` (leading / trailing zero omission, absolute), `%MO`, `%AD` (C / R / O / P and macros), `%AM`,
//! `%LP`, `%TF` / `%TA` / `%TO` / `%TD`, `%IP` (deprecated image polarity), `G01/G02/G03`, `G74/G75`, `G36/G37`,
//! `G70/G71`, `G90/G91`, `G54`, `Dnn`, `D01/D02/D03`, `M02`. Not read (a note each): step and repeat, block
//! apertures, mirroring / rotation / scaling of objects, incremental coordinates.

use std::collections::BTreeMap;

use crate::macros::{self, Macro, Poly};
use crate::{coordinate, length, short, unescape, Notes, MAX_COORD};
use tr_model::{units, ArcEdge, Contour, Coord, Point, Vertex};

/// Standard aperture templates and macro apertures. Sizes in board units.
#[derive(Debug, Clone, PartialEq)]
pub enum Template {
    Circle {
        d: Coord,
        hole: Coord,
    },
    Rect {
        w: Coord,
        h: Coord,
        hole: Coord,
    },
    Obround {
        w: Coord,
        h: Coord,
        hole: Coord,
    },
    Polygon {
        d: Coord,
        vertices: u32,
        rotation: f64,
        hole: Coord,
    },
    /// A macro aperture: macro name, parameters in file units, the evaluated polygons.
    Macro {
        name: String,
        params: Vec<f64>,
        polys: Vec<Poly>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Aperture {
    pub template: Template,
    /// `.AperFunction` of the aperture (its fields joined by `,`).
    pub function: Option<String>,
    /// Board units per file unit of the file the aperture came from (macro parameters are in file units).
    pub unit: f64,
}

impl Aperture {
    /// The aperture as polygons (dark / clear in order) relative to the flash point, chord error ≤ `tol`.
    pub fn polygons(&self, tol: f64) -> Vec<Poly> {
        let hole = |h: Coord, out: &mut Vec<Poly>| {
            if h > 0 {
                out.push((false, macros::circle(0.0, 0.0, h as f64 / 2.0, tol)));
            }
        };
        let mut out = Vec::new();
        match &self.template {
            Template::Circle { d, hole: h } => {
                out.push((true, macros::circle(0.0, 0.0, *d as f64 / 2.0, tol)));
                hole(*h, &mut out);
            }
            Template::Rect { w, h, hole: ho } => {
                let (x, y) = (*w as f64 / 2.0, *h as f64 / 2.0);
                out.push((true, vec![(-x, -y), (x, -y), (x, y), (-x, y)]));
                hole(*ho, &mut out);
            }
            Template::Obround { w, h, hole: ho } => {
                out.push((true, obround(*w as f64, *h as f64, tol)));
                hole(*ho, &mut out);
            }
            Template::Polygon {
                d,
                vertices,
                rotation,
                hole: h,
            } => {
                let n = (*vertices).clamp(3, 12) as usize;
                let r = *d as f64 / 2.0;
                out.push((
                    true,
                    (0..n)
                        .map(|i| {
                            let t = (rotation + 360.0 * i as f64 / n as f64).to_radians();
                            (r * t.cos(), r * t.sin())
                        })
                        .collect(),
                ));
                hole(*h, &mut out);
            }
            Template::Macro { polys, .. } => out.extend(polys.iter().cloned()),
        }
        out
    }

    /// Diameter of a circular aperture.
    pub fn circle_d(&self) -> Option<Coord> {
        match self.template {
            Template::Circle { d, .. } => Some(d),
            _ => None,
        }
    }

    /// Half extent of the aperture's dark polygons (x, y), board units.
    pub fn half_extent(&self) -> (Coord, Coord) {
        let mut m = (0.0f64, 0.0f64);
        for (dark, ps) in self.polygons(units::mm(0.001) as f64) {
            if dark {
                for p in ps {
                    m = (m.0.max(p.0.abs()), m.1.max(p.1.abs()));
                }
            }
        }
        (m.0.round() as Coord, m.1.round() as Coord)
    }
}

/// Stadium `w` × `h` centred on the origin (CCW).
pub fn obround(w: f64, h: f64, tol: f64) -> Vec<(f64, f64)> {
    let r = w.min(h) / 2.0;
    let n = macros::circle_segments(r, tol).max(8) / 2;
    let (ax, ay) = if w >= h {
        (w / 2.0 - r, 0.0)
    } else {
        (0.0, h / 2.0 - r)
    };
    let base = if w >= h { -90.0f64 } else { 0.0 };
    let mut out = Vec::new();
    // first end cap at (+ax, +ay), then at (−ax, −ay)
    for (k, (cx, cy)) in [(ax, ay), (-ax, -ay)].into_iter().enumerate() {
        for i in 0..=n {
            let t = (base + 180.0 * k as f64 + 180.0 * i as f64 / n as f64).to_radians();
            out.push((cx + r * t.cos(), cy + r * t.sin()));
        }
    }
    out
}

/// Graphical object kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum GShape {
    Flash {
        ap: u32,
        at: Point,
    },
    Line {
        ap: u32,
        a: Point,
        b: Point,
    },
    /// Arc drawn with an aperture; `start == end` = full circle.
    Arc {
        ap: u32,
        start: Point,
        end: Point,
        center: Point,
        ccw: bool,
    },
    /// One contour of a region statement (edges straight or arcs).
    Region(Contour),
}

/// One graphical object with its polarity and object attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct GObj {
    pub shape: GShape,
    /// `%LPD%` (true) or `%LPC%`.
    pub dark: bool,
    /// `.N` net: `None` = no attribute, `Some("")` = explicitly no net.
    pub net: Option<String>,
    /// `.P` refdes and pin.
    pub pad: Option<(String, String)>,
    /// `.C` refdes of the component the object belongs to.
    pub component: Option<String>,
    /// `.AperFunction` (of the aperture, or the one in force at a region statement).
    pub function: Option<String>,
}

/// A read layer file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    /// `%TF.FileFunction` fields joined by `,` (e.g. "Copper,L1,Top,Signal").
    pub file_function: Option<String>,
    /// `%TF.FilePolarity,Negative` or `%IPNEG%`.
    pub negative: bool,
    pub apertures: BTreeMap<u32, Aperture>,
    pub objects: Vec<GObj>,
    /// Whether any object carried a `.N` attribute.
    pub has_nets: bool,
    pub notes: Notes,
}

struct Fmt {
    int: u32,
    dec: u32,
    trailing: bool,
    /// board units per file unit (mm or inch)
    unit: Coord,
    set: bool,
}

impl Fmt {
    fn coord(&self, s: &str) -> Option<Coord> {
        coordinate(s, self.int, self.dec, self.trailing, self.unit)
    }
}

/// Object attributes in force (`%TO…%`).
#[derive(Default)]
struct ObjAttrs {
    net: Option<String>,
    pad: Option<(String, String)>,
    component: Option<String>,
}

/// Attribute names of the format specification the reader knows; any other one is noted. Those without a field in
/// [`Image`] / [`GObj`] say nothing about the picture or its nets.
const FILE_ATTRS: [&str; 8] = [
    "Part",
    "FileFunction",
    "FilePolarity",
    "SameCoordinates",
    "CreationDate",
    "GenerationSoftware",
    "ProjectId",
    "MD5",
];
const APERTURE_ATTRS: [&str; 3] = ["AperFunction", "DrillTolerance", "FlashText"];
const OBJECT_ATTRS: [&str; 16] = [
    "N", "P", "C", "CRot", "CMfr", "CMPN", "CPkg", "CMnt", "CFtp", "CPgN", "CPgD", "CHgt", "CLbN",
    "CLbD", "CSup", "CVal",
];

/// Note an attribute that is not one of `known`. `cmd` = `TF` / `TA` / `TO`, `name` with the leading dot of a
/// standard attribute (one without it is the file's own).
fn note_attribute(notes: &mut Notes, cmd: &str, name: &str, known: &[&str]) {
    if !name.strip_prefix('.').is_some_and(|n| known.contains(&n)) {
        notes.add(format!("attribute %{cmd}{}% is not known", short(name)));
    }
}

/// Split the file into statements: `(true, blocks)` for an extended command `%…%`, `(false, [word])` otherwise.
fn statements(text: &str) -> Vec<(bool, Vec<String>)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut ext = false;
    let mut blocks: Vec<String> = Vec::new();
    for c in text.chars() {
        match c {
            '%' => {
                if ext {
                    if !cur.trim().is_empty() {
                        blocks.push(std::mem::take(&mut cur));
                    }
                    out.push((true, std::mem::take(&mut blocks)));
                    cur.clear();
                } else {
                    if !cur.trim().is_empty() {
                        // an unterminated word before `%`: keep it as a word
                        out.push((false, vec![std::mem::take(&mut cur)]));
                    }
                    cur.clear();
                }
                ext = !ext;
            }
            '*' => {
                if ext {
                    blocks.push(std::mem::take(&mut cur));
                } else {
                    out.push((false, vec![std::mem::take(&mut cur)]));
                }
            }
            '\r' | '\n' => {}
            _ => cur.push(c),
        }
    }
    out
}

/// Fields of an attribute command body (`.N,a,b` → ["N", "a", "b"] after the dot), unescaped.
fn attr_fields(body: &str) -> Vec<String> {
    body.split(',').map(unescape).collect()
}

/// Read a Gerber layer file. `tol` = chord tolerance (board units) for macro / obround polygons.
pub fn read_gerber(bytes: &[u8], tol: Coord) -> Image {
    let text = String::from_utf8_lossy(bytes);
    let mut img = Image::default();
    let mut fmt = Fmt {
        int: 3,
        dec: 6,
        trailing: false,
        unit: units::UNITS_PER_MM,
        set: false,
    };
    let mut unit_set = false;
    let mut macros_by_name: BTreeMap<String, Macro> = BTreeMap::new();
    let mut aper_attrs: BTreeMap<String, String> = BTreeMap::new();
    let mut attrs = ObjAttrs::default();
    let mut dark = true;
    let mut cur_ap: Option<u32> = None;
    let mut cur = Point::ORIGIN;
    // false after an unreadable coordinate: the current point is unknown until both axes are given again
    let mut cur_known = true;
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Linear,
        Cw,
        Ccw,
    }
    let mut mode = Mode::Linear;
    let mut multi = true;
    let mut region: Option<Vec<Vertex>> = None;
    // the current contour lost a vertex to an unreadable coordinate: it is not used
    let mut broken = false;
    let tolf = tol as f64;

    // close the current region contour into an object
    fn close(region: &mut Option<Vec<Vertex>>, broken: &mut bool) -> Option<Contour> {
        let vs = region.as_mut()?;
        if std::mem::take(broken) {
            vs.clear();
            return None;
        }
        if vs.len() < 2 && vs.first().map(|v| v.arc.is_none()).unwrap_or(true) {
            vs.clear();
            return None;
        }
        // the closing vertex repeats the first: drop it
        let mut v = std::mem::take(vs);
        if v.len() > 1 && v.last().map(|l| l.p) == v.first().map(|f| f.p) {
            let last = v.pop().expect("len > 1");
            let _ = last;
        }
        Some(Contour { vertices: v })
    }

    for (ext, blocks) in statements(&text) {
        if ext {
            let Some(first) = blocks.first() else {
                continue;
            };
            let head = first.trim();
            if head.starts_with("AM") {
                let refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
                if let Some(m) = macros::parse_macro(&refs, &mut img.notes) {
                    macros_by_name.insert(m.name.clone(), m);
                }
                continue;
            }
            for b in &blocks {
                let b = b.trim();
                if let Some(r) = b.strip_prefix("FS") {
                    // FS L|T A|I X<i><d> Y<i><d>
                    fmt.trailing = r.starts_with('T');
                    if r.get(1..2) == Some("I") {
                        img.notes.add("incremental coordinates (FSxI) are not read");
                    }
                    if let Some(x) = r.find('X') {
                        let d: Vec<u32> = r[x + 1..]
                            .chars()
                            .take(2)
                            .filter_map(|c| c.to_digit(10))
                            .collect();
                        if d.len() == 2 {
                            fmt.int = d[0];
                            fmt.dec = d[1];
                            fmt.set = true;
                        }
                    }
                } else if let Some(r) = b.strip_prefix("MO") {
                    fmt.unit = if r.starts_with("IN") {
                        units::UNITS_PER_INCH
                    } else {
                        units::UNITS_PER_MM
                    };
                    unit_set = true;
                } else if let Some(r) = b.strip_prefix("LP") {
                    dark = !r.starts_with('C');
                } else if let Some(r) = b.strip_prefix("IP") {
                    img.negative = r.starts_with("NEG");
                } else if let Some(r) = b.strip_prefix("AD") {
                    read_ad(r, &fmt, &macros_by_name, &aper_attrs, tolf, &mut img);
                } else if let Some(r) = b.strip_prefix("TF") {
                    let f = attr_fields(r);
                    note_attribute(&mut img.notes, "TF", &f[0], &FILE_ATTRS);
                    match f[0].as_str() {
                        ".FileFunction" => img.file_function = Some(f[1..].join(",")),
                        ".FilePolarity" => img.negative = f.get(1).is_some_and(|p| p == "Negative"),
                        _ => {}
                    }
                } else if let Some(r) = b.strip_prefix("TA") {
                    let f = attr_fields(r);
                    note_attribute(&mut img.notes, "TA", &f[0], &APERTURE_ATTRS);
                    let name = f[0].trim_start_matches('.').to_string();
                    aper_attrs.insert(name, f[1..].join(","));
                } else if let Some(r) = b.strip_prefix("TO") {
                    let f = attr_fields(r);
                    note_attribute(&mut img.notes, "TO", &f[0], &OBJECT_ATTRS);
                    match f[0].as_str() {
                        ".N" => {
                            attrs.net = Some(f.get(1).cloned().unwrap_or_default());
                            img.has_nets = true;
                        }
                        ".C" => attrs.component = f.get(1).cloned(),
                        ".P" => {
                            attrs.pad = Some((
                                f.get(1).cloned().unwrap_or_default(),
                                f.get(2).cloned().unwrap_or_default(),
                            ))
                        }
                        _ => {}
                    }
                } else if let Some(r) = b.strip_prefix("TD") {
                    let r = r.trim_start_matches('.');
                    match r {
                        "" => {
                            aper_attrs.clear();
                            attrs = ObjAttrs::default();
                        }
                        "N" => attrs.net = None,
                        "P" => attrs.pad = None,
                        "C" => attrs.component = None,
                        k => {
                            aper_attrs.remove(k);
                        }
                    }
                } else if b.starts_with("SR") {
                    if b != "SR" && b != "SRX1Y1I0J0" && !b.starts_with("SRX1Y1") {
                        img.notes.add(
                            "step and repeat (%SR%) is not read – objects of the block appear once",
                        );
                    }
                } else if b.starts_with("AB") {
                    img.notes.add("block apertures (%AB%) are not read");
                } else if let Some(r) = b.strip_prefix("LM") {
                    if r != "N" {
                        img.notes.add("object mirroring (%LM%) is not read");
                    }
                } else if let Some(r) = b.strip_prefix("LR") {
                    if r.parse::<f64>().map(|v| v != 0.0).unwrap_or(true) {
                        img.notes.add("object rotation (%LR%) is not read");
                    }
                } else if let Some(r) = b.strip_prefix("LS") {
                    if r.parse::<f64>().map(|v| v != 1.0).unwrap_or(true) {
                        img.notes.add("object scaling (%LS%) is not read");
                    }
                }
            }
            continue;
        }
        let w = blocks[0].trim();
        if w.is_empty() || w.starts_with("G04") || w.starts_with("G4 ") {
            continue;
        }
        if w.starts_with("M02") || w.starts_with("M00") || w.starts_with("M01") {
            break;
        }
        // split the word into letter + number codes
        let mut codes: Vec<(char, &str)> = Vec::new();
        let bytes = w.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i] as char;
            if c.is_ascii_alphabetic() {
                let st = i + 1;
                let mut j = st;
                while j < bytes.len()
                    && (bytes[j].is_ascii_digit() || matches!(bytes[j], b'-' | b'+' | b'.'))
                {
                    j += 1;
                }
                codes.push((c.to_ascii_uppercase(), &w[st..j]));
                i = j;
            } else {
                i += 1;
            }
        }
        let (mut x, mut y, mut ii, mut jj) = (None, None, None, None);
        // a coordinate / an arc offset that is there but not readable
        let (mut bad_xy, mut bad_ij) = (false, false);
        let mut op: Option<u32> = None;
        for (c, v) in &codes {
            match c {
                'G' => match v.parse::<u32>().unwrap_or(9999) {
                    1 => mode = Mode::Linear,
                    2 => mode = Mode::Cw,
                    3 => mode = Mode::Ccw,
                    74 => multi = false,
                    75 => multi = true,
                    36 => (region, broken) = (Some(Vec::new()), false),
                    37 => {
                        if let Some(c) = close(&mut region, &mut broken) {
                            img.objects.push(obj(
                                GShape::Region(c),
                                dark,
                                &attrs,
                                aper_attrs.get("AperFunction").cloned(),
                            ));
                        }
                        region = None;
                    }
                    70 => {
                        fmt.unit = units::UNITS_PER_INCH;
                        unit_set = true;
                    }
                    71 => {
                        fmt.unit = units::UNITS_PER_MM;
                        unit_set = true;
                    }
                    91 => img.notes.add("incremental coordinates (G91) are not read"),
                    54 | 55 | 90 => {}
                    _ => img.notes.add(format!("G code G{v} not read")),
                },
                'X' => {
                    x = fmt.coord(v);
                    bad_xy |= x.is_none();
                }
                'Y' => {
                    y = fmt.coord(v);
                    bad_xy |= y.is_none();
                }
                'I' => {
                    ii = fmt.coord(v);
                    bad_ij |= ii.is_none();
                }
                'J' => {
                    jj = fmt.coord(v);
                    bad_ij |= jj.is_none();
                }
                'D' => {
                    let d = v.parse::<u32>().unwrap_or(0);
                    if d >= 10 {
                        cur_ap = Some(d);
                    } else {
                        op = Some(d);
                    }
                }
                'M' => {}
                _ => {}
            }
        }
        if !fmt.set && (x.is_some() || y.is_some()) {
            img.notes
                .add("no format statement (%FS%): coordinates read as 3.6");
            fmt.set = true;
        }
        if !unit_set && (x.is_some() || y.is_some()) {
            img.notes
                .add("no unit statement (%MO%): millimetres assumed");
            unit_set = true;
        }
        let has_xy = x.is_some() || y.is_some() || bad_xy;
        // a coordinate word without D code repeats D01 (deprecated, still common)
        let op = op.or(if has_xy { Some(1) } else { None });
        let Some(op) = op else { continue };
        let to = Point::new(x.unwrap_or(cur.x), y.unwrap_or(cur.y));
        let to_known = !bad_xy && (cur_known || (x.is_some() && y.is_some()));
        let from_known = std::mem::replace(&mut cur_known, to_known);
        let usable = match op {
            // an arc whose offset is lost has no centre
            1 => to_known && from_known && !(bad_ij && mode != Mode::Linear),
            _ => to_known,
        };
        if !usable {
            img.notes
                .add("coordinates missing, unreadable or beyond 10 m (the object is not read)");
            if op == 2 && region.as_ref().is_some_and(|r| !r.is_empty()) {
                // the contour before this move is complete
                if let Some(c) = close(&mut region, &mut broken) {
                    img.objects.push(obj(
                        GShape::Region(c),
                        dark,
                        &attrs,
                        aper_attrs.get("AperFunction").cloned(),
                    ));
                }
            }
            broken = region.is_some();
            if to_known {
                cur = to;
            }
            continue;
        }
        match op {
            2 => {
                if let Some(nonempty) = region.as_ref().map(|r| !r.is_empty()) {
                    if nonempty {
                        if let Some(c) = close(&mut region, &mut broken) {
                            img.objects.push(obj(
                                GShape::Region(c),
                                dark,
                                &attrs,
                                aper_attrs.get("AperFunction").cloned(),
                            ));
                        }
                    }
                    region = Some(vec![Vertex::line(to)]);
                    broken = false;
                }
                cur = to;
            }
            1 => {
                let arc = if mode == Mode::Linear {
                    None
                } else {
                    let (i, j) = (ii.unwrap_or(0), jj.unwrap_or(0));
                    let ccw = mode == Mode::Ccw;
                    let c = if multi {
                        Point::new(cur.x + i, cur.y + j)
                    } else {
                        quadrant_center(cur, to, i.abs(), j.abs(), ccw)
                    };
                    Some((c, ccw))
                };
                if let Some(r) = region.as_mut() {
                    if r.is_empty() {
                        r.push(Vertex::line(cur));
                    }
                    if let Some((c, ccw)) = arc {
                        if to == cur {
                            // full circle inside a contour: two half arcs
                            let opp = Point::new(2 * c.x - cur.x, 2 * c.y - cur.y);
                            r.last_mut().expect("non-empty").arc = Some(ArcEdge { center: c, ccw });
                            r.push(Vertex {
                                p: opp,
                                arc: Some(ArcEdge { center: c, ccw }),
                            });
                            r.push(Vertex::line(to));
                        } else {
                            r.last_mut().expect("non-empty").arc = Some(ArcEdge { center: c, ccw });
                            r.push(Vertex::line(to));
                        }
                    } else {
                        r.push(Vertex::line(to));
                    }
                } else if let Some(ap) = cur_ap {
                    let shape = match arc {
                        None => GShape::Line { ap, a: cur, b: to },
                        Some((center, ccw)) => GShape::Arc {
                            ap,
                            start: cur,
                            end: to,
                            center,
                            ccw,
                        },
                    };
                    let function = aperture_function(&img, ap);
                    img.objects.push(obj(shape, dark, &attrs, function));
                } else {
                    img.notes.add("draw without a selected aperture");
                }
                cur = to;
            }
            3 => {
                if let Some(ap) = cur_ap {
                    let function = aperture_function(&img, ap);
                    let shape = GShape::Flash { ap, at: to };
                    img.objects.push(obj(shape, dark, &attrs, function));
                } else {
                    img.notes.add("flash without a selected aperture");
                }
                cur = to;
            }
            _ => {}
        }
    }
    if region.as_ref().is_some_and(|r| !r.is_empty()) {
        img.notes
            .add("region without an end (G37): its last contour is not read");
    }
    // objects using an undefined aperture
    let undefined = img
        .objects
        .iter()
        .filter(|o| match o.shape {
            GShape::Flash { ap, .. } | GShape::Line { ap, .. } | GShape::Arc { ap, .. } => {
                !img.apertures.contains_key(&ap)
            }
            GShape::Region(_) => false,
        })
        .count();
    for _ in 0..undefined {
        img.notes
            .add("object with an undefined aperture (not read)");
    }
    img.objects.retain(|o| match o.shape {
        GShape::Flash { ap, .. } | GShape::Line { ap, .. } | GShape::Arc { ap, .. } => {
            img.apertures.contains_key(&ap)
        }
        GShape::Region(_) => true,
    });
    img
}

fn obj(shape: GShape, dark: bool, attrs: &ObjAttrs, function: Option<String>) -> GObj {
    GObj {
        shape,
        dark,
        net: attrs.net.clone(),
        pad: attrs.pad.clone(),
        component: attrs.component.clone(),
        function,
    }
}

fn aperture_function(img: &Image, ap: u32) -> Option<String> {
    img.apertures.get(&ap).and_then(|a| a.function.clone())
}

/// Centre of a single-quadrant arc (G74): the signs of the unsigned offsets that put both ends on one circle with a
/// sweep of at most 90° in the arc's direction.
fn quadrant_center(s: Point, e: Point, i: Coord, j: Coord, ccw: bool) -> Point {
    let mut best = (f64::MAX, Point::new(s.x + i, s.y + j));
    for (si, sj) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        let c = Point::new(s.x + si * i, s.y + sj * j);
        let rs = (((s.x - c.x) as f64).powi(2) + ((s.y - c.y) as f64).powi(2)).sqrt();
        let re = (((e.x - c.x) as f64).powi(2) + ((e.y - c.y) as f64).powi(2)).sqrt();
        let a0 = ((s.y - c.y) as f64).atan2((s.x - c.x) as f64);
        let a1 = ((e.y - c.y) as f64).atan2((e.x - c.x) as f64);
        let mut sweep = if ccw { a1 - a0 } else { a0 - a1 };
        while sweep < 0.0 {
            sweep += std::f64::consts::TAU;
        }
        if sweep <= std::f64::consts::FRAC_PI_2 + 1e-6 {
            let err = (rs - re).abs();
            if err < best.0 {
                best = (err, c);
            }
        }
    }
    best.1
}

fn read_ad(
    r: &str,
    fmt: &Fmt,
    macros_by_name: &BTreeMap<String, Macro>,
    attrs: &BTreeMap<String, String>,
    tol: f64,
    img: &mut Image,
) {
    // D<nn><template>[,<p>X<p>…]
    let Some(r) = r.strip_prefix('D') else { return };
    let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(code) = digits.parse::<u32>() else {
        return;
    };
    let rest = &r[digits.len()..];
    let (name, params) = match rest.split_once(',') {
        Some((n, p)) => (n, p),
        None => (rest, ""),
    };
    let nums: Vec<f64> = if params.is_empty() {
        Vec::new()
    } else {
        params
            .split(['X', 'x'])
            .filter_map(|v| v.trim().parse().ok())
            .collect()
    };
    let g = |i: usize| nums.get(i).copied().unwrap_or(0.0);
    // a size below zero, not a number or beyond the range marks a damaged definition
    let mut usable = true;
    let mut size = |i: usize| {
        let v = length(g(i), fmt.unit).filter(|v| *v >= 0);
        usable &= v.is_some();
        v.unwrap_or(0)
    };
    let template = match name {
        "C" => Template::Circle {
            d: size(0),
            hole: size(1),
        },
        "R" => Template::Rect {
            w: size(0),
            h: size(1),
            hole: size(2),
        },
        "O" => Template::Obround {
            w: size(0),
            h: size(1),
            hole: size(2),
        },
        "P" => Template::Polygon {
            d: size(0),
            vertices: g(1) as u32,
            rotation: g(2),
            hole: size(3),
        },
        m => match macros_by_name.get(m) {
            Some(mac) => {
                let polys = macros::evaluate(mac, &nums, fmt.unit as f64, tol, &mut img.notes);
                let inside = |v: f64| v.abs() <= MAX_COORD as f64;
                usable = polys
                    .iter()
                    .flat_map(|p| &p.1)
                    .all(|p| inside(p.0) && inside(p.1));
                Template::Macro {
                    name: m.to_string(),
                    params: nums.clone(),
                    polys,
                }
            }
            None => {
                img.notes
                    .add(format!("aperture D{code} uses an undefined macro {m}"));
                return;
            }
        },
    };
    if !usable {
        img.apertures.remove(&code);
        img.notes
            .add(format!("aperture D{code} has an unusable size (not read)"));
        return;
    }
    img.apertures.insert(
        code,
        Aperture {
            template,
            function: attrs.get("AperFunction").cloned(),
            unit: fmt.unit as f64,
        },
    );
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn trailing_zero_format_and_inches() {
        let g = b"%FSTAX24Y24*%%MOIN*%%ADD10C,0.01*%D10*X01Y005D03*M02*";
        let img = read_gerber(g, 1000);
        assert_eq!(img.objects.len(), 1);
        // X01 → 01|0000 → 1.0 inch ; Y005 → 00|5000 → 0.5 inch
        assert_eq!(
            img.objects[0].shape,
            GShape::Flash {
                ap: 10,
                at: Point::new(units::inch(1.0), units::inch(0.5))
            }
        );
        assert_eq!(img.apertures[&10].circle_d(), Some(units::inch(0.01)));
    }

    #[test]
    fn single_quadrant_arc() {
        // G74: CCW quarter from (1,0) to (0,1) around the origin, offsets unsigned
        let g = b"%FSLAX36Y36*%%MOMM*%%ADD10C,0.1*%D10*G74*X1000000Y0D02*G03X0Y1000000I1000000J0D01*M02*";
        let img = read_gerber(g, 1000);
        match &img.objects[0].shape {
            GShape::Arc { center, ccw, .. } => {
                assert_eq!(*center, Point::ORIGIN);
                assert!(*ccw);
            }
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn region_contours_polarity_and_attributes() {
        let g = b"%FSLAX46Y46*%\n%MOMM*%\n%TO.N,GND*%\nG36*\nX0Y0D02*\nG01*\nX1000000Y0D01*\nX1000000Y1000000D01*\nX0Y0D01*\nX2000000Y0D02*\nX3000000Y0D01*\nX3000000Y1000000D01*\nX2000000Y0D01*\nG37*\n%LPC*%\n%TD*%\nG36*\nX0Y0D02*\nG75*\nG03X0Y0I500000J0D01*\nG37*\nM02*\n";
        let img = read_gerber(g, 1000);
        assert_eq!(img.objects.len(), 3);
        assert!(img.has_nets);
        assert_eq!(img.objects[0].net.as_deref(), Some("GND"));
        assert!(img.objects[0].dark);
        match &img.objects[0].shape {
            GShape::Region(c) => assert_eq!(c.vertices.len(), 3),
            s => panic!("{s:?}"),
        }
        assert!(!img.objects[2].dark);
        assert_eq!(img.objects[2].net, None);
        match &img.objects[2].shape {
            GShape::Region(c) => {
                assert_eq!(c.vertices.len(), 2, "a full circle = two half arcs");
                assert!(c.vertices.iter().all(|v| v.arc.is_some()));
            }
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn unknown_constructs_are_noted() {
        let g = b"%FSLAX46Y46*%%MOMM*%%SRX2Y2I1J1*%%ADD10C,1*%D10*X0Y0D03*%SR*%D11*X1Y1D03*M02*";
        let img = read_gerber(g, 1000);
        assert_eq!(img.objects.len(), 1);
        let n = img.notes.lines().join("|");
        assert!(n.contains("step and repeat"), "{n}");
        assert!(n.contains("undefined aperture"), "{n}");
    }

    #[test]
    fn obround_polygon_extent() {
        let p = obround(3.0, 1.0, 0.001);
        let maxx = p.iter().map(|q| q.0).fold(f64::MIN, f64::max);
        let maxy = p.iter().map(|q| q.1).fold(f64::MIN, f64::max);
        assert!(
            (maxx - 1.5).abs() < 1e-6 && (maxy - 0.5).abs() < 1e-3,
            "{maxx} {maxy}"
        );
    }

    #[test]
    fn the_component_attribute_and_unknown_attributes() {
        let g = b"%FSLAX46Y46*%%MOMM*%%TF.Part,Single*%%TFMyFile,1*%%TA.AperFunction,SMDPad,CuDef*%%TAMine,2*%\
%ADD10C,1*%%TD*%D10*%TO.C,U1*%%TO.P,U1,3*%%TO.CVal,10k*%%TO.Later,x*%X0Y0D03*%TD.C*%X1Y0D03*%TO.C,U2*%%TD*%X2Y0D03*M02*";
        let img = read_gerber(g, 1000);
        let c: Vec<_> = img.objects.iter().map(|o| o.component.as_deref()).collect();
        assert_eq!(c, [Some("U1"), None, None]);
        assert_eq!(img.objects[0].function.as_deref(), Some("SMDPad,CuDef"));
        assert_eq!(
            img.notes.lines(),
            [
                "attribute %TAMine% is not known",
                "attribute %TFMyFile% is not known",
                "attribute %TO.Later% is not known"
            ]
        );
    }

    /// Statements after a head with a 1 mm round aperture selected.
    fn read_body(body: &str) -> Image {
        let s = format!("%FSLAX36Y36*%%MOMM*%%ADD10C,1*%D10*G01*{body}M02*");
        read_gerber(s.as_bytes(), 1000)
    }

    #[test]
    fn an_object_with_a_lost_coordinate_is_noted_and_not_drawn_elsewhere() {
        let far = "9".repeat(30);
        // the flash, the draw to the lost point, the draw from it and a move that needs the lost Y
        let img = read_body(&format!(
            "X0Y0D03*X{far}Y0D03*X0Y0D02*X{far}Y0D01*X1000000Y1000000D01*X2000000D01*X{far}D02*X5D02*X0Y0D03*"
        ));
        let shapes: Vec<_> = img.objects.iter().map(|o| o.shape.clone()).collect();
        assert_eq!(
            shapes,
            [
                GShape::Flash {
                    ap: 10,
                    at: Point::ORIGIN
                },
                GShape::Line {
                    ap: 10,
                    a: Point::mm(1.0, 1.0),
                    b: Point::mm(2.0, 1.0)
                },
                GShape::Flash {
                    ap: 10,
                    at: Point::ORIGIN
                },
            ]
        );
        assert_eq!(
            img.notes.lines(),
            ["coordinates missing, unreadable or beyond 10 m (the object is not read) (5×)"]
        );
        // an arc without its centre
        let img = read_body(&format!("G75*X0Y0D02*G03X1000000Y0I{far}J0D01*"));
        assert!(img.objects.is_empty());
        assert_eq!(img.notes.0.len(), 1);
    }

    #[test]
    fn a_contour_with_a_lost_vertex_is_left_out_and_the_others_stay() {
        let sq = |x: i64| {
            format!(
                "X{x}000000Y0D02*X{}000000Y0D01*X{}000000Y1000000D01*X{x}000000Y0D01*",
                x + 1,
                x + 1
            )
        };
        let bad = "X0Y0D02*X1000000Y0D01*X-Y1000000D01*X0Y0D01*";
        let img = read_body(&format!("G36*{}{bad}{}G37*", sq(2), sq(4)));
        let first: Vec<_> = img
            .objects
            .iter()
            .map(|o| match &o.shape {
                GShape::Region(c) => (c.vertices[0].p, c.vertices.len()),
                s => panic!("{s:?}"),
            })
            .collect();
        assert_eq!(first, [(Point::mm(2.0, 0.0), 3), (Point::mm(4.0, 0.0), 3)]);
        assert!(!img.notes.is_empty());
        // the lost vertex is the start of a contour
        let img = read_body(&format!(
            "G36*{}X-Y0D02*X0Y0D01*X1Y1D01*{}G37*",
            sq(2),
            sq(4)
        ));
        assert_eq!(img.objects.len(), 2);
    }

    #[test]
    fn an_aperture_with_an_unusable_size_is_noted() {
        for ad in ["C,-1", "C,99999999", "R,1XNaN", "C,inf", "M,1e300"] {
            let s = format!("%FSLAX46Y46*%%MOMM*%%AMM*1,1,$1,0,0*%%ADD10{ad}*%D10*X0Y0D03*M02*");
            let img = read_gerber(s.as_bytes(), 1000);
            assert!(img.objects.is_empty() && img.apertures.is_empty(), "{ad}");
            assert!(
                img.notes
                    .0
                    .contains_key("aperture D10 has an unusable size (not read)"),
                "{ad}: {:?}",
                img.notes
            );
        }
        assert_eq!(read_body("X0Y0D03*").notes.lines(), Vec::<String>::new());
    }
}
