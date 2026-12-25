//! Phase 26 tools (spec R3 §11): creating, deleting, renaming and re-ordering design rules through the Rules
//! editor's working copy – add_rule (New Rule), delete_rule (Delete Rule), set_rule priority / new_name. Each call
//! is the editor's Apply: one undo step "Edit Design Rules"; the checks read the result; the file keeps it.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::RuleType;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-rules-{name}-{}", std::process::id()));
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
        c.ok("get_board", json!({"document": PCB}));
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
    fn revision(&self) -> u64 {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.ed.revision,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn undo_depth(&mut self) -> usize {
        let p = self.app.project.as_mut().unwrap();
        p.board_editor(PCB).unwrap().undo_depth()
    }
    fn rules(&mut self) -> Vec<Value> {
        self.ok("get_rules", json!({"document": PCB}))["rules"]
            .as_array()
            .unwrap()
            .clone()
    }
    /// (name, priority) of the rules of one kind, in priority order.
    fn order(&mut self, kind: &str) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = self
            .rules()
            .iter()
            .filter(|r| r["kind"] == kind)
            .map(|r| {
                (
                    r["name"].as_str().unwrap().to_string(),
                    r["priority"].as_u64().unwrap(),
                )
            })
            .collect();
        v.sort_by_key(|x| x.1);
        v
    }
    fn rule(&mut self, name: &str) -> Option<Value> {
        self.rules().into_iter().find(|r| r["name"] == name)
    }
}

const PCB: &str = "Demo.PcbDoc";

fn field<'a>(rule: &'a Value, name: &str) -> &'a Value {
    rule["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["field"] == name)
        .unwrap_or_else(|| panic!("no field {name} in {rule}"))
}

#[test]
fn a_new_rule_is_the_editors_new_rule_filled_in_and_applied_as_one_undo_step() {
    let mut c = Client::open("add");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let widths0 = c.order("Width");
    assert!(!widths0.is_empty(), "the sample board has width rules");
    let depth = c.undo_depth();

    // New Rule with nothing else = what the window's New Rule gives (a second application, the window's calls)
    let mut win = Client::open("add-window");
    win.app.open_rules_editor(PCB);
    let mut w = win.app.rules_editor.take().unwrap();
    let wkey = w.new_rule(&RuleType::Width).unwrap();
    let (wname, wprio) = {
        let r = w.rule(wkey).unwrap();
        (r.name().to_string(), r.priority())
    };
    let plain = c.ok("add_rule", json!({"type": "width"}));
    assert_eq!(plain["undo"], "Edit Design Rules");
    assert_eq!(plain["rule"]["name"], wname.as_str());
    assert_eq!(plain["rule"]["priority"], wprio);
    assert_eq!(plain["rule"]["priority"], 1);
    assert_eq!(plain["rule"]["scope1_text"], "All");
    assert_eq!(plain["rule"]["type"], "Width");
    assert_eq!(
        plain["rules_of_type"].as_u64().unwrap() as usize,
        widths0.len() + 1
    );
    assert_eq!(c.undo_depth(), depth + 1, "ONE undo step");
    assert!(
        c.app.rules_editor.is_none(),
        "the editor window is not left open"
    );
    // the others moved down, in their order
    let widths1 = c.order("Width");
    assert_eq!(widths1[0].0, wname);
    let moved: Vec<&str> = widths1[1..].iter().map(|x| x.0.as_str()).collect();
    let was: Vec<&str> = widths0.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(moved, was);
    let prios: Vec<u64> = widths1.iter().map(|x| x.1).collect();
    assert_eq!(prios, (1..=widths1.len() as u64).collect::<Vec<_>>());
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(c.order("Width"), widths0);

    // the form filled in by the same call: name, scope, values, place in the order – still one step
    let r = c.ok(
        "add_rule",
        json!({"type": "Width", "name": "Width_Power", "scope1": "InNet('SIG')", "priority": 2,
            "values": {"MINLIMIT": 0.4, "PREFEREDWIDTH": 0.5, "MAXLIMIT": 1}}),
    );
    assert_eq!(c.undo_depth(), depth + 1);
    let rule = &r["rule"];
    assert_eq!(rule["name"], "Width_Power");
    assert_eq!(rule["scope1_text"], "InNet('SIG')");
    assert_eq!(rule["enabled"], true);
    assert_eq!(field(rule, "MINLIMIT")["value"], 0.4);
    assert_eq!(field(rule, "PREFEREDWIDTH")["value"], 0.5);
    assert_eq!(field(rule, "MAXLIMIT")["value"], 1.0);
    let expected_place = 2.min(widths0.len() as u64 + 1);
    assert_eq!(rule["priority"], expected_place);
    // the model the router and the checks read
    assert!(c
        .app
        .project
        .as_ref()
        .unwrap()
        .boards
        .get(PCB)
        .and_then(|b| b.as_ref().ok())
        .unwrap()
        .board()
        .rules()
        .iter()
        .any(|r| r.name == "Width_Power" && r.enabled));

    // saved and read back by a second application
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    let back = d
        .rule("Width_Power")
        .expect("the saved file holds the rule");
    assert_eq!(back["scope1_text"], "InNet('SIG')");
    assert_eq!(back["priority"], expected_place);
    assert_eq!(field(&back, "PREFEREDWIDTH")["value"], 0.5);
    assert_eq!(d.order("Width").len(), widths0.len() + 1);
}

#[test]
fn a_rule_is_renamed_reordered_and_deleted_and_undo_brings_it_back() {
    let mut c = Client::open("order");
    c.ok("add_rule", json!({"type": "Width", "name": "W_A"}));
    c.ok("add_rule", json!({"type": "Width", "name": "W_B"}));
    let o = c.order("Width");
    assert_eq!((o[0].0.as_str(), o[1].0.as_str()), ("W_B", "W_A"));
    let n = o.len() as u64;

    // priority: the rule goes to the asked place, the others close up
    let r = c.ok("set_rule", json!({"name": "W_B", "priority": n}));
    assert_eq!(r["undo"], "Edit Design Rules");
    assert_eq!(r["rule"]["priority"], n);
    let o = c.order("Width");
    assert_eq!(o[0].0, "W_A");
    assert_eq!(o.last().unwrap().0, "W_B");
    assert_eq!(
        o.iter().map(|x| x.1).collect::<Vec<_>>(),
        (1..=n).collect::<Vec<_>>()
    );
    // a place beyond the end = the end; the place it already has = nothing changed
    let e = c.err("set_rule", json!({"name": "W_B", "priority": 9999}));
    assert_eq!(e["code"], "invalid", "{e}");

    // new_name; a name another rule has is refused whole
    let r = c.ok(
        "set_rule",
        json!({"name": "W_B", "new_name": "Width_Last", "enabled": false}),
    );
    assert_eq!(r["rule"]["name"], "Width_Last");
    assert_eq!(r["rule"]["enabled"], false);
    assert!(c.rule("W_B").is_none());
    let rev = c.revision();
    let e = c.err("set_rule", json!({"name": "Width_Last", "new_name": "w_a"}));
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"].as_str().unwrap().contains("another rule"),
        "{e}"
    );
    assert_eq!(c.revision(), rev);

    // Delete Rule: gone, the rest keeps its order with priorities 1 … n-1
    let depth = c.undo_depth();
    let d = c.ok("delete_rule", json!({"name": "w_a"}));
    assert_eq!(d["undo"], "Edit Design Rules");
    assert_eq!(
        (d["deleted"].as_str(), d["type"].as_str()),
        (Some("W_A"), Some("Width"))
    );
    assert_eq!(c.undo_depth(), depth + 1);
    assert!(c.rule("W_A").is_none());
    let left = c.order("Width");
    assert_eq!(left.len() as u64, n - 1);
    assert_eq!(
        left.iter().map(|x| x.1).collect::<Vec<_>>(),
        (1..n).collect::<Vec<_>>()
    );
    assert_eq!(d["rules_of_type"].as_array().unwrap().len() as u64, n - 1);
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Edit Design Rules");
    assert!(c.rule("W_A").is_some());
    assert_eq!(c.order("Width")[0].0, "W_A");
    let e = c.err("delete_rule", json!({"name": "No Such Rule"}));
    assert_eq!(e["code"], "not_found");
}

#[test]
fn the_check_reads_a_created_rule_and_forgets_a_deleted_one() {
    let mut c = Client::open("drc");
    // violations of the Clearance rule type in a run_drc answer
    let count = |v: &Value| {
        v["by_rule_type"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["rule_type"] == "Clearance"))
            .and_then(|t| t["violations"].as_u64())
            .unwrap_or_else(|| panic!("{v}"))
    };
    let before = c.ok("run_drc", json!({"document": PCB}));
    // a clearance no board keeps: the batch check reports what it did not report before
    let r = c.ok(
        "add_rule",
        json!({"type": "Clearance", "name": "Clearance_Wide", "values": {"CLEARANCE": 20}}),
    );
    assert_eq!(r["rule"]["priority"], 1);
    let wide = c.ok("run_drc", json!({"document": PCB}));
    assert!(count(&wide) > count(&before), "{before} / {wide}");
    c.ok("delete_rule", json!({"name": "Clearance_Wide"}));
    let after = c.ok("run_drc", json!({"document": PCB}));
    assert_eq!(count(&after), count(&before));
}

#[test]
fn what_the_editor_refuses_is_refused_and_nothing_is_written() {
    let mut c = Client::open("refuse");
    let rules0 = c.rules();
    let rev = c.revision();
    // a type New Rule cannot make on this board: the window's own reason, and the list of types that work
    c.app.open_rules_editor(PCB);
    let w = c.app.rules_editor.take().unwrap();
    let blocked = tr_model::RULE_TYPES
        .iter()
        .find(|i| w.new_rule_blocked(&i.ty).is_some())
        .expect("a rule type without a rule and without a template");
    let why = w.new_rule_blocked(&blocked.ty).unwrap();
    let e = c.err("add_rule", json!({"type": blocked.name}));
    assert_eq!(e["code"], "invalid");
    assert!(e["message"].as_str().unwrap().contains(why), "{e}");
    assert!(e["hint"].as_str().unwrap().contains("Width"), "{e}");
    for (args, what) in [
        (json!({"type": "No Such Type"}), "not a rule type"),
        (
            json!({"type": "Width", "name": "Clearance"}),
            "another rule",
        ),
        (json!({"type": "Width", "name": "A|B"}), "name"),
        (json!({"type": "Width", "scope1": "InNet("}), "scope 1"),
        (
            json!({"type": "Width", "values": {"MINLIMIT": 2, "MAXLIMIT": 1, "PREFEREDWIDTH": 1.5}}),
            "invalid",
        ),
        (
            json!({"type": "Width", "values": {"NOPE": 1}}),
            "no value named",
        ),
        (json!({"type": "Width", "scope2": "All"}), "one scope only"),
    ] {
        let e = c.err("add_rule", args.clone());
        assert_eq!(e["code"], "invalid", "{args}: {e}");
        assert!(
            e["message"].as_str().unwrap().to_lowercase().contains(what),
            "{args}: {e}"
        );
    }
    assert_eq!(c.revision(), rev);
    assert_eq!(c.rules(), rules0);
    assert!(c.app.rules_editor.is_none());

    // the window waits for the user: the rule tools answer busy
    c.app.show_place_part = true;
    for (tool, args) in [
        ("add_rule", json!({"type": "Width"})),
        ("delete_rule", json!({"name": "Clearance"})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
    c.app.show_place_part = false;
    // the user's own open Rules editor is left alone
    c.app.open_rules_editor(PCB);
    let e = c.err("add_rule", json!({"type": "Width"}));
    assert_eq!(e["code"], "busy");
    assert!(c.app.rules_editor.is_some());
}

/// A new clearance is every pair's; the answer says how many had a value of their own.
#[test]
fn set_rule_says_which_values_a_new_clearance_replaced() {
    let mut c = Client::open("edge");
    let edge = json!({"type": "Board Outline Clearance", "name": "Edge"});
    c.ok("add_rule", edge);
    let set = |c: &mut Client, mm: f64| {
        let r = c.tool(
            "set_rule",
            json!({"name": "Edge", "values": {"CLEARANCE": mm}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        r.to_string().contains("replaced the values 9 pairs")
    };
    assert!(set(&mut c, 0.5));
    assert!(!set(&mut c, 0.6), "none is left");
}
