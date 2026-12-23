//! Library footprints for package data and the placed-vs-library check (MODEL_REQUESTS #17, run 12).
//!
//! tr-model stores no footprint table; a footprint library is a set of boards, one per footprint, primitives in the
//! footprint's own frame (origin = the board's origin) – exactly what the project-level library readers produce
//! (tr-io-refeda `pcblib::{read_pcblib, read_intlib_footprints}` → `LibFootprint { name, description, height,
//! board }`). tr-out does not depend on a reader: the caller adds each footprint with [`FootprintLib::add`].
//!
//! Used for:
//! - package outlines in IPC-2581 `Package/Outline` and ODB++ `PKG` when no placed instance has a 3D body outline:
//!   the library footprint's body outline, else the box of its top-overlay primitives (silk) united with its pin
//!   extent box;
//! - the IPC-2581 `Package height` (the component's own height first, the library height otherwise);
//! - [`footprint_check`]: every placed component against its library footprint (pins in the package frame, bottom
//!   parts mirrored back) – reports components whose footprint is not in the library, missing / extra pins, moved
//!   pins (> [`PIN_TOL`]), different lands and hole / no-hole changes. A manufacturing set made from a board whose
//!   parts were edited after placement is the case this catches.
use std::collections::BTreeMap;

use tr_model::units::Coord;
use tr_model::{Board, Layer, Side};

use crate::assembly::natural_cmp;
use crate::geom::{nm, pt, Nm, Pt};
use crate::ipc2581::{frame_pin, frame_pin_lib, StdEntry};

/// Pin position tolerance of the check (nm): 1 µm, the reader's own corpus tolerance for placed vs library pads.
pub const PIN_TOL: Nm = 1_000;

/// One pin of a library footprint, footprint frame (nm).
#[derive(Clone, Debug, PartialEq)]
pub struct LibPin {
    pub name: String,
    pub at: Pt,
    pub land: StdEntry,
    /// Rotation of `land` in millidegrees.
    pub rot: i32,
    pub thru: bool,
}

/// A library footprint reduced to what the outputs need.
#[derive(Clone, Debug, PartialEq)]
pub struct LibPackage {
    pub name: String,
    pub description: String,
    /// Body height (nm), 0 = unknown.
    pub height: Nm,
    /// Outline in the footprint frame, counter-clockwise (body outline, else silk box ∪ pin box); `None` for a
    /// footprint without body, silk and pins.
    pub outline: Option<Vec<Pt>>,
    pub pins: Vec<LibPin>,
}

/// Footprint name → library package. Names compare exactly (the model's `Component::footprint`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootprintLib {
    map: BTreeMap<String, LibPackage>,
}

impl FootprintLib {
    pub fn new() -> Self {
        Self::default()
    }
    /// Add (or replace) a footprint given as a board in its own frame.
    pub fn add(&mut self, name: &str, description: &str, height: Coord, board: &Board) {
        let p = lib_package(name, description, height, board);
        self.map.insert(name.to_string(), p);
    }
    pub fn get(&self, name: &str) -> Option<&LibPackage> {
        self.map.get(name)
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(|s| s.as_str())
    }
    /// A library made from the board itself: per footprint name the first placed instance (designators in natural
    /// order), pins in its package frame, outline = its 3D body outline else its pin extent box, height = its
    /// `Component::height`. [`footprint_check`] against it lists the instances that differ from the first one of
    /// their footprint – the parts the IPC-2581 / ODB++ writers split into `<name>_1`, `<name>_2` … packages.
    pub fn from_placed(board: &Board) -> Self {
        let n = board.copper_count();
        let mut comps: Vec<_> = board.components().iter().collect();
        comps.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
        let mut map = BTreeMap::new();
        for c in comps {
            if map.contains_key(&c.footprint) {
                continue;
            }
            let mut pins: Vec<LibPin> = board
                .pads_of(c.id)
                .filter_map(|p| {
                    let (at, land, rot) =
                        frame_pin_lib(p, n, c.position, c.rotation, c.side == Side::Bottom)?;
                    Some(LibPin {
                        name: p.name.clone(),
                        at,
                        land,
                        rot,
                        thru: p.hole.is_some(),
                    })
                })
                .collect();
            // unnamed pins after the named ones, like RefEDA's ODB++ packages (oracle R20261103T2107: a connector's two
            // unnamed mounting pins follow pins 1–3)
            pins.sort_by(|a, b| {
                (a.name.is_empty().cmp(&b.name.is_empty()))
                    .then_with(|| natural_cmp(&a.name, &b.name))
                    .then(a.at.x.cmp(&b.at.x))
            });
            let outline = crate::ipc2581::package_outline(board, c).or_else(|| {
                let mut bx = BoxAcc::default();
                bx.pins(&pins);
                bx.rect()
            });
            map.insert(
                c.footprint.clone(),
                LibPackage {
                    name: c.footprint.clone(),
                    description: String::new(),
                    height: nm(c.height),
                    outline,
                    pins,
                },
            );
        }
        FootprintLib { map }
    }
}

/// Axis-aligned box accumulator (nm).
struct BoxAcc(Nm, Nm, Nm, Nm);

impl Default for BoxAcc {
    fn default() -> Self {
        BoxAcc(Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN)
    }
}

impl BoxAcc {
    fn add(&mut self, a: Pt, c: Pt) {
        self.0 = self.0.min(a.x);
        self.1 = self.1.min(a.y);
        self.2 = self.2.max(c.x);
        self.3 = self.3.max(c.y);
    }
    /// Every pin centre ± half the larger side of its rotated land extent (as `Package::pin_box`).
    fn pins(&mut self, pins: &[LibPin]) {
        for q in pins {
            let (w, h) = crate::ipc2581::entry_extent(&q.land, q.rot);
            let m = (w.max(h) / 2.0).round() as Nm;
            self.add(
                Pt::new(q.at.x - m, q.at.y - m),
                Pt::new(q.at.x + m, q.at.y + m),
            );
        }
    }
    /// Counter-clockwise rectangle, `None` when empty.
    fn rect(&self) -> Option<Vec<Pt>> {
        let BoxAcc(x0, y0, x1, y1) = *self;
        (x0 <= x1).then(|| {
            vec![
                Pt::new(x0, y0),
                Pt::new(x1, y0),
                Pt::new(x1, y1),
                Pt::new(x0, y1),
            ]
        })
    }
}

fn ccw(mut v: Vec<Pt>) -> Vec<Pt> {
    let a2: i128 = (0..v.len())
        .map(|i| {
            let (p, q) = (v[i], v[(i + 1) % v.len()]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    if a2 < 0 {
        v.reverse();
    }
    v
}

fn lib_package(name: &str, description: &str, height: Coord, b: &Board) -> LibPackage {
    let n = b.copper_count();
    let o = b.origin();
    let mut pins: Vec<LibPin> = b
        .pads()
        .iter()
        .filter_map(|p| {
            let (at, land, rot) = frame_pin(p, n, o, 0.0, false)?;
            Some(LibPin {
                name: p.name.clone(),
                at,
                land,
                rot,
                thru: p.hole.is_some(),
            })
        })
        .collect();
    // unnamed pins after the named ones, like RefEDA's ODB++ packages (oracle R20261103T2107: a connector's two
    // unnamed mounting pins follow pins 1–3)
    pins.sort_by(|a, b| {
        (a.name.is_empty().cmp(&b.name.is_empty()))
            .then_with(|| natural_cmp(&a.name, &b.name))
            .then(a.at.x.cmp(&b.at.x))
    });
    let body = b
        .bodies()
        .iter()
        .find(|x| x.outline.vertices.len() >= 3)
        .map(|x| {
            ccw(x
                .outline
                .flatten(crate::pads::ARC_TOL)
                .into_iter()
                .map(|q| pt(q - o))
                .collect())
        });
    let outline = body.or_else(|| {
        let mut bx = BoxAcc::default();
        let silk = Layer::Overlay(Side::Top);
        for t in b.tracks().iter().filter(|t| t.layer == silk) {
            let r = t.bbox();
            bx.add(pt(r.min - o), pt(r.max - o));
        }
        for a in b.arcs().iter().filter(|a| a.layer == silk) {
            let r = a.bbox();
            bx.add(pt(r.min - o), pt(r.max - o));
        }
        bx.pins(&pins);
        bx.rect()
    });
    LibPackage {
        name: name.to_string(),
        description: description.to_string(),
        height: nm(height),
        outline,
        pins,
    }
}

/// What differs between a placed component and its library footprint.
#[derive(Clone, Debug, PartialEq)]
pub enum FootprintDiff {
    /// `Component::footprint` is not in the library (empty names included).
    NotInLibrary,
    /// Library pin without a placed pad of that name.
    MissingPin(String),
    /// Placed pad without a library pin of that name.
    ExtraPin(String),
    /// Pin centre further than [`PIN_TOL`] from the library's (offset placed − library, nm, package frame).
    PinMoved { pin: String, dx: Nm, dy: Nm },
    /// Land shape / size / rotation differs.
    LandDiffers { pin: String },
    /// Plated-through / SMD differs.
    HoleDiffers { pin: String },
}

/// One finding of [`footprint_check`].
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintFinding {
    pub designator: String,
    pub footprint: String,
    pub diff: FootprintDiff,
}

/// Equal lands up to the land's symmetry and ±10 mdeg: circles / donuts at any angle; rectangles, ovals and rounded
/// rectangles repeat every 180°, and `w × h` at `r` equals `h × w` at `r + 90°` (so squares repeat every 90°, and a
/// land drawn with swapped sizes equals the same land drawn rotated); contours vertex-wise ≤ [`PIN_TOL`].
pub(crate) fn same_land(a: &StdEntry, ra: i32, b: &StdEntry, rb: i32) -> bool {
    let close = |x: i32, y: i32| {
        let d = (x - y).rem_euclid(180_000);
        d <= 10 || 180_000 - d <= 10
    };
    let near = |p: &Pt, q: &Pt| (p.x - q.x).abs() <= PIN_TOL && (p.y - q.y).abs() <= PIN_TOL;
    let swap = |e: &StdEntry| match e {
        StdEntry::RectCenter(w, h) => Some(StdEntry::RectCenter(*h, *w)),
        StdEntry::Oval(w, h) => Some(StdEntry::Oval(*h, *w)),
        StdEntry::RectRound(w, h, r) => Some(StdEntry::RectRound(*h, *w, *r)),
        _ => None,
    };
    match (a, b) {
        (StdEntry::Circle(x), StdEntry::Circle(y)) => x == y,
        (StdEntry::Donut(x, i), StdEntry::Donut(y, j)) => x == y && i == j,
        (StdEntry::Contour(x), StdEntry::Contour(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(c, d)| c.len() == d.len() && c.iter().zip(d).all(|(p, q)| near(p, q)))
        }
        _ => (a == b && close(ra, rb)) || (swap(a).as_ref() == Some(b) && close(ra + 90_000, rb)),
    }
}

/// Check every placed component of `board` against `lib`. Findings in component order (designators natural), pins
/// paired by name (duplicate names: nearest unused library pin).
pub fn footprint_check(board: &Board, lib: &FootprintLib) -> Vec<FootprintFinding> {
    let n = board.copper_count();
    let mut comps: Vec<_> = board.components().iter().collect();
    comps.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
    let mut out = Vec::new();
    for c in comps {
        let push = |out: &mut Vec<FootprintFinding>, diff| {
            out.push(FootprintFinding {
                designator: c.designator.clone(),
                footprint: c.footprint.clone(),
                diff,
            })
        };
        let Some(lp) = lib.get(&c.footprint) else {
            push(&mut out, FootprintDiff::NotInLibrary);
            continue;
        };
        let mut placed: Vec<(String, Pt, StdEntry, i32, bool)> = board
            .pads_of(c.id)
            .filter_map(|p| {
                let (at, e, r) =
                    frame_pin_lib(p, n, c.position, c.rotation, c.side == Side::Bottom)?;
                Some((p.name.clone(), at, e, r, p.hole.is_some()))
            })
            .collect();
        placed.sort_by(|a, b| natural_cmp(&a.0, &b.0).then(a.1.x.cmp(&b.1.x)));
        let mut used = vec![false; lp.pins.len()];
        for (name, at, e, r, thru) in &placed {
            let best = lp
                .pins
                .iter()
                .enumerate()
                .filter(|(i, q)| !used[*i] && q.name == *name)
                .min_by_key(|(_, q)| {
                    let (dx, dy) = ((q.at.x - at.x) as i128, (q.at.y - at.y) as i128);
                    dx * dx + dy * dy
                });
            let Some((i, q)) = best else {
                push(&mut out, FootprintDiff::ExtraPin(name.clone()));
                continue;
            };
            used[i] = true;
            let (dx, dy) = (at.x - q.at.x, at.y - q.at.y);
            if dx.abs() > PIN_TOL || dy.abs() > PIN_TOL {
                push(
                    &mut out,
                    FootprintDiff::PinMoved {
                        pin: name.clone(),
                        dx,
                        dy,
                    },
                );
            }
            if !same_land(e, *r, &q.land, q.rot) {
                push(&mut out, FootprintDiff::LandDiffers { pin: name.clone() });
            }
            if *thru != q.thru {
                push(&mut out, FootprintDiff::HoleDiffers { pin: name.clone() });
            }
        }
        for (i, q) in lp.pins.iter().enumerate() {
            if !used[i] {
                push(&mut out, FootprintDiff::MissingPin(q.name.clone()));
            }
        }
    }
    out
}

/// Findings as CSV (`Designator,Footprint,Finding,Pin,dx_mm,dy_mm`), one line per finding – a review report next to
/// the manufacturing set.
pub fn footprint_check_csv(findings: &[FootprintFinding]) -> Vec<u8> {
    let mut s = String::from("Designator,Footprint,Finding,Pin,dx_mm,dy_mm\r\n");
    let q = |v: &str| {
        if v.contains([',', '"', '\r', '\n']) {
            format!("\"{}\"", v.replace('"', "\"\""))
        } else {
            v.to_string()
        }
    };
    let mm = |v: Nm| format!("{:.6}", v as f64 / 1e6);
    for f in findings {
        let (kind, pin, dx, dy) = match &f.diff {
            FootprintDiff::NotInLibrary => ("not in library", "", String::new(), String::new()),
            FootprintDiff::MissingPin(p) => {
                ("missing pin", p.as_str(), String::new(), String::new())
            }
            FootprintDiff::ExtraPin(p) => ("extra pin", p.as_str(), String::new(), String::new()),
            FootprintDiff::PinMoved { pin, dx, dy } => {
                ("pin moved", pin.as_str(), mm(*dx), mm(*dy))
            }
            FootprintDiff::LandDiffers { pin } => {
                ("land differs", pin.as_str(), String::new(), String::new())
            }
            FootprintDiff::HoleDiffers { pin } => {
                ("hole differs", pin.as_str(), String::new(), String::new())
            }
        };
        s.push_str(&format!(
            "{},{},{},{},{},{}\r\n",
            q(&f.designator),
            q(&f.footprint),
            kind,
            q(pin),
            dx,
            dy
        ));
    }
    s.into_bytes()
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn land_symmetry() {
        let r = StdEntry::RectCenter(300, 1500);
        let rs = StdEntry::RectCenter(1500, 300);
        assert!(same_land(&r, 0, &r, 180_000));
        assert!(same_land(&r, 90_000, &rs, 0));
        assert!(same_land(&rs, 0, &r, 270_000));
        assert!(!same_land(&r, 0, &rs, 0));
        assert!(!same_land(&r, 0, &r, 90_000));
        assert!(same_land(&r, 45_000, &rs, 135_005));
        assert!(!same_land(&r, 45_000, &rs, 45_000));
        let q = StdEntry::RectRound(500, 500, 50);
        assert!(same_land(&q, 0, &q, 90_000));
        assert!(!same_land(&q, 0, &q, 45_000));
        let o = StdEntry::Oval(400, 900);
        assert!(same_land(&o, 0, &StdEntry::Oval(900, 400), 90_000));
        assert!(!same_land(&o, 0, &StdEntry::RectCenter(400, 900), 0));
        assert!(same_land(
            &StdEntry::Circle(5),
            0,
            &StdEntry::Circle(5),
            12_345
        ));
    }
}
