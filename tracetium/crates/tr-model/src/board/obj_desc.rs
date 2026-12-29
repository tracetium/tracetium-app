//! The description of a copper object that rules are looked up with. Split from `board.rs` (G23).

use super::{Board, ObjKind};
use crate::ids::*;
use crate::units::Coord;

/// Description of a copper object for rule resolution without an object id (since 0.6.0, LRT request 15) – e.g. a
/// track the router is drawing. `ObjDesc::of(board, id)` describes an existing object exactly as
/// [`Board::clearance_between`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjDesc {
    pub net: Option<NetId>,
    /// `Pad`, `Track`, `Arc`, `Via`, `Fill`, `Region`, `Polygon`, `Text` (anything else = generic object).
    pub kind: ObjKind,
    /// For pads: surface-mount (matches `IsSMDPad`).
    pub smd: bool,
    pub component: Option<ComponentId>,
    /// Per-object clearance override (pads); the result is raised to it.
    pub clearance_override: Option<Coord>,
}

impl ObjDesc {
    /// A description of `kind` on `net` (no component, not SMD, no override).
    pub fn new(kind: ObjKind, net: Option<NetId>) -> ObjDesc {
        ObjDesc {
            net,
            kind,
            smd: false,
            component: None,
            clearance_override: None,
        }
    }
    /// Describe an existing object (unknown id → generic object without net).
    pub fn of(board: &Board, id: ObjectId) -> ObjDesc {
        let mut d = ObjDesc::new(board.kind_of(id).unwrap_or(ObjKind::Rule), None);
        match d.kind {
            ObjKind::Pad => {
                if let Some(p) = board.pad(PadId(id.0)) {
                    d.net = p.net;
                    d.component = p.component;
                    d.smd = p.is_smd();
                    d.clearance_override = p.clearance;
                }
            }
            ObjKind::Track => {
                if let Some(t) = board.track(TrackId(id.0)) {
                    d.net = t.net;
                    d.component = t.component;
                }
            }
            ObjKind::Arc => {
                if let Some(t) = board.arc(ArcId(id.0)) {
                    d.net = t.net;
                    d.component = t.component;
                }
            }
            ObjKind::Via => {
                if let Some(v) = board.via(ViaId(id.0)) {
                    d.net = v.net;
                    d.component = v.component;
                }
            }
            ObjKind::Fill => {
                if let Some(f) = board.fill(FillId(id.0)) {
                    d.net = f.net;
                    d.component = f.component;
                }
            }
            ObjKind::Region => {
                if let Some(r) = board.region(RegionId(id.0)) {
                    d.net = r.net;
                    d.component = r.component;
                }
            }
            ObjKind::Polygon => d.net = board.polygon(PolygonId(id.0)).and_then(|p| p.net),
            // A text has no net; its part makes `InComponent(…)` rules apply to its copper.
            ObjKind::Text => {
                d.component = board.texts().get(TextId(id.0)).and_then(|t| t.component)
            }
            _ => {}
        }
        d
    }
    /// The kind string the query evaluator uses (`IsPad`, `IsSMDPad`, …).
    pub fn query_kind(&self) -> &'static str {
        match self.kind {
            ObjKind::Pad if self.smd => "SMDPad",
            ObjKind::Pad => "Pad",
            ObjKind::Track => "Track",
            ObjKind::Arc => "Arc",
            ObjKind::Via => "Via",
            ObjKind::Fill => "Fill",
            ObjKind::Region => "Region",
            ObjKind::Polygon => "Polygon",
            ObjKind::Text => "Text",
            _ => "Object",
        }
    }
}
