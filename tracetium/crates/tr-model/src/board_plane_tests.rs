//! Tests of the plane connection rules of `board` (child test module, G23 split).

use super::*;

#[test]
fn plane_connection_prefers_full_rule_and_defaults() {
    let relief = ConnectStyle::Relief {
        conductor_width: mil(12.0),
        entries: 2,
        air_gap: mil(8.0),
    };
    let mut b = BoardBuilder::new(4, mil(62.0));
    let gnd = b.net("GND");
    let vid = b.add_via(Point::default(), mil(24.0), mil(12.0), Some(gnd));
    let plain = b.clone().build();
    let via = plain.via(vid).unwrap().clone();
    // no rule → RefEDA default rule
    let d = plain.plane_connection_via(&via);
    assert_eq!(d.expansion, mil(20.0));
    assert!(matches!(d.style, ConnectStyle::Relief { entries: 4, .. }));
    b.add_rule(
        "PlaneConnect",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PlaneConnect { style: relief },
    );
    let simple = b.clone().build();
    assert_eq!(simple.plane_connection_via(&via).style, relief);
    b.add_rule(
        "PlaneConnect",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PlaneConnectFull {
            pad: relief,
            via: ConnectStyle::Direct,
            pad_expansion: mil(15.0),
            via_expansion: mil(9.0),
            relief_angle: None,
        },
    );
    let full = b.build();
    let v = full.plane_connection_via(&via);
    assert_eq!(v.style, ConnectStyle::Direct);
    assert_eq!(v.expansion, mil(9.0));
    assert_eq!(v.relief_angle, None);
    // a connection set on the via itself is for polygons only (measured in the reference tool, Q-438)
    let own = Via {
        connect: Some(ConnectStyle::NoConnect),
        ..via
    };
    assert_eq!(full.plane_connection_via(&own), v);
}
