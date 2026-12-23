//! Phase 18 (spec R3 §11, after Q-024 / Q-076): `place_dimension` = the three clicks of Place › Dimension › Linear
//! on a board, and `get_board` part `dimensions` reads the dimensions back with the value text they show.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const LAYER: &str = "Mechanical 1";

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-dimensions-{name}-{}", std::process::id()));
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
    fn board(&mut self, doc: &str) -> tr_model::Board {
        self.ok("get_board", json!({"document": doc}));
        let p = self.app.project.as_mut().unwrap();
        p.board_editor(doc).unwrap().board.clone()
    }
    fn depth(&mut self, doc: &str) -> usize {
        self.ok("get_board", json!({"document": doc}));
        let p = self.app.project.as_mut().unwrap();
        p.board_editor(doc).unwrap().undo_depth()
    }
    fn dimensions(&mut self, doc: &str) -> Value {
        self.ok("get_board", json!({"document": doc, "part": "dimensions"}))
    }
}

fn pt(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y})
}

#[test]
fn a_dimension_placed_by_the_tool_is_the_menu_command_s_and_is_read_back() {
    let mut c = Client::open("place");
    let base = c.board(PCB).dimensions().len();
    let depth = c.depth(PCB);
    assert_eq!(c.dimensions(PCB)["total"], base);

    let h = c.ok(
        "place_dimension",
        json!({"document": PCB, "layer": LAYER, "from": pt(0.0, 0.0), "to": pt(20.0, 3.0), "line_at": pt(10.0, -5.0)}),
    );
    assert_eq!(h["undo"], "Place Dimension", "{h}");
    assert_eq!(h["index"], base);
    assert_eq!(h["object"]["kind"], "linear");
    assert_eq!(h["object"]["layer"], LAYER);
    assert_eq!(h["object"]["value"], "20.00mm", "measured along x");
    assert_eq!(h["object"]["associative"], false);
    assert_eq!(h["modified"], json!([PCB]));
    assert_eq!(c.depth(PCB), depth + 1, "ONE undo step");
    // the project's only board is found without `document`; vertical measures along y
    let v = c.ok(
        "place_dimension",
        json!({"layer": "mechanical 1", "from": pt(0.0, 0.0), "to": pt(20.0, 3.0), "line_at": pt(-5.0, 1.0),
            "direction": "vertical"}),
    );
    assert_eq!(v["document"], PCB);
    assert_eq!(v["object"]["value"], "3.00mm");
    assert_eq!(v["index"], base + 1);
    assert_eq!(c.depth(PCB), depth + 2);

    // the same dimensions and file records as the menu command's entry point makes on a second application
    let mut win = Client::open("place-window");
    {
        win.board(PCB);
        let ed = win.app.project.as_mut().unwrap().board_editor(PCB).unwrap();
        let layer = tr_ui::placement_layers(&ed.board, false)
            .into_iter()
            .find(|l| ed.board.stackup().layer_name(*l) == LAYER)
            .unwrap();
        let mm = |x: f64, y: f64| Point::new(tr_model::units::mm(x), tr_model::units::mm(y));
        let fr = |p: Point| {
            let f = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
            Point::new(f(p.x), f(p.y))
        };
        let (a, b) = (fr(mm(0.0, 0.0)), fr(mm(20.0, 3.0)));
        assert_eq!(
            tr_ui::place::linear_dimension(ed, layer, a, b, fr(mm(10.0, -5.0)), 0.0),
            Some(base)
        );
        assert_eq!(
            tr_ui::place::linear_dimension(ed, layer, a, b, fr(mm(-5.0, 1.0)), 90.0),
            Some(base + 1)
        );
    }
    let (mine, theirs) = (c.board(PCB), win.board(PCB));
    assert_eq!(mine.dimensions(), theirs.dimensions());
    for i in [base, base + 1] {
        assert!(mine.dimension_record(i).is_some());
        assert_eq!(mine.dimension_record(i), theirs.dimension_record(i));
    }

    // read back: the list is the model's
    let l = c.dimensions(PCB);
    assert_eq!(l["total"], base + 2);
    let items = l["items"].as_array().unwrap();
    assert_eq!(items[base], h["object"]);
    assert_eq!(items[base + 1], v["object"]);
    for (i, it) in items.iter().enumerate() {
        let d = &mine.dimensions()[i];
        assert_eq!(it["index"], i);
        assert_eq!(it["lines"], d.lines.len());
        assert_eq!(
            it.get("value").and_then(Value::as_str),
            d.text.as_ref().map(|t| t.text.as_str())
        );
    }
    assert_eq!(
        c.ok("get_board", json!({"document": PCB}))["summary"]["counts"]["dimensions"],
        base + 2
    );
    let paged = c.ok(
        "get_board",
        json!({"document": PCB, "part": "dimensions", "offset": base + 1, "limit": 1}),
    );
    assert_eq!(paged["items"], json!([v["object"]]));

    // undo takes the last dimension back, redo brings it again
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Place Dimension");
    assert_eq!(c.dimensions(PCB)["total"], base + 1);
    c.ok("redo", json!({"document": PCB}));
    assert_eq!(c.dimensions(PCB)["items"], l["items"]);

    // saved and opened again: the dimensions are in the file with the same values
    let prj = c.app.project.as_ref().unwrap().file.clone();
    c.ok("save", json!({}));
    let mut again = Client::reopen(&prj);
    let l2 = again.dimensions(PCB);
    assert_eq!(l2["total"], base + 2);
    let values = |l: &Value| -> Vec<Value> {
        l["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| json!([x["value"], x["layer"], x["box"]]))
            .collect()
    };
    assert_eq!(values(&l2), values(&l));
}

#[test]
fn refusals_of_place_dimension_change_nothing() {
    let mut c = Client::open("refuse");
    let before = c.board(PCB);
    let depth = c.depth(PCB);
    for (args, code, text) in [
        (
            json!({"layer": "No Such Layer", "from": pt(0.0, 0.0), "to": pt(20.0, 0.0), "line_at": pt(10.0, -5.0)}),
            "not_found",
            "layer",
        ),
        (
            json!({"layer": LAYER, "from": pt(1.0, 1.0), "to": pt(1.0, 1.0), "line_at": pt(10.0, -5.0)}),
            "invalid",
            "same point",
        ),
        (
            json!({"layer": LAYER, "from": pt(0.0, 0.0), "to": pt(0.0, 10.0), "line_at": pt(10.0, -5.0)}),
            "invalid",
            "no length along this direction",
        ),
        (
            json!({"layer": LAYER, "from": pt(0.0, 0.0), "to": pt(10.0, 0.0), "line_at": pt(10.0, -5.0),
                "direction": "vertical"}),
            "invalid",
            "no length along this direction",
        ),
        (
            json!({"document": "Child.SchDoc", "layer": LAYER, "from": pt(0.0, 0.0), "to": pt(20.0, 0.0),
                "line_at": pt(10.0, -5.0)}),
            "wrong_document_kind",
            "",
        ),
    ] {
        let e = c.err("place_dimension", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(e["message"].as_str().unwrap().contains(text), "{args}: {e}");
    }
    // the unknown layer names the layers the tool's Properties offer
    let e = c.err(
        "place_dimension",
        json!({"layer": "x", "from": pt(0.0, 0.0), "to": pt(20.0, 0.0), "line_at": pt(10.0, -5.0)}),
    );
    assert!(e["hint"].as_str().unwrap().contains(LAYER), "{e}");
    assert_eq!(c.depth(PCB), depth);
    assert_eq!(c.board(PCB).dimensions(), before.dimensions());
    let st = c.ok("get_status", json!({}));
    assert!(st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["modified"] == false));
}

#[test]
fn dimensions_read_from_a_file_are_listed_with_what_they_follow() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-dimensions-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_dimensions_project(&dir).unwrap();
    let mut c = Client::reopen(&prj);
    let st = c.ok("get_status", json!({}));
    let doc = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == "pcb")
        .unwrap_or_else(|| panic!("a board in {st}"))["document"]
        .as_str()
        .unwrap()
        .to_string();
    let b = c.board(&doc);
    let l = c.dimensions(&doc);
    let items = l["items"].as_array().unwrap();
    assert_eq!(items.len(), b.dimensions().len());
    assert!(!items.is_empty(), "{l}");
    for (i, it) in items.iter().enumerate() {
        assert_eq!(it["associative"], b.dimension_is_associative(i), "{it}");
        assert_eq!(it["kind"], "linear");
        assert!(it["value"].as_str().is_some_and(|v| !v.is_empty()), "{it}");
    }
    assert!(items.iter().any(|it| it["associative"] == true), "{l}");
}
