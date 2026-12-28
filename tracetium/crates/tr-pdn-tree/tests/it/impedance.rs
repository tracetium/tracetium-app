//! The impedance input in the document and its file: old files keep their bytes, one text, strict reading.
use tr_model::our_id::{self, IdKind, SeededIds};
use tr_pdn_tree::edit;
use tr_pdn_tree::impedance::{
    CandidatePart, CapacitorValues, DielectricValues, ImpedanceInput, OutputModel, Target,
};
use tr_pdn_tree::settings::{ComponentRef, ErrorKind, NetRole, PowerNetwork};

/// A version 1 file as every program before this one writes it.
const OLD: &str = r#"{
  "format": "tracetium-pdn",
  "version": 1,
  "id": "pdn_50f5647d2380309d432a5cd27a6b13a1",
  "board": "Main.PcbDoc",
  "limits": {
    "max_drop_ppm": {
      "estimate": 25000
    },
    "max_current_density": null,
    "max_barrel_current_ua": null
  },
  "copper": {
    "temperature_mc": null,
    "plating_nm": 25000
  },
  "detail": "normal",
  "nets": [
    {
      "id": "prl_19bb512052f09f64c7ace7416bba95ea",
      "net": "P3V3",
      "role": "supply"
    },
    {
      "id": "prl_57292b783b1ac976f50c98db4db2062a",
      "net": "GND",
      "role": "ground"
    }
  ],
  "devices": [],
  "ignored": []
}
"#;

/// What [`stated`] adds to [`OLD`].
const ADDED: &str = r#",
  "impedance": [
    {
      "supply": "prl_19bb512052f09f64c7ace7416bba95ea",
      "return": "prl_57292b783b1ac976f50c98db4db2062a",
      "load": {
        "designator": "U1",
        "source_key": "\\KEYU1"
      },
      "load_pin": "7",
      "regulators": [
        {
          "component": {
            "designator": "U2",
            "source_key": null
          },
          "r_uohm": 5000,
          "l_fh": null
        }
      ],
      "dielectric": {
        "eps_r_ppm": 4200000,
        "loss_tangent_ppm": null
      },
      "capacitors": [
        {
          "component": {
            "designator": "C1",
            "source_key": null
          },
          "c_ff": 100000000,
          "esr_uohm": 12000,
          "esl_fh": 400000,
          "left_out": false
        },
        {
          "component": {
            "designator": "C2",
            "source_key": null
          },
          "c_ff": null,
          "esr_uohm": null,
          "esl_fh": null,
          "left_out": true
        }
      ],
      "target": {
        "supply_uv": null,
        "ripple_ppm": 50000,
        "step_ua": 2000000
      },
      "f_min_hz": 1000,
      "f_max_hz": null
    }
  ]
}
"#;

fn new_text() -> String {
    let old = OLD.strip_suffix("\n}\n").unwrap();
    format!("{old}{ADDED}").replace("\"version\": 1", "\"version\": 2")
}

fn part(designator: &str) -> ComponentRef {
    ComponentRef {
        designator: designator.into(),
        source_key: None,
    }
}

fn values(designator: &str) -> CapacitorValues {
    CapacitorValues {
        component: part(designator),
        c_ff: None,
        esr_uohm: None,
        esl_fh: None,
        left_out: false,
    }
}

fn stated() -> PowerNetwork {
    let mut doc = PowerNetwork::from_text(OLD).unwrap();
    let id = |net: &str| doc.nets.iter().find(|n| n.net == net).unwrap().id;
    let mut z = ImpedanceInput::new(id("P3V3"));
    z.ret = Some(id("GND"));
    z.load = Some(ComponentRef {
        designator: "U1".into(),
        source_key: Some("\\KEYU1".into()),
    });
    z.load_pin = Some("7".into());
    z.regulators = vec![OutputModel {
        component: part("U2"),
        r_uohm: Some(5_000),
        l_fh: None,
    }];
    z.dielectric = DielectricValues {
        eps_r_ppm: Some(4_200_000),
        loss_tangent_ppm: None,
    };
    // out of order on purpose
    z.capacitors = vec![
        CapacitorValues {
            left_out: true,
            ..values("C2")
        },
        CapacitorValues {
            c_ff: Some(100_000_000),
            esr_uohm: Some(12_000),
            esl_fh: Some(400_000),
            ..values("C1")
        },
    ];
    z.target = Target {
        supply_uv: None,
        ripple_ppm: Some(50_000),
        step_ua: Some(2_000_000),
    };
    z.f_min_hz = Some(1_000);
    doc.impedance = vec![z];
    doc
}

#[test]
fn a_file_without_an_impedance_input_keeps_its_bytes() {
    let mut doc = PowerNetwork::from_bytes(OLD.as_bytes()).unwrap();
    assert!(doc.impedance.is_empty());
    assert_eq!(doc.to_text().unwrap(), OLD);
    // given and taken back again: the text an older program reads
    let with = stated();
    doc.impedance = with.impedance;
    assert_ne!(doc.to_text().unwrap(), OLD);
    doc.impedance.clear();
    assert_eq!(doc.to_text().unwrap(), OLD);
}

#[test]
fn the_input_has_one_text_and_reads_back() {
    let text = stated().to_text().unwrap();
    assert_eq!(text, new_text());
    let read = PowerNetwork::from_text(&text).unwrap();
    let mut built = stated();
    built.normalize();
    assert_eq!(read, built);
    assert_eq!(read.to_text().unwrap(), text);
}

fn refused(from: &str, to: &str, kind: ErrorKind, field: &str) {
    let text = new_text();
    assert_eq!(text.matches(from).count(), 1, "{from}");
    let e = PowerNetwork::from_text(&text.replace(from, to)).expect_err(to);
    assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    assert!(e.line.is_some(), "{e}");
}

#[test]
fn wrong_texts_are_refused_with_their_place() {
    use ErrorKind::*;
    let two = "\"version\": 2";
    // the key came with version 2
    refused(two, "\"version\": 1", UnknownField, "impedance");
    refused(two, "\"version\": 4", Version, "version");
    refused("\"load_pin\": \"7\",", "", Missing, "impedance[0]");
    let at = |end: &str| format!("impedance[0].{end}");
    refused(
        "\"load_pin\": \"7\"",
        "\"load_pin\": \"\"",
        Value,
        &at("load_pin"),
    );
    refused(
        "\"left_out\": true",
        "\"left_out\": 1",
        Type,
        &at("capacitors[1].left_out"),
    );
    refused(
        "\"c_ff\": 100000000",
        "\"c_ff\": 0",
        Value,
        &at("capacitors[0].c_ff"),
    );
    refused(
        "\"esr_uohm\": 12000",
        "\"esr_uohm\": 0.5",
        Type,
        &at("capacitors[0].esr_uohm"),
    );
    refused(
        "\"designator\": \"C2\"",
        "\"designator\": \"C1\"",
        Duplicate,
        &at("capacitors[1].component.designator"),
    );
    refused(
        "\"eps_r_ppm\": 4200000",
        "\"eps_r_ppm\": 999999",
        Value,
        &at("dielectric.eps_r_ppm"),
    );
    refused(
        "\"f_max_hz\": null",
        "\"f_max_hz\": 1000",
        Value,
        &at("f_max_hz"),
    );
    refused(
        "\"ripple_ppm\": 50000",
        "\"ripple_ppm\": 50000, \"ohm\": 1",
        UnknownField,
        &at("target.ohm"),
    );
    refused(
        "\"return\": \"prl_57292b783b1ac976f50c98db4db2062a\"",
        "\"return\": \"prl_19bb512052f09f64c7ace7416bba95ea\"",
        Value,
        &at("return"),
    );
    refused(
        "\"return\": \"prl_57292b783b1ac976f50c98db4db2062a\"",
        "\"return\": \"prl_a356be306e9b126d812e6299272e6df0\"",
        Reference,
        &at("return"),
    );
}

#[test]
fn a_document_that_breaks_a_rule_is_not_written() {
    let check = |kind, field: &str, change: &dyn Fn(&mut PowerNetwork)| {
        let mut doc = stated();
        change(&mut doc);
        let e = doc.to_text().expect_err(field);
        assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    };
    let foreign = our_id::mint(IdKind::PowerRail, &mut SeededIds::new(99));
    check(ErrorKind::Reference, "impedance[0].supply", &|d| {
        d.impedance[0].supply = foreign
    });
    check(ErrorKind::Duplicate, "impedance[1].supply", &|d| {
        let same = d.impedance[0].clone();
        d.impedance.push(same)
    });
    check(ErrorKind::Value, "impedance[0].supply", &|d| {
        let mut nets = d.nets.iter_mut();
        nets.find(|n| n.net == "P3V3").unwrap().role = NetRole::NotPower;
    });
    check(ErrorKind::Value, "impedance[0].regulators[0].l_fh", &|d| {
        d.impedance[0].regulators[0].l_fh = Some(-1)
    });
}

#[test]
fn a_net_taken_out_takes_its_input_along() {
    let mut doc = stated();
    edit::drop_net(&mut doc, "GND", false);
    assert_eq!(doc.impedance[0].ret, None);
    assert_eq!(doc.impedance[0].capacitors.len(), 2, "the values stay");
    doc.validate().unwrap();
    // refused as a power net: the document still names the net, its input goes
    edit::drop_net(&mut doc, "P3V3", true);
    assert!(doc.impedance.is_empty());
    doc.validate().unwrap();
}

/// A net that changes its role is no supply or no return any more.
#[test]
fn a_changed_role_lets_go_of_the_net() {
    let ids = &mut SeededIds::new(1);
    let mut doc = stated();
    doc.set_net("P3V3", NetRole::Supply, ids);
    doc.set_net("GND", NetRole::Ground, ids);
    assert_eq!(doc.impedance, stated().impedance, "the same role again");
    doc.set_net("GND", NetRole::Supply, ids);
    assert_eq!(doc.impedance[0].ret, None);
    doc.set_net("P3V3", NetRole::Ground, ids);
    assert!(doc.impedance.is_empty());
}

fn with_candidates() -> PowerNetwork {
    let candidate = |name: &str, c_ff| CandidatePart {
        name: name.into(),
        c_ff,
        esr_uohm: Some(8_000),
        esl_fh: None,
    };
    let mut doc = stated();
    doc.impedance[0].candidates =
        vec![candidate("1u", Some(1_000_000_000)), candidate("10n", None)];
    doc
}

/// Parts for the proposal are a key of version 3, written only when there is one.
#[test]
fn candidates_make_a_version_3_file() {
    let entries = r#""f_max_hz": null,
      "candidates": [
        {
          "name": "10n",
          "c_ff": null,
          "esr_uohm": 8000,
          "esl_fh": null
        },
        {
          "name": "1u",
          "c_ff": 1000000000,
          "esr_uohm": 8000,
          "esl_fh": null
        }
      ]"#;
    let text = new_text()
        .replace("\"version\": 2", "\"version\": 3")
        .replace("\"f_max_hz\": null", entries);
    let mut doc = with_candidates();
    assert_eq!(doc.to_text().unwrap(), text);
    let read = PowerNetwork::from_text(&text).unwrap();
    assert_eq!(read.to_text().unwrap(), text);
    // taken away again: the file of version 2
    doc.impedance[0].candidates.clear();
    assert_eq!(doc.to_text().unwrap(), new_text());
    let refused = |from: &str, to: &str, kind, field: &str| {
        let e = PowerNetwork::from_text(&text.replace(from, to)).expect_err(to);
        assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    };
    let v3 = "\"version\": 3";
    refused(
        v3,
        "\"version\": 2",
        ErrorKind::UnknownField,
        "impedance[0].candidates",
    );
    let name = |i| format!("impedance[0].candidates[{i}].name");
    refused("\"10n\"", "\"1u\"", ErrorKind::Duplicate, &name(1));
    refused("\"10n\"", "\"\"", ErrorKind::Value, &name(0));
    refused(
        "1000000000",
        "0",
        ErrorKind::Value,
        "impedance[0].candidates[1].c_ff",
    );
}

#[test]
fn a_pin_needs_its_load() {
    let mut doc = stated();
    doc.impedance[0].load = None;
    let e = doc.to_text().unwrap_err();
    assert_eq!(
        (e.kind, e.field.as_str()),
        (ErrorKind::Value, "impedance[0].load_pin")
    );
}

/// Every prefix and every single changed byte gives a document or an error, never a panic; whatever is read can be
/// written.
#[test]
fn damaged_files_never_panic() {
    let text = with_candidates().to_text().unwrap();
    let bytes = text.as_bytes();
    for end in OLD.len() - 3..bytes.len() - 1 {
        assert!(PowerNetwork::from_bytes(&bytes[..end]).is_err(), "{end}");
    }
    for i in OLD.len() - 3..bytes.len() {
        for b in [b'0', b'"', b'}', b',', b'-', 0xFF] {
            let mut damaged = bytes.to_vec();
            damaged[i] = b;
            if let Ok(doc) = PowerNetwork::from_bytes(&damaged) {
                doc.to_text().expect("a document that was read is valid");
            }
        }
    }
}
