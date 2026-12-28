//! Phase 30 tools (spec R3 §11): Place › Drawing Tools on a sheet – line, polygon, rectangle, ellipse, arc. Each
//! tool gives the object the canvas tool's own commit step builds (tr-ui place.rs), as one undo step with the menu
//! command's label; what is placed is saved and read back.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::{SchId, SchObject};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
    prj: PathBuf,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-structure-{name}-{}", std::process::id()));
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
    fn sheet(&self, doc: &str) -> &tr_model::sch::Sheet {
        match self.app.project.as_ref().unwrap().sheets.get(doc) {
            Some(Ok(ed)) => &ed.sheet,
            _ => panic!("{doc} is not loaded"),
        }
    }
    fn live(&self, doc: &str) -> usize {
        self.sheet(doc)
            .objects
            .iter()
            .filter(|o| !o.deleted)
            .count()
    }
}

const SCH: &str = "Top.SchDoc";
const PCB: &str = "Demo.PcbDoc";

fn sid(v: &Value) -> SchId {
    SchId(v["id"].as_u64().unwrap() as u32)
}

/// The stored record without the keys that differ per object (unique id) – what "the same object" means.
fn record(o: &SchObject) -> Vec<(String, String)> {
    o.props
        .0
        .iter()
        .filter(|(k, _)| {
            !k.eq_ignore_ascii_case("UniqueID") && !k.eq_ignore_ascii_case("OwnerIndex")
        })
        .cloned()
        .collect()
}

fn pm(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

#[test]
fn the_five_drawing_tools_place_what_the_canvas_tools_place() {
    let mut c = Client::open("draw");
    c.ok("get_sheet", json!({"document": SCH}));
    let before = c.live(SCH);
    let defaults = c.app.sheet_defaults.clone();

    let line = c.ok(
        "draw_line",
        json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": 500, "y": 450}, {"x": 800, "y": 450}]}),
    );
    assert_eq!(line["undo"], "Place Line");
    assert_eq!(line["object"]["kind"], "Polyline");
    assert_eq!(line["object"]["points"].as_array().unwrap().len(), 3);
    assert_eq!(line["object"]["line_width"], "small");
    assert!(line["object"].get("filled").is_none());
    let poly = c.ok(
        "draw_polygon",
        json!({"document": SCH, "points": [{"x": 900, "y": 300}, {"x": 1100, "y": 300}, {"x": 1000, "y": 500}]}),
    );
    assert_eq!(poly["undo"], "Place Polygon");
    assert_eq!(poly["object"]["kind"], "Polygon");
    assert_eq!(poly["object"]["filled"], true);
    assert_eq!(poly["object"]["line_width"], "large");
    let rect = c.ok(
        "draw_rectangle",
        json!({"document": SCH, "from": {"x": 1500, "y": 600}, "to": {"x": 1200, "y": 300}}),
    );
    assert_eq!(rect["undo"], "Place Rectangle");
    assert_eq!(rect["object"]["kind"], "Rectangle");
    // Location = lower-left, Corner = upper-right, whichever corners were given
    assert_eq!(rect["object"]["at"], json!([1200.0, 300.0]));
    assert_eq!(rect["object"]["corner"], json!([1500.0, 600.0]));
    assert_eq!(rect["object"]["line_width"], "smallest");
    let ell = c.ok(
        "draw_ellipse",
        json!({"document": SCH, "center": {"x": 1800, "y": 450}, "radius_x": 200, "radius_y": 112.5}),
    );
    assert_eq!(ell["undo"], "Place Ellipse");
    assert_eq!(ell["object"]["kind"], "Ellipse");
    assert_eq!(ell["object"]["radius_x"], 200.0);
    assert_eq!(ell["object"]["radius_y"], 112.5);
    let arc = c.ok(
        "draw_arc",
        json!({"document": SCH, "center": {"x": 2300, "y": 450}, "radius": 150,
            "start_angle": -90, "end_angle": 450.0004}),
    );
    assert_eq!(arc["undo"], "Place Arc");
    assert_eq!(arc["object"]["kind"], "Arc");
    assert_eq!(arc["object"]["radius"], 150.0);
    // angles are kept in 0…360 with three decimals, as the Arc tool stores them
    assert_eq!(arc["object"]["start_angle"], 270.0);
    assert_eq!(arc["object"]["end_angle"], 90.0);
    assert!(arc["object"].get("filled").is_none());
    assert_eq!(c.live(SCH), before + 5);
    // the session's values for the user's next drawing are untouched
    assert_eq!(c.app.sheet_defaults.draw_width, defaults.draw_width);
    assert_eq!(c.app.sheet_defaults.draw_solid, defaults.draw_solid);

    // the same records as the commit steps the canvas handler calls (a second application, unique ids aside)
    let mut ui = Client::open("draw-ui");
    ui.ok("get_sheet", json!({"document": SCH}));
    let d = ui.app.sheet_defaults.clone();
    let ed = ui.app.project.as_mut().unwrap().editor(SCH).unwrap();
    let w_line = tr_ui::place::draw_line(
        ed,
        &[pm(300.0, 300.0), pm(500.0, 450.0), pm(800.0, 450.0)],
        &d,
    )
    .unwrap();
    let w_poly = tr_ui::place::draw_polygon(
        ed,
        &[pm(900.0, 300.0), pm(1100.0, 300.0), pm(1000.0, 500.0)],
        &d,
    )
    .unwrap();
    let w_rect = tr_ui::place::draw_rect(ed, pm(1500.0, 600.0), pm(1200.0, 300.0), &d).unwrap();
    let w_ell = tr_ui::place::draw_ellipse(
        ed,
        pm(1800.0, 450.0),
        tr_model::units::mil(200.0),
        tr_model::units::mil(112.5),
        &d,
    )
    .unwrap();
    let w_arc = tr_ui::place::draw_arc(
        ed,
        pm(2300.0, 450.0),
        tr_model::units::mil(150.0),
        270.0,
        90.0,
        &d,
    )
    .unwrap();
    // the commit steps place nothing for what the canvas tool would keep waiting on
    assert!(tr_ui::place::draw_line(ed, &[pm(1.0, 1.0)], &d).is_none());
    assert!(tr_ui::place::draw_polygon(ed, &[pm(1.0, 1.0), pm(2.0, 2.0)], &d).is_none());
    assert!(tr_ui::place::draw_rect(ed, pm(1.0, 1.0), pm(1.0, 9.0), &d).is_none());
    assert!(tr_ui::place::draw_ellipse(ed, pm(9.0, 9.0), 0, 5, &d).is_none());
    assert!(tr_ui::place::draw_arc(ed, pm(9.0, 9.0), 0, 0.0, 90.0, &d).is_none());
    let (s, su) = (c.sheet(SCH), ui.sheet(SCH));
    for (got, want, label) in [
        (&line, w_line, "line"),
        (&poly, w_poly, "polygon"),
        (&rect, w_rect, "rectangle"),
        (&ell, w_ell, "ellipse"),
        (&arc, w_arc, "arc"),
    ] {
        let (g, w) = (s.get(sid(got)).unwrap(), su.get(want).unwrap());
        assert_eq!(g.kind, w.kind, "{label}");
        assert_eq!(record(g), record(w), "{label}");
        assert_eq!(
            (
                g.line_width,
                g.solid,
                g.location,
                g.corner,
                &g.points,
                g.radius,
                g.radius2
            ),
            (
                w.line_width,
                w.solid,
                w.location,
                w.corner,
                &w.points,
                w.radius,
                w.radius2
            ),
            "{label}"
        );
        assert_eq!(
            (g.start_angle, g.end_angle),
            (w.start_angle, w.end_angle),
            "{label}"
        );
    }
    assert_eq!(ui.live(SCH), before + 5);

    // a drawing connects nothing: the nets are the nets of the sheet before
    let nets = c.ok("list_nets", json!({"source": "schematic"}));
    let nets_ui = Client::open("draw-nets").ok("list_nets", json!({"source": "schematic"}));
    assert_eq!(nets["nets"], nets_ui["nets"]);

    // refused, and nothing changes
    for (tool, args) in [
        (
            "draw_line",
            json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": 300, "y": 300}]}),
        ),
        (
            "draw_line",
            json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": -5, "y": 300}]}),
        ),
        (
            "draw_polygon",
            json!({"document": SCH, "points": [{"x": 0, "y": 0}, {"x": 100, "y": 100}, {"x": 200, "y": 200}]}),
        ),
        (
            "draw_polygon",
            json!({"document": SCH, "points": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}, {"x": 0, "y": 0}]}),
        ),
        (
            "draw_rectangle",
            json!({"document": SCH, "from": {"x": 700, "y": 300}, "to": {"x": 700, "y": 600}}),
        ),
        (
            "draw_ellipse",
            json!({"document": SCH, "center": {"x": 100, "y": 450}, "radius_x": 200, "radius_y": 50}),
        ),
        (
            "draw_ellipse",
            json!({"document": SCH, "center": {"x": 1000, "y": 450}, "radius_x": 0.00001, "radius_y": 50}),
        ),
        (
            "draw_arc",
            json!({"document": SCH, "center": {"x": 1000, "y": 100}, "radius": 150, "start_angle": 0, "end_angle": 90}),
        ),
    ] {
        let e = c.err(tool, args.clone());
        assert_eq!(e["code"], "invalid", "{tool} {args}: {e}");
    }
    let e = c.err(
        "draw_line",
        json!({"document": PCB, "points": [{"x": 1, "y": 1}, {"x": 2, "y": 2}]}),
    );
    assert_eq!(e["code"], "wrong_document_kind");
    assert_eq!(c.live(SCH), before + 5);

    // five calls = five undo steps with the menu's labels, redo brings them back
    for label in [
        "Place Arc",
        "Place Ellipse",
        "Place Rectangle",
        "Place Polygon",
        "Place Line",
    ] {
        let u = c.ok("undo", json!({"document": SCH}));
        assert!(u.to_string().contains(label), "{label}: {u}");
    }
    assert_eq!(c.live(SCH), before);
    for _ in 0..5 {
        c.ok("redo", json!({"document": SCH}));
    }
    assert_eq!(c.live(SCH), before + 5);

    // saved and read back: the same five drawings
    c.ok("save", json!({"document": SCH}));
    let prj = c.prj.clone();
    let mut again = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
        prj: prj.clone(),
    };
    again.ok("open_project", json!({"path": prj.display().to_string()}));
    let all = again.ok(
        "get_sheet",
        json!({"document": SCH, "limit": 1000, "kinds": ["Polyline", "Polygon", "Rectangle", "Ellipse", "Arc"]}),
    );
    let objects = all["objects"].as_array().unwrap();
    for o in [&line, &poly, &rect, &ell, &arc] {
        let mut want = o["object"].clone();
        want.as_object_mut().unwrap().remove("id");
        assert!(
            objects.iter().any(|g| {
                let mut g = g.clone();
                g.as_object_mut().unwrap().remove("id");
                g == want
            }),
            "after reopening: {want} not in {objects:?}"
        );
    }
}

#[test]
fn width_and_fill_come_from_the_call_or_from_the_paused_tool() {
    let mut c = Client::open("draw-look");
    c.ok("get_sheet", json!({"document": SCH}));
    // the call's own values
    let rect = c.ok(
        "draw_rectangle",
        json!({"document": SCH, "from": {"x": 300, "y": 300}, "to": {"x": 600, "y": 500},
            "filled": false, "line_width": "medium"}),
    );
    assert_eq!(rect["object"]["filled"], false);
    assert_eq!(rect["object"]["line_width"], "medium");
    let o = c.sheet(SCH).get(sid(&rect)).unwrap();
    assert!(!o.solid && o.line_width == 2);
    assert!(o.props.get("IsSolid").is_none());
    // they did not become the user's defaults
    assert_eq!(c.app.sheet_defaults.draw_solid, [true, true, true]);
    assert_eq!(c.app.sheet_defaults.draw_width, [1, 3, 0, 0, 1]);

    // what the user set in the paused tool's Properties is what a call without the arguments gets
    c.app.sheet_defaults.draw_width[0] = 3;
    c.app.sheet_defaults.draw_solid[2] = false;
    let line = c.ok(
        "draw_line",
        json!({"document": SCH, "points": [{"x": 300, "y": 600}, {"x": 600, "y": 600}]}),
    );
    assert_eq!(line["object"]["line_width"], "large");
    let ell = c.ok(
        "draw_ellipse",
        json!({"document": SCH, "center": {"x": 1000, "y": 500}, "radius_x": 100, "radius_y": 100}),
    );
    assert_eq!(ell["object"]["filled"], false);
    // filled means nothing for a line or an arc: accepted by neither schema
    let call = json!({"jsonrpc": "2.0", "id": 900, "method": "tools/call", "params": {"name": "draw_line",
        "arguments": {"document": SCH, "points": [{"x": 300, "y": 700}, {"x": 600, "y": 700}], "filled": true}}});
    let resp: Value =
        serde_json::from_str(&c.server.handle(&mut c.app, &call.to_string()).unwrap()).unwrap();
    assert_eq!(resp["error"]["code"], -32602, "{resp}");
    // so is a width that is not one of the four names
    let call = json!({"jsonrpc": "2.0", "id": 901, "method": "tools/call", "params": {"name": "draw_line",
        "arguments": {"document": SCH, "points": [{"x": 300, "y": 700}, {"x": 600, "y": 700}], "line_width": "huge"}}});
    let resp: Value =
        serde_json::from_str(&c.server.handle(&mut c.app, &call.to_string()).unwrap()).unwrap();
    assert_eq!(resp["error"]["code"], -32602, "{resp}");

    // a full circle: equal angles
    let ring = c.ok(
        "draw_arc",
        json!({"document": SCH, "center": {"x": 1500, "y": 500}, "radius": 100, "start_angle": 0, "end_angle": 360}),
    );
    assert_eq!(ring["object"]["start_angle"], ring["object"]["end_angle"]);

    // move and delete work on a drawing like on any other object
    let moved = c.ok(
        "move_objects",
        json!({"document": SCH, "ids": [rect["id"]], "dx": 100, "dy": 0}),
    );
    assert!(moved["undo"].is_string());
    let o = c.sheet(SCH).get(sid(&rect)).unwrap();
    assert_eq!(o.location, pm(400.0, 300.0));
    assert_eq!(o.corner, Some(pm(700.0, 500.0)));
    let n = c.live(SCH);
    c.ok(
        "delete_objects",
        json!({"document": SCH, "ids": [line["id"], ring["id"]]}),
    );
    assert_eq!(c.live(SCH), n - 2);

    // the width and the missing fill of the call are what the file holds
    c.ok("save", json!({"document": SCH}));
    let prj = c.prj.clone();
    let mut again = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
        prj: prj.clone(),
    };
    again.ok("open_project", json!({"path": prj.display().to_string()}));
    let all = again.ok(
        "get_sheet",
        json!({"document": SCH, "limit": 1000, "kinds": ["Rectangle", "Ellipse"]}),
    );
    let objects = all["objects"].as_array().unwrap();
    assert!(
        objects.iter().any(|o| o["kind"] == "Rectangle"
            && o["at"] == json!([400.0, 300.0])
            && o["filled"] == false
            && o["line_width"] == "medium"),
        "{objects:?}"
    );
    assert!(objects
        .iter()
        .any(|o| o["kind"] == "Ellipse" && o["filled"] == false && o["radius_x"] == 100.0));
}

/// Q-404: a drawn line with end shapes stores the measured keys, in a polyline record, and keeps them in the file.
#[test]
fn a_line_with_end_shapes_is_stored_and_read_again() {
    let mut c = Client::open("draw-ends");
    c.ok("get_sheet", json!({"document": SCH}));
    let pts = json!([{"x": 300, "y": 300}, {"x": 800, "y": 300}]);
    let r = c.ok(
        "draw_line",
        json!({"document": SCH, "points": pts, "start_shape": "circle", "end_shape": "solid_arrow",
            "shape_size": "medium"}),
    );
    let look = |o: &Value| {
        ["start_shape", "end_shape", "shape_size"].map(|k| o[k].as_str().unwrap_or("-").to_string())
    };
    assert_eq!(look(&r["object"]), ["circle", "solid_arrow", "medium"]);
    // no key for what is not there
    let plain = c.ok(
        "draw_line",
        json!({"document": SCH, "points": pts, "start_shape": "none", "end_shape": "tail"}),
    );
    assert_eq!(look(&plain["object"]), ["-", "tail", "smallest"]);
    let keys = |o: &tr_model::sch::SchObject| {
        ["RECORD", "StartLineShape", "EndLineShape", "LineShapeSize"]
            .map(|k| o.props.get(k).unwrap_or("-").to_string())
    };
    let s = c.sheet(SCH);
    assert_eq!(keys(s.get(sid(&r)).unwrap()), ["6", "5", "2", "2"]);
    assert_eq!(keys(s.get(sid(&plain)).unwrap()), ["6", "-", "3", "-"]);
    c.ok("save", json!({"document": SCH}));
    let path = c.app.project.as_ref().unwrap().resolve(SCH);
    let again = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let ends: Vec<_> = again
        .objects
        .iter()
        .map(keys)
        .filter(|k| k[2] != "-")
        .collect();
    assert_eq!(ends, [["6", "5", "2", "2"], ["6", "-", "3", "-"]]);

    // a size without a shape is refused, and nothing is drawn
    let before = c.live(SCH);
    let e = c.err(
        "draw_line",
        json!({"document": SCH, "points": pts, "end_shape": "none", "shape_size": "large"}),
    );
    assert!(e.to_string().contains("shape_size needs"), "{e}");
    assert_eq!(c.live(SCH), before);
}
