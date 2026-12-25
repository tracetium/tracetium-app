//! Phase 19 (spec R3 §11, after Q-054 phases 6–7): the project options through the tools – `get_project_options`
//! reads what Project › Project Options… shows, `set_project_options` is the window's boxes, its suffix grid and
//! its OK (the project file is written, nothing else) – and `get_board` reads the parameter list Update PCB
//! Document brings to a board component.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
    prj: PathBuf,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-projopts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
            prj: prj.clone(),
        };
        c.ok("open_project", json!({"path": prj.display().to_string()}));
        c
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert!(v.get("error").is_none(), "{name}: protocol error {v}");
        v["result"].clone()
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn err(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert_eq!(r["isError"], true, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn file(&self) -> String {
        let b = std::fs::read(&self.prj).unwrap();
        b.iter().map(|&c| c as char).collect()
    }
    /// A row of list_parts.
    fn part(&mut self, designator: &str) -> Value {
        let l = self.ok("list_parts", json!({"limit": 1000}));
        l["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["designator"] == designator)
            .unwrap_or_else(|| panic!("{designator} in {l}"))
            .clone()
    }
    fn classes(&mut self, designator: &str) -> Vec<String> {
        self.part(designator)
            .get("classes")
            .map(names)
            .unwrap_or_default()
    }
    fn net(&mut self, name: &str) -> Value {
        let nets = self.ok("list_nets", json!({"limit": 1000}));
        nets["nets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("no net {name} in {nets}"))
            .clone()
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("a list, not {v}"))
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

/// The lines of `new` that `old` does not have.
fn new_lines(old: &str, new: &str) -> Vec<String> {
    let have: std::collections::HashSet<&str> = old.lines().collect();
    new.lines()
        .filter(|l| !have.contains(l))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_options_are_the_window_s_and_change_what_the_schematics_give_the_board() {
    let mut c = Client::open("set");
    // read: the model the window opens with
    let o = c.ok("get_project_options", json!({}));
    let docs = c.app.schematic_docs();
    let model = tr_ui::projopts::Settings::from_text(&c.file(), &docs);
    let cg = &o["class_generation"];
    assert_eq!(cg["net_classes_for_buses"], model.net_bus);
    assert_eq!(cg["user_defined_component_classes"], model.comp_manual);
    assert_eq!(cg["user_defined_net_classes"], model.net_manual);
    let sheets = cg["sheets"].as_array().unwrap();
    assert_eq!(sheets.len(), docs.len());
    for (s, m) in sheets.iter().zip(&model.sheets) {
        assert_eq!(s["document"], m.doc);
        assert_eq!(s["component_classes"], m.component_classes);
    }
    assert_eq!(
        o["differential_pair_suffixes"].as_array().unwrap().len(),
        model.suffixes.len()
    );
    assert_eq!(
        o["kept_only"]["sheets"].as_array().unwrap().len(),
        docs.len()
    );
    assert!(
        c.app.project_options.is_none(),
        "the window does not stay open"
    );
    assert_eq!(cg["user_defined_component_classes"], true);

    // a part with a ClassName parameter is in that class – until the option is switched off
    let r1 = c.part("R1")["id"].as_u64().unwrap();
    c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "ClassName", "value": "Hot"}),
    );
    assert_eq!(c.classes("R1"), ["Child", "Hot"]);
    let file0 = c.file();
    let s = c.ok(
        "set_project_options",
        json!({"user_defined_component_classes": false}),
    );
    assert_eq!(names(&s["changed"]), ["Generate Component Classes off"]);
    assert_eq!(
        s["class_generation"]["user_defined_component_classes"],
        false
    );
    assert_eq!(
        s["before"]["class_generation"]["user_defined_component_classes"],
        true
    );
    assert_eq!(s["before"]["class_generation"], o["class_generation"]);
    assert!(c.app.project_options.is_none());
    assert_eq!(c.classes("R1"), ["Child"]);
    // only that key went into the project file
    let file1 = c.file();
    let added = new_lines(&file0, &file1);
    // (the sample's project file had no class generation section yet)
    assert_eq!(added, ["[PrjClassGen]", "CompClassManualEnabled=0"]);
    assert!(
        new_lines(&file1, &file0).is_empty(),
        "no line of the file was lost"
    );
    assert_eq!(
        c.ok("get_project_options", json!({}))["class_generation"],
        s["class_generation"]
    );
    // the sheets were not modified by it, and it is no undo step of any document
    let st = c.ok("get_status", json!({}));
    let modified: Vec<&Value> = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["modified"] == true)
        .collect();
    assert_eq!(
        modified.len(),
        1,
        "only the sheet with the new parameter: {st}"
    );

    // the same again: nothing to change, nothing written
    let same = c.ok(
        "set_project_options",
        json!({"user_defined_component_classes": false}),
    );
    assert_eq!(same["changed"], json!([]));
    assert_eq!(c.file(), file1);

    // the box of one sheet: its component class is gone; several options in one call
    let both = c.ok(
        "set_project_options",
        json!({"user_defined_component_classes": true,
            "sheets": [{"document": "child.schdoc", "component_classes": false}]}),
    );
    let changed = names(&both["changed"]);
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(
        changed.contains(&"Generate Component Classes on".to_string()),
        "{changed:?}"
    );
    assert!(
        changed
            .iter()
            .any(|x| x.starts_with("Component Classes of") && x.ends_with("off")),
        "{changed:?}"
    );
    assert_eq!(c.classes("R1"), ["Hot"]);
    let row = both["class_generation"]["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["document"] == CHILD)
        .unwrap()
        .clone();
    assert_eq!(row["component_classes"], false);
    // the transfer follows the options: the class Hot comes, the sheet's class gets no new member
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let rows: Vec<String> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            format!(
                "{}: {}",
                x["group"].as_str().unwrap(),
                x["object"].as_str().unwrap()
            )
        })
        .collect();
    assert!(
        rows.iter()
            .any(|x| x == "Add Component Class Members: R1 to Hot"),
        "{rows:?}"
    );
    c.ok(
        "set_project_options",
        json!({"sheets": [{"document": CHILD, "component_classes": true}]}),
    );
    assert_eq!(c.classes("R1"), ["Child", "Hot"]);
}

#[test]
fn a_suffix_pair_of_the_project_makes_a_differential_pair_and_refusals_write_nothing() {
    let mut c = Client::open("suffix");
    // two nets X_H / X_L with a differential pair directive each: no pair with the built-in suffixes
    let mut ends = Vec::new();
    for x in [3000.0, 5000.0] {
        let r = c.ok(
            "place_part",
            json!({"document": CHILD, "name": "RES", "at": {"x": x, "y": 4000.0}}),
        );
        let pin = r["object"]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["number"] == "1")
            .unwrap()
            .clone();
        ends.push(json!({"x": pin["at"][0], "y": pin["at"][1]}));
    }
    c.ok("annotate", json!({"mode": "quiet"}));
    for (at, name) in ends.iter().zip(["X_H", "X_L"]) {
        c.ok(
            "place_net_label",
            json!({"document": CHILD, "at": at, "name": name}),
        );
        c.ok(
            "place_directive",
            json!({"document": CHILD, "at": at, "kind": "differential_pair"}),
        );
    }
    assert_eq!(c.net("X_H").get("differential_pair"), None);

    let file0 = c.file();
    let a = c.ok(
        "set_project_options",
        json!({"add_suffixes": [{"positive": "H", "negative": "_L"}]}),
    );
    assert_eq!(
        a["differential_pair_suffixes"],
        json!([{"positive": "_H", "negative": "_L"}]),
        "normalised as the window's Add does"
    );
    assert_eq!(a["before"]["differential_pair_suffixes"], json!([]));
    assert_eq!(names(&a["changed"]).len(), 1, "{a}");
    assert_eq!(
        a["built_in_differential_pair_suffixes"],
        json!({"positive": "_P", "negative": "_N"})
    );
    assert_eq!(c.net("X_H")["differential_pair"], "X");
    assert_eq!(c.net("X_L")["differential_pair"], "X");
    let file1 = c.file();
    assert_ne!(file0, file1);

    // refusals: the window's sentences, nothing written, no window left
    for (args, code, text) in [
        (
            json!({"add_suffixes": [{"positive": "_H", "negative": "_M"}]}),
            "invalid",
            "in the list already",
        ),
        (
            json!({"add_suffixes": [{"positive": "_P", "negative": "_Q"}]}),
            "invalid",
            "in the list already",
        ),
        (
            json!({"add_suffixes": [{"positive": "_A", "negative": "_a"}]}),
            "invalid",
            "the same",
        ),
        (
            json!({"add_suffixes": [{"positive": " ", "negative": "_B"}]}),
            "invalid",
            "empty",
        ),
        (
            json!({"add_suffixes": [{"positive": "_A B", "negative": "_C"}]}),
            "invalid",
            "blank",
        ),
        (
            json!({"user_defined_net_classes": false, "add_suffixes": [{"positive": "_A_B", "negative": "_C"}]}),
            "invalid",
            "underscore",
        ),
        (
            json!({"remove_suffixes": [{"positive": "_P", "negative": "_N"}]}),
            "not_found",
            "no differential pair suffix pair",
        ),
        (
            json!({"sheets": [{"document": PCB, "component_classes": false}]}),
            "wrong_document_kind",
            "",
        ),
        (
            json!({"sheets": [{"document": "Nowhere.SchDoc", "component_classes": false}]}),
            "unknown_document",
            "",
        ),
    ] {
        let e = c.err("set_project_options", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(e["message"].as_str().unwrap().contains(text), "{args}: {e}");
        assert!(c.app.project_options.is_none());
    }
    assert_eq!(c.file(), file1);
    assert_eq!(
        c.ok("get_project_options", json!({}))["class_generation"]["user_defined_net_classes"],
        true,
        "a call that is refused changes none of its options"
    );

    // Remove of the row (found without case): the pair is gone again
    let r = c.ok(
        "set_project_options",
        json!({"remove_suffixes": [{"positive": "_h", "negative": "l"}]}),
    );
    assert_eq!(r["differential_pair_suffixes"], json!([]));
    assert_eq!(
        r["before"]["differential_pair_suffixes"],
        a["differential_pair_suffixes"]
    );
    assert_eq!(c.net("X_H").get("differential_pair"), None);

    // while the user has the window open the tools wait
    c.app.open_project_options();
    for tool in ["get_project_options", "set_project_options"] {
        let e = c.err(tool, json!({}));
        assert_eq!(e["code"], "busy", "{tool}: {e}");
    }
    assert!(
        c.app.project_options.is_some(),
        "the user's window is left alone"
    );
}

#[test]
fn the_parameters_update_pcb_brings_are_read_from_the_board_component() {
    let mut c = Client::open("params");
    let comp = |c: &mut Client, des: &str| -> Value {
        let l = c.ok(
            "get_board",
            json!({"document": PCB, "part": "components", "limit": 1000}),
        );
        l["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["designator"] == des)
            .unwrap_or_else(|| panic!("{des} in {l}"))
            .clone()
    };
    // the sample board keeps an (empty) list for R1
    let before = comp(&mut c, "R1");
    assert_eq!(before["parameters"], json!({}), "{before}");
    let r1 = c.part("R1")["id"].as_u64().unwrap();
    c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "Tolerance", "value": "1%"}),
    );
    let r = c.ok("update_pcb", json!({}));
    assert_eq!(r["executed"], true, "{r}");
    let rows: Vec<String> = r["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["group"] == "Change Component Parameters")
        .map(|x| x["object"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(rows.len(), 1, "{r}");
    assert!(
        rows[0].contains("R1") && rows[0].contains("Tolerance"),
        "{rows:?}"
    );
    let after = comp(&mut c, "R1");
    assert_eq!(after["parameters"]["Tolerance"], "1%", "{after}");
    // the list is the model's own
    let model: Vec<(String, String)> = {
        let p = c.app.project.as_mut().unwrap();
        let b = &p.board_editor(PCB).unwrap().board;
        b.component_by_designator("R1")
            .unwrap()
            .user_parameters
            .clone()
            .unwrap()
    };
    let got = after["parameters"].as_object().unwrap();
    assert_eq!(got.len(), model.len());
    for (n, v) in &model {
        assert_eq!(got[n], *v);
    }
    // saved and opened again: still there, nothing left to transfer
    c.ok("save", json!({}));
    c.ok("open_project", json!({"path": c.prj.display().to_string()}));
    assert_eq!(comp(&mut c, "R1")["parameters"], after["parameters"]);
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(dry["differences"], 0, "{dry}");
}

/// QUEUE Q-171: net classes per component through the tools, and Set To Installation Defaults of a tab.
#[test]
fn net_classes_for_components_and_installation_defaults_through_the_tools() {
    let mut c = Client::open("defaults");
    let o = c.ok("get_project_options", json!({}));
    assert_eq!(o["class_generation"]["net_classes_for_components"], false);
    assert!(o["kept_only"].get("net_classes_for_components").is_none());
    // on: the file gets the key, the tool says so
    let r = c.ok(
        "set_project_options",
        json!({"net_classes_for_components": true, "user_defined_net_classes": false,
            "add_suffixes": [{"positive": "_H", "negative": "_L"}]}),
    );
    assert_eq!(r["class_generation"]["net_classes_for_components"], true);
    assert!(
        c.file().contains("NetClassAutoCompEnabled=1"),
        "{}",
        c.file()
    );
    // Set To Installation Defaults of Class Generation: back to a new project's values, the suffixes stay
    let r = c.ok(
        "set_project_options",
        json!({"set_to_installation_defaults": ["class_generation"]}),
    );
    let cg = &r["class_generation"];
    assert_eq!(cg["net_classes_for_components"], false, "{r}");
    assert_eq!(cg["user_defined_net_classes"], true, "{r}");
    assert_eq!(r["differential_pair_suffixes"].as_array().unwrap().len(), 1);
    assert!(c.file().contains("NetClassAutoCompEnabled=0"));
    // a box named in the same call wins over the defaults
    let r = c.ok(
        "set_project_options",
        json!({"set_to_installation_defaults": ["options"], "net_classes_for_components": true}),
    );
    assert_eq!(r["differential_pair_suffixes"], json!([]));
    assert_eq!(r["class_generation"]["net_classes_for_components"], true);
    // a tab without the button is refused by the tool's input schema and writes nothing
    let file = c.file();
    let line = json!({"jsonrpc": "2.0", "id": 999, "method": "tools/call",
        "params": {"name": "set_project_options",
            "arguments": {"set_to_installation_defaults": ["general"]}}});
    let resp = c.server.handle(&mut c.app, &line.to_string()).unwrap();
    let v: Value = serde_json::from_str(&resp).unwrap();
    assert!(
        v["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("set_to_installation_defaults")),
        "{v}"
    );
    assert_eq!(c.file(), file);
}

/// QUEUE Q-171: the Connection Matrix tab through the tools – read (none in the sample), cells with their mirror,
/// All … then cells, and the refusals that write nothing.
#[test]
fn connection_matrix_through_the_tools() {
    let mut c = Client::open("matrix");
    let o = c.ok("get_project_options", json!({}));
    assert_eq!(o["connection_matrix"]["rows"], Value::Null, "{o}");
    assert_eq!(o["connection_matrix"]["types"][2], "Output Pin");
    assert_eq!(
        o["connection_matrix"]["types"].as_array().unwrap().len(),
        17
    );
    let r = c.ok(
        "set_project_options",
        json!({"connection_matrix_cells": [{"row": "Output Pin", "column": "output pin", "level": "Error"},
            {"row": "Input Pin", "column": "Output Port", "level": "Fatal Error"}]}),
    );
    let rows = &r["connection_matrix"]["rows"];
    assert_eq!(rows[2]["levels"][2], "Error", "{r}");
    assert_eq!(rows[9]["levels"][0], "Fatal Error", "{r}");
    assert_eq!(rows[1]["levels"][1], "No Report", "{r}");
    assert_eq!(r["changed"].as_array().unwrap().len(), 2, "{r}");
    let f = c.file();
    assert!(
        f.contains("L3=NNENNNNNNNNNNNNNN") && f.contains("L1=NNNNNNNNNFNNNNNNN"),
        "{f}"
    );
    // All Warning first, then one cell: the cell wins
    let r = c.ok(
        "set_project_options",
        json!({"connection_matrix_all": "Warning",
            "connection_matrix_cells": [{"row": "Passive Pin", "column": "Passive Pin", "level": "No Report"}]}),
    );
    assert_eq!(
        r["connection_matrix"]["rows"][4]["levels"][4], "No Report",
        "{r}"
    );
    assert_eq!(
        r["connection_matrix"]["rows"][0]["levels"][0], "Warning",
        "{r}"
    );
    assert!(c.file().contains("L5=WWWWNWWWWWWWWWWWW"), "{}", c.file());
    // an unknown type or level is refused before anything is written
    let file = c.file();
    let e = c.err(
        "set_project_options",
        json!({"connection_matrix_cells": [{"row": "Output Pin", "column": "Clock Pin", "level": "Error"}]}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(c.file(), file);
}

/// QUEUE Q-171: the Error Reporting tab through the tools – read (nothing stored: the defaults), All … then one type,
/// Set To Installation Defaults, and the refusals that write nothing.
#[test]
fn error_reporting_through_the_tools() {
    let mut c = Client::open("erc");
    let o = c.ok("get_project_options", json!({}));
    let erc = o["error_reporting"].as_array().expect("error_reporting");
    assert_eq!(erc.len(), 6, "{o}");
    let find = |v: &Value, name: &str| -> Value {
        v["error_reporting"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["type"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(
        find(&o, "Nets containing floating input pins")["level"],
        "Error"
    );
    assert_eq!(find(&o, "Off-grid object")["group"], "Others");
    assert_eq!(
        find(&o, "Nets with possible connection problems")
            ["level_per_finding_from_connection_matrix"],
        true
    );
    // All Off, then one type back to Warning: the type wins; the file stores every listed type
    let r = c.ok(
        "set_project_options",
        json!({"error_reporting_all": "No Report",
            "error_reporting": [{"type": "nets with multiple names", "level": "Warning"}]}),
    );
    assert_eq!(
        find(&r, "Nets with multiple names")["level"],
        "Warning",
        "{r}"
    );
    assert_eq!(find(&r, "Off-grid object")["level"], "No Report", "{r}");
    let f = c.file();
    assert!(
        f.contains("[Electrical Rules Check]") && f.contains("Type11=0") && f.contains("Type1=0"),
        "{f}"
    );
    // multiple names stayed at its default (Warning) – not written
    assert!(!f.contains("Type14="), "{f}");
    // the compile check reads it
    let l = tr_conn::erc::Levels::from_prjpcb(&f);
    assert_eq!((l.of(10, 2), l.of(13, 1)), (0, 1));
    // Set To Installation Defaults of the tab: back to the defaults
    let r = c.ok(
        "set_project_options",
        json!({"set_to_installation_defaults": ["error_reporting"]}),
    );
    assert_eq!(
        find(&r, "Nets containing floating input pins")["level"],
        "Error",
        "{r}"
    );
    assert!(c.file().contains("Type11=2"), "{}", c.file());
    // an unknown type or level is refused before anything is written
    let file = c.file();
    let e = c.err(
        "set_project_options",
        json!({"error_reporting": [{"type": "Bus indices out of range", "level": "Error"}]}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(c.file(), file);
}

/// QUEUE Q-171: the Parameters tab through the tools – none in the sample, set adds and changes (case ignored),
/// remove, and the refusals that write nothing.
#[test]
fn parameters_through_the_tools() {
    let mut c = Client::open("project-params");
    let o = c.ok("get_project_options", json!({}));
    let start = o["parameters"].as_array().expect("parameters").len();
    let r = c.ok(
        "set_project_options",
        json!({"set_parameters": [{"name": "Rev", "value": "A"}, {"name": "Customer", "value": "Lab"}]}),
    );
    let ps = r["parameters"].as_array().unwrap();
    assert_eq!(ps.len(), start + 2, "{r}");
    assert!(c.file().contains("Name=Rev\r\nValue=A"), "{}", c.file());
    // a known name gets the new value in place; remove by name
    let r = c.ok(
        "set_project_options",
        json!({"set_parameters": [{"name": "REV", "value": "B"}], "remove_parameters": ["customer"]}),
    );
    assert_eq!(r["parameters"].as_array().unwrap().len(), start + 1, "{r}");
    let f = c.file();
    assert!(
        f.contains("Name=Rev\r\nValue=B") && !f.contains("Name=Customer"),
        "{f}"
    );
    // an unknown name to remove, or a value with a line break, is refused before anything is written
    let e = c.err(
        "set_project_options",
        json!({"remove_parameters": ["Nope"]}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    let e = c.err(
        "set_project_options",
        json!({"set_parameters": [{"name": "X", "value": "a\nb"}]}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert_eq!(c.file(), f);
}

/// QUEUE Q-171: the Multi-Channel tab through the tools – the default format with its preview, a preset, a format
/// with a keyword this version does not fill refused, Set To Installation Defaults.
#[test]
fn multi_channel_format_through_the_tools() {
    let mut c = Client::open("channel");
    let o = c.ok("get_project_options", json!({}));
    let m = &o["multi_channel"];
    assert_eq!(m["designator_format"], "$Component_$RoomName", "{o}");
    assert_eq!(m["offered_presets"].as_array().unwrap().len(), 4, "{o}");
    let r = c.ok(
        "set_project_options",
        json!({"channel_designator_format": "$Component$ChannelAlpha"}),
    );
    assert_eq!(
        r["multi_channel"]["designator_format"], "$Component$ChannelAlpha",
        "{r}"
    );
    assert!(
        r["multi_channel"]["preview"]
            .as_str()
            .unwrap()
            .ends_with("R1A and R1B"),
        "{r}"
    );
    assert!(c
        .file()
        .contains("ChannelDesignatorFormatString=$Component$ChannelAlpha"));
    let f = c.file();
    let e = c.err(
        "set_project_options",
        json!({"channel_designator_format": "$Component_$ChannelPrefix$ChannelIndex"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert_eq!(c.file(), f);
    let r = c.ok(
        "set_project_options",
        json!({"set_to_installation_defaults": ["multi_channel"]}),
    );
    assert_eq!(
        r["multi_channel"]["designator_format"], "$Component_$RoomName",
        "{r}"
    );
}

/// QUEUE Q-390: the Net Identifier Scope through the tools – read, set, an unknown stored number kept and named.
#[test]
fn net_identifier_scope_through_the_tools() {
    let mut c = Client::open("scope");
    let o = c.ok("get_project_options", json!({}));
    assert_eq!(o["net_identifier_scope"], "automatic", "{o}");
    for (word, stored) in [
        ("flat", "1"),
        ("hierarchical", "2"),
        ("global", "3"),
        ("strict_hierarchical", "4"),
        ("automatic", "0"),
    ] {
        let r = c.ok("set_project_options", json!({"net_identifier_scope": word}));
        assert_eq!(r["net_identifier_scope"], word, "{r}");
        assert_eq!(r["changed"].as_array().unwrap().len(), 1, "{r}");
        let f = c.file();
        assert_eq!(f.matches("HierarchyMode=").count(), 1, "{f}");
        assert!(f.contains(&format!("HierarchyMode={stored}\r\n")), "{f}");
    }
    let f = c.file().replace("HierarchyMode=0", "HierarchyMode=5");
    std::fs::write(&c.prj, &f).unwrap();
    let r = c.ok(
        "set_project_options",
        json!({"set_parameters": [{"name": "Revision", "value": "C"}]}),
    );
    assert_eq!(r["net_identifier_scope"], Value::Null, "{r}");
    assert_eq!(r["stored_hierarchy_mode"], "5", "{r}");
    assert!(c.file().contains("HierarchyMode=5\r\n"));
}

#[test]
fn what_names_a_net_through_the_tools() {
    let mut c = Client::open("netnames");
    let boxes = |o: &Value| {
        [
            "ports_name_nets",
            "sheet_entries_name_nets",
            "power_port_names_take_priority",
            "higher_level_names_take_priority",
            "allow_single_pin_nets",
            "append_sheet_numbers_to_local_nets",
        ]
        .map(|k| o[k].as_bool().unwrap())
    };
    // the sample's project file lets ports name nets and has no key of the others
    let o = c.ok("get_project_options", json!({}));
    assert_eq!(boxes(&o), [true, true, false, false, false], "{o}");
    let r = c.ok(
        "set_project_options",
        json!({"ports_name_nets": false, "sheet_entries_name_nets": false, "power_port_names_take_priority": true,
            "higher_level_names_take_priority": true, "allow_single_pin_nets": true}),
            "higher_level_names_take_priority": true, "append_sheet_numbers_to_local_nets": true}),
    );
    assert_eq!(r["changed"].as_array().unwrap().len(), 5, "{r}");
    assert_eq!(boxes(&r), [false, false, true, true, true], "{r}");
    assert_eq!(
        boxes(&r["before"]),
        [true, true, false, false, false],
        "{r}"
    );
    let f = c.file();
    for line in [
        "AllowPortNetNames=0",
        "AllowSheetEntryNetNames=0",
        "PowerPortNamesTakePriority=1",
        "NameNetsHierarchically=1",
        "NetlistSinglePinNets=1",
        "AppendSheetNumberToLocalNets=1",
    ] {
        assert_eq!(f.matches(line).count(), 1, "{line} {f}");
    }
}
