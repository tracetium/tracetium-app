//! Brand slice 3 (BRAND.md §4): the TrIcon glyph set as vector shapes – 16 px grid, 1.25 stroke, `currentColor`.
//!
//! The path data are the owner's design (`assets/brand/design/TrIcon.dc.html`); they are parsed from the SVG path
//! syntax they are written in (M / L / H / V / A / Z, absolute and relative) and painted with egui shapes – strokes
//! as polylines, fills as triangulated polygons – so the icons stay sharp at every scale factor (no bitmaps).

use egui::{epaint::Mesh, Color32, Pos2, Rect, Shape, Stroke};

/// SVG circle as two arcs (the design page's `c(x, y, r)` helper).
fn c(x: f32, y: f32, r: f32) -> String {
    format!(
        "M{} {}a{r} {r} 0 1 0 {} 0a{r} {r} 0 1 0 {} 0z",
        x - r,
        y,
        2.0 * r,
        -2.0 * r
    )
}

/// Every glyph name of the design page, and "bulb" (the quick guides), which the page does not have.
pub const NAMES: &[&str] = &[
    "move", "select", "wire", "bus", "netlabel", "port", "power", "gnd", "part", "junction",
    "noerc", "text", "route", "via", "polygon", "measure", "undo", "redo", "search", "zoomfit",
    "grid", "check", "layers", "cube", "folder", "proj", "filesch", "filepcb", "filelib", "out",
    "chevr", "chevd", "close", "min", "max", "plus", "filter", "more", "err", "wrn", "inf", "sun",
    "moon", "tune", "eye", "lock", "play", "pin", "bulb",
];

/// (stroke path, fill path) of a glyph.
pub fn glyph(name: &str) -> Option<(String, String)> {
    let s = |p: &str| Some((p.to_string(), String::new()));
    match name {
        "bulb" => s("M6 11.5v-1.2a4.3 4.3 0 1 1 4 0v1.2zM6.2 13h3.6M7 14.5h2"),
        "move" => s("M8 1.5v13M1.5 8h13M8 1.5l-2 2M8 1.5l2 2M8 14.5l-2-2M8 14.5l2-2M1.5 8l2-2M1.5 8l2 2M14.5 8l-2-2M14.5 8l-2 2"),
        "select" => s("M4 2.5v10.5l2.8-2.7 1.9 4.2 1.9-.9-1.9-4.1H12.5z"),
        "wire" => Some(("M2.5 12.5H7V4h6.5".into(), c(2.5, 12.5, 1.3) + &c(13.5, 4.0, 1.3))),
        "bus" => Some((String::new(), "M2 10.8h5.2V3h6.8v2.6H9.8v7.8H2z".into())),
        "netlabel" => s("M1.5 13.5h13M3 3.5h6.5L12 6 9.5 8.5H3z"),
        "port" => s("M1.5 8H4M4 5h7.5l3 3-3 3H4z"),
        "power" => s("M8 14V5.5M4 5.5h8M8 2v1"),
        "gnd" => s("M8 2.5V8M3.5 8h9M5.5 10.5h5M7 13h2"),
        "part" => s("M5 2.5h6v11H5zM2 5h3M2 8h3M2 11h3M11 5h3M11 8h3M11 11h3"),
        "junction" => Some(("M1.5 8h13M8 8v6.5".into(), c(8.0, 8.0, 2.3))),
        "noerc" | "close" => s("M4 4l8 8M12 4l-8 8"),
        "text" => s("M3 3.5h10M8 3.5V13M6 13h4"),
        "route" => Some(("M2.5 13H6l5.5-5.5V3".into(), c(2.5, 13.0, 1.4) + &c(11.5, 3.0, 1.4))),
        "via" => Some((c(8.0, 8.0, 5.2), c(8.0, 8.0, 2.0))),
        "polygon" => s("M2.5 2.5h8l3 3v8h-11zM2.5 8.5l6-6M2.5 13.5l11-11M8.5 13.5l5-5"),
        "measure" => s("M2 3.5v9M14 3.5v9M2 8h12M2 8l2.2-1.8M2 8l2.2 1.8M14 8l-2.2-1.8M14 8l-2.2 1.8"),
        "undo" => s("M5 5h5a3.5 3.5 0 0 1 0 7H6M5 5l2.5-2.5M5 5l2.5 2.5"),
        "redo" => s("M11 5H6a3.5 3.5 0 0 0 0 7h4M11 5L8.5 2.5M11 5L8.5 7.5"),
        "search" => s(&(c(7.0, 7.0, 4.2) + "M10.2 10.2l3.8 3.8")),
        "zoomfit" => s("M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3M6 6h4v4H6z"),
        "grid" => s("M2 2h12v12H2zM6 2v12M10 2v12M2 6h12M2 10h12"),
        "check" => s("M3 8.5l3 3 7-7"),
        "layers" => s("M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3"),
        "cube" => s("M8 2l5.5 3v6L8 14l-5.5-3V5zM8 8l5.5-3M8 8L2.5 5M8 8v6"),
        "folder" => s("M2 4h4l1.5 1.5H14V13H2z"),
        "proj" => s("M2.5 2.5h11v11h-11zM2.5 6h11M6 6v7.5"),
        "filesch" => s("M3.5 2h6l3 3v9h-9zM9.5 2v3h3M5.5 9h2M7.5 7.5v3h2.5"),
        "filepcb" => Some(("M2.5 2.5h11v11h-11zM5 11V7.5L7.5 5H11".into(), c(11.0, 5.0, 1.1) + &c(5.0, 11.0, 1.1))),
        "filelib" => s("M3 2.5h3v11H3zM7 2.5h3v11H7zM11 3.2l2.4-.6 2 10.8-2.4.6z"),
        "out" => s("M4 2h5.5L12 4.5V14H4zM6.5 9l1.5 1.5 3-3"),
        "chevr" => s("M6 4l4 4-4 4"),
        "chevd" => s("M4 6l4 4 4-4"),
        "min" => s("M3 8h10"),
        "max" => s("M3.5 3.5h9v9h-9z"),
        "plus" => s("M8 3v10M3 8h10"),
        "filter" => s("M2 3h12l-4.5 5.5V13l-3 1V8.5z"),
        "more" => Some((String::new(), c(3.5, 8.0, 1.1) + &c(8.0, 8.0, 1.1) + &c(12.5, 8.0, 1.1))),
        "err" => s(&(c(8.0, 8.0, 6.0) + "M8 4.8v3.8M8 11v.2")),
        "wrn" => s("M8 2.2l6.2 11H1.8zM8 6.5v3.2M8 11.6v.2"),
        "inf" => s(&(c(8.0, 8.0, 6.0) + "M8 7.4v4M8 5v.2")),
        "sun" => s(&(c(8.0, 8.0, 2.8) + "M8 1.5V3M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1")),
        "moon" => s("M13 9.6A5.5 5.5 0 1 1 6.4 3a4.4 4.4 0 0 0 6.6 6.6z"),
        "tune" => s("M2 4h7M12 4h2M2 12h2M7 12h7M10.5 2.5v3M5.5 10.5v3"),
        "eye" => s(&("M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z".to_string() + &c(8.0, 8.0, 2.0))),
        "lock" => s("M4 7.5h8V14H4zM5.8 7.5V5.2a2.2 2.2 0 0 1 4.4 0v2.3"),
        "play" => s("M5 3l8 5-8 5z"),
        "pin" => s("M6 2.5h4M7 2.5v4L4.5 9h7L9 6.5v-4M8 9v4.5"),
        _ => None,
    }
}

/// One sub-path in glyph units (0..16): its points and whether it is closed.
#[derive(Debug, Clone, PartialEq)]
pub struct SubPath {
    pub pts: Vec<Pos2>,
    pub closed: bool,
}

fn tokens(d: &str) -> Vec<Result<char, f32>> {
    let b = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let ch = b[i] as char;
        if ch.is_ascii_alphabetic() {
            out.push(Ok(ch));
            i += 1;
        } else if ch == '-' || ch == '.' || ch.is_ascii_digit() {
            let st = i;
            i += 1;
            let mut dot = ch == '.';
            while i < b.len() {
                let c2 = b[i] as char;
                if c2.is_ascii_digit() {
                    i += 1;
                } else if c2 == '.' && !dot {
                    dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Err(d[st..i].parse().unwrap_or(0.0)));
        } else {
            i += 1;
        }
    }
    out
}

/// SVG elliptical arc (circular here: rx = ry, no rotation) from `p0` to `p1` as points after `p0`.
fn arc(p0: Pos2, r: f32, large: bool, sweep: bool, p1: Pos2) -> Vec<Pos2> {
    let d = p1 - p0;
    let dist = d.length();
    if dist < 1e-6 || r <= 0.0 {
        return vec![p1];
    }
    let r = r.max(dist / 2.0);
    let mid = p0 + d / 2.0;
    let h = (r * r - dist * dist / 4.0).max(0.0).sqrt();
    let n = egui::vec2(-d.y, d.x) / dist;
    // SVG: the centre lies on the side that gives the requested (large, sweep) combination (y down)
    let sign = if large != sweep { 1.0 } else { -1.0 };
    let cen = mid + n * h * sign;
    let a0 = (p0.y - cen.y).atan2(p0.x - cen.x);
    let a1 = (p1.y - cen.y).atan2(p1.x - cen.x);
    let mut da = a1 - a0;
    if sweep && da < 0.0 {
        da += std::f32::consts::TAU;
    }
    if !sweep && da > 0.0 {
        da -= std::f32::consts::TAU;
    }
    let steps = ((da.abs() * r * 4.0).ceil() as usize).clamp(4, 64);
    (1..=steps)
        .map(|k| {
            let a = a0 + da * k as f32 / steps as f32;
            if k == steps {
                p1
            } else {
                Pos2::new(cen.x + r * a.cos(), cen.y + r * a.sin())
            }
        })
        .collect()
}

/// Parse an SVG path (the commands the glyphs use: M L H V A S Z, absolute + relative) into sub-paths.
pub fn parse(d: &str) -> Vec<SubPath> {
    let t = tokens(d);
    let mut out: Vec<SubPath> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let mut p = Pos2::ZERO;
    let mut start = Pos2::ZERO;
    let mut cmd = 'M';
    let mut i = 0;
    let num = |i: &mut usize| -> Option<f32> {
        match t.get(*i) {
            Some(Err(v)) => {
                *i += 1;
                Some(*v)
            }
            _ => None,
        }
    };
    let flush = |cur: &mut Vec<Pos2>, out: &mut Vec<SubPath>, closed: bool| {
        if cur.len() >= 2 {
            out.push(SubPath {
                pts: std::mem::take(cur),
                closed,
            });
        } else {
            cur.clear();
        }
    };
    while i < t.len() {
        if let Ok(c2) = t[i] {
            cmd = c2;
            i += 1;
            if cmd == 'z' || cmd == 'Z' {
                flush(&mut cur, &mut out, true);
                p = start;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { p } else { Pos2::ZERO };
        match cmd.to_ascii_uppercase() {
            'M' => {
                let (Some(x), Some(y)) = (num(&mut i), num(&mut i)) else {
                    break;
                };
                flush(&mut cur, &mut out, false);
                p = Pos2::new(base.x + x, base.y + y);
                start = p;
                cur.push(p);
                // following pairs are line-tos
                cmd = if rel { 'l' } else { 'L' };
            }
            'L' => {
                let (Some(x), Some(y)) = (num(&mut i), num(&mut i)) else {
                    break;
                };
                p = Pos2::new(base.x + x, base.y + y);
                cur.push(p);
            }
            'H' => {
                let Some(x) = num(&mut i) else { break };
                p = Pos2::new(if rel { p.x + x } else { x }, p.y);
                cur.push(p);
            }
            'V' => {
                let Some(y) = num(&mut i) else { break };
                p = Pos2::new(p.x, if rel { p.y + y } else { y });
                cur.push(p);
            }
            'A' => {
                let v: Vec<f32> = (0..7).filter_map(|_| num(&mut i)).collect();
                if v.len() < 7 {
                    break;
                }
                let p1 = Pos2::new(base.x + v[5], base.y + v[6]);
                cur.extend(arc(p, v[0], v[3] != 0.0, v[4] != 0.0, p1));
                p = p1;
            }
            'S' => {
                // smooth cubic (only in "eye"): control point ignored – a quadratic-like sample of the end segment
                let v: Vec<f32> = (0..4).filter_map(|_| num(&mut i)).collect();
                if v.len() < 4 {
                    break;
                }
                let c2 = Pos2::new(base.x + v[0], base.y + v[1]);
                let p1 = Pos2::new(base.x + v[2], base.y + v[3]);
                let p0 = p;
                for k in 1..=8 {
                    let s = k as f32 / 8.0;
                    let a = p0.lerp(c2, s);
                    let b = c2.lerp(p1, s);
                    cur.push(a.lerp(b, s));
                }
                p = p1;
            }
            _ => {
                i += 1;
            }
        }
    }
    flush(&mut cur, &mut out, false);
    out
}

/// Ear-clipping triangulation of one simple polygon (fill paths: circles, the bus "L").
fn triangulate(pts: &[Pos2]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n)
        .map(|k| {
            let (a, b) = (pts[k], pts[(k + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let ccw = area > 0.0;
    let mut idx: Vec<usize> = (0..n).collect();
    let mut tris = Vec::new();
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut guard = 0;
    while idx.len() > 3 && guard < 10 * n {
        guard += 1;
        let m = idx.len();
        let mut cut = None;
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c2) = (pts[ia], pts[ib], pts[ic]);
            let cr = cross(a, b, c2);
            if (cr > 0.0) != ccw || cr.abs() < 1e-7 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let q = pts[j];
                let (d1, d2, d3) = (cross(a, b, q), cross(b, c2, q), cross(c2, a, q));
                if ccw {
                    d1 > 0.0 && d2 > 0.0 && d3 > 0.0
                } else {
                    d1 < 0.0 && d2 < 0.0 && d3 < 0.0
                }
            });
            if !inside {
                cut = Some(k);
                tris.push([ia, ib, ic]);
                break;
            }
        }
        match cut {
            Some(k) => {
                idx.remove(k);
            }
            None => break,
        }
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    tris
}

/// Shapes of a glyph painted into `rect` (the 16-unit design box scaled to the rect) in `color`.
pub fn shapes(name: &str, rect: Rect, color: Color32) -> Vec<Shape> {
    let Some((stroke_d, fill_d)) = glyph(name) else {
        return Vec::new();
    };
    let k = rect.width().min(rect.height()) / 16.0;
    let map = |q: Pos2| Pos2::new(rect.min.x + q.x * k, rect.min.y + q.y * k);
    let mut out = Vec::new();
    let stroke = Stroke::new((1.25 * k).max(1.0), color);
    for sp in parse(&stroke_d) {
        let pts: Vec<Pos2> = sp.pts.iter().map(|q| map(*q)).collect();
        out.push(if sp.closed {
            Shape::closed_line(pts, stroke)
        } else {
            Shape::line(pts, stroke)
        });
    }
    for sp in parse(&fill_d) {
        let pts: Vec<Pos2> = sp.pts.iter().map(|q| map(*q)).collect();
        let mut mesh = Mesh::default();
        for q in &pts {
            mesh.colored_vertex(*q, color);
        }
        for [a, b, c2] in triangulate(&pts) {
            mesh.add_triangle(a as u32, b as u32, c2 as u32);
        }
        out.push(Shape::mesh(mesh));
    }
    out
}

/// Paint a glyph into `rect`.
pub fn paint(painter: &egui::Painter, rect: Rect, name: &str, color: Color32) {
    painter.extend(shapes(name, rect, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_design_glyph_parses_inside_the_16_unit_box() {
        for n in NAMES {
            let (s, f) = glyph(n).unwrap_or_else(|| panic!("glyph {n}"));
            let subs: Vec<SubPath> = parse(&s).into_iter().chain(parse(&f)).collect();
            assert!(!subs.is_empty(), "{n}: no sub-path");
            for sp in &subs {
                for q in &sp.pts {
                    assert!(
                        (-0.6..=16.6).contains(&q.x) && (-0.6..=16.6).contains(&q.y),
                        "{n}: point {q:?} outside the box"
                    );
                }
            }
        }
        assert!(glyph("no-such-glyph").is_none());
    }

    #[test]
    fn circle_helper_is_a_closed_ring_of_radius_r() {
        let subs = parse(&c(8.0, 8.0, 5.2));
        assert_eq!(subs.len(), 1);
        assert!(subs[0].closed);
        for q in &subs[0].pts {
            let r = ((q.x - 8.0).powi(2) + (q.y - 8.0).powi(2)).sqrt();
            assert!((r - 5.2).abs() < 1e-3, "r = {r}");
        }
        // both half circles: points on both sides of the centre line
        assert!(subs[0].pts.iter().any(|q| q.y < 7.0) && subs[0].pts.iter().any(|q| q.y > 9.0));
    }

    #[test]
    fn relative_and_absolute_commands() {
        let s = parse("M2 2h3v4H1V2l1 1z");
        assert_eq!(s.len(), 1);
        assert!(s[0].closed);
        assert_eq!(
            s[0].pts,
            vec![
                Pos2::new(2.0, 2.0),
                Pos2::new(5.0, 2.0),
                Pos2::new(5.0, 6.0),
                Pos2::new(1.0, 6.0),
                Pos2::new(1.0, 2.0),
                Pos2::new(2.0, 3.0)
            ]
        );
        // ".9" / "-.9" numbers (select glyph)
        let sel = parse("M4 2.5l1.9-.9");
        assert_eq!(sel[0].pts[1], Pos2::new(5.9, 1.6));
    }

    #[test]
    fn bus_fill_triangulates_the_whole_l_shape() {
        let (_, f) = glyph("bus").unwrap();
        let sp = &parse(&f)[0];
        let tris = triangulate(&sp.pts);
        assert_eq!(tris.len(), sp.pts.len() - 2);
        let area = |a: Pos2, b: Pos2, c2: Pos2| {
            ((b.x - a.x) * (c2.y - a.y) - (b.y - a.y) * (c2.x - a.x)).abs() / 2.0
        };
        let sum: f32 = tris
            .iter()
            .map(|t| area(sp.pts[t[0]], sp.pts[t[1]], sp.pts[t[2]]))
            .sum();
        // 5.2 × 7.8 + 6.8 × 2.6 + (9.8 − 7.2) × (13.4 − 10.8)… = the polygon's area by the shoelace formula
        let n = sp.pts.len();
        let shoelace: f32 = (0..n)
            .map(|k| {
                let (a, b) = (sp.pts[k], sp.pts[(k + 1) % n]);
                a.x * b.y - b.x * a.y
            })
            .sum::<f32>()
            .abs()
            / 2.0;
        assert!((sum - shoelace).abs() < 1e-3, "{sum} vs {shoelace}");
    }
}
