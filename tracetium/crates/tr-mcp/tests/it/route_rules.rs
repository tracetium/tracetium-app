//! Phase 5 part 2 (spec R3 §3 "grows with the heavy-block items"): the interactive router driven by two points,
//! one rule changed through the Rules editor's working copy, the global snap grid, a component turned by any angle.
//! Every write is ONE undo step with the label the window's command makes; a refused call changes nothing.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-route-{name}-{}", std::process::id()));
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
    fn board(&self) -> &tr_model::Board {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.board(),
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn revision(&self) -> u64 {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.ed.revision,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn counts(&mut self) -> Value {
        self.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone()
    }
    fn rule(&mut self, name: &str) -> Value {
        self.ok("get_rules", json!({"document": PCB}))["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("no rule {name}"))
            .clone()
    }
}

const PCB: &str = "Demo.PcbDoc";
// the sample board's free pads of net DP_P
const P1: (f64, f64) = (6.4, 8.2);
const P2: (f64, f64) = (33.0, 8.2);

/// A length the tools put on the board file's own grid (1e-4 mil).
fn near(c: tr_model::Coord, mm: f64) -> bool {
    (c - tr_model::units::mm(mm)).abs() <= tr_model::units::mil(0.0001)
}

fn field<'a>(rule: &'a Value, name: &str) -> &'a Value {
    rule["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["field"] == name)
        .unwrap_or_else(|| panic!("no field {name} in {rule}"))
}

#[test]
fn the_router_leads_a_track_between_two_pads_as_one_undo_step() {
    let mut c = Client::open("route");
    let b0 = c.counts();
    let r = c.ok(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": P1.0, "y": P1.1}, "to": {"x": P2.0, "y": P2.1}}),
    );
    assert_eq!(r["undo"], "Interactive Routing");
    assert_eq!(r["net"], "DP_P", "the start pad gives the net");
    let ids = r["tracks"].as_array().unwrap();
    assert!(!ids.is_empty());
    assert_eq!(r["vias"], json!([]));
    // straight between the pads: the length is their distance
    let len = r["length"].as_f64().unwrap();
    assert!((len - (P2.0 - P1.0)).abs() < 0.01, "length {len}");
    let net = c.board().net_by_name("DP_P").unwrap().id;
    for id in ids {
        let t = c
            .board()
            .track(tr_model::TrackId(id.as_u64().unwrap()))
            .unwrap();
        assert_eq!(t.net, Some(net));
        assert!(near(t.width, 0.254), "the width rule's preferred width");
    }
    // the session is the tool's own: the window is not left in a routing session
    assert!(c.app.route.is_none());
    assert_eq!(
        c.ok("get_status", json!({}))["waiting_for_user"],
        Value::Null
    );
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Interactive Routing");
    assert_eq!(c.counts(), b0);
}

#[test]
fn a_via_at_the_end_changes_the_layer_and_names_where_to_go_on() {
    let mut c = Client::open("via");
    let b0 = c.counts();
    let r = c.ok(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": P1.0, "y": P1.1}, "to": {"x": 12.0, "y": 8.2},
            "via_at_end": true, "width": 0.3, "mode": "walkaround", "corners": "90"}),
    );
    assert_eq!(r["vias"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["undo"], "Interactive Routing");
    let next = r["continue_at"].clone();
    assert_eq!(next["layer"], "Bottom Layer");
    assert_eq!(next["at"], json!([12.0, 8.2]));
    let b1 = c.counts();
    assert_eq!(b1["vias"].as_u64(), Some(b0["vias"].as_u64().unwrap() + 1));
    for id in r["tracks"].as_array().unwrap() {
        let t = c
            .board()
            .track(tr_model::TrackId(id.as_u64().unwrap()))
            .unwrap();
        assert!(near(t.width, 0.3));
    }
    // one undo step takes the track and its via
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(c.counts(), b0);
}

#[test]
fn a_route_that_cannot_be_made_places_nothing() {
    let mut c = Client::open("refuse");
    c.counts();
    let rev = c.revision();
    let e = c.err(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": 5, "y": 5}, "to": {"x": 5, "y": 5}}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "route_track",
        json!({"layer": "Inner 7", "from": {"x": 5, "y": 5}, "to": {"x": 9, "y": 5}}),
    );
    assert_eq!(e["code"], "not_found");
    // a wall of another net from edge to edge of the board and beyond: walkaround finds no way through it
    c.ok(
        "place_track",
        json!({"layer": "Top Layer", "net": "GND", "width": 0.5,
            "points": [{"x": 20, "y": -200}, {"x": 20, "y": 200}]}),
    );
    let rev1 = c.revision();
    assert_ne!(rev, rev1);
    let b1 = c.counts();
    let e = c.err(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": P1.0, "y": P1.1}, "to": {"x": P2.0, "y": P2.1}}),
    );
    assert_eq!(e["code"], "failed", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("nothing was placed"),
        "{e}"
    );
    assert_eq!(c.revision(), rev1, "a refused route leaves the board alone");
    assert_eq!(c.counts(), b1);
    assert!(c.app.route.is_none());
    // mode ignore places it across the wall (the user's own choice in the window too)
    let r = c.ok(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": P1.0, "y": P1.1}, "to": {"x": P2.0, "y": P2.1},
            "mode": "ignore"}),
    );
    assert!(!r["tracks"].as_array().unwrap().is_empty());
}

#[test]
fn a_rule_changes_through_the_editors_working_copy_as_one_undo_step() {
    let mut c = Client::open("rule");
    c.counts();
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let before = c.rule("Clearance");
    assert_eq!(field(&before, "CLEARANCE")["value"], 0.254);
    assert_eq!(field(&before, "CLEARANCE")["type"], "length_mm");
    let rev = c.revision();
    let r = c.ok(
        "set_rule",
        json!({"name": "Clearance", "values": {"CLEARANCE": 0.2}}),
    );
    assert_eq!(r["undo"], "Edit Design Rules");
    assert_eq!(field(&r["rule"], "CLEARANCE")["value"], 0.2);
    assert!(
        c.app.rules_editor.is_none(),
        "the editor window is not left open"
    );
    // the model the checks read
    let gap = c
        .board()
        .rules()
        .iter()
        .find_map(|r| match r.kind {
            tr_model::RuleKind::Clearance { gap } if r.name == "Clearance" => Some(gap),
            _ => None,
        })
        .unwrap();
    assert!(near(gap, 0.2));
    // several values + scope + enabled in one call = still one step
    let rev1 = c.revision();
    let r = c.ok(
        "set_rule",
        json!({"name": "width_gnd", "enabled": false, "scope1": "InNet('SIG')",
            "values": {"Max Width": 0.8, "PREFEREDWIDTH": 0.4, "MINLIMIT": 0.3}}),
    );
    assert_eq!(
        r["rule"]["name"], "Width_GND",
        "the name is matched without case"
    );
    assert_eq!(r["rule"]["enabled"], false);
    assert_eq!(r["rule"]["scope1_text"], "InNet('SIG')");
    assert_eq!(field(&r["rule"], "MAXLIMIT")["value"], 0.8);
    assert_eq!(field(&r["rule"], "PREFEREDWIDTH")["value"], 0.4);
    assert_eq!(field(&r["rule"], "MINLIMIT")["value"], 0.3);
    let w = c.rule("Width_GND");
    assert_eq!(w["enabled"], false);
    assert_ne!(c.revision(), rev1);

    // saved and read back by a second application
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    assert_eq!(field(&d.rule("Clearance"), "CLEARANCE")["value"], 0.2);
    let w = d.rule("Width_GND");
    assert_eq!(w["enabled"], false);
    assert_eq!(field(&w, "MAXLIMIT")["value"], 0.8);
    assert_eq!(w["scope1_text"], "InNet('SIG')");

    // two undo steps give the rules of the start
    c.ok("undo", json!({"document": PCB}));
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Edit Design Rules");
    assert_eq!(c.rule("Clearance"), before);
    let _ = rev;
}

#[test]
fn a_rule_change_that_the_editor_would_draw_red_is_refused_whole() {
    let mut c = Client::open("rulebad");
    c.counts();
    let rules0 = c.ok("get_rules", json!({"document": PCB}));
    let rev = c.revision();
    for (args, code, word) in [
        (
            json!({"name": "Nope", "enabled": false}),
            "not_found",
            "Nope",
        ),
        (json!({"name": "Width"}), "invalid", "at least one"),
        // minimum above maximum
        (
            json!({"name": "Width", "values": {"MINLIMIT": 0.6}}),
            "invalid",
            "invalid",
        ),
        // a good value and a bad one: nothing of the call is written
        (
            json!({"name": "Width", "enabled": false, "values": {"NOPE": 1}}),
            "invalid",
            "MINLIMIT",
        ),
        (
            json!({"name": "Width", "scope1": "InNet("}),
            "invalid",
            "scope 1",
        ),
        (
            json!({"name": "Width", "scope2": "All"}),
            "invalid",
            "one scope",
        ),
        (
            json!({"name": "Width", "values": {"MINLIMIT": "wide"}}),
            "invalid",
            "mm",
        ),
        (
            json!({"name": "Width", "values": {"MINLIMIT": -1}}),
            "invalid",
            "mm",
        ),
        (
            json!({"name": "RoutingVias", "values": {"VIASTYLE": "Blind"}}),
            "invalid",
            "not editable",
        ),
        (
            json!({"name": "Clearance", "values": {"NETSCOPE": "Sometimes"}}),
            "invalid",
            "AnyNet",
        ),
        (
            json!({"name": "ShortCircuit", "values": {"ALLOWED": 1}}),
            "invalid",
            "true or false",
        ),
        (
            json!({"name": "Clearance", "values": {"CLEARANCE": 0.254}}),
            "invalid",
            "already",
        ),
    ] {
        let e = c.err("set_rule", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains(word),
            "{args}: {e} should say {word:?}"
        );
        assert_eq!(c.revision(), rev, "{args}");
        assert!(c.app.rules_editor.is_none(), "{args}");
    }
    assert_eq!(c.ok("get_rules", json!({"document": PCB})), rules0);
    // choice and boolean values go through
    c.ok(
        "set_rule",
        json!({"name": "Clearance", "values": {"NETSCOPE": "anynet"}}),
    );
    assert_eq!(field(&c.rule("Clearance"), "NETSCOPE")["value"], "AnyNet");
    c.ok(
        "set_rule",
        json!({"name": "ShortCircuit", "values": {"ALLOWED": true}}),
    );
    assert_eq!(field(&c.rule("ShortCircuit"), "ALLOWED")["value"], true);
}

#[test]
fn the_snap_grid_is_the_global_board_grid_of_the_g_menu() {
    let mut c = Client::open("grid");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let g0 = c.ok("get_board", json!({"document": PCB}))["summary"]["snap_grid"].clone();
    assert_eq!(g0["x"], 0.1);
    let r = c.ok("set_grid", json!({"step": 0.5}));
    assert_eq!(r["undo"], "Set Snap Grid");
    assert_eq!(r["snap_grid"]["x"], 0.5);
    assert_eq!(r["snap_grid"]["y"], 0.5);
    assert_eq!(r["snap_grid"]["unit"], "mm");
    assert!(near(c.board().grids()[0].step_x, 0.5));
    let e = c.err("set_grid", json!({"step": 0.5}));
    assert_eq!(e["code"], "invalid");
    let e = c.err("set_grid", json!({}));
    assert_eq!(e["code"], "invalid");
    let e = c.err("set_grid", json!({"step": 30}));
    assert_eq!(e["code"], "invalid", "30 mm is above 1000 mil");
    // one axis, in mil
    let r = c.ok("set_grid", json!({"step_x": 5, "unit": "mil"}));
    assert_eq!(r["snap_grid"]["unit"], "mil");
    assert_eq!(c.board().grids()[0].step_x, tr_model::units::mil(5.0));
    assert!(near(c.board().grids()[0].step_y, 0.5));
    // saved with the board
    c.ok("save", json!({"document": PCB}));
    let mut d = Client::reopen(&prj);
    let g = d.ok("get_board", json!({"document": PCB}))["summary"]["snap_grid"].clone();
    assert_eq!(g["x"], 0.127);
    assert_eq!(g["y"], 0.5);
    // two undo steps
    c.ok("undo", json!({"document": PCB}));
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Set Snap Grid");
    assert_eq!(
        c.ok("get_board", json!({"document": PCB}))["summary"]["snap_grid"],
        g0
    );
}

#[test]
fn a_component_turns_by_any_angle_and_the_file_keeps_it() {
    let mut c = Client::open("angle");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let r = c.ok(
        "move_component",
        json!({"designator": "R1", "rotate_by": 33.5}),
    );
    assert_eq!(r["undo"], json!(["Rotate"]));
    assert_eq!(r["rotation"], 33.5);
    let r = c.ok(
        "move_component",
        json!({"designator": "R1", "rotate_by": -3.5}),
    );
    assert_eq!(r["rotation"], 30.0);
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    let comps = d.ok("get_board", json!({"document": PCB, "part": "components"}));
    let r1 = comps["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["designator"] == "R1")
        .unwrap();
    assert_eq!(r1["rotation"], 30.0);
    // each turn is one undo step; a full turn is nothing
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Rotate");
    c.ok("undo", json!({"document": PCB}));
    let e = c.err(
        "move_component",
        json!({"designator": "R1", "rotate_by": 360}),
    );
    assert_eq!(e["code"], "invalid");
    let back = c.ok("get_board", json!({"document": PCB, "part": "components"}));
    let r1 = back["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["designator"] == "R1")
        .unwrap();
    assert_eq!(r1["rotation"], 0.0);
}

#[test]
fn the_new_board_tools_wait_for_the_user_and_smart_pdf_needs_the_window() {
    let mut c = Client::open("busy2");
    let rev = {
        c.ok("get_board", json!({"document": PCB}));
        c.revision()
    };
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "route_track",
            json!({"layer": "Top Layer", "from": {"x": 1, "y": 1}, "to": {"x": 2, "y": 1}}),
        ),
        ("set_rule", json!({"name": "Clearance", "enabled": false})),
        ("set_grid", json!({"step": 1})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
    c.app.show_place_part = false;
    assert_eq!(c.revision(), rev);
    // no window in this test: the PDF of the whole project is drawn with the window's fonts
    let e = c.err("generate_outputs", json!({"kind": "smart_pdf"}));
    assert_eq!(e["code"], "not_available", "{e}");
}

/// Q-029: a board made by Add New (no via record of its own in the file) takes a via and a routed track that ends in a via
/// through the tools, saves them and a second application reads them back.
#[test]
fn a_board_made_by_add_document_keeps_its_vias_in_the_file() {
    let root = std::env::temp_dir().join(format!("tr-mcp-route-newboard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut c = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    // D-079: the test folder is allowed as if started with --mcp-root
    c.app.mcp_project_roots.push(root.clone());
    let p = c.ok(
        "create_project",
        json!({"location": root.display().to_string(), "name": "New"}),
    );
    let prj = PathBuf::from(p["project"]["file"].as_str().unwrap());
    let doc = c.ok("add_document", json!({"kind": "pcb"}))["document"]
        .as_str()
        .unwrap()
        .to_string();
    c.ok("save", json!({"document": doc, "file_name": "New.PcbDoc"}));
    let counts = |c: &mut Client| {
        c.ok("get_board", json!({"document": "New.PcbDoc"}))["summary"]["counts"].clone()
    };
    assert_eq!(counts(&mut c)["vias"], 0);

    let via = c.ok(
        "place_via",
        json!({"document": "New.PcbDoc", "at": {"x": 10.0, "y": 10.0}}),
    );
    assert_eq!(via["undo"], "Place Via");
    let r = c.ok(
        "route_track",
        json!({"document": "New.PcbDoc", "layer": "Top Layer", "from": {"x": 20.0, "y": 10.0},
            "to": {"x": 25.0, "y": 10.0}, "via_at_end": true}),
    );
    assert_eq!(r["vias"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["continue_at"]["layer"], "Bottom Layer");
    // the board has no nets yet, so the piece on the other layer is a plain track (the router does not start on
    // copper without a net)
    let t = c.ok(
        "place_track",
        json!({"document": "New.PcbDoc", "layer": "Bottom Layer",
            "points": [{"x": 25.0, "y": 10.0}, {"x": 30.0, "y": 10.0}]}),
    );
    assert_eq!(t["undo"], "Place Track");
    let before = counts(&mut c);
    assert_eq!(before["vias"], 2);

    let saved = c.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut second = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    second.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(counts(&mut second), before);
    let vias = second.ok(
        "get_board",
        json!({"document": "New.PcbDoc", "part": "vias"}),
    );
    let at: Vec<&Value> = vias["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| &v["at"])
        .collect();
    assert!(
        at.contains(&&json!([10.0, 10.0])) && at.contains(&&json!([25.0, 10.0])),
        "{vias}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
