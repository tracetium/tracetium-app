//! The pour connection of a pad or via from the board model (Q-438).
use crate::index::LayerId;
use crate::model::{resolve_pair, DEFAULT_ANGLE, DEFAULT_RELIEF};
use crate::pour::{ComponentLands, LandStyle, PadConnect};
use crate::range::{bounded_gap, bounded_width};
use crate::spokes::spoke_angle;
use std::collections::BTreeMap;
use tr_model::rules::{ObjCtx, RuleKind, Scope};
use tr_model::{Board, ConnectStyle};

/// tr-model connect style → pour connection mode, spokes at `angle_deg`
/// (from `RuleKind::PolygonConnectFull`; a pad or via override has its own
/// in [`crate::board::Obj::connect_detail`] or takes the pour's, see
/// [`crate::pour::connect_mode`]).
pub fn connect_of(c: ConnectStyle, angle_deg: f64) -> PadConnect {
    match c {
        ConnectStyle::Direct => PadConnect::Direct,
        ConnectStyle::NoConnect => PadConnect::None,
        ConnectStyle::Relief {
            conductor_width,
            entries,
            air_gap,
        } => PadConnect::Thermal {
            gap: bounded_gap(air_gap),
            spoke_hw: bounded_width(conductor_width) / 2,
            spokes: entries,
            angle_deg: spoke_angle(entries, angle_deg),
        },
    }
}

/// The connections of a pad that has them per layer.
pub(crate) fn layer_connects(
    p: &tr_model::Pad,
    n: u8,
) -> std::collections::BTreeMap<LayerId, (PadConnect, tr_model::ConnectDetail)> {
    if p.connect.is_some() || p.layer_connects == Default::default() {
        return Default::default();
    }
    let on = |l| Some((l, p.connect_on(l, n)?));
    (0..n)
        .filter_map(on)
        .map(|(l, c)| {
            (
                l,
                (connect_of(c.style, crate::model::DEFAULT_ANGLE), c.detail),
            )
        })
        .collect()
}

fn is_connect(k: &RuleKind) -> bool {
    matches!(
        k,
        RuleKind::PolygonConnectFull { .. } | RuleKind::PolygonConnect { .. }
    )
}

/// The connection of the pour's through-hole pads, SMD pads and vias, for lands of the component `designator`.
///
/// Connect rules are binary (object, polygon): each land kind is resolved as the pair (pour-net land of that kind, the
/// polygon), so scopes such as `IsVia` / `IsPoly` evaluate. A `PolygonConnectFull` rule wins over a plain
/// `PolygonConnect` (tr-io-refeda emits both for one rule).
pub(crate) fn land_styles(
    b: &Board,
    p: &tr_model::Polygon,
    designator: Option<&str>,
) -> [LandStyle; 3] {
    let classes: Vec<&str> = p
        .net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let pour = ObjCtx {
        net: b.net_name(p.net),
        classes: &classes,
        layer: Some(p.layer),
        component: None,
        diff_pair: None,
    };
    let land = ObjCtx {
        component: designator,
        ..pour
    };
    let rule = |kind: &str, wanted: fn(&RuleKind) -> bool| {
        resolve_pair(b, wanted, (&land, Some(kind)), (&pour, Some("Polygon")))
    };
    ["Pad", "SMDPad", "Via"].map(|kind| {
        let full = rule(kind, |k| matches!(k, RuleKind::PolygonConnectFull { .. }));
        let (style, angle, auto) = match full.map(|r| &r.kind) {
            Some(RuleKind::PolygonConnectFull {
                th_pad,
                smd_pad,
                via,
                th_pad_angle,
                smd_pad_angle,
                via_angle,
                th_pad_auto,
                smd_pad_auto,
                via_auto,
            }) => {
                let (st, a, auto) = match kind {
                    "SMDPad" => (*smd_pad, *smd_pad_angle, *smd_pad_auto),
                    "Via" => (*via, *via_angle, *via_auto),
                    _ => (*th_pad, *th_pad_angle, *th_pad_auto),
                };
                let a = if a.is_finite() { a } else { DEFAULT_ANGLE };
                (Some(st), a, auto)
            }
            _ => {
                let plain = rule(kind, |k| matches!(k, RuleKind::PolygonConnect { .. }));
                let style = match plain.map(|r| &r.kind) {
                    Some(RuleKind::PolygonConnect { style }) => Some(*style),
                    _ => None,
                };
                (style, DEFAULT_ANGLE, None)
            }
        };
        match p.settings.connect {
            // the polygon's own connect style names its number of conductors
            Some(own) => LandStyle {
                connect: connect_of(own, angle),
                angle,
                auto: None,
            },
            None => LandStyle {
                connect: style.map_or(DEFAULT_RELIEF, |st| connect_of(st, angle)),
                angle,
                auto,
            },
        }
    })
}

/// Can a connect rule say something else for one component than for the others?
fn names_components(b: &Board) -> bool {
    let names = |s: &Scope| match s {
        Scope::Component(_) => true,
        Scope::Query(q) => {
            let q = q.to_ascii_lowercase();
            q.contains("component") || q.contains("footprint")
        }
        _ => false,
    };
    b.rules()
        .iter()
        .any(|r| r.enabled && is_connect(&r.kind) && (names(&r.scope1) || names(&r.scope2)))
}

fn lands_unlike(
    b: &Board,
    p: &tr_model::Polygon,
    c: &tr_model::Component,
    general: &[LandStyle; 3],
) -> Option<ComponentLands> {
    let [pad, smd, _] = land_styles(b, p, Some(&c.designator));
    (pad != general[0] || smd != general[1]).then_some(ComponentLands { pad, smd })
}

/// The components whose pads connect to `p` in another way than `general`.
pub(crate) fn component_lands(
    b: &Board,
    p: &tr_model::Polygon,
    general: [LandStyle; 3],
) -> BTreeMap<u64, ComponentLands> {
    if !names_components(b) {
        return Default::default();
    }
    b.components()
        .iter()
        .filter_map(|c| Some((c.id.0, lands_unlike(b, p, c, &general)?)))
        .collect()
}

/// [`component_lands`] for one component.
pub(crate) fn lands_of_component(
    b: &Board,
    p: &tr_model::Polygon,
    id: u64,
) -> Option<ComponentLands> {
    let c = b.component(tr_model::ComponentId(id))?;
    if !names_components(b) {
        return None;
    }
    lands_unlike(b, p, c, &land_styles(b, p, None))
}
