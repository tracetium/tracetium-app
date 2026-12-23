//! Phase 24 tools (spec R3 §11): bus, bus entry, text string, text frame and sheet symbol on a sheet. Each tool
//! gives the object the canvas handler's own entry point builds (tr-ui place.rs), as one undo step with the menu
//! command's label; what is placed is saved and read back.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::{SchId, SchKind, SchObject};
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

#[test]
fn bus_entry_text_and_frame_are_the_objects_the_placement_tools_make() {
    let mut c = Client::open("objects");
    c.ok("get_sheet", json!({"document": SCH}));
    let before = c.live(SCH);
    let bus_width = c.app.sheet_defaults.bus_width;

    let bus = c.ok(
        "place_bus",
        json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": 300, "y": 700}, {"x": 600, "y": 700}]}),
    );
    assert_eq!(bus["undo"], "Place Bus");
    assert_eq!(bus["object"]["kind"], "Bus");
    assert_eq!(bus["object"]["points"].as_array().unwrap().len(), 3);
    let entry = c.ok(
        "place_bus_entry",
        json!({"document": SCH, "at": {"x": 300, "y": 400}, "orientation": 270}),
    );
    assert_eq!(entry["undo"], "Place Bus Entry");
    assert_eq!(entry["object"]["kind"], "BusEntry");
    assert_eq!(entry["object"]["corner"], json!([400.0, 300.0]));
    let default_entry = c.ok(
        "place_bus_entry",
        json!({"document": SCH, "at": {"x": 300, "y": 500}}),
    );
    assert_eq!(default_entry["object"]["corner"], json!([400.0, 600.0]));
    let text = c.ok(
        "place_text",
        json!({"document": SCH, "at": {"x": 700, "y": 300}, "text": "Address bus\nA0 - A7"}),
    );
    assert_eq!(text["undo"], "Place Text String");
    assert_eq!(text["object"]["kind"], "Label");
    assert_eq!(text["object"]["text"], "Address busA0 - A7");
    let frame = c.ok(
        "place_text_frame",
        json!({"document": SCH, "from": {"x": 1200, "y": 300}, "to": {"x": 700, "y": 600},
            "text": "Notes\n1. first\n2. second", "filled": true}),
    );
    assert_eq!(frame["undo"], "Place Text Frame");
    assert_eq!(frame["object"]["kind"], "TextFrame");
    assert_eq!(frame["object"]["text"], "Notes~11. first~12. second");
    // Location = lower-left, Corner = upper-right, whichever corners were given
    assert_eq!(frame["object"]["at"], json!([700.0, 300.0]));
    assert_eq!(frame["object"]["corner"], json!([1200.0, 600.0]));
    assert_eq!(c.live(SCH), before + 5);

    // the same records as the functions the canvas handler calls on the click (unique ids aside)
    let p = Point::mil;
    let s = c.sheet(SCH);
    let mut want_bus =
        tr_io_refeda::schdoc::new::bus(&[p(300.0, 300.0), p(300.0, 700.0), p(600.0, 700.0)]);
    if want_bus.line_width != bus_width.min(3) {
        want_bus.line_width = bus_width.min(3);
        want_bus.touch();
    }
    let got = s.get(sid(&bus)).unwrap();
    assert_eq!(got.kind, SchKind::Bus);
    assert_eq!(
        (got.line_width, &got.points),
        (want_bus.line_width, &want_bus.points)
    );
    assert_eq!(
        record(s.get(sid(&entry)).unwrap()),
        record(&tr_io_refeda::schdoc::new::bus_entry(
            p(300.0, 400.0),
            p(300.0, 400.0) + tr_ui::bus_entry_dir(3)
        ))
    );
    assert_eq!(
        record(s.get(sid(&text)).unwrap()),
        record(&tr_ui::place::text_string_object(p(700.0, 300.0), "Address busA0 - A7").0)
    );
    assert_eq!(
        record(s.get(sid(&frame)).unwrap()),
        record(&tr_io_refeda::schdoc::new::text_frame(
            p(700.0, 300.0),
            p(1200.0, 600.0),
            "Notes~11. first~12. second"
        ))
    );

    // set_text edits both kinds of text afterwards (the in-place edit of the window)
    c.ok(
        "set_text",
        json!({"document": SCH, "id": frame["id"], "text": "Notes\nchanged"}),
    );
    assert_eq!(
        c.sheet(SCH).get(sid(&frame)).unwrap().text,
        "Notes~1changed"
    );
    c.ok("undo", json!({"document": SCH}));

    // refused, and nothing changes
    for (tool, args, code) in [
        (
            "place_bus",
            json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": 300, "y": 300}]}),
            "invalid",
        ),
        (
            "place_bus",
            json!({"document": SCH, "points": [{"x": 300, "y": 300}, {"x": -5, "y": 300}]}),
            "invalid",
        ),
        (
            "place_bus_entry",
            json!({"document": SCH, "at": {"x": 0, "y": 400}, "orientation": 90}),
            "invalid",
        ),
        (
            "place_text",
            json!({"document": SCH, "at": {"x": 700, "y": 300}, "text": "a|b"}),
            "invalid",
        ),
        (
            "place_text",
            json!({"document": SCH, "at": {"x": 700, "y": 300}, "text": "  "}),
            "invalid",
        ),
        (
            "place_text_frame",
            json!({"document": SCH, "from": {"x": 700, "y": 300}, "to": {"x": 700, "y": 600}, "text": "x"}),
            "invalid",
        ),
        (
            "place_text_frame",
            json!({"document": SCH, "from": {"x": 700, "y": 300}, "to": {"x": 900, "y": 600}, "text": "a|b"}),
            "invalid",
        ),
        (
            "place_text",
            json!({"document": PCB, "at": {"x": 1, "y": 1}, "text": "x"}),
            "wrong_document_kind",
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], code, "{tool}: {e}");
    }
    assert_eq!(c.live(SCH), before + 5);

    // five calls = five undo steps, redo brings them back
    for _ in 0..5 {
        c.ok("undo", json!({"document": SCH}));
    }
    assert_eq!(c.live(SCH), before);
    for _ in 0..5 {
        c.ok("redo", json!({"document": SCH}));
    }
    assert_eq!(c.live(SCH), before + 5);

    // saved and read back: the same five objects
    c.ok("save", json!({"document": SCH}));
    let prj = c.prj.clone();
    let mut again = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
        prj: prj.clone(),
    };
    again.ok("open_project", json!({"path": prj.display().to_string()}));
    let all = again.ok("get_sheet", json!({"document": SCH, "limit": 1000}));
    let objects = all["objects"].as_array().unwrap();
    let count = |kind: &str| objects.iter().filter(|o| o["kind"] == kind).count();
    let s0 = c.sheet(SCH);
    let s1 = again.sheet(SCH);
    for k in [
        SchKind::Bus,
        SchKind::BusEntry,
        SchKind::TextFrame,
        SchKind::Label,
    ] {
        assert_eq!(s0.of_kind(k).count(), s1.of_kind(k).count(), "{k:?}");
    }
    assert!(count("Bus") >= 1 && count("BusEntry") >= 2 && count("TextFrame") >= 1);
    assert!(objects
        .iter()
        .any(|o| o["kind"] == "TextFrame" && o["text"] == "Notes~11. first~12. second"));
    assert!(objects
        .iter()
        .any(|o| o["kind"] == "Label" && o["text"] == "Address busA0 - A7"));
    assert!(objects.iter().any(|o| o["kind"] == "BusEntry"
        && o["at"] == json!([300.0, 400.0])
        && o["corner"] == json!([400.0, 300.0])));
}

#[test]
fn a_sheet_symbol_is_the_object_the_two_corner_clicks_make() {
    let mut c = Client::open("symbol");
    c.ok("get_sheet", json!({"document": SCH}));
    let before = c.live(SCH);
    let nets_before = c.ok("list_nets", json!({"source": "schematic"}));

    let sym = c.ok(
        "place_sheet_symbol",
        json!({"document": SCH, "from": {"x": 1500, "y": 300}, "to": {"x": 1000, "y": 800}, "name": "Power"}),
    );
    assert_eq!(sym["undo"], "Place Sheet Symbol");
    assert_eq!(sym["object"]["kind"], "SheetSymbol");
    assert_eq!(sym["object"]["sheet_name"], "Power");
    assert_eq!(sym["object"]["file_name"], "Power.SchDoc");
    assert_eq!(sym["file_name"], "Power.SchDoc");
    assert_eq!(sym["child_in_project"], false);
    // Location = the top-left corner
    assert_eq!(sym["object"]["at"], json!([1000.0, 800.0]));

    // the same three records as the canvas handler's entry point (symbol, sheet name, file name)
    let p = Point::mil;
    let want = tr_io_refeda::schdoc::new::sheet_symbol(
        p(1000.0, 800.0),
        tr_model::units::mil(500.0),
        tr_model::units::mil(500.0),
        "Power",
        "Power.SchDoc",
    );
    let s = c.sheet(SCH);
    let got = s.get(sid(&sym)).unwrap();
    assert_eq!(record(got), record(&want[0]));
    let kids: Vec<&SchObject> = s.children(got.id).collect();
    assert_eq!(kids.len(), 2);
    for (k, w) in kids.iter().zip(&want[1..]) {
        assert_eq!((k.kind, &k.text, k.location), (w.kind, &w.text, w.location));
    }
    // symbol + name + file name: one call, one undo step
    assert_eq!(c.live(SCH), before + 3);

    // a file name of the caller's choice; one that is a document of the project is recognised
    let other = c.ok(
        "place_sheet_symbol",
        json!({"document": SCH, "from": {"x": 1600, "y": 300}, "to": {"x": 2000, "y": 800}, "name": "IO",
            "file_name": "top.schdoc"}),
    );
    assert_eq!(other["child_in_project"], true);
    assert_eq!(other["object"]["file_name"], "top.schdoc");
    c.ok("undo", json!({"document": SCH}));

    // the child sheet made the way the answer says: a new sheet saved under the symbol's file name
    let child = c.ok("add_document", json!({"kind": "schematic"}));
    c.ok(
        "save",
        json!({"document": child["document"], "file_name": "Power.SchDoc"}),
    );
    let twin = c.ok(
        "place_sheet_symbol",
        json!({"document": SCH, "from": {"x": 1600, "y": 300}, "to": {"x": 2000, "y": 800}, "name": "Power2",
            "file_name": "POWER.SCHDOC"}),
    );
    assert_eq!(twin["child_in_project"], true);
    c.ok("undo", json!({"document": SCH}));

    // the symbol has no entries: the nets of the sheet are what they were
    let nets_after = c.ok("list_nets", json!({"source": "schematic"}));
    assert_eq!(nets_before["total"], nets_after["total"]);

    for (args, why) in [
        (
            json!({"document": SCH, "from": {"x": 1000, "y": 300}, "to": {"x": 1000, "y": 800}, "name": "X"}),
            "no area",
        ),
        (
            json!({"document": SCH, "from": {"x": 1000, "y": 300}, "to": {"x": 1500, "y": 800}, "name": "A|B"}),
            "name",
        ),
        (
            json!({"document": SCH, "from": {"x": 1000, "y": 300}, "to": {"x": 1500, "y": 800}, "name": "X",
                "file_name": "../X.SchDoc"}),
            "path",
        ),
        (
            json!({"document": SCH, "from": {"x": 1000, "y": 300}, "to": {"x": 1500, "y": 800}, "name": "X",
                "file_name": "C:\\X.SchDoc"}),
            "path",
        ),
        (
            json!({"document": SCH, "from": {"x": -1, "y": 300}, "to": {"x": 1500, "y": 800}, "name": "X"}),
            "outside",
        ),
    ] {
        let e = c.err("place_sheet_symbol", args);
        assert_eq!(e["code"], "invalid", "{why}: {e}");
    }
    assert_eq!(c.live(SCH), before + 3);

    // saved and read back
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
        json!({"document": SCH, "kinds": ["SheetSymbol"], "limit": 1000}),
    );
    assert!(all["objects"].as_array().unwrap().iter().any(|o| {
        o["sheet_name"] == "Power"
            && o["file_name"] == "Power.SchDoc"
            && o["at"] == json!([1000.0, 800.0])
    }));

    c.ok("undo", json!({"document": SCH}));
    assert_eq!(c.live(SCH), before);
}

#[test]
fn the_structure_tools_wait_for_the_user_too() {
    let mut c = Client::open("busy");
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "place_bus",
            json!({"document": SCH, "points": [{"x": 1, "y": 1}, {"x": 2, "y": 1}]}),
        ),
        (
            "place_bus_entry",
            json!({"document": SCH, "at": {"x": 1, "y": 1}}),
        ),
        (
            "place_text",
            json!({"document": SCH, "at": {"x": 1, "y": 1}, "text": "x"}),
        ),
        (
            "place_text_frame",
            json!({"document": SCH, "from": {"x": 1, "y": 1}, "to": {"x": 9, "y": 9}, "text": "x"}),
        ),
        (
            "place_sheet_symbol",
            json!({"document": SCH, "from": {"x": 1, "y": 1}, "to": {"x": 9, "y": 9}, "name": "x"}),
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
}

/// Q-376: set_text_frame = the Properties of a text frame (Border, Border Colour / Width, Fill, Fill Colour, Text
/// Colour, Alignment, Word Wrap, Clip to Area) – one undo step for all frames, listed by get_sheet, saved, read back.
#[test]
fn set_text_frame_changes_the_border_colour_and_the_other_frame_properties() {
    let mut c = Client::open("frame-style");
    let f1 = c.ok(
        "place_text_frame",
        json!({"document": SCH, "from": {"x": 700, "y": 300}, "to": {"x": 1500, "y": 900}, "text": "one"}),
    );
    let f2 = c.ok(
        "place_text_frame",
        json!({"document": SCH, "from": {"x": 1700, "y": 300}, "to": {"x": 2500, "y": 900}, "text": "two"}),
    );
    // a frame placed by the assistant: no border, black border colour, NOT filled (it hides nothing under it),
    // white fill colour, left aligned, wrapped and clipped
    let o = &f1["object"];
    assert_eq!(
        (
            &o["border"],
            &o["border_color"],
            &o["filled"],
            &o["fill_color"],
            &o["alignment"]
        ),
        (
            &json!(false),
            &json!("#000000"),
            &json!(false),
            &json!("#FFFFFF"),
            &json!("left")
        ),
        "{o}"
    );
    let ids = json!([f1["id"].clone(), f2["id"].clone()]);
    let depth = |c: &mut Client| {
        c.app
            .project
            .as_mut()
            .unwrap()
            .editor(SCH)
            .unwrap()
            .undo_depth()
    };
    let d0 = depth(&mut c);

    // a border colour alone turns the border on; #RRGGBB is stored BGR
    let r = c.ok(
        "set_text_frame",
        json!({"document": SCH, "ids": ids, "border_color": "#336699"}),
    );
    assert_eq!(
        (r["changed"].clone(), r["undo"].clone()),
        (json!(true), json!("Change Text Frame")),
        "{r}"
    );
    assert_eq!(depth(&mut c), d0 + 1, "one undo step for both frames");
    for id in [sid(&f1), sid(&f2)] {
        let o = c.sheet(SCH).get(id).unwrap();
        assert_eq!(o.color, 0x99_66_33);
        assert_eq!(o.props.get_i64("Color"), Some(0x99_66_33));
        assert!(o.props.flag("ShowBorder"));
    }
    assert!(r["objects"]
        .as_array()
        .unwrap()
        .iter()
        .all(|o| o["border"] == true && o["border_color"] == "#336699"));

    // the other rows; border false keeps the colour
    let r = c.ok(
        "set_text_frame",
        json!({"document": SCH, "ids": [f1["id"].clone()], "border": false, "border_width": "medium",
            "filled": false, "fill_color": "#00FF00", "text_color": "FF0000", "alignment": "right",
            "word_wrap": false, "clip_to_area": false}),
    );
    let o = &r["objects"][0];
    assert_eq!(
        (
            &o["border"],
            &o["border_color"],
            &o["border_width"],
            &o["filled"],
            &o["fill_color"],
            &o["text_color"],
            &o["alignment"],
            &o["word_wrap"],
            &o["clip_to_area"]
        ),
        (
            &json!(false),
            &json!("#336699"),
            &json!("medium"),
            &json!(false),
            &json!("#00FF00"),
            &json!("#FF0000"),
            &json!("right"),
            &json!(false),
            &json!(false)
        ),
        "{r}"
    );
    let x = c.sheet(SCH).get(sid(&f1)).unwrap();
    assert!(!x.solid && x.line_width == 2 && x.area_color == 0x00_FF_00);
    assert_eq!(x.props.get_i64("TextColor"), Some(0x00_00_FF));

    // the same values again: nothing changes, no undo step
    let d1 = depth(&mut c);
    let r = c.ok(
        "set_text_frame",
        json!({"document": SCH, "ids": [f1["id"].clone()], "alignment": "right"}),
    );
    assert_eq!(
        (r["changed"].clone(), r["undo"].clone()),
        (json!(false), Value::Null),
        "{r}"
    );
    assert_eq!(depth(&mut c), d1);

    // refused: no property, a bad colour, an object that is not a text frame
    let wire = c
        .sheet(SCH)
        .of_kind(SchKind::Wire)
        .next()
        .map(|o| o.id.0)
        .unwrap();
    for (args, code) in [
        (
            json!({"document": SCH, "ids": [f1["id"].clone()]}),
            "invalid",
        ),
        (
            json!({"document": SCH, "ids": [f1["id"].clone()], "border_color": "red"}),
            "invalid",
        ),
        (
            json!({"document": SCH, "ids": [wire], "border_color": "#FF0000"}),
            "invalid",
        ),
        (
            json!({"document": PCB, "ids": [1], "border_color": "#FF0000"}),
            "wrong_document_kind",
        ),
    ] {
        let e = c.err("set_text_frame", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    // a list with one good id and one that is no id (review PR-tracetium-80-r2-1): refused as a whole, the good
    // frame untouched, no undo step
    let d3 = depth(&mut c);
    for bad in [json!(8.0), json!(1e30), json!(4_294_967_296_u64)] {
        let args =
            json!({"document": SCH, "ids": [f2["id"].clone(), bad], "border_color": "#00FF00"});
        let e = c.err("set_text_frame", args.clone());
        assert_eq!(e["code"], "invalid", "{args}: {e}");
    }
    let e = c.err(
        "set_text_frame",
        json!({"document": SCH, "ids": [f2["id"].clone(), 999_999], "border_color": "#00FF00"}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(depth(&mut c), d3);
    assert_eq!(c.sheet(SCH).get(sid(&f2)).unwrap().color, 0x99_66_33);
    let x = c.sheet(SCH).get(sid(&f1)).unwrap();
    assert_eq!(x.color, 0x99_66_33, "a refused call changes nothing");

    // undo takes the second change back, then the border colour
    c.ok("undo", json!({"document": SCH}));
    let x = c.sheet(SCH).get(sid(&f1)).unwrap();
    assert!(!x.solid && x.line_width == 0 && x.props.flag("ShowBorder") && x.color == 0x99_66_33);
    c.ok("undo", json!({"document": SCH}));
    let x = c.sheet(SCH).get(sid(&f1)).unwrap();
    assert!(!x.props.flag("ShowBorder") && x.color == 0);
    // both changes back: what is saved below holds every property the second call set
    c.ok("redo", json!({"document": SCH}));
    c.ok("redo", json!({"document": SCH}));
    let x = c.sheet(SCH).get(sid(&f1)).unwrap();
    assert!(!x.solid && x.line_width == 2 && x.props.get_i64("TextColor") == Some(0x00_00_FF));

    // the Properties given to place_text_frame: one undo step, the frame placed as asked
    let d2 = depth(&mut c);
    let f3 = c.ok(
        "place_text_frame",
        json!({"document": SCH, "from": {"x": 700, "y": 1100}, "to": {"x": 1500, "y": 1500}, "text": "three",
            "border_color": "#FF0000", "filled": true, "fill_color": "#FFFFCC", "alignment": "center"}),
    );
    assert_eq!(depth(&mut c), d2 + 1);
    let o = &f3["object"];
    assert_eq!(
        (
            &f3["undo"],
            &o["border"],
            &o["border_color"],
            &o["filled"],
            &o["fill_color"],
            &o["alignment"]
        ),
        (
            &json!("Place Text Frame"),
            &json!(true),
            &json!("#FF0000"),
            &json!(true),
            &json!("#FFFFCC"),
            &json!("center")
        ),
        "{f3}"
    );
    let x = c.sheet(SCH).get(sid(&f3)).unwrap();
    assert!(
        x.solid
            && x.color == 0x00_00_FF
            && x.area_color == 0xCC_FF_FF
            && x.props.get("Alignment").is_none()
    );

    // black is stored like the reference stores it: no Color / TextColor key (a zero value is left out), and
    // black on a frame that is black already changes nothing
    let r = c.ok(
        "set_text_frame",
        json!({"document": SCH, "ids": [f2["id"].clone()], "text_color": "#000000"}),
    );
    assert_eq!(
        (r["changed"].clone(), r["undo"].clone()),
        (json!(false), Value::Null),
        "{r}"
    );
    assert!(c
        .sheet(SCH)
        .get(sid(&f2))
        .unwrap()
        .props
        .get("TextColor")
        .is_none());
    let r = c.ok(
        "set_text_frame",
        json!({"document": SCH, "ids": [f3["id"].clone()], "border_color": "#000000"}),
    );
    assert_eq!(r["objects"][0]["border_color"], "#000000", "{r}");
    let x = c.sheet(SCH).get(sid(&f3)).unwrap();
    assert!(x.color == 0 && x.props.get("Color").is_none());
    c.ok("undo", json!({"document": SCH}));
    // a frame with every default of the tool (not filled)
    let f4 = c.ok(
        "place_text_frame",
        json!({"document": SCH, "from": {"x": 1700, "y": 1100}, "to": {"x": 2500, "y": 1500}, "text": "four"}),
    );
    assert_eq!(f4["object"]["filled"], false);

    // saved and read back: every listed property of every frame as it was before saving
    let frames = |c: &mut Client| -> Vec<Value> {
        let got = c.ok(
            "get_sheet",
            json!({"document": SCH, "kinds": ["TextFrame"], "limit": 1000}),
        );
        let mut v: Vec<Value> = got["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| ["one", "two", "three", "four"].contains(&o["text"].as_str().unwrap_or("")))
            .map(|o| {
                let mut o = o.clone();
                o.as_object_mut().unwrap().remove("id");
                o
            })
            .collect();
        v.sort_by_key(|o| o["text"].as_str().unwrap_or("").to_string());
        v
    };
    let before_save = frames(&mut c);
    assert_eq!(before_save.len(), 4);
    c.ok("save", json!({"document": SCH}));
    let prj = c.prj.clone();
    let mut again = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
        prj: prj.clone(),
    };
    again.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(frames(&mut again), before_save);
    let got = again.ok(
        "get_sheet",
        json!({"document": SCH, "kinds": ["TextFrame"], "limit": 1000}),
    );
    let back: Vec<&Value> = got["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["text"] == "one" || o["text"] == "two")
        .collect();
    assert_eq!(back.len(), 2, "{got}");
    assert!(
        got["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["text"] == "three"
                && o["border_color"] == "#FF0000"
                && o["fill_color"] == "#FFFFCC"
                && o["filled"] == true),
        "{got}"
    );
    // one: border switched off again by the second call, colour kept; two: border on
    assert!(
        back.iter()
            .all(|o| o["border_color"] == "#336699" && o["border"] == (o["text"] == "two")),
        "{got}"
    );
}
