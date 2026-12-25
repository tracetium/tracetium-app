//! The impedance tools through the MCP session (docs/pdn-ui.md, section 4) on the sample board with a supply area over
//! a ground area: regulator U2, load U1, C1 of 10 µF, C2 to C4 of 100 nF and C5, which is not fitted.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tr_mcp::pump::{Input, Pump};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

const SETUP: &str = "PowerPlanes.TrPdn";

struct Client {
    app: TracetiumApp,
    server: Server,
    dir: PathBuf,
}

fn line(id: u64, name: &str, args: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
        .to_string()
}

impl Client {
    /// The board with P3V3 as a supply and GND as a ground.
    fn new(tag: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-pdnz-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = tr_io_refeda::sample::write_power_planes_project(&dir).unwrap();
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            dir,
        };
        c.app.autosave.suspended = true;
        c.ok(
            "open_project",
            json!({"path": project.display().to_string()}),
        );
        c.ok(
            "power_set_setup",
            json!({"rails": [{"net": "P3V3", "role": "supply"}, {"net": "GND", "role": "ground"}]}),
        );
        c
    }

    fn call(&mut self, name: &str, args: Value) -> Result<Value, Value> {
        let answer = self.server.handle(&mut self.app, &line(1, name, args));
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        if let Some(refused) = answer.get("error") {
            return Err(refused.clone());
        }
        let data = answer["result"]["structuredContent"].clone();
        match answer["result"]["isError"] == false {
            true => Ok(data),
            false => Err(data),
        }
    }

    fn ok(&mut self, name: &str, args: Value) -> Value {
        self.call(name, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn refused(&mut self, name: &str, args: Value) -> String {
        let e = self.call(name, args).unwrap_err();
        e["message"].as_str().unwrap().to_string()
    }

    fn get(&mut self) -> Value {
        self.ok("power_get_impedance", json!({}))
    }

    /// Every value: C1 5 mΩ and 1 nH, C2 to C4 20 mΩ and 0.5 nH, target 82.5 mΩ.
    fn give_all(&mut self) -> Value {
        self.ok(
            "power_set_impedance",
            json!({"rail": "P3V3", "load": "U1", "loss_tangent": 0.02,
                "target": {"supply_v": 3.3, "ripple_percent": 5, "step_a": 2},
                "capacitors": [{"designators": ["C1"], "esr_ohm": 0.005, "esl_nh": 1},
                    {"designators": ["C2", "C3", "C4"], "esr_ohm": 0.02, "esl_nh": 0.5}]}),
        )
    }

    fn run(&mut self, more: Value) -> Value {
        let mut args = json!({"rail": "P3V3"});
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        self.ok("power_run_impedance", args)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is no number"))
}

#[test]
fn reading_shows_the_choices_and_makes_nothing() {
    let mut c = Client::new("read");
    let r = c.get();
    assert_eq!(
        (&r["rail"], &r["returns"]),
        (&json!("P3V3"), &json!(["GND"]))
    );
    assert_eq!(
        r["missing"],
        json!(["Choose the load the rail is seen from"])
    );
    let nothing = [
        &r["result"],
        &r["proposal"],
        &r["load"],
        &r["eps_r"],
        &r["target"]["ohm"],
    ];
    assert_eq!(nothing, [&Value::Null; 5]);
    assert_eq!(
        (&r["board_read"], &r["capacitors"]),
        (&json!(false), &json!([]))
    );
    assert!(r["parts"].as_array().unwrap().contains(&json!("U1")), "{r}");
    assert!(r["model"].as_str().unwrap().contains("rectangle"));
    assert!(r["beta"].as_str().unwrap().contains("measured board"));
    let setup = c.ok("power_get_setup", json!({}));
    assert_eq!(setup["impedance"], json!([]));
    let e = c.refused("power_get_impedance", json!({"rail": "GND"}));
    assert!(e.contains("GND is no supply"), "{e}");
}

/// The first run reads the board; without the values it does not have there is no number.
#[test]
fn a_missing_value_is_named_and_nothing_is_calculated() {
    let mut c = Client::new("missing");
    let e = c.refused("power_run_impedance", json!({"rail": "P3V3"}));
    assert!(e.contains("Choose the load"), "{e}");
    c.ok("power_set_impedance", json!({"rail": "P3V3", "load": "U1"}));
    let r = c.run(json!({}));
    assert_eq!(
        (&r["result"], &r["board_read"]),
        (&Value::Null, &json!(true))
    );
    let missing = r["missing"].to_string();
    for text in ["Loss tangent", "C1, C2, C3, C4: ESR, ESL missing"] {
        assert!(missing.contains(text), "{text}: {missing}");
    }
    // the board gives the capacitance and says how it was known
    let first = &r["capacitors"][0];
    assert_eq!(
        (
            &first["designators"],
            &first["capacitance_uf"],
            &first["esr_ohm"]
        ),
        (&json!(["C1"]), &json!(10.0), &Value::Null)
    );
    assert_eq!(first["from_user"], json!([]));
    assert!(!first["evidence"].as_str().unwrap().is_empty());
    let e = c.refused("power_run_impedance", json!({"rail": "P3V3"}));
    assert!(
        e.contains("Loss tangent") && e.contains("C1, C2, C3, C4: ESR"),
        "{e}"
    );
}

/// Worked out here, without the calculation: at 10 kHz the parts are in parallel, each a series R, L and C, and a few
/// nanohenries of connection are nothing.
#[test]
fn the_numbers_are_those_of_the_parts_in_parallel_at_the_low_end() {
    let mut c = Client::new("numbers");
    let set = c.give_all();
    assert_eq!(set["target"]["ohm"], json!(0.0825));
    let r = c.run(json!({"at_hz": [10_000, 20_000]}));
    let got = &r["result"];
    for (i, f) in [(0, 1e4), (1, 2e4)] {
        let w = 2.0 * std::f64::consts::PI * f;
        let (mut g, mut b) = (0.0, 0.0);
        for (n, c, r, l) in [(1.0, 10e-6, 0.005, 1e-9), (3.0, 100e-9, 0.02, 0.5e-9)] {
            let x: f64 = w * l - 1.0 / (w * c);
            g += n * r / (r * r + x * x);
            b -= n * x / (r * r + x * x);
        }
        let want = 1.0 / g.hypot(b);
        let ohm = number(&got["at"][i]["ohm"]);
        assert!(
            (ohm / want - 1.0).abs() < 0.005,
            "{f} Hz: {ohm}, not {want}"
        );
        // a capacitor: a quarter turn behind
        assert!((number(&got["at"][i]["phase_deg"]) + 90.0).abs() < 2.0);
    }
    assert_eq!(got["outdated"], false);
    assert_eq!(got["capacitors"], json!(["C1", "C2", "C3", "C4"]));
    assert!(got["seen_from"].as_str().unwrap().starts_with("U1 pin"));
    let above = got["above_target"].as_array().unwrap();
    assert_eq!(number(&above[0]["from_hz"]), 1e4);
    let kinds: Vec<&str> = got["resonances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"peak") && kinds.contains(&"dip"),
        "{kinds:?}"
    );
    // the same as what the panel holds
    let runs = c.app.pdn.runs.impedance.values().next().unwrap();
    let worst = runs
        .answer
        .as_ref()
        .unwrap()
        .swept
        .as_ref()
        .unwrap()
        .sweep
        .worst();
    let highest = number(&got["highest"]["ohm"]);
    assert!((highest / worst.z.norm() - 1.0).abs() < 1e-5);
    let e = c.refused("power_get_impedance", json!({"at_hz": [5]}));
    assert!(e.contains("outside the calculated range"), "{e}");
}

#[test]
fn a_changed_value_marks_the_result_and_is_one_undo_step() {
    let mut c = Client::new("undo");
    c.give_all();
    c.run(json!({}));
    let change =
        json!({"rail": "P3V3", "capacitors": [{"designators": ["C2", "C3"], "esr_ohm": 0.03}]});
    let r = c.ok("power_set_impedance", change.clone());
    assert_eq!(
        (&r["changed"], &r["undo"], &r["result"]["outdated"]),
        (&json!(true), &json!("Change Impedance Input"), &json!(true))
    );
    let c2 = r["given_capacitors"].as_array().unwrap();
    let c2 = c2.iter().find(|p| p["designator"] == "C2").unwrap();
    // what the call does not name stays
    assert_eq!((&c2["esr_ohm"], &c2["esl_nh"]), (&json!(0.03), &json!(0.5)));
    let again = c.ok("power_set_impedance", change);
    assert_eq!(
        (&again["changed"], &again["undo"]),
        (&json!(false), &Value::Null)
    );
    c.ok("undo", json!({"document": SETUP}));
    let back = c.get();
    assert_eq!(back["result"]["outdated"], false);
    // a value taken back is open again
    let r = c.ok(
        "power_set_impedance",
        json!({"rail": "P3V3", "loss_tangent": null}),
    );
    assert!(r["missing"].to_string().contains("Loss tangent"), "{r}");
    c.ok("undo", json!({"document": SETUP}));
    c.ok("save", json!({"document": SETUP}));
    let file = std::fs::read_to_string(c.dir.join("PowerPlanes").join(SETUP)).unwrap();
    assert!(file.contains("\"impedance\""));
}

#[test]
fn an_unknown_name_is_refused_and_nothing_changes() {
    let mut c = Client::new("refused");
    let before = c.give_all();
    for (more, text) in [
        (json!({"load": "U9"}), "no component U9"),
        (json!({"return": "P3V3"}), "P3V3 is no ground"),
        (json!({"load_pin": "77"}), "U1 has no pin 77 on P3V3"),
        (
            json!({"capacitors": [{"designators": ["C1", "C77"], "esr_ohm": 1}]}),
            "no component C77",
        ),
        (
            json!({"regulators": [{"designator": "U2", "remove": true}]}),
            "U2 is not among",
        ),
        (
            json!({"loss_tangent": "low"}),
            "loss_tangent must be a number",
        ),
        (json!({"load": 5}), "load must be a name"),
        (
            json!({"f_min_hz": 1.5}),
            "f_min_hz: 1.5 is not a whole number",
        ),
        (
            json!({"capacitors": [{"designators": ["U1"], "capacitance_uf": 100}]}),
            "U1 is the load and has values as a capacitor",
        ),
        (
            json!({"regulators": [{"designator": "U2"}],
                "capacitors": [{"designators": ["U2"], "capacitance_uf": 100}]}),
            "U2 is a regulator and has values as a capacitor",
        ),
        (
            json!({"f_min_hz": 100, "f_max_hz": 10}),
            "highest frequency",
        ),
        (json!({"target": {"step_a": 0}}), "step_a must be above 0"),
    ] {
        let mut args = more.clone();
        args["rail"] = json!("P3V3");
        args["eps_r"] = json!(4);
        let e = c.refused("power_set_impedance", args);
        assert!(e.contains(text), "{more}: {e}");
        let now = c.get();
        for key in [
            "load",
            "return",
            "eps_r",
            "given_capacitors",
            "regulators",
            "target",
        ] {
            assert_eq!(now[key], before[key], "{more}: {key}");
        }
    }
}

/// Only an ESR does not make a part a capacitor, and the answer says that it is not calculated.
#[test]
fn values_of_a_part_that_is_no_capacitor_are_told() {
    let mut c = Client::new("unused");
    c.give_all();
    let more = json!({"rail": "P3V3", "capacitors": [{"designators": ["U2"], "esr_ohm": 0.01}]});
    c.ok("power_set_impedance", more);
    let r = c.run(json!({}));
    let notes = r["notes"].to_string();
    assert!(
        notes.contains("does not show a capacitor there: U2."),
        "{notes}"
    );
    assert_eq!(r["result"]["capacitors"], json!(["C1", "C2", "C3", "C4"]));
}

#[test]
fn another_load_lets_its_pin_go_and_entries_can_be_removed() {
    let mut c = Client::new("entries");
    c.give_all();
    let pin = c.ok("power_get_setup", json!({}));
    assert_eq!(
        pin["impedance"],
        json!([{"rail": "P3V3", "return": "GND", "load": "U1"}])
    );
    let r = c.ok(
        "power_set_impedance",
        json!({"rail": "P3V3", "load_pin": "1",
            "regulators": [{"designator": "U2", "output_resistance_ohm": 0.01, "output_inductance_nh": 20}],
            "candidates": [{"name": "1u", "capacitance_uf": 1, "esr_ohm": 0.01, "esl_nh": 0.4}]}),
    );
    assert_eq!(r["load_pin"], "1");
    assert_eq!(r["regulators"][0]["output_inductance_nh"], json!(20.0));
    assert_eq!(r["candidates"][0]["capacitance_uf"], json!(1.0));
    let r = c.ok(
        "power_set_impedance",
        json!({"rail": "P3V3", "load": "U2", "regulators": [{"designator": "U2", "remove": true}],
            "candidates": [{"name": "1u", "remove": true}]}),
    );
    assert_eq!(
        (
            &r["load"],
            &r["load_pin"],
            &r["regulators"],
            &r["candidates"]
        ),
        (&json!("U2"), &Value::Null, &json!([]), &json!([]))
    );
}

#[test]
fn a_net_taken_out_says_that_its_impedance_input_goes() {
    let mut c = Client::new("dropped");
    c.give_all();
    let r = c.ok(
        "power_set_setup",
        json!({"rails": [{"net": "P3V3", "role": "undecided"}]}),
    );
    assert_eq!(
        (&r["impedance_dropped"], &r["impedance"]),
        (&json!(["P3V3"]), &json!([]))
    );
    c.ok("undo", json!({"document": SETUP}));
    assert_eq!(c.get()["load"], "U1");
    let r = c.ok("power_set_setup", json!({"detail": "fine"}));
    assert_eq!(r["impedance_dropped"], json!([]));
}

#[test]
fn a_proposal_names_part_and_place_and_changes_nothing() {
    let mut c = Client::new("propose");
    c.give_all();
    let e = c.refused("power_propose_capacitors", json!({"rail": "P3V3"}));
    assert!(e.contains("Calculate the impedance first"), "{e}");
    // up to 5 MHz one more part does it
    let more = json!({"rail": "P3V3", "f_min_hz": 100_000, "f_max_hz": 5_000_000,
        "capacitors": [{"designators": ["C2"], "left_out": true}]});
    c.ok("power_set_impedance", more);
    let r = c.run(json!({}));
    assert_eq!(r["proposal_missing"], json!([]));
    assert_eq!(
        r["free_places"],
        json!(["C2 (left out)", "C5 (not fitted)"])
    );
    let depth = c.app.project.as_mut().unwrap().boards["PowerPlanes.PcbDoc"]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth();
    let r = c.ok("power_propose_capacitors", json!({"rail": "P3V3"}));
    let p = &r["proposal"];
    assert_eq!(p["outdated"], false);
    let held = c.app.pdn.runs.impedance.values().next().unwrap();
    let held = held.proposal.clone().unwrap();
    assert_eq!(p["target_met"], json!(held.design.met));
    let add = p["add"].as_array().unwrap();
    assert_eq!(add.len(), held.design.added.len());
    for a in add {
        assert!(["C2", "C5"].contains(&a["place"].as_str().unwrap()), "{a}");
        assert!(a["reason"].as_str().unwrap().contains("Resonance"));
    }
    let ed = &c.app.project.as_mut().unwrap().boards["PowerPlanes.PcbDoc"];
    assert_eq!(ed.as_ref().unwrap().ed.undo_depth(), depth);
    // the next step back is the user's last value, not the proposal
    let u = c.ok("undo", json!({"document": SETUP}));
    assert_eq!(u["undone"], "Change Impedance Input");
}

#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Out {
    fn lines(&self) -> Vec<Value> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

/// In the window the calculation runs on its worker: the frame that starts it answers nothing.
#[test]
fn in_the_window_the_answer_comes_from_a_later_frame_and_a_cancel_is_told() {
    let mut c = Client::new("pump");
    c.give_all();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let mut pump = Pump::new(rx, Box::new(out.clone()));
    let send = |id, name: &str, args| tx.send(Input::Line(line(id, name, args))).unwrap();
    send(1, "power_run_impedance", json!({"rail": "P3V3"}));
    pump.frame(&mut c.app);
    assert!(out.lines().is_empty());
    assert!(c.app.cancel_power_analysis());
    pump.frame(&mut c.app);
    let told = &out.lines()[0]["result"];
    assert_eq!(told["isError"], true);
    assert!(
        told.to_string().contains("cancelled in the window"),
        "{told}"
    );

    send(2, "power_run_impedance", json!({"rail": "P3V3"}));
    send(3, "power_get_impedance", json!({}));
    for _ in 0..6000 {
        pump.frame(&mut c.app);
        if out.lines().len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let all = out.lines();
    assert_eq!((&all[1]["id"], &all[2]["id"]), (&json!(2), &json!(3)));
    let data = |v: &Value| v["result"]["structuredContent"]["result"].clone();
    assert_eq!(data(&all[1])["outdated"], false);
    assert_eq!(data(&all[1]), data(&all[2]));
}
