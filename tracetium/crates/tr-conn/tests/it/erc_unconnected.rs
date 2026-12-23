//! "Unconnected objects in net" (R20261103T0407): reported for a net whose only pin is an input pin – not for a lone
//! output / IO / open collector / power / passive pin (census on two corpus projects vs the reference's own ERC, see
//! erc.rs). Synthetic netlist (CI).
use tr_conn::erc::{check, check_with, Levels};
use tr_conn::{Net, Netlist, PinRef};
use tr_model::sch::PinElectrical;

fn lone(name: &str, el: PinElectrical) -> Net {
    Net {
        name: name.into(),
        named: false,
        pins: vec![PinRef {
            designator: "U1".into(),
            pin: name.into(),
            name: name.into(),
            sheet: "A.SchDoc".into(),
            electrical: Some(el),
            object: None,
        }],
        identifiers: vec![],
        no_erc: false,
    }
}

#[test]
fn only_a_lone_input_pin_is_an_unconnected_object() {
    let nl = Netlist {
        nets: vec![
            lone("1", PinElectrical::Input),
            lone("2", PinElectrical::Output),
            lone("3", PinElectrical::Io),
            lone("4", PinElectrical::OpenCollector),
            lone("5", PinElectrical::Power),
            lone("6", PinElectrical::Passive),
        ],
        ..Default::default()
    };
    let v: Vec<_> = check(&nl, &[])
        .into_iter()
        .filter(|v| v.kind == "Unconnected objects in net")
        .collect();
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].text.ends_with("pin U1-1") && v[0].level == 1);
    // project level (reference kind 8 = Type9) 0 drops it, 2 raises it
    let off = Levels::from_prjpcb("[Electrical Rules Check]\nType9=0\n");
    assert!(check_with(&nl, &[], &off)
        .iter()
        .all(|v| v.kind != "Unconnected objects in net"));
    let err = Levels::from_prjpcb("[Electrical Rules Check]\nType9=2\n");
    assert!(check_with(&nl, &[], &err)
        .iter()
        .any(|v| v.kind == "Unconnected objects in net" && v.level == 2));
}
