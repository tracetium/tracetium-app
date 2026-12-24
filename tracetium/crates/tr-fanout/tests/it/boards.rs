//! Synthetic parts and boards.
use tr_model::{
    Board, BoardBuilder, ComponentId, Coord, Layer, PadShape, PadStack, Point, Range3, Rect,
    RuleKind, Scope, Side,
};

pub fn um(v: f64) -> Coord {
    (v * tr_model::units::UNITS_PER_UM as f64).round() as Coord
}
pub fn at(x_mm: f64, y_mm: f64) -> Point {
    Point::mm(x_mm, y_mm)
}

pub struct Rules {
    pub gap: f64,
    pub width: (f64, f64),
    pub via: (f64, f64),
    pub hole: (f64, f64),
}

/// 0.127 mm rules of a usual board; vias 0.45 / 0.2 mm, at least 0.4 / 0.2 mm.
pub const FINE: Rules = Rules {
    gap: 127.0,
    width: (100.0, 200.0),
    via: (400.0, 450.0),
    hole: (200.0, 200.0),
};

/// An empty board of 40 × 40 mm with four copper layers and one rule of every type new copper can break.
pub fn board(r: &Rules) -> BoardBuilder {
    let mut b = BoardBuilder::new(4, um(1600.0));
    b.outline_rect(Rect::new(at(0.0, 0.0), at(40.0, 40.0)));
    let range = |(min, preferred): (f64, f64)| Range3 {
        min: um(min),
        preferred: um(preferred),
        max: um(3000.0),
    };
    let kinds = [
        ("Clearance", RuleKind::Clearance { gap: um(r.gap) }),
        ("ShortCircuit", RuleKind::ShortCircuit { allowed: false }),
        (
            "Width",
            RuleKind::Width {
                width: range(r.width),
            },
        ),
        (
            "RoutingVias",
            RuleKind::ViaStyle {
                diameter: range(r.via),
                hole: range(r.hole),
            },
        ),
        (
            "HoleToHole",
            RuleKind::HoleToHoleClearance { gap: um(254.0) },
        ),
        (
            "Outline",
            RuleKind::BoardOutlineClearance { gap: um(300.0) },
        ),
        ("Annular", RuleKind::MinAnnularRing { ring: um(75.0) }),
        ("Sliver", RuleKind::MinSolderMaskSliver { width: um(50.0) }),
        ("Antennae", RuleKind::NetAntennae { tolerance: 0 }),
    ];
    for (name, k) in kinds {
        b.add_rule(name, 1, Scope::All, Scope::All, k);
    }
    b
}

/// Puts pads given in the part's own frame (mm) on the board.
pub struct Placer {
    pub id: ComponentId,
    pub pos: Point,
    pub deg: f64,
    pub side: Side,
}

impl Placer {
    pub fn new(b: &mut BoardBuilder, name: &str, pos: Point, deg: f64, side: Side) -> Placer {
        let id = b.add_component(name, "TEST", pos, deg, side);
        Placer { id, pos, deg, side }
    }
    pub fn pad(
        &self,
        b: &mut BoardBuilder,
        name: &str,
        x: f64,
        y: f64,
        size: (f64, f64),
        net: Option<&str>,
    ) -> tr_model::PadId {
        let net = net.map(|n| b.net(n));
        let p = (self.pos + at(x, y)).rotated(self.pos, self.deg);
        let layer = match self.side {
            Side::Top => Layer::Copper(0),
            Side::Bottom => Layer::Copper(3),
        };
        let shape = PadShape::rect(um(size.0 * 1000.0), um(size.1 * 1000.0));
        let id = b.add_smd_pad(Some(self.id), name, p, layer, shape, net);
        b.pad_mut(id).unwrap().rotation = self.deg;
        id
    }
}

/// QFN-32, 5 × 5 mm, 0.5 mm pitch, pads 0.25 × 0.8 mm, a bare middle pad on GND.
pub fn qfn(b: &mut BoardBuilder, name: &str, pos: Point, deg: f64, side: Side) -> ComponentId {
    let c = Placer::new(b, name, pos, deg, side);
    let mut n = 0;
    for (side, turn) in [(0, 180.0f64), (1, 270.0), (2, 0.0), (3, 90.0)] {
        for i in 0..8 {
            n += 1;
            let along = -1.75 + 0.5 * i as f64;
            let (x, y) = match side {
                0 => (-2.4, -along),
                1 => (along, -2.4),
                2 => (2.4, along),
                _ => (-along, 2.4),
            };
            let size = if turn as i32 % 180 == 0 {
                (0.8, 0.25)
            } else {
                (0.25, 0.8)
            };
            c.pad(b, &n.to_string(), x, y, size, Some(&format!("{name}_{n}")));
        }
    }
    c.pad(b, "33", 0.0, 0.0, (3.2, 3.2), Some("GND"));
    c.id
}

/// Balls in a grid of `n` × `n`, pitch 0.8 mm, 0.4 mm lands.
pub fn bga(b: &mut BoardBuilder, name: &str, pos: Point, deg: f64, n: usize) -> ComponentId {
    let c = Placer::new(b, name, pos, deg, Side::Top);
    let mid = (n - 1) as f64 / 2.0;
    for r in 0..n {
        for k in 0..n {
            let net = format!("{name}_{r}_{k}");
            let (x, y) = ((k as f64 - mid) * 0.8, (r as f64 - mid) * 0.8);
            let id = c.pad(b, &format!("{r}_{k}"), x, y, (0.35, 0.35), Some(&net));
            if let Some(p) = b.pad_mut(id) {
                p.stack = PadStack::Smd {
                    layer: Layer::Copper(0),
                    shape: PadShape::round(um(350.0)),
                };
            }
        }
    }
    c.id
}

/// What the batch check of the whole board reports, without Un-Routed Net and Net Antennae (a stub waits for its
/// route) and without the measured values.
pub fn findings(b: &Board) -> std::collections::BTreeSet<String> {
    let mut o = tr_check::BatchOptions {
        stop_after: 0,
        ..Default::default()
    };
    o.types.remove(&tr_model::RuleType::UnRoutedNet);
    o.types.remove(&tr_model::RuleType::NetAntennae);
    let r = tr_check::run_batch(
        b,
        &o,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(!r.cancelled);
    r.violations.into_iter().map(|v| v.message).collect()
}
