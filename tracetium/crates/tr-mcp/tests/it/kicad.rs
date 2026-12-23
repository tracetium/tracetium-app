//! The tools on a native KiCad project (QUEUE Q-091 phase 9, on top of Q-094): the same tools open, read, edit and
//! save a `.kicad_pro` project through the code the window uses. What the files of that format cannot hold yet is
//! said by the tool that made the change (`cannot_save`), and a refused save leaves the file as it was.
//! Fixture: the synthetic two-sheet project + board of the tr-io-kicad tests (its reference netlist is in
//! `tr-io-kicad/tests/fixtures/SOURCE.md`: R1–R4, VOUT = R1.2 R2.1 R3.1 R4.1, GND = R2.2 R3.2 R4.2, VIN = R1.1).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

const ROOT: &str = "demo.kicad_sch";
const CHILD: &str = "load.kicad_sch";
const BOARD: &str = "demo.kicad_pcb";

/// The fixture project in a folder of its own, LF line ends.
fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-kicad-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in [ROOT, CHILD] {
        std::fs::write(dir.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    std::fs::write(dir.join(BOARD), lf(src.join("board7/board.kicad_pcb"))).unwrap();
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    dir
}

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(dir: &Path) -> Client {
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        };
        let r = c.ok(
            "open_project",
            json!({"path": dir.join("demo.kicad_pro").display().to_string()}),
        );
        assert_eq!(r["project"]["format"], "kicad", "{r}");
        c
    }
    /// `tools/call` → (structuredContent, text, isError).
    fn tool(&mut self, name: &str, args: Value) -> (Value, String, bool) {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .expect("a request is answered");
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert!(v.get("error").is_none(), "protocol error: {v}");
        let r = &v["result"];
        (
            r["structuredContent"].clone(),
            r["content"][0]["text"].as_str().unwrap().to_string(),
            r["isError"] == true,
        )
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let (d, text, err) = self.tool(name, args);
        assert!(!err, "{name}: {text}");
        d
    }
    fn err(&mut self, name: &str, args: Value) -> Value {
        let (d, text, err) = self.tool(name, args);
        assert!(err, "{name} was not refused: {text}");
        d
    }
    /// The entry of `doc` in get_status.
    fn status_of(&mut self, doc: &str) -> Value {
        let st = self.ok("get_status", json!({}));
        st["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["document"] == doc)
            .cloned()
            .unwrap_or_else(|| panic!("{doc} is not listed: {st}"))
    }
}

fn bytes(dir: &Path, f: &str) -> Vec<u8> {
    std::fs::read(dir.join(f)).unwrap()
}

fn pins(nets: &Value, name: &str) -> Vec<String> {
    let n = nets["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .unwrap_or_else(|| panic!("no net {name} in {nets}"));
    n["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_kicad_project_is_read_like_the_reference_netlist() {
    let dir = sample("read");
    let mut c = Client::open(&dir);
    let st = c.ok("get_status", json!({}));
    assert_eq!(st["project"]["name"], "demo");
    assert_eq!(st["project"]["format"], "kicad");
    let docs: Vec<(String, String)> = st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["document"].as_str().unwrap().to_string(),
                d["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let want = |d: &str, k: &str| (d.to_string(), k.to_string());
    assert_eq!(
        docs,
        [
            want(ROOT, "schematic"),
            want(CHILD, "schematic"),
            want(BOARD, "pcb")
        ]
    );

    let parts = c.ok("list_parts", json!({}));
    let mut names: Vec<(String, String, String)> = parts["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let s = |k: &str| p[k].as_str().unwrap().to_string();
            (s("designator"), s("comment"), s("document"))
        })
        .collect();
    names.sort();
    let t = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(
        names,
        [
            t("R1", "10k", ROOT),
            t("R2", "10k", ROOT),
            t("R3", "1k", ROOT),
            t("R4", "4k7", CHILD)
        ]
    );

    let nets = c.ok("list_nets", json!({"source": "schematic"}));
    assert_eq!(nets["total"], 3, "{nets}");
    assert_eq!(pins(&nets, "VOUT"), ["R1-2", "R2-1", "R3-1", "R4-1"]);
    assert_eq!(pins(&nets, "GND"), ["R2-2", "R3-2", "R4-2"]);
    assert_eq!(pins(&nets, "VIN"), ["R1-1"]);
    let v = c.ok("validate", json!({}));
    assert_eq!(v["errors"], 0, "{v}");

    let sheet = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["Component"]}),
    );
    assert_eq!(sheet["total"], 1);
    assert_eq!(sheet["objects"][0]["designator"], "R4");
    assert_eq!(sheet["objects"][0]["pins"].as_array().unwrap().len(), 2);

    let b = c.ok("get_board", json!({"document": BOARD, "part": "summary"}));
    let n = &b["summary"]["counts"];
    assert_eq!(
        (
            &n["components"],
            &n["nets"],
            &n["tracks"],
            &n["vias"],
            &n["polygons"]
        ),
        (&json!(4), &json!(3), &json!(16), &json!(1), &json!(1)),
        "{b}"
    );
    assert_eq!(b["summary"]["copper_layers"], 2);
    let comps = c.ok(
        "get_board",
        json!({"document": BOARD, "part": "components"}),
    );
    let r1 = &comps["items"][0];
    assert_eq!(
        (&r1["designator"], &r1["footprint"], &r1["pads"][0]["net"]),
        (&json!("R1"), &json!("R_0603"), &json!("VIN"))
    );
    let bn = c.ok("list_nets", json!({"source": "board", "document": BOARD}));
    assert_eq!(bn["total"], 3);
    // checks and outputs run on it like on any board; outputs stay inside the project folder
    let drc = c.ok("run_drc", json!({"document": BOARD}));
    assert!(drc["by_rule_type"]
        .as_array()
        .is_some_and(|a| !a.is_empty()));
    let out = c.ok(
        "generate_outputs",
        json!({"document": BOARD, "kind": "gerber"}),
    );
    let files = out["files"].as_array().unwrap();
    assert!(!files.is_empty());
    for f in files {
        let p = f["path"].as_str().unwrap();
        assert!(p.starts_with("Project Outputs for demo/Gerber/"), "{p}");
        assert!(dir.join(p).is_file(), "{p}");
    }
    // reading, checking and exporting changed no document
    let st = c.ok("get_status", json!({}));
    for d in st["documents"].as_array().unwrap() {
        assert_eq!(d["modified"], false, "{d}");
        assert!(d.get("cannot_save").is_none(), "{d}");
    }
}

#[test]
fn edits_the_format_holds_are_saved_into_the_kicad_file() {
    let dir = sample("save");
    let before_root = bytes(&dir, ROOT);
    let before_board = bytes(&dir, BOARD);
    let mut c = Client::open(&dir);
    let r4 = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["Component"]}),
    )["objects"][0]["id"]
        .clone();
    let calls = [
        (
            "set_text",
            json!({"document": CHILD, "id": r4, "field": "comment", "text": "5k6"}),
        ),
        (
            "place_wire",
            json!({"document": CHILD, "points": [{"x": 1000, "y": 1000}, {"x": 1500, "y": 1000}]}),
        ),
        (
            "place_net_label",
            json!({"document": CHILD, "at": {"x": 1000, "y": 1000}, "name": "SENSE"}),
        ),
        (
            "place_junction",
            json!({"document": CHILD, "at": {"x": 1200, "y": 1000}}),
        ),
        (
            "place_no_erc",
            json!({"document": CHILD, "at": {"x": 2000, "y": 2000}}),
        ),
        (
            "move_objects",
            json!({"document": CHILD, "ids": [r4], "dx": 100, "dy": 0}),
        ),
    ];
    for (name, args) in &calls {
        let (d, text, err) = c.tool(name, args.clone());
        assert!(!err, "{name}: {text}");
        assert!(d.get("cannot_save").is_none(), "{name}: {d}");
        assert!(!text.contains("will refuse"), "{name}: {text}");
        assert_eq!(d["modified"], json!([CHILD]), "{name}");
    }
    let st = c.status_of(CHILD);
    assert_eq!(st["modified"], true);
    assert!(st.get("cannot_save").is_none(), "{st}");

    let saved = c.ok("save", json!({"document": CHILD}));
    assert_eq!(saved["saved"], json!([CHILD]));
    let text = String::from_utf8(bytes(&dir, CHILD)).unwrap();
    assert!(
        text.starts_with("(kicad_sch (version 20230121) (generator eeschema)"),
        "the file keeps its format line"
    );
    assert!(
        text.contains("(property \"Value\" \"5k6\""),
        "the new value is in the file"
    );
    assert!(!text.contains("\"4k7\""));
    assert!(
        text.contains("(label \"SENSE\""),
        "the new label is in the file"
    );
    assert_eq!(
        bytes(&dir, ROOT),
        before_root,
        "the other sheet keeps its bytes"
    );
    assert_eq!(
        bytes(&dir, BOARD),
        before_board,
        "the board keeps its bytes"
    );

    // a second application reads the saved project: the part, its value and the netlist
    let mut c2 = Client::open(&dir);
    let parts = c2.ok("list_parts", json!({}));
    let r4 = parts["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["designator"] == "R4")
        .unwrap()
        .clone();
    assert_eq!(r4["comment"], "5k6");
    let kinds = |c: &mut Client, k: &str| {
        c.ok("get_sheet", json!({"document": CHILD, "kinds": [k]}))["total"].clone()
    };
    assert_eq!(kinds(&mut c2, "NetLabel"), 1);
    assert_eq!(kinds(&mut c2, "NoErc"), 1);
    let nets = c2.ok("list_nets", json!({"source": "schematic"}));
    assert_eq!(pins(&nets, "GND"), ["R2-2", "R3-2", "R4-2"], "{nets}");
}

#[test]
fn an_edit_the_file_cannot_hold_is_named_at_once_and_save_changes_nothing() {
    let dir = sample("refuse");
    let before = bytes(&dir, CHILD);
    let mut c = Client::open(&dir);
    let (d, text, err) = c.tool(
        "place_power_port",
        json!({"document": CHILD, "at": {"x": 1500, "y": 1000}, "name": "GND"}),
    );
    assert!(!err, "the placement itself works as in the window: {text}");
    assert_eq!(d["undo"], "Place Power Port");
    let note = &d["cannot_save"];
    assert_eq!(note.as_array().map(Vec::len), Some(1), "{d}");
    assert_eq!(note[0]["document"], CHILD);
    let reason = note[0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("power") && reason.contains("the file on disk is unchanged"),
        "{reason}"
    );
    assert!(
        text.contains("File › Save will refuse this document now"),
        "{text}"
    );
    assert!(text.contains(reason));
    // get_status says the same for the document, and only for it
    assert_eq!(c.status_of(CHILD)["cannot_save"], reason);
    assert!(c.status_of(ROOT).get("cannot_save").is_none());

    // File › Save's own sentence; the file is untouched (one document and Save All)
    let e = c.err("save", json!({"document": CHILD}));
    assert_eq!(e["code"], "failed");
    assert_eq!(e["message"], reason);
    let e = c.err("save", json!({}));
    assert_eq!(e["code"], "failed");
    assert_eq!(bytes(&dir, CHILD), before);
    assert_eq!(
        c.status_of(CHILD)["modified"],
        true,
        "nothing was thrown away"
    );

    // a further edit the file could hold keeps the note; undoing both steps clears it
    let (d, _, _) = c.tool(
        "place_no_erc",
        json!({"document": CHILD, "at": {"x": 2000, "y": 2000}}),
    );
    assert_eq!(d["cannot_save"][0]["reason"], reason);
    let u = c.ok("undo", json!({"document": CHILD}));
    assert_eq!(u["undone"], "Place Generic No ERC");
    assert_eq!(
        u["cannot_save"][0]["document"], CHILD,
        "still not savable: {u}"
    );
    let u = c.ok("undo", json!({"document": CHILD}));
    assert_eq!(u["undone"], "Place Power Port");
    assert!(u.get("cannot_save").is_none(), "{u}");
    assert!(c.status_of(CHILD).get("cannot_save").is_none());
    // redo brings the note back with the step
    let r = c.ok("redo", json!({"document": CHILD}));
    assert_eq!(r["cannot_save"][0]["reason"], reason);
    c.ok("undo", json!({"document": CHILD}));

    // Add New works in a KiCad project too (Q-354): the new sheet joins the project
    // unsaved, nothing is written to disk until it is saved
    let (_, text, err) = c.tool("add_document", json!({"kind": "schematic"}));
    assert!(!err, "add_document: {text}");
    assert!(
        text.contains("Sheet1.kicad_sch") && text.contains("not saved yet"),
        "{text}"
    );
    assert_eq!(
        c.ok("get_status", json!({}))["documents"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert!(!dir.join("Sheet1.kicad_sch").exists());
    assert_eq!(bytes(&dir, CHILD), before);
}

#[test]
fn a_new_kicad_sheet_is_saved_with_its_root_under_the_name_the_project_gave_it() {
    let dir = sample("newsheet");
    let mut c = Client::open(&dir);
    let root = bytes(&dir, ROOT);
    let (_, text, err) = c.tool("add_document", json!({"kind": "schematic"}));
    assert!(!err && !text.contains("file_name"), "{text}");
    // another name is refused and nothing is written
    let e = c.err(
        "save",
        json!({"document": "Sheet1.kicad_sch", "file_name": "Other.kicad_sch"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(!dir.join("Sheet1.kicad_sch").exists() && !dir.join("Other.kicad_sch").exists());
    assert_eq!(bytes(&dir, ROOT), root);
    // its own name is accepted; the sheet and the root sheet that names it are written together
    let s = c.ok(
        "save",
        json!({"document": "Sheet1.kicad_sch", "file_name": "Sheet1.kicad_sch"}),
    );
    assert_eq!(s["saved"], json!(["Sheet1.kicad_sch", ROOT]));
    assert_eq!(s["still_modified"], json!([]));
    assert!(dir.join("Sheet1.kicad_sch").is_file());
    assert!(String::from_utf8(bytes(&dir, ROOT))
        .unwrap()
        .contains("Sheet1.kicad_sch"));
    // save without a document (Save All) takes the next new sheet too
    c.ok("add_document", json!({"kind": "schematic"}));
    let s = c.ok("save", json!({}));
    assert_eq!(s["still_modified"], json!([]), "{s}");
    assert!(dir.join("Sheet2.kicad_sch").is_file());
}

#[test]
fn a_new_kicad_board_is_saved_under_the_project_name() {
    let dir = sample("newboard");
    std::fs::remove_file(dir.join(BOARD)).unwrap();
    let mut c = Client::open(&dir);
    c.ok("add_document", json!({"kind": "pcb"}));
    assert!(!dir.join(BOARD).exists());
    let s = c.ok("save", json!({"document": BOARD}));
    assert_eq!(s["saved"], json!([BOARD]));
    assert!(dir.join(BOARD).is_file());
}

#[test]
fn board_edits_are_saved_into_the_kicad_board_and_a_free_pad_is_named_as_not_savable() {
    let dir = sample("board");
    let before = String::from_utf8(bytes(&dir, BOARD)).unwrap();
    assert_eq!(before.matches("(via ").count(), 1);
    let segments = before.matches("(segment ").count();
    let mut c = Client::open(&dir);
    let via = c.ok(
        "place_via",
        json!({"document": BOARD, "at": {"x": 105, "y": -70}, "net": "GND"}),
    );
    assert!(via.get("cannot_save").is_none(), "{via}");
    let tr = c.ok(
        "place_track",
        json!({"document": BOARD, "layer": "F.Cu", "net": "GND",
            "points": [{"x": 105, "y": -70}, {"x": 108, "y": -70}]}),
    );
    assert!(tr.get("cannot_save").is_none(), "{tr}");
    assert_eq!(
        c.ok("save", json!({"document": BOARD}))["saved"],
        json!([BOARD])
    );
    let after = String::from_utf8(bytes(&dir, BOARD)).unwrap();
    assert!(after.starts_with("(kicad_pcb (version 20221018) (generator pcbnew)"));
    // lengths of a tool call land on the nanometre grid of this format: 105 mm is 105 in the file
    assert!(
        after.contains("(via (at 105 70)")
            && after.contains("(segment (start 105 70) (end 108 70)"),
        "{}",
        after
            .lines()
            .filter(|l| l.contains("(via ") || l.contains("(segment "))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!(
        after.matches("(via ").count(),
        2,
        "one more via in the file"
    );
    assert_eq!(
        after.matches("(segment ").count(),
        segments + 1,
        "one more segment in the file"
    );

    // a new pour is saved as a zone list of its own (Q-120 part 4): nothing to say
    let (d, text, err) = c.tool(
        "place_polygon_pour",
        json!({"document": BOARD, "layer": "B.Cu", "net": "GND",
            "points": [{"x": 101, "y": -74}, {"x": 101, "y": -66}, {"x": 110, "y": -66}, {"x": 110, "y": -74}]}),
    );
    assert!(!err, "{text}");
    assert!(d.get("cannot_save").is_none(), "{d}");
    // a free pad: placed and undoable as in the window, but the format keeps pads only inside footprints – said
    // at once, and the save is refused as a whole
    let (d, text, err) = c.tool(
        "place_pad",
        json!({"document": BOARD, "at": {"x": 126, "y": -53}, "name": "MH1"}),
    );
    assert!(!err, "{text}");
    let reason = d["cannot_save"][0]["reason"].as_str().unwrap().to_string();
    assert!(reason.contains("free pad"), "{reason}");
    assert_eq!(
        c.err("save", json!({"document": BOARD}))["message"],
        reason.as_str()
    );
    assert_eq!(
        String::from_utf8(bytes(&dir, BOARD)).unwrap(),
        after,
        "the refused save wrote nothing"
    );
    let u = c.ok("undo", json!({"document": BOARD}));
    assert_eq!(u["undone"], "Place Pad");
    assert!(u.get("cannot_save").is_none(), "{u}");
    assert_eq!(
        c.ok("save", json!({"document": BOARD}))["saved"],
        json!([BOARD])
    );
    let with_pour = String::from_utf8(bytes(&dir, BOARD)).unwrap();
    assert_eq!(
        with_pour.matches("(zone ").count(),
        after.matches("(zone ").count() + 1,
        "one more zone in the file"
    );
    assert!(with_pour.contains("(xy 101 74)") && !with_pour.contains("(filled_polygon"));

    // a second application reads the saved board
    let mut c2 = Client::open(&dir);
    let b = c2.ok("get_board", json!({"document": BOARD, "part": "summary"}));
    assert_eq!(b["summary"]["counts"]["vias"], 2, "{b}");
    assert_eq!(b["summary"]["counts"]["tracks"], 17, "{b}");
    let gnd = c2.ok("list_nets", json!({"source": "board", "document": BOARD}))["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "GND")
        .cloned()
        .unwrap();
    assert_eq!(
        (&gnd["tracks"], &gnd["vias"]),
        (&json!(1), &json!(1)),
        "{gnd}"
    );
}

#[test]
fn a_prjpcb_project_never_carries_the_note() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-kicad-prjpcb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut c = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    let r = c.ok("open_project", json!({"path": prj.display().to_string()}));
    assert_eq!(r["project"]["format"], "prjpcb");
    let sheet = r["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == "schematic")
        .unwrap()["document"]
        .clone();
    let (d, text, err) = c.tool(
        "place_power_port",
        json!({"document": sheet, "at": {"x": 1500, "y": 1000}, "name": "GND"}),
    );
    assert!(!err, "{text}");
    assert!(
        d.get("cannot_save").is_none() && !text.contains("will refuse"),
        "{text}"
    );
    let st = c.ok("get_status", json!({}));
    for d in st["documents"].as_array().unwrap() {
        assert!(d.get("cannot_save").is_none(), "{d}");
    }
}

/// The rules of a KiCad project (Q-094 phase 8: net classes and board constraints of the project file shown as
/// design rules, an edited value written back as one value span): read, changed and saved through the tools. The
/// fixture is the probe of the tr-io-kicad tests – classes Default 0.3 mm, A 0.5, B 0.2; the other program's own
/// check reports 3 clearance violations on it and 4 once class B has 0.3 mm (`rules_write.rs`), and the project
/// file with that one change is the committed `min01_b03.kicad_pro`.
#[test]
fn the_rules_of_a_kicad_project_are_read_changed_and_saved_into_the_project_file() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-kicad-rules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/rules_probe");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    std::fs::write(dir.join(BOARD), lf(src.join("probe.kicad_pcb"))).unwrap();
    std::fs::write(dir.join("demo.kicad_pro"), lf(src.join("min01.kicad_pro"))).unwrap();
    let board0 = bytes(&dir, BOARD);
    let mut c = Client::open(&dir);
    let clearance = |c: &mut Client, name: &str| -> Value {
        let r = c.ok("get_rules", json!({"document": BOARD}));
        let rule = r["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == name)
            .unwrap_or_else(|| panic!("no rule {name} in {r}"))
            .clone();
        rule["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["field"] == "CLEARANCE")
            .unwrap_or_else(|| panic!("no clearance field in {rule}"))["value"]
            .clone()
    };
    assert_eq!(clearance(&mut c, "Clearance_Default"), 0.3);
    assert_eq!(clearance(&mut c, "Clearance_A"), 0.5);
    assert_eq!(clearance(&mut c, "Clearance_B"), 0.2);
    let found = |c: &mut Client| -> u64 {
        let d = c.ok("run_drc", json!({"document": BOARD}));
        d["by_rule_type"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["rule_type"] == "Clearance")
            .unwrap_or_else(|| panic!("{d}"))["violations"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(
        found(&mut c),
        3,
        "the other program's count on the file as it is"
    );
    let r = c.ok(
        "set_rule",
        json!({"document": BOARD, "name": "Clearance_B", "values": {"CLEARANCE": 0.3}}),
    );
    assert_eq!(r["undo"], "Edit Design Rules");
    assert!(
        r.get("cannot_save").is_none(),
        "a class value is an edit the project file holds: {r}"
    );
    assert_eq!(found(&mut c), 4, "B1–B2 at 0.25 mm is a violation now");
    let saved = c.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    assert_eq!(
        bytes(&dir, BOARD),
        board0,
        "the rule lives in the project file, the board file is untouched"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("demo.kicad_pro")).unwrap(),
        lf(src.join("min01_b03.kicad_pro")),
        "the project file with ONE value changed – the file the other program was run on"
    );
    let mut d = Client::open(&dir);
    assert_eq!(clearance(&mut d, "Clearance_B"), 0.3);
    assert_eq!(found(&mut d), 4);
    // a rule change the project file has no place for is refused like Apply in the window refuses it: with the
    // window's sentence, nothing changed, no window left open – not found out at the save many steps later
    let e = d.err(
        "set_rule",
        json!({"document": BOARD, "name": "Clearance_A", "enabled": false}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    let m = e["message"].as_str().unwrap();
    assert!(
        m.starts_with("Not applied")
            && m.contains("Enabled switch")
            && m.ends_with("Nothing was changed"),
        "{m}"
    );
    assert!(d.app.rules_editor.is_none());
    let st = d.ok("get_status", json!({}));
    assert_eq!(st["documents"][0]["modified"], false, "{st}");
    assert_eq!(st["waiting_for_user"], Value::Null);
}

/// The project options of the other format live in its own project file: the window's refusal is the tools'.
#[test]
fn project_options_of_a_kicad_project_are_refused_with_the_window_s_sentence() {
    let dir = sample("projopts");
    let pro = std::fs::read(dir.join("demo.kicad_pro")).unwrap();
    let mut c = Client::open(&dir);
    for (tool, args) in [
        ("get_project_options", json!({})),
        (
            "set_project_options",
            json!({"user_defined_net_classes": false}),
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "failed", "{tool}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains("KiCad project"),
            "{tool}: {e}"
        );
    }
    assert!(c.app.project_options.is_none());
    assert_eq!(std::fs::read(dir.join("demo.kicad_pro")).unwrap(), pro);
}

/// Phase 28: Place › Part on a KiCad sheet through the tools – the window's two columns (list_library_parts) and
/// the symbol on the cursor placed by one click (place_part): a symbol the sheet already holds, a symbol of a
/// library of the project's table and a power symbol of that library; saved into the sheet's own file.
#[test]
fn a_part_is_placed_on_a_kicad_sheet_from_its_own_symbols_and_from_a_library_of_the_table() {
    let dir = sample("place-part");
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/place7");
    std::fs::write(
        dir.join("parts.kicad_sym"),
        std::fs::read_to_string(fx.join("parts.kicad_sym"))
            .unwrap()
            .replace("\r\n", "\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table\n  (version 7)\n  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"Parts of the sample\"))\n  (lib (name \"off\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"\")(disabled))\n  (lib (name \"gone\")(type \"KiCad\")(uri \"${KIPRJMOD}/gone.kicad_sym\")(options \"\")(descr \"\"))\n)\n",
    )
    .unwrap();
    let mut c = Client::open(&dir);
    let names = |v: &Value, key: &str| -> Vec<String> {
        v["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p[key].as_str().unwrap().to_string())
            .collect()
    };

    // the two columns of the window
    let own = c.ok("list_library_parts", json!({}));
    assert_eq!(own["document"], ROOT);
    assert_eq!(own["library"], "Symbols of this sheet");
    assert_eq!(own["libraries"], json!(["Symbols of this sheet", "parts"]));
    assert_eq!(names(&own, "name"), ["syn:R", "syn:GND"]);
    let lib = c.ok(
        "list_library_parts",
        json!({"library": "parts", "document": ROOT}),
    );
    assert_eq!(names(&lib, "symbol"), ["LED", "LED_RED", "DUAL", "VBUS"]);
    assert_eq!(names(&lib, "name")[1], "parts:LED_RED");
    assert!(lib["parts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["symbol"] == "VBUS" && p["power"] == true));
    for gone in ["gone", "off", "Sample.SchLib"] {
        let e = c.err("list_library_parts", json!({"library": gone}));
        assert_eq!(e["code"], "not_found", "{gone}: {e}");
    }
    assert!(
        !c.status_of(ROOT)["modified"].as_bool().unwrap(),
        "a read changes nothing"
    );

    let parts0 = c.ok(
        "get_sheet",
        json!({"document": ROOT, "kinds": ["Component"]}),
    )["total"]
        .as_u64()
        .unwrap();
    let before = String::from_utf8(bytes(&dir, ROOT)).unwrap();

    // a symbol of the library, by its lib_id; one of the sheet, by its bare name; a power symbol with `library`
    let led = c.ok(
        "place_part",
        json!({"document": ROOT, "name": "parts:LED_RED", "at": {"x": 6000, "y": 2000}, "designator": "D1"}),
    );
    assert_eq!(led["undo"], "Place Part LED_RED");
    assert_eq!(led["object"]["designator"], "D1");
    assert!(led.get("cannot_save").is_none(), "{led}");
    let r = c.ok(
        "place_part",
        json!({"document": ROOT, "name": "R", "at": {"x": 6500, "y": 2000}, "rotation": 90}),
    );
    assert_eq!(r["undo"], "Place Part R");
    assert_eq!(r["object"]["rotation"], 90);
    let vbus = c.ok(
        "place_part",
        json!({"document": ROOT, "name": "VBUS", "library": "parts", "at": {"x": 7000, "y": 2000}}),
    );
    assert_eq!(vbus["undo"], "Place Part VBUS");
    let st = c.status_of(ROOT);
    assert!(
        st.get("cannot_save").is_none(),
        "the sheet file holds placed parts: {st}"
    );

    // the same objects as the window's path: the symbol on the cursor, then the click (a second application)
    let dir2 = sample("place-part-window");
    for f in ["parts.kicad_sym", "sym-lib-table"] {
        std::fs::copy(dir.join(f), dir2.join(f)).unwrap();
    }
    let mut w = Client::open(&dir2);
    w.ok("get_sheet", json!({"document": ROOT}));
    let placed_by_window = {
        let p = w.app.project.as_mut().unwrap();
        p.kicad_part_entries(ROOT, "parts").unwrap();
        let clip = p.kicad_part_clip(ROOT, "parts:VBUS").unwrap();
        let ed = p.editor(ROOT).unwrap();
        tr_ui::place::part(
            ed,
            "VBUS",
            &clip,
            tr_model::units::Point::mil(7000.0, 2000.0),
        )[0]
    };
    let facts = |c: &Client, id: tr_model::sch::SchId| -> Vec<String> {
        let ed = match c.app.project.as_ref().unwrap().sheets.get(ROOT) {
            Some(Ok(ed)) => ed,
            _ => panic!("{ROOT} is not loaded"),
        };
        let top = ed.sheet.get(id).unwrap();
        std::iter::once(top)
            .chain(ed.sheet.children(top.id))
            .map(|o| {
                format!(
                    "{:?} {:?} {:?} {}",
                    o.kind, o.location, o.orientation, o.text
                )
            })
            .collect()
    };
    let placed_by_tool = tr_model::sch::SchId(vbus["id"].as_u64().unwrap() as u32);
    assert_eq!(facts(&c, placed_by_tool), facts(&w, placed_by_window));

    // refused: a symbol the library does not have, a point outside the sheet – nothing is placed
    let e = c.err(
        "place_part",
        json!({"document": ROOT, "name": "parts:NOPE", "at": {"x": 6000, "y": 2500}}),
    );
    assert_eq!(e["code"], "not_found");
    assert!(e["hint"].as_str().unwrap().contains("parts:LED_RED"), "{e}");
    let e = c.err(
        "place_part",
        json!({"document": ROOT, "name": "syn:R", "at": {"x": -50, "y": 2500}}),
    );
    assert_eq!(e["code"], "invalid");
    let now = c.ok(
        "get_sheet",
        json!({"document": ROOT, "kinds": ["Component"]}),
    )["total"]
        .as_u64()
        .unwrap();
    // the LED and the resistor are parts; a power symbol of a library is a power port of the sheet
    assert_eq!(now, parts0 + 2);
    assert_eq!(vbus["object"]["kind"], "PowerPort");

    // three undo steps and back
    for want in ["Place Part VBUS", "Place Part R", "Place Part LED_RED"] {
        assert_eq!(c.ok("undo", json!({"document": ROOT}))["undone"], want);
    }
    assert_eq!(
        String::from_utf8(bytes(&dir, ROOT)).unwrap(),
        before,
        "nothing was written yet"
    );
    for _ in 0..3 {
        c.ok("redo", json!({"document": ROOT}));
    }

    // File › Save writes the three symbols; the two library symbols are embedded once; the old lines stay
    let saved = c.ok("save", json!({"document": ROOT}));
    assert_eq!(saved["saved"], json!([ROOT]));
    let after = String::from_utf8(bytes(&dir, ROOT)).unwrap();
    for (needle, times) in [
        ("(lib_id \"parts:LED_RED\")", 1),
        ("(lib_id \"parts:VBUS\")", 1),
        ("(symbol \"parts:LED_RED\"", 1),
        ("(symbol \"parts:VBUS\"", 1),
    ] {
        assert_eq!(after.matches(needle).count(), times, "{needle}");
    }
    assert_eq!(
        after.matches("(lib_id \"syn:R\")").count(),
        before.matches("(lib_id \"syn:R\")").count() + 1
    );
    assert!(after.contains("\"D1\""));
    assert_eq!(c.status_of(ROOT)["modified"], false);

    // read back by a second application
    let mut d = Client::open(&dir);
    let again = d.ok(
        "get_sheet",
        json!({"document": ROOT, "kinds": ["Component"]}),
    );
    assert_eq!(again["total"].as_u64().unwrap(), parts0 + 2);
    assert!(again["objects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["designator"] == "D1"
            && o["library_ref"]
                .as_str()
                .is_some_and(|l| l.contains("LED_RED"))));

    // the user's own Place Part window: the tools wait
    c.app.kicad_part = Some(tr_ui::kicad::PartPicker {
        doc: ROOT.to_string(),
        libs: Vec::new(),
        lib: 0,
        entries: Vec::new(),
        filter: String::new(),
        pick: None,
        note: None,
    });
    let e = c.err(
        "place_part",
        json!({"document": ROOT, "name": "syn:R", "at": {"x": 6000, "y": 2500}}),
    );
    assert_eq!(e["code"], "busy");
}
