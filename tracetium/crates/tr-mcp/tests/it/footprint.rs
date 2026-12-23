//! Phase 25 tools (spec R3 §11): the footprint of a part through tools – list_footprints (the project's footprint
//! libraries), set_footprint (Properties › Footprint), add_existing_document (Projects › Add Existing to
//! Project…) – and the whole way to the board: update_pcb exchanges the footprint and the board is saved.

use serde_json::{json, Value};
use std::path::PathBuf;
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
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-footprint-{name}-{}", std::process::id()));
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
    fn sheet(&self, doc: &str) -> &tr_model::sch::Sheet {
        match self.app.project.as_ref().unwrap().sheets.get(doc) {
            Some(Ok(ed)) => &ed.sheet,
            _ => panic!("{doc} is not loaded"),
        }
    }
    /// (document, id) of the part with this designator.
    fn part(&mut self, designator: &str) -> (String, u64) {
        let parts = self.ok("list_parts", json!({}));
        let p = parts["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["designator"] == designator)
            .unwrap_or_else(|| panic!("no part {designator} in {parts}"))
            .clone();
        (
            p["document"].as_str().unwrap().to_string(),
            p["id"].as_u64().unwrap(),
        )
    }
    fn footprint_on_board(&self, designator: &str) -> String {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb
                .board()
                .components()
                .iter()
                .find(|c| c.designator == designator)
                .map(|c| c.footprint.clone())
                .unwrap_or_default(),
            _ => panic!("{PCB} is not loaded"),
        }
    }
}

const PCB: &str = "Demo.PcbDoc";

fn names(r: &Value) -> Vec<String> {
    r["footprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_footprint_libraries_of_the_project_are_listed() {
    let mut c = Client::open("list");
    let all = c.ok("list_footprints", json!({}));
    let libs: Vec<&str> = all["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert!(libs.contains(&"Sample.PcbLib"), "{all}");
    assert_eq!(all["unreadable"], json!([]));
    assert_eq!(all["total"].as_u64().unwrap() as usize, names(&all).len());
    let one = c.ok("list_footprints", json!({"library": "sample.pcblib"}));
    assert_eq!(names(&one), ["R0603"]);
    let f = &one["footprints"][0];
    assert_eq!(
        (f["pads"].as_u64(), f["library"].as_str()),
        (Some(2), Some("Sample.PcbLib"))
    );
    // the same footprints as the library document of the window reads
    let p = c.app.project.as_mut().unwrap();
    let want: Vec<String> = p
        .load_fplib("Sample.PcbLib")
        .as_ref()
        .unwrap()
        .iter()
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(names(&one), want);
    // paging, and a library the project does not have
    let page = c.ok("list_footprints", json!({"offset": 1, "limit": 1}));
    assert_eq!(page["total"], all["total"]);
    assert!(names(&page).len() <= 1);
    let e = c.err("list_footprints", json!({"library": "Sample0805.PcbLib"}));
    assert_eq!(e["code"], "unknown_document");
    // a read: no document is modified
    let st = c.ok("get_status", json!({}));
    assert!(st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["modified"] == false));
}

#[test]
fn a_changed_footprint_reaches_the_board_through_update_pcb_and_is_saved() {
    let mut c = Client::open("change");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let (doc, id) = c.part("R1");
    let part = c.ok(
        "get_sheet",
        json!({"document": doc, "kinds": ["Component"]}),
    );
    let shown = part["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(shown["footprint"], "R0603");
    c.ok("get_board", json!({"document": PCB}));
    assert_eq!(c.footprint_on_board("R1"), "R0603");

    // Properties › Footprint: one undo step, the same model object the panel's field writes
    let r = c.ok(
        "set_footprint",
        json!({"document": doc, "id": id, "footprint": " R0805 "}),
    );
    assert_eq!(r["undo"], "Change Footprint");
    assert_eq!(
        (r["before"].as_str(), r["footprint"].as_str()),
        (Some("R0603"), Some("R0805"))
    );
    assert_eq!(r["designator"], "R1");
    assert_eq!(
        r["in_libraries"],
        json!([]),
        "R0805 is in no library of the project yet"
    );
    let sid = SchId(id as u32);
    let (model, name) = tr_ui::place::current_footprint(c.sheet(&doc), sid).unwrap();
    assert_eq!(name, "R0805");
    let m = c.sheet(&doc).get(model).unwrap();
    assert_eq!(m.kind, SchKind::Implementation);
    assert_eq!(m.props.get("ModelName"), Some("R0805"));
    // undo / redo are the window's
    let u = c.ok("undo", json!({"document": doc}));
    assert_eq!(u["undone"], "Change Footprint");
    assert_eq!(
        tr_ui::place::current_footprint(c.sheet(&doc), sid)
            .unwrap()
            .1,
        "R0603"
    );
    c.ok("redo", json!({"document": doc}));

    // refused, nothing changes: the same name again, an empty name, an object that is no part, an unknown id
    for (args, code) in [
        (
            json!({"document": doc, "id": id, "footprint": "R0805"}),
            "invalid",
        ),
        (
            json!({"document": doc, "id": id, "footprint": "  "}),
            "invalid",
        ),
        (
            json!({"document": doc, "id": id, "footprint": "A|B"}),
            "invalid",
        ),
        (
            json!({"document": doc, "id": model.0, "footprint": "X"}),
            "invalid",
        ),
        (
            json!({"document": doc, "id": 999_999, "footprint": "X"}),
            "not_found",
        ),
        (
            json!({"document": PCB, "id": id, "footprint": "X"}),
            "wrong_document_kind",
        ),
    ] {
        let e = c.err("set_footprint", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    assert_eq!(
        tr_ui::place::current_footprint(c.sheet(&doc), sid)
            .unwrap()
            .1,
        "R0805"
    );

    // the footprint is in no library of the project: the transfer's own check says so and nothing changes
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let change: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["object"]
                .as_str()
                .is_some_and(|o| o.contains("R0603 -> R0805"))
        })
        .collect();
    assert_eq!(change.len(), 1, "{dry}");
    assert_ne!(change[0]["check"], "passed", "{dry}");
    assert_eq!(c.footprint_on_board("R1"), "R0603");

    // Projects › Add Existing to Project…: the second library of the sample folder joins the project
    let project_text = || std::fs::read_to_string(&prj).unwrap();
    assert!(!project_text().contains("Sample0805.PcbLib"));
    let added = c.ok(
        "add_existing_document",
        json!({"path": "Sample0805.PcbLib"}),
    );
    assert_eq!(
        (added["document"].as_str(), added["kind"].as_str()),
        (Some("Sample0805.PcbLib"), Some("library"))
    );
    assert!(
        project_text().contains("Sample0805.PcbLib"),
        "written at once"
    );
    let listed = c.ok("list_footprints", json!({"library": "Sample0805.PcbLib"}));
    assert_eq!(names(&listed), ["R0805"]);
    for (path, why) in [
        ("Sample0805.PcbLib", "already in the project"),
        ("Nope.PcbLib", "no such file"),
        ("Demo.PrjPcb", "a project"),
        ("notes.txt", "not a document"),
    ] {
        let e = c.err("add_existing_document", json!({"path": path}));
        assert!(
            e["code"] == "failed" || e["code"] == "invalid",
            "{why}: {e}"
        );
    }
    assert!(
        c.app.add_existing.is_none(),
        "the window does not stay open"
    );

    // now the transfer passes and exchanges the footprint: one undo step on the board
    let run = c.ok("update_pcb", json!({}));
    assert_eq!(run["executed"], true, "{run}");
    assert_eq!(run["undo"], "Update PCB Document");
    assert_eq!(c.footprint_on_board("R1"), "R0805");
    c.ok("save", json!({}));

    // saved and read back: R1 has the new footprint on the sheet and on the board, nothing left to transfer
    let mut again = Client::reopen(&prj);
    let (doc2, id2) = again.part("R1");
    let part = again.ok(
        "get_sheet",
        json!({"document": doc2, "kinds": ["Component"]}),
    );
    assert!(part["objects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["id"] == id2 && o["footprint"] == "R0805"));
    again.ok("get_board", json!({"document": PCB}));
    assert_eq!(again.footprint_on_board("R1"), "R0805");
    let sync = again.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(sync["differences"], 0, "{sync}");
    // and set_footprint now names the library that holds the footprint
    let back = again.ok(
        "set_footprint",
        json!({"document": doc2, "id": id2, "footprint": "R0603"}),
    );
    assert_eq!(back["in_libraries"].as_array().unwrap()[0], "Sample.PcbLib");
}

#[test]
fn a_part_without_a_pcb_model_is_refused_like_the_panel_shows_no_field() {
    let mut c = Client::open("nomodel");
    // DUAL of the sample's second library has no PCB model; RES of the first one has
    let dual = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "DUAL", "library": "Dual.SchLib", "at": {"x": 3000, "y": 3000}}),
    );
    let id = dual["id"].as_u64().unwrap();
    assert!(tr_ui::place::current_footprint(c.sheet("Top.SchDoc"), SchId(id as u32)).is_none());
    let shown = c.ok(
        "get_sheet",
        json!({"document": "Top.SchDoc", "kinds": ["Component"]}),
    );
    assert!(shown["objects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["id"] == id && o["footprint"].is_null()));
    let r = c.tool(
        "set_footprint",
        json!({"document": "Top.SchDoc", "id": id, "footprint": "R0805"}),
    );
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(r["structuredContent"]["code"], "invalid");
    assert!(r["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("has no PCB footprint model"));
    assert_eq!(
        c.ok("undo", json!({"document": "Top.SchDoc"}))["undone"],
        "Place Part DUAL"
    );

    let res = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "RES", "library": "Sample.SchLib", "at": {"x": 3000, "y": 3000}}),
    );
    let id = res["id"].as_u64().unwrap();
    assert_eq!(res["object"]["footprint"], "R0603");
    let r = c.ok(
        "set_footprint",
        json!({"document": "Top.SchDoc", "id": id, "footprint": "R0805"}),
    );
    assert_eq!(r["before"], "R0603");
}

#[test]
fn the_footprint_tools_wait_for_the_user_too() {
    let mut c = Client::open("busy");
    let (doc, id) = c.part("R1");
    c.app.show_place_part = true;
    for (tool, args) in [
        (
            "set_footprint",
            json!({"document": doc, "id": id, "footprint": "R0805"}),
        ),
        (
            "add_existing_document",
            json!({"path": "Sample0805.PcbLib"}),
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}");
    }
    // a read still answers
    c.ok("list_footprints", json!({}));
    c.app.show_place_part = false;
    // the user's own Add Existing window is left alone
    c.app.open_add_existing();
    let e = c.err(
        "add_existing_document",
        json!({"path": "Sample0805.PcbLib"}),
    );
    assert_eq!(e["code"], "busy");
    assert!(c.app.add_existing.is_some());
}

#[test]
fn a_sheet_joins_the_project_only_from_inside_its_folder() {
    let mut c = Client::open("inside");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let project_text = || std::fs::read_to_string(&prj).unwrap();
    // a sheet from outside the project folder is refused (a tool could later save it there); the same file
    // inside the folder joins the project
    let dir = prj.parent().unwrap().to_path_buf();
    let outside = dir
        .parent()
        .unwrap()
        .join(format!("tr-mcp-outside-{}.SchDoc", std::process::id()));
    std::fs::copy(dir.join("Child.SchDoc"), &outside).unwrap();
    let e = c.err(
        "add_existing_document",
        json!({"path": outside.display().to_string()}),
    );
    assert_eq!(e["code"], "outside_project", "{e}");
    let e = c.err(
        "add_existing_document",
        json!({"path": format!("../{}", outside.file_name().unwrap().to_string_lossy())}),
    );
    assert_eq!(e["code"], "outside_project", "{e}");
    assert!(!project_text().contains("tr-mcp-outside"));
    let _ = std::fs::remove_file(&outside);
    std::fs::copy(dir.join("Child.SchDoc"), dir.join("Copy.SchDoc")).unwrap();
    let inside = c.ok("add_existing_document", json!({"path": "Copy.SchDoc"}));
    assert_eq!(
        (inside["document"].as_str(), inside["kind"].as_str()),
        (Some("Copy.SchDoc"), Some("schematic"))
    );
    // the new sheet is a document like the others
    let sheet = c.ok("get_sheet", json!({"document": "Copy.SchDoc"}));
    assert!(sheet["total"].as_u64().unwrap() > 0);
    assert!(project_text().contains("Copy.SchDoc"));
}
