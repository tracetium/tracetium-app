//! Phase 13 (spec R3 §11, after Q-053 phases 4–6): the polygon and board-shape commands of the window through the
//! tools – convert tracks into a pour / region / cutout / board shape, slice, combine, subtract and explode polygon
//! pours, move the board shape. Each tool runs the function the menu command runs: one undo step with the window's
//! label, a refused call changes nothing and opens no window.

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
            std::env::temp_dir().join(format!("tr-mcp-polyops-{name}-{}", std::process::id()));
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

/// A closed rectangle of four track segments on the top layer; the track ids.
fn frame(c: &mut Client, x1: f64, y1: f64, x2: f64, y2: f64) -> Value {
    let mut pts = rect(x1, y1, x2, y2);
    pts.as_array_mut().unwrap().push(json!({"x": x1, "y": y1}));
    let r = c.ok("place_track", json!({"layer": "Top Layer", "points": pts}));
    assert_eq!(r["ids"].as_array().unwrap().len(), 4, "{r}");
    r["ids"].clone()
}

/// Bounding box of an outline as get_board lists it (`[[x, y], …]`).
fn bbox(outline: &Value) -> (f64, f64, f64, f64) {
    let pts: Vec<(f64, f64)> = outline
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
        .collect();
    let f = |g: fn(f64, f64) -> f64, i: usize, start: f64| {
        pts.iter()
            .fold(start, |a, p| g(a, if i == 0 { p.0 } else { p.1 }))
    };
    (
        f(f64::min, 0, f64::MAX),
        f(f64::min, 1, f64::MAX),
        f(f64::max, 0, f64::MIN),
        f(f64::max, 1, f64::MIN),
    )
}

fn top_pour(c: &mut Client, x1: f64, y1: f64, x2: f64, y2: f64) -> Value {
    c.ok(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND", "points": rect(x1, y1, x2, y2)}),
    )
}

#[test]
fn tracks_become_a_cutout_like_the_convert_command_of_the_window_makes_it() {
    let mut c = Client::open("convert");
    let pour = top_pour(&mut c, 2.0, 2.0, 38.0, 28.0);
    let pid = pour["id"].clone();
    // the frame is drawn into the poured copper; the pour is not poured again before the command (a repour would
    // already clear the frame's inside: an island without a pad is dead copper)
    let ids = frame(&mut c, 30.0, 20.0, 36.0, 26.0);
    let a0 = area_of(&mut c, &pid);
    let n0 = regions(&mut c).len();
    let depth = depth_of(&c);
    let r = c.ok(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": ids}),
    );
    assert_eq!(r["undo"], "Create Cutout from Selected Primitives");
    assert_eq!(r["modified"], json!([PCB]));
    assert_eq!(
        depth_of(&c),
        depth + 1,
        "the cutout and the repour are one step"
    );
    let made = r["regions"].as_array().unwrap();
    assert_eq!(made.len(), 1, "{r}");
    assert_eq!(made[0]["kind"], "polygon_pour_cutout");
    assert_eq!(made[0]["layer"], "Top Layer");
    assert_eq!(made[0]["area_mm2"], 36.0);
    assert_eq!(
        made[0]["bbox"],
        json!({"min": [30.0, 20.0], "max": [36.0, 26.0]})
    );
    assert!(
        r["message"].as_str().unwrap().starts_with(
            "Create Cutout from Selected Primitives: 1 polygon pour cutout made on Top Layer"
        ),
        "{r}"
    );
    assert_eq!(
        c.app.messages.last().map(String::as_str),
        r["message"].as_str(),
        "the line is in the Messages panel"
    );
    // the pour follows inside the same step
    let re = r["repoured"]
        .as_array()
        .unwrap_or_else(|| panic!("no repoured in {r}"));
    assert_eq!(re[0]["id"], pid);
    let a1 = area_of(&mut c, &pid);
    assert!(a1 < a0 - 20.0, "pour {a0} → {a1} mm² inside the frame");
    assert_eq!(regions(&mut c).len(), n0 + 1);
    // the source tracks stay and are the selection
    let sel = c.app.project.as_ref().unwrap().board_selection[PCB].clone();
    assert_eq!(
        sel.iter().map(|o| json!(o.0)).collect::<Vec<_>>(),
        *ids.as_array().unwrap()
    );
    assert!(c.app.convert_pending.is_none());

    // the window's own command on a second application: the same region
    let mut w = Client::open("convert-window");
    top_pour(&mut w, 2.0, 2.0, 38.0, 28.0);
    let wids = frame(&mut w, 30.0, 20.0, 36.0, 26.0);
    {
        let p = w.app.project.as_mut().unwrap();
        p.board_selection.insert(
            PCB.to_string(),
            wids.as_array()
                .unwrap()
                .iter()
                .map(|i| tr_model::ObjectId(i.as_u64().unwrap()))
                .collect(),
        );
    }
    w.app.active_board = Some(PCB.to_string());
    w.app
        .convert_command(tr_ui::convert::ConvertKind::Cutout, false);
    let wr = regions(&mut w);
    assert_eq!(wr.len(), n0 + 1);
    let strip = |v: &Value| {
        let mut v = v.clone();
        v.as_object_mut().unwrap().remove("id");
        v
    };
    assert_eq!(strip(wr.last().unwrap()), strip(&made[0]));
    assert_eq!(w.app.messages.last(), c.app.messages.last());

    // undo takes the cutout and the repour back, redo brings both
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Create Cutout from Selected Primitives");
    assert_eq!(regions(&mut c).len(), n0);
    assert_eq!(area_of(&mut c, &pid), a0);
    c.ok("redo", json!({"document": PCB}));
    assert_eq!(regions(&mut c).len(), n0 + 1);
    assert_eq!(area_of(&mut c, &pid), a1);
}

#[test]
fn tracks_become_a_region_a_pour_a_board_cutout_and_the_board_shape() {
    let mut c = Client::open("convert-kinds");
    let ids = frame(&mut c, 5.0, 5.0, 35.0, 25.0);
    // a solid region
    let r = c.ok(
        "convert_selection",
        json!({"kind": "region", "layer": "Top Layer", "ids": ids}),
    );
    assert_eq!(r["undo"], "Create Region from Selected Primitives");
    assert_eq!(r["regions"][0]["kind"], "copper");
    assert_eq!(r["regions"][0]["area_mm2"], 600.0);
    c.ok("undo", json!({"document": PCB}));
    // a polygon pour: no net, outline = the frame
    let n0 = polygons(&mut c).len();
    let r = c.ok(
        "convert_selection",
        json!({"kind": "polygon_pour", "layer": "Top Layer", "ids": ids}),
    );
    assert_eq!(r["undo"], "Create Polygon from Selected Primitives");
    let made = r["polygons"].as_array().unwrap();
    assert_eq!(made.len(), 1, "{r}");
    assert_eq!(made[0]["net"], Value::Null);
    assert_eq!(bbox(&made[0]["outline"]), (5.0, 5.0, 35.0, 25.0));
    assert_eq!(polygons(&mut c).len(), n0 + 1);
    c.ok("undo", json!({"document": PCB}));
    assert_eq!(polygons(&mut c).len(), n0);
    // a board cutout goes through the board: no layer
    let e = c.err(
        "convert_selection",
        json!({"kind": "board_cutout", "layer": "Top Layer", "ids": ids}),
    );
    assert_eq!(e["code"], "invalid");
    let r = c.ok(
        "convert_selection",
        json!({"kind": "board_cutout", "ids": ids}),
    );
    assert_eq!(r["undo"], "Create Board Cutout from Selected Primitives");
    assert_eq!(r["regions"][0]["kind"], "board_cutout");
    let s = c.ok("get_board", json!({"document": PCB}))["summary"].clone();
    assert_eq!(s["board_cutouts"], 1);
    c.ok("undo", json!({"document": PCB}));
    // the board shape
    let r = c.ok(
        "convert_selection",
        json!({"kind": "board_shape", "ids": ids}),
    );
    assert_eq!(r["undo"], "Define Board Shape from Selected Objects");
    assert_eq!(
        r["outline"]["bbox"],
        json!({"min": [5.0, 5.0], "max": [35.0, 25.0]})
    );
    assert_eq!(c.board().outline().vertices.len(), 4);
    assert!(
        !r["outside"].as_array().unwrap().is_empty(),
        "the sample has objects outside a 30 x 20 mm board: {r}"
    );
    // saved and read back by a second application
    let prj = c.app.project.as_ref().unwrap().file.clone();
    c.ok("save", json!({"document": PCB}));
    let mut d = Client::reopen(&prj);
    let s = d.ok("get_board", json!({"document": PCB}))["summary"].clone();
    assert_eq!(bbox(&s["outline"]), (5.0, 5.0, 35.0, 25.0));
}

#[test]
fn an_open_outline_is_refused_with_its_place_and_opens_no_window() {
    let mut c = Client::open("convert-open");
    // three sides of a rectangle
    let r = c.ok(
        "place_track",
        json!({"layer": "Top Layer", "points": [{"x": 30.0, "y": 20.0}, {"x": 36.0, "y": 20.0},
            {"x": 36.0, "y": 26.0}, {"x": 30.0, "y": 26.0}]}),
    );
    let ids = r["ids"].clone();
    let depth = depth_of(&c);
    let rev = c.revision();
    let lines = c.app.messages.len();
    let e = c.err(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": ids}),
    );
    assert_eq!(e["code"], "invalid");
    let m = e["message"].as_str().unwrap();
    assert!(
        m.contains("do not form a closed outline")
            && m.contains("open end at")
            && m.contains("6.000 mm"),
        "{m}"
    );
    assert!(e["hint"].as_str().unwrap().contains("outer_edges"));
    assert!(
        c.app.convert_pending.is_none(),
        "the question window is the user's, not the tool's"
    );
    for (args, code) in [
        (json!({"kind": "cutout", "ids": ids}), "invalid"),
        (
            json!({"kind": "cutout", "layer": "Top Overlay", "ids": ids}),
            "not_found",
        ),
        (
            json!({"kind": "board_shape", "layer": "Top Layer", "ids": ids}),
            "invalid",
        ),
        (
            json!({"kind": "region", "layer": "Top Layer", "ids": [999_999_999u64]}),
            "not_found",
        ),
    ] {
        let e = c.err("convert_selection", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    // a pad is no outline
    let pad = c.ok(
        "get_board",
        json!({"document": PCB, "part": "pads", "limit": 1}),
    )["items"][0]["id"]
        .clone();
    let e = c.err(
        "convert_selection",
        json!({"kind": "region", "layer": "Top Layer", "ids": [pad]}),
    );
    assert_eq!(e["code"], "invalid");
    assert!(e["message"]
        .as_str()
        .unwrap()
        .contains("Select the tracks and arcs"));
    c.app.show_place_part = true;
    let e = c.err(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": ids, "outer_edges": true}),
    );
    assert_eq!(e["code"], "busy");
    c.app.show_place_part = false;
    assert_eq!(depth_of(&c), depth);
    assert_eq!(c.revision(), rev, "a refused call leaves the board alone");
    assert_eq!(c.app.messages.len(), lines);
    // the window's other answer: the outer boundary of the copper
    let r = c.ok(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": ids, "outer_edges": true}),
    );
    assert_eq!(r["regions"].as_array().unwrap().len(), 1, "{r}");
    assert!(r["message"]
        .as_str()
        .unwrap()
        .contains("from the outer edges"));
    // Q-109: the round ends are true arcs – the extremes lie on them, so the region's bbox (not its corners) tells
    let bb = &r["regions"][0]["bbox"];
    let (x1, y1, x2, y2) = (
        bb["min"][0].as_f64().unwrap(),
        bb["min"][1].as_f64().unwrap(),
        bb["max"][0].as_f64().unwrap(),
        bb["max"][1].as_f64().unwrap(),
    );
    assert!(
        x1 < 30.0 && y1 < 20.0 && x2 > 36.0 && y2 > 26.0 && x2 < 37.0,
        "the U of copper with its width: {x1} {y1} {x2} {y2}"
    );
    assert!(
        !r["regions"][0]["arc_edges"].as_array().unwrap().is_empty(),
        "{r}"
    );
}

#[test]
fn a_pour_is_sliced_into_two_pours_as_one_undo_step_and_saved() {
    let mut c = Client::open("slice");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let pour = top_pour(&mut c, 2.0, 2.0, 38.0, 28.0);
    let pid = pour["id"].clone();
    let n0 = polygons(&mut c).len();
    let depth = depth_of(&c);
    let rev = c.revision();
    let line = json!([{"x": 20.0, "y": 1.0}, {"x": 20.0, "y": 29.0}]);
    // the question of the Confirm window, nothing changed
    let q = c.ok(
        "slice_polygon_pour",
        json!({"layer": "Top Layer", "points": line, "dry_run": true}),
    );
    assert_eq!(q["dry_run"], true);
    assert_eq!(
        q["pours"],
        json!([{"id": pid, "name": pour["object"]["name"], "pieces": 2}])
    );
    assert!(
        q["question"]
            .as_str()
            .unwrap()
            .starts_with("Slice 1 polygon pour(s) into 2 pieces?"),
        "{q}"
    );
    assert_eq!(q["width"], 0.254);
    assert_eq!(c.revision(), rev);
    // a line that only notches the pour, a line on a layer without the pour, a wrong layer
    for (args, code) in [
        (
            json!({"layer": "Top Layer", "points": [{"x": 20.0, "y": 1.0}, {"x": 20.0, "y": 15.0}]}),
            "invalid",
        ),
        (
            json!({"layer": "Top Layer", "points": [{"x": 20.0, "y": 1.0}, {"x": 20.0, "y": 1.0}]}),
            "invalid",
        ),
        (json!({"layer": "Top Overlay", "points": line}), "not_found"),
    ] {
        let e = c.err("slice_polygon_pour", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    c.app.show_place_part = true;
    let e = c.err(
        "slice_polygon_pour",
        json!({"layer": "Top Layer", "points": line}),
    );
    assert_eq!(e["code"], "busy");
    c.app.show_place_part = false;
    assert_eq!(c.revision(), rev);
    assert!(c.app.slice_pending.is_none());
    // the cut, 1 mm wide
    let r = c.ok(
        "slice_polygon_pour",
        json!({"layer": "Top Layer", "points": line, "width": 1.0}),
    );
    assert_eq!(r["undo"], "Slice Polygon Pour");
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(r["removed"], json!([]));
    let pieces = r["polygons"].as_array().unwrap();
    assert_eq!(pieces.len(), 2, "{r}");
    assert!(pieces.iter().any(|g| g["id"] == pid), "the pour is kept");
    assert!(pieces
        .iter()
        .all(|g| g["net"] == "GND" && g["layer"] == "Top Layer"));
    let mut boxes: Vec<(f64, f64, f64, f64)> = pieces.iter().map(|g| bbox(&g["outline"])).collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(boxes[0], (2.0, 2.0, 19.5, 28.0));
    assert_eq!(boxes[1], (20.5, 2.0, 38.0, 28.0));
    assert!(
        r["message"]
            .as_str()
            .unwrap()
            .starts_with("Slice Polygon Pour: 1 polygon pour(s) cut into 2 pieces, 1 mm apart"),
        "{r}"
    );
    assert_eq!(polygons(&mut c).len(), n0 + 1);
    // the window's own function on a second application: the same two outlines
    let mut w = Client::open("slice-window");
    top_pour(&mut w, 2.0, 2.0, 38.0, 28.0);
    {
        let p = w.app.project.as_mut().unwrap();
        let Some(Ok(lb)) = p.boards.get_mut(PCB) else {
            panic!()
        };
        let mm = tr_model::units::mm;
        let path = [
            tr_model::units::Point::new(mm(20.0), mm(1.0)),
            tr_model::units::Point::new(mm(20.0), mm(29.0)),
        ];
        tr_ui::polyops::slice_apply(lb, tr_model::Layer::Copper(0), &path, mm(1.0), true).unwrap();
    }
    // (which half keeps the pour's place in the list is decided by a few nanometres – compared as a set)
    let outlines = |v: Vec<Value>| -> Vec<String> {
        let mut o: Vec<String> = v.iter().map(|g| g["outline"].to_string()).collect();
        o.sort();
        o
    };
    assert_eq!(outlines(polygons(&mut w)), outlines(polygons(&mut c)));
    // undo: one pour with its outline again
    c.ok("undo", json!({"document": PCB}));
    let back = polygons(&mut c);
    assert_eq!(back.len(), n0);
    assert_eq!(
        bbox(&back.iter().find(|g| g["id"] == pid).unwrap()["outline"]),
        (2.0, 2.0, 38.0, 28.0)
    );
    c.ok("redo", json!({"document": PCB}));
    // saved and read back by a second application
    c.ok("save", json!({"document": PCB}));
    let mut d = Client::reopen(&prj);
    let read = polygons(&mut d);
    assert_eq!(read.len(), n0 + 1);
    let mut rb: Vec<(f64, f64, f64, f64)> = read
        .iter()
        .filter(|g| g["layer"] == "Top Layer")
        .map(|g| bbox(&g["outline"]))
        .collect();
    rb.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(rb, boxes);
}

#[test]
fn pours_are_combined_subtracted_and_exploded() {
    let mut c = Client::open("combine");
    let a = top_pour(&mut c, 2.0, 2.0, 20.0, 28.0)["id"].clone();
    let b = top_pour(&mut c, 15.0, 2.0, 38.0, 28.0)["id"].clone();
    let far = top_pour(&mut c, 42.0, 2.0, 46.0, 6.0)["id"].clone();
    let n0 = polygons(&mut c).len();
    let bottom = polygons(&mut c)
        .iter()
        .find(|g| g["layer"] == "Bottom Layer")
        .expect("the sample has a bottom pour")["id"]
        .clone();
    let depth = depth_of(&c);
    let rev = c.revision();
    // refused: pours that do not touch, pours of two layers, an unknown pour
    for (name, args, code) in [
        ("combine_polygons", json!({"ids": [a, far]}), "invalid"),
        ("combine_polygons", json!({"ids": [a, bottom]}), "invalid"),
        (
            "combine_polygons",
            json!({"ids": [a, 999_999_999u64]}),
            "not_found",
        ),
        (
            "subtract_polygon",
            json!({"from": a, "subtract": far}),
            "invalid",
        ),
        (
            "subtract_polygon",
            json!({"from": a, "subtract": bottom}),
            "invalid",
        ),
        (
            "subtract_polygon",
            json!({"from": a, "subtract": a}),
            "invalid",
        ),
        (
            "subtract_polygon",
            json!({"from": a, "subtract": 999_999_999u64}),
            "not_found",
        ),
        (
            "explode_polygons",
            json!({"ids": [999_999_999u64]}),
            "not_found",
        ),
    ] {
        let e = c.err(name, args.clone());
        assert_eq!(e["code"], code, "{name} {args}: {e}");
    }
    c.app.show_place_part = true;
    for (name, args) in [
        ("combine_polygons", json!({"ids": [a, b]})),
        ("subtract_polygon", json!({"from": a, "subtract": b})),
        ("explode_polygons", json!({"ids": [a]})),
    ] {
        assert_eq!(c.err(name, args)["code"], "busy", "{name}");
    }
    c.app.show_place_part = false;
    assert_eq!(depth_of(&c), depth);
    assert_eq!(c.revision(), rev, "a refused call leaves the board alone");

    // subtract: b loses the strip it shares with a
    let r = c.ok("subtract_polygon", json!({"from": b, "subtract": a}));
    assert_eq!(r["undo"], "Subtract Polygon");
    assert_eq!(depth_of(&c), depth + 1);
    let cut = r["polygons"].as_array().unwrap();
    assert_eq!(cut.len(), 1, "{r}");
    assert_eq!(cut[0]["id"], b);
    assert_eq!(bbox(&cut[0]["outline"]), (20.0, 2.0, 38.0, 28.0));
    assert_eq!(
        bbox(&polygons(&mut c).iter().find(|g| g["id"] == a).unwrap()["outline"]),
        (2.0, 2.0, 20.0, 28.0),
        "the subtracted pour itself is not changed"
    );
    c.ok("undo", json!({"document": PCB}));

    // combine: the first named keeps its id and gets the joined outline
    let r = c.ok("combine_polygons", json!({"ids": [a, b]}));
    assert_eq!(r["undo"], "Combine Selected Polygons");
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(r["removed"], json!([b]));
    let joined = r["polygons"].as_array().unwrap();
    assert_eq!(joined.len(), 1, "{r}");
    assert_eq!(joined[0]["id"], a);
    assert_eq!(bbox(&joined[0]["outline"]), (2.0, 2.0, 38.0, 28.0));
    assert_eq!(polygons(&mut c).len(), n0 - 1);
    let sel = c.app.project.as_ref().unwrap().board_selection[PCB].clone();
    assert_eq!(
        sel.len(),
        1,
        "the kept pour is the selection, as after the menu command"
    );
    assert_eq!(json!(sel[0].0), a);

    // a pour fully inside becomes a cutout of the larger one
    let inner = top_pour(&mut c, 26.0, 18.0, 32.0, 24.0)["id"].clone();
    let nr = regions(&mut c).len();
    let r = c.ok("subtract_polygon", json!({"from": a, "subtract": inner}));
    let holes = r["regions"].as_array().unwrap();
    assert_eq!(holes.len(), 1, "{r}");
    assert_eq!(holes[0]["kind"], "polygon_pour_cutout");
    assert_eq!(
        holes[0]["bbox"],
        json!({"min": [26.0, 18.0], "max": [32.0, 24.0]})
    );
    assert_eq!(regions(&mut c).len(), nr + 1);

    // explode: the copper of the pour as free regions with its net, the pour gone
    let area = area_of(&mut c, &a);
    assert!(area > 100.0);
    let nr = regions(&mut c).len();
    let d1 = depth_of(&c);
    let r = c.ok("explode_polygons", json!({"ids": [a]}));
    assert_eq!(depth_of(&c), d1 + 1);
    assert_eq!(r["removed"], json!([a]));
    let free = r["regions"].as_array().unwrap();
    assert!(!free.is_empty(), "{r}");
    assert!(free
        .iter()
        .all(|g| g["kind"] == "copper" && g["net"] == "GND" && g["layer"] == "Top Layer"));
    assert_eq!(regions(&mut c).len(), nr + free.len());
    assert!(polygons(&mut c).iter().all(|g| g["id"] != a));
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], r["undo"]);
    assert_eq!(area_of(&mut c, &a), area);
    assert_eq!(regions(&mut c).len(), nr);
}

#[test]
fn the_board_shape_is_moved_with_its_cutouts_and_nothing_else() {
    let mut c = Client::open("moveshape");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let s0 = c.ok("get_board", json!({"document": PCB}))["summary"].clone();
    let (x1, y1, x2, y2) = bbox(&s0["outline"]);
    let (w, h) = (x2 - x1, y2 - y1);
    assert!(w != h, "the sample board is not square: {w} x {h}");
    let hole = c.ok(
        "place_cutout",
        json!({"kind": "board", "points": rect(x1 + 2.0, y1 + 2.0, x1 + 6.0, y1 + 5.0)}),
    )["id"]
        .clone();
    let comps = c.ok("get_board", json!({"document": PCB, "part": "components"}))["items"].clone();
    let depth = depth_of(&c);
    let rev = c.revision();
    // where it is = nothing to do
    let e = c.err("move_board_shape", json!({"to": {"x": x1, "y": y1}}));
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"].as_str().unwrap().contains("where it was"),
        "{e}"
    );
    c.app.show_place_part = true;
    let e = c.err(
        "move_board_shape",
        json!({"to": {"x": x1 + 5.0, "y": y1 + 5.0}}),
    );
    assert_eq!(e["code"], "busy");
    c.app.show_place_part = false;
    assert_eq!(depth_of(&c), depth);
    assert_eq!(c.revision(), rev);
    // 5 mm right and up
    let r = c.ok(
        "move_board_shape",
        json!({"to": {"x": x1 + 5.0, "y": y1 + 5.0}}),
    );
    assert_eq!(r["undo"], "Move Board Shape");
    assert_eq!(depth_of(&c), depth + 1);
    assert_eq!(r["board_cutouts"], 1);
    assert_eq!(
        r["outline"]["bbox"],
        json!({"min": [x1 + 5.0, y1 + 5.0], "max": [x2 + 5.0, y2 + 5.0]})
    );
    let moved_hole = regions(&mut c)
        .into_iter()
        .find(|g| g["id"] == hole)
        .unwrap();
    assert_eq!(
        moved_hole["bbox"],
        json!({"min": [x1 + 7.0, y1 + 7.0], "max": [x1 + 11.0, y1 + 10.0]})
    );
    assert_eq!(
        c.ok("get_board", json!({"document": PCB, "part": "components"}))["items"],
        comps,
        "no component moves"
    );
    // the same step as the click of the window's tool on a second application
    let mut win = Client::open("moveshape-window");
    win.ok(
        "place_cutout",
        json!({"kind": "board", "points": rect(x1 + 2.0, y1 + 2.0, x1 + 6.0, y1 + 5.0)}),
    );
    let mm = tr_model::units::mm;
    win.app.move_board_shape_here(
        PCB,
        tr_ui::moveshape::Turn::default(),
        tr_model::units::Point::new(mm(x1 + 5.0), mm(y1 + 5.0)),
    );
    assert_eq!(win.board().outline(), c.board().outline());
    assert_eq!(
        win.app.messages.last().map(String::as_str),
        r["message"].as_str()
    );
    // a quarter turn swaps the box; the corner of the box is where `to` says
    let r = c.ok(
        "move_board_shape",
        json!({"to": {"x": x1, "y": y1}, "rotate": 90, "mirror": "x"}),
    );
    assert_eq!(
        r["outline"]["bbox"],
        json!({"min": [x1, y1], "max": [x1 + h, y1 + w]})
    );
    assert_eq!(r["turn"], "270°, mirrored");
    c.ok("undo", json!({"document": PCB}));
    // saved and read back by a second application
    c.ok("save", json!({"document": PCB}));
    let mut d = Client::reopen(&prj);
    let s = d.ok("get_board", json!({"document": PCB}))["summary"].clone();
    assert_eq!(
        bbox(&s["outline"]),
        (x1 + 5.0, y1 + 5.0, x2 + 5.0, y2 + 5.0)
    );
    assert_eq!(s["board_cutouts"], 1);
}
