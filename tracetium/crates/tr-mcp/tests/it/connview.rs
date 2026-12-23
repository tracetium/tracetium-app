//! Phase 29 tools (spec R3 §11): what the window shows of a board's connections and order – the connection lines
//! left to route (get_board part connections), the Edit Net window (set_net), View › Connections (set_connections),
//! the pour order (set_pour_order) and Reports › Measure Distance (measure_distance). Each tool runs the window's
//! own command; the overlay of a measurement in a running window is proven in tests/mcp_drive.rs.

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
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-connview-{name}-{}", std::process::id()));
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
    fn loaded(&self) -> &tr_ui::project::LoadedBoard {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn board(&self) -> &tr_model::Board {
        self.loaded().board()
    }
    fn revision(&self) -> u64 {
        self.loaded().ed.revision
    }
    fn depth(&self) -> usize {
        self.loaded().ed.undo_depth()
    }
}

const PCB: &str = "Demo.PcbDoc";

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Value {
    json!([{"x": x1, "y": y1}, {"x": x2, "y": y1}, {"x": x2, "y": y2}, {"x": x1, "y": y2}])
}

impl Client {
    fn items(&mut self, part: &str) -> Vec<Value> {
        self.ok("get_board", json!({"document": PCB, "part": part}))["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn net(&mut self, name: &str) -> Value {
        self.items("nets")
            .into_iter()
            .find(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("no net {name}"))
    }
    fn model_net(&self, name: &str) -> tr_model::Net {
        self.board().net_by_name(name).unwrap().clone()
    }
}

#[test]
fn connection_lines_are_listed_and_a_net_is_edited_like_in_the_edit_net_window() {
    let mut c = Client::open("net");
    // what is left to route: the lines the window draws
    let all = c.ok("get_board", json!({"document": PCB, "part": "connections"}));
    assert_eq!(
        (all["to_route"].clone(), all["hidden"].clone()),
        (json!(3), json!(0))
    );
    assert_eq!(all["hidden_nets"], json!([]));
    let lines = all["items"].as_array().unwrap();
    let mut nets: Vec<&str> = lines.iter().map(|l| l["net"].as_str().unwrap()).collect();
    nets.sort();
    assert_eq!(nets, ["DP_N", "DP_P", "GND"]);
    assert!(lines.iter().all(|l| l.get("hidden").is_none()));
    let dp = lines.iter().find(|l| l["net"] == "DP_P").unwrap();
    assert_eq!(dp["length_mm"], 26.6);
    // the same lines as the window's own state
    let total = c.app.connections_now(PCB).unwrap().total();
    assert_eq!(total, 3);

    // Edit Net: Hide Connections
    let depth = c.depth();
    let r = c.ok(
        "set_net",
        json!({"document": PCB, "net": "gnd", "hide_connections": true}),
    );
    assert_eq!(r["changed"], true);
    assert_eq!(r["undo"], "Edit Net");
    assert_eq!(r["modified"], json!([PCB]));
    assert_eq!(
        (r["to_route"].clone(), r["hidden"].clone()),
        (json!(3), json!(1))
    );
    assert_eq!(
        r["net"],
        json!({"name": "GND", "hide_connections": true, "remove_loops": true, "color": "Default"})
    );
    assert_eq!(c.depth(), depth + 1);
    assert!(c.app.edit_net.is_none(), "the window does not stay open");
    assert_eq!(c.net("GND")["connections_hidden"], true);
    let all = c.ok("get_board", json!({"document": PCB, "part": "connections"}));
    assert_eq!(all["hidden_nets"], json!(["GND"]));
    for l in all["items"].as_array().unwrap() {
        assert_eq!(l.get("hidden").is_some(), l["net"] == "GND", "{l}");
    }
    // colour and loop removal in one call = one step
    let r = c.ok(
        "set_net",
        json!({"document": PCB, "net": "GND", "color": "#ff8000", "remove_loops": false}),
    );
    assert_eq!(r["net"]["color"], "#FF8000");
    assert_eq!(c.depth(), depth + 2);
    let n = c.net("GND");
    assert_eq!(
        (
            n["connection_color"].clone(),
            n["remove_loops"].clone(),
            n["connections_hidden"].clone()
        ),
        (json!("#FF8000"), json!(false), json!(true))
    );
    // an untouched net lists none of the three
    let sig = c.net("SIG");
    assert!(sig.get("connection_color").is_none() && sig.get("remove_loops").is_none());

    // the same net as the window leaves: open, three fields, OK (a second application)
    let mut ui = Client::open("net-ui");
    ui.ok("get_board", json!({"document": PCB}));
    let id = ui.model_net("GND").id;
    assert!(ui.app.open_edit_net(PCB, id));
    let w = ui.app.edit_net.as_mut().unwrap();
    w.hide_connections = true;
    assert!(ui.app.edit_net_ok());
    assert!(ui.app.open_edit_net(PCB, id));
    let w = ui.app.edit_net.as_mut().unwrap();
    w.remove_loops = false;
    w.color = Some(tr_ui::editnet::to_refeda(egui::Color32::from_rgb(
        0xFF, 0x80, 0x00,
    )));
    assert!(ui.app.edit_net_ok());
    let (a, b) = (c.model_net("GND"), ui.model_net("GND"));
    assert_eq!(
        (a.hide_connections, a.keep_loops, a.color),
        (b.hide_connections, b.keep_loops, b.color)
    );
    assert_eq!(c.loaded().ed.undo_label(), ui.loaded().ed.undo_label());
    assert_eq!(c.depth(), ui.depth());

    // the same values again: nothing changes, no undo step
    let r = c.ok(
        "set_net",
        json!({"document": PCB, "net": "GND", "hide_connections": true}),
    );
    assert_eq!(
        (
            r["changed"].clone(),
            r["undo"].clone(),
            r["modified"].clone()
        ),
        (json!(false), Value::Null, json!([]))
    );
    assert_eq!(c.depth(), depth + 2);

    // refused, and nothing changes
    let rev = c.revision();
    for (args, code) in [
        (json!({"document": PCB, "net": "GND"}), "invalid"),
        (
            json!({"document": PCB, "net": "GND", "color": "orange"}),
            "invalid",
        ),
        (
            json!({"document": PCB, "net": "NOPE", "hide_connections": true}),
            "not_found",
        ),
        (
            json!({"document": "Top.SchDoc", "net": "GND", "hide_connections": true}),
            "wrong_document_kind",
        ),
    ] {
        let e = c.err("set_net", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    // the user's own Edit Net window is open: the tool waits, the window is left alone
    let sig_id = c.model_net("SIG").id;
    assert!(c.app.open_edit_net(PCB, sig_id));
    let e = c.err(
        "set_net",
        json!({"document": PCB, "net": "GND", "hide_connections": false}),
    );
    assert_eq!(e["code"], "busy");
    assert_eq!(
        c.app.edit_net.as_ref().map(|w| w.name.as_str()),
        Some("SIG")
    );
    c.app.edit_net = None;
    assert_eq!(c.revision(), rev);

    // back to the colour of the system; saved with the board and read back
    let r = c.ok(
        "set_net",
        json!({"document": PCB, "net": "GND", "color": "default"}),
    );
    assert_eq!(r["net"]["color"], "Default");
    assert!(c.net("GND").get("connection_color").is_none());
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(c.net("GND")["connection_color"], "#FF8000");
    c.ok("save", json!({"document": PCB}));
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let mut again = Client::reopen(&prj);
    let n = again.net("GND");
    assert_eq!(
        (
            n["connection_color"].clone(),
            n["remove_loops"].clone(),
            n["connections_hidden"].clone()
        ),
        (json!("#FF8000"), json!(false), json!(true))
    );
    let all = again.ok("get_board", json!({"document": PCB, "part": "connections"}));
    assert_eq!(
        (all["to_route"].clone(), all["hidden"].clone()),
        (json!(3), json!(1))
    );
}

#[test]
fn show_and_hide_connections_are_the_view_commands() {
    let mut c = Client::open("showhide");
    c.ok("get_board", json!({"document": PCB}));
    let depth = c.depth();
    // Hide All
    let r = c.ok("set_connections", json!({"document": PCB, "show": false}));
    assert_eq!(r["changed"], 4);
    assert_eq!(r["undo"], "Hide Connections");
    assert_eq!(
        (r["to_route"].clone(), r["hidden"].clone()),
        (json!(3), json!(3))
    );
    assert_eq!(r["hidden_nets"].as_array().unwrap().len(), 4);
    assert_eq!(c.depth(), depth + 1);
    // = View › Connections › Hide All of a second application
    let mut ui = Client::open("showhide-ui");
    ui.ok("get_board", json!({"document": PCB}));
    assert_eq!(ui.app.connections_all(PCB, false), 4);
    assert_eq!(ui.loaded().ed.undo_label(), Some("Hide Connections"));
    for n in ["GND", "SIG", "DP_P", "DP_N"] {
        assert_eq!(
            c.model_net(n).hide_connections,
            ui.model_net(n).hide_connections,
            "{n}"
        );
    }
    // again: nothing to do, no step
    let r = c.ok("set_connections", json!({"document": PCB, "show": false}));
    assert_eq!(
        (
            r["changed"].clone(),
            r["undo"].clone(),
            r["modified"].clone()
        ),
        (json!(0), Value::Null, json!([]))
    );
    assert_eq!(c.depth(), depth + 1);
    // one net by name (any case), then the nets of a component
    let r = c.ok(
        "set_connections",
        json!({"document": PCB, "show": true, "nets": ["dp_p"]}),
    );
    assert_eq!(
        (r["changed"].clone(), r["undo"].clone()),
        (json!(1), json!("Show Connections"))
    );
    assert_eq!(r["hidden"], 2);
    let r = c.ok(
        "set_connections",
        json!({"document": PCB, "show": true, "components": ["R1"]}),
    );
    assert_eq!(r["changed"], 2, "R1 has pads on GND and SIG");
    assert_eq!(r["hidden_nets"], json!(["DP_N"]));
    assert_eq!(r["hidden"], 1);
    assert_eq!(c.depth(), depth + 3);
    let lines = c.items("connections");
    for l in &lines {
        assert_eq!(l.get("hidden").is_some(), l["net"] == "DP_N", "{l}");
    }

    // refused, and nothing changes
    let rev = c.revision();
    for (args, code) in [
        (
            json!({"document": PCB, "show": true, "nets": ["GND"], "components": ["R1"]}),
            "invalid",
        ),
        (
            json!({"document": PCB, "show": true, "nets": []}),
            "invalid",
        ),
        (
            json!({"document": PCB, "show": false, "nets": ["GND", "NOPE"]}),
            "not_found",
        ),
        (
            json!({"document": PCB, "show": false, "components": ["R99"]}),
            "not_found",
        ),
        (
            json!({"document": PCB, "show": false, "components": ["MH1"]}),
            "invalid",
        ),
    ] {
        let e = c.err("set_connections", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    assert_eq!(c.revision(), rev);

    // routing a connection takes its line away: the list follows the board
    let r = c.ok(
        "route_track",
        json!({"layer": "Top Layer", "from": {"x": 6.4, "y": 8.2}, "to": {"x": 33.0, "y": 8.2}}),
    );
    assert_eq!(r["net"], "DP_P");
    let all = c.ok("get_board", json!({"document": PCB, "part": "connections"}));
    assert_eq!(all["to_route"], 2, "{all}");
    assert!(all["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|l| l["net"] != "DP_P"));
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(
        c.ok("get_board", json!({"document": PCB, "part": "connections"}))["to_route"],
        3
    );

    // three undo steps bring every line back
    for label in ["Show Connections", "Show Connections", "Hide Connections"] {
        let u = c.ok("undo", json!({"document": PCB}));
        assert!(u.to_string().contains(label), "{label}: {u}");
    }
    let all = c.ok("get_board", json!({"document": PCB, "part": "connections"}));
    assert_eq!(
        (all["hidden"].clone(), all["hidden_nets"].clone()),
        (json!(0), json!([]))
    );
}

#[test]
fn the_pour_order_is_changed_like_bring_to_front_and_send_to_back() {
    let mut c = Client::open("order");
    let place = |c: &mut Client, layer: &str, net: &str, x: f64| {
        c.ok(
            "place_polygon_pour",
            json!({"document": PCB, "layer": layer, "net": net, "points": rect(x, 10.0, x + 8.0, 20.0)}),
        )["id"]
            .as_u64()
            .unwrap()
    };
    let gnd = c.items("polygons")[0]["id"].as_u64().unwrap();
    let a = place(&mut c, "Bottom Layer", "SIG", 5.0);
    let b = place(&mut c, "Bottom Layer", "DP_P", 20.0);
    let top = place(&mut c, "Top Layer", "GND", 5.0);
    // the pour order of a layer as get_board polygons returns it, first poured first
    let order_of = |c: &mut Client, layer: &str, key: &str| -> Vec<Value> {
        let r = c.ok("get_board", json!({"document": PCB, "part": "polygons"}));
        r["pour_order"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["layer"] == layer)
            .map(|l| {
                l["pours"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|g| g[key].clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let order = |c: &mut Client| -> Vec<u64> {
        order_of(c, "Bottom Layer", "id")
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect()
    };
    let ids = |v: Vec<u64>| v;
    let area = |c: &mut Client, id: u64| {
        c.items("polygons").iter().find(|g| g["id"] == id).unwrap()["copper_area_mm2"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(
        ids(order(&mut c)),
        [gnd, a, b],
        "a new pour is the last of its layer"
    );
    // copper that reaches no pad of its net stays (the small pours have none on this layer), and every pour is
    // poured for the order as it is now
    c.ok(
        "set_polygon_pour",
        json!({"document": PCB, "ids": [a, b], "remove_dead_copper": false}),
    );
    c.ok("repour", json!({"document": PCB, "which": "all"}));
    let (gnd_area0, b_area0) = (area(&mut c, gnd), area(&mut c, b));
    let depth = c.depth();

    // Bring To Front
    let r = c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [b], "to": "front"}),
    );
    assert_eq!(
        (r["changed"].clone(), r["undo"].clone()),
        (json!(true), json!("Bring To Front"))
    );
    assert_eq!(r["modified"], json!([PCB]));
    let listed: Vec<u64> = r["order"][0]["pours"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_u64().unwrap())
        .collect();
    assert_eq!(r["order"][0]["layer"], "Bottom Layer");
    assert_eq!(listed, [b, gnd, a]);
    assert_eq!(ids(order(&mut c)), [b, gnd, a]);
    assert_eq!(c.depth(), depth + 1);
    // the pour that is now first has its whole outline, the big pour behind it lost that copper
    let (gnd_area1, b_area1) = (area(&mut c, gnd), area(&mut c, b));
    assert!(
        b_area0 == 0.0 && b_area1 > 50.0 && gnd_area1 < gnd_area0 - 50.0,
        "{b_area0} → {b_area1}, {gnd_area0} → {gnd_area1}"
    );

    // = the window's command on a second application (the same pours placed the same way)
    let mut ui = Client::open("order-ui");
    let a2 = place(&mut ui, "Bottom Layer", "SIG", 5.0);
    let b2 = place(&mut ui, "Bottom Layer", "DP_P", 20.0);
    ui.ok(
        "set_polygon_pour",
        json!({"document": PCB, "ids": [a2, b2], "remove_dead_copper": false}),
    );
    ui.ok("repour", json!({"document": PCB, "which": "all"}));
    let new = tr_ui::pour_edit::reorder(ui.board(), &[tr_model::PolygonId(b2)], true);
    ui.app.pour_order_command(PCB, new, "Bring To Front");
    assert_eq!(ui.loaded().ed.undo_label(), Some("Bring To Front"));
    let pri = |c: &Client| -> Vec<(String, u32, usize)> {
        c.board()
            .polygons()
            .iter()
            .filter(|g| c.board().stackup().layer_name(g.layer) == "Bottom Layer")
            .map(|g| {
                (
                    g.name.clone(),
                    g.settings.priority,
                    g.fill.as_ref().map_or(0, Vec::len),
                )
            })
            .collect()
    };
    assert_eq!(pri(&c), pri(&ui));

    // already so: nothing changes
    let r = c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [b], "to": "front"}),
    );
    assert_eq!(
        (
            r["changed"].clone(),
            r["undo"].clone(),
            r["modified"].clone()
        ),
        (json!(false), Value::Null, json!([]))
    );
    assert_eq!(c.depth(), depth + 1);
    // Send To Back, two pours at once: they keep their order among themselves
    let r = c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [b, gnd], "to": "back"}),
    );
    assert_eq!(r["undo"], "Send To Back");
    assert_eq!(ids(order(&mut c)), [a, b, gnd]);
    // Bring To Front Of / Send To Back Of
    let r = c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [gnd], "to": "front_of", "target": b}),
    );
    assert_eq!(r["undo"], "Bring To Front Of");
    assert_eq!(ids(order(&mut c)), [a, gnd, b]);
    let r = c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [a], "to": "back_of", "target": gnd}),
    );
    assert_eq!(r["undo"], "Send To Back Of");
    assert_eq!(ids(order(&mut c)), [gnd, a, b]);
    assert_eq!(c.depth(), depth + 4);
    // the other layer was never renumbered
    assert_eq!(order_of(&mut c, "Top Layer", "id"), [json!(top)]);

    // refused, and nothing changes
    let rev = c.revision();
    for (args, code) in [
        (
            json!({"document": PCB, "ids": [a], "to": "front", "target": b}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [a], "to": "front_of"}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [a, b], "to": "back_of", "target": gnd}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [a], "to": "front_of", "target": a}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [a], "to": "front_of", "target": top}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [999_999], "to": "front"}),
            "not_found",
        ),
        (
            json!({"document": PCB, "ids": [a], "to": "back_of", "target": 999_999}),
            "not_found",
        ),
    ] {
        let e = c.err("set_pour_order", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    assert_eq!(c.revision(), rev);

    // undo: four steps back = the order of the start; redo brings the last order back
    for _ in 0..4 {
        c.ok("undo", json!({"document": PCB}));
    }
    assert_eq!(ids(order(&mut c)), [gnd, a, b]);
    for _ in 0..4 {
        c.ok("redo", json!({"document": PCB}));
    }
    assert_eq!(ids(order(&mut c)), [gnd, a, b]);

    // saved and read back: the same order (pours are found by name – a save renumbers ids)
    let names = |c: &mut Client| order_of(c, "Bottom Layer", "name");
    c.ok(
        "set_pour_order",
        json!({"document": PCB, "ids": [b], "to": "front"}),
    );
    let want = names(&mut c);
    c.ok("save", json!({"document": PCB}));
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let mut again = Client::reopen(&prj);
    assert_eq!(names(&mut again), want);
}

#[test]
fn a_distance_is_measured_like_reports_measure_distance() {
    let mut c = Client::open("measure");
    c.ok("get_board", json!({"document": PCB}));
    let (rev, depth) = (c.revision(), c.depth());
    let r = c.ok(
        "measure_distance",
        json!({"document": PCB, "from": {"x": 6.4, "y": 8.2}, "to": {"x": 9.4, "y": 12.2}}),
    );
    assert_eq!(r["distance"], json!({"mm": 5.0, "mil": 196.85}));
    assert_eq!(r["x_distance"]["mm"], 3.0);
    assert_eq!(r["y_distance"]["mm"], 4.0);
    // the three lines of the result window
    let m = tr_ui::measure::Measure {
        a: tr_model::Point::new(tr_model::units::mm(6.4), tr_model::units::mm(8.2)),
        b: tr_model::Point::new(tr_model::units::mm(9.4), tr_model::units::mm(12.2)),
    };
    assert_eq!(r["lines"], json!(m.lines()));
    assert_eq!(r["lines"][0], "Distance = 5mm (196.85mil)");
    // no window has shown a frame in this test: the answer says the overlay is not drawn
    assert_eq!(
        (r["drawn"].clone(), r["overlays"].clone()),
        (json!(false), json!(0))
    );
    // the Messages line of the window's own tool
    let msgs = c.ok("get_messages", json!({}));
    assert!(msgs.to_string().contains(&m.message()), "{msgs}");
    // nothing of the document changed
    assert_eq!((c.revision(), c.depth()), (rev, depth));
    assert!(r.get("modified").is_none() && r.get("undo").is_none());

    for args in [
        json!({"document": PCB}),
        json!({"document": PCB, "from": {"x": 1, "y": 1}}),
        json!({"document": PCB, "from": {"x": 1, "y": 1}, "to": {"x": 1, "y": 1}}),
    ] {
        let e = c.err("measure_distance", args.clone());
        assert_eq!(e["code"], "invalid", "{args}: {e}");
    }
    let e = c.err(
        "measure_distance",
        json!({"document": "Top.SchDoc", "clear": true}),
    );
    assert_eq!(e["code"], "wrong_document_kind");
    let r = c.ok("measure_distance", json!({"document": PCB, "clear": true}));
    assert_eq!(r["cleared"], 0);
    // while the user is in the middle of something the board is not brought to the front
    c.app.show_place_part = true;
    let e = c.err("measure_distance", json!({"document": PCB, "clear": true}));
    assert_eq!(e["code"], "busy");
}
