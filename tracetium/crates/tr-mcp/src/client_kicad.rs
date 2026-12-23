//! The script `mcp_kicad` of the test client ([`crate::client`]): the MCP tools on a native KiCad project in the sample's
//! folder. Kept out of client.rs (G23: client.rs stays under its size ceiling).

use crate::client::{pt, want, Peer};
use crate::client_pict::{drawn_near, picture};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The steps of `mcp_kicad`, in order: the tools on a native KiCad project (`demo.kicad_pro` with two sheets and a
/// board, written beside the sample project by the installed-app test).
pub const KICAD_STEPS: [&str; 10] = [
    "initialize, tools/list",
    "open_project demo.kicad_pro: format kicad, two sheets and the board",
    "read: list_parts R1 … R4, list_nets VOUT / GND / VIN, validate, get_board",
    "sheet edits the file holds: set_text, place_wire, place_net_label – saved into load.kicad_sch",
    "Place Part: list_library_parts (the sheet's symbols, a library of the project's table), place_part syn:R + parts:LED_RED – saved into load.kicad_sch",
    "an edit the file cannot hold: place_power_port answers cannot_save, save is refused, the file keeps its bytes, undo",
    "board edits: place_via + place_track saved into demo.kicad_pcb; a free pad is named as not savable, undo; a new pour saved as a zone",
    "get_image board: the new via is drawn",
    "run_drc, generate_outputs gerber inside the project folder",
    "open_project again: the saved value, label and via; add_document Sheet1.kicad_sch: unsaved, then saved with the root sheet; stdout protocol-only; the window stays when stdin closes",
];

/// `mcp_kicad`: the server process around [`kicad_steps`]. The project is `demo.kicad_pro` in the sample's folder.
pub(crate) fn kicad(
    exe: &Path,
    report: &Path,
    sample: &Path,
    log: &mut Vec<(String, bool, String)>,
    extra: &mut Value,
) -> Result<(), String> {
    let dir: PathBuf = sample
        .parent()
        .map(Path::to_path_buf)
        .ok_or("the sample project path has no folder")?;
    let config = dir.join("McpConfig");
    std::fs::create_dir_all(&config).map_err(|e| format!("{}: {e}", config.display()))?;
    let mut peer = Peer::start(exe, &config, &report.with_extension("stderr.txt"))?;
    let r = kicad_steps(&mut peer, &dir, log, extra);
    let _ = peer.child.kill();
    let _ = peer.child.wait();
    r
}

/// A file of the project as text without carriage returns (the fixtures are written with LF; a saved file keeps
/// the line ends it had).
fn file_text(dir: &Path, name: &str) -> Result<String, String> {
    let p = dir.join(name);
    std::fs::read(&p)
        .map(|b| String::from_utf8_lossy(&b).replace('\r', ""))
        .map_err(|e| format!("{}: {e}", p.display()))
}

#[allow(clippy::too_many_lines)]
fn kicad_steps(
    peer: &mut Peer,
    dir: &Path,
    log: &mut Vec<(String, bool, String)>,
    extra: &mut Value,
) -> Result<(), String> {
    let pass = |log: &mut Vec<(String, bool, String)>, detail: String| {
        let path = KICAD_STEPS[log.len()];
        log.push((path.to_string(), true, detail));
    };
    const ROOT: &str = "demo.kicad_sch";
    const CHILD: &str = "load.kicad_sch";
    const PCB: &str = "demo.kicad_pcb";
    const NEW: &str = "Sheet1.kicad_sch";
    let project = dir.join("demo.kicad_pro").display().to_string();
    let count = |v: &Value, key: &str| v[key].as_array().map_or(0, Vec::len);
    let net_pins = |nets: &Value, name: &str| -> Vec<String> {
        nets["nets"]
            .as_array()
            .and_then(|a| a.iter().find(|n| n["name"] == name))
            .and_then(|n| n["pins"].as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };

    // 1 handshake
    let v = peer.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "tracetium-mcp-client", "version": tr_ui::VERSION}}),
    )?;
    want(v["result"]["serverInfo"]["name"] == "tracetium", || {
        format!("unexpected initialize result {v}")
    })?;
    peer.send_raw(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string())?;
    let v = peer.request("tools/list", json!({}))?;
    let tools = count(&v["result"], "tools");
    want(tools >= 42, || format!("only {tools} tools listed"))?;
    pass(log, format!("{tools} tools"));

    // 2 open the KiCad project by its project file
    let p = peer.tool("open_project", json!({"path": project}))?;
    let docs: Vec<(String, String)> = p["documents"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|d| {
                    (
                        d["document"].as_str().unwrap_or_default().to_string(),
                        d["kind"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let d = |n: &str, k: &str| (n.to_string(), k.to_string());
    want(
        p["project"]["format"] == "kicad"
            && docs == [d(ROOT, "schematic"), d(CHILD, "schematic"), d(PCB, "pcb")],
        || format!("{p}"),
    )?;
    pass(
        log,
        format!("{} with {} documents", p["project"]["name"], docs.len()),
    );

    // 3 read
    let parts = peer.tool("list_parts", json!({}))?;
    let mut names: Vec<String> = parts["parts"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|p| {
                    format!(
                        "{}={}",
                        p["designator"].as_str().unwrap_or("?"),
                        p["comment"].as_str().unwrap_or("?")
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    want(names == ["R1=10k", "R2=10k", "R3=1k", "R4=4k7"], || {
        format!("parts {names:?}")
    })?;
    let nets = peer.tool("list_nets", json!({"source": "schematic"}))?;
    want(
        nets["total"] == 3
            && net_pins(&nets, "VOUT") == ["R1-2", "R2-1", "R3-1", "R4-1"]
            && net_pins(&nets, "GND") == ["R2-2", "R3-2", "R4-2"]
            && net_pins(&nets, "VIN") == ["R1-1"],
        || format!("{nets}"),
    )?;
    let val = peer.tool("validate", json!({}))?;
    want(val["errors"] == 0, || format!("{val}"))?;
    let b = peer.tool("get_board", json!({"document": PCB, "part": "summary"}))?;
    let n = &b["summary"]["counts"];
    want(
        n["components"] == 4 && n["nets"] == 3 && n["tracks"] == 16 && n["vias"] == 1,
        || format!("{b}"),
    )?;
    pass(
        log,
        "4 parts, 3 nets as the reference netlist, 0 errors; board 4 components, 16 tracks, 1 via"
            .into(),
    );

    // 4 sheet edits the format holds, saved into the sheet's own file
    let root_before = file_text(dir, ROOT)?;
    let sheet = peer.tool(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["Component"]}),
    )?;
    let r4 = sheet["objects"][0]["id"].clone();
    for (name, args) in [
        (
            "set_text",
            json!({"document": CHILD, "id": r4, "field": "comment", "text": "5k6"}),
        ),
        (
            "place_wire",
            json!({"document": CHILD, "points": [pt(1000.0, 1000.0), pt(1500.0, 1000.0)]}),
        ),
        (
            "place_net_label",
            json!({"document": CHILD, "at": pt(1000.0, 1000.0), "name": "SENSE"}),
        ),
    ] {
        let r = peer.tool(name, args)?;
        want(r.get("cannot_save").is_none(), || format!("{name}: {r}"))?;
    }
    let saved = peer.tool("save", json!({"document": CHILD}))?;
    want(saved["saved"] == json!([CHILD]), || format!("{saved}"))?;
    let child_saved = file_text(dir, CHILD)?;
    want(
        child_saved.starts_with("(kicad_sch (version 20230121) (generator eeschema)")
            && child_saved.contains("(property \"Value\" \"5k6\"")
            && !child_saved.contains("\"4k7\"")
            && child_saved.contains("(label \"SENSE\"")
            && file_text(dir, ROOT)? == root_before,
        || format!("{CHILD} is not the patched file, or {ROOT} changed"),
    )?;
    pass(
        log,
        "R4 = 5k6, one wire, label SENSE; the format line is kept, the root sheet is untouched"
            .into(),
    );

    // Place › Part through tools (phase 28): the window's two columns, then a symbol the sheet already holds and
    // a symbol of the library the project's sym-lib-table names – both saved into the sheet's own file
    let own = peer.tool("list_library_parts", json!({"document": CHILD}))?;
    let lib = peer.tool(
        "list_library_parts",
        json!({"document": CHILD, "library": "parts"}),
    )?;
    let has = |v: &Value, name: &str| {
        v["parts"]
            .as_array()
            .is_some_and(|a| a.iter().any(|p| p["name"] == name))
    };
    want(
        own["libraries"] == json!(["Symbols of this sheet", "parts"])
            && own["library"] == "Symbols of this sheet"
            && has(&own, "syn:R")
            && has(&lib, "parts:LED_RED")
            && has(&lib, "parts:VBUS"),
        || format!("{own} / {lib}"),
    )?;
    let r5 = peer.tool(
        "place_part",
        json!({"document": CHILD, "name": "syn:R", "at": pt(3000.0, 3000.0), "designator": "R5"}),
    )?;
    let d1 = peer.tool(
        "place_part",
        json!({"document": CHILD, "name": "LED_RED", "library": "parts", "at": pt(3500.0, 3000.0),
            "designator": "D1", "rotation": 90}),
    )?;
    want(
        r5["undo"] == "Place Part R"
            && d1["undo"] == "Place Part LED_RED"
            && r5["object"]["designator"] == "R5"
            && d1["object"]["designator"] == "D1"
            && r5.get("cannot_save").is_none()
            && d1.get("cannot_save").is_none(),
        || format!("{r5} / {d1}"),
    )?;
    peer.refused(
        "place_part",
        json!({"document": CHILD, "name": "parts:NOPE", "at": pt(3000.0, 3500.0)}),
        "not_found",
    )?;
    let saved = peer.tool("save", json!({"document": CHILD}))?;
    want(saved["saved"] == json!([CHILD]), || format!("{saved}"))?;
    let with_parts = file_text(dir, CHILD)?;
    let times = |text: &str, needle: &str| text.matches(needle).count();
    want(
        times(&with_parts, "(lib_id \"syn:R\")") == times(&child_saved, "(lib_id \"syn:R\")") + 1
            && times(&with_parts, "(lib_id \"parts:LED_RED\")") == 1
            && times(&with_parts, "(symbol \"parts:LED_RED\"") == 1
            && with_parts.contains("\"R5\"")
            && with_parts.contains("\"D1\"")
            && file_text(dir, ROOT)? == root_before,
        || format!("{CHILD} does not hold the two placed parts, or {ROOT} changed"),
    )?;
    let listed = peer.tool("list_parts", json!({}))?;
    let designators: Vec<&str> = listed["parts"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| p["designator"].as_str()).collect())
        .unwrap_or_default();
    want(
        designators.contains(&"R5") && designators.contains(&"D1"),
        || format!("{listed}"),
    )?;
    let child_saved = with_parts;
    pass(
        log,
        "libraries: Symbols of this sheet + parts; syn:R placed as R5, parts:LED_RED as D1 (turned 90°), saved: one more syn:R, LED_RED embedded once".into(),
    );

    // 5 an edit the format cannot hold yet
    let r = peer.call(
        "place_power_port",
        json!({"document": CHILD, "at": pt(1500.0, 1000.0), "name": "GND"}),
    )?;
    let reason = r["structuredContent"]["cannot_save"][0]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    want(
        r["isError"] == false
            && r["structuredContent"]["cannot_save"][0]["document"] == CHILD
            && reason.contains("power")
            && r["content"][0]["text"]
                .as_str()
                .is_some_and(|t| t.contains(&reason)),
        || format!("{r}"),
    )?;
    let st = peer.tool("get_status", json!({}))?;
    let noted = |st: &Value, doc: &str| -> Value {
        st["documents"]
            .as_array()
            .and_then(|a| a.iter().find(|d| d["document"] == doc))
            .map_or(Value::Null, |d| d["cannot_save"].clone())
    };
    want(
        noted(&st, CHILD) == reason.as_str() && noted(&st, ROOT).is_null(),
        || format!("{st}"),
    )?;
    peer.refused("save", json!({"document": CHILD}), "failed")?;
    peer.refused("save", json!({}), "failed")?;
    want(file_text(dir, CHILD)? == child_saved, || {
        "a refused save changed the file".to_string()
    })?;
    let u = peer.tool("undo", json!({"document": CHILD}))?;
    want(
        u["undone"] == "Place Power Port" && u.get("cannot_save").is_none(),
        || format!("{u}"),
    )?;
    let st = peer.tool("get_status", json!({}))?;
    want(noted(&st, CHILD).is_null(), || format!("{st}"))?;
    pass(log, reason.clone());

    // 6 board edits
    let pcb_before = file_text(dir, PCB)?;
    let via = peer.tool(
        "place_via",
        json!({"document": PCB, "at": pt(105.0, -70.0), "net": "GND"}),
    )?;
    let tr = peer.tool(
        "place_track",
        json!({"document": PCB, "layer": "F.Cu", "net": "GND", "points": [pt(105.0, -70.0), pt(108.0, -70.0)]}),
    )?;
    want(
        via.get("cannot_save").is_none() && tr.get("cannot_save").is_none(),
        || format!("{via} / {tr}"),
    )?;
    let saved = peer.tool("save", json!({"document": PCB}))?;
    want(saved["saved"] == json!([PCB]), || format!("{saved}"))?;
    let pcb_saved = file_text(dir, PCB)?;
    let n = |t: &str, what: &str| t.matches(what).count();
    want(
        pcb_saved.starts_with("(kicad_pcb (version 20221018) (generator pcbnew)")
            && n(&pcb_saved, "(via ") == n(&pcb_before, "(via ") + 1
            && n(&pcb_saved, "(segment ") == n(&pcb_before, "(segment ") + 1
            // lengths of a tool call are on the nanometre grid of the format: 105 mm is written as 105
            && pcb_saved.contains("(via (at 105 70)")
            && pcb_saved.contains("(segment (start 105 70) (end 108 70)"),
        || {
            format!("{PCB} does not hold one more via at (105 70) and one more segment from it to (108 70)")
        },
    )?;
    // a new pour is saved as a zone list of its own (Q-120 part 4); what the file still cannot hold – a free pad:
    // the format keeps pads only inside footprints – is said at once and the save is refused
    let pour = peer.tool(
        "place_polygon_pour",
        json!({"document": PCB, "layer": "B.Cu", "net": "GND",
            "points": [pt(101.0, -74.0), pt(101.0, -66.0), pt(110.0, -66.0), pt(110.0, -74.0)]}),
    )?;
    want(pour.get("cannot_save").is_none(), || format!("{pour}"))?;
    let pad = peer.tool(
        "place_pad",
        json!({"document": PCB, "at": pt(126.0, -53.0), "name": "MH1"}),
    )?;
    let pour_reason = pad["cannot_save"][0]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    want(pour_reason.contains("free pad"), || format!("{pad}"))?;
    peer.refused("save", json!({"document": PCB}), "failed")?;
    want(file_text(dir, PCB)? == pcb_saved, || {
        "a refused save changed the board file".to_string()
    })?;
    let u = peer.tool("undo", json!({"document": PCB}))?;
    want(
        u["undone"] == "Place Pad" && u.get("cannot_save").is_none(),
        || format!("{u}"),
    )?;
    let saved = peer.tool("save", json!({"document": PCB}))?;
    want(saved["saved"] == json!([PCB]), || format!("{saved}"))?;
    let with_pour = file_text(dir, PCB)?;
    want(
        n(&with_pour, "(zone ") == n(&pcb_saved, "(zone ") + 1
            && with_pour.contains("(xy 101 74)")
            && !with_pour.contains("(filled_polygon"),
        || format!("{PCB} does not hold the new pour as a second, unfilled zone"),
    )?;
    pass(
        log,
        format!("via + track saved; the new pour saved as a zone; {pour_reason}"),
    );

    // 7 the picture
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img, d) = picture(&r)?;
    let (on_via, on_board) = (
        drawn_near(&img, &d, 105.0, -70.0, 0.5),
        drawn_near(&img, &d, 115.0, -70.0, 0.5),
    );
    want(
        img.width() >= 400 && d["units"] == "mm" && on_via > on_board,
        || format!("{on_via} px at the new via, {on_board} px on the bare board; {d}"),
    )?;
    pass(
        log,
        format!(
            "{} x {} px, {on_via} px at the via",
            img.width(),
            img.height()
        ),
    );

    // 8 checks and outputs
    let drc = peer.tool("run_drc", json!({"document": PCB}))?;
    want(count(&drc, "by_rule_type") > 0, || format!("{drc}"))?;
    let out = peer.tool(
        "generate_outputs",
        json!({"document": PCB, "kind": "gerber"}),
    )?;
    let files: Vec<String> = out["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f["path"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    want(
        !files.is_empty()
            && files.iter().all(|f| {
                f.starts_with("Project Outputs for demo/Gerber/") && dir.join(f).is_file()
            }),
        || format!("{out}"),
    )?;
    pass(
        log,
        format!(
            "DRC {} violations, {} Gerber files",
            drc["violations"],
            files.len()
        ),
    );

    // 9 read back, then the protocol checks of every script
    let p = peer.tool("open_project", json!({"path": project}))?;
    want(p["project"]["format"] == "kicad", || format!("{p}"))?;
    let parts = peer.tool("list_parts", json!({}))?;
    let r4 = parts["parts"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["designator"] == "R4"))
        .map_or(Value::Null, |p| p["comment"].clone());
    let labels = peer.tool(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["NetLabel"]}),
    )?;
    let b = peer.tool("get_board", json!({"document": PCB, "part": "summary"}))?;
    let nets = peer.tool("list_nets", json!({"source": "schematic"}))?;
    want(
        r4 == "5k6"
            && labels["total"] == 1
            && b["summary"]["counts"]["vias"] == 2
            && b["summary"]["counts"]["tracks"] == 17
            && net_pins(&nets, "GND") == ["R2-2", "R3-2", "R4-2"],
        || {
            format!(
                "R4 {r4}, labels {}, board {b}, nets {nets}",
                labels["total"]
            )
        },
    )?;
    // Add New › Schematic (Q-354): in memory with its symbol on the root sheet until save writes both files. Last,
    // because an unsaved document makes open_project answer busy.
    let root_before = file_text(dir, ROOT)?;
    let r = peer.call("add_document", json!({"kind": "schematic"}))?;
    let said = r["content"][0]["text"].as_str().unwrap_or_default();
    want(
        r["isError"] == false
            && r["structuredContent"]["document"] == NEW
            && said.contains(NEW)
            && said.contains("not saved yet")
            && !dir.join(NEW).exists()
            && file_text(dir, ROOT)? == root_before,
        || format!("{r}"),
    )?;
    peer.refused("open_project", json!({"path": project}), "busy")?;
    let saved = peer.tool("save", json!({"document": NEW}))?;
    want(
        saved["saved"] == json!([NEW, ROOT])
            && saved["still_modified"] == json!([])
            && file_text(dir, NEW)?.starts_with("(kicad_sch")
            && file_text(dir, ROOT)?.contains(NEW),
        || format!("{saved}"),
    )?;
    let p = peer.tool("open_project", json!({"path": project}))?;
    want(count(&p, "documents") == 4, || format!("{p}"))?;
    want(peer.dirty.is_empty(), || {
        format!(
            "{} of {} stdout lines are not protocol: {:?}",
            peer.dirty.len(),
            peer.seen,
            peer.dirty.first()
        )
    })?;
    let requests = peer.next_id;
    peer.stdin = None;
    std::thread::sleep(Duration::from_millis(1500));
    let state = peer.child.try_wait().map_err(|e| e.to_string())?;
    want(state.is_none(), || {
        format!("the application ended when the client disconnected: {state:?}")
    })?;
    pass(
        log,
        format!(
            "R4 5k6, label SENSE, 2 vias, 17 tracks; {NEW} added, saved with {ROOT}; {} stdout lines for {requests} requests",
            peer.seen
        ),
    );
    extra["requests"] = json!(requests);
    Ok(())
}
