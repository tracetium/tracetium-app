//! The settings document and its file: one text per document, byte round trips, strict reading.
use tr_model::our_id::{self, IdKind, SeededIds};
use tr_pdn_tree::settings::{
    ComponentRef, Detail, DeviceKind, ErrorKind, Limit, Limits, LoadCurrent, NetRole, Pins,
    PowerNetwork, RegulatorInput, LIMIT_ESTIMATES,
};

/// The expected text of [`sample`].
const CANONICAL: &str = r#"{
  "format": "tracetium-pdn",
  "version": 1,
  "id": "pdn_50f5647d2380309d432a5cd27a6b13a1",
  "board": "Main \"A\".PcbDoc",
  "limits": {
    "max_drop_ppm": {
      "value": 30000
    },
    "max_current_density": {
      "estimate": 30000000
    },
    "max_barrel_current_ua": null
  },
  "copper": {
    "temperature_mc": 65500,
    "plating_nm": null
  },
  "detail": "fine",
  "nets": [
    {
      "id": "prl_19bb512052f09f64c7ace7416bba95ea",
      "net": "CORE_A \"ž\"",
      "role": "supply"
    },
    {
      "id": "prl_29f04eae09f1af604114efd7eabd0c1d",
      "net": "VCC",
      "role": "not_power"
    },
    {
      "id": "prl_2a4a0f1a750459c48d4bc9e17ab0580e",
      "net": "CORE",
      "role": "supply"
    },
    {
      "id": "prl_57292b783b1ac976f50c98db4db2062a",
      "net": "RET",
      "role": "ground"
    },
    {
      "id": "prl_a356be306e9b126d812e6299272e6df0",
      "net": "VIN",
      "role": "supply"
    }
  ],
  "devices": [
    {
      "id": "pdv_2d6e597759599f78d0576466ff54649d",
      "component": {
        "designator": "U4",
        "source_key": "\\KEYU4"
      },
      "kind": "load",
      "current_ua": null,
      "pos": {
        "net": "prl_19bb512052f09f64c7ace7416bba95ea",
        "pins": ["1"]
      },
      "neg": {
        "net": "prl_57292b783b1ac976f50c98db4db2062a",
        "pins": ["2"]
      }
    },
    {
      "id": "pdv_9c296a35d300cdf6e9258a7780413254",
      "component": {
        "designator": "FB1",
        "source_key": "\\KEYFB1"
      },
      "kind": "series",
      "r_uohm": 50000,
      "v_drop_uv": 0,
      "a": {
        "net": "prl_2a4a0f1a750459c48d4bc9e17ab0580e",
        "pins": ["1"]
      },
      "b": {
        "net": "prl_19bb512052f09f64c7ace7416bba95ea",
        "pins": ["2"]
      }
    },
    {
      "id": "pdv_b7e6807a94eef44dc9c672c62f9deb46",
      "component": {
        "designator": "U3",
        "source_key": "\\KEYU3"
      },
      "kind": "load",
      "pin_currents_ua": [["2", 0], ["10", 250000]],
      "pos": {
        "net": "prl_2a4a0f1a750459c48d4bc9e17ab0580e",
        "pins": ["2", "10"]
      },
      "neg": {
        "net": "prl_57292b783b1ac976f50c98db4db2062a",
        "pins": ["A1"]
      }
    },
    {
      "id": "pdv_e96532f682128a4bf89bc83c37983643",
      "component": {
        "designator": "J1",
        "source_key": "\\KEYJ1"
      },
      "kind": "source",
      "v_uv": -12000000,
      "r_out_uohm": 0,
      "max_current_ua": 3000000,
      "pos": {
        "net": "prl_a356be306e9b126d812e6299272e6df0",
        "pins": ["1"]
      },
      "neg": {
        "net": "prl_57292b783b1ac976f50c98db4db2062a",
        "pins": ["2"]
      }
    },
    {
      "id": "pdv_f3b388fdfef457413ededef35369f978",
      "component": {
        "designator": "U1",
        "source_key": null
      },
      "kind": "regulator",
      "v_out_uv": 1200000,
      "r_out_uohm": null,
      "input": {
        "efficiency_ppm": 900000
      },
      "max_current_ua": null,
      "in_pos": {
        "net": "prl_a356be306e9b126d812e6299272e6df0",
        "pins": ["1"]
      },
      "in_neg": {
        "net": "prl_57292b783b1ac976f50c98db4db2062a",
        "pins": ["2"]
      },
      "out_pos": {
        "net": "prl_2a4a0f1a750459c48d4bc9e17ab0580e",
        "pins": ["3"]
      },
      "out_neg": {
        "net": "prl_57292b783b1ac976f50c98db4db2062a",
        "pins": ["2"]
      }
    }
  ],
  "ignored": [
    {
      "designator": "TP1",
      "source_key": null
    },
    {
      "designator": "U9",
      "source_key": "\\KEYU9"
    }
  ]
}
"#;

fn part(designator: &str) -> ComponentRef {
    ComponentRef {
        designator: designator.into(),
        source_key: Some(format!("\\KEY{designator}")),
    }
}

/// One device of every kind, a negative voltage, values not given, pins out of order.
fn sample() -> PowerNetwork {
    let ids = &mut SeededIds::new(11);
    let mut doc = PowerNetwork::new(ids);
    doc.board = Some("Main \"A\".PcbDoc".into());
    doc.copper.temperature_mc = Some(65_500);
    doc.detail = Detail::Fine;
    doc.ignored = vec![
        part("U9"),
        ComponentRef {
            designator: "TP1".into(),
            source_key: None,
        },
    ];
    doc.limits.max_drop_ppm = Limit::Set(30_000);
    doc.limits.max_barrel_current_ua = Limit::Off;
    let vin = doc.set_net("VIN", NetRole::Supply, ids);
    let core = doc.set_net("CORE", NetRole::Supply, ids);
    let core_a = doc.set_net("CORE_A \"ž\"", NetRole::Supply, ids);
    let ret = doc.set_net("RET", NetRole::Ground, ids);
    doc.set_net("VCC", NetRole::NotPower, ids);
    let on = |net, pins: &[&str]| Pins {
        net,
        pins: pins.iter().map(|p| p.to_string()).collect(),
    };
    doc.add_device(
        part("J1"),
        DeviceKind::Source {
            v_uv: Some(-12_000_000),
            r_out_uohm: Some(0),
            pos: on(vin, &["1"]),
            neg: on(ret, &["2"]),
        },
        ids,
    );
    doc.devices[0].max_current_ua = Some(3_000_000);
    doc.add_device(
        ComponentRef {
            designator: "U1".into(),
            source_key: None,
        },
        DeviceKind::Regulator {
            v_out_uv: Some(1_200_000),
            r_out_uohm: None,
            input: RegulatorInput::Efficiency { ppm: Some(900_000) },
            in_pos: on(vin, &["1"]),
            in_neg: on(ret, &["2"]),
            out_pos: on(core, &["3"]),
            out_neg: on(ret, &["2"]),
        },
        ids,
    );
    doc.add_device(
        part("FB1"),
        DeviceKind::Series {
            r_uohm: Some(50_000),
            v_drop_uv: Some(0),
            a: on(core, &["1"]),
            b: on(core_a, &["2"]),
        },
        ids,
    );
    doc.add_device(
        part("U3"),
        DeviceKind::Load {
            current: LoadCurrent::PerPin(vec![("10".into(), Some(250_000)), ("2".into(), Some(0))]),
            pos: on(core, &["10", "2"]),
            neg: on(ret, &["A1"]),
        },
        ids,
    );
    doc.add_device(
        part("U4"),
        DeviceKind::Load {
            current: LoadCurrent::Total(None),
            pos: on(core_a, &["1"]),
            neg: on(ret, &["2"]),
        },
        ids,
    );
    doc
}

fn refused(text: &str, kind: ErrorKind, field: &str) {
    let e = PowerNetwork::from_text(text).expect_err("the text must be refused");
    assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    assert!(e.line.is_some(), "{e}");
}

/// [`CANONICAL`] with one replacement that must match exactly once.
fn with(from: &str, to: &str) -> String {
    assert_eq!(CANONICAL.matches(from).count(), 1, "{from}");
    CANONICAL.replace(from, to)
}

#[test]
fn the_sample_writes_the_stored_text() {
    assert_eq!(sample().to_text().unwrap(), CANONICAL);
}

#[test]
fn reading_and_writing_gives_the_same_bytes() {
    let read = PowerNetwork::from_bytes(CANONICAL.as_bytes()).unwrap();
    let mut built = sample();
    built.normalize();
    assert_eq!(read, built);
    assert_eq!(read.to_text().unwrap(), CANONICAL);
    let empty = PowerNetwork::new(&mut SeededIds::new(1));
    let text = empty.to_text().unwrap();
    assert_eq!(PowerNetwork::from_text(&text).unwrap(), empty);
}

#[test]
fn the_order_of_the_lists_does_not_change_the_text() {
    let mut doc = sample();
    doc.nets.reverse();
    doc.devices.reverse();
    doc.ignored.reverse();
    assert_eq!(doc.to_text().unwrap(), CANONICAL);
}

#[test]
fn cr_lf_and_a_byte_order_mark_are_accepted() {
    let text = format!("\u{feff}{}", CANONICAL.replace('\n', "\r\n"));
    let doc = PowerNetwork::from_text(&text).unwrap();
    assert_eq!(doc.to_text().unwrap(), CANONICAL);
}

#[test]
fn a_net_keeps_its_id_when_its_role_changes() {
    let ids = &mut SeededIds::new(5);
    let mut doc = PowerNetwork::new(ids);
    let first = doc.set_net("A", NetRole::NotPower, ids);
    assert_eq!(doc.set_net("A", NetRole::Supply, ids), first);
    assert_eq!(doc.nets.len(), 1);
    assert_eq!(doc.net(first).unwrap().role, NetRole::Supply);
}

#[test]
fn values_not_given_are_listed() {
    let doc = sample();
    let missing: Vec<_> = doc
        .devices
        .iter()
        .map(|d| d.kind.missing_values())
        .collect();
    assert_eq!(
        missing,
        [
            vec![],
            vec!["r_out_uohm"],
            vec![],
            vec![],
            vec!["current_ua"]
        ]
    );
}

#[test]
fn wrong_texts_are_refused_with_their_place() {
    use ErrorKind::*;
    refused("{", Syntax, "");
    refused("[]", Type, "");
    refused("{}", Missing, "");
    refused(&with("tracetium-pdn", "other"), Format, "format");
    // a newer file is named as such even with keys this version does not know
    refused(
        &with("\"version\": 1", "\"version\": 3, \"new\": 1"),
        Version,
        "version",
    );
    refused(
        &with("\"version\": 1", "\"version\": 1, \"new\": 1"),
        UnknownField,
        "new",
    );
    refused(
        &with("\"version\": 1", "\"version\": 1, \"nets\": []"),
        Duplicate,
        "nets",
    );
    refused(
        &with(": 30000\n", ": 0.03\n"),
        Type,
        "limits.max_drop_ppm.value",
    );
    refused(
        &with(": 30000\n", ": 1000001\n"),
        Value,
        "limits.max_drop_ppm.value",
    );
    refused(
        &with("30000000", "0"),
        Value,
        "limits.max_current_density.estimate",
    );
    refused(
        &with("\"value\": 30000", "\"value\": null"),
        Type,
        "limits.max_drop_ppm.value",
    );
    refused(
        &with("\"value\": 30000", "\"value\": 1, \"estimate\": 1"),
        Missing,
        "limits.max_drop_ppm",
    );
    refused(
        &with("\"estimate\": 30000000", "\"guess\": 1"),
        UnknownField,
        "limits.max_current_density.guess",
    );
    refused(&with("\"fine\"", "\"finest\""), Value, "detail");
    refused(&with("65500", "65.5"), Type, "copper.temperature_mc");
    refused(
        &with("\"plating_nm\": null", "\"plating_nm\": 0"),
        Value,
        "copper.plating_nm",
    );
    refused(
        &with("\"not_power\"", "\"maybe\""),
        Value,
        &net_field("VCC", "role"),
    );
    refused(
        &with("\"VCC\"", "\"RET\""),
        Duplicate,
        &second_of("RET", "VCC"),
    );
}

/// `nets[i].key` of a net in file order.
fn net_field(net: &str, key: &str) -> String {
    format!("nets[{}].{key}", net_index(net))
}

fn net_index(net: &str) -> usize {
    let doc = PowerNetwork::from_text(CANONICAL).unwrap();
    doc.nets.iter().position(|n| n.net == net).unwrap()
}

fn second_of(a: &str, b: &str) -> String {
    format!("nets[{}].net", net_index(a).max(net_index(b)))
}

#[test]
fn a_document_that_breaks_a_rule_is_not_written() {
    fn check(kind: ErrorKind, field: &str, change: impl FnOnce(&mut PowerNetwork)) {
        let mut doc = sample();
        change(&mut doc);
        let e = doc.to_text().expect_err(field);
        assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    }
    let foreign = our_id::mint(IdKind::PowerRail, &mut SeededIds::new(99));
    let pins = |d: &mut PowerNetwork, i: usize, f: &dyn Fn(&mut Pins)| match &mut d.devices[i].kind
    {
        DeviceKind::Source { pos, .. } | DeviceKind::Load { pos, .. } => f(pos),
        _ => unreachable!("only sources and loads are changed here"),
    };
    check(ErrorKind::Reference, "devices[0].pos.net", |d| {
        pins(d, 0, &|p| p.net = foreign)
    });
    check(ErrorKind::Value, "devices[0].pos.net", |d| {
        let refused = d.nets[4].id;
        pins(d, 0, &|p| p.net = refused)
    });
    check(ErrorKind::Value, "devices[0].pos.pins", |d| {
        pins(d, 0, &|p| p.pins.clear())
    });
    check(ErrorKind::Duplicate, "devices[0].pos.pins", |d| {
        pins(d, 0, &|p| p.pins.push("1".into()))
    });
    // pin 2 is on the return already
    check(ErrorKind::Value, "devices[0].neg.pins", |d| {
        pins(d, 0, &|p| p.pins.push("2".into()))
    });
    // a pin without its current
    check(ErrorKind::Value, "devices[3].pin_currents_ua", |d| {
        pins(d, 3, &|p| p.pins.push("7".into()))
    });
    check(ErrorKind::Duplicate, "devices[1].id", |d| {
        d.devices[1].id = d.devices[0].id
    });
    check(ErrorKind::Value, "devices[0].id", |d| {
        d.devices[0].id = foreign
    });
    check(ErrorKind::Value, "devices[1].input.efficiency_ppm", |d| {
        if let DeviceKind::Regulator { input, .. } = &mut d.devices[1].kind {
            *input = RegulatorInput::Efficiency {
                ppm: Some(1_000_001),
            };
        }
    });
    check(ErrorKind::Value, "nets[0].net", |d| d.nets[0].net.clear());
    check(ErrorKind::Value, "board", |d| d.board = Some(String::new()));
    check(ErrorKind::Value, "copper.temperature_mc", |d| {
        d.copper.temperature_mc = Some(300_001)
    });
    check(ErrorKind::Value, "copper.plating_nm", |d| {
        d.copper.plating_nm = Some(0)
    });
    // only what delivers current has a largest current
    check(ErrorKind::Value, "devices[3].max_current_ua", |d| {
        d.devices[3].max_current_ua = Some(1)
    });
    check(ErrorKind::Duplicate, "ignored[2].designator", |d| {
        d.ignored.push(part("U9"))
    });
}

#[test]
fn a_broken_rule_in_a_text_names_the_line() {
    let e = PowerNetwork::from_text(&with("-12000000", "-9999999999999999")).unwrap_err();
    let line = 1 + CANONICAL
        .lines()
        .position(|l| l.contains("-12000000"))
        .unwrap() as u32;
    assert_eq!((e.kind, e.line), (ErrorKind::Value, Some(line)), "{e}");
}

/// Every prefix of the file and every single changed byte gives a document or an error, never a panic; whatever is
/// read can be written.
#[test]
fn damaged_files_never_panic() {
    let bytes = CANONICAL.as_bytes();
    for end in 0..bytes.len() - 1 {
        assert!(
            PowerNetwork::from_bytes(&bytes[..end]).is_err(),
            "cut at {end}"
        );
    }
    for i in 0..bytes.len() {
        for b in [b'0', b'"', b'}', b',', 0xFF] {
            let mut damaged = bytes.to_vec();
            damaged[i] = b;
            if let Ok(doc) = PowerNetwork::from_bytes(&damaged) {
                doc.to_text().expect("a document that was read is valid");
            }
        }
    }
}

#[test]
fn a_pin_current_can_stay_open_and_is_listed_as_missing_once() {
    let mut doc = sample();
    let DeviceKind::Load { current, .. } = &mut doc.devices[3].kind else {
        panic!("U3 is a load")
    };
    *current = LoadCurrent::PerPin(vec![("2".into(), None), ("10".into(), None)]);
    assert_eq!(doc.devices[3].kind.missing_values(), ["pin_currents_ua"]);
    let text = doc.to_text().unwrap();
    assert!(
        text.contains(r#""pin_currents_ua": [["2", null], ["10", null]]"#),
        "{text}"
    );
    let read = PowerNetwork::from_text(&text).unwrap();
    doc.normalize();
    assert_eq!(read, doc);
    assert_eq!(read.to_text().unwrap(), text);
}

#[test]
fn a_new_document_starts_with_the_limits_marked_as_estimates() {
    let limits = PowerNetwork::new(&mut SeededIds::new(1)).limits;
    assert_eq!(limits.max_drop_ppm, Limit::Estimate(25_000)); // 2.5 %
    assert_eq!(limits.max_current_density, Limit::Estimate(30_000_000)); // 30 A/mm²
    assert_eq!(limits.max_barrel_current_ua, Limit::Estimate(800_000)); // 0.8 A
    for (about, limit) in limits.entries() {
        assert_eq!(limit, Limit::Estimate(about.value));
        assert!(!about.reason.is_empty());
    }
    assert_eq!(limits.entries().map(|(about, _)| about), LIMIT_ESTIMATES);
}

#[test]
fn estimate_confirmed_and_emptied_limits_survive_saving_unchanged() {
    // every limit in every state; the confirmed number equals the estimate and must still differ from it
    let states = |about: i64| {
        [
            Limit::Estimate(about),
            Limit::Estimate(about).confirmed(),
            Limit::Off,
        ]
    };
    let [drop, density, barrel] = LIMIT_ESTIMATES.map(|e| states(e.value));
    let mut texts = std::collections::BTreeSet::new();
    for max_drop_ppm in drop {
        for max_current_density in density {
            for max_barrel_current_ua in barrel {
                let mut doc = PowerNetwork::new(&mut SeededIds::new(1));
                doc.limits = Limits {
                    max_drop_ppm,
                    max_current_density,
                    max_barrel_current_ua,
                };
                let text = doc.to_text().unwrap();
                let read = PowerNetwork::from_text(&text).unwrap();
                assert_eq!(read, doc);
                assert_eq!(read.to_text().unwrap(), text);
                texts.insert(text);
            }
        }
    }
    assert_eq!(texts.len(), 27, "every combination has its own text");
    assert_eq!(Limit::Off.confirmed(), Limit::Off);
}

/// Every key of the file is needed: a file that lost one is refused, not completed with a guess.
#[test]
fn a_missing_key_is_refused() {
    for line in [
        "  \"board\": \"Main \\\"A\\\".PcbDoc\",\n",
        "  \"detail\": \"fine\",\n",
        "      \"max_current_ua\": null,\n",
    ] {
        let e = PowerNetwork::from_text(&with(line, "")).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Missing, "{line}: {e}");
    }
}
