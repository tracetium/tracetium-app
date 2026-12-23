//! Board snap grids in the PcbDoc board record (QUEUE Q-071): `GR<n>_<KEY>` pairs of `Board6` ↔
//! [`tr_model::BoardGrid`]. Key set and value forms as on the local corpus (see `tr_model::grid`); the writer rewrites
//! only the grid keys (+ the legacy `SNAPGRIDSIZE` / `SNAPGRIDSIZEX` / `SNAPGRIDSIZEY` copies of the global step) and
//! keeps every other pair of the record where it was.
//!
//! Polar grids, local grids and snap guides (QUEUE Q-111): keys measured in RefEDA (N-055, a scratch board saved by
//! RefEDA, reports/refeda-session Item 2 + extras). The board record holds all `GU<n>_*` (guides) before all `GR<n>_*`
//! (grids); `GR<n>` follows the Grid Manager list = priority order, so the global grid (priority 50) comes last.
//! Common grid keys TYPE / NAME / COLOR / COLORLGE / PRIO / OX / OY / DRAWMODE / DRAWMODELARGE (0 Lines, 1 Dots,
//! 2 Do Not Draw) / ENABLED (= the Non Comp column) / MULT / MULTLARGE / DISPLAYUNIT (local grid: 0 metric,
//! 1 imperial; global grid UNVERIFIED, kept as before) / COMP; a Cartesian grid then GSX / GSY (file units) / QSX / QSY
//! (mil) / ROT / FLAGS (quadrants Q1=1 Q2=2 Q3=4 Q4=8); a polar grid instead SHOWORIGIN (only when on) / MINR / MAXR /
//! RSTEP (file units) / SA / EA / ASTEP (degrees). A guide is `GU<n>_TYPE=Line` with COLOR / X1 / Y1 / X2 / Y2 / OX /
//! OY / ENABLED (horizontal / vertical span ±99999 mil absolute, ±45° = the origin ± 99999 mil; no kind key) or
//! `GU<n>_TYPE=Point` with COLOR / X / Y / ENABLED. Our earlier invented keys (polar ANGULARSTEP …, `GUIDE<n>_*`,
//! `NONCOMP`) are still read from our own old files and removed on the next save. UNVERIFIED: which footprint edge
//! faces a polar origin, fresh pad record (Q-071).
use crate::pcbdoc::length;
use tr_model::grid::{BoardGrid, GridDraw, GuideKind, PolarGrid, SnapGuide};
use tr_model::sch::Props;
use tr_model::units::{to_refeda, UNITS_PER_MIL};
use tr_model::{Coord, Point};

fn grid_key(k: &str) -> Option<(usize, &str)> {
    let rest = k.strip_prefix("GR")?;
    let us = rest.find('_')?;
    let n: usize = rest[..us].parse().ok()?;
    Some((n, &rest[us + 1..]))
}

fn flag(v: Option<&str>, default: bool) -> bool {
    match v {
        Some(v) => {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("t") || v.eq_ignore_ascii_case("true")
        }
        None => default,
    }
}

/// Internal units per file unit (1e-4 mil).
const PER_FILE_UNIT: f64 = 254.0;

/// Step value "50000.000000" (file units, fractions allowed: a metric step is not a whole number of them) →
/// internal units.
fn file_units(v: Option<&str>) -> Option<Coord> {
    let x: f64 = v?.trim().parse().ok()?;
    Some((x * PER_FILE_UNIT).round() as Coord)
}

/// Internal units → the step text ("196850.393701" for 0.5 mm).
fn file_units_text(c: Coord) -> String {
    format!("{:.6}", c as f64 / PER_FILE_UNIT)
}

/// Grids of a board record: the global grid first (the model's index 0), then the others in `GR<n>` order (empty
/// when the record has none).
pub fn grids_from(p: &Props) -> Vec<BoardGrid> {
    let mut n_max: Option<usize> = None;
    for (k, _) in &p.0 {
        if let Some((n, _)) = grid_key(k) {
            n_max = Some(n_max.map_or(n, |m: usize| m.max(n)));
        }
    }
    let Some(n_max) = n_max else {
        return Vec::new();
    };
    let any_global = (0..=n_max).any(|n| {
        let get = |k: &str| p.get(&format!("GR{n}_{k}"));
        !get("TYPE").is_some_and(|t| t.eq_ignore_ascii_case("PolarGrid")) && is_global(&get)
    });
    let mut out = Vec::new();
    let mut have_global = false;
    for n in 0..=n_max {
        let get = |k: &str| p.get(&format!("GR{n}_{k}"));
        if get("TYPE").is_none() && get("GSX").is_none() {
            continue;
        }
        let polar = get("TYPE").is_some_and(|t| t.eq_ignore_ascii_case("PolarGrid"));
        // Cartesian and polar grids are modelled; another type is skipped
        if !polar && get("TYPE").is_some_and(|t| !t.eq_ignore_ascii_case("CartesianGrid")) {
            continue;
        }
        let global = !polar && !have_global && (is_global(&get) || (!any_global && out.is_empty()));
        have_global |= global;
        let mut g = BoardGrid::global(UNITS_PER_MIL * 5);
        if polar {
            let num = |k: &str, old: &str, d: f64| {
                get(k)
                    .or_else(|| get(old))
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .unwrap_or(d)
            };
            // measured keys, else our old invented ones (radii then as mil text)
            let radius = |k: &str, old: &str, d: Coord| {
                file_units(get(k))
                    .or_else(|| get(old).map(length))
                    .unwrap_or(d)
            };
            let pg = PolarGrid {
                angular_step: num("ASTEP", "ANGULARSTEP", 15.0),
                radial_step: file_units(get("RSTEP"))
                    .or_else(|| file_units(get("RADIALSTEP")))
                    .filter(|v| *v > 0)
                    .unwrap_or(50 * UNITS_PER_MIL),
                start_angle: num("SA", "STARTANGLE", 0.0),
                end_angle: num("EA", "ENDANGLE", 360.0),
                radial_min: radius("MINR", "MINRADIUS", 0),
                radial_max: radius("MAXR", "MAXRADIUS", 1000 * UNITS_PER_MIL),
                show_origin: flag(get("SHOWORIGIN"), false),
            };
            // a polar grid has no GSX / QSX / ROT / FLAGS: the Cartesian fields as a new polar grid has them
            g.step_x = pg.radial_step;
            g.extent_x = 1000 * UNITS_PER_MIL;
            g.extent_y = 1000 * UNITS_PER_MIL;
            g.polar = Some(pg);
        }
        g.name = get("NAME").unwrap_or("").to_string();
        g.step_x = file_units(get("GSX"))
            .filter(|v| *v > 0)
            .unwrap_or(g.step_x);
        g.step_y = file_units(get("GSY"))
            .filter(|v| *v > 0)
            .unwrap_or(g.step_x);
        g.origin = Point::new(
            length(get("OX").unwrap_or("0mil")),
            length(get("OY").unwrap_or("0mil")),
        );
        g.rotation = get("ROT")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0.0);
        let unit = get("DISPLAYUNIT").and_then(|v| v.trim().parse::<i64>().ok());
        g.metric = if global {
            unit == Some(1)
        } else {
            unit == Some(0)
        };
        g.priority = get("PRIO")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(if n == 0 { 50 } else { 1 });
        g.comp = flag(get("COMP"), true);
        if let Some(nc) = get("NONCOMP") {
            // our old files: ENABLED was the whole grid, NONCOMP the Non Comp column
            g.enabled = flag(get("ENABLED"), true);
            g.non_comp = flag(Some(nc), true);
        } else {
            g.enabled = true;
            g.non_comp = flag(get("ENABLED"), true);
        }
        g.extent_x = get("QSX").map(length).unwrap_or(g.extent_x);
        g.extent_y = get("QSY").map(length).unwrap_or(g.extent_y);
        g.quadrants = get("FLAGS")
            .and_then(|v| v.trim().parse::<u8>().ok())
            .unwrap_or(15);
        g.fine = get("DRAWMODE")
            .and_then(|v| v.trim().parse().ok())
            .map(GridDraw::from_code)
            .unwrap_or_default();
        g.coarse = get("DRAWMODELARGE")
            .and_then(|v| v.trim().parse().ok())
            .map(GridDraw::from_code)
            .unwrap_or_default();
        g.mult = get("MULT").and_then(|v| v.trim().parse().ok()).unwrap_or(1);
        g.mult_large = get("MULTLARGE")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(5);
        g.color = get("COLOR")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(g.color);
        g.color_large = get("COLORLGE")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(g.color_large);
        if global {
            out.insert(0, g);
        } else {
            out.push(g);
        }
    }
    out
}

/// The Global Board Snap Grid among the `GR<n>` grids: by its name, else priority 50 (RefEDA writes it last, the
/// corpus files have it alone as `GR0`); a file with neither keeps `GR0` as the global grid.
fn is_global<'a>(get: &dyn Fn(&str) -> Option<&'a str>) -> bool {
    get("NAME").is_some_and(|v| v.trim().eq_ignore_ascii_case("Global Board Snap Grid"))
        || get("PRIO").is_some_and(|v| v.trim() == "50")
}

/// "1968.5039mil" – the file's mil text (4 decimals, trailing zeros trimmed).
fn mil_text(c: Coord) -> String {
    let v = to_refeda(c) as f64 / 10_000.0;
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mil", if s == "-0" { "0" } else { s })
}

fn bool_text(b: bool) -> &'static str {
    if b {
        "TRUE"
    } else {
        "FALSE"
    }
}

/// The `GR<n>_…` pairs of one grid, in the measured key order; `global` = the Global Board Snap Grid.
fn grid_pairs(n: usize, g: &BoardGrid, global: bool) -> Vec<(String, String)> {
    let metric_code = match (global, g.metric) {
        // global grid: as before (0 on every corpus file with a mil step; meaning UNVERIFIED)
        (true, m) => m as u8,
        // local grid: 0 Metric, 1 Imperial (measured)
        (false, m) => !m as u8,
    };
    let mut v: Vec<(&str, String)> = vec![
        (
            "TYPE",
            if g.polar.is_some() {
                "PolarGrid"
            } else {
                "CartesianGrid"
            }
            .into(),
        ),
        ("NAME", g.name.clone()),
        ("COLOR", g.color.to_string()),
        ("COLORLGE", g.color_large.to_string()),
        ("PRIO", g.priority.to_string()),
        ("OX", mil_text(g.origin.x)),
        ("OY", mil_text(g.origin.y)),
        ("DRAWMODE", g.fine.code().to_string()),
        ("DRAWMODELARGE", g.coarse.code().to_string()),
        // the file has no "whole grid off": an off grid applies to nothing
        ("ENABLED", bool_text(g.enabled && g.non_comp).into()),
        ("MULT", g.mult.to_string()),
        ("MULTLARGE", g.mult_large.to_string()),
        ("DISPLAYUNIT", metric_code.to_string()),
        ("COMP", bool_text(g.enabled && g.comp).into()),
    ];
    if let Some(pg) = &g.polar {
        if pg.show_origin {
            v.push(("SHOWORIGIN", "TRUE".into()));
        }
        v.extend([
            ("MINR", file_units_text(pg.radial_min)),
            ("MAXR", file_units_text(pg.radial_max)),
            ("RSTEP", file_units_text(pg.radial_step)),
            ("SA", format!("{:.6}", pg.start_angle)),
            ("EA", format!("{:.6}", pg.end_angle)),
            ("ASTEP", format!("{:.6}", pg.angular_step)),
        ]);
    } else {
        v.extend([
            ("GSX", file_units_text(g.step_x)),
            ("GSY", file_units_text(g.step_y)),
            ("QSX", mil_text(g.extent_x)),
            ("QSY", mil_text(g.extent_y)),
            ("ROT", format!("{:.6}", g.rotation)),
            ("FLAGS", g.quadrants.to_string()),
        ]);
    }
    v.into_iter()
        .map(|(k, val)| (format!("GR{n}_{k}"), val))
        .collect()
}

/// Replace the grid pairs of a board record by `grids` (model order, index 0 = the global grid) at the place of the
/// old ones, else after the guide pairs, else after `GRIDSIZE`, else at the end; `GR<n>` in priority order as RefEDA
/// writes them (the global grid, priority 50, last). Sets the legacy snap-size keys to the global step.
pub fn write_grids(p: &mut Props, grids: &[BoardGrid]) {
    let first = p.0.iter().position(|(k, _)| grid_key(k).is_some());
    let at = first.unwrap_or_else(|| {
        p.0.iter()
            .rposition(|(k, _)| guide_key(k).is_some())
            .or_else(|| {
                p.0.iter()
                    .position(|(k, _)| k.eq_ignore_ascii_case("GRIDSIZE"))
            })
            .map(|i| i + 1)
            .unwrap_or(p.0.len())
    });
    let before = p.0[..at]
        .iter()
        .filter(|(k, _)| grid_key(k).is_none())
        .count();
    p.0.retain(|(k, _)| grid_key(k).is_none());
    let mut order: Vec<usize> = (0..grids.len()).collect();
    order.sort_by_key(|&i| (grids[i].priority, i));
    let new: Vec<(String, String)> = order
        .iter()
        .enumerate()
        .flat_map(|(n, &i)| grid_pairs(n, &grids[i], i == 0))
        .collect();
    let tail = p.0.split_off(before);
    p.0.extend(new);
    p.0.extend(tail);
    if let Some(g) = grids.first() {
        let f = file_units_text;
        for (k, v) in [
            ("SNAPGRIDSIZE", f(g.step_x)),
            ("SNAPGRIDSIZEX", f(g.step_x)),
            ("SNAPGRIDSIZEY", f(g.step_y)),
        ] {
            if p.get(k).is_some() {
                p.set(k, v);
            }
        }
    }
}

/// `GU<n>_<KEY>` (measured) → (n, KEY).
fn guide_key(k: &str) -> Option<(usize, &str)> {
    let rest = k.strip_prefix("GU")?;
    let us = rest.find('_')?;
    let n: usize = rest[..us].parse().ok()?;
    Some((n, &rest[us + 1..]))
}

/// `GUIDE<n>_<KEY>` – our old invented guide keys (read from our own old files, removed on save).
fn old_guide_key(k: &str) -> Option<(usize, &str)> {
    let rest = k.strip_prefix("GUIDE")?;
    let us = rest.find('_')?;
    let n: usize = rest[..us].parse().ok()?;
    Some((n, &rest[us + 1..]))
}

/// Half length of a linear guide in the file: 99999 mil.
const GUIDE_REACH: Coord = 99_999 * UNITS_PER_MIL;

/// Snap guides of a board record, in `GU<n>` order (then our old `GUIDE<n>` ones; an unknown type is skipped). The
/// kind of a line comes from its geometry: equal Y = horizontal, equal X = vertical, else the slope's sign.
pub fn guides_from(p: &Props) -> Vec<SnapGuide> {
    let mut out = Vec::new();
    let n_max =
        p.0.iter()
            .filter_map(|(k, _)| guide_key(k))
            .map(|(n, _)| n)
            .max();
    for n in n_max.map_or(0..0, |m| 0..m + 1) {
        let get = |k: &str| p.get(&format!("GU{n}_{k}"));
        let len = |k: &str| get(k).map(length);
        let Some(t) = get("TYPE") else { continue };
        let mut g = if t.trim().eq_ignore_ascii_case("Point") {
            SnapGuide::new(
                GuideKind::Point,
                Point::new(len("X").unwrap_or(0), len("Y").unwrap_or(0)),
            )
        } else if t.trim().eq_ignore_ascii_case("Line") {
            let (Some(x1), Some(y1), Some(x2), Some(y2)) =
                (len("X1"), len("Y1"), len("X2"), len("Y2"))
            else {
                continue;
            };
            let o = Point::new(
                len("OX").unwrap_or((x1 + x2) / 2),
                len("OY").unwrap_or((y1 + y2) / 2),
            );
            if y1 == y2 {
                SnapGuide::new(GuideKind::Horizontal, Point::new(o.x, y1))
            } else if x1 == x2 {
                SnapGuide::new(GuideKind::Vertical, Point::new(x1, o.y))
            } else if (x2 - x1).signum() == (y2 - y1).signum() {
                SnapGuide::new(GuideKind::Plus45, o)
            } else {
                SnapGuide::new(GuideKind::Minus45, o)
            }
        } else {
            continue;
        };
        g.enabled = flag(get("ENABLED"), true);
        if let Some(c) = get("COLOR").and_then(|v| v.trim().parse().ok()) {
            g.color = c;
        }
        out.push(g);
    }
    let old_max =
        p.0.iter()
            .filter_map(|(k, _)| old_guide_key(k))
            .map(|(n, _)| n)
            .max();
    for n in old_max.map_or(0..0, |m| 0..m + 1) {
        let get = |k: &str| p.get(&format!("GUIDE{n}_{k}"));
        let Some(kind) = get("KIND").and_then(GuideKind::from_key) else {
            continue;
        };
        let mut g = SnapGuide::new(
            kind,
            Point::new(
                length(get("X").unwrap_or("0mil")),
                length(get("Y").unwrap_or("0mil")),
            ),
        );
        g.enabled = flag(get("ENABLED"), true);
        if let Some(c) = get("COLOR").and_then(|v| v.trim().parse().ok()) {
            g.color = c;
        }
        out.push(g);
    }
    out
}

/// The `GU<n>_…` pairs of one guide, in the measured key order.
fn guide_pairs(n: usize, g: &SnapGuide) -> Vec<(String, String)> {
    let (x, y) = (g.at.x, g.at.y);
    let r = GUIDE_REACH;
    let line = |x1: Coord, y1: Coord, x2: Coord, y2: Coord| {
        vec![
            ("TYPE", "Line".to_string()),
            ("COLOR", g.color.to_string()),
            ("X1", mil_text(x1)),
            ("Y1", mil_text(y1)),
            ("X2", mil_text(x2)),
            ("Y2", mil_text(y2)),
            ("OX", mil_text(x)),
            ("OY", mil_text(y)),
            ("ENABLED", bool_text(g.enabled).to_string()),
        ]
    };
    let v = match g.kind {
        GuideKind::Horizontal => line(-r, y, r, y),
        GuideKind::Vertical => line(x, -r, x, r),
        GuideKind::Plus45 => line(x - r, y - r, x + r, y + r),
        GuideKind::Minus45 => line(x - r, y + r, x + r, y - r),
        GuideKind::Point => vec![
            ("TYPE", "Point".to_string()),
            ("COLOR", g.color.to_string()),
            ("X", mil_text(x)),
            ("Y", mil_text(y)),
            ("ENABLED", bool_text(g.enabled).to_string()),
        ],
    };
    v.into_iter()
        .map(|(k, val)| (format!("GU{n}_{k}"), val))
        .collect()
}

/// Replace the guide pairs of a board record by `guides` (at the place of the old ones, else before the grid pairs
/// as RefEDA writes them, else at the end); our old `GUIDE<n>_*` pairs are dropped.
pub fn write_guides(p: &mut Props, guides: &[SnapGuide]) {
    let is_guide = |k: &str| guide_key(k).is_some() || old_guide_key(k).is_some();
    let at =
        p.0.iter()
            .position(|(k, _)| is_guide(k))
            .or_else(|| p.0.iter().position(|(k, _)| grid_key(k).is_some()))
            .unwrap_or(p.0.len());
    let before = p.0[..at].iter().filter(|(k, _)| !is_guide(k)).count();
    p.0.retain(|(k, _)| !is_guide(k));
    let new: Vec<(String, String)> = guides
        .iter()
        .enumerate()
        .flat_map(|(n, g)| guide_pairs(n, g))
        .collect();
    let tail = p.0.split_off(before);
    p.0.extend(new);
    p.0.extend(tail);
}

/// The grids as the file holds them (what a save → reopen gives back): the global grid first, the others in priority
/// order; a polar grid without the Cartesian fields it does not store; a grid switched off as one that applies to
/// nothing (the file has no whole-grid switch). The writer's self-check compares against this form.
pub fn stored_grids(grids: &[BoardGrid]) -> Vec<BoardGrid> {
    let mut p = Props::default();
    write_grids(&mut p, grids);
    grids_from(&p)
}

/// The snap guides as the file holds them (see [`stored_grids`]).
pub fn stored_guides(guides: &[SnapGuide]) -> Vec<SnapGuide> {
    let mut p = Props::default();
    write_guides(&mut p, guides);
    guides_from(&p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::{mil, mm};

    fn corpus_like() -> Props {
        // the key set and value forms of the corpus' board records (values synthetic)
        let s = "|ORIGINX=0mil|SNAPGRIDSIZE=50000.000000|SNAPGRIDSIZEX=50000.000000|SNAPGRIDSIZEY=50000.000000|GRIDSIZE=10mil|GR0_TYPE=CartesianGrid|GR0_NAME=Global Board Snap Grid|GR0_COLOR=6049101|GR0_COLORLGE=9473425|GR0_PRIO=50|GR0_OX=0mil|GR0_OY=0mil|GR0_DRAWMODE=1|GR0_DRAWMODELARGE=1|GR0_ENABLED=TRUE|GR0_MULT=1|GR0_MULTLARGE=5|GR0_DISPLAYUNIT=0|GR0_COMP=TRUE|GR0_GSX=50000.000000|GR0_GSY=50000.000000|GR0_QSX=99999mil|GR0_QSY=99999mil|GR0_ROT=0.000000|GR0_FLAGS=15|GRIDSNAPENABLED=TRUE";
        crate::records::parse_props(s.as_bytes())
    }

    #[test]
    fn reads_the_global_grid() {
        let g = grids_from(&corpus_like());
        assert_eq!(g.len(), 1);
        assert_eq!(g[0], BoardGrid::global(mil(5.0)));
    }

    #[test]
    fn unchanged_grids_write_the_same_pairs() {
        let p0 = corpus_like();
        let mut p = p0.clone();
        write_grids(&mut p, &grids_from(&p0));
        assert_eq!(p, p0);
    }

    /// The grid / guide pairs of a scratch board saved by RefEDA (N-055 extras, measured 2026-11-22, our own board):
    /// four guides (a disabled horizontal one, +45, −45, a snap point), a default polar grid, two local Cartesian grids
    /// and the global grid last.
    const MEASURED_EXTRAS: &str = "|VIEWSIZE.Y=1000mil|GU0_TYPE=Line|GU0_COLOR=8776954|GU0_X1=-99999mil|GU0_Y1=1000mil|GU0_X2=99999mil|GU0_Y2=1000mil|GU0_OX=1000mil|GU0_OY=1000mil|GU0_ENABLED=FALSE|GU1_TYPE=Line|GU1_COLOR=8776954|GU1_X1=-98499mil|GU1_Y1=-99299mil|GU1_X2=101499mil|GU1_Y2=100699mil|GU1_OX=1500mil|GU1_OY=700mil|GU1_ENABLED=TRUE|GU2_TYPE=Line|GU2_COLOR=8776954|GU2_X1=-99599mil|GU2_Y1=101799mil|GU2_X2=100399mil|GU2_Y2=-98199mil|GU2_OX=400mil|GU2_OY=1800mil|GU2_ENABLED=TRUE|GU3_TYPE=Point|GU3_COLOR=8776954|GU3_X=300mil|GU3_Y=400mil|GU3_ENABLED=TRUE|GR0_TYPE=PolarGrid|GR0_NAME=New Polar Grid|GR0_COLOR=6049101|GR0_COLORLGE=9473425|GR0_PRIO=1|GR0_OX=0mil|GR0_OY=0mil|GR0_DRAWMODE=0|GR0_DRAWMODELARGE=0|GR0_ENABLED=TRUE|GR0_MULT=1|GR0_MULTLARGE=5|GR0_DISPLAYUNIT=1|GR0_COMP=FALSE|GR0_MINR=1000000.000000|GR0_MAXR=5000000.000000|GR0_RSTEP=200000.000000|GR0_SA=0.000000|GR0_EA=90.000000|GR0_ASTEP=5.000000|GR1_TYPE=CartesianGrid|GR1_NAME=New Cartesian Grid|GR1_COLOR=6049101|GR1_COLORLGE=9473425|GR1_PRIO=2|GR1_OX=0mil|GR1_OY=0mil|GR1_DRAWMODE=0|GR1_DRAWMODELARGE=0|GR1_ENABLED=TRUE|GR1_MULT=1|GR1_MULTLARGE=5|GR1_DISPLAYUNIT=1|GR1_COMP=FALSE|GR1_GSX=150000.000000|GR1_GSY=150000.000000|GR1_QSX=300mil|GR1_QSY=300mil|GR1_ROT=0.000000|GR1_FLAGS=1|GR2_TYPE=CartesianGrid|GR2_NAME=CG_Q3_ONLY|GR2_COLOR=6049101|GR2_COLORLGE=9473425|GR2_PRIO=3|GR2_OX=0mil|GR2_OY=0mil|GR2_DRAWMODE=2|GR2_DRAWMODELARGE=1|GR2_ENABLED=TRUE|GR2_MULT=1|GR2_MULTLARGE=5|GR2_DISPLAYUNIT=1|GR2_COMP=FALSE|GR2_GSX=150000.000000|GR2_GSY=150000.000000|GR2_QSX=300mil|GR2_QSY=300mil|GR2_ROT=0.000000|GR2_FLAGS=4|GR3_TYPE=CartesianGrid|GR3_NAME=Global Board Snap Grid|GR3_COLOR=6049101|GR3_COLORLGE=9473425|GR3_PRIO=50|GR3_OX=0mil|GR3_OY=0mil|GR3_DRAWMODE=1|GR3_DRAWMODELARGE=1|GR3_ENABLED=TRUE|GR3_MULT=1|GR3_MULTLARGE=5|GR3_DISPLAYUNIT=0|GR3_COMP=TRUE|GR3_GSX=50000.000000|GR3_GSY=50000.000000|GR3_QSX=0mil|GR3_QSY=0mil|GR3_ROT=0.000000|GR3_FLAGS=15|POINTGUIDEENABLED=FALSE|GRIDSNAPENABLED=TRUE";

    /// The grids of the first measured board (N-055 Item 2, 2026-11-20): a metric polar grid with Show Origin and a
    /// local imperial Cartesian grid with Non Comp off, rotation 15° and quadrants 1 + 2.
    const MEASURED_ITEM2: &str = "|GU0_TYPE=Point|GU0_COLOR=8776954|GU0_X=2000mil|GU0_Y=2000mil|GU0_ENABLED=TRUE|GR0_TYPE=CartesianGrid|GR0_NAME=CG_LOCAL|GR0_COLOR=6049101|GR0_COLORLGE=9473425|GR0_PRIO=1|GR0_OX=1000mil|GR0_OY=500mil|GR0_DRAWMODE=1|GR0_DRAWMODELARGE=0|GR0_ENABLED=FALSE|GR0_MULT=1|GR0_MULTLARGE=5|GR0_DISPLAYUNIT=1|GR0_COMP=FALSE|GR0_GSX=250000.000000|GR0_GSY=100000.000000|GR0_QSX=400mil|GR0_QSY=200mil|GR0_ROT=15.000000|GR0_FLAGS=3|GR1_TYPE=PolarGrid|GR1_NAME=PG_30_5MM|GR1_COLOR=6049101|GR1_COLORLGE=9473425|GR1_PRIO=2|GR1_OX=787.4016mil|GR1_OY=393.7008mil|GR1_DRAWMODE=0|GR1_DRAWMODELARGE=0|GR1_ENABLED=TRUE|GR1_MULT=1|GR1_MULTLARGE=5|GR1_DISPLAYUNIT=0|GR1_COMP=FALSE|GR1_SHOWORIGIN=TRUE|GR1_MINR=3937008.000000|GR1_MAXR=15748031.000000|GR1_RSTEP=1968504.000000|GR1_SA=0.000000|GR1_EA=90.000000|GR1_ASTEP=30.000000|GR2_TYPE=CartesianGrid|GR2_NAME=Global Board Snap Grid|GR2_COLOR=6049101|GR2_COLORLGE=9473425|GR2_PRIO=50|GR2_OX=0mil|GR2_OY=0mil|GR2_DRAWMODE=1|GR2_DRAWMODELARGE=1|GR2_ENABLED=TRUE|GR2_MULT=1|GR2_MULTLARGE=5|GR2_DISPLAYUNIT=0|GR2_COMP=TRUE|GR2_GSX=50000.000000|GR2_GSY=50000.000000|GR2_QSX=99999mil|GR2_QSY=99999mil|GR2_ROT=0.000000|GR2_FLAGS=15|GRIDSNAPENABLED=TRUE";

    #[test]
    fn measured_grids_and_guides_read_as_set_in_refeda() {
        let p = crate::records::parse_props(MEASURED_EXTRAS.as_bytes());
        let g = grids_from(&p);
        assert_eq!(g.len(), 4);
        // the global grid (written last) is the model's index 0
        assert_eq!(g[0].name, "Global Board Snap Grid");
        assert_eq!(g[0].priority, 50);
        assert_eq!(g[0].step_x, mil(5.0));
        let pg = g[1].polar.as_ref().expect("polar grid");
        assert_eq!(g[1].name, "New Polar Grid");
        assert!(!g[1].metric, "DISPLAYUNIT=1 = Imperial on a local grid");
        assert!(!g[1].comp && g[1].non_comp && g[1].enabled);
        assert_eq!(
            (pg.angular_step, pg.start_angle, pg.end_angle),
            (5.0, 0.0, 90.0)
        );
        assert_eq!(
            (pg.radial_step, pg.radial_min, pg.radial_max),
            (mil(20.0), mil(100.0), mil(500.0))
        );
        assert!(!pg.show_origin);
        assert_eq!((g[1].fine, g[1].coarse), (GridDraw::Lines, GridDraw::Lines));
        assert_eq!(g[2].quadrants, 1);
        assert_eq!(g[2].step_x, mil(15.0));
        assert_eq!(g[3].name, "CG_Q3_ONLY");
        assert_eq!(g[3].quadrants, 4, "Q3 only = FLAGS 4");
        assert_eq!((g[3].fine, g[3].coarse), (GridDraw::None, GridDraw::Dots));
        let gd = guides_from(&p);
        let kinds: Vec<GuideKind> = gd.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            [
                GuideKind::Horizontal,
                GuideKind::Plus45,
                GuideKind::Minus45,
                GuideKind::Point
            ]
        );
        assert!(!gd[0].enabled && gd[1].enabled);
        assert_eq!(gd[0].at.y, mil(1000.0));
        assert_eq!(gd[1].at, Point::new(mil(1500.0), mil(700.0)));
        assert_eq!(gd[2].at, Point::new(mil(400.0), mil(1800.0)));
        assert_eq!(gd[3].at, Point::new(mil(300.0), mil(400.0)));
        assert!(gd.iter().all(|x| x.color == 8776954));

        let p2 = crate::records::parse_props(MEASURED_ITEM2.as_bytes());
        let g2 = grids_from(&p2);
        assert_eq!(g2[0].name, "Global Board Snap Grid");
        assert_eq!(g2[1].name, "CG_LOCAL");
        assert!(!g2[1].metric && !g2[1].non_comp && !g2[1].comp);
        assert_eq!((g2[1].rotation, g2[1].quadrants), (15.0, 3));
        assert_eq!((g2[1].step_x, g2[1].step_y), (mil(25.0), mil(10.0)));
        assert_eq!((g2[1].extent_x, g2[1].extent_y), (mil(400.0), mil(200.0)));
        let pg2 = g2[2].polar.as_ref().expect("polar grid");
        assert!(g2[2].metric, "DISPLAYUNIT=0 = Metric on a local grid");
        assert!(pg2.show_origin);
        assert_eq!(pg2.angular_step, 30.0);
        // 5 / 10 / 40 mm as RefEDA stores them (1e-4 mil, rounded)
        assert!((pg2.radial_step - mm(5.0)).abs() <= 254);
        assert!((pg2.radial_min - mm(10.0)).abs() <= 254);
        assert!((pg2.radial_max - mm(40.0)).abs() <= 254);
    }

    #[test]
    fn measured_records_write_back_byte_for_byte() {
        for rec in [MEASURED_EXTRAS, MEASURED_ITEM2] {
            let p0 = crate::records::parse_props(rec.as_bytes());
            let mut p = p0.clone();
            // a full rewrite from the model (the writers drop every old grid / guide pair first)
            write_guides(&mut p, &guides_from(&p0));
            write_grids(&mut p, &grids_from(&p0));
            assert_eq!(p, p0);
        }
    }

    #[test]
    fn stored_form_keeps_what_the_file_holds() {
        let mut g = vec![BoardGrid::global(mil(5.0))];
        let mut pg = BoardGrid::local_polar("Ring", Point::ORIGIN, true);
        pg.priority = 2;
        if let Some(x) = pg.polar.as_mut() {
            x.radial_step = mm(2.0);
        }
        let mut off = BoardGrid::local("Off", Point::ORIGIN, false);
        off.enabled = false;
        g.push(pg);
        g.push(off);
        let s = stored_grids(&g);
        // file order: priority 1 ("Off") before 2 ("Ring"); the global grid stays first in the model
        assert_eq!(s[0], g[0]);
        assert_eq!(s[1].name, "Off");
        assert!(s[1].enabled && !s[1].comp && !s[1].non_comp);
        assert_eq!(s[2].polar, g[1].polar);
        assert_eq!(s[2].step_x, mm(2.0));
        // stable: the stored form stores as itself
        assert_eq!(stored_grids(&s), s);
    }

    #[test]
    fn our_old_invented_keys_are_read_and_replaced() {
        let old = "|GRIDSIZE=10mil|GR0_TYPE=CartesianGrid|GR0_NAME=Global Board Snap Grid|GR0_PRIO=50|GR0_GSX=50000.000000|GR0_GSY=50000.000000|GR1_TYPE=PolarGrid|GR1_NAME=Ring|GR1_PRIO=1|GR1_ENABLED=TRUE|GR1_COMP=TRUE|GR1_NONCOMP=FALSE|GR1_ANGULARSTEP=7.500000|GR1_RADIALSTEP=393700.787402|GR1_STARTANGLE=30.000000|GR1_ENDANGLE=210.000000|GR1_MINRADIUS=78.7402mil|GR1_MAXRADIUS=787.4016mil|GUIDE0_KIND=Minus45|GUIDE0_X=100mil|GUIDE0_Y=200mil|GUIDE0_ENABLED=FALSE|GUIDE0_COLOR=42|GRIDSNAPENABLED=TRUE";
        let mut p = crate::records::parse_props(old.as_bytes());
        let g = grids_from(&p);
        let pg = g[1].polar.as_ref().unwrap();
        assert_eq!(
            (pg.angular_step, pg.start_angle, pg.end_angle),
            (7.5, 30.0, 210.0)
        );
        assert_eq!(pg.radial_step, mm(1.0));
        assert!(!g[1].non_comp && g[1].comp && g[1].enabled);
        let gd = guides_from(&p);
        assert_eq!(gd.len(), 1);
        assert_eq!(
            (gd[0].kind, gd[0].enabled, gd[0].color),
            (GuideKind::Minus45, false, 42)
        );
        write_grids(&mut p, &g);
        write_guides(&mut p, &gd);
        let keys: Vec<&str> = p.0.iter().map(|(k, _)| k.as_str()).collect();
        for k in &keys {
            assert!(
                ![
                    "ANGULARSTEP",
                    "RADIALSTEP",
                    "STARTANGLE",
                    "ENDANGLE",
                    "MINRADIUS",
                    "MAXRADIUS",
                    "NONCOMP"
                ]
                .iter()
                .any(|o| k.ends_with(o))
                    && !k.starts_with("GUIDE"),
                "old key {k} left"
            );
        }
        assert_eq!(p.get("GR0_TYPE"), Some("PolarGrid"));
        assert_eq!(p.get("GR0_ASTEP"), Some("7.500000"));
        assert_eq!(p.get("GR0_ENABLED"), Some("FALSE"));
        assert_eq!(p.get("GU0_TYPE"), Some("Line"));
        assert_eq!(guides_from(&p), gd);
    }

    #[test]
    fn changed_and_local_grids_round_trip() {
        let mut p = corpus_like();
        let mut g = grids_from(&p);
        g[0].step_x = mm(0.5);
        g[0].step_y = mm(0.5);
        g[0].metric = true;
        // origins / extents are stored as mil text with 4 decimals = the file resolution
        let f = |c: Coord| tr_model::units::from_refeda(to_refeda(c));
        let mut l = BoardGrid::local("Local 1", Point::new(f(mm(10.0)), f(mm(5.0))), true);
        l.non_comp = false;
        l.quadrants = 3;
        l.rotation = 30.0;
        g.push(l);
        write_grids(&mut p, &g);
        assert_eq!(grids_from(&p), g);
        assert_eq!(p.get("SNAPGRIDSIZE"), Some("196850.393701"));
        // the local grid (priority 1) is GR0, the global grid (50) GR1; a metric local grid is DISPLAYUNIT 0
        assert_eq!(p.get("GR0_NAME"), Some("Local 1"));
        assert_eq!(p.get("GR0_DISPLAYUNIT"), Some("0"));
        assert_eq!(p.get("GR0_ENABLED"), Some("FALSE"));
        assert_eq!(p.get("GR1_NAME"), Some("Global Board Snap Grid"));
        assert!(p.get("GR0_NONCOMP").is_none());
        // other pairs stay in place: GRIDSIZE before the grids, GRIDSNAPENABLED after them
        let keys: Vec<&str> = p.0.iter().map(|(k, _)| k.as_str()).collect();
        let gi = keys.iter().position(|k| *k == "GRIDSIZE").unwrap();
        assert_eq!(keys[gi + 1], "GR0_TYPE");
        assert_eq!(*keys.last().unwrap(), "GRIDSNAPENABLED");
        // a polar grid and guides round trip; the guides come before the grid pairs
        let mut pg = BoardGrid::local_polar("Ring", Point::new(f(mm(20.0)), f(mm(15.0))), true);
        pg.priority = 2;
        if let Some(x) = pg.polar.as_mut() {
            x.angular_step = 7.5;
            x.start_angle = 30.0;
            x.end_angle = 210.0;
            x.radial_min = f(mm(2.0));
            x.show_origin = true;
        }
        pg.coarse = GridDraw::Lines;
        let mut g3 = g.clone();
        g3.push(pg);
        write_grids(&mut p, &g3);
        assert_eq!(p.get("GR1_TYPE"), Some("PolarGrid"));
        assert_eq!(p.get("GR1_ASTEP"), Some("7.500000"));
        assert_eq!(p.get("GR1_SHOWORIGIN"), Some("TRUE"));
        assert!(p.get("GR1_GSX").is_none() && p.get("GR1_FLAGS").is_none());
        assert_eq!(grids_from(&p), g3);
        let mut gd = vec![
            SnapGuide::new(GuideKind::Horizontal, Point::new(0, f(mm(3.3)))),
            SnapGuide::new(GuideKind::Vertical, Point::new(f(mm(4.4)), 0)),
            SnapGuide::new(GuideKind::Plus45, Point::new(f(mm(1.0)), f(mm(2.0)))),
            SnapGuide::new(GuideKind::Minus45, Point::new(f(mm(-1.0)), f(mm(5.0)))),
            SnapGuide::new(GuideKind::Point, Point::new(f(mm(1.1)), f(mm(2.2)))),
        ];
        gd[4].enabled = false;
        write_guides(&mut p, &gd);
        assert_eq!(guides_from(&p), gd);
        assert_eq!(p.get("GU4_TYPE"), Some("Point"));
        assert_eq!(p.get("GU4_ENABLED"), Some("FALSE"));
        assert_eq!(p.get("GU0_X1"), Some("-99999mil"));
        let keys: Vec<&str> = p.0.iter().map(|(k, _)| k.as_str()).collect();
        let first_grid = keys.iter().position(|k| k.starts_with("GR0_")).unwrap();
        assert_eq!(keys[first_grid - 1], "GU4_ENABLED");
        assert_eq!(*keys.last().unwrap(), "GRIDSNAPENABLED");
        // grids rewritten later keep the guides where they are
        write_grids(&mut p, &g3);
        assert_eq!(guides_from(&p), gd);
        write_guides(&mut p, &[]);
        assert!(guides_from(&p).is_empty());
        // back to one grid: GR1 / GR2 keys gone
        write_grids(&mut p, &g[..1]);
        assert!(p
            .0
            .iter()
            .all(|(k, _)| !k.starts_with("GR1_") && !k.starts_with("GR2_")));
    }
}
