//! Phase 17 (spec R3 §11): `set_parameter` = Properties › Parameters of a schematic part – Add, a new value, the
//! Visible box, the ✕ of a row. The tool makes what the panel's own entry points make (one undo step each), the
//! parameters are read back with get_sheet, and a `ClassName` parameter becomes a component class of the design
//! (list_parts) that Update PCB Document brings to the board (get_board).

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::{SchId, SchKind};
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

/// A parameter of a part as the tests compare it: (name, value, hidden, x, y).
type Param = (String, String, bool, i64, i64);

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-parameters-{name}-{}", std::process::id()));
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
    /// Two more resistors on the child sheet (R2, R3).
    fn two_new_parts(&mut self) {
        for x in [3000.0, 5000.0] {
            self.ok(
                "place_part",
                json!({"document": CHILD, "name": "RES", "at": {"x": x, "y": 4000.0}}),
            );
        }
        let a = self.ok("annotate", json!({"mode": "quiet"}));
        assert_eq!(a["changed"], 2, "{a}");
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
    fn part_id(&mut self, designator: &str) -> u64 {
        let p = self.part(designator);
        assert_eq!(p["document"], CHILD, "{p}");
        p["id"].as_u64().unwrap()
    }
    /// The parameters of a part in the model (Comment included), in the sheet's order.
    fn params(&mut self, part: u64) -> Vec<Param> {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 1}));
        let p = self.app.project.as_mut().unwrap();
        let s = &p.editor(CHILD).unwrap().sheet;
        s.children(SchId(part as u32))
            .filter(|c| c.kind == SchKind::Parameter)
            .map(|c| {
                (
                    c.name.clone(),
                    c.text.clone(),
                    c.hidden,
                    c.location.x,
                    c.location.y,
                )
            })
            .collect()
    }
    /// The part as get_sheet shows it.
    fn sheet_part(&mut self, part: u64) -> Value {
        let s = self.ok(
            "get_sheet",
            json!({"document": CHILD, "kinds": ["Component"], "limit": 1000}),
        );
        s["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == part)
            .unwrap_or_else(|| panic!("part {part} in {s}"))
            .clone()
    }
    fn board_class(&mut self, name: &str) -> Option<Vec<String>> {
        let classes = self.ok("get_board", json!({"document": PCB, "part": "classes"}));
        classes["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == "component" && x["name"] == name)
            .map(|x| names(&x["members"]))
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("a list, not {v}"))
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_parameter_set_by_the_tool_is_the_panel_s_and_its_class_reaches_the_board() {
    let mut c = Client::open("set");
    c.two_new_parts();
    let r2 = c.part_id("R2");
    let depth = c.sheet_depth();
    let base = c.params(r2);
    assert!(
        !base.iter().any(|p| p.0.eq_ignore_ascii_case("ClassName")),
        "{base:?}"
    );
    assert_eq!(
        c.part("R2").get("classes").map(names),
        Some(vec!["Child".to_string()])
    );

    // Add: a new hidden parameter – ONE undo step, the design names the class at once
    let a = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "ClassName", "value": "Hot"}),
    );
    assert_eq!(a["action"], "added", "{a}");
    assert_eq!(a["undo"], "Add Parameter");
    assert_eq!(a["designator"], "R2");
    assert_eq!(a["part"], r2);
    assert_eq!(
        (&a["name"], &a["value"], &a["visible"]),
        (&json!("ClassName"), &json!("Hot"), &json!(false))
    );
    assert_eq!(a["before"], Value::Null);
    assert_eq!(a["modified"], json!([CHILD]));
    assert_eq!(names(&a["component_classes"]), ["Child", "Hot"]);
    assert_eq!(a["parameters"]["ClassName"]["value"], "Hot");
    assert_eq!(a["parameters"]["ClassName"]["id"], a["id"]);
    assert_eq!(c.sheet_depth(), depth + 1);
    assert_eq!(c.params(r2).len(), base.len() + 1);

    // the same value again: refused, nothing changes
    let e = c.err(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "classname", "value": "Hot"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert_eq!(c.sheet_depth(), depth + 1);

    // a new value (the name is found without case), then the Visible box, then both at once
    let v = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "classname", "value": "Hot, Cold"}),
    );
    assert_eq!(v["action"], "changed", "{v}");
    assert_eq!(v["undo"], "Change ClassName");
    assert_eq!(v["name"], "ClassName");
    assert_eq!(v["before"], json!({"value": "Hot", "visible": false}));
    assert_eq!(v["id"], a["id"]);
    assert_eq!(names(&v["component_classes"]), ["Child", "Cold", "Hot"]);
    let s = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "ClassName", "visible": true}),
    );
    assert_eq!(s["undo"], "Show ClassName");
    assert_eq!(
        (&s["value"], &s["visible"]),
        (&json!("Hot, Cold"), &json!(true))
    );
    let b = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "ClassName", "value": "Hot", "visible": false}),
    );
    assert_eq!(b["undo"], "Change ClassName");
    assert_eq!(b["before"], json!({"value": "Hot, Cold", "visible": true}));
    assert_eq!((&b["value"], &b["visible"]), (&json!("Hot"), &json!(false)));
    assert_eq!(c.sheet_depth(), depth + 4, "one undo step per call");
    // a second parameter, visible from the start, with an empty value
    let n = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "Tolerance", "visible": true}),
    );
    assert_eq!(
        (&n["action"], &n["value"], &n["visible"]),
        (&json!("added"), &json!(""), &json!(true))
    );
    assert!(n.get("component_classes").is_none(), "{n}");

    // the same parameters as the panel's own entry points make on a second application
    let mut win = Client::open("set-window");
    win.two_new_parts();
    assert_eq!(win.part_id("R2"), r2);
    {
        let ed = win.app.project.as_mut().unwrap().editor(CHILD).unwrap();
        let part = SchId(r2 as u32);
        let id = tr_ui::place::add_parameter(ed, part, "ClassName", "Hot", false).unwrap();
        assert_eq!(
            tr_ui::place::change_parameter(ed, id, Some("Hot, Cold"), None).as_deref(),
            Some("Change ClassName")
        );
        assert_eq!(
            tr_ui::place::change_parameter(ed, id, None, Some(true)).as_deref(),
            Some("Show ClassName")
        );
        assert_eq!(
            tr_ui::place::change_parameter(ed, id, Some("Hot"), Some(false)).as_deref(),
            Some("Change ClassName")
        );
        assert_eq!(
            tr_ui::place::change_parameter(ed, id, Some("Hot"), Some(false)),
            None
        );
        tr_ui::place::add_parameter(ed, part, "Tolerance", "", true).unwrap();
    }
    assert_eq!(c.params(r2), win.params(r2));

    // read back: the sheet, the parts list
    let o = c.sheet_part(r2);
    assert_eq!(o["parameters"]["ClassName"]["value"], "Hot", "{o}");
    assert_eq!(o["parameters"]["ClassName"]["visible"], false);
    assert_eq!(
        o["parameters"]["Tolerance"],
        json!({"value": "", "visible": true, "id": n["id"]})
    );
    assert!(
        o["parameters"].get("Comment").is_none(),
        "the comment has its own field: {o}"
    );
    assert_eq!(names(&c.part("R2")["classes"]), ["Child", "Hot"]);
    assert_eq!(names(&c.part("R3")["classes"]), ["Child"]);

    // the transfer: the class comes to the board with its member
    assert_eq!(c.board_class("Hot"), None);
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
    assert!(
        rows.iter()
            .any(|x| x == "Add Component Class Members: R2 to Hot"),
        "{rows:?}"
    );
    assert_eq!(c.board_class("Hot"), Some(vec!["R2".to_string()]));

    // saved and opened again: the parameters are in the file, nothing is left to transfer
    let prj = c.app.project.as_ref().unwrap().file.clone();
    c.ok("save", json!({}));
    let mut again = Client::reopen(&prj);
    assert_eq!(again.params(r2), win.params(r2));
    let dry = again.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(dry["differences"], 0, "{dry}");

    // the ✕ of the row: removed in one step, the class loses the part; undo brings the parameter back
    let depth = c.sheet_depth();
    let x = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r2, "name": "CLASSNAME", "remove": true}),
    );
    assert_eq!(x["action"], "removed", "{x}");
    assert_eq!(x["undo"], "Remove Parameter");
    assert_eq!((&x["value"], &x["visible"]), (&Value::Null, &Value::Null));
    assert_eq!(names(&x["component_classes"]), ["Child"]);
    assert!(x["parameters"].get("ClassName").is_none(), "{x}");
    assert_eq!(c.sheet_depth(), depth + 1);
    assert_eq!(names(&c.part("R2")["classes"]), ["Child"]);
    let u = c.ok("undo", json!({"document": CHILD}));
    assert_eq!(u["undone"], "Remove Parameter");
    assert_eq!(c.params(r2), win.params(r2));
}

#[test]
fn refusals_of_set_parameter_change_nothing() {
    let mut c = Client::open("refuse");
    let r1 = c.part_id("R1");
    let depth = c.sheet_depth();
    let base = c.params(r1);
    let wire = {
        let s = c.ok("get_sheet", json!({"document": CHILD, "kinds": ["Wire"]}));
        s["objects"][0]["id"]
            .as_u64()
            .expect("a wire on the child sheet")
    };

    for (args, code, text) in [
        (
            json!({"document": CHILD, "id": r1, "name": "Designator", "value": "R9"}),
            "invalid",
            "designator",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "A|B", "value": "1"}),
            "invalid",
            "name",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "  ", "value": "1"}),
            "invalid",
            "name",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "Power", "value": "1|2"}),
            "invalid",
            "value",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "Power", "value": "1\n2"}),
            "invalid",
            "value",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "Power", "value": "1", "remove": true}),
            "invalid",
            "remove",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "Power", "remove": true}),
            "not_found",
            "no parameter",
        ),
        (
            json!({"document": CHILD, "id": r1, "name": "comment", "remove": true}),
            "invalid",
            "Comment",
        ),
        (
            json!({"document": CHILD, "id": wire, "name": "Power", "value": "1"}),
            "invalid",
            "part",
        ),
        (
            json!({"document": CHILD, "id": 999_999, "name": "Power", "value": "1"}),
            "not_found",
            "",
        ),
        (
            json!({"document": PCB, "id": r1, "name": "Power", "value": "1"}),
            "wrong_document_kind",
            "",
        ),
    ] {
        let e = c.err("set_parameter", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(e["message"].as_str().unwrap().contains(text), "{args}: {e}");
    }
    assert_eq!(c.sheet_depth(), depth);
    assert_eq!(c.params(r1), base);
    let st = c.ok("get_status", json!({}));
    assert!(st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["modified"] == false));

    // the comment is a parameter too: its value changes here as well as through set_text
    let old = base
        .iter()
        .find(|p| p.0.eq_ignore_ascii_case("Comment"))
        .map(|p| p.1.clone())
        .expect("the sample resistor has a comment");
    let k = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "Comment", "value": "4k7"}),
    );
    assert_eq!(k["action"], "changed", "{k}");
    assert_eq!(k["before"]["value"], old);
    assert_eq!(c.sheet_part(r1)["comment"], "4k7");
    assert_eq!(c.sheet_depth(), depth + 1);
}

/// Q-340: a locked parameter keeps its name and value – in the panel's entry points and in the tool – but is removed
/// like any other (Q-355); its Visible box still works; Lock and Show Parameter Name are one undo step each.
#[test]
fn a_locked_parameter_keeps_its_value_but_can_be_removed() {
    let mut c = Client::open("locked");
    let r1 = c.part_id("R1");
    c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "Power", "value": "1"}),
    );
    let pid = {
        let ed = c.app.project.as_mut().unwrap().editor(CHILD).unwrap();
        let pid = ed
            .sheet
            .children(SchId(r1 as u32))
            .find(|o| o.name == "Power")
            .map(|o| o.id)
            .unwrap();
        let depth = ed.undo_depth();
        assert_eq!(
            tr_ui::place::set_parameter_locked(ed, pid, true).as_deref(),
            Some("Lock Power")
        );
        assert_eq!(tr_ui::place::set_parameter_locked(ed, pid, true), None);
        assert_eq!(ed.undo_depth(), depth + 1);
        assert!(tr_ui::place::parameter_value_locked(&ed.sheet, pid));
        assert_eq!(
            tr_ui::place::change_parameter(ed, pid, Some("2"), None),
            None
        );
        assert_eq!(tr_ui::place::rename_parameter(ed, pid, "Watts"), None);
        assert_eq!(tr_ui::place::edit_text(ed, pid, "3"), None);
        assert_eq!(
            tr_ui::place::change_parameter(ed, pid, None, Some(true)).as_deref(),
            Some("Show Power")
        );
        assert_eq!(
            tr_ui::place::set_parameter_show_name(ed, pid, true).as_deref(),
            Some("Show Parameter Name Power")
        );
        let o = ed.sheet.get(pid).unwrap();
        assert_eq!(ed.sheet.designator_shown(o), "Power: 1");
        pid
    };
    let e = c.err(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "Power", "value": "2"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(e["message"].as_str().unwrap().contains("locked"), "{e}");
    // the lock does not protect the row from removal (measured, Q-355); Undo brings it back locked
    let r = c.ok(
        "set_parameter",
        json!({"document": CHILD, "id": r1, "name": "Power", "remove": true}),
    );
    assert_eq!(r["action"], "removed", "{r}");
    let ed = c.app.project.as_mut().unwrap().editor(CHILD).unwrap();
    assert!(ed.sheet.get(pid).is_none());
    ed.undo();
    assert!(tr_ui::place::parameter_value_locked(&ed.sheet, pid));
    assert_eq!(ed.sheet.get(pid).unwrap().text, "1");
    assert_eq!(
        tr_ui::place::set_parameter_locked(ed, pid, false).as_deref(),
        Some("Unlock Power")
    );
    assert_eq!(
        tr_ui::place::change_parameter(ed, pid, Some("2"), None).as_deref(),
        Some("Change Power")
    );
    assert_eq!(
        tr_ui::place::rename_parameter(ed, pid, "Watts"),
        Some("Rename Parameter")
    );
}
