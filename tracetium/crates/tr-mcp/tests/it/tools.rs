//! The tool layer without a window: every tool of phase 1 against the synthetic sample project, the error model and
//! the safety limits (spec R3 §8 A, B, E; §5).

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tr_mcp::pump::{Input, Pump};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

// the TR_PERF_SLACK helper of the tr-geom tests (Q-304; tr-mcp does not depend on tr-3d / tr-geom)
use crate::perf;

/// A fresh copy of the sample project in its own folder (tests write into it).
fn sample(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn new() -> Client {
        Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        }
    }
    fn with_sample(name: &str) -> (Client, PathBuf) {
        let prj = sample(name);
        let mut c = Client::new();
        let r = c.tool("open_project", json!({"path": prj.display().to_string()}));
        assert_eq!(r["isError"], false, "{r}");
        (c, prj)
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .expect("a request is answered");
        assert!(!resp.contains('\n'), "one line per message");
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(v["jsonrpc"], "2.0");
        assert_eq!(v["id"], self.id);
        v
    }
    /// `tools/call` → the result object (content, structuredContent, isError).
    fn tool(&mut self, name: &str, args: Value) -> Value {
        let v = self.request("tools/call", json!({"name": name, "arguments": args}));
        assert!(v.get("error").is_none(), "protocol error: {v}");
        let r = v["result"].clone();
        assert!(r["content"][0]["text"].is_string(), "{r}");
        assert!(r["structuredContent"].is_object(), "{r}");
        // Q-359: the summary first, then the structured content again as JSON text
        let c = r["content"].as_array().unwrap();
        assert_eq!(c.len(), 2, "{r}");
        let json: Value = serde_json::from_str(c[1]["text"].as_str().unwrap()).unwrap();
        assert_eq!(json, r["structuredContent"], "{name}");
        r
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
}

#[test]
fn initialize_and_tool_list() {
    let mut c = Client::new();
    let v = c.request(
        "initialize",
        json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}),
    );
    let r = &v["result"];
    assert_eq!(
        r["protocolVersion"], "2025-03-26",
        "the client's revision when the server speaks it"
    );
    assert_eq!(r["serverInfo"]["name"], "tracetium");
    assert_eq!(r["serverInfo"]["version"], tr_ui::VERSION);
    assert!(r["capabilities"]["tools"].is_object());
    assert!(r["instructions"].as_str().unwrap().contains("get_status"));
    // an unknown revision is answered with the newest one this server speaks
    let v = c.request("initialize", json!({"protocolVersion": "1999-01-01"}));
    assert_eq!(
        v["result"]["protocolVersion"],
        tr_mcp::proto::PROTOCOL_VERSIONS[0]
    );
    // notifications are never answered
    let n = json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string();
    assert_eq!(c.server.handle(&mut c.app, &n), None);
    assert_eq!(c.request("ping", Value::Null)["result"], json!({}));

    let v = c.request("tools/list", json!({}));
    let tools = v["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for want in [
        "get_status",
        "open_project",
        "open_document",
        "get_sheet",
        "get_board",
        "list_parts",
        "list_nets",
        "export_design",
        "get_mcad_snapshot",
        "get_rules",
        "get_messages",
        "validate",
        "save",
        "undo",
        "redo",
        "place_port",
        "place_junction",
        "place_no_erc",
        "place_directive",
        "place_compile_mask",
        "set_compile_mask",
        "move_objects",
        "delete_objects",
        "set_parameter",
        "set_text",
        "select",
        "place_via",
        "place_track",
        "place_pad",
        "place_dimension",
        "move_component",
        "route_track",
        "set_rule",
        "set_grid",
        "set_board_shape",
        "place_polygon_pour",
        "repour",
        "get_project_options",
        "set_project_options",
        "update_pcb",
        "place_bus",
        "place_bus_entry",
        "place_text",
        "place_text_frame",
        "fill_title_block",
        "place_sheet_symbol",
        "list_footprints",
        "set_footprint",
        "set_footprint_model",
        "update_footprints",
        "import_library_items",
        "add_existing_document",
        "add_rule",
        "delete_rule",
        "place_string",
        "place_arc",
        "place_fill",
        "place_region",
    ] {
        assert!(names.contains(&want), "{want} missing in {names:?}");
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
        assert_eq!(t["outputSchema"]["type"], "object");
        assert!(t["annotations"]["readOnlyHint"].is_boolean());
    }
    let v = c.request("resources/list", json!({}));
    assert_eq!(v["error"]["code"], tr_mcp::proto::METHOD_NOT_FOUND);
}

#[test]
fn read_tools_return_what_the_model_holds() {
    let (mut c, prj) = Client::with_sample("read");
    let st = c.ok("get_status", json!({}));
    assert_eq!(st["project"]["name"], "Demo");
    assert_eq!(st["waiting_for_user"], Value::Null);
    let docs = st["documents"].as_array().unwrap();
    let p = c.app.project.as_ref().unwrap();
    assert_eq!(docs.len(), p.project.documents.len());
    assert!(docs
        .iter()
        .all(|d| d["modified"] == false && d["saved_once"] == true));
    assert_eq!(
        PathBuf::from(st["project"]["folder"].as_str().unwrap()),
        prj.parent().unwrap()
    );

    // sheets: the same top-level objects as the editor's model, by file name in any case
    for doc in ["Top.SchDoc", "child.schdoc"] {
        let s = c.ok("get_sheet", json!({"document": doc}));
        let key = s["document"].as_str().unwrap().to_string();
        let p = c.app.project.as_ref().unwrap();
        let sheet = &p.sheets[&key].as_ref().unwrap().sheet;
        let top = sheet
            .live()
            .filter(|o| o.owner.is_none() && o.kind != tr_model::sch::SchKind::Sheet)
            .count();
        assert_eq!(s["total"], top, "{doc}");
        assert_eq!(s["objects"].as_array().unwrap().len(), top);
        assert_eq!(s["sheet"]["units"], "mil");
    }
    let wires = c.ok(
        "get_sheet",
        json!({"document": "Top.SchDoc", "kinds": ["wire"]}),
    );
    assert!(wires["total"].as_u64().unwrap() >= 1);
    for w in wires["objects"].as_array().unwrap() {
        assert_eq!(w["kind"], "Wire");
        assert!(w["points"].as_array().unwrap().len() >= 2);
    }
    let one = c.ok(
        "get_sheet",
        json!({"document": "Top.SchDoc", "offset": 1, "limit": 1}),
    );
    assert_eq!(one["objects"].as_array().unwrap().len(), 1);

    // parts: the part of the sample with its pins at their connection points
    let parts = c.ok("list_parts", json!({}));
    assert_eq!(parts["total"], 1);
    let part = &parts["parts"][0];
    assert_eq!(part["designator"], "R1");
    let child = c.ok(
        "get_sheet",
        json!({"document": part["document"], "kinds": ["Component"]}),
    );
    let comp = &child["objects"][0];
    assert_eq!(comp["id"], part["id"]);
    assert_eq!(comp["designator"], "R1");
    assert_eq!(comp["pins"].as_array().unwrap().len(), 2);

    // nets: exactly the compiled netlist Validate uses
    let nets = c.ok("list_nets", json!({}));
    let (nl, errs) = c.app.project.as_mut().unwrap().compiled_netlist();
    assert!(errs.is_empty());
    assert_eq!(nets["total"], nl.nets.len());
    for (got, want) in nets["nets"].as_array().unwrap().iter().zip(&nl.nets) {
        assert_eq!(got["name"], want.name);
        assert_eq!(got["pins"].as_array().unwrap().len(), want.pins.len());
    }
    let v = c.ok("validate", json!({}));
    assert!(v["summary"]
        .as_str()
        .unwrap()
        .contains(&format!("{} nets", nl.nets.len())));
    assert_eq!(v["errors"], 0);
    let m = c.ok("get_messages", json!({}));
    assert_eq!(m["total"], c.app.messages.len());
    assert_eq!(m["messages"][0]["text"], c.app.messages[0]);

    // board: counts, lists and rules equal the board model
    let b = c.ok("get_board", json!({"document": "Demo.PcbDoc"}));
    let p = c.app.project.as_ref().unwrap();
    let board = p.boards["Demo.PcbDoc"]
        .as_ref()
        .ok()
        .unwrap()
        .board()
        .clone();
    let counts = &b["summary"]["counts"];
    assert_eq!(counts["components"], board.components().len());
    assert_eq!(counts["tracks"], board.tracks().len());
    assert_eq!(counts["nets"], board.nets().len());
    assert_eq!(b["summary"]["copper_layers"], board.copper_count());
    for (part, n) in [
        ("components", board.components().len()),
        ("nets", board.nets().len()),
        ("tracks", board.tracks().len()),
        ("vias", board.vias().len()),
        ("pads", board.pads().len()),
        ("polygons", board.polygons().len()),
        ("texts", board.texts().len()),
    ] {
        let l = c.ok(
            "get_board",
            json!({"document": "Demo.PcbDoc", "part": part}),
        );
        assert_eq!(l["total"], n, "{part}");
        assert_eq!(l["items"].as_array().unwrap().len(), n.min(200), "{part}");
    }
    let comps = c.ok(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "components"}),
    );
    let r1 = comps["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["designator"] == "R1")
        .unwrap();
    let model = board.component_by_designator("R1").unwrap();
    assert_eq!(r1["footprint"], model.footprint);
    assert_eq!(r1["at"][0], tr_model::units::to_mm(model.position.x));
    assert_eq!(
        r1["pads"].as_array().unwrap().len(),
        board.pads_of(model.id).count()
    );
    let bn = c.ok("list_nets", json!({"source": "board"}));
    assert_eq!(bn["total"], board.nets().len());
    let rules = c.ok("get_rules", json!({"document": "Demo.PcbDoc"}));
    assert_eq!(rules["total"], board.rules().len());
    let first = board.rules().iter().next().unwrap();
    assert_eq!(rules["rules"][0]["name"], first.name);
    assert_eq!(rules["rules"][0]["value"], tr_ui::rule_value(&first.kind));

    // reading changed nothing
    assert!(c.app.dirty_documents().is_empty());
}

#[test]
fn errors_are_answered_and_change_nothing() {
    let mut c = Client::new();
    assert_eq!(
        c.err("get_sheet", json!({"document": "Top.SchDoc"}))["code"],
        "no_project"
    );
    assert_eq!(c.err("validate", json!({}))["code"], "no_project");
    assert_eq!(c.err("save", json!({}))["code"], "no_project");
    let e = c.err("open_project", json!({"path": "/no/such/folder/X.PrjPcb"}));
    assert_eq!(e["code"], "failed");
    assert!(c.app.project.is_none());

    let (mut c, _) = Client::with_sample("errors");
    let e = c.err("get_sheet", json!({"document": "Nope.SchDoc"}));
    assert_eq!(e["code"], "unknown_document");
    assert!(e["hint"].as_str().unwrap().contains("Top.SchDoc"));
    assert_eq!(
        c.err("get_sheet", json!({"document": "Demo.PcbDoc"}))["code"],
        "wrong_document_kind"
    );
    assert_eq!(
        c.err("get_rules", json!({"document": "Top.SchDoc"}))["code"],
        "wrong_document_kind"
    );
    assert_eq!(
        c.err("undo", json!({"document": "Top.SchDoc"}))["code"],
        "not_found"
    );
    assert_eq!(
        c.err("redo", json!({"document": "Demo.PcbDoc"}))["code"],
        "not_found"
    );

    // protocol errors: unknown tool, arguments that do not match the schema (the field is named)
    let v = c.request(
        "tools/call",
        json!({"name": "format_disk", "arguments": {}}),
    );
    assert_eq!(v["error"]["code"], tr_mcp::proto::INVALID_PARAMS);
    let v = c.request(
        "tools/call",
        json!({"name": "get_sheet", "arguments": {"doc": "Top.SchDoc"}}),
    );
    assert_eq!(v["error"]["code"], tr_mcp::proto::INVALID_PARAMS);
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("document is missing"));
    let v = c.request(
        "tools/call",
        json!({"name": "get_sheet", "arguments": {"document": "Top.SchDoc", "limit": 100000}}),
    );
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("limit must be at most 1000"));
    let v = c.request("tools/call", json!({"arguments": {}}));
    assert_eq!(v["error"]["code"], tr_mcp::proto::INVALID_PARAMS);
    // a malformed line: answered, the next request still works
    let resp = c.server.handle(&mut c.app, "{this is not json").unwrap();
    let v: Value = serde_json::from_str(&resp).unwrap();
    assert_eq!(v["error"]["code"], tr_mcp::proto::PARSE_ERROR);
    assert_eq!(c.ok("get_status", json!({}))["project"]["name"], "Demo");
    assert!(c.app.dirty_documents().is_empty());
}

/// The edit a click of Place › Net Label makes (same constructor, same command, same label).
fn place_label(c: &mut Client, doc: &str, name: &str) {
    let p = c.app.project.as_mut().unwrap();
    p.load(doc).unwrap();
    let o = tr_io_refeda::schdoc::new::net_label(tr_model::units::Point::mil(4200.0, 4500.0), name);
    p.editor(doc).unwrap().add(o, "Place Net Label");
}

#[test]
fn undo_redo_and_save_work_like_the_menu_commands() {
    let (mut c, prj) = Client::with_sample("undo");
    let before = c.ok(
        "get_sheet",
        json!({"document": "Top.SchDoc", "kinds": ["NetLabel"]}),
    )["total"]
        .as_u64()
        .unwrap();
    place_label(&mut c, "Top.SchDoc", "FROM_TEST");
    let st = c.ok("get_status", json!({}));
    let top = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["document"] == "Top.SchDoc")
        .unwrap()
        .clone();
    assert_eq!(top["modified"], true);
    assert_eq!(top["next_undo"], "Place Net Label");
    let labels = |c: &mut Client| {
        c.ok(
            "get_sheet",
            json!({"document": "Top.SchDoc", "kinds": ["NetLabel"]}),
        )["total"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(labels(&mut c), before + 1);

    let u = c.ok("undo", json!({"document": "top.schdoc"}));
    assert_eq!(u["undone"], "Place Net Label");
    assert_eq!(u["next_redo"], "Place Net Label");
    assert_eq!(labels(&mut c), before);
    let r = c.ok("redo", json!({"document": "Top.SchDoc"}));
    assert_eq!(r["redone"], "Place Net Label");
    assert_eq!(labels(&mut c), before + 1);

    // opening another project is refused while there are unsaved changes – the question belongs to the user
    let other = sample("undo-other");
    let e = c.err("open_project", json!({"path": other.display().to_string()}));
    assert_eq!(e["code"], "busy");
    assert!(
        c.app.close_prompt.is_none(),
        "no question was opened for the user"
    );
    assert_eq!(c.app.project.as_ref().unwrap().file, prj);

    // Save All writes the sheet; a fresh application reads the label back from the file
    let s = c.ok("save", json!({}));
    assert_eq!(s["saved"], json!(["Top.SchDoc"]));
    assert_eq!(s["still_modified"], json!([]));
    assert_eq!(c.ok("save", json!({}))["saved"], json!([]));
    let mut c2 = Client::new();
    c2.ok("open_project", json!({"path": prj.display().to_string()}));
    let l = c2.ok(
        "get_sheet",
        json!({"document": "Top.SchDoc", "kinds": ["NetLabel"]}),
    );
    assert!(l["objects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["text"] == "FROM_TEST"));

    // File › Save of one document
    place_label(&mut c, "Top.SchDoc", "SECOND");
    let e = c.err(
        "save",
        json!({"document": "Top.SchDoc", "file_name": "Other.SchDoc"}),
    );
    assert_eq!(e["code"], "invalid");
    assert_eq!(
        c.ok("save", json!({"document": "Top.SchDoc"}))["saved"],
        json!(["Top.SchDoc"])
    );
    assert!(c.app.dirty_documents().is_empty());
}

#[test]
fn a_new_document_is_saved_only_inside_the_project_folder() {
    let (mut c, prj) = Client::with_sample("firstsave");
    let dir = prj.parent().unwrap().to_path_buf();
    let doc = c
        .app
        .add_new_document(tr_ui::adddoc::NewDocKind::Schematic)
        .unwrap();
    let st = c.ok("get_status", json!({}));
    let d = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["document"] == doc.as_str())
        .unwrap()
        .clone();
    assert_eq!(d["saved_once"], false);
    assert_eq!(d["modified"], true);

    // Save All does not guess a name and opens no window
    let e = c.err("save", json!({}));
    assert_eq!(e["code"], "invalid");
    assert!(c.app.save_as.is_none());

    // a name with a folder part – above the project folder or below it – is refused, nothing is written
    let outside = dir.parent().unwrap().join("Escaped.SchDoc");
    for bad in [
        "../Escaped.SchDoc",
        "..\\Escaped.SchDoc",
        "sub/Inner.SchDoc",
    ] {
        let e = c.err("save", json!({"document": doc, "file_name": bad}));
        assert_eq!(e["code"], "outside_project", "{bad}");
    }
    let abs = outside.display().to_string();
    assert_eq!(
        c.err("save", json!({"document": doc, "file_name": abs}))["code"],
        "outside_project"
    );
    assert!(!outside.exists());
    assert!(c.app.save_as.is_none());

    // an existing file is never overwritten (the Save As window's own rule, passed on word for word)
    let e = c.err("save", json!({"document": doc, "file_name": "Top.SchDoc"}));
    assert_eq!(e["code"], "failed");
    assert!(c.app.save_as.is_none(), "the window does not stay open");

    let s = c.ok(
        "save",
        json!({"document": doc, "file_name": "Power.SchDoc"}),
    );
    assert_eq!(s["saved"], json!(["Power.SchDoc"]));
    assert!(dir.join("Power.SchDoc").is_file());
    assert!(c.app.dirty_documents().is_empty());
    let st = c.ok("get_status", json!({}));
    assert!(st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["document"] == "Power.SchDoc" && d["saved_once"] == true));
}

/// Both tools close the project, so both are refused before anything is done while a window holds changes nobody applied.
/// create_project made the project first and then failed to open it.
#[test]
fn a_window_with_unapplied_changes_refuses_another_project_before_it_is_made() {
    let (mut c, prj) = Client::with_sample("unapplied");
    let folder = prj.parent().unwrap().to_path_buf();
    c.app.mcp_project_roots = vec![folder.clone()];
    c.app.open_sheet_numbering();
    c.app.sheet_numbering.as_mut().unwrap().rows[0].sheet_number = "77".into();
    let place = folder.display().to_string();
    for (tool, args) in [
        ("open_project", json!({"path": prj.display().to_string()})),
        ("create_project", json!({"location": place, "name": "New"})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
        let text = e["message"].as_str().unwrap();
        assert!(text.contains("Sheet Numbering For Project"), "{text}");
    }
    assert!(!folder.join("New").exists());
    assert!(c.app.unapplied_ask.is_none(), "the user is not asked");
}

#[test]
fn tools_that_change_documents_wait_for_the_user() {
    let (mut c, _) = Client::with_sample("busy");
    place_label(&mut c, "Top.SchDoc", "BUSY");
    // the user has the Create Project window open
    c.app.open_new_project();
    for (tool, args) in [
        ("save", json!({})),
        ("undo", json!({"document": "Top.SchDoc"})),
        ("open_project", json!({"path": "x"})),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
        assert!(e["message"].as_str().unwrap().contains("Create Project"));
    }
    // reading still works and says what the application waits for
    let st = c.ok("get_status", json!({}));
    assert!(st["waiting_for_user"]
        .as_str()
        .unwrap()
        .contains("Create Project"));
    assert_eq!(
        c.ok("get_sheet", json!({"document": "Top.SchDoc"}))["document"],
        "Top.SchDoc"
    );
    assert!(
        c.app.new_project.is_some(),
        "the user's window is untouched"
    );
    assert_eq!(c.app.dirty_documents(), ["Top.SchDoc"]);
    c.app.new_project = None;
    // Tools › Annotation › Number Schematic Sheets… open: the user's working copy is not written behind
    c.app.open_sheet_numbering();
    assert!(c.app.sheet_numbering.is_some());
    let e = c.err("annotate", json!({"mode": "quiet"}));
    assert_eq!(e["code"], "busy");
    assert!(
        e["message"].as_str().unwrap().contains("Sheet Numbering"),
        "{e}"
    );
    c.app.sheet_numbering = None;
    // a running placement tool is the user's too
    c.app.tool = Some(tr_ui::Tool::NetLabel);
    assert_eq!(c.err("save", json!({}))["code"], "busy");
    c.app.tool = None;
    assert_eq!(c.ok("save", json!({}))["saved"], json!(["Top.SchDoc"]));
}

#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn timing_the_pump_answers_in_order_a_few_per_frame_and_survives_the_end_of_input() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let mut pump = Pump::new(rx, Box::new(out.clone()));
    let mut app = TracetiumApp::new();
    // an empty queue costs nothing
    let t = std::time::Instant::now();
    for _ in 0..1000 {
        assert_eq!(pump.frame(&mut app), 0);
    }
    // 0.1 ms × `TR_PERF_SLACK` (Q-304): asserted in debug builds too, so it is a timing test
    let limit = perf::slacked(0.1);
    assert!(
        t.elapsed().as_secs_f64() * 1000.0 / 1000.0 < limit,
        "empty frame under {limit:.2} ms"
    );

    let n = tr_mcp::pump::MAX_PER_FRAME + 3;
    for i in 0..n {
        let line = json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "get_status"}});
        tx.send(Input::Line(format!("{line}\n"))).unwrap();
    }
    tx.send(Input::Line("not json\n".into())).unwrap();
    tx.send(Input::Line(
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n".into(),
    ))
    .unwrap();
    assert_eq!(pump.frame(&mut app), tr_mcp::pump::MAX_PER_FRAME);
    assert_eq!(pump.frame(&mut app), 5);
    assert!(!pump.disconnected);
    tx.send(Input::Closed).unwrap();
    assert_eq!(pump.frame(&mut app), 0);
    assert!(pump.disconnected);
    assert_eq!(pump.server.calls, n as u64);
    assert!(pump
        .server
        .last_call
        .as_deref()
        .unwrap()
        .starts_with("get_status – "));

    // stdout: nothing but one JSON object per line, in request order
    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines.len(),
        n + 1,
        "every request and the bad line answered, the notification not"
    );
    for (i, l) in lines.iter().take(n).enumerate() {
        let v: Value = serde_json::from_str(l).unwrap();
        assert_eq!(v["id"], i);
        assert_eq!(v["result"]["isError"], false);
    }
    let v: Value = serde_json::from_str(lines[n]).unwrap();
    assert_eq!(v["error"]["code"], tr_mcp::proto::PARSE_ERROR);
}

#[test]
fn editor_beta_warning_is_returned_once_on_open_document_or_first_write_and_keeps_workspace_warning(
) {
    // 1. open_document on a schematic / PCB returns warning + beta_warning once per project session; OutJob / library do not
    let (mut c, _) = Client::with_sample("beta-open");
    assert!(c.app.messages.is_empty());
    let oj = c.ok("open_document", json!({"document": "Demo.OutJob"}));
    assert!(oj.get("warning").is_none() && oj.get("beta_warning").is_none());
    assert!(c.app.messages.is_empty());
    let sch = c.ok("open_document", json!({"document": "Top.SchDoc"}));
    assert_eq!(sch["warning"], tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(sch["beta_warning"], tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(
        c.app.messages,
        [format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)]
    );
    assert_eq!(
        c.ok("get_status", json!({}))["waiting_for_user"],
        Value::Null
    );
    let pcb = c.ok("open_document", json!({"document": "Demo.PcbDoc"}));
    assert!(pcb.get("warning").is_none() && pcb.get("beta_warning").is_none());
    assert_eq!(c.app.messages.len(), 1);

    // 2. Direct MCP write without open_document emits the beta warning once (S3-3)
    let (mut c2, _) = Client::with_sample("beta-write");
    let _ = c2.ok("get_sheet", json!({"document": "Top.SchDoc"}));
    assert!(!c2.app.project.as_ref().unwrap().editor_beta_warned);
    let placed = c2.ok(
        "place_net_label",
        json!({"document": "Top.SchDoc", "at": {"x": 3500.0, "y": 4500.0}, "name": "BETA"}),
    );
    assert_eq!(placed["warning"], tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(placed["beta_warning"], tr_ui::EDITOR_BETA_WARNING);
    assert!(c2.app.project.as_ref().unwrap().editor_beta_warned);
    let placed2 = c2.ok(
        "place_net_label",
        json!({"document": "Top.SchDoc", "at": {"x": 3600.0, "y": 4500.0}, "name": "BETA2"}),
    );
    assert!(placed2.get("warning").is_none() && placed2.get("beta_warning").is_none());

    // 3. Workspace-linked project whose first MCP write is `save`: both the Workspace warning (`warning`) and the
    // editor beta warning (`beta_warning`) are preserved without overwriting each other (S3-3)
    let prj = sample("beta-ws");
    let text = std::fs::read_to_string(&prj).unwrap().replace(
        "[Design]\r\nVersion=1.0\r\n",
        "[Design]\r\nVersion=1.0\r\nManagedProjectGUID={11111111-2222-4333-8444-555555555555}\r\n",
    );
    std::fs::write(&prj, text).unwrap();
    let mut c3 = Client::new();
    let op = c3.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(op["warning"], tr_ui::wslink::WARNING);
    place_label(&mut c3, "Top.SchDoc", "WS_SAVE");
    assert!(!c3.app.project.as_ref().unwrap().editor_beta_warned);
    let sv = c3.ok("save", json!({"document": "Top.SchDoc"}));
    assert_eq!(sv["warning"], tr_ui::wslink::WARNING);
    assert_eq!(sv["beta_warning"], tr_ui::EDITOR_BETA_WARNING);
    assert!(c3
        .app
        .messages
        .contains(&format!("[Warning] {}", tr_ui::wslink::WARNING)));
    assert!(c3
        .app
        .messages
        .contains(&format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)));
}
