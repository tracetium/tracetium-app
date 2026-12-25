//! # tr-export – board DXF export (R4: File › Export › DXF)
//!
//! Writes an AutoCAD R12 ASCII DXF (`AC1009`, millimetres) of a board for mechanical CAD: one DXF layer per board layer
//! (the board's own layer names), the outline and cut-outs on `Board Outline`, tracks / arcs as width polylines
//! (arcs with bulges), pads / fills / regions as closed polylines, vias as circles on the copper layers they span,
//! holes as circles on `Holes`, texts as TEXT on their layer. Clean room: written from the public DXF reference
//! (group codes). Coordinates relative to the board origin.
use std::collections::BTreeMap;
use std::fmt::Write;
use tr_model::pcb::{PadShape, PadShapeKind, PadStack};
use tr_model::units::{to_mm, Point};
use tr_model::{Board, Contour, Layer};

/// What the export wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DxfStats {
    /// Entities per DXF layer.
    pub per_layer: BTreeMap<String, usize>,
    pub entities: usize,
}

struct Dxf {
    out: String,
    origin: Point,
    stats: DxfStats,
}

fn layer_name(b: &Board, l: Layer) -> String {
    b.stackup()
        .layer_name(l)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " _-.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl Dxf {
    fn g(&mut self, code: i32, v: impl std::fmt::Display) {
        let _ = write!(self.out, "{code:>3}\r\n{v}\r\n");
    }
    fn x(&self, p: Point) -> f64 {
        to_mm(p.x - self.origin.x)
    }
    fn y(&self, p: Point) -> f64 {
        to_mm(p.y - self.origin.y)
    }
    fn f(v: f64) -> String {
        // 10 pm, the unit of the model: nothing is rounded
        let s = format!("{:.8}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".into()
        } else {
            s.to_string()
        }
    }
    fn count(&mut self, layer: &str) {
        *self.stats.per_layer.entry(layer.to_string()).or_default() += 1;
        self.stats.entities += 1;
    }
    fn xy(&mut self, p: Point) {
        let (x, y) = (Self::f(self.x(p)), Self::f(self.y(p)));
        self.g(10, x);
        self.g(20, y);
        self.g(30, 0);
    }
    /// POLYLINE with constant width; `bulges[i]` for the segment from vertex i to i+1.
    fn polyline(&mut self, layer: &str, pts: &[Point], bulges: &[f64], closed: bool, width: f64) {
        if pts.len() < 2 {
            return;
        }
        self.g(0, "POLYLINE");
        self.g(8, layer);
        self.g(66, 1);
        self.g(10, 0);
        self.g(20, 0);
        self.g(30, 0);
        self.g(70, if closed { 1 } else { 0 });
        if width > 0.0 {
            self.g(40, Self::f(width));
            self.g(41, Self::f(width));
        }
        for (i, p) in pts.iter().enumerate() {
            self.g(0, "VERTEX");
            self.g(8, layer);
            self.xy(*p);
            if let Some(b) = bulges.get(i).filter(|b| **b != 0.0) {
                // a flat arc has a small bulge: six decimals would move its centre by micrometres
                self.g(42, format!("{b:.12}"));
            }
        }
        self.g(0, "SEQEND");
        self.g(8, layer);
        self.count(layer);
    }
    fn contour(&mut self, layer: &str, c: &Contour) {
        let n = c.vertices.len();
        if n < 2 {
            return;
        }
        let pts: Vec<Point> = c.vertices.iter().map(|v| v.p).collect();
        let bulges: Vec<f64> = (0..n)
            .map(|i| match c.vertices[i].arc {
                None => 0.0,
                Some(a) => {
                    let p0 = c.vertices[i].p;
                    let p1 = c.vertices[(i + 1) % n].p;
                    let ang =
                        |p: Point| ((p.y - a.center.y) as f64).atan2((p.x - a.center.x) as f64);
                    let mut sw = ang(p1) - ang(p0);
                    if a.ccw {
                        if sw <= 0.0 {
                            sw += std::f64::consts::TAU;
                        }
                    } else if sw >= 0.0 {
                        sw -= std::f64::consts::TAU;
                    }
                    (sw / 4.0).tan()
                }
            })
            .collect();
        self.polyline(layer, &pts, &bulges, true, 0.0);
    }
    fn circle(&mut self, layer: &str, c: Point, r: f64) {
        self.g(0, "CIRCLE");
        self.g(8, layer);
        self.xy(c);
        self.g(40, Self::f(r));
        self.count(layer);
    }
    fn text(&mut self, layer: &str, t: &tr_model::Text) {
        let (h, rot) = (to_mm(t.height), t.rotation);
        let s: String = t
            .text
            .chars()
            .map(|c| if (' '..='~').contains(&c) { c } else { '?' })
            .collect();
        if s.trim().is_empty() {
            return;
        }
        self.g(0, "TEXT");
        self.g(8, layer);
        self.xy(t.position);
        self.g(40, Self::f(h.max(0.01)));
        self.g(1, s);
        if rot != 0.0 {
            self.g(50, Self::f(rot));
        }
        if t.mirrored {
            self.g(71, 2); // backwards
        }
        self.count(layer);
    }
}

/// Pad outline (unrotated shape at the pad, then rotated) as points.
fn pad_points(shape: &PadShape, at: Point, rot: f64) -> Vec<Point> {
    let local: Vec<(f64, f64)> = match shape {
        PadShape::Custom { shape } => shape
            .outer
            .flatten(tr_model::units::mm(0.01))
            .into_iter()
            .map(|p| (p.x as f64, p.y as f64))
            .collect(),
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let (hx, hy) = (*size_x as f64 / 2.0, *size_y as f64 / 2.0);
            let (ox, oy) = (offset.x as f64, offset.y as f64);
            let rounded = |r: f64| -> Vec<(f64, f64)> {
                let r = r.min(hx).min(hy);
                let mut v = Vec::new();
                for (cx, cy, a0) in [
                    (hx - r, hy - r, 0.0),
                    (-hx + r, hy - r, 90.0),
                    (-hx + r, -hy + r, 180.0),
                    (hx - r, -hy + r, 270.0f64),
                ] {
                    for k in 0..=8 {
                        let t = (a0 + 90.0 * k as f64 / 8.0).to_radians();
                        v.push((ox + cx + r * t.cos(), oy + cy + r * t.sin()));
                    }
                }
                v
            };
            match kind {
                PadShapeKind::Rect => vec![
                    (ox - hx, oy - hy),
                    (ox + hx, oy - hy),
                    (ox + hx, oy + hy),
                    (ox - hx, oy + hy),
                ],
                PadShapeKind::Round => rounded(hx.min(hy)),
                PadShapeKind::RoundedRect { radius_pct } => {
                    rounded(hx.min(hy) * *radius_pct as f64 / 100.0)
                }
                PadShapeKind::Octagon | PadShapeKind::Chamfered { .. } => {
                    let c = hx.min(hy) * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
                    vec![
                        (ox - hx + c, oy - hy),
                        (ox + hx - c, oy - hy),
                        (ox + hx, oy - hy + c),
                        (ox + hx, oy + hy - c),
                        (ox + hx - c, oy + hy),
                        (ox - hx + c, oy + hy),
                        (ox - hx, oy + hy - c),
                        (ox - hx, oy - hy + c),
                    ]
                }
            }
        }
    };
    let (s, c) = rot.to_radians().sin_cos();
    local
        .into_iter()
        .map(|(x, y)| {
            Point::new(
                at.x + (x * c - y * s).round() as i64,
                at.y + (x * s + y * c).round() as i64,
            )
        })
        .collect()
}

/// The board as an R12 DXF (text) plus what was written.
pub fn board_dxf(b: &Board) -> (String, DxfStats) {
    let mut d = Dxf {
        out: String::with_capacity(1 << 20),
        origin: b.origin(),
        stats: DxfStats::default(),
    };
    // entities first (into a buffer), then header + tables with the layers in use
    let n = b.copper_count();
    let outline = "Board Outline";
    d.contour(outline, b.outline());
    for (_, c) in b.board_cutouts() {
        d.contour(outline, c);
    }
    for t in b.tracks().iter() {
        let l = layer_name(b, t.layer);
        d.polyline(&l, &[t.start, t.end], &[], false, to_mm(t.width));
    }
    for dm in b.dimensions() {
        let l = layer_name(b, dm.layer);
        for ln in &dm.lines {
            d.polyline(&l, &[ln.start, ln.end], &[], false, to_mm(ln.width));
        }
        for a in &dm.arcs {
            let bulge = (a.sweep.to_radians() / 8.0).tan();
            let points = [a.at(0.0), a.at(a.sweep / 2.0), a.at(a.sweep)];
            d.polyline(&l, &points, &[bulge; 2], false, to_mm(a.width));
        }
    }
    for a in b.arcs().iter() {
        let l = layer_name(b, a.layer);
        let (s0, e0) = (a.start_angle.to_radians(), a.end_angle.to_radians());
        let r = a.radius as f64;
        let p = |t: f64| {
            Point::new(
                a.center.x + (r * t.cos()).round() as i64,
                a.center.y + (r * t.sin()).round() as i64,
            )
        };
        let mut sw = e0 - s0;
        if sw <= 0.0 {
            sw += std::f64::consts::TAU;
        }
        if (sw - std::f64::consts::TAU).abs() < 1e-9 {
            // full circle: two half arcs
            d.polyline(
                &l,
                &[p(s0), p(s0 + std::f64::consts::PI)],
                &[1.0, 1.0],
                true,
                to_mm(a.width),
            );
        } else {
            d.polyline(
                &l,
                &[p(s0), p(e0)],
                &[(sw / 4.0).tan()],
                false,
                to_mm(a.width),
            );
        }
    }
    for pd in b.pads().iter() {
        match &pd.stack {
            PadStack::Smd { layer, shape } => {
                let l = layer_name(b, *layer);
                let pts = pad_points(shape, pd.position, pd.rotation);
                d.polyline(&l, &pts, &[], true, 0.0);
            }
            PadStack::Through { top, bottom, .. } => {
                for (i, sh) in [(0u8, top), (n.saturating_sub(1), bottom)] {
                    let l = layer_name(b, Layer::Copper(i));
                    let pts = pad_points(sh, pd.position, pd.rotation);
                    d.polyline(&l, &pts, &[], true, 0.0);
                }
            }
        }
        if let Some(h) = pd.hole {
            d.circle("Holes", pd.position, to_mm(h.diameter) / 2.0);
        }
    }
    for v in b.vias().iter() {
        for i in v.from..=v.to {
            let l = layer_name(b, Layer::Copper(i));
            d.circle(
                &l,
                v.position,
                to_mm(v.diameter_on(i).unwrap_or(v.diameter)) / 2.0,
            );
        }
        d.circle("Holes", v.position, to_mm(v.hole) / 2.0);
    }
    for f in b.fills().iter() {
        let l = layer_name(b, f.layer);
        d.contour(&l, &f.contour());
    }
    for r in b.regions().iter() {
        let l = layer_name(b, r.layer);
        d.contour(&l, &r.shape.outer);
        for h in &r.shape.holes {
            d.contour(&l, h);
        }
    }
    for p in b.polygons().iter() {
        let l = layer_name(b, p.layer);
        for sh in p.fill.iter().flatten() {
            d.contour(&l, &sh.outer);
            for h in &sh.holes {
                d.contour(&l, h);
            }
        }
    }
    for t in b.texts().iter().filter(|t| !t.hidden) {
        let l = layer_name(b, t.layer);
        d.text(&l, t);
    }
    let entities = std::mem::take(&mut d.out);
    // header
    d.g(0, "SECTION");
    d.g(2, "HEADER");
    d.g(9, "$ACADVER");
    d.g(1, "AC1009");
    d.g(9, "$INSUNITS");
    d.g(70, 4); // millimetres
    d.g(9, "$MEASUREMENT");
    d.g(70, 1);
    d.g(0, "ENDSEC");
    d.g(0, "SECTION");
    d.g(2, "TABLES");
    d.g(0, "TABLE");
    d.g(2, "LTYPE");
    d.g(70, 1);
    d.g(0, "LTYPE");
    d.g(2, "CONTINUOUS");
    d.g(70, 0);
    d.g(3, "Solid line");
    d.g(72, 65);
    d.g(73, 0);
    d.g(40, 0);
    d.g(0, "ENDTAB");
    let layers: Vec<String> = d.stats.per_layer.keys().cloned().collect();
    d.g(0, "TABLE");
    d.g(2, "LAYER");
    d.g(70, layers.len());
    for (k, l) in layers.iter().enumerate() {
        d.g(0, "LAYER");
        d.g(2, l);
        d.g(70, 0);
        d.g(62, 1 + (k % 254));
        d.g(6, "CONTINUOUS");
    }
    d.g(0, "ENDTAB");
    d.g(0, "ENDSEC");
    d.g(0, "SECTION");
    d.g(2, "ENTITIES");
    d.out.push_str(&entities);
    d.g(0, "ENDSEC");
    d.g(0, "EOF");
    (d.out, d.stats)
}

/// Minimal DXF reader for tests and the self-check: (section names, entity type → count, layers in the LAYER table).
pub fn dxf_census(text: &str) -> (Vec<String>, BTreeMap<String, usize>, Vec<String>) {
    let lines: Vec<&str> = text.lines().map(|l| l.trim()).collect();
    let (mut sections, mut ents, mut layers) = (Vec::new(), BTreeMap::new(), Vec::new());
    let mut i = 0;
    let mut section = String::new();
    let mut in_layer = false;
    while i + 1 < lines.len() {
        let (code, val) = (lines[i], lines[i + 1]);
        match (code, val) {
            ("0", "SECTION") => {
                if lines.get(i + 2) == Some(&"2") {
                    section = lines.get(i + 3).unwrap_or(&"").to_string();
                    sections.push(section.clone());
                }
            }
            ("0", "LAYER") => in_layer = true,
            ("2", v) if in_layer => {
                layers.push(v.to_string());
                in_layer = false;
            }
            ("0", v)
                if section == "ENTITIES"
                    && !matches!(v, "VERTEX" | "SEQEND" | "ENDSEC" | "EOF") =>
            {
                *ents.entry(v.to_string()).or_insert(0usize) += 1;
            }
            _ => {}
        }
        i += 2;
    }
    (sections, ents, layers)
}
