//! SMD exit and entry stubs of Interactive Routing (QUEUE Q-122; reference: SMD To Corner and SMD Entry steer the
//! router's pad exits). A route that starts on an SMD pad under one of the two rules leaves it with a straight stub
//! from the pad centre through an allowed edge, the SMD To Corner distance beyond it; a route that ends on such a pad
//! of its net comes in the same way. The router routes from / to the stub's outer end; the stub itself is part of
//! the preview and of the placed copper (one undo step with the rest of the click).
//!
//! The stub is the best compliant one ([`tr_check::padexit::exit_stubs`]) that is clear of other copper in the
//! router's world; when every compliant stub is blocked the rules are ignored for that pad (reference: "rules
//! ignored if exit blocked") and the click says so in Messages.

use tr_check::padexit::{exit_rules, exit_stubs, Stub};
use tr_model::{Board, Coord, Layer, NetId, Pad, PadStack, Point};

/// The stubs of one preview frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stubs {
    /// Out of the start pad (centre → outer end).
    pub exit: Option<Stub>,
    /// Into the end pad (centre → outer end; placed from the outer end to the centre).
    pub entry: Option<Stub>,
    /// Pads under an SMD rule whose every compliant stub is blocked (designator-pad names).
    pub ignored: Vec<String>,
}

impl Stubs {
    /// The Messages line of a click that placed these stubs (nothing when there is none).
    pub fn message(&self) -> Option<String> {
        let mm = |s: &Stub| {
            let d = ((s.end.x - s.edge.x) as f64).hypot((s.end.y - s.edge.y) as f64);
            tr_model::units::to_mm(d.round() as Coord)
        };
        let mut parts = Vec::new();
        if let Some(s) = &self.exit {
            parts.push(format!("exit stub {:.3} mm beyond the pad edge", mm(s)));
        }
        if let Some(s) = &self.entry {
            parts.push(format!("entry stub {:.3} mm beyond the pad edge", mm(s)));
        }
        for p in &self.ignored {
            parts.push(format!(
                "pad {p}: every exit the SMD To Corner / SMD Entry rules allow is blocked – the rules are ignored there"
            ));
        }
        (!parts.is_empty()).then(|| format!("Interactive Routing: {}", parts.join("; ")))
    }
}

fn pad_name(board: &Board, p: &Pad) -> String {
    match p.component.and_then(|c| board.component(c)) {
        Some(c) => format!("{}-{}", c.designator, p.name),
        None => p.name.clone(),
    }
}

/// An SMD pad of `net` on copper `layer`.
fn smd_on(p: &Pad, layer: u8, net: Option<NetId>) -> bool {
    matches!(p.stack, PadStack::Smd { layer: Layer::Copper(l), .. } if l == layer)
        && net.is_some()
        && p.net == net
}

/// The first stub of `pad` (towards `toward`) that is clear of other copper, or `None` with the pad's name when the
/// pad is under a rule but no compliant stub is free. `(None, None)` = no rule applies.
fn pick(
    board: &Board,
    world: &tr_route::world::World,
    cp: &dyn tr_route::item::ClearanceProvider,
    pad: &Pad,
    toward: Point,
    width: Coord,
    layer: u8,
) -> (Option<Stub>, Option<String>) {
    let Some(rules) = exit_rules(board, pad) else {
        return (None, None);
    };
    let style = tr_route::walkaround::TrackStyle {
        width,
        net: tr_route::item::net_of(pad.net),
        layer,
    };
    for s in exit_stubs(board, pad, &rules, toward, width) {
        if world.is_clear(&style.segment(s.centre, s.end), cp) {
            return (Some(s), None);
        }
    }
    (None, Some(pad_name(board, pad)))
}

/// The stubs for a head that starts at `start` (a pad position when the route began on a pad) on copper `layer`
/// and runs towards `cursor`; `over` = the point under the mouse (the end pad is looked up there, `tol` around it).
/// Only the first piece of a route starts at a pad, so later clicks get no exit stub by themselves.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    board: &Board,
    world: &tr_route::world::World,
    cp: &dyn tr_route::item::ClearanceProvider,
    start: (Point, u8, Option<NetId>),
    cursor: Point,
    over: Point,
    tol: Coord,
    width: Coord,
) -> Stubs {
    let (s0, layer, net) = start;
    let mut out = Stubs::default();
    let start_pad = board
        .pads()
        .iter()
        .find(|p| p.position == s0 && smd_on(p, layer, net));
    let end_pad = tr_render::board_pick::pad_at(board, over, tol, Some(Layer::Copper(layer)))
        .filter(|p| smd_on(p, layer, net) && p.position != s0);
    if let Some(p) = start_pad {
        let toward = end_pad.map(|e| e.position).unwrap_or(cursor);
        let (s, ignored) = pick(board, world, cp, p, toward, width, layer);
        out.exit = s;
        out.ignored.extend(ignored);
    }
    if let Some(p) = end_pad {
        let toward = out.exit.map(|s| s.end).unwrap_or(s0);
        let (s, ignored) = pick(board, world, cp, p, toward, width, layer);
        out.entry = s;
        out.ignored.extend(ignored);
    }
    out
}
