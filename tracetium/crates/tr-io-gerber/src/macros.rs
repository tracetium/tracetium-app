//! Aperture macros (Gerber spec 4.5): parsing of the macro body, arithmetic expressions with `$n` variables and
//! the standard primitives, evaluated into polygons relative to the flash point.

use crate::Notes;

/// One parsed statement of a macro body.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `$n=<expr>`
    Assign(usize, Expr),
    /// primitive code and its modifiers
    Prim(u32, Vec<Expr>),
}

/// An aperture macro: name and body.
#[derive(Debug, Clone, PartialEq)]
pub struct Macro {
    pub name: String,
    pub body: Vec<Stmt>,
}

/// Arithmetic expression of the macro language.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(usize),
    Neg(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
}

impl Expr {
    pub fn eval(&self, vars: &[f64]) -> f64 {
        match self {
            Expr::Num(v) => *v,
            Expr::Var(i) => vars.get(*i).copied().unwrap_or(0.0),
            Expr::Neg(e) => -e.eval(vars),
            Expr::Bin(op, a, b) => {
                let (a, b) = (a.eval(vars), b.eval(vars));
                match op {
                    '+' => a + b,
                    '-' => a - b,
                    'x' => a * b,
                    _ => {
                        if b == 0.0 {
                            0.0
                        } else {
                            a / b
                        }
                    }
                }
            }
        }
    }
}

/// Longest expression that is parsed (characters): it bounds the nesting, so a damaged file cannot exhaust the stack.
const MAX_EXPR: usize = 1000;

/// Highest macro variable `$n` that can be set.
const MAX_VAR: usize = 10_000;

/// Parse an expression (`+ - x X /`, parentheses, unary minus / plus, `$n`, decimals).
pub fn parse_expr(s: &str) -> Option<Expr> {
    let toks: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    if toks.len() > MAX_EXPR {
        return None;
    }
    let mut p = 0;
    let e = sum(&toks, &mut p)?;
    (p == toks.len()).then_some(e)
}

fn sum(t: &[char], p: &mut usize) -> Option<Expr> {
    let mut a = prod(t, p)?;
    while *p < t.len() && (t[*p] == '+' || t[*p] == '-') {
        let op = t[*p];
        *p += 1;
        let b = prod(t, p)?;
        a = Expr::Bin(op, Box::new(a), Box::new(b));
    }
    Some(a)
}

fn prod(t: &[char], p: &mut usize) -> Option<Expr> {
    let mut a = unary(t, p)?;
    while *p < t.len() && matches!(t[*p], 'x' | 'X' | '/') {
        let op = if t[*p] == '/' { '/' } else { 'x' };
        *p += 1;
        let b = unary(t, p)?;
        a = Expr::Bin(op, Box::new(a), Box::new(b));
    }
    Some(a)
}

fn unary(t: &[char], p: &mut usize) -> Option<Expr> {
    match t.get(*p)? {
        '-' => {
            *p += 1;
            Some(Expr::Neg(Box::new(unary(t, p)?)))
        }
        '+' => {
            *p += 1;
            unary(t, p)
        }
        '(' => {
            *p += 1;
            let e = sum(t, p)?;
            if t.get(*p) != Some(&')') {
                return None;
            }
            *p += 1;
            Some(e)
        }
        '$' => {
            *p += 1;
            let st = *p;
            while *p < t.len() && t[*p].is_ascii_digit() {
                *p += 1;
            }
            let n: usize = t[st..*p].iter().collect::<String>().parse().ok()?;
            Some(Expr::Var(n))
        }
        _ => {
            let st = *p;
            while *p < t.len() && (t[*p].is_ascii_digit() || t[*p] == '.') {
                *p += 1;
            }
            if st == *p {
                return None;
            }
            t[st..*p]
                .iter()
                .collect::<String>()
                .parse()
                .ok()
                .map(Expr::Num)
        }
    }
}

/// Parse the blocks of an `%AM…%` command (the first block holds `AM<name>`).
pub fn parse_macro(blocks: &[&str], notes: &mut Notes) -> Option<Macro> {
    let name = blocks.first()?.trim().strip_prefix("AM")?.to_string();
    let mut body = Vec::new();
    for b in &blocks[1..] {
        let b = b.trim();
        if b.is_empty() || b.starts_with('0') && (b.len() == 1 || !b.as_bytes()[1].is_ascii_digit())
        {
            continue; // comment primitive `0 text`
        }
        if let Some(rest) = b.strip_prefix('$') {
            if let Some((v, e)) = rest.split_once('=') {
                let v = v.trim().parse::<usize>().ok().filter(|v| *v <= MAX_VAR);
                if let (Some(v), Some(e)) = (v, parse_expr(e)) {
                    body.push(Stmt::Assign(v, e));
                    continue;
                }
            }
            notes.add(format!(
                "aperture macro {name}: variable definition not understood"
            ));
            continue;
        }
        let mut parts = b.split(',');
        let code = parts.next().and_then(|c| c.trim().parse::<u32>().ok());
        let mods: Option<Vec<Expr>> = parts.map(parse_expr).collect();
        match (code, mods) {
            (Some(c), Some(m)) => body.push(Stmt::Prim(c, m)),
            _ => notes.add(format!("aperture macro {name}: primitive not understood")),
        }
    }
    Some(Macro { name, body })
}

/// A polygon of an aperture: `dark` = exposure on, points in board units relative to the flash point.
pub type Poly = (bool, Vec<(f64, f64)>);

/// Segments of a full circle of radius `r` (board units) for a chord error ≤ `tol`.
pub fn circle_segments(r: f64, tol: f64) -> usize {
    if r <= tol || tol <= 0.0 {
        return 8;
    }
    let a = 2.0 * (1.0 - tol / r).acos();
    // a multiple of 4: the extreme points on both axes are vertices
    ((std::f64::consts::TAU / a).ceil() as usize)
        .clamp(8, 512)
        .div_ceil(4)
        * 4
}

/// Circle polygon (CCW) circumscribing the true circle less than `tol`.
pub fn circle(cx: f64, cy: f64, r: f64, tol: f64) -> Vec<(f64, f64)> {
    let n = circle_segments(r, tol);
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn rot(p: (f64, f64), deg: f64) -> (f64, f64) {
    if deg == 0.0 {
        return p;
    }
    let (s, c) = deg.to_radians().sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

/// Evaluate `m` with the aperture's parameters. `unit` = board units per file unit; `tol` = chord tolerance
/// (board units).
pub fn evaluate(m: &Macro, params: &[f64], unit: f64, tol: f64, notes: &mut Notes) -> Vec<Poly> {
    // $1 is params[0]: index 0 of `vars` is unused
    let mut vars = vec![0.0];
    vars.extend_from_slice(params);
    let mut out = Vec::new();
    let s = |v: f64| v * unit;
    for st in &m.body {
        match st {
            Stmt::Assign(i, e) => {
                let v = e.eval(&vars);
                if vars.len() <= *i {
                    vars.resize(*i + 1, 0.0);
                }
                vars[*i] = v;
            }
            Stmt::Prim(code, mods) => {
                let a: Vec<f64> = mods.iter().map(|e| e.eval(&vars)).collect();
                let g = |i: usize| a.get(i).copied().unwrap_or(0.0);
                let dark = g(0) != 0.0;
                match code {
                    1 => {
                        // circle: exposure, diameter, centre x, y [, rotation about the origin]
                        let c = rot((s(g(2)), s(g(3))), g(4));
                        out.push((dark, circle(c.0, c.1, s(g(1)) / 2.0, tol)));
                    }
                    2 | 20 => {
                        // vector line: exposure, width, start x, y, end x, y, rotation
                        let (w, x1, y1, x2, y2) = (s(g(1)), s(g(2)), s(g(3)), s(g(4)), s(g(5)));
                        let (dx, dy) = (x2 - x1, y2 - y1);
                        let l = (dx * dx + dy * dy).sqrt();
                        if l == 0.0 || w == 0.0 {
                            continue;
                        }
                        let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
                        let pts = [
                            (x1 + nx, y1 + ny),
                            (x1 - nx, y1 - ny),
                            (x2 - nx, y2 - ny),
                            (x2 + nx, y2 + ny),
                        ];
                        out.push((dark, pts.iter().map(|p| rot(*p, g(6))).collect()));
                    }
                    21 => {
                        // centre line: exposure, width, height, centre x, y, rotation
                        let (w, h, cx, cy) = (s(g(1)), s(g(2)), s(g(3)), s(g(4)));
                        let pts = [
                            (cx - w / 2.0, cy - h / 2.0),
                            (cx + w / 2.0, cy - h / 2.0),
                            (cx + w / 2.0, cy + h / 2.0),
                            (cx - w / 2.0, cy + h / 2.0),
                        ];
                        out.push((dark, pts.iter().map(|p| rot(*p, g(5))).collect()));
                    }
                    22 => {
                        // lower-left line (deprecated): exposure, width, height, lower-left x, y, rotation
                        let (w, h, x, y) = (s(g(1)), s(g(2)), s(g(3)), s(g(4)));
                        let pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                        out.push((dark, pts.iter().map(|p| rot(*p, g(5))).collect()));
                    }
                    4 => {
                        // outline: exposure, n, x0, y0 … xn, yn, rotation
                        // more vertices than values: too few values, whatever the count says
                        let n = (g(1).max(0.0) as usize).min(a.len());
                        if a.len() < 2 + 2 * (n + 1) + 1 {
                            notes.add(format!(
                                "aperture macro {}: outline with too few values",
                                m.name
                            ));
                            continue;
                        }
                        let r = g(2 + 2 * (n + 1));
                        let pts: Vec<(f64, f64)> = (0..n)
                            .map(|i| rot((s(g(2 + 2 * i)), s(g(3 + 2 * i))), r))
                            .collect();
                        out.push((dark, pts));
                    }
                    5 => {
                        // regular polygon: exposure, vertices, centre x, y, diameter, rotation
                        let n = (g(1) as usize).clamp(3, 12);
                        let (cx, cy, r) = (s(g(2)), s(g(3)), s(g(4)) / 2.0);
                        let pts = (0..n)
                            .map(|i| {
                                let t = std::f64::consts::TAU * i as f64 / n as f64;
                                rot((cx + r * t.cos(), cy + r * t.sin()), g(5))
                            })
                            .collect();
                        out.push((dark, pts));
                    }
                    7 => {
                        // thermal: centre x, y, outer d, inner d, gap, rotation – four quarter rings
                        let (cx, cy, ro, ri, gap) = (
                            s(a.first().copied().unwrap_or(0.0)),
                            s(g(1)),
                            s(g(2)) / 2.0,
                            s(g(3)) / 2.0,
                            s(g(4)),
                        );
                        let r_deg = g(5);
                        if ro <= ri {
                            continue;
                        }
                        let n = circle_segments(ro, tol).max(16) / 4;
                        for q in 0..4 {
                            let base = q as f64 * 90.0;
                            // angular half-gap at each radius
                            let ho = (gap / 2.0 / ro).clamp(0.0, 1.0).asin().to_degrees();
                            let hi = (gap / 2.0 / ri.max(1.0))
                                .clamp(0.0, 1.0)
                                .asin()
                                .to_degrees();
                            let (a0o, a1o) = (base + ho, base + 90.0 - ho);
                            let (a0i, a1i) = (base + hi, base + 90.0 - hi);
                            if a1o <= a0o {
                                continue;
                            }
                            let mut pts = Vec::new();
                            for k in 0..=n {
                                let t = (a0o + (a1o - a0o) * k as f64 / n as f64).to_radians();
                                pts.push(rot((cx + ro * t.cos(), cy + ro * t.sin()), r_deg));
                            }
                            if a1i > a0i {
                                for k in (0..=n).rev() {
                                    let t = (a0i + (a1i - a0i) * k as f64 / n as f64).to_radians();
                                    pts.push(rot((cx + ri * t.cos(), cy + ri * t.sin()), r_deg));
                                }
                            }
                            out.push((true, pts));
                        }
                    }
                    6 => notes.add(format!(
                        "aperture macro {}: moiré primitive not read",
                        m.name
                    )),
                    _ => notes.add(format!(
                        "aperture macro {}: unknown primitive {code}",
                        m.name
                    )),
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn expressions() {
        let e = parse_expr("$1-$2-$2").unwrap();
        assert_eq!(e.eval(&[0.0, 2.0, 0.25]), 1.5);
        let e = parse_expr("0-$5").unwrap();
        assert_eq!(e.eval(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.3]), -0.3);
        let e = parse_expr("2x(1+$1)/4").unwrap();
        assert_eq!(e.eval(&[0.0, 3.0]), 2.0);
        assert_eq!(parse_expr("-1.5X2").unwrap().eval(&[]), -3.0);
        assert!(parse_expr("1+").is_none());
        assert!(parse_expr("(1").is_none());
    }

    #[test]
    fn a_damaged_macro_cannot_exhaust_memory_or_stack() {
        assert!(parse_expr(&"(".repeat(1_000_000)).is_none());
        assert!(parse_expr(&"-".repeat(1_000_000)).is_none());
        assert!(parse_expr(&format!("1{}", "+1".repeat(500_000))).is_none());
        assert_eq!(
            parse_expr(&format!("1{}", "+1".repeat(400)))
                .unwrap()
                .eval(&[]),
            401.0
        );
        let mut n = Notes::default();
        let blocks = [
            "AMX",
            "$18446744073709551615=1",
            "$99999999999=1",
            "4,1,99999999999999999999999,0,0,1,1,0",
        ];
        let m = parse_macro(&blocks, &mut n).unwrap();
        assert!(evaluate(&m, &[], 1.0, 0.1, &mut n).is_empty());
        assert_eq!(n.lines().len(), 2, "{n:?}");
    }

    #[test]
    fn rotrect_macro() {
        let mut n = Notes::default();
        let blocks = ["AMRotRect", "0 RotRect: w h rot", "21,1,$1,$2,0,0,$3"];
        let m = parse_macro(&blocks, &mut n).unwrap();
        assert_eq!(m.name, "RotRect");
        let p = evaluate(&m, &[2.0, 1.0, 90.0], 1.0, 0.01, &mut n);
        assert_eq!(p.len(), 1);
        let xs: Vec<f64> = p[0].1.iter().map(|q| q.0).collect();
        let max = xs.iter().cloned().fold(f64::MIN, f64::max);
        assert!((max - 0.5).abs() < 1e-9, "{max}");
        assert!(n.is_empty());
    }

    #[test]
    fn variables_and_outline() {
        let mut n = Notes::default();
        let blocks = ["AMT", "$3=$1x2", "4,1,3,0,0,$3,0,0,$2,0,0,0"];
        let m = parse_macro(&blocks, &mut n).unwrap();
        let p = evaluate(&m, &[1.0, 1.0], 10.0, 0.1, &mut n);
        assert_eq!(p[0].1, vec![(0.0, 0.0), (20.0, 0.0), (0.0, 10.0)]);
    }
}
