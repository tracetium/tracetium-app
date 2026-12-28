//! Checks, outputs and the picture (spec R3 phase 3) without a window: the tools call the menu commands, the files
//! land in the project's outputs folder, and `get_image` cuts the canvas out of the frame the host hands in.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tr_mcp::pump::{Input, Pump};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

fn sample(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-out-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn call(server: &mut Server, app: &mut TracetiumApp, name: &str, args: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let v: Value = serde_json::from_str(&server.handle(app, &line.to_string()).unwrap()).unwrap();
    assert!(v.get("error").is_none(), "{name}: {v}");
    v["result"].clone()
}

fn ok(server: &mut Server, app: &mut TracetiumApp, name: &str, args: Value) -> Value {
    let r = call(server, app, name, args);
    assert_eq!(r["isError"], false, "{name}: {r}");
    r["structuredContent"].clone()
}

#[test]
fn design_rule_check_returns_the_batch_result() {
    let prj = sample("drc");
    let (mut s, mut app) = (Server::new(), TracetiumApp::new());
    ok(
        &mut s,
        &mut app,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    // the project's only board is found without naming it
    let d = ok(&mut s, &mut app, "run_drc", json!({}));
    assert_eq!(d["document"], "Demo.PcbDoc");
    let p = app.project.as_ref().unwrap();
    let last = p
        .drc
        .get("Demo.PcbDoc")
        .expect("the check ran and its result is kept like after the menu command");
    assert_eq!(d["violations"], last.result.total);
    assert_eq!(
        d["by_rule_type"].as_array().unwrap().len(),
        last.result.summary.len()
    );
    assert_eq!(
        d["listed"].as_array().unwrap().len(),
        last.result.violations.len().min(100)
    );
    assert_eq!(
        d["not_evaluated"].as_array().unwrap().len(),
        last.result.warnings.len()
    );
    for (got, want) in d["listed"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&last.result.violations)
    {
        assert_eq!(got["message"], want.message);
        assert_eq!(got["objects"].as_array().unwrap().len(), want.objects.len());
    }
    // Messages holds the same run (the panel the user sees)
    assert_eq!(d["summary"], app.messages[0]);
    assert!(
        app.messages[0].starts_with("Design Rule Check"),
        "{}",
        app.messages[0]
    );
    let m = ok(&mut s, &mut app, "get_messages", json!({}));
    assert_eq!(m["total"], app.messages.len());
    // a schematic is not a board; refused while the user has a window open
    let r = call(
        &mut s,
        &mut app,
        "run_drc",
        json!({"document": "Top.SchDoc"}),
    );
    assert_eq!(r["structuredContent"]["code"], "wrong_document_kind");
    app.open_new_project();
    let r = call(&mut s, &mut app, "run_drc", json!({}));
    assert_eq!(r["structuredContent"]["code"], "busy");
}

#[test]
fn outputs_are_written_into_the_project_outputs_folder() {
    let prj = sample("files");
    let dir = prj.parent().unwrap().canonicalize().unwrap();
    let (mut s, mut app) = (Server::new(), TracetiumApp::new());
    ok(
        &mut s,
        &mut app,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    let before: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let mut total = 0;
    for kind in [
        "gerber",
        "pick_place",
        "bom",
        "odb",
        "ipc2581",
        "test_point",
        "drill_drawing",
        "dxf",
        "step",
        "netlist",
    ] {
        let o = ok(&mut s, &mut app, "generate_outputs", json!({"kind": kind}));
        let files = o["files"].as_array().unwrap();
        assert!(!files.is_empty(), "{kind}");
        // the lines of this output, whatever stood in the Messages panel before
        let said = o["messages"].as_str().unwrap();
        assert!(
            kind == "netlist" || said.contains(" files → "),
            "{kind}: {said}"
        );
        for f in files {
            let rel = f["path"].as_str().unwrap();
            assert!(rel.starts_with("Project Outputs for Demo"), "{kind}: {rel}");
            let full = dir.join(rel);
            assert!(full.is_file(), "{kind}: {rel}");
            assert_eq!(
                f["bytes"],
                std::fs::metadata(&full).unwrap().len(),
                "{kind}: {rel}"
            );
            assert!(f["bytes"].as_u64().unwrap() > 0, "{kind}: {rel}");
            total += 1;
        }
    }
    assert!(total >= 12, "{total} files");
    // the only new entry in the project folder is the outputs folder; no document became modified
    let mut after: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    after.retain(|n| !before.contains(n));
    assert_eq!(after, ["Project Outputs for Demo"]);
    assert!(app.dirty_documents().is_empty());
    let r = call(
        &mut s,
        &mut app,
        "generate_outputs",
        json!({"kind": "gerber", "document": "Top.SchDoc"}),
    );
    assert_eq!(r["structuredContent"]["code"], "wrong_document_kind");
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

impl Out {
    fn lines(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn send(tx: &std::sync::mpsc::Sender<Input>, id: u64, name: &str, args: Value) {
    let line = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    tx.send(Input::Line(format!("{line}\n"))).unwrap();
}

#[test]
fn the_picture_is_cut_from_the_frame_the_window_delivers() {
    let prj = sample("image");
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let mut pump = Pump::new(rx, Box::new(out.clone()));
    let mut app = TracetiumApp::new();
    send(
        &tx,
        1,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    send(
        &tx,
        2,
        "get_image",
        json!({"document": "Top.SchDoc", "width_px": 400, "region": {"x1": 1000, "y1": 4000, "x2": 5000, "y2": 5000}}),
    );
    send(&tx, 3, "get_status", json!({}));
    assert_eq!(pump.frame(&mut app), 2, "the queue stops at the picture");
    assert!(pump.server.pending.is_some());
    assert_eq!(out.lines().len(), 1);
    assert!(
        app.open_document_tabs().contains(&"Top.SchDoc".to_string()),
        "the tab came to the front"
    );
    // the window draws the document: its canvas is at (200, 100) – (1000, 700) points
    let screen = egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(1000.0, 700.0));
    app.project
        .as_mut()
        .unwrap()
        .views
        .insert("Top.SchDoc".into(), tr_render::View::new(screen));
    // frame 1: the view zooms onto the region; frame 2: the host is asked for a screenshot, once
    assert_eq!(pump.frame(&mut app), 0);
    assert!(!pump.take_screenshot_request());
    let view = app.project.as_ref().unwrap().views["Top.SchDoc"];
    let c = view.to_world(screen.center());
    let near = |a: i64, b: f64| (tr_model::units::to_mil(a) - b).abs() < 1.0;
    assert!(
        near(c.x, 3000.0) && near(c.y, 4500.0),
        "centred on the region: {c:?}"
    );
    assert_eq!(pump.frame(&mut app), 0);
    assert!(pump.take_screenshot_request());
    assert!(!pump.take_screenshot_request());
    assert_eq!(
        pump.frame(&mut app),
        0,
        "still waiting, nothing else answered"
    );
    assert_eq!(out.lines().len(), 1);
    // the frame arrives (1.5 px per point): canvas green, the rest grey
    let mut frame = egui::ColorImage::filled([1800, 1200], egui::Color32::GRAY);
    for y in 150..1050 {
        for x in 300..1500 {
            frame.pixels[y * 1800 + x] = egui::Color32::GREEN;
        }
    }
    assert_eq!(pump.frame_with(&mut app, Some(&frame), 1.5), 0);
    assert!(pump.server.pending.is_none());
    let lines = out.lines();
    assert_eq!(lines.len(), 2);
    let r = &lines[1];
    assert_eq!(r["id"], 2);
    assert_eq!(r["result"]["isError"], false, "{r}");
    let content = r["result"]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    assert_eq!(content[1]["type"], "text");
    let data = &r["result"]["structuredContent"];
    // Q-359: the picture keeps the first block; the structured content follows the summary as JSON text
    assert_eq!(content.len(), 3);
    let json: serde_json::Value =
        serde_json::from_str(content[2]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&json, data);
    assert_eq!(
        (data["width_px"].as_u64(), data["height_px"].as_u64()),
        (Some(400), Some(300))
    );
    assert_eq!(data["units"], "mil");
    // the shown rectangle contains the asked region and the scale converts between picture and sheet
    let shown = &data["shown"];
    assert!(shown["x1"].as_f64().unwrap() <= 1000.0 && shown["x2"].as_f64().unwrap() >= 5000.0);
    assert!(shown["y1"].as_f64().unwrap() <= 4000.0 && shown["y2"].as_f64().unwrap() >= 5000.0);
    let span = shown["x2"].as_f64().unwrap() - shown["x1"].as_f64().unwrap();
    assert!((data["px_per_unit"].as_f64().unwrap() * span - 400.0).abs() < 1.0);
    // the base64 payload is the PNG of the canvas only
    let b64 = content[0]["data"].as_str().unwrap();
    assert!(b64.starts_with("iVBORw0KGgo"), "PNG signature in base64");
    assert_eq!(b64.len() % 4, 0);
    // the request behind the picture is answered now, in order
    assert_eq!(pump.frame(&mut app), 1);
    assert_eq!(out.lines()[2]["id"], 3);
}

#[test]
fn a_picture_without_a_window_is_answered_not_left_waiting() {
    let prj = sample("image-none");
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::default();
    let mut pump = Pump::new(rx, Box::new(out.clone()));
    let mut app = TracetiumApp::new();
    send(
        &tx,
        1,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    send(&tx, 2, "get_image", json!({"document": "Demo.PcbDoc"}));
    send(&tx, 3, "get_image", json!({"document": "Demo.OutJob"}));
    send(
        &tx,
        4,
        "get_image",
        json!({"document": "Top.SchDoc", "region": {"x1": 1, "y1": 1, "x2": 1, "y2": 9}}),
    );
    pump.frame(&mut app);
    // nothing draws: after the waiting limit the call is answered with an error and the queue goes on
    let mut frames = 0;
    while pump.server.pending.is_some() {
        pump.frame(&mut app);
        frames += 1;
        assert!(
            frames <= tr_mcp::pump::IMAGE_FRAMES + 2,
            "the call never ended"
        );
    }
    assert!(frames >= tr_mcp::pump::IMAGE_FRAMES);
    pump.frame(&mut app);
    let lines = out.lines();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[1]["result"]["isError"], true);
    assert_eq!(
        lines[1]["result"]["structuredContent"]["code"],
        "not_available"
    );
    assert_eq!(
        lines[2]["result"]["structuredContent"]["code"],
        "wrong_document_kind"
    );
    assert_eq!(lines[3]["result"]["structuredContent"]["code"], "invalid");
    assert!(app.dirty_documents().is_empty());
}

/// The third sample project (Q-052): a board with exactly one violation of each of the nine newer checks.
fn more_violations(name: &str) -> PathBuf {
    sample(name)
        .parent()
        .unwrap()
        .join("MoreViolations")
        .join("MoreViolations.PrjPcb")
}

const NINE: [&str; 9] = [
    "SMD To Corner",
    "Component Clearance",
    "SMD To Plane",
    "Differential Pairs Routing",
    "Minimum Solder Mask Sliver",
    "Silk To Solder Mask Clearance",
    "Silk To Silk Clearance",
    "Net Antennae",
    "SMD Entry",
];

#[test]
fn get_violations_reads_the_kept_result_in_pages_and_by_rule_type() {
    const V: &str = "MoreViolations.PcbDoc";
    let prj = more_violations("viol");
    let (mut s, mut app) = (Server::new(), TracetiumApp::new());
    ok(
        &mut s,
        &mut app,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    // nothing ran yet: there is no result to read, and reading does not run one
    let r = call(&mut s, &mut app, "get_violations", json!({}));
    assert_eq!(r["structuredContent"]["code"], "not_found", "{r}");
    assert!(!app.project.as_ref().unwrap().drc.contains_key(V));
    let messages_before = app.messages.clone();

    let d = ok(&mut s, &mut app, "run_drc", json!({}));
    let last = app.project.as_ref().unwrap().drc.get(V).unwrap().clone();
    let res = &last.result;
    assert_eq!(d["violations"], res.total);
    assert_eq!(d["listed_total"], res.violations.len());
    // each of the nine checks of Q-052 is counted once, under the catalogue's name
    for name in NINE {
        let row = d["by_rule_type"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing in {}", d["by_rule_type"]));
        assert_eq!(row["violations"], 1, "{name}: {row}");
        assert_eq!(
            d["listed"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["rule_type"] == name)
                .count(),
            1,
            "{name}"
        );
    }
    assert_ne!(app.messages, messages_before);
    let messages = app.messages.clone();

    // the whole list = the kept result, row for row; nothing ran again (Messages untouched)
    let all = ok(&mut s, &mut app, "get_violations", json!({}));
    assert_eq!(all["violations"], res.total);
    assert_eq!(all["listed_total"], res.violations.len());
    assert_eq!(all["matched"], res.violations.len());
    let rows = all["listed"].as_array().unwrap();
    assert_eq!(rows.len(), res.violations.len());
    for (got, want) in rows.iter().zip(&res.violations) {
        assert_eq!(got["message"], want.message);
        assert_eq!(got["rule_type"], want.type_name());
        assert_eq!(got["kind"], format!("{:?}", want.detail));
        assert_eq!(got["objects"].as_array().unwrap().len(), want.objects.len());
        assert_eq!(
            got["object_text"].as_array().unwrap().len(),
            want.object_text.len()
        );
    }
    assert_eq!(app.messages, messages);
    assert_eq!(all["by_rule_type"], d["by_rule_type"]);

    // pages: two rows from the fourth on
    let page = ok(
        &mut s,
        &mut app,
        "get_violations",
        json!({"offset": 3, "limit": 2}),
    );
    assert_eq!(page["offset"], 3);
    assert_eq!(page["listed"].as_array().unwrap().as_slice(), &rows[3..5]);
    let past = ok(
        &mut s,
        &mut app,
        "get_violations",
        json!({"offset": 10_000}),
    );
    assert_eq!(past["listed"].as_array().unwrap().len(), 0);
    assert_eq!(past["matched"], res.violations.len());

    // one rule type, by its display name or its short name in any case
    for name in ["Silk To Silk Clearance", "silktosilkclearance"] {
        let one = ok(
            &mut s,
            &mut app,
            "get_violations",
            json!({"rule_type": name}),
        );
        assert_eq!(one["matched"], 1, "{name}: {one}");
        assert_eq!(one["listed"][0]["rule_type"], "Silk To Silk Clearance");
        assert_eq!(one["listed"][0]["kind"], "SilkToSilk");
        assert_eq!(one["violations"], res.total);
    }
    // a type the board has no violation of: an empty answer; a name that is no rule type: an error
    let none = ok(
        &mut s,
        &mut app,
        "get_violations",
        json!({"rule_type": "Hole Size"}),
    );
    assert_eq!(none["matched"], 0);
    let r = call(
        &mut s,
        &mut app,
        "get_violations",
        json!({"rule_type": "No Such Rule"}),
    );
    assert_eq!(r["structuredContent"]["code"], "not_found", "{r}");

    // Tools › Reset Error Markers forgets the result – the tool says so instead of answering an old list
    assert!(app.reset_error_markers(V));
    let r = call(&mut s, &mut app, "get_violations", json!({}));
    assert_eq!(r["structuredContent"]["code"], "not_found", "{r}");
}

#[test]
fn drc_options_are_the_windows_rows_and_a_change_is_one_undo_step() {
    use tr_model::{DrcList, RuleType};
    const V: &str = "MoreViolations.PcbDoc";
    let prj = more_violations("opts");
    let (mut s, mut app) = (Server::new(), TracetiumApp::new());
    ok(
        &mut s,
        &mut app,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    let o = ok(&mut s, &mut app, "get_drc_options", json!({}));
    // the rows of the window's working copy, tick for tick and lock for lock
    app.open_drc_dialog(V);
    let w = app.drc_dialog.take().expect("the window's working copy");
    assert_eq!(o["document"], V);
    assert_eq!(o["in_file"], true);
    assert_eq!(o["stop_after"], w.options.stop_after());
    let rows = o["rule_types"].as_array().unwrap();
    assert_eq!(rows.len(), tr_model::RULE_TYPES.len());
    for (row, info) in rows.iter().zip(tr_model::RULE_TYPES) {
        assert_eq!(row["name"], info.name);
        assert_eq!(row["used_on"], w.used.contains(&info.ty), "{}", info.name);
        for (list, key) in [(DrcList::Batch, "batch"), (DrcList::Online, "online")] {
            assert_eq!(
                row[key],
                json!(w.options.ticked(list, &info.ty)),
                "{key} {}",
                info.name
            );
            let lock = tr_ui::drc_dialog::tick_state(&w.options, list, &info.ty).err();
            assert_eq!(
                row.get(format!("{key}_locked")).and_then(Value::as_str),
                lock,
                "{key} {}",
                info.name
            );
        }
    }
    let flags = o["report_options"].as_array().unwrap();
    assert_eq!(flags.len(), tr_model::DrcFlag::ALL.len());
    for (row, f) in flags.iter().zip(tr_model::DrcFlag::ALL) {
        assert_eq!(row["label"], f.label());
        assert_eq!(row["on"], w.options.flag(f));
        assert_eq!(row["acts"], tr_ui::drc_dialog::flag_acts(f));
    }
    let row = |o: &Value, name: &str| {
        o["rule_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    assert_eq!(row(&o, "Silk To Silk Clearance")["batch"], true);
    assert_eq!(row(&o, "SMD To Plane")["online_locked"], "batch check only");

    // the check with every type, then Silk To Silk unticked for the batch check: the next run leaves it out
    let d = ok(&mut s, &mut app, "run_drc", json!({}));
    let total = d["violations"].as_u64().unwrap();
    let revision = |app: &mut TracetiumApp| {
        app.project
            .as_mut()
            .unwrap()
            .board_editor(V)
            .unwrap()
            .revision
    };
    let before = revision(&mut app);
    let r = ok(
        &mut s,
        &mut app,
        "set_drc_options",
        json!({"batch_off": ["Silk To Silk Clearance"], "stop_after": 250}),
    );
    assert_eq!(r["undo"], "Design Rule Checker Options");
    assert_eq!(r["modified"], json!([V]));
    assert_eq!(r["stop_after"], 250);
    assert_eq!(row(&r, "Silk To Silk Clearance")["batch"], false);
    assert_eq!(revision(&mut app), before + 1, "one undo step");
    assert!(
        app.drc_dialog.is_none(),
        "the window is not left open behind the tool"
    );
    {
        let p = app.project.as_mut().unwrap();
        let b = &p.board_editor(V).unwrap().board;
        assert_eq!(
            b.drc_options()
                .ticked(DrcList::Batch, &RuleType::SilkToSilkClearance),
            Some(false)
        );
        assert_eq!(b.drc_options().stop_after(), 250);
    }
    // no check ran by itself: the kept result still is the first run's
    let kept = ok(&mut s, &mut app, "get_violations", json!({}));
    assert_eq!(kept["violations"], total);
    let d2 = ok(&mut s, &mut app, "run_drc", json!({}));
    assert_eq!(d2["violations"], total - 1, "{d2}");
    assert!(d2["by_rule_type"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["name"] != "Silk To Silk Clearance" || t["violations"] == 0));
    let gone = ok(
        &mut s,
        &mut app,
        "get_violations",
        json!({"rule_type": "Silk To Silk Clearance"}),
    );
    assert_eq!(gone["matched"], 0);

    // asking for what already holds changes nothing and says so
    let r = call(
        &mut s,
        &mut app,
        "set_drc_options",
        json!({"batch_off": ["Silk To Silk Clearance"]}),
    );
    assert_eq!(r["structuredContent"]["code"], "invalid", "{r}");
    // a tick the window does not offer is refused with the row's sentence, and NOTHING of the call is applied
    let at = revision(&mut app);
    let r = call(
        &mut s,
        &mut app,
        "set_drc_options",
        json!({"batch_on": ["Silk To Silk Clearance"], "online_on": ["SMD To Plane"]}),
    );
    assert_eq!(r["structuredContent"]["code"], "invalid", "{r}");
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("batch check only"),
        "{r}"
    );
    assert_eq!(revision(&mut app), at);
    let r = call(
        &mut s,
        &mut app,
        "set_drc_options",
        json!({"batch_on": ["No Such Rule"]}),
    );
    assert_eq!(r["structuredContent"]["code"], "not_found", "{r}");
    assert_eq!(revision(&mut app), at);

    // saved with the board: a second application reads the tick and the limit
    ok(&mut s, &mut app, "save", json!({"document": V}));
    let (mut s2, mut app2) = (Server::new(), TracetiumApp::new());
    ok(
        &mut s2,
        &mut app2,
        "open_project",
        json!({"path": prj.display().to_string()}),
    );
    let o2 = ok(&mut s2, &mut app2, "get_drc_options", json!({}));
    assert_eq!(o2["stop_after"], 250);
    assert_eq!(row(&o2, "Silk To Silk Clearance")["batch"], false);
    assert_eq!(o2["rule_types"], r_types(&mut s, &mut app));

    // Edit › Undo takes the step back (the user's own command on the first application)
    let u = ok(&mut s, &mut app, "undo", json!({"document": V}));
    assert_eq!(u["undone"], "Design Rule Checker Options");
    let o3 = ok(&mut s, &mut app, "get_drc_options", json!({}));
    assert_eq!(o3["stop_after"], o["stop_after"]);
    assert_eq!(o3["rule_types"], o["rule_types"]);

    // refused while the user has the window open – their working copy is left alone
    app.open_drc_dialog(V);
    let r = call(
        &mut s,
        &mut app,
        "set_drc_options",
        json!({"stop_after": 10}),
    );
    assert_eq!(r["structuredContent"]["code"], "busy", "{r}");
    assert!(app.drc_dialog.is_some());
}

fn r_types(s: &mut Server, app: &mut TracetiumApp) -> Value {
    ok(s, app, "get_drc_options", json!({}))["rule_types"].clone()
}
