//! Behaviour of the PDN data contract: validation, area helper and deterministic serialisation.

use tr_pdn::*;

fn pin(c: &str, p: &str) -> PinRef {
    PinRef::new(c, p)
}

fn term(pad: &str, c: &str, p: &str, at: Point) -> Terminal {
    let h = 0.5e-3;
    Terminal {
        soldered: None,
        pad_id: pad.into(),
        pin: pin(c, p),
        contacts: vec![LayerContact {
            layer: LayerIndex(0),
            poly: Poly::rect(
                Point::new(at.x - h, at.y - h),
                Point::new(at.x + h, at.y + h),
            ),
        }],
    }
}

fn dt(net: &str, c: &str, p: &str) -> DeviceTerminal {
    DeviceTerminal {
        net: NetKey(net.into()),
        pins: vec![pin(c, p)],
    }
}

/// A 3.3 V strip from a source pad to a load pad on top copper, ground returned on bottom copper through a via pair.
fn strip_problem() -> DcProblem {
    let strip = Poly::rect(Point::new(0.0, 0.0), Point::new(0.02, 0.002));
    let plane = Poly::rect(Point::new(0.0, 0.0), Point::new(0.02, 0.002));
    DcProblem {
        layers: vec![
            CopperLayer {
                index: LayerIndex(0),
                thickness_m: 35e-6,
                z_m: 1.6e-3,
            },
            CopperLayer {
                index: LayerIndex(1),
                thickness_m: 35e-6,
                z_m: 0.0,
            },
        ],
        nets: vec![
            NetCopper {
                net: NetKey("n:3v3".into()),
                areas: vec![LayerCopper {
                    layer: LayerIndex(0),
                    polys: vec![strip],
                }],
                barrels: vec![],
                terminals: vec![
                    term("pad-1", "J1", "1", Point::new(0.001, 0.001)),
                    term("pad-2", "U1", "VDD", Point::new(0.019, 0.001)),
                ],
            },
            NetCopper {
                net: NetKey("n:gnd".into()),
                areas: vec![
                    LayerCopper {
                        layer: LayerIndex(0),
                        polys: vec![Poly::rect(Point::new(0.0, 0.003), Point::new(0.02, 0.005))],
                    },
                    LayerCopper {
                        layer: LayerIndex(1),
                        polys: vec![plane],
                    },
                ],
                barrels: vec![Barrel {
                    id: "via-1".into(),
                    at: Point::new(0.002, 0.004),
                    drill_m: 0.3e-3,
                    plating_m: 25e-6,
                    from: LayerIndex(0),
                    to: LayerIndex(1),
                }],
                terminals: vec![
                    term("pad-3", "J1", "2", Point::new(0.001, 0.004)),
                    term("pad-4", "U1", "GND", Point::new(0.019, 0.004)),
                ],
            },
        ],
        devices: vec![
            Device {
                id: DeviceId("src".into()),
                kind: DeviceKind::VoltageSource {
                    v: 3.3,
                    r_out: 0.0,
                    pos: dt("n:3v3", "J1", "1"),
                    neg: dt("n:gnd", "J1", "2"),
                },
            },
            Device {
                id: DeviceId("load".into()),
                kind: DeviceKind::CurrentSink {
                    i: 1.0,
                    pos: dt("n:3v3", "U1", "VDD"),
                    neg: dt("n:gnd", "U1", "GND"),
                },
            },
        ],
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 0.5e-3,
            min_edge_m: 0.05e-3,
        },
        limits: Limits::default(),
    }
}

#[test]
fn a_well_formed_problem_passes_validation() {
    assert_eq!(strip_problem().validate(), Ok(()));
}

#[test]
fn a_missing_stack_up_is_reported_as_missing_data() {
    let mut p = strip_problem();
    p.layers.clear();
    assert!(matches!(p.validate(), Err(PdnError::MissingData { .. })));
}

#[test]
fn a_zero_copper_thickness_is_rejected_with_its_field() {
    let mut p = strip_problem();
    p.layers[1].thickness_m = 0.0;
    match p.validate() {
        Err(PdnError::InvalidInput { field, .. }) => assert_eq!(field, "layers[1].thickness_m"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_nan_coordinate_is_rejected() {
    let mut p = strip_problem();
    p.nets[0].areas[0].polys[0].outer[2].x = f64::NAN;
    assert!(matches!(p.validate(), Err(PdnError::InvalidInput { .. })));
}

#[test]
fn a_barrel_on_a_missing_layer_is_reported() {
    let mut p = strip_problem();
    p.nets[1].barrels[0].to = LayerIndex(5);
    assert!(matches!(
        p.validate(),
        Err(PdnError::UnknownLayer {
            layer: LayerIndex(5),
            ..
        })
    ));
}

#[test]
fn a_barrel_whose_plating_closes_the_hole_is_rejected() {
    let mut p = strip_problem();
    p.nets[1].barrels[0].plating_m = 0.2e-3;
    assert!(matches!(p.validate(), Err(PdnError::InvalidInput { .. })));
}

#[test]
fn a_device_on_an_unknown_net_is_reported() {
    let mut p = strip_problem();
    if let DeviceKind::CurrentSink { pos, .. } = &mut p.devices[1].kind {
        pos.net = NetKey("n:5v".into());
    }
    assert!(matches!(p.validate(), Err(PdnError::UnknownNet { .. })));
}

#[test]
fn a_device_pin_without_a_pad_is_missing_data() {
    let mut p = strip_problem();
    if let DeviceKind::CurrentSink { pos, .. } = &mut p.devices[1].kind {
        pos.pins = vec![pin("U1", "VDDIO")];
    }
    assert!(matches!(p.validate(), Err(PdnError::MissingData { .. })));
}

#[test]
fn duplicate_device_ids_are_rejected() {
    let mut p = strip_problem();
    p.devices[1].id = DeviceId("src".into());
    assert!(matches!(
        p.validate(),
        Err(PdnError::DuplicateId { kind: "device", .. })
    ));
}

#[test]
fn a_regulator_efficiency_above_one_is_rejected() {
    let mut p = strip_problem();
    p.devices.push(Device {
        id: DeviceId("reg".into()),
        kind: DeviceKind::Regulator {
            v_out: 1.8,
            r_out: 0.01,
            input: RegulatorInput::Efficiency(1.2),
            in_pos: dt("n:3v3", "U1", "VDD"),
            in_neg: dt("n:gnd", "U1", "GND"),
            out_pos: dt("n:3v3", "U1", "VDD"),
            out_neg: dt("n:gnd", "U1", "GND"),
        },
    });
    assert!(matches!(p.validate(), Err(PdnError::InvalidInput { .. })));
}

#[test]
fn unset_limits_are_not_checked_and_a_negative_limit_is_rejected() {
    let mut p = strip_problem();
    assert_eq!(p.limits, Limits::default());
    p.limits.max_current_density = Some(-1.0);
    assert!(matches!(p.validate(), Err(PdnError::InvalidInput { .. })));
}

#[test]
fn polygon_area_subtracts_holes_whatever_their_orientation() {
    let mut p = Poly::rect(Point::new(0.0, 0.0), Point::new(0.01, 0.01));
    p.holes.push(vec![
        Point::new(0.002, 0.002),
        Point::new(0.002, 0.004),
        Point::new(0.004, 0.004),
        Point::new(0.004, 0.002),
    ]);
    assert!((p.area_m2() - (1e-4 - 4e-6)).abs() < 1e-18);
}

#[test]
fn annealed_copper_conductivity_falls_with_temperature() {
    let m = Material::annealed_copper(20.0);
    assert_eq!(m.sigma(), 5.8e7);
    let hot = Material::annealed_copper(70.0);
    let expected = 5.8e7 / (1.0 + 0.003_93 * 50.0);
    assert!((hot.sigma() - expected).abs() / expected < 1e-12);
}

#[test]
fn the_same_problem_serialises_to_the_same_bytes_and_round_trips() {
    let p = strip_problem();
    let a = serde_json::to_vec(&p).expect("serialisable");
    let b = serde_json::to_vec(&strip_problem()).expect("serialisable");
    assert_eq!(a, b);
    let back: DcProblem = serde_json::from_slice(&a).expect("round trip");
    assert_eq!(back, p);
    assert_eq!(serde_json::to_vec(&back).expect("serialisable"), a);
}

#[test]
fn errors_have_readable_messages() {
    let e = PdnError::Disconnected {
        net: NetKey("n:3v3".into()),
        pins: vec![pin("J1", "1"), pin("U1", "VDD")],
    };
    assert_eq!(
        e.to_string(),
        "net n:3v3: pins J1.1, U1.VDD are not joined by copper"
    );
}

#[test]
fn assumptions_use_the_shared_codes() {
    let a = Assumption::new(
        Assumption::SLOT_AS_ROUND_BARREL,
        "slot 1.0 x 2.0 mm as round barrel",
    );
    assert_eq!(a.code, "slot-as-round-barrel");
    assert_eq!(a.detail, "slot 1.0 x 2.0 mm as round barrel");
}

#[test]
fn layers_of_equal_or_rising_height_are_rejected() {
    for z in [0.0, 1.0e-3] {
        let mut p = strip_problem();
        // equal to the top layer, then above it
        p.layers[1].z_m = p.layers[0].z_m + z;
        match p.validate() {
            Err(PdnError::InvalidInput { field, .. }) => assert_eq!(field, "layers[1].z_m"),
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn the_barrel_and_rail_codes_are_stable() {
    assert_eq!(Assumption::BARREL_NOT_CONNECTED, "barrel-not-connected");
    assert_eq!(Assumption::NET_NOT_A_RAIL, "net-not-a-rail");
    assert_eq!(Assumption::PIN_CURRENT_SHARED, "pin-current-shared");
}

#[test]
fn a_rail_result_carries_what_its_drop_is_judged_against_and_measured_from() {
    let rail = RailResult {
        net: NetKey("gnd".into()),
        nominal: 0.0,
        worst_drop: 0.0044,
        worst_at: Location {
            net: NetKey("gnd".into()),
            layer: LayerIndex(1),
            at: Point::new(0.019, 0.0),
        },
        copper_power: 0.01,
        limit_basis: 1.0,
        measured_from: vec![RailReference {
            device: DeviceId("ps1v".into()),
            terminal: DeviceTerminal {
                net: NetKey("gnd".into()),
                pins: vec![PinRef::new("J1", "2")],
            },
            voltage: 0.0,
            target: 0.0,
            role: RailRole::Output,
        }],
    };
    let json = serde_json::to_string(&rail).expect("serializes");
    assert_eq!(
        serde_json::from_str::<RailResult>(&json).expect("reads back"),
        rail
    );
    // a result written before the two fields existed still reads, with nothing to go by
    let old = r#"{"net":"gnd","nominal":0.0,"worst_drop":0.0044,
        "worst_at":{"net":"gnd","layer":1,"at":{"x":0.019,"y":0.0}},"copper_power":0.01}"#;
    let read: RailResult = serde_json::from_str(old).expect("reads");
    assert_eq!((read.limit_basis, read.measured_from.len()), (0.0, 0));
}

#[test]
fn a_rail_reference_names_its_role_and_reads_as_an_output_without_it() {
    assert_eq!(
        serde_json::to_string(&RailRole::Return).unwrap(),
        "\"return\""
    );
    assert_eq!(
        serde_json::to_string(&RailRole::Output).unwrap(),
        "\"output\""
    );
    let old = r#"{"device":"src","terminal":{"net":"gnd","pins":[{"component":"J1","pin":"2"}]},"voltage":0.0,"target":0.0}"#;
    let r: RailReference = serde_json::from_str(old).expect("reads");
    assert_eq!(r.role, RailRole::Output);
    assert_ne!(Assumption::SHARED_VIA_RING, Assumption::NET_SPLIT);
}
