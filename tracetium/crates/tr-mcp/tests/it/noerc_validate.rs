//! QUEUE Q-402 (owner, MCP drawing 2026-12-22): a Generic No ERC placed with `place_no_erc` on the end of an input
//! pin takes "Nets containing floating input pins" and "Unconnected objects in net" of that pin out of `validate`;
//! placed on a wire it takes "Nets with no driving source" of that net out. Pins and nets without a marker are
//! still reported. Sample project + a part made with `create_symbol` (CI).

use serde_json::{json, Value};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn ok(&mut self, name: &str, args: Value) -> Value {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert!(v.get("error").is_none(), "{name}: protocol error {v}");
        assert_eq!(v["result"]["isError"], false, "{name}: {v}");
        v["result"]["structuredContent"].clone()
    }
    /// Messages lines of `validate` that hold `kind` and `what`
    fn found(&mut self, kind: &str, what: &str) -> Vec<String> {
        let v = self.ok("validate", json!({}));
        assert!(v["total"].as_u64().unwrap() <= 100, "all rows shown: {v}");
        v["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["text"].as_str())
            .filter(|t| t.contains(kind) && t.contains(what))
            .map(str::to_string)
            .collect()
    }
}

const FLOATING: &str = "Nets containing floating input pins";
const UNCONNECTED: &str = "Unconnected objects in net";
const NO_DRIVER: &str = "Nets with no driving source";

#[test]
fn no_erc_on_a_pin_end_and_on_a_wire_silences_the_pin_checks_there() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-noerc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut c = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    c.ok("open_project", json!({"path": prj.display().to_string()}));
    // RX: two input pins on the left side
    c.ok(
        "create_symbol",
        json!({"name": "RX", "prefix": "U", "pins": [
            {"number": "1", "name": "A", "type": "input", "side": "left"},
            {"number": "2", "name": "B", "type": "input", "side": "left"}]}),
    );
    let mut ends = Vec::new(); // connection points of U8-1, U8-2, U9-1, U9-2
    for (des, y) in [("U8", 3000), ("U9", 4000)] {
        let p = c.ok(
            "place_part",
            json!({"document": "Top.SchDoc", "name": "RX", "at": {"x": 5000, "y": y}, "designator": des}),
        );
        for n in ["1", "2"] {
            let pin = p["object"]["pins"]
                .as_array()
                .unwrap_or_else(|| panic!("{p}"))
                .iter()
                .find(|q| q["number"] == n)
                .unwrap_or_else(|| panic!("{p}"));
            ends.push((
                pin["at"][0].as_f64().unwrap(),
                pin["at"][1].as_f64().unwrap(),
            ));
        }
    }
    // U8-2 – U9-2 wired through a corner 400 mil left of the pins: two inputs, no driver
    let (a, b) = (ends[1], ends[3]);
    let x = a.0 - 400.0;
    c.ok(
        "place_wire",
        json!({"document": "Top.SchDoc", "points": [{"x": a.0, "y": a.1}, {"x": x, "y": a.1},
            {"x": x, "y": b.1}, {"x": b.0, "y": b.1}]}),
    );

    // before: both lone input pins and the undriven net are reported
    for pin in ["U8-1", "U9-1"] {
        assert_eq!(c.found(FLOATING, pin).len(), 1, "{pin}");
        assert_eq!(c.found(UNCONNECTED, pin).len(), 1, "{pin}");
    }
    assert_eq!(c.found(NO_DRIVER, "NetU8_2").len(), 1);

    // No ERC on the end of U8-1: its two findings go, U9-1 keeps them
    c.ok(
        "place_no_erc",
        json!({"document": "Top.SchDoc", "at": {"x": ends[0].0, "y": ends[0].1}}),
    );
    assert_eq!(c.found(FLOATING, "U8-1"), Vec::<String>::new());
    assert_eq!(c.found(UNCONNECTED, "U8-1"), Vec::<String>::new());
    assert_eq!(c.found(NO_DRIVER, "NetU8_1"), Vec::<String>::new());
    assert_eq!(c.found(FLOATING, "U9-1").len(), 1);
    assert_eq!(c.found(UNCONNECTED, "U9-1").len(), 1);
    assert_eq!(
        c.found(NO_DRIVER, "NetU8_2").len(),
        1,
        "wire not marked yet"
    );

    // No ERC on the wire (middle of its vertical part): no driving source goes
    c.ok(
        "place_no_erc",
        json!({"document": "Top.SchDoc", "at": {"x": x, "y": (a.1 + b.1) / 2.0}}),
    );
    assert_eq!(c.found(NO_DRIVER, "NetU8_2"), Vec::<String>::new());
    assert_eq!(c.found(FLOATING, "U9-1").len(), 1);

    // saved and opened again: the markers still count (keys IsActive / SuppressAll are in the file)
    c.ok("save", json!({}));
    let mut again = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    again.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(again.found(FLOATING, "U8-1"), Vec::<String>::new());
    assert_eq!(again.found(NO_DRIVER, "NetU8_2"), Vec::<String>::new());
    assert_eq!(again.found(FLOATING, "U9-1").len(), 1);
}
