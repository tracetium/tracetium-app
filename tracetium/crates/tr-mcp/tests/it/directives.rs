//! Phase 16 (spec R3 §11, after Q-054 phases 4–5): `place_directive` = Place › Directives › Parameter Set /
//! Differential Pair. The tool makes the objects the menu command makes (one undo step), names the net the directive
//! stands on, and the classes and pairs it defines are read back before the transfer (list_nets) and after it
//! (get_board).

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::SchKind;
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

/// A directive of a sheet as the tests compare it: (x, y, turn, parameters in order).
type Directive = (i64, i64, u8, Vec<(String, String)>);

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-directives-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        Client::reopen(&prj)
    }
    fn reopen(prj: &std::path::Path) -> Client {
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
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
    fn sheet_depth(&mut self) -> usize {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 1}));
        let p = self.app.project.as_mut().unwrap();
        p.editor(CHILD).unwrap().undo_depth()
    }
    /// Every directive of the child sheet.
    fn directives(&mut self) -> Vec<Directive> {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 1}));
        let p = self.app.project.as_mut().unwrap();
        let s = &p.editor(CHILD).unwrap().sheet;
        s.of_kind(SchKind::ParameterSet)
            .map(|o| {
                let params = s
                    .children(o.id)
                    .filter(|c| c.kind == SchKind::Parameter)
                    .map(|c| (c.name.clone(), c.text.clone()))
                    .collect();
                (o.location.x, o.location.y, o.orientation, params)
            })
            .collect()
    }
    /// Two more resistors on the child sheet (R2, R3); returns the connection point of pin 1 of each, in mil.
    fn two_new_parts(&mut self) -> [(f64, f64); 2] {
        let mut ends = Vec::new();
        for x in [3000.0, 5000.0] {
            let r = self.ok(
                "place_part",
                json!({"document": CHILD, "name": "RES", "at": {"x": x, "y": 4000.0}}),
            );
            let pin = r["object"]["pins"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["number"] == "1")
                .unwrap_or_else(|| panic!("pin 1 of {r}"))
                .clone();
            ends.push((
                pin["at"][0].as_f64().unwrap(),
                pin["at"][1].as_f64().unwrap(),
            ));
        }
        let a = self.ok("annotate", json!({"mode": "quiet"}));
        assert_eq!(a["changed"], 2, "{a}");
        [ends[0], ends[1]]
    }
}

fn pt(p: (f64, f64)) -> Value {
    json!({"x": p.0, "y": p.1})
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

fn net<'a>(nets: &'a Value, name: &str) -> &'a Value {
    nets["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .unwrap_or_else(|| panic!("no net {name} in {nets}"))
}

/// The SIG wire of the sample's child sheet runs through this point.
const ON_SIG: (f64, f64) = (4000.0, 2000.0);

#[test]
fn directives_placed_by_the_tool_are_the_menu_command_s_and_reach_the_board() {
    let mut c = Client::open("place");
    let [p, n] = c.two_new_parts();
    c.ok(
        "place_net_label",
        json!({"document": CHILD, "at": pt(p), "name": "D_P"}),
    );
    c.ok(
        "place_net_label",
        json!({"document": CHILD, "at": pt(n), "name": "D_N"}),
    );
    let depth = c.sheet_depth();
    // (the sample sheet has one directive of its own, without a class)
    let base = c.directives().len();

    let d1 = c.ok(
        "place_directive",
        json!({"document": CHILD, "at": pt(p), "kind": "differential_pair", "pair_class": "Fast"}),
    );
    assert_eq!(d1["undo"], "Place Differential Pair");
    assert_eq!(d1["net"], "D_P");
    assert_eq!(d1["bus"], Value::Null);
    assert_eq!(
        d1["parameters"],
        json!({"DifferentialPair": "True", "DifferentialPairClassName": "Fast"})
    );
    assert_eq!(d1["object"]["kind"], "ParameterSet");
    assert_eq!(d1["object"]["parameters"], d1["parameters"]);
    assert_eq!(d1["modified"], json!([CHILD]));
    assert_eq!(
        c.sheet_depth(),
        depth + 1,
        "the directive and its parameters: ONE undo step"
    );
    let d2 = c.ok(
        "place_directive",
        json!({"document": CHILD, "at": pt(n), "kind": "differential_pair", "orientation": 90}),
    );
    assert_eq!(d2["net"], "D_N");
    assert_eq!(d2["parameters"], json!({"DifferentialPair": "True"}));
    assert_eq!(d2["object"]["rotation"], 90);
    let d3 = c.ok(
        "place_directive",
        json!({"document": CHILD, "at": pt(ON_SIG), "kind": "parameter_set", "net_class": " Signals "}),
    );
    assert_eq!(d3["undo"], "Place Parameter Set");
    assert_eq!(d3["net"], "SIG");
    assert_eq!(d3["parameters"], json!({"ClassName": "Signals"}));
    assert_eq!(c.sheet_depth(), depth + 3);

    // the same objects as the menu command makes on a second application
    let mut win = Client::open("place-window");
    let [wp, wn] = win.two_new_parts();
    assert_eq!((wp, wn), (p, n));
    {
        let ed = win.app.project.as_mut().unwrap().editor(CHILD).unwrap();
        let at = |q: (f64, f64)| Point::mil(q.0, q.1);
        tr_ui::place::net_label(ed, at(p), "D_P");
        tr_ui::place::net_label(ed, at(n), "D_N");
        tr_ui::place::directive(ed, at(p), true, 0, "", "Fast").unwrap();
        tr_ui::place::directive(ed, at(n), true, 1, "", "").unwrap();
        tr_ui::place::directive(ed, at(ON_SIG), false, 0, "Signals", "").unwrap();
    }
    assert_eq!(c.directives(), win.directives());
    assert_eq!(c.directives().len(), base + 3);

    // the session's own names for the user's next directive are not the tool's
    assert_eq!(
        c.app.sheet_defaults.directive_net_class,
        win.app.sheet_defaults.directive_net_class
    );
    assert_eq!(
        c.app.sheet_defaults.directive_pair_class,
        win.app.sheet_defaults.directive_pair_class
    );

    // read back from the sheet
    let s = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["ParameterSet"]}),
    );
    assert_eq!(s["total"], base + 3);
    let read: Vec<Value> = s["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["parameters"].clone())
        .collect();
    assert!(read.contains(&json!({"ClassName": "Signals"})), "{s}");
    assert!(read.contains(&d1["parameters"]), "{s}");

    // before the transfer: what the design makes of them
    let nets = c.ok("list_nets", json!({"limit": 500}));
    assert_eq!(names(&net(&nets, "SIG")["classes"]), ["Signals"]);
    assert_eq!(net(&nets, "SIG").get("differential_pair"), None);
    assert_eq!(net(&nets, "D_P")["differential_pair"], "D");
    assert_eq!(net(&nets, "D_N")["differential_pair"], "D");
    assert_eq!(net(&nets, "D_P").get("classes"), None);
    assert_eq!(nets["class_warnings"], json!([]));

    // the transfer: the window's rows for classes and pairs, then the board holds them
    let r = c.ok("update_pcb", json!({}));
    assert_eq!(r["executed"], true, "{r}");
    let rows: Vec<String> = r["changes"]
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
    for want in [
        "Add Net Classes: Signals",
        "Add Net Class Members: SIG to Signals",
        "Add Differential Pairs: D (D_P, D_N)",
        "Add Differential Pair Classes: Fast",
        "Add Differential Pair Class Members: D to Fast",
    ] {
        assert!(rows.iter().any(|x| x == want), "{want} in {rows:?}");
    }
    assert_eq!(r["warnings"], json!([]), "{r}");
    let classes = c.ok("get_board", json!({"document": PCB, "part": "classes"}));
    let class = |kind: &str, name: &str| {
        classes["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == kind && x["name"] == name)
            .unwrap_or_else(|| panic!("{kind} {name} in {classes}"))
            .clone()
    };
    assert_eq!(names(&class("net", "Signals")["members"]), ["SIG"]);
    assert_eq!(names(&class("differential_pair", "Fast")["members"]), ["D"]);
    let pairs = c.ok(
        "get_board",
        json!({"document": PCB, "part": "differential_pairs"}),
    );
    let d = pairs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "D")
        .unwrap_or_else(|| panic!("pair D in {pairs}"));
    assert_eq!(d["positive"], "D_P");
    assert_eq!(d["negative"], "D_N");
    assert_eq!(names(&d["classes"]), ["Fast"]);

    // saved and opened again: the directives with their parameters, nothing left to transfer
    let prj = c.app.project.as_ref().unwrap().file.clone();
    c.ok("save", json!({}));
    let mut again = Client::reopen(&prj);
    assert_eq!(again.directives(), win.directives());
    let dry = again.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(dry["differences"], 0, "{dry}");

    // undo takes a directive back whole
    let u = c.ok("undo", json!({"document": CHILD}));
    assert_eq!(u["undone"], "Place Parameter Set");
    assert_eq!(c.directives().len(), base + 2);
}

#[test]
fn a_directive_that_touches_nothing_says_so_and_refusals_change_nothing() {
    let mut c = Client::open("refuse");
    let depth = c.sheet_depth();
    let base = c.directives();

    for (args, code, text) in [
        (
            json!({"document": CHILD, "at": pt(ON_SIG), "kind": "parameter_set", "pair_class": "Fast"}),
            "invalid",
            "pair_class",
        ),
        (
            json!({"document": CHILD, "at": pt(ON_SIG), "kind": "parameter_set", "net_class": "A|B"}),
            "invalid",
            "net_class",
        ),
        (
            json!({"document": CHILD, "at": pt(ON_SIG), "kind": "differential_pair", "pair_class": "  "}),
            "invalid",
            "pair_class",
        ),
        (
            json!({"document": CHILD, "at": {"x": 900000.0, "y": 0.0}, "kind": "parameter_set"}),
            "invalid",
            "outside the sheet",
        ),
        (
            json!({"document": PCB, "at": pt(ON_SIG), "kind": "parameter_set"}),
            "wrong_document_kind",
            "",
        ),
    ] {
        let e = c.err("place_directive", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(e["message"].as_str().unwrap().contains(text), "{args}: {e}");
    }
    // the schema refuses what it does not know before the tool runs
    c.id += 1;
    let line = json!({"jsonrpc": "2.0", "id": c.id, "method": "tools/call", "params": {"name": "place_directive",
        "arguments": {"document": CHILD, "at": pt(ON_SIG), "kind": "room"}}});
    let resp: Value =
        serde_json::from_str(&c.server.handle(&mut c.app, &line.to_string()).unwrap()).unwrap();
    assert_eq!(resp["error"]["code"], -32602, "{resp}");
    assert_eq!(c.sheet_depth(), depth);
    assert_eq!(c.directives(), base);

    // in empty space: placed like a click there, and the answer says what Update PCB Document would say later
    let r = c.tool(
        "place_directive",
        json!({"document": CHILD, "at": {"x": 9000.0, "y": 7000.0}, "kind": "parameter_set", "net_class": "Lost"}),
    );
    assert_eq!(r["isError"], false, "{r}");
    let d = &r["structuredContent"];
    assert_eq!(d["net"], Value::Null);
    assert_eq!(d["bus"], Value::Null);
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("touches no net"),
        "{r}"
    );
    assert_eq!(c.sheet_depth(), depth + 1);
    let nets = c.ok("list_nets", json!({}));
    let w = names(&nets["class_warnings"]);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("touches no net"), "{w:?}");
    assert!(nets["nets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|n| n.get("classes").is_none()));
}
