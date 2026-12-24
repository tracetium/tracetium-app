//! What lies under the pointer on a board, asked on every pointer move (QUEUE Q-495): the copper drawn there with its
//! net, and the component. A click has its own rules ([`crate::board_pick`]); here only copper that is really drawn
//! counts – the gap inside a pour belongs to no net – and nothing is flattened again while the board stays the same.

use crate::board::{add_mesh, pad_outline, shape_pts, BoardScene};
use crate::board_pick::{component_boxes, region_class, seg_dist2};
use crate::view::View;
use crate::viewcfg::ObjClass;
use egui::{Color32, Painter};
use tr_model::units::Coord;
use tr_model::{Board, ComponentId, Layer, NetId, ObjectId, PadStack, Point, Rect, RegionKind};

/// A copper object under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copper {
    pub id: ObjectId,
    pub net: Option<NetId>,
    pub component: Option<ComponentId>,
}

/// One piece of flattened copper: a part of a pour, or a region.
struct Piece {
    copper: Copper,
    layer: Layer,
    class: ObjClass,
    bbox: Rect,
    outer: Vec<[f64; 2]>,
    holes: Vec<Vec<[f64; 2]>>,
}

/// The slow part of the answer, made once per state of the board.
pub struct HoverIndex {
    pieces: Vec<Piece>,
    components: Vec<(ComponentId, Rect)>,
}

/// Order of the candidates, the smallest wins: under the pointer before merely within reach, the active layer (pads and
/// vias reach through all of them) before the layers from the top, then the object kind, then the distance.
type Rank = (bool, u8, u8, i64);

struct Best(Option<(Rank, Copper)>);

impl Best {
    fn offer(&mut self, edge: f64, layer: u8, kind: u8, copper: Copper) {
        let edge = edge.max(0.0) as i64;
        let rank = (edge > 0, layer, kind, edge);
        if self.0.is_none_or(|(r, _)| rank < r) {
            self.0 = Some((rank, copper));
        }
    }
}

fn ring_box(ring: &[[f64; 2]]) -> Rect {
    let mut r = Rect::EMPTY;
    for q in ring {
        r.include(Point::new(q[0] as Coord, q[1] as Coord));
    }
    r
}

fn in_ring(p: Point, ring: &[[f64; 2]]) -> bool {
    let (px, py) = (p.x as f64, p.y as f64);
    let mut inside = false;
    let mut b = match ring.last() {
        Some(q) => *q,
        None => return false,
    };
    for &a in ring {
        if (a[1] > py) != (b[1] > py) && px < a[0] + (py - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
        b = a;
    }
    inside
}

/// Distance of `p` from the edge of a ring, 0 inside.
fn ring_distance(p: Point, ring: &[[f64; 2]]) -> f64 {
    if in_ring(p, ring) {
        return 0.0;
    }
    let at = |q: [f64; 2]| Point::new(q[0] as Coord, q[1] as Coord);
    (0..ring.len())
        .map(|i| seg_dist2(p, at(ring[i]), at(ring[(i + 1) % ring.len()])))
        .fold(f64::INFINITY, f64::min)
        .sqrt()
}

impl HoverIndex {
    pub fn new(board: &Board) -> HoverIndex {
        let piece = |copper: Copper, layer: Layer, class: ObjClass, s: &tr_model::Shape| {
            let (outer, holes) = shape_pts(s);
            Piece {
                copper,
                layer,
                class,
                bbox: ring_box(&outer),
                outer,
                holes,
            }
        };
        let regions = board
            .regions()
            .iter()
            .filter(|r| r.kind == RegionKind::Copper)
            .map(|r| {
                let copper = Copper {
                    id: r.id.into(),
                    net: r.net,
                    component: r.component,
                };
                piece(copper, r.layer, region_class(r), &r.shape)
            });
        let pours = board.polygons().iter().flat_map(|g| {
            let copper = Copper {
                id: g.id.into(),
                net: g.net,
                component: None,
            };
            g.fill
                .iter()
                .flatten()
                .map(move |s| piece(copper, g.layer, ObjClass::Polygons, s))
        });
        HoverIndex {
            pieces: regions.chain(pours).collect(),
            components: component_boxes(board),
        }
    }

    /// The copper drawn at `p`, or within `tol` of it, on the visible layers.
    pub fn copper_at(
        &self,
        board: &Board,
        p: Point,
        tol: Coord,
        visible: &dyn Fn(Layer) -> bool,
        current: Option<Layer>,
    ) -> Option<Copper> {
        let style = crate::viewcfg::current();
        let shown = |k: ObjClass| style.shown(k);
        // copper only: None for every other layer and for a hidden one
        let place = |l: Layer| match l {
            _ if !visible(l) => None,
            Layer::MultiLayer => Some(0),
            Layer::Copper(_) if current == Some(l) => Some(0),
            Layer::Copper(i) => Some(i.saturating_add(1)),
            _ => None,
        };
        let reach = tol as f64;
        let mut best = Best(None);
        if shown(ObjClass::Pads) {
            for pd in board
                .pads()
                .iter()
                .filter(|x| x.bbox().inflate(tol).contains(p))
            {
                let (layer, shape) = match &pd.stack {
                    PadStack::Smd { layer, shape } => (*layer, shape),
                    PadStack::Through { top, .. } => (Layer::MultiLayer, top),
                };
                let Some(at) = place(layer) else { continue };
                let d = ring_distance(p, &pad_outline(shape, pd.position, pd.rotation));
                if d <= reach {
                    let copper = Copper {
                        id: pd.id.into(),
                        net: pd.net,
                        component: pd.component,
                    };
                    best.offer(d, at, 0, copper);
                }
            }
        }
        if let (true, Some(at)) = (shown(ObjClass::Vias), place(Layer::MultiLayer)) {
            for v in board.vias().iter() {
                let d = (p - v.position).len() - v.diameter as f64 / 2.0;
                if d <= reach {
                    let copper = Copper {
                        id: v.id.into(),
                        net: v.net,
                        component: v.component,
                    };
                    best.offer(d, at, 1, copper);
                }
            }
        }
        if shown(ObjClass::Tracks) {
            for t in board.tracks().iter() {
                let Some(at) = place(t.layer) else { continue };
                let half = t.width as f64 / 2.0;
                let d2 = seg_dist2(p, t.start, t.end);
                if d2 <= (half + reach) * (half + reach) {
                    let copper = Copper {
                        id: t.id.into(),
                        net: t.net,
                        component: t.component,
                    };
                    best.offer(d2.sqrt() - half, at, 2, copper);
                }
            }
        }
        if shown(ObjClass::Arcs) {
            for a in board
                .arcs()
                .iter()
                .filter(|a| a.bbox().inflate(tol).contains(p))
            {
                let Some(at) = place(a.layer) else { continue };
                let d = arc_distance(p, a) - a.width as f64 / 2.0;
                if d <= reach {
                    let copper = Copper {
                        id: a.id.into(),
                        net: a.net,
                        component: a.component,
                    };
                    best.offer(d, at, 3, copper);
                }
            }
        }
        if shown(ObjClass::Fills) {
            for f in board.fills().iter() {
                let Some(at) = place(f.layer) else { continue };
                if !crate::board_pick::fill_box(f).inflate(tol).contains(p) {
                    continue;
                }
                let ring: Vec<[f64; 2]> = (f.contour().vertices.iter())
                    .map(|v| [v.p.x as f64, v.p.y as f64])
                    .collect();
                let d = ring_distance(p, &ring);
                if d <= reach {
                    let copper = Copper {
                        id: f.id.into(),
                        net: f.net,
                        component: f.component,
                    };
                    best.offer(d, at, 4, copper);
                }
            }
        }
        // the gaps of a pour are narrow: a pour counts only where its copper is, without the reach
        for s in self.pieces.iter().filter(|s| s.bbox.contains(p)) {
            let Some(at) = place(s.layer).filter(|_| shown(s.class)) else {
                continue;
            };
            if in_ring(p, &s.outer) && !s.holes.iter().any(|h| in_ring(p, h)) {
                best.offer(0.0, at, 5, s.copper);
            }
        }
        best.0.map(|(_, c)| c)
    }

    /// The copper of `net` to be drawn over the board. A large pour takes seconds to cut into triangles, so its copper
    /// comes from `whole`, the scene of the same board ([`crate::board::build_scene`]) that is on the screen already.
    pub fn net_scene(&self, board: &Board, whole: &BoardScene, net: NetId) -> BoardScene {
        let mut out = crate::board::build_net_scene_unpoured(board, net);
        let pours = |lm: &&crate::board::LayerMesh| lm.kind == Some(ObjClass::Polygons);
        for lm in whole.layers.iter().filter(pours) {
            // the shapes of the mesh, in the order it was made: a ring without an area has none
            let keep: Vec<bool> = (self.pieces.iter())
                .filter(|s| s.class == ObjClass::Polygons && s.layer == lm.layer)
                .filter(|s| s.outer.len() >= 3)
                .map(|s| s.copper.net == Some(net))
                .collect();
            out.layers
                .extend(crate::board_cull::part_of_mesh(lm, &keep));
        }
        out
    }

    /// The component whose box `p` is in, the smallest first (as a click takes it).
    pub fn component_at(&self, p: Point) -> Option<ComponentId> {
        self.components
            .iter()
            .filter(|(_, r)| r.contains(p))
            .min_by_key(|(_, r)| i128::from(r.width()) * i128::from(r.height()))
            .map(|(c, _)| *c)
    }
}

/// Distance of `p` from the middle line of an arc.
fn arc_distance(p: Point, a: &tr_model::Arc) -> f64 {
    let v = p - a.center;
    let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
    let at = (v.y as f64).atan2(v.x as f64).to_degrees();
    if sweep == 0.0 || (at - a.start_angle).rem_euclid(360.0) <= sweep {
        return (v.len() - a.radius as f64).abs();
    }
    let end = |deg: f64| (p - a.point_at(deg)).len();
    end(a.start_angle).min(end(a.end_angle))
}

/// Share of the tint in the colour of the copper: every layer keeps its own.
const TINT: f32 = 0.3;

/// Lay a little of `color` over the copper of a partial scene ([`crate::board::build_net_scene`]) on the visible
/// layers; the holes stay as they are.
pub fn paint_tint(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    color: Color32,
) {
    let style = crate::viewcfg::current();
    let color = color.gamma_multiply(TINT);
    for lm in &scene.layers {
        let copper = matches!(lm.layer, Layer::Copper(_) | Layer::MultiLayer);
        if copper && visible(lm.layer) && lm.kind.is_none_or(|k| style.shown(k)) {
            add_mesh(painter, view, lm, color);
        }
    }
    if !scene.holes.idx.is_empty() && visible(Layer::MultiLayer) {
        let col = crate::viewcfg::system_or(crate::viewcfg::SysColor::Holes, scene.holes.color);
        add_mesh(painter, view, &scene.holes, col);
    }
}
