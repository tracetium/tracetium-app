//! Deterministic synthetic boards (tr-model `Board`s) for tests and budgets.
//! Only generated data – no third-party design files.

use crate::board::GeomBoard;
use crate::shape::*;
use tr_model::{Board, Hole, Layer, NetId, PadShape, PadShapeKind, Point, Rect, Side};

/// Small deterministic PRNG (xorshift64*), no external dependency.
#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % ((hi - lo) as u64 + 1)) as i64
    }
    pub fn chance(&mut self, p: f64) -> bool {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

#[derive(Clone, Debug)]
pub struct GenSpec {
    pub n_layers: u8,
    pub size: Coord,
    pub pads: usize,
    pub tracks: usize,
    pub vias: usize,
    pub nets: u32,
    pub seed: u64,
}

impl GenSpec {
    /// The budget board from the lane goal: 4 layers, 100 × 100 mm,
    /// 2 000 pads, 10 000 track segments, 500 vias.
    pub fn budget() -> Self {
        Self {
            n_layers: 4,
            size: 100 * MM,
            pads: 2000,
            tracks: 10_000,
            vias: 500,
            nets: 400,
            seed: 0xE5E1,
        }
    }
}

/// A generated board with its ground net.
pub struct Synth {
    pub board: Board,
    pub gnd: NetId,
}

impl Synth {
    pub fn geom(&self) -> GeomBoard {
        crate::model::from_model(&self.board)
    }
}

/// Synthetic board: pads in 10-pad component clusters (SMD rect / rounded /
/// chamfered on the outer layers, 20 % through-hole round / octagon), through
/// vias, tracks as short Manhattan / 45° walks from pads and vias. ~15 % of
/// pads and vias are GND. Net names "GND", "N2" …
pub fn generate(spec: &GenSpec) -> Synth {
    let mut r = Rng::new(spec.seed);
    let mut b = Board::builder(spec.n_layers, MM * 16 / 10);
    b.outline_rect(Rect::new(
        Point::new(0, 0),
        Point::new(spec.size, spec.size),
    ));
    let gnd = b.net("GND");
    let nets: Vec<NetId> = std::iter::once(gnd)
        .chain((2..=spec.nets).map(|k| b.net(&format!("N{k}"))))
        .collect();
    let margin = 3 * MM;
    let lo = margin;
    let hi = spec.size - margin;
    let top = 0u8;
    let bot = spec.n_layers - 1;
    // (position, net, copper layers: None = all)
    let mut anchors: Vec<(Pt, NetId, Option<u8>)> = Vec::new();
    let pick_net = |r: &mut Rng| {
        if r.chance(0.15) {
            gnd
        } else {
            nets[r.range(1, nets.len() as i64 - 1) as usize]
        }
    };
    let mut n_pads = 0;
    let mut comp = 0;
    while n_pads < spec.pads {
        let c = Pt::new(r.range(lo, hi - 8 * MM), r.range(lo, hi - 4 * MM));
        let tht = r.chance(0.2);
        let layer = if r.chance(0.7) { top } else { bot };
        let pitch = if tht { 2540 * UM } else { 1270 * UM };
        let vertical = r.chance(0.5);
        comp += 1;
        let side = if layer == top || tht {
            Side::Top
        } else {
            Side::Bottom
        };
        let cid = b.add_component(
            &format!("U{comp}"),
            "SYNTH",
            c,
            if vertical { 90.0 } else { 0.0 },
            side,
        );
        for k in 0..10 {
            if n_pads >= spec.pads {
                break;
            }
            let (i, row) = ((k % 5) as i64, (k / 5) as i64);
            let (dx, dy) = (i * pitch, row * 3 * pitch);
            let p = if vertical {
                Pt::new(c.x + dy, c.y + dx)
            } else {
                Pt::new(c.x + dx, c.y + dy)
            };
            let net = pick_net(&mut r);
            let name = format!("{}", k + 1);
            if tht {
                let kind = if r.chance(0.5) {
                    PadShapeKind::Round
                } else {
                    PadShapeKind::Octagon
                };
                let shape = PadShape::Simple {
                    kind,
                    size_x: 1600 * UM,
                    size_y: 1600 * UM,
                    offset: Point::new(0, 0),
                };
                b.add_th_pad(
                    Some(cid),
                    &name,
                    p,
                    shape,
                    Hole::round(900 * UM, true),
                    Some(net),
                );
                anchors.push((p, net, None));
            } else {
                let kind = match r.range(0, 2) {
                    0 => PadShapeKind::Rect,
                    1 => PadShapeKind::RoundedRect { radius_pct: 33 },
                    _ => PadShapeKind::Chamfered {
                        chamfer_pct: 27,
                        corners: 0xF,
                    },
                };
                let shape = PadShape::Simple {
                    kind,
                    size_x: 600 * UM,
                    size_y: 1200 * UM,
                    offset: Point::new(0, 0),
                };
                let id = b.add_smd_pad(Some(cid), &name, p, Layer::Copper(layer), shape, Some(net));
                if vertical {
                    b.pad_mut(id).unwrap().rotation = 90.0;
                }
                anchors.push((p, net, Some(layer)));
            }
            n_pads += 1;
        }
    }
    for _ in 0..spec.vias {
        let p = Pt::new(r.range(lo, hi), r.range(lo, hi));
        let net = pick_net(&mut r);
        b.add_via(p, 600 * UM, 300 * UM, Some(net));
        anchors.push((p, net, None));
    }
    let dirs: [(i64, i64); 8] = [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
        (1, -1),
    ];
    let mut made = 0;
    while made < spec.tracks {
        let (start, net, lm) = anchors[r.range(0, anchors.len() as i64 - 1) as usize];
        let layer = match lm {
            Some(l) => l,
            None => r.range(0, spec.n_layers as i64 - 1) as u8,
        };
        let w = [150, 200, 250, 300][r.range(0, 3) as usize] * UM;
        let mut p = start;
        let mut d = r.range(0, 7) as usize;
        for _ in 0..5 {
            if made >= spec.tracks {
                break;
            }
            let len = r.range(MM, 4 * MM);
            let (ux, uy) = dirs[d];
            let l = if ux != 0 && uy != 0 {
                (len as f64 / std::f64::consts::SQRT_2) as i64
            } else {
                len
            };
            let q = Pt::new((p.x + ux * l).clamp(lo, hi), (p.y + uy * l).clamp(lo, hi));
            if q != p {
                b.add_track(Layer::Copper(layer), p, q, w, Some(net));
                made += 1;
                p = q;
            }
            d = (d + [0, 1, 7][r.range(0, 2) as usize]) % 8;
        }
    }
    Synth {
        board: b.build(),
        gnd,
    }
}

/// Add `n` random arc tracks (radius 0.5–4 mm, sweep 20–300°, width
/// 0.15–0.3 mm, random layer and net incl. GND) to a generated board. Uses
/// its own RNG stream, so the base board stays as generated.
pub fn with_arcs(s: Synth, n: usize, seed: u64) -> Synth {
    let mut r = Rng::new(seed ^ 0xA5C5);
    let mut b = tr_model::BoardBuilder::from_board(s.board);
    let nets: Vec<NetId> = b.board().nets().iter().map(|x| x.id).collect();
    let size = b.board().bbox().max.x;
    let layers = b.board().copper_count();
    for _ in 0..n {
        let c = Pt::new(
            r.range(6 * MM, size - 6 * MM),
            r.range(6 * MM, size - 6 * MM),
        );
        let radius = r.range(500 * UM, 4 * MM);
        let a0 = r.range(0, 359) as f64;
        let sweep = r.range(20, 300) as f64;
        let w = [150, 200, 250, 300][r.range(0, 3) as usize] * UM;
        let net = if r.chance(0.2) {
            s.gnd
        } else {
            nets[r.range(0, nets.len() as i64 - 1) as usize]
        };
        let layer = r.range(0, layers as i64 - 1) as u8;
        b.add_arc(
            Layer::Copper(layer),
            c,
            radius,
            a0,
            (a0 + sweep) % 360.0,
            w,
            Some(net),
        );
    }
    Synth {
        board: b.build(),
        gnd: s.gnd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generator_counts_and_determinism() {
        let s = generate(&GenSpec::budget());
        assert_eq!(s.board.pads().len(), 2000);
        assert_eq!(s.board.vias().len(), 500);
        assert_eq!(s.board.tracks().len(), 10_000);
        let s2 = generate(&GenSpec::budget());
        assert_eq!(s.board, s2.board);
        let g = s.geom();
        assert_eq!(g.len(), 12_500);
    }
}
