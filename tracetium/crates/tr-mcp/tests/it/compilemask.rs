//! Phase 20 (spec R3 §11, after Q-092): `place_compile_mask` = Place › Directives › Compile Mask and
//! `set_compile_mask` = Properties › Collapsed. The tools make what the menu command and the Properties box make
//! (one undo step each), say what the compiler no longer sees, and the reading tools mark hidden objects.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const CHILD: &str = "Child.SchDoc";

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> (Client, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tr-mcp-mask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        (Client::reopen(&prj), prj)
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
    fn depth(&mut self) -> usize {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 1}));
        let p = self.app.project.as_mut().unwrap();
        p.editor(CHILD).unwrap().undo_depth()
    }
    fn masks(&mut self) -> usize {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 1}));
        let p = self.app.project.as_mut().unwrap();
        p.editor(CHILD)
            .unwrap()
            .sheet
            .of_kind(SchKind::CompileMask)
            .count()
    }
    /// A new resistor with a wire from pin 1 to a net label MASKT outside the part: returns (part id, designator,
    /// the corners of a rectangle that wholly holds the part and nothing of the wire's far end).
    fn part_on_a_net(&mut self) -> (u64, String, Value, Value) {
        let r = self.ok(
            "place_part",
            json!({"document": CHILD, "name": "RES", "at": {"x": 5000.0, "y": 5500.0}}),
        );
        let a = self.ok("annotate", json!({"mode": "quiet"}));
        assert_eq!(a["changed"], 1, "{a}");
        let id = r["id"].as_u64().unwrap();
        let pins: Vec<(f64, f64)> = r["object"]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["at"][0].as_f64().unwrap(), p["at"][1].as_f64().unwrap()))
            .collect();
        let one = r["object"]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .position(|p| p["number"] == "1")
            .unwrap();
        // the wire leaves the part away from the other pin and ends 1000 mil further
        let other = pins[1 - one];
        let (px, py) = pins[one];
        let far = if (px - other.0).abs() > (py - other.1).abs() {
            (px + (px - other.0).signum() * 1000.0, py)
        } else {
            (px, py + (py - other.1).signum() * 1000.0)
        };
        self.ok(
            "place_wire",
            json!({"document": CHILD, "points": [{"x": px, "y": py}, {"x": far.0, "y": far.1}]}),
        );
        self.ok(
            "place_net_label",
            json!({"document": CHILD, "at": {"x": far.0, "y": far.1}, "name": "MASKT"}),
        );
        let xs = [pins[0].0, pins[1].0, 5000.0];
        let ys = [pins[0].1, pins[1].1, 5500.0];
        let min = |v: &[f64]| v.iter().cloned().fold(f64::MAX, f64::min) - 100.0;
        let max = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max) + 100.0;
        let des = self.ok(
            "get_sheet",
            json!({"document": CHILD, "kinds": ["Component"], "limit": 500}),
        )["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .unwrap()["designator"]
            .as_str()
            .unwrap()
            .to_string();
        (
            id,
            des,
            json!({"x": min(&xs), "y": min(&ys)}),
            json!({"x": max(&xs), "y": max(&ys)}),
        )
    }
    /// Is a pin of `des` in any net of the design?
    fn in_a_net(&mut self, des: &str) -> bool {
        let n = self.ok("list_nets", json!({"limit": 500}));
        let lead = format!("{des}-");
        n["nets"].as_array().unwrap().iter().any(|net| {
            net["pins"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().unwrap().starts_with(&lead))
        })
    }
    fn part_row(&mut self, id: u64) -> Value {
        self.ok("list_parts", json!({"limit": 500}))["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id && p["document"] == CHILD)
            .unwrap()
            .clone()
    }
    fn sheet_object(&mut self, id: u64) -> Value {
        self.ok("get_sheet", json!({"document": CHILD, "limit": 500}))["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .unwrap()
            .clone()
    }
}

#[test]
fn a_mask_hides_the_part_it_wholly_holds_and_undo_brings_it_back() {
    let (mut c, _) = Client::open("place");
    let (part, des, from, to) = c.part_on_a_net();
    assert!(c.in_a_net(&des), "{des} is on MASKT before the mask");
    let d0 = c.depth();
    let m = c.ok(
        "place_compile_mask",
        json!({"document": CHILD, "from": from, "to": to}),
    );
    assert_eq!(m["undo"], "Place Compile Mask", "{m}");
    assert_eq!(m["object"]["kind"], "CompileMask", "{m}");
    assert_eq!(m["object"]["collapsed"], false, "{m}");
    assert_eq!(m["newly_hidden"], json!([part]), "{m}");
    assert!(
        m["hidden"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["id"] == part && h["kind"] == "Component" && h["label"] == des.as_str()),
        "{m}"
    );
    assert_eq!(c.depth(), d0 + 1, "one undo step");
    assert_eq!(c.masks(), 1);
    // the reading tools say so, and the compiled design no longer has the part's pins
    assert_eq!(c.sheet_object(part)["masked"], true);
    assert_eq!(c.part_row(part)["masked"], true);
    assert!(!c.in_a_net(&des), "{des} left the nets");
    let mask = m["id"].as_u64().unwrap();
    assert!(c.sheet_object(mask).get("masked").is_none());

    let u = c.ok("undo", json!({"document": CHILD}));
    assert_eq!(u["undone"], "Place Compile Mask", "{u}");
    assert_eq!(c.masks(), 0);
    assert!(c.sheet_object(part).get("masked").is_none());
    assert!(c.part_row(part).get("masked").is_none());
    assert!(c.in_a_net(&des), "{des} is back");
}

#[test]
fn a_mask_that_only_partly_covers_hides_nothing_and_bad_corners_are_refused() {
    let (mut c, _) = Client::open("partly");
    let (part, des, from, to) = c.part_on_a_net();
    // half of the rectangle: the part's location stays inside, one pin end does not
    let mid = json!({"x": (from["x"].as_f64().unwrap() + to["x"].as_f64().unwrap()) / 2.0,
        "y": (from["y"].as_f64().unwrap() + to["y"].as_f64().unwrap()) / 2.0});
    let obj = c.sheet_object(part);
    let horizontal = obj["pins"][0]["at"][1] == obj["pins"][1]["at"][1];
    let half_to = if horizontal {
        json!({"x": mid["x"], "y": to["y"]})
    } else {
        json!({"x": to["x"], "y": mid["y"]})
    };
    let m = c.ok(
        "place_compile_mask",
        json!({"document": CHILD, "from": from, "to": half_to}),
    );
    assert_eq!(m["newly_hidden"], json!([]), "{m}");
    assert!(c.in_a_net(&des));
    assert!(c.sheet_object(part).get("masked").is_none());

    let d = c.depth();
    let e = c.err(
        "place_compile_mask",
        json!({"document": CHILD, "from": from, "to": {"x": from["x"], "y": to["y"]}}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    let e = c.err(
        "place_compile_mask",
        json!({"document": CHILD, "from": from, "to": {"x": 900000.0, "y": 100.0}}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    let e = c.err(
        "set_compile_mask",
        json!({"document": CHILD, "id": part, "collapsed": true}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    let e = c.err(
        "set_compile_mask",
        json!({"document": CHILD, "id": 4_000_000, "collapsed": true}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(c.depth(), d, "a refused call changes nothing");
    assert_eq!(c.masks(), 1);
}

#[test]
fn collapsed_disables_the_mask_and_the_state_is_read_back_from_the_file() {
    let (mut c, prj) = Client::open("collapse");
    let (part, des, from, to) = c.part_on_a_net();
    let m = c.ok(
        "place_compile_mask",
        json!({"document": CHILD, "from": from, "to": to}),
    );
    let mask = m["id"].as_u64().unwrap();
    let d0 = c.depth();
    let s = c.ok(
        "set_compile_mask",
        json!({"document": CHILD, "id": mask, "collapsed": true}),
    );
    assert_eq!(s["undo"], "Change Collapsed", "{s}");
    assert_eq!(s["changed"], true, "{s}");
    assert_eq!(s["before"], false, "{s}");
    assert_eq!(s["no_longer_hidden"], json!([part]), "{s}");
    assert_eq!(s["newly_hidden"], json!([]), "{s}");
    assert_eq!(s["hidden"], json!([]), "{s}");
    assert_eq!(c.depth(), d0 + 1);
    assert_eq!(c.sheet_object(mask)["collapsed"], true);
    assert!(c.in_a_net(&des));
    // the same state again: nothing changes, no undo step
    let s = c.ok(
        "set_compile_mask",
        json!({"document": CHILD, "id": mask, "collapsed": true}),
    );
    assert_eq!(s["changed"], false, "{s}");
    assert_eq!(c.depth(), d0 + 1);

    // saved collapsed, read back collapsed (our own key – the reference's key is UNVERIFIED)
    c.ok("save", json!({}));
    let mut c = Client::reopen(&prj);
    assert_eq!(c.masks(), 1);
    let all = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["CompileMask"]}),
    );
    assert_eq!(all["total"], 1, "{all}");
    let mask = all["objects"][0]["id"].as_u64().unwrap();
    assert_eq!(all["objects"][0]["collapsed"], true, "{all}");
    assert!(c.in_a_net(&des));
    let s = c.ok(
        "set_compile_mask",
        json!({"document": CHILD, "id": mask, "collapsed": false}),
    );
    assert_eq!(s["changed"], true, "{s}");
    assert_eq!(s["newly_hidden"].as_array().unwrap().len(), 1, "{s}");
    assert!(!c.in_a_net(&des));
    // saved active, read back active
    c.ok("save", json!({}));
    let mut c = Client::reopen(&prj);
    let all = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["CompileMask"]}),
    );
    assert_eq!(all["objects"][0]["collapsed"], false, "{all}");
    assert!(!c.in_a_net(&des));
    let parts = c.ok("list_parts", json!({"limit": 500}));
    assert!(
        parts["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["designator"] == des.as_str() && p["masked"] == true),
        "{parts}"
    );
}
