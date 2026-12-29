//! The pour connection of a pad or via from the board model (Q-438).
use crate::index::LayerId;
use crate::pour::PadConnect;
use crate::range::{bounded_gap, bounded_width};
use crate::spokes::spoke_angle;
use tr_model::{units::Coord, ConnectStyle};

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

/// The largest gap a pad keeps from copper by a setting of its own: its clearance, relief and closed gap on any layer.
pub(crate) fn pad_gap(p: &tr_model::Pad) -> Coord {
    let own = &p.layer_connects;
    let layers = [own.top, own.mid, own.bottom].into_iter().flatten();
    let layers = layers.chain(own.inner.values().copied());
    let gaps = layers.map(|c| style_gap(Some(c.style), &c.detail));
    let gap = gaps.fold(style_gap(p.connect, &p.connect_detail), Coord::max);
    gap.max(bounded_gap(p.clearance.unwrap_or(0)))
}

/// [`pad_gap`] of a via.
pub(crate) fn via_gap(v: &tr_model::Via) -> Coord {
    style_gap(v.connect, &v.connect_detail)
}

fn style_gap(style: Option<ConnectStyle>, detail: &tr_model::ConnectDetail) -> Coord {
    let gap = match style {
        Some(ConnectStyle::Relief { air_gap, .. }) => air_gap,
        Some(ConnectStyle::NoConnect) => detail.closed_gap.unwrap_or(0),
        _ => 0,
    };
    bounded_gap(gap).max(0)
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
