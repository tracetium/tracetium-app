//! The change and the answer over a small hand-made netlist; the tools themselves are tested in `tests/it/power.rs`.

use std::sync::Arc;

use serde_json::{json, Value};
use tr_conn::{CompiledComponent, Net, Netlist, PinRef};
use tr_model::our_id::SeededIds;
use tr_pdn_tree::settings::PowerNetwork;
use tr_ui::pdn::setup::Basis;
use tr_ui::pdn::view::View;

use super::change::changed;
use super::setup_json;

/// Connector J1, regulator U1, load U2 (supply pins 1, 2 and 3), resistor R1 between `VOUT` and `VCORE`.
fn netlist() -> Netlist {
    let parts: [(&str, &[(&str, &str)]); 4] = [
        ("J1", &[("1", "VIN"), ("2", "GND")]),
        ("U1", &[("1", "VIN"), ("2", "GND"), ("3", "VOUT")]),
        (
            "U2",
            &[
                ("1", "VOUT"),
                ("2", "VOUT"),
                ("3", "VOUT"),
                ("4", "GND"),
                ("5", "SIG"),
            ],
        ),
        ("R1", &[("1", "VOUT"), ("2", "VCORE")]),
    ];
    let mut out = Netlist::default();
    for (designator, pins) in parts {
        out.components.push(CompiledComponent {
            designator: designator.into(),
            uid_path: format!("ID-{designator}"),
            uid_paths: vec![format!("ID-{designator}")],
            pins: pins
                .iter()
                .map(|(pin, net)| (pin.to_string(), Some(net.to_string())))
                .collect(),
            ..CompiledComponent::default()
        });
        for (pin, net) in pins {
            let pin = PinRef {
                designator: designator.into(),
                pin: pin.to_string(),
                name: String::new(),
                sheet: "Main.SchDoc".into(),
                electrical: None,
                object: None,
            };
            match out.nets.iter_mut().find(|n| n.name == *net) {
                Some(n) => n.pins.push(pin),
                None => out.nets.push(Net {
                    name: net.to_string(),
                    named: true,
                    pins: vec![pin],
                    identifiers: Vec::new(),
                    no_erc: false,
                }),
            }
        }
    }
    out
}

struct Setup {
    doc: PowerNetwork,
    basis: Arc<Basis>,
    ids: SeededIds,
}

impl Setup {
    fn new() -> Setup {
        let mut ids = SeededIds::new(7);
        let mut basis = Basis::default();
        basis.netlist = Arc::new(netlist());
        basis.board_nets = basis.netlist.nets.iter().map(|n| n.name.clone()).collect();
        Setup {
            doc: PowerNetwork::new(&mut ids),
            basis: Arc::new(basis),
            ids,
        }
    }

    /// A source, a regulator and a load, every value given.
    fn complete() -> Setup {
        let mut s = Setup::new();
        s.set(json!({
            "rails": [{"net": "VIN", "role": "supply"}, {"net": "VOUT", "role": "supply"},
                {"net": "GND", "role": "ground"}],
            "devices": [
                {"designator": "J1", "kind": "source", "pos": {"net": "VIN"}, "neg": {"net": "GND"},
                    "voltage_v": 12, "output_resistance_ohm": 0},
                {"designator": "U1", "kind": "regulator", "in_pos": {"net": "VIN"}, "in_neg": {"net": "GND"},
                    "out_pos": {"net": "VOUT"}, "out_neg": {"net": "GND"}, "voltage_v": 3.3,
                    "output_resistance_ohm": 0.001, "efficiency_percent": 91.5},
                {"designator": "U2", "kind": "load", "pos": {"net": "VOUT"}, "neg": {"net": "GND"},
                    "current_a": 0.35}]
        }));
        s
    }

    fn set(&mut self, args: Value) {
        self.doc = changed(&self.doc, &self.basis.netlist, &args, &mut self.ids).unwrap();
    }

    /// The message of a refused change.
    fn refused(&mut self, args: Value) -> String {
        let e = changed(&self.doc, &self.basis.netlist, &args, &mut self.ids).unwrap_err();
        e.message
    }

    fn json(&self) -> Value {
        Value::Object(setup_json(&View::new(
            "Demo.PcbDoc",
            self.doc.clone(),
            self.basis.clone(),
        )))
    }

    fn device(&self, designator: &str) -> Value {
        let all = self.json()["devices"].as_array().unwrap().clone();
        let mut own = all.into_iter().filter(|d| d["designator"] == designator);
        let found = own.next().unwrap();
        assert!(own.next().is_none(), "{designator} is there twice");
        found
    }

    fn id(&self, designator: &str) -> Value {
        self.device(designator)["id"].clone()
    }
}

#[test]
fn a_complete_setup_is_answered_in_the_units_it_was_given() {
    let s = Setup::complete();
    let j = s.json();
    assert_eq!(j["missing"], json!([]), "{j}");
    assert_eq!(j["notes"], json!([]), "{j}");
    assert_eq!(j["complete"], true);
    let (source, regulator, load) = (s.device("J1"), s.device("U1"), s.device("U2"));
    assert_eq!(source["voltage_v"], json!(12.0));
    assert_eq!(source["output_resistance_ohm"], json!(0.0));
    assert_eq!(regulator["voltage_v"], json!(3.3));
    assert_eq!(regulator["output_resistance_ohm"], json!(0.001));
    assert_eq!(regulator["efficiency_percent"], json!(91.5));
    assert_eq!(load["current_a"], json!(0.35));
    assert_eq!(
        load["pos"],
        json!({"net": "VOUT", "pins": ["1", "2", "3"]}),
        "a net alone means every pin of the part on it"
    );
}

#[test]
fn only_what_is_named_changes() {
    let mut s = Setup::complete();
    let before = s.doc.clone();
    let id = s.id("U2");
    s.set(json!({"devices": [{"id": id, "current_a": 1.25}]}));
    assert_eq!(s.device("U2")["current_a"], json!(1.25));
    assert_eq!(s.id("U2"), id);
    s.set(json!({"devices": [{"id": id, "current_a": 0.35}]}));
    assert_eq!(s.doc, before);
}

#[test]
fn an_empty_change_keeps_the_setup_as_it_is() {
    let mut s = Setup::complete();
    let before = s.doc.clone();
    s.set(json!({}));
    assert_eq!(s.doc, before);
}

#[test]
fn every_unknown_name_is_in_one_refusal() {
    let mut s = Setup::new();
    let e = s.refused(json!({
        "rails": [{"net": "VIN", "role": "supply"}, {"net": "NOPE", "role": "supply"}],
        "devices": [{"designator": "U99", "kind": "load", "pos": {"net": "NADA"}, "neg": {"net": "GND"}}]
    }));
    for name in ["NOPE", "NADA", "U99"] {
        assert!(e.contains(name), "{e}");
    }
    assert!(!e.contains("VIN"), "{e}");
}

#[test]
fn a_pin_that_is_not_there_or_on_another_net_is_refused_by_name() {
    let mut s = Setup::complete();
    let id = s.id("U2");
    let e =
        s.refused(json!({"devices": [{"id": id, "pos": {"net": "VOUT", "pins": ["1", "77"]}}]}));
    assert!(e.contains("U2") && e.contains("77"), "{e}");
    let e = s.refused(json!({"devices": [{"id": id, "pos": {"net": "VOUT", "pins": ["1", "5"]}}]}));
    assert!(e.contains("pin 5") && e.contains("SIG"), "{e}");
    let e = s.refused(json!({"devices": [{"id": id, "pos": {"net": "VIN"}}]}));
    assert!(e.contains("U2 has no pin on the net VIN"), "{e}");
}

#[test]
fn a_value_that_is_not_given_is_missing_and_never_zero() {
    let mut s = Setup::complete();
    let id = s.id("U2");
    s.set(json!({"devices": [{"id": id, "current_a": null}]}));
    assert_eq!(s.device("U2")["current_a"], Value::Null);
    let j = s.json();
    assert_eq!(j["missing"], json!(["U2: Current missing"]));
    assert_eq!(j["complete"], false);
    let e = s.refused(json!({"devices": [{"id": id, "current_a": 1e-8}]}));
    assert!(e.contains("below the smallest step"), "{e}");
    for wrong in [json!(1e300), json!("350mA"), json!(-1)] {
        s.refused(json!({"devices": [{"id": id, "current_a": wrong}]}));
    }
}

#[test]
fn currents_per_pin_replace_the_total_and_keep_the_pins_not_named() {
    let mut s = Setup::complete();
    let id = s.id("U2");
    s.set(json!({"devices": [{"id": id, "pin_currents": [{"pin": "1", "current_a": 0.1}]}]}));
    s.set(json!({"devices": [{"id": id, "pin_currents": [{"pin": "2", "current_a": 0.2}]}]}));
    let want = json!([{"pin": "1", "current_a": 0.1}, {"pin": "2", "current_a": 0.2},
        {"pin": "3", "current_a": null}]);
    let device = s.device("U2");
    assert_eq!(device["pin_currents"], want);
    assert!(device.get("current_a").is_none(), "{device}");
    // the currents follow the pins of the load
    s.set(json!({"devices": [{"id": id, "pos": {"net": "VOUT", "pins": ["2", "3"]}}]}));
    let want = json!([{"pin": "2", "current_a": 0.2}, {"pin": "3", "current_a": null}]);
    assert_eq!(s.device("U2")["pin_currents"], want);
    let e =
        s.refused(json!({"devices": [{"id": id, "pin_currents": [{"pin": "4", "current_a": 1}]}]}));
    assert!(e.contains("pin 4"), "{e}");
}

#[test]
fn a_regulator_changes_between_switching_and_linear() {
    let mut s = Setup::complete();
    let id = s.id("U1");
    s.set(json!({"devices": [{"id": id, "bias_current_a": 0.000_005}]}));
    let device = s.device("U1");
    assert_eq!(device["bias_current_a"], json!(0.000_005));
    assert!(device.get("efficiency_percent").is_none(), "{device}");
    let both = json!({"devices": [{"id": id, "bias_current_a": 0.1, "efficiency_percent": 90}]});
    assert!(s.refused(both).contains("not both"));
    let e = s.refused(json!({"devices": [{"id": id, "efficiency_percent": 101}]}));
    assert!(e.contains("not be valid"), "{e}");
}

#[test]
fn a_net_in_use_leaves_the_setup_only_with_its_devices() {
    let mut s = Setup::complete();
    for role in ["undecided", "not_power"] {
        let e = s.refused(json!({"rails": [{"net": "VOUT", "role": role}]}));
        assert!(e.contains("VOUT") && e.contains("U1 (regulator)"), "{e}");
    }
    let (u1, u2) = (s.id("U1"), s.id("U2"));
    s.set(json!({"rails": [{"net": "VOUT", "role": "undecided"}],
        "devices": [{"id": u1, "remove": true}, {"id": u2, "remove": true}]}));
    let j = s.json();
    let nets: Vec<&Value> = j["rails"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["net"])
        .collect();
    assert_eq!(nets, ["VIN", "GND"]);
    assert_eq!(j["devices"].as_array().unwrap().len(), 1);
}

#[test]
fn a_net_that_leaves_takes_its_impedance_input_along() {
    let mut s = Setup::new();
    s.set(json!({"rails": [{"net": "VCORE", "role": "supply"}, {"net": "GND", "role": "ground"}]}));
    let id = |doc: &PowerNetwork, net: &str| doc.nets.iter().find(|n| n.net == net).unwrap().id;
    let mut z = tr_pdn_tree::impedance::ImpedanceInput::new(id(&s.doc, "VCORE"));
    z.ret = Some(id(&s.doc, "GND"));
    s.doc.impedance = vec![z];
    s.set(json!({"rails": [{"net": "GND", "role": "not_power"}]}));
    assert_eq!(s.doc.impedance[0].ret, None);
    s.set(json!({"rails": [{"net": "VCORE", "role": "undecided"}]}));
    assert!(s.doc.impedance.is_empty());
}

#[test]
fn a_net_that_left_the_schematic_is_named_and_can_be_taken_out() {
    let mut s = Setup::new();
    s.set(json!({"rails": [{"net": "VCORE", "role": "supply"}]}));
    let basis = Arc::get_mut(&mut s.basis).unwrap();
    let netlist = Arc::make_mut(&mut basis.netlist);
    netlist.nets.retain(|n| n.name != "VCORE");
    let j = s.json();
    assert_eq!(j["rails"][0]["in_design"], false);
    let missing = j["missing"].as_array().unwrap();
    assert!(
        missing.contains(&json!("The design has no net VCORE")),
        "{j}"
    );
    s.refused(json!({"rails": [{"net": "VCORE", "role": "ground"}]}));
    s.set(json!({"rails": [{"net": "VCORE", "role": "undecided"}]}));
    assert_eq!(s.json()["rails"], json!([]));
}

#[test]
fn the_same_device_is_not_added_twice() {
    let mut s = Setup::complete();
    let load =
        json!({"designator": "U2", "kind": "load", "pos": {"net": "VOUT"}, "neg": {"net": "GND"}});
    let e = changed(
        &s.doc,
        &s.basis.netlist,
        &json!({"devices": [load]}),
        &mut s.ids,
    )
    .unwrap_err();
    assert!(e.message.contains("U2 (load) is on these nets already"));
    assert!(e.hint.unwrap().contains(s.id("U2").as_str().unwrap()));
}

#[test]
fn a_terminal_needs_a_net_of_the_setup_and_fields_of_its_kind() {
    let mut s = Setup::complete();
    let mut series = json!({"designator": "R1", "kind": "series", "a": {"net": "VOUT"}, "b": {"net": "VCORE"},
        "resistance_ohm": 0.01, "drop_v": 0});
    let e = s.refused(json!({"devices": [series]}));
    assert!(e.contains("VCORE is not in the setup"), "{e}");
    let rails = json!([{"net": "VCORE", "role": "supply"}]);
    s.set(json!({"rails": rails, "devices": [series]}));
    assert_eq!(s.device("R1")["resistance_ohm"], json!(0.01));
    series["current_a"] = json!(1);
    let e = s.refused(json!({"devices": [series]}));
    assert!(e.contains("current_a does not belong to a series"), "{e}");
}

#[test]
fn another_kind_drops_the_values_and_terminals_of_the_old_one() {
    let mut s = Setup::complete();
    let id = s.id("J1");
    let e = s.refused(json!({"devices": [{"id": id, "kind": "load"}]}));
    assert!(e.contains("pos is missing"), "{e}");
    s.set(json!({"devices": [{"id": id, "kind": "load", "pos": {"net": "VIN"}, "neg": {"net": "GND"}}]}));
    let device = s.device("J1");
    assert_eq!(
        (&device["kind"], &device["current_a"]),
        (&json!("load"), &Value::Null)
    );
    assert!(device.get("voltage_v").is_none(), "{device}");
}

#[test]
fn a_limit_is_an_estimate_until_it_is_set_or_confirmed() {
    let mut s = Setup::new();
    let estimate = s.json()["limits"].clone();
    for (name, value) in [
        ("max_drop_percent", 2.5),
        ("max_current_density_a_per_mm2", 30.0),
        ("max_hole_current_a", 0.8),
    ] {
        assert_eq!(estimate[name]["value"], json!(value));
        assert_eq!(estimate[name]["state"], "estimate");
        assert!(estimate[name]["reason"].is_string());
    }
    s.set(
        json!({"limits": {"max_drop_percent": 3, "max_hole_current_a": "confirm",
        "max_current_density_a_per_mm2": "off"}}),
    );
    let limits = s.json()["limits"].clone();
    assert_eq!(
        limits["max_drop_percent"],
        json!({"value": 3.0, "state": "set"})
    );
    assert_eq!(
        limits["max_hole_current_a"],
        json!({"value": 0.8, "state": "set"})
    );
    let off = &limits["max_current_density_a_per_mm2"];
    assert_eq!(*off, json!({"value": null, "state": "off"}));
    s.refused(json!({"limits": {"max_current_density_a_per_mm2": "confirm"}}));
    for wrong in [json!(0), json!(-1), json!(null), json!("many"), json!(true)] {
        s.refused(json!({"limits": {"max_drop_percent": wrong}}));
    }
    s.set(
        json!({"limits": {"max_drop_percent": "estimate", "max_hole_current_a": "estimate",
        "max_current_density_a_per_mm2": "estimate"}}),
    );
    assert_eq!(s.json()["limits"], estimate);
}

#[test]
fn a_new_setup_says_what_it_needs() {
    let j = Setup::new().json();
    assert_eq!(j["rails"], json!([]));
    assert_eq!(j["complete"], false);
    assert_eq!(j["missing"], json!(["No supply net is ticked"]));
}

#[test]
fn a_rail_tells_its_voltage_and_an_open_current_is_only_a_lower_bound() {
    let mut s = Setup::complete();
    let basis = Arc::get_mut(&mut s.basis).unwrap();
    basis.board_nets.remove("VIN");
    let rail = |s: &Setup, net: &str| {
        let j = s.json();
        let rails = j["rails"].as_array().unwrap().clone();
        rails.into_iter().find(|r| r["net"] == net).unwrap()
    };
    let vout = rail(&s, "VOUT");
    assert_eq!(
        (&vout["voltage_v"], &vout["on_board"]),
        (&json!(3.3), &json!(true))
    );
    assert_eq!(vout["current"]["total_a"], json!(0.35));
    assert_eq!(vout["current"]["available_a"], Value::Null);
    // 0.35 A × 3.3 V / 91.5 % / 12 V
    let vin = rail(&s, "VIN");
    let input = vin["current"]["total_a"].as_f64().unwrap();
    assert!((input - 0.105_191).abs() < 2e-6, "{vin}");
    assert_eq!(vin["on_board"], false);

    let (u1, u2) = (s.id("U1"), s.id("U2"));
    s.set(json!({"devices": [{"id": u1, "max_current_a": 2}, {"id": u2, "current_a": null}]}));
    let current = rail(&s, "VOUT")["current"].clone();
    assert_eq!(current["at_least_a"], json!(0.0));
    assert!(current.get("total_a").is_none(), "{current}");
    assert_eq!(
        (&current["unknown"], &current["available_a"]),
        (&json!(["U2"]), &json!(2.0))
    );
}

#[test]
fn an_ignored_part_loses_its_devices_and_a_device_ends_the_ignoring() {
    let mut s = Setup::complete();
    s.set(json!({"ignore": ["U2"]}));
    let j = s.json();
    assert_eq!(j["ignored"], json!(["U2"]));
    assert_eq!(j["devices"].as_array().unwrap().len(), 2);
    s.set(
        json!({"devices": [{"designator": "U2", "kind": "load", "pos": {"net": "VOUT"},
        "neg": {"net": "GND"}}]}),
    );
    assert_eq!(s.json()["ignored"], json!([]));
    s.set(json!({"ignore": ["U2"]}));
    s.set(json!({"unignore": ["U2"]}));
    assert_eq!(s.json()["ignored"], json!([]));
    assert!(s.refused(json!({"ignore": ["X1"]})).contains("X1"));
    assert!(s.refused(json!({"unignore": ["X2"]})).contains("X2"));
}

#[test]
fn copper_data_keeps_an_assumed_temperature_marked() {
    let mut s = Setup::new();
    let assumed = json!({"temperature_c": 20.0, "temperature_assumed": true, "plating_um": null});
    assert_eq!(s.json()["copper"], assumed);
    s.set(json!({"copper": {"temperature_c": 60, "plating_um": 25}, "detail": "fine"}));
    let j = s.json();
    assert_eq!(
        j["copper"],
        json!({"temperature_c": 60.0, "temperature_assumed": false, "plating_um": 25.0})
    );
    assert_eq!(j["detail"], "fine");
    s.set(json!({"copper": {"temperature_c": null, "plating_um": null}}));
    assert_eq!(s.json()["copper"], assumed);
    s.refused(json!({"copper": {"plating_um": 0}}));
}
