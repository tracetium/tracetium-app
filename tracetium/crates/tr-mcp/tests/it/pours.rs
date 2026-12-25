//! Phase 6 (spec R3 §3 "grows with the heavy-block items", after Q-043): the board shape, polygon pours and the
//! repour commands. The outline of a tool call goes through the window's outline editor (Any Angle mode) and its
//! close step, the write through the function the canvas calls on that close – one undo step with the window's
//! label; a refused call changes nothing.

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
        let dir = std::env::temp_dir().join(format!("tr-mcp-pours-{name}-{}", std::process::id()));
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
}

const PCB: &str = "Demo.PcbDoc";

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Value {
    json!([{"x": x1, "y": y1}, {"x": x2, "y": y1}, {"x": x2, "y": y2}, {"x": x1, "y": y2}])
}

fn polygons(c: &mut Client) -> Vec<Value> {
    c.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn the_board_shape_is_replaced_as_one_undo_step_and_saved() {
    let mut c = Client::open("shape");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let s0 = c.ok("get_board", json!({"document": PCB}))["summary"].clone();
    assert_eq!(s0["outline"].as_array().unwrap().len(), 4);
    let outline0 = c.board().outline().clone();
    let r = c.ok(
        "set_board_shape",
        json!({"points": rect(0.0, 0.0, 50.0, 40.0)}),
    );
    assert_eq!(r["undo"], "Redefine Board Shape");
    assert_eq!(r["modified"], json!([PCB]));
    assert_eq!(
        r["outside"],
        json!([]),
        "a larger board leaves nothing outside"
    );
    assert_eq!(r["outline"]["vertices"].as_array().unwrap().len(), 4);
    assert_eq!(r["outline"]["bbox"]["max"], json!([50.0, 40.0]));
    // the same outline the window's editor closes from the same four clicks
    let mut op = tr_ui::outline_edit::OutlinePlace::default();
    op.mode = tr_ui::outline_edit::CornerMode::Any;
    for (x, y) in [(0.0, 0.0), (50.0, 0.0), (50.0, 40.0), (0.0, 40.0)] {
        op.click(tr_model::units::Point::new(
            tr_model::units::mm(x),
            tr_model::units::mm(y),
        ));
    }
    let want = tr_ui::outline_edit::on_file_grid(&op.close().unwrap());
    assert_eq!(c.board().outline(), &want);
    // saved and read back by a second application
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    let s1 = d.ok("get_board", json!({"document": PCB}))["summary"].clone();
    assert_eq!(s1["outline"], r["outline"]["vertices"]);
    assert_eq!(d.board().outline(), &want);
    // a small shape: nothing is moved or deleted, the objects outside are named
    let counts = c.counts();
    let r = c.ok(
        "set_board_shape",
        json!({"points": rect(0.0, 0.0, 10.0, 10.0)}),
    );
    let outside = r["outside"].as_array().unwrap();
    assert!(!outside.is_empty(), "{r}");
    assert_eq!(c.counts(), counts);
    assert!(
        c.app
            .messages
            .iter()
            .any(|m| m.contains("outside the board shape")),
        "{:?}",
        c.app.messages
    );
    // one undo step back to the saved shape (saving a new board shape starts the undo history again)
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Redefine Board Shape");
    assert_eq!(c.board().outline(), &want);
    assert_ne!(&want, &outline0);
}

#[test]
fn an_outline_the_window_refuses_is_refused() {
    let mut c = Client::open("refuse");
    c.ok("get_board", json!({"document": PCB}));
    let rev = c.revision();
    let bow_tie =
        json!([{"x": 0, "y": 0}, {"x": 20, "y": 20}, {"x": 20, "y": 0}, {"x": 0, "y": 20}]);
    let flat = json!([{"x": 0, "y": 0}, {"x": 10, "y": 0}, {"x": 20, "y": 0}]);
    for (tool, mut args) in [
        ("set_board_shape", json!({})),
        ("place_polygon_pour", json!({"layer": "Top Layer"})),
    ] {
        args["points"] = bow_tie.clone();
        let e = c.err(tool, args.clone());
        assert_eq!(e["code"], "invalid", "{tool}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains("crosses itself"),
            "{e}"
        );
        args["points"] = flat.clone();
        let e = c.err(tool, args);
        assert_eq!(e["code"], "invalid", "{tool}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains("three corners"),
            "{e}"
        );
    }
    let e = c.err(
        "place_polygon_pour",
        json!({"layer": "Top Overlay", "points": rect(1.0, 1.0, 5.0, 5.0)}),
    );
    assert_eq!(e["code"], "not_found", "a pour goes on a copper layer: {e}");
    let e = c.err(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "NOPE", "points": rect(1.0, 1.0, 5.0, 5.0)}),
    );
    assert_eq!(e["code"], "not_found");
    assert_eq!(c.revision(), rev);
    // tools that change a board wait while the application waits for the user
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "set_board_shape",
            json!({"points": rect(0.0, 0.0, 50.0, 40.0)}),
        ),
        (
            "place_polygon_pour",
            json!({"layer": "Top Layer", "points": rect(1.0, 1.0, 5.0, 5.0)}),
        ),
        ("repour", json!({})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
    c.app.show_place_part = false;
    assert_eq!(c.revision(), rev);
}

#[test]
fn a_polygon_pour_is_placed_poured_and_saved() {
    let mut c = Client::open("pour");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let n0 = polygons(&mut c).len();
    let r = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
    );
    assert_eq!(r["undo"], "Place Polygon Pour");
    let o = &r["object"];
    assert_eq!(o["net"], "GND");
    assert_eq!(o["layer"], "Top Layer");
    assert_eq!(o["name"], "GND_L01_P000", "the window's naming scheme");
    assert_eq!(o["poured"], true);
    assert!(o["copper_regions"].as_u64().unwrap() >= 1, "{o}");
    let area = o["copper_area_mm2"].as_f64().unwrap();
    assert!(
        area > 100.0 && area < 36.0 * 26.0,
        "copper {area} mm² of a 36 x 26 mm outline"
    );
    assert_eq!(polygons(&mut c).len(), n0 + 1);
    // the canvas path: the outline editor's close handed to the same function gives the same pour
    let mut w = Client::open("pour-window");
    w.ok("get_board", json!({"document": PCB}));
    let mut op = tr_ui::outline_edit::OutlinePlace::default();
    op.mode = tr_ui::outline_edit::CornerMode::Any;
    for (x, y) in [(2.0, 2.0), (38.0, 2.0), (38.0, 28.0), (2.0, 28.0)] {
        op.click(tr_model::units::Point::new(
            tr_model::units::mm(x),
            tr_model::units::mm(y),
        ));
    }
    let closed = op.close().unwrap();
    let (wid, wrev) = {
        let p = w.app.project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let gnd = ed.board.net_by_name("GND").map(|n| n.id);
        let layer = ed.board.stackup().copper_layers().next().unwrap();
        let before = ed.revision;
        let id = tr_ui::place::polygon_pour(ed, layer, &closed, gnd);
        (id, ed.revision - before)
    };
    assert_eq!(wrev, 1, "one step in the window");
    let id = tr_model::PolygonId(r["id"].as_u64().unwrap());
    let (a, b) = (
        c.board().polygon(id).unwrap(),
        w.board().polygon(wid).unwrap(),
    );
    assert_eq!(a.outline, b.outline);
    assert_eq!(a.name, b.name);
    assert_eq!(a.settings, b.settings);
    assert_eq!(a.fill, b.fill);
    // without a net argument the pour takes the net of the copper under the first corner (pad P1 of DP_P)
    let r2 = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "points": [{"x": 6.4, "y": 8.2}, {"x": 9.0, "y": 8.2}, {"x": 9.0, "y": 11.0}, {"x": 6.4, "y": 11.0}]}),
    );
    assert_eq!(r2["object"]["net"], "DP_P", "{r2}");
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Place Polygon Pour");
    assert_eq!(polygons(&mut c).len(), n0 + 1);
    // saved and read back by a second application
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    let back = polygons(&mut d);
    assert_eq!(back.len(), n0 + 1);
    let g = back.iter().find(|g| g["name"] == "GND_L01_P000").unwrap();
    assert_eq!(g["net"], "GND");
    assert_eq!(g["poured"], true);
    assert_eq!(g["outline"], o["outline"]);
    assert!(
        (g["copper_area_mm2"].as_f64().unwrap() - area).abs() < 0.5,
        "{g} vs {area}"
    );
}

#[test]
fn repour_runs_the_commands_of_the_polygon_pours_menu() {
    let mut c = Client::open("repour");
    let r = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 12.0, 38.0, 28.0)}),
    );
    let id = r["id"].as_u64().unwrap();
    let area0 = r["object"]["copper_area_mm2"].as_f64().unwrap();
    // copper of another net placed inside the pour is not avoided until the pour is poured again
    c.ok(
        "place_track",
        json!({"layer": "Top Layer", "net": "SIG", "width": 0.5,
            "points": [{"x": 10, "y": 24}, {"x": 30, "y": 24}]}),
    );
    let same = polygons(&mut c);
    let g = same.iter().find(|g| g["id"] == id).unwrap();
    assert_eq!(g["copper_area_mm2"].as_f64().unwrap(), area0);
    let rev = c.revision();
    let r = c.ok("repour", json!({"ids": [id]}));
    assert_eq!(r["command"], "Repour Selected");
    assert_eq!(r["undo"], "Repour Selected");
    assert_eq!(c.revision(), rev + 1, "one undo step");
    let listed = r["polygons"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    let area1 = listed[0]["copper_area_mm2"].as_f64().unwrap();
    assert!(
        area1 < area0 - 5.0,
        "the pour keeps clear of the 20 mm track: {area0} → {area1} mm²"
    );
    assert!(
        r["message"]
            .as_str()
            .unwrap()
            .starts_with("Repour Selected"),
        "{r}"
    );
    // the pour is selected in the window, as after the user's own click + command
    assert_eq!(c.app.selected_polygons(PCB), vec![tr_model::PolygonId(id)]);
    // Repour All: every pour of the board, the menu's own undo label
    let r = c.ok("repour", json!({}));
    assert_eq!(r["command"], "Repour All");
    assert_eq!(r["undo"], "Repour All");
    assert_eq!(
        r["polygons"].as_array().unwrap().len(),
        c.board().polygons().len()
    );
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Repour All");
    // commands the menu shows disabled answer with the menu's reason and change nothing
    let rev = c.revision();
    let e = c.err("repour", json!({"which": "modified"}));
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("No polygon pour was edited"),
        "{e}"
    );
    let e = c.err("repour", json!({"which": "violating"}));
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("No rule check has run"),
        "{e}"
    );
    let e = c.err("repour", json!({"which": "all", "ids": [id]}));
    assert_eq!(e["code"], "invalid");
    let e = c.err("repour", json!({"which": "selected"}));
    assert_eq!(e["code"], "invalid");
    let e = c.err("repour", json!({"ids": [999_999]}));
    assert_eq!(e["code"], "not_found");
    assert_eq!(c.revision(), rev);
    // after a rule check the violating command runs (it pours what the check named – here possibly nothing)
    c.ok("run_drc", json!({"document": PCB}));
    let r = c.tool("repour", json!({"which": "violating"}));
    if r["isError"] == true {
        assert!(
            r["structuredContent"]["message"]
                .as_str()
                .unwrap()
                .contains("No polygon pour is named"),
            "{r}"
        );
    } else {
        assert_eq!(
            r["structuredContent"]["command"],
            "Repour Violating Polygons"
        );
    }
}

#[test]
fn a_pour_that_reaches_no_copper_of_its_net_is_dead_copper_until_it_does() {
    let mut c = Client::open("strip");
    c.ok(
        "set_board_shape",
        json!({"points": rect(0.0, 0.0, 50.0, 40.0)}),
    );
    // the new strip of the board holds no GND pad or via: Remove Dead Copper (on for a new pour) leaves nothing
    let r = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(41.0, 2.0, 49.0, 38.0)}),
    );
    assert_eq!(r["object"]["poured"], false, "{r}");
    assert_eq!(r["object"]["copper_regions"], 0);
    let id = r["id"].as_u64().unwrap();
    // a GND via inside it and a repour: the pour is copper now
    c.ok("place_via", json!({"at": {"x": 45, "y": 20}, "net": "GND"}));
    let r = c.ok("repour", json!({"ids": [id]}));
    let g = &r["polygons"][0];
    assert_eq!(g["poured"], true, "{r}");
    let area = g["copper_area_mm2"].as_f64().unwrap();
    assert!(area > 200.0 && area <= 8.0 * 36.0 + 0.001, "{area}");
}

// ------------------------------------------------------------------------------------- cutouts (phase 11, Q-053)

fn regions(c: &mut Client) -> Vec<Value> {
    c.ok("get_board", json!({"document": PCB, "part": "regions"}))["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn depth_of(c: &Client) -> usize {
    match c.app.project.as_ref().unwrap().boards.get(PCB) {
        Some(Ok(lb)) => lb.ed.undo_depth(),
        _ => panic!("{PCB} is not loaded"),
    }
}

fn area_of(c: &mut Client, id: &Value) -> f64 {
    polygons(c)
        .iter()
        .find(|g| &g["id"] == id)
        .unwrap_or_else(|| panic!("no polygon {id}"))["copper_area_mm2"]
        .as_f64()
        .unwrap()
}

#[test]
fn a_polygon_pour_cutout_cuts_the_pours_of_its_layer_inside_its_own_undo_step() {
    let mut c = Client::open("cutout");
    let pour = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
    );
    let pid = pour["id"].clone();
    let a0 = pour["object"]["copper_area_mm2"].as_f64().unwrap();
    assert!(a0 > 100.0, "{pour}");
    let n0 = regions(&mut c).len();
    let depth = depth_of(&c);
    // a 6 x 6 mm window in a part of the pour without other copper
    let r = c.ok(
        "place_cutout",
        json!({"kind": "polygon_pour", "layer": "Top Layer", "points": rect(30.0, 20.0, 36.0, 26.0)}),
    );
    assert_eq!(r["undo"], "Place Polygon Pour Cutout");
    assert_eq!(
        depth_of(&c),
        depth + 1,
        "the cutout and the repour are one step"
    );
    let o = &r["object"];
    assert_eq!(o["kind"], "polygon_pour_cutout");
    assert_eq!(o["layer"], "Top Layer");
    assert_eq!(o["net"], Value::Null);
    assert_eq!(o["area_mm2"], 36.0);
    assert_eq!(o["bbox"], json!({"min": [30.0, 20.0], "max": [36.0, 26.0]}));
    let re = r["repoured"]
        .as_array()
        .unwrap_or_else(|| panic!("no repoured in {r}"));
    assert_eq!(re.len(), 1, "{r}");
    assert_eq!(re[0]["id"], pid);
    let a1 = re[0]["copper_area_mm2"].as_f64().unwrap();
    assert!(
        a1 < a0 - 30.0 && a1 > a0 - 50.0,
        "pour {a0} → {a1} mm² after a 36 mm² cutout"
    );
    assert_eq!(area_of(&mut c, &pid), a1);
    let list = regions(&mut c);
    assert_eq!(list.len(), n0 + 1);
    assert!(list
        .iter()
        .any(|g| g["id"] == r["id"] && g["kind"] == "polygon_pour_cutout"));
    assert_eq!(
        c.ok("get_board", json!({"document": PCB}))["summary"]["board_cutouts"],
        0
    );
    // the canvas path: the outline editor's close handed to the same function gives the same region
    let mut w = Client::open("cutout-window");
    w.ok("get_board", json!({"document": PCB}));
    let mut op = tr_ui::outline_edit::OutlinePlace::default();
    op.mode = tr_ui::outline_edit::CornerMode::Any;
    for (x, y) in [(30.0, 20.0), (36.0, 20.0), (36.0, 26.0), (30.0, 26.0)] {
        op.click(tr_model::units::Point::new(
            tr_model::units::mm(x),
            tr_model::units::mm(y),
        ));
    }
    let closed = op.close().unwrap();
    let wid = {
        let p = w.app.project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let layer = ed.board.stackup().copper_layers().next().unwrap();
        tr_ui::place::cutout(ed, layer, &closed, tr_model::RegionKind::PolygonCutout).unwrap()
    };
    let id = tr_model::RegionId(r["id"].as_u64().unwrap());
    let (a, b) = (
        c.board().region(id).unwrap(),
        w.board().region(wid).unwrap(),
    );
    assert_eq!(
        (a.shape.clone(), a.layer, a.kind, a.net),
        (b.shape.clone(), b.layer, b.kind, b.net)
    );
    // one undo takes the cutout AND the repour back; redo brings both
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Place Polygon Pour Cutout");
    assert_eq!(regions(&mut c).len(), n0);
    assert_eq!(area_of(&mut c, &pid), a0);
    c.ok("redo", json!({"document": PCB}));
    assert_eq!(regions(&mut c).len(), n0 + 1);
    assert_eq!(area_of(&mut c, &pid), a1);
    // moving the cutout: the pour follows in the Move step
    let depth = depth_of(&c);
    let m = c.ok(
        "move_objects",
        json!({"document": PCB, "ids": [r["id"]], "dx": -2.0, "dy": 0.0}),
    );
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(m["repoured"].as_array().map(Vec::len), Some(1), "{m}");
    let g = regions(&mut c)
        .into_iter()
        .find(|g| g["id"] == r["id"])
        .unwrap();
    assert_eq!(g["bbox"]["min"], json!([28.0, 20.0]));
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(area_of(&mut c, &pid), a1);
    // deleting it: the copper comes back in the Delete step
    let depth = depth_of(&c);
    let d = c.ok("delete_objects", json!({"document": PCB, "ids": [r["id"]]}));
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(
        d["repoured"][0]["copper_area_mm2"].as_f64(),
        Some(a0),
        "{d}"
    );
    assert_eq!(regions(&mut c).len(), n0);
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Delete");
    assert_eq!(area_of(&mut c, &pid), a1);
    // a cutout on the other copper layer leaves this pour alone
    let other = c.ok(
        "place_cutout",
        json!({"kind": "polygon_pour", "layer": "Bottom Layer", "points": rect(10.0, 20.0, 14.0, 24.0)}),
    );
    assert!(
        other["repoured"].as_array().is_none_or(|a| a
            .iter()
            .all(|g| g["id"] != pid && g["layer"] == "Bottom Layer")),
        "{other}"
    );
    assert_eq!(area_of(&mut c, &pid), a1);
}

#[test]
fn a_board_cutout_goes_through_every_layer_and_is_saved() {
    let mut c = Client::open("board-cutout");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let top = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
    );
    let bottom = c.ok(
        "place_polygon_pour",
        json!({"layer": "Bottom Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
    );
    let (at, ab) = (
        top["object"]["copper_area_mm2"].as_f64().unwrap(),
        bottom["object"]["copper_area_mm2"].as_f64().unwrap(),
    );
    let depth = depth_of(&c);
    let r = c.ok(
        "place_cutout",
        json!({"kind": "board", "points": rect(30.0, 20.0, 34.0, 24.0)}),
    );
    assert_eq!(r["undo"], "Define Board Cutout");
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(r["object"]["kind"], "board_cutout");
    assert_eq!(r["object"]["layer"], "Multi-Layer");
    let re = r["repoured"]
        .as_array()
        .unwrap_or_else(|| panic!("no repoured in {r}"));
    // each pour loses at least the hole's 16 mm²
    let after = |id: &Value| {
        re.iter()
            .find(|g| &g["id"] == id)
            .map(|g| g["copper_area_mm2"].as_f64().unwrap())
    };
    let (t1, b1) = (after(&top["id"]), after(&bottom["id"]));
    if ab > 0.0 {
        assert!(b1.is_some_and(|b| b < ab - 15.9), "bottom {ab} → {b1:?}");
    }
    assert!(
        t1.is_some_and(|t| t < at - 16.0 && t > at - 80.0),
        "top {at} → {t1:?}"
    );
    assert_eq!(
        c.ok("get_board", json!({"document": PCB}))["summary"]["board_cutouts"],
        1
    );
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]));
    let mut d = Client::reopen(&prj);
    let back = regions(&mut d);
    let g = back
        .iter()
        .find(|g| g["kind"] == "board_cutout")
        .unwrap_or_else(|| panic!("{back:?}"));
    assert_eq!(g["layer"], "Multi-Layer");
    assert_eq!(g["outline"], r["object"]["outline"]);
    assert_eq!(
        d.ok("get_board", json!({"document": PCB}))["summary"]["board_cutouts"],
        1
    );
    let top_back = polygons(&mut d)
        .into_iter()
        .find(|g| g["name"] == top["object"]["name"])
        .unwrap();
    assert!(
        (top_back["copper_area_mm2"].as_f64().unwrap() - t1.unwrap()).abs() < 0.5,
        "{top_back} vs {t1:?}"
    );
}

#[test]
fn a_cutout_the_window_refuses_is_refused_and_automatic_repour_off_is_respected() {
    let mut c = Client::open("cutout-refused");
    let pour = c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
    );
    let a0 = pour["object"]["copper_area_mm2"].as_f64().unwrap();
    let depth = depth_of(&c);
    let rev = c.revision();
    let bow = json!([{"x": 30.0, "y": 20.0}, {"x": 36.0, "y": 26.0}, {"x": 36.0, "y": 20.0}, {"x": 30.0, "y": 26.0}]);
    for (args, code) in [
        (
            json!({"kind": "polygon_pour", "points": rect(30.0, 20.0, 36.0, 26.0)}),
            "invalid",
        ),
        (
            json!({"kind": "polygon_pour", "layer": "Top Overlay", "points": rect(30.0, 20.0, 36.0, 26.0)}),
            "not_found",
        ),
        (
            json!({"kind": "board", "layer": "Top Layer", "points": rect(30.0, 20.0, 36.0, 26.0)}),
            "invalid",
        ),
        (
            json!({"kind": "polygon_pour", "layer": "Top Layer", "points": bow}),
            "invalid",
        ),
        (json!({"kind": "board", "points": bow}), "invalid"),
    ] {
        let e = c.err("place_cutout", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    c.app.show_place_part = true;
    let e = c.err(
        "place_cutout",
        json!({"kind": "board", "points": rect(30.0, 20.0, 34.0, 24.0)}),
    );
    assert_eq!(e["code"], "busy");
    c.app.show_place_part = false;
    assert_eq!(depth_of(&c), depth);
    assert_eq!(c.revision(), rev, "a refused call leaves the board alone");
    // Tools › PCB Preferences › Repour Polygons After Modification off: the pour waits for Repour Modified
    c.app.board_defaults.no_auto_repour = true;
    let r = c.ok(
        "place_cutout",
        json!({"kind": "polygon_pour", "layer": "Top Layer", "points": rect(30.0, 20.0, 36.0, 26.0)}),
    );
    assert!(r.get("repoured").is_none(), "{r}");
    assert_eq!(r["modified_pours"], json!([pour["id"]]));
    assert_eq!(area_of(&mut c, &pour["id"]), a0);
    let re = c.ok("repour", json!({"which": "modified"}));
    let a1 = re["polygons"][0]["copper_area_mm2"].as_f64().unwrap();
    assert!(a1 < a0 - 30.0, "{a0} → {a1}");
}

#[test]
fn a_pour_too_far_from_the_origin_is_named_in_the_answers() {
    let mut c = Client::open("farpour");
    let r = c.tool(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(1502.0, 12.0, 1538.0, 28.0)}),
    );
    assert!(r.to_string().contains("cannot be poured, they keep"), "{r}");
    let r = c.ok("repour", json!({}));
    let m = r["message"].as_str().unwrap();
    assert!(m.starts_with("[Warning] Repour All"), "{m}");
    assert!(m.contains("1 polygon(s) NOT poured"), "{m}");
    let far = c.app.modified_polygons(PCB);
    assert_eq!(far.len(), 1, "it waits in Repour Modified");
    // back on the board it is poured in the step of the move, and nothing waits any more
    c.ok(
        "move_objects",
        json!({"document": PCB, "ids": [far[0].0], "dx": -1500.0, "dy": 0.0}),
    );
    let all = polygons(&mut c);
    let g = all.iter().find(|g| g["id"] == far[0].0).unwrap();
    assert!(g["copper_area_mm2"].as_f64().unwrap() > 100.0, "{g}");
    assert!(c.app.modified_polygons(PCB).is_empty());
}

/// Sampled on a 0.1 mm grid, without the pour's own geometry code: the copper of the pours `a` and `b` never lies
/// closer together than 0.2 mm (the board's clearance is wider).
fn keep_apart(c: &Client, a: &Value, b: &Value) -> bool {
    let fill = |id: &Value| {
        let id = tr_model::PolygonId(id.as_u64().unwrap());
        let g = c.board().polygon(id).unwrap();
        g.fill.clone().expect("the pour has copper")
    };
    let mm = |v: f64| v * tr_model::units::mm(1.0) as f64;
    let ring = |c: &tr_model::Contour, x: f64, y: f64| {
        let v = c.flatten(tr_model::units::mm(0.01));
        let mut inside = false;
        for (i, p) in v.iter().enumerate() {
            let q = v[(i + 1) % v.len()];
            let ((px, py), (qx, qy)) = ((p.x as f64, p.y as f64), (q.x as f64, q.y as f64));
            if (py > y) != (qy > y) && x < px + (y - py) / (qy - py) * (qx - px) {
                inside = !inside;
            }
        }
        inside
    };
    let copper = |f: &[tr_model::Shape], x: f64, y: f64| {
        f.iter()
            .any(|s| ring(&s.outer, x, y) && !s.holes.iter().any(|h| ring(h, x, y)))
    };
    let (fa, fb) = (fill(a), fill(b));
    (0..400).all(|i| {
        (0..300).all(|j| {
            let (x, y) = (mm(0.1 * i as f64 + 0.03), mm(0.1 * j as f64 + 0.03));
            !copper(&fa, x, y)
                || [(0.0, 0.0), (0.2, 0.0), (-0.2, 0.0), (0.0, 0.2), (0.0, -0.2)]
                    .iter()
                    .all(|(dx, dy)| !copper(&fb, x + mm(*dx), y + mm(*dy)))
        })
    })
}

/// Two pours side by side on the top layer, GND left and SIG right of it.
fn two_pours(c: &mut Client) -> [Value; 2] {
    [("GND", 2.0, 14.0), ("SIG", 20.0, 36.0)].map(|(net, x1, x2)| {
        let r = c.ok(
            "place_polygon_pour",
            json!({"layer": "Top Layer", "net": net, "points": rect(x1, 14.0, x2, 26.0)}),
        );
        r["id"].clone()
    })
}

/// A pour moved over a pour of another net kept its copper: a short, and Repour Modified said nothing was edited.
#[test]
fn a_moved_pour_is_poured_again_with_the_pours_around_it() {
    for first in [0, 1] {
        let mut c = Client::open(&format!("move-pour-{first}"));
        let ids = two_pours(&mut c);
        let (id, dx) = (&ids[first], if first == 0 { 10.0 } else { -10.0 });
        let areas = |c: &mut Client| ids.each_ref().map(|i| area_of(c, i));
        let a0 = areas(&mut c);
        assert!(keep_apart(&c, &ids[0], &ids[1]));
        let depth = depth_of(&c);
        let r = c.ok(
            "move_objects",
            json!({"document": PCB, "ids": [id], "dx": dx, "dy": 0.0}),
        );
        assert_eq!(r["undo"], "Move");
        assert_eq!(depth_of(&c), depth + 1, "one undo step");
        assert!(keep_apart(&c, &ids[0], &ids[1]), "{r}");
        let again = r["repoured"].as_array().unwrap();
        assert!(again.iter().any(|g| g["id"] == *id), "{r}");
        let a1 = areas(&mut c);
        assert!(a1[0] + a1[1] < a0[0] + a0[1] - 20.0, "{a0:?} → {a1:?}");
        // undo and redo take the move and the repour together
        assert_eq!(c.ok("undo", json!({"document": PCB}))["undone"], "Move");
        assert_eq!(areas(&mut c), a0);
        c.ok("redo", json!({"document": PCB}));
        assert_eq!(areas(&mut c), a1);
        // away again: the place it leaves is filled by the other pour, as if it never had been there
        c.ok(
            "move_objects",
            json!({"document": PCB, "ids": [id], "dx": -dx, "dy": 0.0}),
        );
        assert_eq!(areas(&mut c), a0);
    }
}

/// With automatic repour off the moved pour waits for Repour Modified, which then finds it.
#[test]
fn a_moved_pour_waits_for_repour_modified() {
    let mut c = Client::open("move-pour-modified");
    let ids = two_pours(&mut c);
    c.app.board_defaults.no_auto_repour = true;
    let r = c.ok(
        "move_objects",
        json!({"document": PCB, "ids": [ids[0]], "dx": 10.0, "dy": 0.0}),
    );
    assert!(r.get("repoured").is_none(), "{r}");
    assert_eq!(r["modified_pours"], json!([ids[0]]));
    assert!(!keep_apart(&c, &ids[0], &ids[1]));
    c.ok("repour", json!({"which": "modified"}));
    assert!(keep_apart(&c, &ids[0], &ids[1]));
}

/// The other edits of a pour through a tool: its net, its layer and its removal leave no short either.
#[test]
fn a_changed_or_deleted_pour_leaves_no_short() {
    let mut c = Client::open("change-pour");
    let ids = two_pours(&mut c);
    let set = |c: &mut Client, args: Value| {
        c.ok("set_polygon_pour", args);
    };
    // over each other on two layers, then onto one layer
    set(&mut c, json!({"ids": [ids[0]], "layer": "Bottom Layer"}));
    c.ok(
        "move_objects",
        json!({"document": PCB, "ids": [ids[0]], "dx": 10.0, "dy": 0.0}),
    );
    set(&mut c, json!({"ids": [ids[0]], "layer": "Top Layer"}));
    assert!(keep_apart(&c, &ids[0], &ids[1]));
    // one net may touch, two nets may not
    set(&mut c, json!({"ids": [ids[0]], "net": "SIG"}));
    set(&mut c, json!({"ids": [ids[0]], "net": "GND"}));
    assert!(keep_apart(&c, &ids[0], &ids[1]));
    // Delete, as in the window: the copper of the other pour stays as it is
    let a = area_of(&mut c, &ids[1]);
    c.ok("delete_objects", json!({"document": PCB, "ids": [ids[0]]}));
    assert_eq!(area_of(&mut c, &ids[1]), a);
}
