//! QUEUE Q-118: the DFM tools – list_dfm_profiles and dfm_check return what the window's run lists in Messages
//! (acceptance 6), keep the result for the markers and change nothing on the board.

use serde_json::{json, Value};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

const PCB: &str = "Violations.PcbDoc";

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-dfm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let prj = dir.join("Violations").join("Violations.PrjPcb");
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
}

#[test]
fn the_profiles_are_listed_with_their_limits_and_trust() {
    let mut c = Client::open("list");
    let l = c.ok("list_dfm_profiles", json!({}));
    let ps = l["profiles"].as_array().unwrap();
    assert_eq!(ps.len(), 8);
    assert_eq!(l["not_used"], json!([]));
    let a = &ps[0];
    assert_eq!(a["id"], "jlcpcb-2l");
    assert_eq!(a["title"], "JLCPCB – standard 2-layer");
    assert_eq!(a["copper_layers"], json!([1, 2]));
    // Q-160 (D-077): the maker's real name and its capability page
    assert_eq!(a["name"], "JLCPCB");
    assert_eq!(
        a["capability_page"],
        "https://jlcpcb.com/capabilities/pcb-capabilities"
    );
    let names: std::collections::BTreeSet<&str> =
        ps.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        ["AISLER", "JLCPCB", "NextPCB", "PCBWay"]
    );
    assert!(ps.iter().all(|p| p["capability_page"]
        .as_str()
        .unwrap()
        .starts_with("https://")));
    assert_eq!(
        (&a["verified"], &a["unverified"], &a["user"]),
        (&json!("2026-11-20"), &json!(false), &json!(false))
    );
    let limits = a["limits"].as_array().unwrap();
    assert_eq!(limits.len(), 15);
    assert_eq!(
        limits[0],
        json!({"check": "Track width", "key": "track_width", "checked": true, "minimum": "0.100 mm",
            "recommended": null, "unverified": false})
    );
    // Q-214 (D-106): a check the maker's page does not state is not in the profile – listed, not checked
    assert_eq!(
        limits.iter().find(|l| l["key"] == "copper_sliver").unwrap(),
        &json!({"check": "Copper sliver", "key": "copper_sliver", "checked": false})
    );
    assert!(limits.iter().all(|l| l["unverified"] != true));
    assert!(ps.iter().any(|p| p["id"] == "aisler-4l"));
}

/// Acceptance 6: the tool's findings are the rows the Messages panel lists – same count, same messages, same order.
#[test]
fn dfm_check_returns_the_findings_messages_lists_and_keeps_the_result() {
    let mut c = Client::open("run");
    c.ok("get_board", json!({"document": PCB}));
    let before = match c.app.project.as_ref().unwrap().boards.get(PCB) {
        Some(Ok(lb)) => (lb.board().clone(), lb.ed.revision),
        _ => panic!("{PCB} is not loaded"),
    };
    // Q-161: the profile with the widest checked track width (0.2 mm), so the sample's thin track is a finding
    let r = c.ok("dfm_check", json!({"profile": "aisler-2l"}));
    assert_eq!(r["document"], PCB);
    assert_eq!(r["profile"]["id"], "aisler-2l");
    let findings = r["findings"].as_array().unwrap();
    let (errors, warnings) = (
        r["errors"].as_u64().unwrap(),
        r["warnings"].as_u64().unwrap(),
    );
    assert!(errors >= 5 && warnings >= 1, "{errors} {warnings}");
    assert_eq!(findings.len() as u64, errors + warnings);
    // the Messages rows of the same run
    let lines = c.app.messages.clone();
    assert_eq!(r["summary"], json!(lines[0]));
    let rows: Vec<&String> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| c.app.message_target(*i).is_some())
        .map(|(_, l)| l)
        .collect();
    assert_eq!(rows.len(), findings.len());
    for (row, f) in rows.iter().zip(findings) {
        let tag = if f["severity"] == "Error" {
            "[Error] "
        } else {
            "[Warning] "
        };
        assert!(
            row.starts_with(&format!("{tag}{} at (", f["message"].as_str().unwrap())),
            "{row} / {f}"
        );
    }
    // the first finding: a thin track, with what select needs
    let f = &findings[0];
    assert_eq!(
        (&f["check"], &f["severity"]),
        (&json!("Track width"), &json!("Error"))
    );
    assert_eq!(f["layer"], "Top Layer");
    assert_eq!(f["rule"], "DFM Track width");
    assert_eq!(f["required_mm"], json!(0.2));
    assert_eq!(f["objects"].as_array().unwrap().len(), 1);
    assert!(f["at"].is_object() || f["at"].is_array());
    // one row per check; twelve ran with this profile – aspect ratio, copper sliver and acid trap have no limit on
    // the maker's page (Q-214, D-106)
    let checks = r["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 15);
    let off: Vec<&str> = checks
        .iter()
        .filter(|k| k["checked"] != true)
        .map(|k| k["check"].as_str().unwrap())
        .collect();
    assert_eq!(off, ["Hole aspect ratio", "Copper sliver", "Acid trap"]);
    assert_eq!(checks[0]["errors"], 1);
    let total: u64 = checks
        .iter()
        .map(|k| k["errors"].as_u64().unwrap() + k["warnings"].as_u64().unwrap())
        .sum();
    assert_eq!(total, errors + warnings);
    // every limit is verified (Q-214): no trust note
    let notes = r["notes"].as_array().unwrap();
    assert!(
        !notes
            .iter()
            .any(|n| n.as_str().unwrap().contains("not verified")),
        "{notes:?}"
    );
    // kept for the window; the board is untouched
    let p = c.app.project.as_ref().unwrap();
    assert_eq!(p.dfm[PCB].result.findings.len(), findings.len());
    match p.boards.get(PCB) {
        Some(Ok(lb)) => {
            assert_eq!((lb.board(), lb.ed.revision), (&before.0, before.1));
            assert!(!lb.ed.is_dirty());
        }
        _ => panic!(),
    }
    // the design rule check's own result is another list
    assert!(!p.drc.contains_key(PCB));
    // another profile gives another result; the 4-layer one says the board is not what it is for
    let r4 = c.ok(
        "dfm_check",
        json!({"document": PCB, "profile": "pcbway-4l"}),
    );
    assert_eq!(r4["profile"]["id"], "pcbway-4l");
    assert!(r4["notes"].as_array().unwrap().iter().any(|n| n
        .as_str()
        .unwrap()
        .contains("is for 4-layer boards; this board has 2")));
}

#[test]
fn an_unknown_profile_is_refused_with_the_ids() {
    let mut c = Client::open("bad");
    let e = c.err("dfm_check", json!({"profile": "nobody"}));
    assert_eq!(e["code"], "not_found", "{e}");
    assert_eq!(e["message"], "DFM Check: there is no profile \"nobody\"");
    assert!(
        e["hint"].as_str().unwrap().contains("jlcpcb-2l, jlcpcb-4l"),
        "{e}"
    );
    assert!(c.app.project.as_ref().unwrap().dfm.is_empty());
}

/// Q-151: files_folder checks the board's fabrication files read back: the same findings as the engine on those
/// files, no objects to select, what each file was read as, the copper balance; a missing folder is refused.
#[test]
fn dfm_check_of_the_fabrication_files_of_a_folder() {
    let mut c = Client::open("files");
    let written = c.app.generate_outputs(PCB, tr_ui::OutputKind::Gerber);
    let folder = written[0].parent().unwrap().display().to_string();
    let r = c.ok(
        "dfm_check",
        json!({"profile": "aisler-2l", "files_folder": folder}),
    );
    let fab = tr_check::fab::read_fab_dir(std::path::Path::new(&folder), tr_model::units::mm(1.6))
        .unwrap();
    let profile = tr_check::dfm::bundled_profiles()
        .into_iter()
        .find(|p| p.id == "aisler-2l")
        .unwrap();
    let want = tr_check::fab::run_fab(
        &fab,
        &profile,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    assert_eq!(r["errors"].as_u64().unwrap() as usize, want.errors());
    assert_eq!(r["warnings"].as_u64().unwrap() as usize, want.warnings());
    let findings = r["findings"].as_array().unwrap();
    assert_eq!(findings.len(), want.findings.len());
    assert!(findings
        .iter()
        .all(|f| f["objects"].as_array().unwrap().is_empty()));
    assert_eq!(r["files"]["folder"], json!(folder));
    let files = r["files"]["files"].as_array().unwrap();
    assert!(
        files
            .iter()
            .any(|f| f["name"] == "copper_l2.gbr" && f["read_as"] == "copper L2"),
        "{files:?}"
    );
    let checks = r["checks"].as_array().unwrap();
    let text = checks
        .iter()
        .find(|k| k["key"] == "silk_text_height")
        .unwrap();
    assert_eq!(
        (&text["checked"], &text["not_in_files"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(r["copper"].as_array().unwrap().len(), 2);
    assert!(r["summary"]
        .as_str()
        .unwrap()
        .contains(" – fabrication files in "));
    // the board's own result (another run) is replaced, the board is untouched
    assert!(c.app.project.as_ref().unwrap().dfm[PCB].files.is_some());
    let e = c.err(
        "dfm_check",
        json!({"profile": "aisler-2l", "files_folder": "/no/such/folder"}),
    );
    assert_eq!(e["code"], "not_found", "{e}");
}

/// Q-151: in the window (the pump) the check runs on its worker and answers from a later frame; a request sent
/// behind it waits for it (answers keep the order).
#[test]
fn in_the_window_the_dfm_check_answers_from_a_later_frame_and_keeps_the_order() {
    use std::sync::{Arc, Mutex};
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
    let mut c = Client::open("pump");
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let mut pump = tr_mcp::pump::Pump::new(rx, Box::new(out.clone()));
    assert!(pump.server.async_jobs);
    for (id, name, args) in [
        (1, "dfm_check", json!({"profile": "aisler-2l"})),
        (2, "list_dfm_profiles", json!({})),
    ] {
        let line = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        tx.send(tr_mcp::pump::Input::Line(line.to_string()))
            .unwrap();
    }
    let lines = |o: &Out| -> Vec<Value> {
        String::from_utf8(o.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    // the first frame starts the check and answers nothing: the window keeps drawing
    pump.frame(&mut c.app);
    assert!(lines(&out).is_empty());
    assert!(pump.server.pending.is_some());
    for _ in 0..2000 {
        if lines(&out).len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        pump.frame(&mut c.app);
    }
    let l = lines(&out);
    assert_eq!(l.len(), 2, "{l:?}");
    assert_eq!(
        (l[0]["id"].as_u64(), l[1]["id"].as_u64()),
        (Some(1), Some(2))
    );
    assert_eq!(l[0]["result"]["isError"], false, "{}", l[0]);
    assert!(
        l[0]["result"]["structuredContent"]["errors"]
            .as_u64()
            .unwrap()
            >= 5
    );
}
