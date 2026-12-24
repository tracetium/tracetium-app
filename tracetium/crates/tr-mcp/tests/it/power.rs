//! `power_get_setup` and `power_set_setup` through the MCP session (docs/pdn-ui.md, section 4), and the setup in
//! `save`, `undo` and `redo`. The synthetic board has the connectors J1 and J2, each with VIN and GND.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_ui::TracetiumApp;

const PRO: &str = include_str!("../../../tr-ui/tests/data/hlmate/demo.kicad_pro");
const PCB: &str = include_str!("../../../tr-ui/tests/data/hlmate/demo.kicad_pcb");
const SETUP: &str = "demo.TrPdn";

struct Client {
    app: TracetiumApp,
    server: Server,
    dir: PathBuf,
}

impl Client {
    fn new(tag: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-power-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("demo.kicad_pro"), PRO).unwrap();
        std::fs::write(dir.join("demo.kicad_pcb"), PCB).unwrap();
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            dir,
        };
        c.app.autosave.suspended = true;
        c.open().unwrap();
        c
    }

    fn call(&mut self, name: &str, args: Value) -> Result<Value, Value> {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let answer = self.server.handle(&mut self.app, &line.to_string());
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        if let Some(refused) = answer.get("error") {
            return Err(refused.clone());
        }
        let result = &answer["result"];
        let data = result["structuredContent"].clone();
        match result["isError"].as_bool() {
            Some(false) => Ok(data),
            Some(true) => Err(data),
            None => panic!("{name}: {answer}"),
        }
    }

    fn open(&mut self) -> Result<Value, Value> {
        let path = self.dir.join("demo.kicad_pro").display().to_string();
        self.call("open_project", json!({"path": path}))
    }

    fn get(&mut self) -> Value {
        self.call("power_get_setup", json!({})).unwrap()
    }

    /// Both nets, J1 as a 12 V source and J2 as a load without a current.
    fn set_up(&mut self) -> Value {
        self.call(
            "power_set_setup",
            json!({"rails": [{"net": "VIN", "role": "supply"}, {"net": "GND", "role": "ground"}],
                "devices": [
                    {"designator": "J1", "kind": "source", "pos": {"net": "VIN"}, "neg": {"net": "GND"},
                        "voltage_v": 12, "output_resistance_ohm": 0},
                    {"designator": "J2", "kind": "load", "pos": {"net": "VIN"}, "neg": {"net": "GND"}}]}),
        )
        .unwrap()
    }

    fn design_files_unchanged(&self) {
        for (name, text) in [("demo.kicad_pro", PRO), ("demo.kicad_pcb", PCB)] {
            let now = std::fs::read_to_string(self.dir.join(name)).unwrap();
            assert_eq!(now, text, "{name}");
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn message(e: &Value) -> &str {
    e["message"].as_str().unwrap()
}

#[test]
fn a_board_without_a_setup_answers_with_proposals_and_no_rails() {
    let mut c = Client::new("empty");
    let r = c.get();
    assert_eq!((&r["rails"], &r["devices"]), (&json!([]), &json!([])));
    assert_eq!(
        (&r["unsaved"], &r["on_disk"], &r["complete"]),
        (&json!(false), &json!(false), &json!(false))
    );
    let nets: Vec<&Value> = r["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["net"])
        .collect();
    assert_eq!(nets, ["GND", "VIN"]);
    let vin = &r["proposals"][1];
    assert!(!vin["reasons"].as_array().unwrap().is_empty(), "{vin}");
    // on a board without sheets only the names speak
    assert_eq!(
        (&vin["confidence"], &vin["name_only"]),
        (&json!("weak"), &json!(true))
    );
    assert_eq!(r["limits"]["max_drop_percent"]["state"], "estimate");
    let paged = c
        .call("power_get_setup", json!({"offset": 1, "limit": 1}))
        .unwrap();
    assert_eq!(
        (&paged["proposals_total"], &paged["proposals"][0]["net"]),
        (&json!(2), &json!("VIN"))
    );
    // reading made nothing
    assert!(c.app.power_setup("demo.kicad_pcb").unwrap().is_none());
    assert!(!c.dir.join(SETUP).exists());
}

#[test]
fn one_call_is_one_undo_step_of_the_setup_and_none_of_the_board() {
    let mut c = Client::new("undo");
    let made = c.set_up();
    assert_eq!(
        (&made["changed"], &made["undo"]),
        (&json!(true), &json!("Power Analysis Setup"))
    );
    let plating = "Via plating missing: VIN, GND has plated holes";
    assert_eq!(made["missing"], json!(["J2: Current missing", plating]));
    assert_eq!(made["setup_document"], SETUP);
    let seen = c.get();
    for key in ["rails", "devices", "limits", "missing", "notes"] {
        assert_eq!(seen[key], made[key], "{key}");
    }
    assert_eq!(seen["proposals"], json!([]));

    let r = c.call("undo", json!({"document": SETUP})).unwrap();
    assert_eq!(
        (&r["undone"], &r["next_undo"]),
        (&json!("Power Analysis Setup"), &Value::Null)
    );
    assert_eq!(c.get()["rails"], json!([]));
    assert!(
        message(&c.call("undo", json!({"document": SETUP})).unwrap_err())
            .contains("nothing to undo")
    );
    c.call("redo", json!({"document": SETUP})).unwrap();
    assert_eq!(c.get()["devices"], made["devices"]);
    let board = c
        .call("undo", json!({"document": "demo.kicad_pcb"}))
        .unwrap_err();
    assert!(message(&board).contains("nothing to undo"), "{board}");
}

#[test]
fn the_same_values_again_make_no_step() {
    let mut c = Client::new("same");
    let r = c.call("power_set_setup", json!({})).unwrap();
    assert_eq!(
        (&r["changed"], &r["unsaved"]),
        (&json!(false), &json!(false))
    );
    let id = c.set_up()["devices"][0]["id"].clone();
    let again = json!({"rails": [{"net": "VIN", "role": "supply"}], "devices": [{"id": id, "voltage_v": 12}]});
    let r = c.call("power_set_setup", again).unwrap();
    assert_eq!((&r["changed"], &r["undo"]), (&json!(false), &Value::Null));
    c.call("undo", json!({"document": SETUP})).unwrap();
    assert_eq!(c.get()["rails"], json!([]), "there was one step only");
}

#[test]
fn an_unknown_net_or_pin_is_refused_by_name_and_nothing_changes() {
    let mut c = Client::new("unknown");
    c.set_up();
    let before = c.get();
    let load = before["devices"][1]["id"].clone();
    for (args, name) in [
        (
            json!({"limits": {"max_drop_percent": 5}, "rails": [{"net": "VCC_NOPE", "role": "supply"}]}),
            "VCC_NOPE",
        ),
        (
            json!({"limits": {"max_drop_percent": 5},
                "devices": [{"id": load, "current_a": 1, "pos": {"net": "VIN", "pins": ["1", "77"]}}]}),
            "77",
        ),
        (
            json!({"detail": "fine", "devices": [{"designator": "J9", "kind": "load", "pos": {"net": "VIN"},
                "neg": {"net": "GND"}}]}),
            "J9",
        ),
    ] {
        let e = c.call("power_set_setup", args).unwrap_err();
        assert_eq!(e["code"], "not_found", "{e}");
        assert!(message(&e).contains(name), "{e}");
        assert_eq!(c.get(), before);
    }
    let e = c
        .call(
            "power_set_setup",
            json!({"rails": [{"net": "vin", "role": "supply"}]}),
        )
        .unwrap_err();
    assert!(e["hint"].as_str().unwrap().contains("VIN"), "{e}");
    c.call("undo", json!({"document": SETUP})).unwrap();
    assert_eq!(c.get()["rails"], json!([]), "a refused call leaves no step");
}

#[test]
fn a_negative_current_or_a_text_is_refused_with_the_name_of_the_field() {
    let mut c = Client::new("values");
    let id = c.set_up()["devices"][1]["id"].clone();
    for wrong in [json!(-1), json!("350mA")] {
        let args = json!({"devices": [{"id": id, "current_a": wrong}]});
        let e = c.call("power_set_setup", args).unwrap_err();
        assert!(message(&e).contains("current_a"), "{e}");
    }
    let r = c
        .call(
            "power_set_setup",
            json!({"devices": [{"id": id, "current_a": 0.35}], "copper": {"plating_um": 25}}),
        )
        .unwrap();
    assert_eq!(
        (&r["missing"], &r["complete"]),
        (&json!([]), &json!(true)),
        "{r}"
    );
}

#[test]
fn a_saved_setup_is_there_again_and_the_design_files_are_as_they_were() {
    let mut c = Client::new("save");
    c.set_up();
    let before = c.get();
    assert_eq!(before["unsaved"], true);
    let e = c.open().unwrap_err();
    assert!(
        message(&e).contains(SETUP),
        "another project must not drop the setup: {e}"
    );
    let r = c.call("save", json!({"document": SETUP})).unwrap();
    assert_eq!(
        (&r["saved"], &r["still_modified"]),
        (&json!([SETUP]), &json!([]))
    );
    c.open().unwrap();
    let after = c.get();
    assert_eq!(
        (&after["unsaved"], &after["on_disk"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(
        (&after["rails"], &after["devices"]),
        (&before["rails"], &before["devices"])
    );

    c.call("power_set_setup", json!({"detail": "fine"}))
        .unwrap();
    assert_eq!(
        c.call("save", json!({})).unwrap()["saved"],
        json!([SETUP]),
        "save all takes it too"
    );
    assert_eq!(c.get()["unsaved"], false);
    c.design_files_unchanged();
}

#[test]
fn a_setup_file_that_cannot_be_read_is_named_and_never_written_over() {
    let mut c = Client::new("broken");
    std::fs::write(c.dir.join(SETUP), "not a setup").unwrap();
    assert!(message(&c.call("power_get_setup", json!({})).unwrap_err()).contains(SETUP));
    let change = json!({"rails": [{"net": "VIN", "role": "supply"}]});
    c.call("power_set_setup", change).unwrap_err();
    let text = std::fs::read_to_string(c.dir.join(SETUP)).unwrap();
    assert_eq!(text, "not a setup");
}

#[test]
fn the_nets_of_the_sheets_are_taken_when_the_project_has_some() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-power-sheets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let project = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut c = Client::new("sheets-host");
    c.call(
        "open_project",
        json!({"path": project.display().to_string()}),
    )
    .unwrap();
    let r = c.get();
    let gnd = r["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["net"] == "GND")
        .unwrap();
    assert_eq!(
        gnd["name_only"], false,
        "a power port is drawn on it: {gnd}"
    );
    let r = c
        .call(
            "power_set_setup",
            json!({"rails": [{"net": "GND", "role": "ground"}]}),
        )
        .unwrap();
    assert_eq!(
        (&r["rails"][0]["in_design"], &r["rails"][0]["on_board"]),
        (&json!(true), &json!(true))
    );
    let _ = std::fs::remove_dir_all(&dir);
}
