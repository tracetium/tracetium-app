//! Phase 5 tools (spec R3 §3 "version 1b" and the board tools): port / junction / No ERC, move, delete, text,
//! select on a sheet; via / track / pad / component moves on a board. Every write is one undo step with the label
//! the menu command makes, the tools give the objects the UI's own entry points build, and nothing opens a socket.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::pump::{Input, Pump};
use tr_mcp::Server;
use tr_model::sch::{SchId, SchKind};
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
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
    fn sheet(&self, doc: &str) -> &tr_model::sch::Sheet {
        match self.app.project.as_ref().unwrap().sheets.get(doc) {
            Some(Ok(ed)) => &ed.sheet,
            _ => panic!("{doc} is not loaded"),
        }
    }
    fn undo_depth(&self, doc: &str) -> usize {
        match self.app.project.as_ref().unwrap().boards.get(doc) {
            Some(Ok(b)) => b.ed.undo_depth(),
            _ => panic!("{doc} is not loaded"),
        }
    }
    fn board(&self, doc: &str) -> &tr_model::Board {
        match self.app.project.as_ref().unwrap().boards.get(doc) {
            Some(Ok(lb)) => lb.board(),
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

#[test]
fn port_junction_and_no_erc_are_the_objects_the_placement_tools_make() {
    let mut c = Client::open("place");
    c.ok("get_sheet", json!({"document": SCH}));
    let before = c.live(SCH);
    let d = &c.app.sheet_defaults;
    let (jc, nc, all) = (d.junction_color, d.no_erc_color, d.no_erc_suppress_all);

    let port = c.ok(
        "place_port",
        json!({"document": SCH, "at": {"x": 300, "y": 300}, "name": "DATA_OUT"}),
    );
    assert_eq!(port["undo"], "Place Port");
    assert_eq!(port["object"]["kind"], "Port");
    assert_eq!(port["object"]["name"], "DATA_OUT");
    let junction = c.ok(
        "place_junction",
        json!({"document": SCH, "at": {"x": 400, "y": 300}}),
    );
    assert_eq!(junction["undo"], "Place Junction");
    let no_erc = c.ok(
        "place_no_erc",
        json!({"document": SCH, "at": {"x": 500, "y": 300}}),
    );
    assert_eq!(no_erc["undo"], "Place Generic No ERC");
    assert_eq!(c.live(SCH), before + 3);

    // the same records as the functions the canvas handler calls on the click (ids aside)
    let at = |x: f64| tr_model::units::Point::mil(x, 300.0);
    let same = |got: &tr_model::sch::SchObject, want: &tr_model::sch::SchObject| {
        assert_eq!(got.kind, want.kind);
        assert_eq!(got.location, want.location);
        assert_eq!(
            (&got.name, &got.text, got.color),
            (&want.name, &want.text, want.color)
        );
    };
    let s = c.sheet(SCH);
    same(
        s.get(sid(&port)).unwrap(),
        &tr_ui::place::port_object(at(300.0), "DATA_OUT").0,
    );
    same(
        s.get(sid(&junction)).unwrap(),
        &tr_ui::place::junction_object(at(400.0), jc).0,
    );
    same(
        s.get(sid(&no_erc)).unwrap(),
        &tr_ui::place::no_erc_object(at(500.0), nc, all).0,
    );
    assert_eq!(s.get(sid(&junction)).unwrap().kind, SchKind::Junction);

    // refused: outside the sheet, a name the Properties field would not take
    let e = c.err(
        "place_port",
        json!({"document": SCH, "at": {"x": -10, "y": 300}, "name": "X"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "place_port",
        json!({"document": SCH, "at": {"x": 300, "y": 300}, "name": "A|B"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "place_junction",
        json!({"document": PCB, "at": {"x": 1, "y": 1}}),
    );
    assert_eq!(e["code"], "wrong_document_kind");

    // three calls = three undo steps
    for _ in 0..3 {
        c.ok("undo", json!({"document": SCH}));
    }
    assert_eq!(c.live(SCH), before);
}

#[test]
fn move_delete_and_text_are_one_undo_step_each() {
    let mut c = Client::open("edit");
    let label = c.ok(
        "place_net_label",
        json!({"document": SCH, "at": {"x": 300, "y": 300}, "name": "CLK"}),
    );
    let id = label["id"].as_u64().unwrap();
    let live = c.live(SCH);

    // move: "Move", the object lands dx / dy away, undo brings it back
    let m = c.ok(
        "move_objects",
        json!({"document": SCH, "ids": [id], "dx": 100, "dy": -50}),
    );
    assert_eq!(m["undo"], "Move");
    assert_eq!(m["units"], "mil");
    let at = c.sheet(SCH).get(SchId(id as u32)).unwrap().location;
    assert_eq!(at, tr_model::units::Point::mil(400.0, 250.0));
    c.ok("undo", json!({"document": SCH}));
    let at = c.sheet(SCH).get(SchId(id as u32)).unwrap().location;
    assert_eq!(at, tr_model::units::Point::mil(300.0, 300.0));
    let e = c.err(
        "move_objects",
        json!({"document": SCH, "ids": [id], "dx": 0, "dy": 0}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "move_objects",
        json!({"document": SCH, "ids": [4000000], "dx": 10, "dy": 0}),
    );
    assert_eq!(e["code"], "not_found");

    // text: the in-place edit ("Edit Text"); the same text again changes nothing and makes no undo step
    let t = c.ok(
        "set_text",
        json!({"document": SCH, "id": id, "text": " CLK_2 "}),
    );
    assert_eq!(
        (t["before"].as_str(), t["text"].as_str()),
        (Some("CLK"), Some("CLK_2"))
    );
    assert_eq!(t["undo"], "Edit Text");
    assert_eq!(c.sheet(SCH).get(SchId(id as u32)).unwrap().text, "CLK_2");
    let e = c.err(
        "set_text",
        json!({"document": SCH, "id": id, "text": "CLK_2"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "set_text",
        json!({"document": SCH, "id": id, "text": "A|B"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "set_text",
        json!({"document": SCH, "id": id, "text": "X", "field": "Comment"}),
    );
    assert_eq!(e["code"], "invalid", "field is only for a part");
    let st = c.ok("get_status", json!({}));
    let top = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["document"] == SCH)
        .unwrap();
    assert_eq!(top["next_undo"], "Edit Text");
    c.ok("undo", json!({"document": SCH}));
    assert_eq!(c.sheet(SCH).get(SchId(id as u32)).unwrap().text, "CLK");

    // a port's text is its name ("Edit Name")
    let port = c.ok(
        "place_port",
        json!({"document": SCH, "at": {"x": 600, "y": 600}, "name": "P1"}),
    );
    let t = c.ok(
        "set_text",
        json!({"document": SCH, "id": port["id"], "text": "P2"}),
    );
    assert_eq!(t["undo"], "Edit Name");
    assert_eq!(c.sheet(SCH).get(sid(&port)).unwrap().name, "P2");
    // a wire has no text
    let w = c.ok(
        "place_wire",
        json!({"document": SCH, "points": [{"x": 700, "y": 700}, {"x": 900, "y": 700}]}),
    );
    let e = c.err(
        "set_text",
        json!({"document": SCH, "id": w["id"], "text": "X"}),
    );
    assert_eq!(e["code"], "invalid");

    // delete: "Delete" – one step for all ids; undo brings every one back
    let now = c.live(SCH);
    let d = c.ok(
        "delete_objects",
        json!({"document": SCH, "ids": [id, port["id"], w["id"]]}),
    );
    assert_eq!(d["undo"], "Delete");
    assert_eq!(d["deleted"].as_array().unwrap().len(), 3);
    assert_eq!(c.live(SCH), now - 3);
    c.ok("undo", json!({"document": SCH}));
    assert_eq!(c.live(SCH), now);
    assert!(now > live);
}

#[test]
fn a_part_changes_its_designator_and_comment_and_keeps_its_pins() {
    let mut c = Client::open("part");
    let lib = c.app.project.as_ref().unwrap().dir.join("Sample.SchLib");
    let part = c.ok(
        "place_part",
        json!({"document": SCH, "name": "RES", "at": {"x": 1000, "y": 1000}, "library": lib.display().to_string()}),
    );
    let id = part["id"].as_u64().unwrap();
    let pin = part["object"]["pins"][0].clone();
    let t = c.ok(
        "set_text",
        json!({"document": SCH, "id": id, "text": "R77"}),
    );
    assert_eq!(t["kind"], "Designator");
    // the sample resistor has no Comment in the library: placing gives it one with the part's name (measured)
    assert_eq!(part["object"]["comment"], "RES");
    let t = c.ok(
        "set_text",
        json!({"document": SCH, "id": id, "text": "1k", "field": "Comment"}),
    );
    assert_eq!(t["kind"], "Parameter");
    // a field the part does not have: the tool names those it has
    let e = c.err(
        "set_text",
        json!({"document": SCH, "id": id, "text": "x", "field": "Tolerance"}),
    );
    assert_eq!(e["code"], "not_found");
    let s = c.ok(
        "get_sheet",
        json!({"document": SCH, "kinds": ["Component"], "limit": 1000}),
    );
    let me = s["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(me["designator"].as_str(), Some("R77"));
    // a part with a comment (the sample's second sheet): field = the parameter's name, any case
    let s = c.ok(
        "get_sheet",
        json!({"document": "Child.SchDoc", "kinds": ["Component"]}),
    );
    let with = s["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["comment"] == "10k")
        .expect("the sample part with the comment 10k")
        .clone();
    let t = c.ok(
        "set_text",
        json!({"document": "Child.SchDoc", "id": with["id"], "text": "4k7", "field": "comment"}),
    );
    assert_eq!(t["kind"], "Parameter");
    assert_eq!(t["undo"], "Edit Text");
    let s = c.ok(
        "get_sheet",
        json!({"document": "Child.SchDoc", "kinds": ["Component"]}),
    );
    assert!(s["objects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["id"] == with["id"] && o["comment"] == "4k7"));

    // a pin cannot be deleted alone; moving the part moves its pins
    let e = c.err(
        "delete_objects",
        json!({"document": SCH, "ids": [pin["id"]]}),
    );
    assert_eq!(e["code"], "invalid");
    c.ok(
        "move_objects",
        json!({"document": SCH, "ids": [id], "dx": 200, "dy": 0}),
    );
    let s = c.ok(
        "get_sheet",
        json!({"document": SCH, "kinds": ["Component"], "limit": 1000}),
    );
    let me = s["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(
        me["pins"][0]["at"][0].as_f64().unwrap(),
        pin["at"][0].as_f64().unwrap() + 200.0
    );

    // select: the part's pin selects the part (like a click) and the document comes to the front
    let sel = c.ok("select", json!({"document": SCH, "ids": [pin["id"]]}));
    assert_eq!(sel["selected"], json!([id]));
    assert_eq!(c.app.active_doc.as_deref(), Some(SCH));
    let p = c.app.project.as_ref().unwrap();
    assert_eq!(p.selection.get(SCH).unwrap(), &vec![SchId(id as u32)]);
    match p.sheets.get(SCH) {
        Some(Ok(ed)) => assert_eq!(ed.undo_label(), Some("Move"), "select makes no undo step"),
        _ => panic!("sheet not loaded"),
    }
}

#[test]
fn board_tools_place_what_the_board_editor_places() {
    let mut c = Client::open("board");
    let b0 = c.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone();
    let layer = {
        c.ok("open_document", json!({"document": PCB}));
        let b = c.board(PCB);
        let st = b.stackup();
        let first = st.copper_layers().next().unwrap();
        st.layer_name(first)
    };

    // via: sizes from the rule that applies (the UI's own choice) unless given
    let v = c.ok("place_via", json!({"at": {"x": 12.5, "y": 7.5}}));
    assert_eq!(v["undo"], "Place Via");
    assert_eq!(
        v["document"], PCB,
        "the project's only board is found without naming it"
    );
    let (d, h) = c.board(PCB).via_style(None);
    assert_eq!(
        v["object"]["diameter"].as_f64().unwrap(),
        (tr_model::units::to_mm(d.preferred) * 1e5).round() / 1e5
    );
    assert!(v["object"]["hole"].as_f64().unwrap() <= tr_model::units::to_mm(h.preferred) + 1e-9);
    let v2 = c.ok(
        "place_via",
        json!({"at": {"x": 14, "y": 7.5}, "diameter": 1.2, "hole": 0.6}),
    );
    assert!((v2["object"]["diameter"].as_f64().unwrap() - 1.2).abs() < 1e-3);
    let e = c.err(
        "place_via",
        json!({"at": {"x": 14, "y": 9}, "diameter": 0.5, "hole": 0.6}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "place_via",
        json!({"at": {"x": 14, "y": 9}, "net": "NO_SUCH_NET"}),
    );
    assert_eq!(e["code"], "not_found");

    // track: one undo step for all segments
    let t = c.ok(
        "place_track",
        json!({"layer": layer, "width": 0.3,
            "points": [{"x": 2, "y": 30}, {"x": 6, "y": 30}, {"x": 8, "y": 32}]}),
    );
    assert_eq!(t["undo"], "Place Track");
    assert_eq!(t["ids"].as_array().unwrap().len(), 2);
    assert!((t["width"].as_f64().unwrap() - 0.3).abs() < 1e-3);
    let e = c.err(
        "place_track",
        json!({"layer": "No Such Layer", "points": [{"x": 2, "y": 30}, {"x": 6, "y": 30}]}),
    );
    assert_eq!(e["code"], "not_found");
    let e = c.err(
        "place_track",
        json!({"layer": layer, "points": [{"x": 2, "y": 30}, {"x": 2, "y": 30}]}),
    );
    assert_eq!(e["code"], "invalid");

    // pad: the next free number, like Place › Pad
    let want = tr_ui::place::next_free_pad_name(c.board(PCB));
    let p = c.ok(
        "place_pad",
        json!({"at": {"x": 3, "y": 36}, "size": 3.2, "hole": 3.0}),
    );
    assert_eq!(p["undo"], "Place Pad");
    assert_eq!(p["object"]["name"], want.as_str());

    let b1 = c.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone();
    assert_eq!(b1["vias"].as_u64(), Some(b0["vias"].as_u64().unwrap() + 2));
    assert_eq!(
        b1["tracks"].as_u64(),
        Some(b0["tracks"].as_u64().unwrap() + 2)
    );
    assert_eq!(b1["pads"].as_u64(), Some(b0["pads"].as_u64().unwrap() + 1));

    // move and delete on the board: a via moves in mm; a component is not deletable and stays
    let vid = v["id"].as_u64().unwrap();
    let m = c.ok(
        "move_objects",
        json!({"document": PCB, "ids": [vid], "dx": 1.0, "dy": 0}),
    );
    assert_eq!(m["units"], "mm");
    assert_eq!(m["not_moved"], json!([]));
    // Q-394: a pad of a component stays in its footprint – alone it is refused and leaves no undo step, beside another
    // object it is reported, with its component it moves
    let (pad, owner, at) = {
        let b = c.board(PCB);
        let p = b.pads().iter().find(|p| p.component.is_some()).unwrap();
        (p.id, p.component.unwrap(), p.position)
    };
    let place = |c: &Client| c.board(PCB).pad(pad).unwrap().position;
    let mv = |ids: Value| json!({"document": PCB, "ids": ids, "dx": 1.0, "dy": 0});
    let steps = c.undo_depth(PCB);
    let e = c.err("move_objects", mv(json!([pad.0])));
    assert_eq!(e["code"], "invalid");
    assert_eq!((place(&c), c.undo_depth(PCB)), (at, steps));
    let m = c.ok("move_objects", mv(json!([vid, pad.0])));
    assert_eq!(
        (&m["moved"], &m["not_moved"]),
        (&json!([vid]), &json!([pad.0]))
    );
    assert_eq!(place(&c), at);
    let m = c.ok("move_objects", mv(json!([owner.0, pad.0])));
    assert_eq!(m["moved"], json!([owner.0, pad.0]));
    assert_eq!(m["not_moved"], json!([]));
    // (a board move lands on the 2.54 nm steps of the file)
    let off = place(&c).x - at.x - tr_model::units::mm(1.0);
    assert!(off.abs() < 254, "1 mm to the right, off by {off}");
    c.ok("undo", json!({"document": PCB}));
    c.ok("undo", json!({"document": PCB}));
    let comp =
        c.ok("get_board", json!({"document": PCB, "part": "components"}))["items"][0].clone();
    let cid = comp["id"].as_u64().unwrap();
    let d = c.ok(
        "delete_objects",
        json!({"document": PCB, "ids": [vid, pad.0]}),
    );
    assert_eq!(d["deleted"], json!([vid]));
    assert_eq!(d["not_deleted"], json!([pad.0]));
    let e = c.err("delete_objects", json!({"document": PCB, "ids": [pad.0]}));
    assert_eq!(e["code"], "invalid");
    // a component goes with its parts, also with one that is named beside it
    let d = c.ok(
        "delete_objects",
        json!({"document": PCB, "ids": [owner.0, pad.0]}),
    );
    assert_eq!(d["deleted"], json!([owner.0, pad.0]));
    assert_eq!(d["not_deleted"], json!([]));
    assert!(c.board(PCB).component(owner).is_none() && c.board(PCB).pad(pad).is_none());
    c.ok("undo", json!({"document": PCB}));
    let sel = c.ok("select", json!({"document": PCB, "ids": [cid]}));
    assert_eq!(sel["selected"], json!([cid]));

    // 2 vias + track + pad + move + delete = 6 undo steps back to the start
    for _ in 0..6 {
        c.ok("undo", json!({"document": PCB}));
    }
    let b2 = c.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone();
    assert_eq!(b2, b0);
    let e = c.err("undo", json!({"document": PCB}));
    assert_eq!(e["code"], "not_found");
}

#[test]
fn what_the_board_tools_place_is_saved_and_read_back() {
    let mut c = Client::open("roundtrip");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let b0 = c.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone();
    let layer = {
        let st = c.board(PCB).stackup();
        let first = st.copper_layers().next().unwrap();
        st.layer_name(first)
    };
    c.ok(
        "place_via",
        json!({"at": {"x": 12.5, "y": 7.5}, "diameter": 1.2, "hole": 0.6}),
    );
    c.ok(
        "place_track",
        json!({"layer": layer, "width": 0.3, "points": [{"x": 2, "y": 30}, {"x": 6, "y": 30}]}),
    );
    c.ok(
        "place_pad",
        json!({"at": {"x": 3, "y": 36}, "name": "MH1", "size": 3.2, "hole": 3.0}),
    );
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["saved"], json!([PCB]));
    assert_eq!(saved["still_modified"], json!([]));

    // a second application reads the file
    let mut d = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    d.ok("open_project", json!({"path": prj.display().to_string()}));
    let b1 = d.ok("get_board", json!({"document": PCB}))["summary"]["counts"].clone();
    assert_eq!(b1["vias"].as_u64(), Some(b0["vias"].as_u64().unwrap() + 1));
    assert_eq!(
        b1["tracks"].as_u64(),
        Some(b0["tracks"].as_u64().unwrap() + 1)
    );
    assert_eq!(b1["pads"].as_u64(), Some(b0["pads"].as_u64().unwrap() + 1));
    let pads = d.ok(
        "get_board",
        json!({"document": PCB, "part": "pads", "limit": 1000}),
    );
    assert!(
        pads["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "MH1"),
        "the pad MH1 is in the saved file"
    );
}

#[test]
fn a_component_moves_turns_and_flips_like_its_properties() {
    let mut c = Client::open("comp");
    let comp =
        c.ok("get_board", json!({"document": PCB, "part": "components"}))["items"][0].clone();
    let des = comp["designator"].as_str().unwrap().to_string();
    let cid = tr_model::ComponentId(comp["id"].as_u64().unwrap());
    let (pos0, rot0, side0) = {
        let x = c.board(PCB).component(cid).unwrap();
        (x.position, x.rotation, x.side)
    };
    let r = c.ok(
        "move_component",
        json!({"designator": des, "to": {"x": 20, "y": 20}, "rotate_by": 90, "flip": true}),
    );
    assert_eq!(r["undo"], json!(["Move", "Rotate", "Flip Component"]));
    {
        let x = c.board(PCB).component(cid).unwrap();
        let near = |a: i64, b: i64| (a - b).abs() <= tr_model::units::mil(0.0001);
        let want = tr_model::units::Point::mm(20.0, 20.0);
        assert!(near(x.position.x, want.x) && near(x.position.y, want.y));
        assert_ne!(x.side, side0);
        assert_ne!(x.rotation, rot0);
    }
    for _ in 0..3 {
        c.ok("undo", json!({"document": PCB}));
    }
    {
        let x = c.board(PCB).component(cid).unwrap();
        assert_eq!((x.position, x.rotation, x.side), (pos0, rot0, side0));
    }
    let e = c.err("move_component", json!({"designator": des}));
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "move_component",
        json!({"designator": "NOPE99", "flip": true}),
    );
    assert_eq!(e["code"], "not_found");
    // a locked component is refused (the window would ask the user)
    {
        let p = c.app.project.as_mut().unwrap();
        assert!(p.board_editor(PCB).unwrap().set_component_locked(cid, true));
    }
    let e = c.err("move_component", json!({"designator": des, "flip": true}));
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "move_objects",
        json!({"document": PCB, "ids": [cid.0], "dx": 1, "dy": 1}),
    );
    assert_eq!(e["code"], "invalid");
}

#[test]
fn the_new_write_tools_wait_for_the_user_too() {
    let mut c = Client::open("busy");
    let label = c.ok(
        "place_net_label",
        json!({"document": SCH, "at": {"x": 300, "y": 300}, "name": "N"}),
    );
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "place_port",
            json!({"document": SCH, "at": {"x": 1, "y": 1}, "name": "P"}),
        ),
        (
            "place_junction",
            json!({"document": SCH, "at": {"x": 1, "y": 1}}),
        ),
        (
            "place_no_erc",
            json!({"document": SCH, "at": {"x": 1, "y": 1}}),
        ),
        (
            "move_objects",
            json!({"document": SCH, "ids": [label["id"]], "dx": 1, "dy": 1}),
        ),
        (
            "delete_objects",
            json!({"document": SCH, "ids": [label["id"]]}),
        ),
        (
            "set_text",
            json!({"document": SCH, "id": label["id"], "text": "M"}),
        ),
        ("select", json!({"document": SCH, "ids": [label["id"]]})),
        ("place_via", json!({"at": {"x": 1, "y": 1}})),
        (
            "place_track",
            json!({"layer": "Top Layer", "points": [{"x": 1, "y": 1}, {"x": 2, "y": 1}]}),
        ),
        ("place_pad", json!({"at": {"x": 1, "y": 1}})),
        ("move_component", json!({"designator": "R1", "flip": true})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
    c.app.show_place_part = false;
    c.ok(
        "set_text",
        json!({"document": SCH, "id": label["id"], "text": "M"}),
    );
}

#[test]
fn the_status_bar_line_shows_the_last_call_for_five_seconds() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut pump = Pump::new(rx, Box::new(std::io::sink()));
    let mut app = TracetiumApp::new();
    assert!(!pump.show_status_line(&mut app, 0.0));
    assert_eq!(app.assistant_line, None, "nothing before the first call");
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "get_status", "arguments": {}}});
    tx.send(Input::Line(line.to_string())).unwrap();
    assert_eq!(pump.frame(&mut app), 1);
    assert!(pump.show_status_line(&mut app, 10.0));
    let shown = app.assistant_line.clone().unwrap();
    assert!(shown.starts_with("get_status – "), "{shown}");
    assert!(!shown.contains('\n') && shown.chars().count() <= 160);
    assert!(!pump.show_status_line(&mut app, 14.9));
    assert!(app.assistant_line.is_some(), "still shown after 4.9 s");
    assert!(!pump.show_status_line(&mut app, 15.0));
    assert_eq!(app.assistant_line, None, "gone after 5 s");
    // a refused call is shown too
    let line = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "validate", "arguments": {}}});
    tx.send(Input::Line(line.to_string())).unwrap();
    pump.frame(&mut app);
    assert!(pump.show_status_line(&mut app, 20.0));
    assert!(app.assistant_line.as_deref().unwrap().contains("refused"));
    assert_eq!(
        tr_mcp::pump::status_line(&"x".repeat(500)).chars().count(),
        160
    );
}

/// Spec R3 §8 H: the server is the process' stdin / stdout and nothing else – serving tool calls opens no socket.
/// Linux: the sockets of this process are its `socket:[…]` descriptors under /proc/self/fd; their number is the same
/// before and after a session of tool calls (other platforms: no /proc – the same code runs there, the check does not).
#[test]
fn serving_tool_calls_opens_no_socket() {
    fn sockets() -> Option<usize> {
        let dir = std::fs::read_dir("/proc/self/fd").ok()?;
        Some(
            dir.filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
                .filter(|t| t.to_string_lossy().starts_with("socket:"))
                .count(),
        )
    }
    let before = sockets();
    let mut c = Client::open("nosocket");
    c.ok("get_status", json!({}));
    c.ok("get_sheet", json!({"document": SCH}));
    c.ok(
        "place_junction",
        json!({"document": SCH, "at": {"x": 300, "y": 300}}),
    );
    c.ok("validate", json!({}));
    c.ok("run_drc", json!({}));
    c.ok("place_via", json!({"at": {"x": 5, "y": 5}}));
    match (before, sockets()) {
        (Some(b), Some(a)) => assert_eq!(a, b, "a tool call opened a socket"),
        _ => eprintln!("no /proc/self/fd on this platform – the socket count is not checked here"),
    }
    // and no source file of the crate names a network type
    // the source tree has sub-modules in folders (src/session/, Q-340): walk it, read only files
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut files = Vec::new();
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).unwrap() {
            let path = f.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    assert!(files.len() > 1, "source files found: {files:?}");
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        for word in [
            "std::net",
            "TcpListener",
            "TcpStream",
            "UdpSocket",
            "UnixListener",
        ] {
            assert!(!text.contains(word), "{} names {word}", path.display());
        }
    }
}

/// Tools › Annotation › Number Schematic Sheets through the tool (phase 12): the window's rows, its Auto buttons
/// and its OK – one undo step per changed sheet with the window's label, saved with the sheets.
#[test]
fn the_sheets_are_numbered_like_the_sheet_numbering_window_numbers_them() {
    let mut c = Client::open("number-sheets");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    // nothing asked: the rows as they are, nothing changed, no window left open
    let r = c.ok("number_sheets", json!({}));
    let sheets = r["sheets"].as_array().unwrap().clone();
    let n = sheets.len();
    assert!(n >= 2, "{r}");
    assert_eq!(r["changed"], 0);
    assert_eq!(r["modified"], json!([]));
    assert_eq!(r["automatic"], false);
    assert!(c.app.sheet_numbering.is_none());
    let st = c.ok("get_status", json!({}));
    assert!(
        st["documents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["modified"] == false),
        "{st}"
    );
    // the window's own model with the same buttons gives the same rows
    c.app.open_sheet_numbering();
    let mut w = c.app.sheet_numbering.take().unwrap();
    w.auto_sheet_number(tr_ui::sheetnum::NumScheme::DepthFirst);
    w.update_sheet_count();
    let want: Vec<Value> = w
        .rows
        .iter()
        .map(|r| json!([r.doc, r.sheet_number, r.sheet_total]))
        .collect();
    let r = c.ok(
        "number_sheets",
        json!({"sheet_numbers": "depth_first", "update_sheet_count": true}),
    );
    let got: Vec<Value> = r["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!([s["document"], s["sheet_number"], s["sheet_total"]]))
        .collect();
    assert_eq!(got, want);
    let mut numbers: Vec<String> = r["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["sheet_number"].as_str().unwrap().to_string())
        .collect();
    numbers.sort();
    assert_eq!(numbers, (1..=n).map(|k| k.to_string()).collect::<Vec<_>>());
    let total = json!(n.to_string());
    assert!(r["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["sheet_total"] == total));
    assert_eq!(r["undo"], "Number Schematic Sheets");
    let modified = r["modified"].as_array().unwrap().clone();
    assert_eq!(r["changed"], modified.len());
    assert!(!modified.is_empty());
    assert!(c.app.sheet_numbering.is_none());
    // one undo step per changed sheet, with the window's label
    let doc = modified[0].as_str().unwrap().to_string();
    let u = c.ok("undo", json!({"document": doc}));
    assert_eq!(u["undone"], "Number Schematic Sheets");
    let back = c.ok("number_sheets", json!({}));
    let row = |v: &Value, d: &str| {
        v["sheets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["document"] == d)
            .unwrap()
            .clone()
    };
    let first = sheets
        .iter()
        .find(|s| s["document"] == doc.as_str())
        .unwrap();
    assert_eq!(row(&back, &doc)["sheet_number"], first["sheet_number"]);
    c.ok("redo", json!({"document": doc}));
    // one typed cell
    let r = c.ok(
        "number_sheets",
        json!({"set": [{"document": doc, "document_number": "A-17"}]}),
    );
    assert_eq!(r["modified"], json!([doc]));
    assert_eq!(row(&r, &doc)["document_number"], "A-17");
    assert_eq!(row(&r, &doc)["changed"], true);
    // asking for what the sheets already hold changes nothing
    let rev = c
        .app
        .project
        .as_mut()
        .unwrap()
        .editor(&doc)
        .unwrap()
        .revision;
    let same = c.ok(
        "number_sheets",
        json!({"sheet_numbers": "depth_first", "update_sheet_count": true}),
    );
    assert_eq!(same["changed"], 0);
    assert_eq!(
        c.app
            .project
            .as_mut()
            .unwrap()
            .editor(&doc)
            .unwrap()
            .revision,
        rev
    );
    // refused: a document that is not a sheet of the project
    let e = c.err(
        "number_sheets",
        json!({"set": [{"document": "Nowhere.SchDoc", "sheet_number": "9"}]}),
    );
    assert_eq!(e["code"], "unknown_document", "{e}");
    let e = c.err(
        "number_sheets",
        json!({"set": [{"document": PCB, "sheet_number": "9"}]}),
    );
    assert_eq!(e["code"], "wrong_document_kind", "{e}");
    // saved and read back by a second application
    let saved = c.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    d.ok("open_project", json!({"path": prj.display().to_string()}));
    let again = d.ok("number_sheets", json!({}));
    assert_eq!(row(&again, &doc)["document_number"], "A-17");
    assert_eq!(
        again["sheets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| json!([s["document"], s["sheet_number"], s["sheet_total"]]))
            .collect::<Vec<_>>(),
        want
    );
}

/// Q-364, Q-466: a part placed turned by 180° keeps its designator readable (RefEDA Autoposition, on by default): stored
/// level at its automatic place above the body, and the Smart PDF draws it upright (text matrix cos > 0).
#[test]
fn a_part_placed_at_180_keeps_its_designator_upright_also_in_the_pdf() {
    let mut c = Client::open("upright");
    let lib = c.app.project.as_ref().unwrap().dir.join("Sample.SchLib");
    let part = c.ok(
        "place_part",
        json!({"document": SCH, "name": "RES", "at": {"x": 1000, "y": 1000}, "rotation": 180,
            "designator": "R180", "library": lib.display().to_string()}),
    );
    let id = SchId(part["id"].as_u64().unwrap() as u32);
    let s = c.sheet(SCH).clone();
    assert_eq!(
        s.get(id).map(|o| o.orientation),
        Some(2),
        "the part itself turns"
    );
    let d = s
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Designator && o.owner == Some(id) && !o.deleted)
        .expect("the placed part's designator");
    assert_eq!(d.text, "R180");
    // body 200 x 80 mil around the part's origin, pins left and right: the top left corner of the body (measured rule)
    assert_eq!(
        (d.location, d.orientation, d.justification),
        (tr_model::units::Point::mil(900.0, 1040.0), 0, 0)
    );
    // File › Save keeps it: the record has neither Orientation nor Justification, as measured (read back after reopen)
    c.ok("save", json!({"document": SCH}));
    let file = c.app.project.as_ref().unwrap().dir.join(SCH);
    let bytes = std::fs::read(&file).unwrap();
    let rec = bytes
        .split(|b| *b == 0)
        .map(String::from_utf8_lossy)
        .find(|r| r.contains("|RECORD=34|") && r.contains("|Text=R180|"))
        .expect("the saved designator R180")
        .to_string()
        + "|";
    assert!(rec.contains("|Location.X=90|Location.Y=104|"), "{rec}");
    assert!(
        !rec.contains("|Orientation=") && !rec.contains("|Justification="),
        "{rec}"
    );

    let ctx = egui::Context::default();
    let mut page = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
        });
        full.textures_delta.clear();
    }
    let page = page.unwrap();
    let line = page
        .content
        .lines()
        .find(|l| l.contains("Tm (R180)"))
        .unwrap_or_else(|| panic!("R180 not in the PDF page"));
    let m: Vec<f64> = line
        .split("Tf ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .take(4)
        .map(|v| v.parse().unwrap())
        .collect();
    assert!(m[0] > 0.0, "PDF draws R180 upside down: {line}");
}

/// Q-405 (owner MCP report 2026-12-22): place_port takes the I/O type and a fixed width – saved with the corpus keys
/// (`IOType`, `Width` without `AutoSize`), read back after reopening the file, and drawn with that length and tip.
#[test]
fn place_port_sets_the_io_type_and_the_width() {
    let mut c = Client::open("porttype");
    let r = c.ok(
        "place_port",
        json!({"document": SCH, "at": {"x": 300, "y": 300}, "name": "RX_IN", "io_type": "input", "width": 1200}),
    );
    assert_eq!(r["object"]["io_type"], "input");
    assert_eq!(r["object"]["width"], 1200.0);
    assert_eq!(r["undo"], "Place Port");
    // without the new arguments the port is what the click makes: unspecified, auto-sized, 800 mil
    let d = c.ok(
        "place_port",
        json!({"document": SCH, "at": {"x": 300, "y": 600}, "name": "PLAIN"}),
    );
    assert_eq!(d["object"]["io_type"], "unspecified");
    assert_eq!(d["object"]["width"], 800.0);
    assert_eq!(
        c.sheet(SCH).get(sid(&d)).unwrap().props.get("AutoSize"),
        Some("T")
    );
    let b = c.ok(
        "place_port",
        json!({"document": SCH, "at": {"x": 300, "y": 900}, "name": "BIDI", "io_type": "bidirectional"}),
    );
    assert_eq!(b["object"]["io_type"], "bidirectional");

    // drawn: 1200 mil long over all, an input without a wire has its one tip on the far end
    let o = c.sheet(SCH).get(sid(&r)).unwrap().clone();
    let look = tr_render::port::look(&o, (false, false));
    assert_eq!(look.tips, (false, true));
    let xs: Vec<i64> = look.outline.iter().map(|p| p.x).collect();
    let len = xs.iter().max().unwrap() - xs.iter().min().unwrap();
    assert_eq!(len, tr_model::units::mil(1200.0));
    let both = tr_render::port::look(c.sheet(SCH).get(sid(&b)).unwrap(), (false, false));
    assert_eq!(both.tips, (true, true));

    // refused by the tool schema: a type the dialog does not have, a width outside 100..10000 mil
    for bad in [
        json!({"io_type": "sideways"}),
        json!({"io_type": 2}),
        json!({"width": 50}),
        json!({"width": 20000}),
    ] {
        let mut a = json!({"document": SCH, "at": {"x": 600, "y": 300}, "name": "BAD"});
        a.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        let line = json!({"jsonrpc": "2.0", "id": 99, "method": "tools/call",
            "params": {"name": "place_port", "arguments": a}});
        let resp = c.server.handle(&mut c.app, &line.to_string()).unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(v["error"]["code"], -32602, "{bad}: {v}");
    }
    assert!(c.sheet(SCH).objects.iter().all(|o| o.name != "BAD"));

    // File › Save: the record carries IOType=2 first and Width=120 without AutoSize; reopened it reads back
    c.ok("save", json!({"document": SCH}));
    let file = c.app.project.as_ref().unwrap().dir.join(SCH);
    let bytes = std::fs::read(&file).unwrap();
    let rec = bytes
        .split(|b| *b == 0)
        .map(String::from_utf8_lossy)
        .find(|r| r.contains("|RECORD=18|") && r.contains("|Name=RX_IN|"))
        .expect("the saved port RX_IN")
        .to_string()
        + "|";
    assert!(
        rec.contains("|RECORD=18|OwnerPartId=-1|IOType=2|Alignment=1|Width=120|"),
        "{rec}"
    );
    assert!(!rec.contains("AutoSize"), "{rec}");
    let back = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    let port = back
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Port && o.name == "RX_IN")
        .expect("RX_IN after reopening");
    assert_eq!(port.props.get_i64("IOType"), Some(2));
    assert_eq!(port.radius, tr_model::units::mil(1200.0));
}

/// QUEUE Q-355: number_sheets passes a locked parameter by and names it; `set` on it is refused and changes nothing.
#[test]
fn number_sheets_does_not_change_a_locked_parameter() {
    let mut c = Client::open("number-sheets-lock");
    let r = c.ok("number_sheets", json!({}));
    let doc = r["sheets"][0]["document"].as_str().unwrap().to_string();
    c.ok(
        "number_sheets",
        json!({"set": [{"document": doc, "sheet_number": "SH-07"}]}),
    );
    let ed = c.app.project.as_mut().unwrap().editor(&doc).unwrap();
    let (id, _) = tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, "SheetNumber").unwrap();
    tr_ui::place::set_parameter_locked(ed, id, true).unwrap();
    let rev = ed.revision;
    let e = c.err(
        "number_sheets",
        json!({"set": [{"document": doc, "document_number": "D1", "sheet_number": "3"}]}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(e["message"].as_str().unwrap().contains("locked"), "{e}");
    let ed = c.app.project.as_mut().unwrap().editor(&doc).unwrap();
    assert_eq!(ed.revision, rev);
    // the value it already has is no change; the numbering goes on around it
    let r = c.ok(
        "number_sheets",
        json!({"sheet_numbers": "depth_first", "set": [{"document": doc, "sheet_number": "SH-07"}]}),
    );
    assert_eq!(r["sheets"][0]["sheet_number"], "SH-07", "{r}");
    assert_eq!(
        r["changed"].as_u64().unwrap() as usize,
        r["sheets"].as_array().unwrap().len() - 1
    );
    let m = r["message"].as_str().unwrap();
    assert!(m.contains("locked, not changed: SheetNumber of "), "{m}");
}
