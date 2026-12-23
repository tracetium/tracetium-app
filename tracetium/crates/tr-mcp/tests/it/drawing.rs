//! Phase 27 tools (spec R3 §11): the board's drawing objects – string, arc, fill and solid region – placed by the
//! commit steps the canvas tools call (tr-ui place.rs), one undo step each with the menu command's label; what is
//! placed is listed by get_board, saved and read back.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::units::{mil, mm, Point};
use tr_model::Layer;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-drawing-{name}-{}", std::process::id()));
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
    fn board(&self) -> &tr_model::Board {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.board(),
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn counts(&mut self) -> Value {
        self.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone()
    }
    fn undo_depth(&mut self) -> usize {
        let p = self.app.project.as_mut().unwrap();
        p.board_editor(PCB).unwrap().undo_depth()
    }
    fn items(&mut self, part: &str) -> Vec<Value> {
        self.ok(
            "get_board",
            json!({"document": PCB, "part": part, "limit": 1000}),
        )["items"]
            .as_array()
            .unwrap()
            .clone()
    }
}

const PCB: &str = "Demo.PcbDoc";

/// A length the tools put on the board file's own grid (1e-4 mil).
fn near(c: tr_model::Coord, want: tr_model::Coord) -> bool {
    (c - want).abs() <= mil(0.0001)
}

fn n(v: &Value, k: &str) -> u64 {
    v[k].as_u64()
        .unwrap_or_else(|| panic!("no count {k} in {v}"))
}

/// The four objects of the tests, far from the sample board's own objects.
fn place_four(c: &mut Client) -> [Value; 4] {
    let s = c.ok(
        "place_string",
        json!({"layer": "top overlay", "at": {"x": 60, "y": 60}, "text": "REV A", "rotation": 90}),
    );
    let a = c.ok(
        "place_arc",
        json!({"layer": "Mechanical 1", "center": {"x": 70, "y": 70}, "radius": 2.5, "start_angle": 0,
            "end_angle": 270, "width": 0.2}),
    );
    let f = c.ok(
        "place_fill",
        json!({"layer": "Keep-Out Layer", "from": {"x": 85, "y": 65}, "to": {"x": 80, "y": 60}}),
    );
    let g = c.ok(
        "place_region",
        json!({"layer": "Top Layer", "net": "GND",
            "points": [{"x": 90, "y": 60}, {"x": 95, "y": 60}, {"x": 95, "y": 64}, {"x": 90, "y": 64}]}),
    );
    [s, a, f, g]
}

#[test]
fn string_arc_fill_and_region_are_what_the_board_tools_place() {
    let mut c = Client::open("place");
    let c0 = c.counts();
    let depth = c.undo_depth();
    let [s, a, f, g] = place_four(&mut c);
    assert_eq!(s["undo"], "Place String");
    assert_eq!(a["undo"], "Place Arc");
    assert_eq!(f["undo"], "Place Fill");
    assert_eq!(g["undo"], "Place Solid Region");
    assert_eq!(c.undo_depth(), depth + 4, "one undo step per call");
    let c1 = c.counts();
    for k in ["texts", "arcs", "fills", "regions"] {
        assert_eq!(n(&c1, k), n(&c0, k) + 1, "{k}");
    }

    // the answers, and the same objects in get_board's lists
    assert_eq!(s["object"]["layer"], "Top Overlay");
    assert_eq!(s["object"]["text"], "REV A");
    assert_eq!(s["object"]["rotation"], 90.0);
    assert_eq!(s["object"]["mirrored"], false);
    assert_eq!(a["object"]["layer"], "Mechanical 1");
    assert_eq!(
        (
            a["object"]["radius"].as_f64(),
            a["object"]["width"].as_f64()
        ),
        (Some(2.5), Some(0.2))
    );
    assert_eq!(
        (
            a["object"]["start_angle"].as_f64(),
            a["object"]["end_angle"].as_f64()
        ),
        (Some(0.0), Some(270.0))
    );
    assert!(a["object"]["net"].is_null());
    assert_eq!(f["object"]["layer"], "Keep-Out Layer");
    // corners are stored lower-left / upper-right, whichever were given
    assert_eq!(f["object"]["from"], json!([80.0, 60.0]));
    assert_eq!(f["object"]["to"], json!([85.0, 65.0]));
    assert_eq!(g["object"]["kind"], "copper");
    assert_eq!(g["object"]["net"], "GND");
    assert_eq!(g["object"]["area_mm2"], 20.0);
    for (part, placed) in [("texts", &s), ("arcs", &a), ("fills", &f), ("regions", &g)] {
        let listed = c.items(part);
        let hit = listed.iter().find(|o| o["id"] == placed["id"]);
        assert_eq!(hit, Some(&placed["object"]), "{part}");
    }

    // the model: what the canvas tools' commit steps put there (a second application calls them directly)
    let mut win = Client::open("place-window");
    let wd = win.app.string_defaults.clone();
    let gnd = win.board().net_by_name("GND").map(|x| x.id);
    {
        let p = win.app.project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        tr_ui::place::board_string(
            ed,
            &tr_ui::place::BoardString {
                layer: Layer::Overlay(tr_model::Side::Top),
                at: Point::new(mm(60.0), mm(60.0)),
                height: wd.height,
                stroke_width: wd.stroke_width,
                text: "REV A",
                rotation: 90.0,
                mirrored: false,
            },
        );
        tr_ui::place::board_arc(
            ed,
            Layer::Mechanical(1),
            Point::new(mm(70.0), mm(70.0)),
            mm(2.5),
            0.0,
            270.0,
            mm(0.2),
        )
        .unwrap();
        tr_ui::place::board_fill(
            ed,
            Layer::KeepOut,
            Point::new(mm(85.0), mm(65.0)),
            Point::new(mm(80.0), mm(60.0)),
        )
        .unwrap();
        let pts = [(90.0, 60.0), (95.0, 60.0), (95.0, 64.0), (90.0, 64.0)]
            .map(|(x, y)| Point::new(mm(x), mm(y)));
        tr_ui::place::board_region(ed, Layer::Copper(0), &pts, gnd).unwrap();
    }
    let (b, w) = (c.board(), win.board());
    let (t, wt) = (
        b.texts().iter().last().unwrap(),
        w.texts().iter().last().unwrap(),
    );
    assert_eq!(
        (t.layer, &t.text, t.rotation, t.mirrored),
        (wt.layer, &wt.text, wt.rotation, wt.mirrored)
    );
    assert!(near(t.position.x, wt.position.x) && near(t.position.y, wt.position.y));
    assert!(near(t.height, wt.height) && near(t.stroke_width, wt.stroke_width));
    assert!(
        near(t.height, mil(60.0)) && near(t.stroke_width, mil(10.0)),
        "the tool's own defaults"
    );
    let (x, wx) = (
        b.arcs().iter().last().unwrap(),
        w.arcs().iter().last().unwrap(),
    );
    assert_eq!(
        (x.layer, x.start_angle, x.end_angle, x.net),
        (wx.layer, wx.start_angle, wx.end_angle, wx.net)
    );
    assert!(near(x.radius, wx.radius) && near(x.width, wx.width) && near(x.center.x, wx.center.x));
    let (y, wy) = (
        b.fills().iter().last().unwrap(),
        w.fills().iter().last().unwrap(),
    );
    assert_eq!(
        (y.layer, y.net, y.rotation),
        (wy.layer, wy.net, wy.rotation)
    );
    assert!(near(y.corner1.x, wy.corner1.x) && near(y.corner2.y, wy.corner2.y));
    let (r, wr) = (
        b.regions().iter().last().unwrap(),
        w.regions().iter().last().unwrap(),
    );
    assert_eq!((r.layer, r.net, r.kind), (wr.layer, wr.net, wr.kind));
    assert_eq!(r.shape.outer.vertices.len(), wr.shape.outer.vertices.len());

    // four undo steps give the board of the start; redo brings the four back
    for want in [
        "Place Solid Region",
        "Place Fill",
        "Place Arc",
        "Place String",
    ] {
        assert_eq!(c.ok("undo", json!({"document": PCB}))["undone"], want);
    }
    assert_eq!(c.counts(), c0);
    for _ in 0..4 {
        c.ok("redo", json!({"document": PCB}));
    }
    assert_eq!(c.counts(), c1);
}

#[test]
fn what_the_drawing_tools_place_is_saved_and_read_back() {
    let mut c = Client::open("save");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let c0 = c.counts();
    place_four(&mut c);
    // a bottom-side string, mirrored, with its own size
    c.ok(
        "place_string",
        json!({"layer": "Bottom Overlay", "at": {"x": 60, "y": 75}, "text": "BOTTOM", "height": 2, "stroke_width": 0.3,
            "mirrored": true}),
    );
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");

    let mut d = Client::reopen(&prj);
    let c1 = d.counts();
    assert_eq!(n(&c1, "texts"), n(&c0, "texts") + 2);
    for k in ["arcs", "fills", "regions"] {
        assert_eq!(n(&c1, k), n(&c0, k) + 1, "{k}");
    }
    let texts = d.items("texts");
    let rev = texts
        .iter()
        .find(|t| t["text"] == "REV A")
        .expect("REV A in the saved file");
    assert_eq!(
        (rev["layer"].as_str(), rev["rotation"].as_f64()),
        (Some("Top Overlay"), Some(90.0))
    );
    assert_eq!(rev["at"], json!([60.0, 60.0]));
    let bottom = texts
        .iter()
        .find(|t| t["text"] == "BOTTOM")
        .expect("BOTTOM in the saved file");
    assert_eq!(bottom["mirrored"], true);
    assert_eq!(
        (bottom["height"].as_f64(), bottom["stroke_width"].as_f64()),
        (Some(2.0), Some(0.3))
    );
    let arcs = d.items("arcs");
    assert!(arcs.iter().any(|a| a["layer"] == "Mechanical 1"
        && a["center"] == json!([70.0, 70.0])
        && a["radius"] == 2.5
        && a["end_angle"] == 270.0
        && a["width"] == 0.2));
    let fills = d.items("fills");
    assert!(fills.iter().any(|f| f["layer"] == "Keep-Out Layer"
        && f["from"] == json!([80.0, 60.0])
        && f["to"] == json!([85.0, 65.0])));
    let regions = d.items("regions");
    assert!(regions.iter().any(|g| g["kind"] == "copper"
        && g["net"] == "GND"
        && g["layer"] == "Top Layer"
        && g["area_mm2"] == 20.0));
}

#[test]
fn a_region_takes_the_net_of_the_copper_at_its_first_corner_or_none() {
    let mut c = Client::open("net");
    // on a pad of a net: that net (what the tool's first click picks up)
    let pad = c
        .items("pads")
        .into_iter()
        .find(|p| !p["net"].is_null() && p["smd"] == true)
        .expect("an SMD pad with a net on the sample board");
    let (x, y) = (
        pad["at"][0].as_f64().unwrap(),
        pad["at"][1].as_f64().unwrap(),
    );
    let on_pad = c.ok(
        "place_region",
        json!({"layer": "Top Layer",
            "points": [{"x": x, "y": y}, {"x": x + 0.2, "y": y}, {"x": x + 0.2, "y": y + 0.2}]}),
    );
    assert_eq!(on_pad["object"]["net"], pad["net"]);
    c.ok("undo", json!({"document": PCB}));
    // on bare board: no net
    let bare = c.ok(
        "place_region",
        json!({"layer": "Top Layer",
            "points": [{"x": 90, "y": 90}, {"x": 92, "y": 90}, {"x": 91, "y": 92}]}),
    );
    assert!(bare["object"]["net"].is_null());
    // a triangle given counter-clockwise or clockwise is the same region
    assert_eq!(bare["object"]["area_mm2"], 2.0);
}

#[test]
fn what_the_tools_would_not_place_is_refused_and_the_board_is_unchanged() {
    let mut c = Client::open("refuse");
    let c0 = c.counts();
    let depth = c.undo_depth();
    let p = |x: f64, y: f64| json!({"x": x, "y": y});
    for (tool, args, code) in [
        (
            "place_string",
            json!({"layer": "Top Silk", "at": p(1.0, 1.0), "text": "x"}),
            "not_found",
        ),
        (
            "place_string",
            json!({"layer": "Top Overlay", "at": p(1.0, 1.0), "text": "a|b"}),
            "invalid",
        ),
        (
            "place_string",
            json!({"layer": "Top Overlay", "at": p(1.0, 1.0), "text": "x", "height": 1, "stroke_width": 1}),
            "invalid",
        ),
        (
            "place_arc",
            json!({"layer": "Mechanical 1", "center": p(1.0, 1.0), "radius": 1, "start_angle": 45, "end_angle": 45}),
            "invalid",
        ),
        (
            "place_arc",
            json!({"layer": "Multi-Layer", "center": p(1.0, 1.0), "radius": 1, "start_angle": 0, "end_angle": 90}),
            "not_found",
        ),
        (
            "place_fill",
            json!({"layer": "Top Layer", "from": p(1.0, 1.0), "to": p(1.0, 5.0)}),
            "invalid",
        ),
        (
            "place_region",
            json!({"layer": "Top Layer", "points": [p(1.0, 1.0), p(2.0, 2.0), p(3.0, 3.0)]}),
            "invalid",
        ),
        (
            "place_region",
            json!({"layer": "Top Layer", "points": [p(1.0, 1.0), p(2.0, 1.0), p(1.0, 1.0)]}),
            "invalid",
        ),
        (
            "place_region",
            json!({"layer": "Top Overlay", "net": "GND", "points": [p(1.0, 1.0), p(2.0, 1.0), p(2.0, 2.0)]}),
            "invalid",
        ),
        (
            "place_region",
            json!({"layer": "Top Layer", "net": "NO_SUCH", "points": [p(1.0, 1.0), p(2.0, 1.0), p(2.0, 2.0)]}),
            "not_found",
        ),
    ] {
        let e = c.err(tool, args.clone());
        assert_eq!(e["code"], code, "{tool} {args}: {e}");
    }
    let e = c.err(
        "place_string",
        json!({"layer": "Top Silk", "at": p(1.0, 1.0), "text": "x"}),
    );
    assert!(e["hint"].as_str().unwrap().contains("Top Overlay"), "{e}");
    assert_eq!(c.counts(), c0);
    assert_eq!(c.undo_depth(), depth);

    // the window waits for the user
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "place_string",
            json!({"layer": "Top Overlay", "at": p(1.0, 1.0), "text": "x"}),
        ),
        (
            "place_arc",
            json!({"layer": "Mechanical 1", "center": p(1.0, 1.0), "radius": 1, "start_angle": 0, "end_angle": 90}),
        ),
        (
            "place_fill",
            json!({"layer": "Top Layer", "from": p(1.0, 1.0), "to": p(2.0, 5.0)}),
        ),
        (
            "place_region",
            json!({"layer": "Top Layer", "points": [p(1.0, 1.0), p(2.0, 1.0), p(2.0, 2.0)]}),
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
}
