//! The value text of a polygon connect rule: Conductors Auto and one angle per object kind (Q-438).
use tr_model::{mm, ConnectStyle, RuleKind as K};

#[test]
fn a_polygon_connect_value_names_auto_conductors_and_each_angle() {
    let relief = ConnectStyle::Relief {
        conductor_width: mm(0.25),
        entries: 4,
        air_gap: mm(0.3),
    };
    let cases: Vec<(K, &str)> = vec![
        (
            K::PolygonConnectFull {
                th_pad: relief,
                smd_pad: relief,
                via: ConnectStyle::Direct,
                th_pad_angle: 90.0,
                smd_pad_angle: 90.0,
                via_angle: 90.0,
                th_pad_auto: Some(mm(0.4)),
                smd_pad_auto: Some(0),
                via_auto: None,
            },
            "through-hole pad: relief connect, a conductor on every pad edge 0.2500 mm wide, at least 0.4000 mm apart, air gap 0.3000 mm; SMD pad: relief connect, a conductor on every pad edge 0.2500 mm wide, air gap 0.3000 mm; via: direct connect",
        ),
        (
            K::PolygonConnectFull {
                th_pad: relief,
                smd_pad: relief,
                via: ConnectStyle::NoConnect,
                th_pad_angle: 135.0,
                smd_pad_angle: 90.0,
                via_angle: 90.0,
                th_pad_auto: None,
                smd_pad_auto: None,
                via_auto: None,
            },
            "through-hole pad: relief connect, 4 conductors 0.2500 mm wide, air gap 0.3000 mm, conductors at 135°; SMD pad: relief connect, 4 conductors 0.2500 mm wide, air gap 0.3000 mm, conductors at 90°; via: no connect",
        ),
    ];
    for (kind, want) in &cases {
        assert_eq!(tr_ui::rule_value(kind), *want);
    }
}

#[test]
fn a_mask_or_paste_value_names_the_bottom_and_the_percent() {
    let text = |kind: &str, keys: &[(&str, &str)]| {
        let mut b = tr_model::Board::builder(2, mm(1.6));
        let head = [("RULEKIND", kind), ("NAME", "R"), ("EXPANSION", "0.1mm")];
        let raw = head.iter().chain(keys);
        let raw = raw.map(|(k, v)| (k.to_string(), v.to_string())).collect();
        b.add_rule_record(None, raw);
        let b = b.build();
        let first = b.rules().iter().next().unwrap();
        tr_ui::rule_text(first)
    };
    let bottom = ("EXPANSIONBOTTOM", "0.2mm");
    let separate = ("USESEPARATEEXPANSIONS", "TRUE");
    let mask = "SolderMaskExpansion";
    assert_eq!(text(mask, &[bottom]), "0.1000 mm");
    assert_eq!(
        text(mask, &[bottom, separate]),
        "0.1000 mm, bottom 0.2000 mm"
    );
    let paste = "PasteMaskExpansion";
    assert_eq!(text(paste, &[]), "0.1000 mm");
    assert_eq!(
        text(paste, &[("PERCENT", "-10")]),
        "-10 % of the pad's area"
    );
}
