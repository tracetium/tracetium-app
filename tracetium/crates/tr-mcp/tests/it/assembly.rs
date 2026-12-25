//! QUEUE Q-215 ph4 step (c) (spec docs/features Q-215 §5.9, §6 ph4, §7d.6): the read-only tools `assembly_summary`
//! and `assembly_check`. The assembly is the prepared one of the installed-app step `mbcheck` – its files are
//! written from `tools/install_steps.json`, so this test and the installed test read the same synthetic texts: three
//! board entries (one board project is not there), six connector references, two direct connections, and exactly
//! one finding of each of the nine kinds that do not need a harness.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_model::assembly_check::FindingKind;
use tr_ui::{AssemblyCommandKind, TracetiumApp};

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
}

/// Writes the fixture files of the install step `mbcheck` into a fresh folder (LF line ends, as install_test.sh
/// writes them). Returns the folder and (file name, bytes) of every file.
fn fixture(tag: &str) -> (PathBuf, Vec<(String, Vec<u8>)>) {
    let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/install_steps.json");
    let all: Value = serde_json::from_slice(&std::fs::read(&steps).unwrap()).unwrap();
    let step = all["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["script"] == "mbcheck")
        .expect("install_steps.json has the step mbcheck");
    let dir = std::env::temp_dir().join(format!("tr-mcp-assembly-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for f in step["fixtures"].as_array().unwrap() {
        let name = f["path"]
            .as_str()
            .unwrap()
            .strip_prefix("sample_mbcheck/")
            .unwrap()
            .to_string();
        let text: String = f["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| format!("{}\n", l.as_str().unwrap()))
            .collect();
        std::fs::write(dir.join(&name), &text).unwrap();
        files.push((name, text.into_bytes()));
    }
    (dir, files)
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x[key].as_str().unwrap_or_default().to_string())
        .collect()
}

const HEAD: &str =
    "Check Assembly Nine.TrMbd: 7 errors, 1 warning, 1 info – 3 boards, 2 connections, 3 system nets";

/// The nine findings of the prepared assembly: kind word, severity, sentence.
const NINE: [(&str, &str, &str); 9] = [
    (
        "missing_board",
        "error",
        "MB3: board project missing: gone.kicad_pro",
    ),
    (
        "unresolved_connector",
        "error",
        "MB2:J9 is not on the board any more",
    ),
    (
        "duplicate_reference",
        "error",
        "MB1:J2 is referenced 2 times",
    ),
    (
        "connector_in_several_connections",
        "error",
        "MB1:J1 is used by 2 direct connections",
    ),
    (
        "pin_count_differs",
        "warning",
        "MB1:J1 – MB2:J2: pin count differs (A 3 / B 2)",
    ),
    (
        "mapped_pin_missing",
        "error",
        "MB1:J1 – MB2:J2: pair 4-1: MB1:J1 has no pin 4",
    ),
    (
        "pin_in_several_pairs",
        "error",
        "MB1:J1 – MB2:J1: pin 1 of MB2:J1 is in 2 pairs",
    ),
    (
        "net_names_differ",
        "info",
        "MB1:J1 – MB2:J1: pair 2-1: net names differ (GND / VIN)",
    ),
    (
        "power_nets_joined",
        "error",
        "system net MB1:GND joins GND and VIN of MB1",
    ),
];

fn seen(check: &Value) -> Vec<(String, String, String)> {
    check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["kind"].as_str().unwrap().to_string(),
                f["severity"].as_str().unwrap().to_string(),
                f["text"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn nine() -> Vec<(String, String, String)> {
    NINE.iter()
        .map(|(k, s, t)| (k.to_string(), s.to_string(), t.to_string()))
        .collect()
}

#[test]
fn the_prepared_assembly_has_exactly_one_finding_of_each_kind_read_from_its_file() {
    // the nine kind words are the model's own, in its order; the three about harnesses come after them (this
    // assembly has no harness, tr-model tests them)
    let keys: Vec<&str> = FindingKind::ALL.iter().map(|k| k.key()).collect();
    let harness = ["missing_harness", "harness_end_gone", "harness_end_open"];
    let nine = NINE.iter().map(|n| n.0);
    assert_eq!(keys, nine.chain(harness).collect::<Vec<_>>());

    let (dir, files) = fixture("file");
    let path = dir.join("Nine.TrMbd").display().to_string();
    let mut c = Client::new();

    // nothing is open: without a name there is no assembly to read
    let e = c.err("assembly_check", json!({}));
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(
        e["message"],
        "No multi-board assembly is open in the window"
    );
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("the path of a .TrMbd file"),
        "{e}"
    );
    let e = c.err(
        "assembly_summary",
        json!({"assembly": dir.join("Other.TrMbd").display().to_string()}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
    // a board project is not an assembly
    let e = c.err(
        "assembly_check",
        json!({"assembly": dir.join("main.kicad_pro").display().to_string()}),
    );
    assert_eq!(e["code"], "not_found", "{e}");

    // the check of the file on the disk: nothing opens
    let r = c.ok("assembly_check", json!({"assembly": path}));
    assert_eq!(r["open"], false, "{r}");
    assert_eq!(r["assembly"], path);
    assert_eq!(r["summary"], HEAD);
    assert_eq!(
        (&r["errors"], &r["warnings"], &r["infos"], &r["total"]),
        (&json!(7), &json!(1), &json!(1), &json!(9))
    );
    assert_eq!(seen(&r), nine());
    // the row each finding is about, by the name the tables show
    let f = r["findings"].as_array().unwrap();
    assert_eq!(f[0]["target"]["name"], "MB3");
    assert!(f[0]["target"]["board"]
        .as_str()
        .unwrap()
        .starts_with("brd_"));
    assert_eq!(f[1]["target"]["name"], "MB2:J9");
    assert!(f[1]["target"]["connector"]
        .as_str()
        .unwrap()
        .starts_with("con_"));
    assert_eq!(f[2]["target"]["name"], "MB1:J2");
    assert_eq!(f[3]["target"]["name"], "MB1:J1");
    assert_eq!(f[4]["target"]["name"], "MB1:J1 – MB2:J2");
    assert!(f[4]["target"]["connection"]
        .as_str()
        .unwrap()
        .starts_with("cnx_"));
    assert!(f[4]["target"].get("pair").is_none());
    assert_eq!(f[5]["target"]["name"], "MB1:J1 – MB2:J2");
    assert_eq!(f[5]["target"]["pair"], json!(["4", "1"]));
    assert_eq!(f[6]["target"]["name"], "MB1:J1 – MB2:J1");
    assert_eq!(f[7]["target"]["pair"], json!(["2", "1"]));
    assert_eq!(f[8]["target"], json!({"system_net": "MB1:GND"}));
    // the system nets: joined through the pin maps, named after their first member
    assert_eq!(
        r["system_nets"],
        json!([
            {"name": "MB1:GND", "members": ["MB1:GND", "MB1:VIN", "MB2:VIN"]},
            {"name": "MB1:SIG", "members": ["MB1:SIG", "MB2:SIG"]},
            {"name": "MB2:AUX", "members": ["MB2:AUX"]},
        ])
    );

    // the findings page like every list
    let page = c.ok(
        "assembly_check",
        json!({"assembly": path, "offset": 4, "limit": 2}),
    );
    assert_eq!(page["total"], 9);
    assert_eq!(seen(&page), nine()[4..6].to_vec());

    // the summary of the same file
    let s = c.ok("assembly_summary", json!({"assembly": path}));
    assert_eq!(s["open"], false, "{s}");
    assert_eq!(s["modified"], false);
    assert_eq!(s["name"], "Nine");
    assert_eq!(texts(&s["boards"], "designator"), ["MB1", "MB2", "MB3"]);
    assert_eq!(
        texts(&s["boards"], "project"),
        ["main.kicad_pro", "psu.kicad_pro", "gone.kicad_pro"]
    );
    assert_eq!(
        texts(&s["boards"], "status"),
        ["ok", "ok", "board project missing: gone.kicad_pro"]
    );
    assert_eq!(
        s["boards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["read"] == true)
            .collect::<Vec<_>>(),
        [true, true, false]
    );
    assert_eq!(
        texts(&s["connectors"], "name"),
        ["MB1:J1", "MB1:J2", "MB1:J2", "MB2:J1", "MB2:J2", "MB2:J9"]
    );
    assert_eq!(
        texts(&s["connectors"], "status"),
        [
            "ok",
            // the second reference to J2 was made by designator: nothing changed on the board
            "ok",
            "ok",
            "ok",
            "ok",
            "not on the board any more"
        ],
        "{s}"
    );
    assert_eq!(s["connectors"][0]["pins"], json!(["1", "2", "3"]));
    assert_eq!(s["connectors"][0]["board"], "MB1");
    assert_eq!(
        s["connections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| json!([n["name"], n["kind"], n["a"], n["b"], n["pin_map"]]))
            .collect::<Vec<_>>(),
        vec![
            json!([
                "MB1:J1 – MB2:J1",
                "direct",
                "MB1:J1",
                "MB2:J1",
                [["1", "1"], ["2", "1"], ["3", "3"]]
            ]),
            json!([
                "MB1:J1 – MB2:J2",
                "direct",
                "MB1:J1",
                "MB2:J2",
                [["4", "1"]]
            ]),
        ]
    );

    // read-only: nothing opened, no Messages line, every file as it was
    assert!(c.app.assembly_docs.is_empty());
    assert!(c.app.messages.is_empty(), "{:?}", c.app.messages);
    for (name, bytes) in &files {
        assert_eq!(&std::fs::read(dir.join(name)).unwrap(), bytes, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_open_assembly_is_checked_as_its_tab_holds_it_and_the_tab_is_not_touched() {
    let (dir, files) = fixture("open");
    let path = dir.join("Nine.TrMbd");
    let mut c = Client::new();
    c.app.open_assembly(&path).unwrap();
    let key = c.app.assembly_docs.keys().next().unwrap().clone();
    let lines = c.app.messages.clone();

    // no name: the open assembly; by its file name and by its path: the same one
    for args in [
        json!({}),
        json!({"assembly": "nine.trmbd"}),
        json!({"assembly": path.display().to_string()}),
    ] {
        let r = c.ok("assembly_check", args.clone());
        assert_eq!(r["open"], true, "{args}: {r}");
        assert_eq!(r["summary"], HEAD, "{args}");
        assert_eq!(seen(&r), nine(), "{args}");
    }
    // the tool is not the command: the tab still says it was never checked, Messages are as they were
    assert!(c.app.assembly_docs[&key].last_check.is_none());
    assert_eq!(c.app.messages, lines);
    assert_eq!(c.app.assembly_docs.len(), 1);

    // the window's own command gives the same findings as Messages rows
    let report = c.app.assembly_check(&key).expect("open");
    assert_eq!(report.findings.len(), 9);
    let mut want = vec![HEAD.to_string()];
    want.extend(NINE.iter().map(|(_, severity, text)| {
        let tag = match *severity {
            "error" => "Error",
            "warning" => "Warning",
            _ => "Info",
        };
        format!("[{tag}] {text}")
    }));
    assert_eq!(c.app.messages, want);
    let rows = c.ok("get_messages", json!({}));
    assert_eq!(rows["total"], 10);
    assert_eq!(rows["messages"][1]["document"], key.as_str());

    // an unsaved edit of the tab is what the tools read: the connection to MB2:J2 is removed
    {
        let d = c.app.assembly_docs.get_mut(&key).unwrap();
        let id = d.connection_by_name("MB1:J1 – MB2:J2").unwrap();
        d.select_connection(id);
    }
    assert!(c
        .app
        .assembly_command(&key, AssemblyCommandKind::Disconnect));
    let s = c.ok("assembly_summary", json!({}));
    assert_eq!(s["open"], true);
    assert_eq!(s["modified"], true);
    assert_eq!(texts(&s["connections"], "name"), ["MB1:J1 – MB2:J1"]);
    // Q-215 ph5 (b): the placement of every board – a board that was never placed, then MB2 20 mm up, turned over
    for b in s["boards"].as_array().unwrap() {
        assert_eq!(b["origin_mm"], json!([0.0, 0.0, 0.0]), "{b}");
        assert_eq!(
            b["rotation"],
            json!([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
        );
        assert_eq!(b["rotation_deg"], json!([0.0, 0.0, 0.0]));
        assert_eq!(b["side_up"], "top");
    }
    {
        let d = c.app.assembly_docs.get_mut(&key).unwrap();
        let mb2 = d.board_by_designator("MB2").unwrap();
        d.set_placement_text(mb2, tr_ui::assembly_props::Field::ALL[2], "20")
            .unwrap();
        d.turn_board(mb2, tr_model::assembly::Axis::X, 2).unwrap();
    }
    let placed = c.ok("assembly_summary", json!({}));
    let mb2 = &placed["boards"][1];
    assert_eq!(mb2["designator"], "MB2");
    assert_eq!(mb2["origin_mm"], json!([0.0, 0.0, 20.0]));
    assert_eq!(
        mb2["rotation"],
        json!([[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]])
    );
    assert_eq!(mb2["rotation_deg"], json!([180.0, 0.0, 0.0]));
    assert_eq!(mb2["side_up"], "bottom");
    assert_eq!(placed["boards"][0]["origin_mm"], json!([0.0, 0.0, 0.0]));
    {
        let d = c.app.assembly_docs.get_mut(&key).unwrap();
        d.undo();
        d.undo();
    }
    let r = c.ok("assembly_check", json!({}));
    let kinds: Vec<String> = seen(&r).into_iter().map(|f| f.0).collect();
    assert_eq!(
        kinds,
        [
            "missing_board",
            "unresolved_connector",
            "duplicate_reference",
            "pin_in_several_pairs",
            "net_names_differ",
            "power_nets_joined"
        ]
    );
    assert_eq!(
        r["summary"],
        "Check Assembly Nine.TrMbd: 5 errors, 1 info – 3 boards, 1 connection, 2 system nets"
    );
    // the tools made no undo step of their own and wrote nothing
    assert_eq!(
        c.app.assembly_docs[&key].undo_label(),
        Some("Disconnect MB1:J1 – MB2:J2")
    );
    for (name, bytes) in &files {
        assert_eq!(&std::fs::read(dir.join(name)).unwrap(), bytes, "{name}");
    }

    // both tools are listed as read-only
    for name in ["assembly_summary", "assembly_check"] {
        let t = tr_mcp::tools::all()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is not in the tool table"));
        assert!(t.read_only && !t.edits, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
