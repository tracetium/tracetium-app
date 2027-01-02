//! What primitives take from the SolderMaskExpansion rules follows the rules after an edit
//! (`BoardBuilder::refresh_rule_tenting`, since 0.25.0): the tenting of "from rule" vias and the opening of
//! "from rule" pads.
use tr_model::units::{mm, Point};
use tr_model::*;

fn mask_rule(name: &str, priority: u32, scope: &str, tent: &str) -> Vec<(String, String)> {
    [
        ("RULEKIND", "SolderMaskExpansion"),
        ("NETSCOPE", "AnyNet"),
        ("SCOPE1EXPRESSION", scope),
        ("SCOPE2EXPRESSION", "All"),
        ("NAME", name),
        ("ENABLED", "TRUE"),
        ("PRIORITY", &priority.to_string()),
        ("UNIQUEID", ""),
        ("EXPANSION", "4mil"),
        ("ISTENTINGTOP", tent),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn shape() -> PadShape {
    PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(1.0),
        size_y: mm(1.0),
        offset: Point::ORIGIN,
    }
}

#[test]
fn via_tenting_and_pad_openings_follow_the_mask_rules() {
    let mut b = Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let all = b.add_rule_record(Some(13), mask_rule("Mask", 1, "All", "FALSE"));
    let v_gnd = b.add_via(Point::mm(1.0, 1.0), mm(0.6), mm(0.3), Some(gnd));
    let v_sig = b.add_via(Point::mm(2.0, 1.0), mm(0.6), mm(0.3), Some(sig));
    let p_gnd = b.add_smd_pad(
        None,
        "1",
        Point::mm(4.0, 1.0),
        Layer::Copper(0),
        shape(),
        Some(gnd),
    );
    let p_sig = b.add_smd_pad(
        None,
        "2",
        Point::mm(5.0, 1.0),
        Layer::Copper(1),
        shape(),
        Some(sig),
    );
    // a via with its own (manual) mask is never touched
    let v_manual = b.add_via(Point::mm(3.0, 1.0), mm(0.6), mm(0.3), Some(gnd));
    b.via_mut(v_manual).unwrap().solder_mask = Expansion::Manual(mm(0.1));
    b.via_mut(v_manual).unwrap().tented_top = true;
    assert_eq!(b.refresh_rule_tenting(), 0, "nothing is tented by the rule");

    // a higher rule tents everything on GND
    let tent = b.add_rule_record(Some(13), mask_rule("Mask_GND", 0, "InNet('GND')", "TRUE"));
    b.set_rule_priorities(&[tent, all]);
    assert_eq!(b.refresh_rule_tenting(), 2, "one via and one pad");
    let via = |b: &BoardBuilder, id| {
        let v = b.board().via(id).unwrap();
        (v.tented_top, v.tented_bottom)
    };
    assert_eq!(via(&b, v_gnd), (true, true));
    assert_eq!(via(&b, v_sig), (false, false));
    assert_eq!(
        via(&b, v_manual),
        (true, false),
        "a manual via keeps its own flags"
    );
    assert_eq!(b.board().pad(p_gnd).unwrap().solder_mask, Expansion::None);
    assert_eq!(
        b.board().pad(p_sig).unwrap().solder_mask,
        Expansion::FromRules
    );
    assert!(b.board().rule_tented_pads().contains(&p_gnd));
    assert_eq!(b.refresh_rule_tenting(), 0, "stable");

    // the rule's scope moves to SIG: GND gets its opening back, SIG (a bottom pad) is tented
    b.set_rule_param(tent, "SCOPE1EXPRESSION", "InNet('SIG')");
    assert_eq!(b.refresh_rule_tenting(), 4);
    assert_eq!(via(&b, v_gnd), (false, false));
    assert_eq!(via(&b, v_sig), (true, true));
    assert_eq!(
        b.board().pad(p_gnd).unwrap().solder_mask,
        Expansion::FromRules
    );
    assert_eq!(b.board().pad(p_sig).unwrap().solder_mask, Expansion::None);
    assert_eq!(
        b.board().rule_tented_pads().iter().collect::<Vec<_>>(),
        [&p_sig]
    );

    // the rule is removed: everything follows the catch-all again; a pad with no opening of its own stays closed
    b.pad_mut(p_gnd).unwrap().solder_mask = Expansion::None;
    assert!(b.remove_rule(tent));
    assert_eq!(b.refresh_rule_tenting(), 2);
    assert_eq!(via(&b, v_sig), (false, false));
    assert_eq!(
        b.board().pad(p_sig).unwrap().solder_mask,
        Expansion::FromRules
    );
    assert_eq!(
        b.board().pad(p_gnd).unwrap().solder_mask,
        Expansion::None,
        "closed by the pad itself, not by a rule"
    );
    assert!(b.board().rule_tented_pads().is_empty());
}

/// A pad closed by the rule that is given a mask of its own keeps it, whatever the rules say later (Q-284).
#[test]
fn a_mask_of_its_own_outlives_the_rule_that_tented_the_pad() {
    for closed_again in [false, true] {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let shape = PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mm(1.0),
            size_y: mm(1.0),
            offset: Point::ORIGIN,
        };
        let pad = b.add_smd_pad(None, "1", Point::ORIGIN, Layer::Copper(0), shape, None);
        let tent = b.add_rule_record(Some(13), mask_rule("Tent", 1, "All", "TRUE"));
        assert_eq!(b.refresh_rule_tenting(), 1);
        assert!(b.board().rule_tented_pads().contains(&pad));
        // an edit that leaves the mask alone keeps the mark
        b.pad_mut(pad).unwrap().name = "2".into();
        assert!(b.board().rule_tented_pads().contains(&pad));

        let mut own = Expansion::Manual(mm(0.1));
        b.pad_mut(pad).unwrap().solder_mask = own;
        if closed_again {
            own = Expansion::None;
            b.pad_mut(pad).unwrap().solder_mask = own;
            assert!(b.board().rule_tented_pads().is_empty());
        }
        assert!(b.remove_rule(tent));
        b.refresh_rule_tenting();
        assert_eq!(b.board().pad(pad).unwrap().solder_mask, own);
    }
}

/// The bottom has a tenting of its own only in a rule with separate sides. The first three rows were measured in the
/// reference tool 26.10.1 on a board with surface pads and pads with a hole: which mask layers of its Gerber output had
/// openings.
#[test]
fn the_bottom_is_tented_on_its_own_only_with_separate_sides() {
    for (top, bottom, separate, want) in [
        ("FALSE", "TRUE", None, (false, false)),
        ("TRUE", "TRUE", None, (true, true)),
        ("FALSE", "TRUE", Some("TRUE"), (false, true)),
        // not measured with these keys: the tool drops ISTENTINGBOTTOM when it saves such a rule
        ("TRUE", "FALSE", None, (true, true)),
        ("FALSE", "TRUE", Some("FALSE"), (false, false)),
    ] {
        let mut b = Board::builder(2, mm(1.6));
        let at = |x: f64| Point::mm(x, 1.0);
        let t = b.add_smd_pad(None, "1", at(1.0), Layer::Copper(0), shape(), None);
        let u = b.add_smd_pad(None, "2", at(3.0), Layer::Copper(1), shape(), None);
        let v = b.add_via(at(5.0), mm(0.6), mm(0.3), None);
        let mut rule = mask_rule("Mask", 1, "All", top);
        rule.push(("ISTENTINGBOTTOM".into(), bottom.into()));
        if let Some(s) = separate {
            rule.push(("USESEPARATEEXPANSIONS".into(), s.into()));
            rule.push(("EXPANSIONBOTTOM".into(), "4mil".into()));
        }
        b.add_rule_record(Some(13), rule);
        b.refresh_rule_tenting();
        let b = b.build();
        let closed = |id| b.pad(id).unwrap().solder_mask == Expansion::None;
        let case = (top, bottom, separate);
        assert_eq!((closed(t), closed(u)), want, "pads, {case:?}");
        let v = b.via(v).unwrap();
        assert_eq!((v.tented_top, v.tented_bottom), want, "via, {case:?}");
    }
}
