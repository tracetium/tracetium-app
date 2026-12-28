//! The pour connection of a pad or via from the board model (Q-438).
use crate::index::LayerId;
use crate::pour::PadConnect;
use crate::range::{bounded_gap, bounded_width};
use crate::spokes::spoke_angle;
use tr_model::ConnectStyle;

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
