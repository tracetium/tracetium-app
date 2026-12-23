//! Deterministic synthetic test boards (no third-party data).

//!
//! Generators build an tr-model [`Board`] with [`BoardBuilder`] (rules: default clearance /
//! width / via style from the spec); the `World` variants import it with [`crate::model::import`].

use tr_model::{Board, BoardBuilder, Defaults, Layer, Range3, Rect};

use crate::geom::{Coord, Pt};
use crate::item::{net_of, Item, Shape};
use crate::model::import;
use crate::world::World;

/// One millimetre in tr-model units.
pub const MM: Coord = tr_model::units::UNITS_PER_MM;

fn builder(
    w: Coord,
    h: Coord,
    clearance: Coord,
    width: Coord,
    via_diameter: Coord,
) -> BoardBuilder {
    let mut b = Board::builder(2, tr_model::mm(1.6));
    // 1 mm free margin around the generated copper (the outline is an obstacle)
    b.outline_rect(Rect::new(Pt::new(-MM, -MM), Pt::new(w + MM, h + MM)));
    b.defaults(Defaults {
        clearance,
        width: Range3::fixed(width),
        via_diameter,
        via_hole: via_diameter / 2,
    });
    b
}

/// SplitMix64: tiny, deterministic, dependency-free PRNG.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [lo, hi).
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        assert!(hi > lo);
        lo + (self.next_u64() % (hi - lo) as u64) as i64
    }
    pub fn chance(&mut self, p_percent: u64) -> bool {
        self.next_u64() % 100 < p_percent
    }
}

#[derive(Clone, Debug)]
pub struct DenseBoardSpec {
    pub seed: u64,
    pub size: Coord,
    /// Track pitch (centre to centre).
    pub pitch: Coord,
    pub width: Coord,
    pub clearance: Coord,
    pub via_diameter: Coord,
    /// Percentage of grid lines that carry broken (multi-segment) tracks.
    pub fill_percent: u64,
    /// Number of vias sprinkled into free channels.
    pub vias: usize,
    /// Number of locked rectangular SMD pads (random size, rotation in 15° steps, layer 0 or 1)
    /// placed where clear – exercises the exact convex pad obstacles.
    pub pads: usize,
    /// Number of rounded corners (track – 90° arc – track, radius 0.5–2 mm, random quadrant
    /// and layer) placed where clear – exercises shoving and re-rounding imported arcs.
    pub arcs: usize,
    /// Number of T / Y junctions (three tracks of one net meeting at a point, octilinear
    /// directions, branch length 1–5 mm, random layer) placed where clear – gives the shove's
    /// junction re-tidy something to do on oracle boards.
    pub junctions: usize,
}

impl Default for DenseBoardSpec {
    fn default() -> Self {
        DenseBoardSpec {
            seed: 1,
            size: 40 * MM,
            pitch: MM * 4 / 5,
            width: MM / 5,
            clearance: MM / 8,
            via_diameter: MM * 3 / 5,
            fill_percent: 60,
            vias: 200,
            pads: 0,
            arcs: 0,
            junctions: 0,
        }
    }
}

/// Dense 2-layer board: horizontal tracks on layer 0, vertical tracks on layer 1,
/// every track a different net, broken into random pieces with gaps; vias placed
/// between grid lines where they are clear. Fully deterministic per seed.
pub fn dense_two_layer(spec: &DenseBoardSpec) -> World {
    import(&dense_two_layer_board(spec))
}

/// [`dense_two_layer`] as an tr-model board.
pub fn dense_two_layer_board(spec: &DenseBoardSpec) -> Board {
    let mut rng = Rng::new(spec.seed);
    let mut b = builder(
        spec.size,
        spec.size,
        spec.clearance,
        spec.width,
        spec.via_diameter,
    );
    // scratch world for the via clearance check while generating
    let mut w = World::new(MM);
    let mut k = 0u32;
    let lines = spec.size / spec.pitch;
    for layer in 0..2u8 {
        for i in 1..lines {
            if !rng.chance(spec.fill_percent) {
                continue;
            }
            let c = i * spec.pitch;
            let mut pos = rng.range(0, 4 * spec.pitch);
            while pos < spec.size - 2 * spec.pitch {
                let len = rng.range(2 * spec.pitch, 20 * spec.pitch);
                let end = (pos + len).min(spec.size);
                let (p0, p1) = if layer == 0 {
                    (Pt::new(pos, c), Pt::new(end, c))
                } else {
                    (Pt::new(c, pos), Pt::new(c, end))
                };
                k += 1;
                let net = b.net(&format!("N{k}"));
                b.add_track(Layer::Copper(layer), p0, p1, spec.width, Some(net));
                w.insert(Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a: p0,
                        b: p1,
                        width: spec.width,
                        layer,
                    },
                    locked: false,
                });
                pos = end + rng.range(spec.pitch, 6 * spec.pitch);
            }
        }
    }
    let cp = crate::item::ConstClearance(spec.clearance);
    let mut placed = 0;
    let mut tries = 0;
    while placed < spec.vias && tries < spec.vias * 50 {
        tries += 1;
        let p = Pt::new(
            rng.range(1, lines) * spec.pitch + spec.pitch / 2,
            rng.range(1, lines) * spec.pitch + spec.pitch / 2,
        );
        let v = Item {
            id: 0,
            net: net_of(None),
            shape: Shape::Via {
                p,
                diameter: spec.via_diameter,
                layers: (0, 1),
            },
            locked: false,
        };
        if w.is_clear(&v, &cp) {
            w.insert(v);
            k += 1;
            let net = b.net(&format!("N{k}"));
            b.add_via(p, spec.via_diameter, spec.via_diameter / 2, Some(net));
            placed += 1;
        }
    }
    let (mut placed, mut tries) = (0, 0);
    while placed < spec.pads && tries < spec.pads * 50 {
        tries += 1;
        let p = Pt::new(
            rng.range(2 * spec.pitch, spec.size - 2 * spec.pitch),
            rng.range(2 * spec.pitch, spec.size - 2 * spec.pitch),
        );
        let (sx, sy) = (
            rng.range(spec.width, spec.pitch),
            rng.range(spec.width, 2 * spec.pitch),
        );
        let rot = 15.0 * rng.range(0, 24) as f64;
        let layer = rng.range(0, 2) as u8;
        // clearance probe: the enclosing circle of the pad
        let probe = Item {
            id: 0,
            net: net_of(None),
            shape: Shape::Via {
                p,
                diameter: ((sx * sx + sy * sy) as f64).sqrt().ceil() as Coord,
                layers: (layer, layer),
            },
            locked: true,
        };
        if w.is_clear(&probe, &cp) {
            w.insert(probe);
            k += 1;
            let net = b.net(&format!("N{k}"));
            let id = b.add_smd_pad(
                None,
                "1",
                p,
                Layer::Copper(layer),
                tr_model::PadShape::rect(sx, sy),
                Some(net),
            );
            b.pad_mut(id).unwrap().rotation = rot;
            placed += 1;
        }
    }
    let tol = crate::model::arc_tolerance();
    let (mut placed, mut tries) = (0, 0);
    while placed < spec.arcs && tries < spec.arcs * 50 {
        tries += 1;
        let c = Pt::new(
            rng.range(3 * MM, spec.size - 3 * MM),
            rng.range(3 * MM, spec.size - 3 * MM),
        );
        let r = rng.range(MM / 2, 2 * MM);
        let q = rng.range(0, 4);
        let layer = rng.range(0, 2) as u8;
        let (l1, l2) = (rng.range(MM, 6 * MM), rng.range(MM, 6 * MM));
        // unit vectors of the quadrant: start angle 90°·q, CCW
        let (cs, ss) = [(1, 0), (0, 1), (-1, 0), (0, -1)][q as usize];
        let (ce, se) = (-ss, cs);
        let ps = Pt::new(c.x + r * cs, c.y + r * ss);
        let pe = Pt::new(c.x + r * ce, c.y + r * se);
        let a = Pt::new(ps.x + l1 * ss, ps.y - l1 * cs);
        let e = Pt::new(pe.x - l2 * se, pe.y + l2 * ce);
        if [a, e]
            .iter()
            .any(|p| p.x < MM || p.y < MM || p.x > spec.size - MM || p.y > spec.size - MM)
        {
            continue;
        }
        let mut pts = vec![ps];
        pts.extend(tr_model::shape::arc_points(c, ps, pe, true, tol));
        pts.push(pe);
        let seg = |p0: Pt, p1: Pt, width: Coord| Item {
            id: 0,
            net: net_of(None),
            shape: Shape::Track {
                a: p0,
                b: p1,
                width,
                layer,
            },
            locked: false,
        };
        let mut items = vec![seg(a, ps, spec.width), seg(pe, e, spec.width)];
        items.extend(
            pts.windows(2)
                .map(|w| seg(w[0], w[1], spec.width + 2 * tol)),
        );
        if items.iter().all(|it| w.is_clear(it, &cp)) {
            for it in items {
                w.insert(it);
            }
            k += 1;
            let net = b.net(&format!("N{k}"));
            let l = Layer::Copper(layer);
            b.add_track(l, a, ps, spec.width, Some(net));
            let s0 = 90.0 * q as f64;
            b.add_arc(l, c, r, s0, s0 + 90.0, spec.width, Some(net));
            b.add_track(l, pe, e, spec.width, Some(net));
            placed += 1;
        }
    }
    let (mut placed, mut tries) = (0, 0);
    while placed < spec.junctions && tries < spec.junctions * 50 {
        tries += 1;
        let c = Pt::new(
            rng.range(2 * MM, spec.size - 2 * MM),
            rng.range(2 * MM, spec.size - 2 * MM),
        );
        let layer = rng.range(0, 2) as u8;
        // three distinct octilinear directions
        let mut dirs: Vec<i64> = Vec::new();
        while dirs.len() < 3 {
            let d = rng.range(0, 8);
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        let ends: Vec<Pt> = dirs
            .iter()
            .map(|&d| {
                let (dx, dy) = [
                    (1, 0),
                    (1, 1),
                    (0, 1),
                    (-1, 1),
                    (-1, 0),
                    (-1, -1),
                    (0, -1),
                    (1, -1),
                ][d as usize];
                let l = rng.range(MM, 5 * MM);
                let l = if dx != 0 && dy != 0 {
                    l * 7071 / 10000
                } else {
                    l
                };
                Pt::new(c.x + dx * l, c.y + dy * l)
            })
            .collect();
        if ends
            .iter()
            .any(|p| p.x < MM || p.y < MM || p.x > spec.size - MM || p.y > spec.size - MM)
        {
            continue;
        }
        let items: Vec<Item> = ends
            .iter()
            .map(|&e| Item {
                id: 0,
                net: net_of(None),
                shape: Shape::Track {
                    a: c,
                    b: e,
                    width: spec.width,
                    layer,
                },
                locked: false,
            })
            .collect();
        if items.iter().all(|it| w.is_clear(it, &cp)) {
            for it in items {
                w.insert(it);
            }
            k += 1;
            let net = b.net(&format!("N{k}"));
            for e in ends {
                b.add_track(Layer::Copper(layer), c, e, spec.width, Some(net));
            }
            placed += 1;
        }
    }
    b.build()
}

#[derive(Clone, Debug)]
pub struct BusBoardSpec {
    pub tracks: usize,
    pub width: Coord,
    pub clearance: Coord,
    /// Extra spacing on top of width + clearance.
    pub slack: Coord,
    pub x0: Coord,
    pub x1: Coord,
    /// y of the top bus track; the bus grows downwards.
    pub y_top: Coord,
    /// Pitch of the crossing layer-1 tracks (0 = none).
    pub cross_pitch: Coord,
}

impl Default for BusBoardSpec {
    fn default() -> Self {
        BusBoardSpec {
            tracks: 50,
            width: MM / 5,
            clearance: MM / 8,
            slack: MM / 20,
            x0: 2 * MM,
            x1: 58 * MM,
            y_top: 50 * MM,
            cross_pitch: MM * 4 / 5,
        }
    }
}

impl BusBoardSpec {
    pub fn pitch(&self) -> Coord {
        self.width + self.clearance + self.slack
    }
}

/// Dense 2-layer shove board: a bus of `tracks` parallel horizontal tracks on layer 0 (each
/// track one net, made of three collinear segments so chains have to be assembled), free space
/// below the bus, and a full field of vertical layer-1 tracks crossing it (density for the
/// spatial queries; they do not interact with layer-0 shoving).
pub fn bus_board(spec: &BusBoardSpec) -> World {
    import(&bus_board_model(spec))
}

/// [`bus_board`] as an tr-model board. Bus nets are `B0..`, crossers `X0..`.
pub fn bus_board_model(spec: &BusBoardSpec) -> Board {
    let mut b = builder(
        spec.x1 + 2 * MM,
        spec.y_top + 6 * MM,
        spec.clearance,
        spec.width,
        MM / 2,
    );
    let p = spec.pitch();
    for i in 0..spec.tracks as Coord {
        let net = b.net(&format!("B{i}"));
        let y = spec.y_top - i * p;
        let xs = [
            spec.x0,
            spec.x0 + (spec.x1 - spec.x0) / 3,
            spec.x0 + 2 * (spec.x1 - spec.x0) / 3,
            spec.x1,
        ];
        for k in 0..3 {
            b.add_track(
                Layer::Copper(0),
                Pt::new(xs[k], y),
                Pt::new(xs[k + 1], y),
                spec.width,
                Some(net),
            );
        }
    }
    if spec.cross_pitch > 0 {
        let mut x = spec.x0;
        let mut k = 0;
        while x <= spec.x1 {
            let net = b.net(&format!("X{k}"));
            b.add_track(
                Layer::Copper(1),
                Pt::new(x, 0),
                Pt::new(x, spec.y_top + 5 * MM),
                spec.width,
                Some(net),
            );
            k += 1;
            x += spec.cross_pitch;
        }
    }
    b.build()
}
