//! A script-driven MCP client for the installed-app proof (`tracetium --ui-script mcp_m1 <report> <sample project>`;
//! `mcp_kicad` = the same on a native KiCad project in the sample's folder, in client_kicad.rs; `mcp_lib` =
//! footprint_wizard + create_symbol, in client_lib.rs; `mcp_harness` = the harness library tools, in client_harness.rs):
//! it starts a SECOND process of the same executable with `--mcp` and pipes, performs the handshake and drives the
//! reachable steps of the "small board from nothing" scenario through tool calls only – what a chat client does,
//! with the real window. The report has the shape of the ui-script reports (`ok`, `steps_done`, `steps_total`,
//! `steps`), so the installed-app tests check it like any other step.
//!
//! This client is ours; that a third-party chat client can drive the server is not proven by it.

use crate::client_pict::{drawn_near, grown_square_mm2, picture, pixel_at, tinted};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Longest wait for one answer.
const ANSWER: Duration = Duration::from_secs(60);

/// The steps of `mcp_m1`, in order (the report's `steps_total`).
pub const M1_STEPS: [&str; 37] = [
    "initialize",
    "tools/list: every tool of version 1",
    "get_status: no project",
    "create_project: refused outside the allowed folders, the projects folder by default, M1 in an --mcp-root folder",
    "add_document schematic + pcb, save both",
    "list_library_parts: RES in the sample library",
    "place_part: 20 x RES",
    "place_wire: chain and two stubs",
    "place_net_label x 2, place_power_port x 2",
    "get_sheet: what was placed",
    "annotate quiet: R1 … R20; annotate update (the Annotate window): dry run, another order, undo",
    "validate: 0 errors, 21 nets",
    "get_image sheet: the first part is drawn",
    "undo / redo: one step, like Edit › Undo",
    "save: files on disk",
    "refused: a file outside the project folder; another project while a document is unsaved",
    "sheet edits: place_port / junction / no_erc, set_text, move_objects, select, delete_objects, number_sheets",
    "sheet structure: place_bus, place_bus_entry x 2, place_text, place_text_frame + set_text_frame (border colour), place_sheet_symbol – read back, drawn, saved, deleted; fill_title_block",
    "sheet drawings: draw_line, draw_polygon, draw_rectangle (not filled), draw_ellipse, draw_arc – read back, drawn, saved, deleted",
    "open_project sample: get_board (with classes and differential pairs), get_rules, list_nets, filter",
    "run_drc: the batch result",
    "generate_outputs: gerber, bom, pick_place, netlist on disk",
    "get_image board",
    "board edits: place_pad / via / track, move_component, select, picture, save, read back",
    "board routing and rules: set_grid, set_rule, route_track with two vias, picture, save, read back, smart_pdf",
    "board shape and pours: set_board_shape 50 x 40 mm, place_polygon_pour GND, a track + repour, place_cutout (pour cutout, board cutout), slice_polygon_pour, convert_selection, move_board_shape, picture, save, read back",
    "open_project M1 again: the same parts and nets",
    "M1 board: place_directive (net class Mid on MID_A), place_compile_mask over R20 (out of the nets, back when collapsed, deleted), update_pcb (dry run, then 20 footprints and the classes), board shape, parts moved onto it, chain routed with a layer change, GND vias and pour on the bottom layer with set_polygon_pour, DRC, outputs, picture, save, read back in sync",
    "M1 board: a part deleted on the sheet is removed from the board by update_pcb and saved; put back, it is placed again",
    "M1 board: list_footprints, add_existing_document (a second footprint library), set_footprint R1 = R0805, update_pcb exchanges the footprint, saved, in sync",
    "M1 board: footprint_wizard refused while the only footprint library lies outside the project folder, nothing written, update_pcb in sync",
    "M1 board rules: add_rule Width_Power, set_rule priority + new_name, add_rule Clearance 20 mm seen by run_drc, delete_rule, saved, read back",
    "M1 board drawing: place_string, place_arc, place_fill, place_region – listed by get_board, drawn, saved, read back",
    "M1 board view: get_board connections, set_net (colour, Hide Connections), set_connections, measure_distance, set_pour_order – in the picture, saved, read back",
    "protocol errors are answered",
    "stdout carried protocol lines only",
    "stdin closed: the window stays",
];

/// A two-pad part of a board as the client reads it: (designator, [(pad position mm, net name); pad 1, pad 2]).
type BoardPart = (String, [((f64, f64), String); 2]);

pub(crate) struct Peer {
    pub(crate) child: Child,
    pub(crate) stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    pub(crate) next_id: u64,
    /// Lines read from the server's stdout / of them not a JSON-RPC message.
    pub(crate) seen: usize,
    pub(crate) dirty: Vec<String>,
}

impl Peer {
    pub(crate) fn start(exe: &Path, config: &Path, stderr: &Path) -> Result<Peer, String> {
        Peer::start_with(exe, config, stderr, None, &[])
    }

    /// `documents` stands in for the user's Documents folder (the projects folder is `<documents>/Tracetium/Projects`,
    /// D-079); `roots` are passed as `--mcp-root <folder>` each.
    pub(crate) fn start_with(
        exe: &Path,
        config: &Path,
        stderr: &Path,
        documents: Option<&Path>,
        roots: &[&Path],
    ) -> Result<Peer, String> {
        let err =
            std::fs::File::create(stderr).map_err(|e| format!("{}: {e}", stderr.display()))?;
        let mut cmd = Command::new(exe);
        cmd.arg("--mcp");
        for r in roots {
            cmd.arg("--mcp-root").arg(r);
        }
        if let Some(d) = documents {
            cmd.env("TRACETIUM_DOCUMENTS_DIR", d);
        }
        let mut child = cmd
            .env("TRACETIUM_CONFIG_DIR", config)
            // Q-139: a test window – inactive, in the corner, real pointer / keys ignored (tracetium src/nofocus.rs)
            .env("TRACETIUM_TEST_WINDOW", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()
            .map_err(|e| format!("cannot start {} --mcp: {e}", exe.display()))?;
        let stdin = child.stdin.take();
        let out = child.stdout.take().ok_or("the server has no stdout pipe")?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Peer {
            child,
            stdin,
            lines: rx,
            next_id: 0,
            seen: 0,
            dirty: Vec::new(),
        })
    }

    pub(crate) fn send_raw(&mut self, line: &str) -> Result<(), String> {
        let w = self.stdin.as_mut().ok_or("stdin is closed")?;
        writeln!(w, "{line}")
            .and_then(|()| w.flush())
            .map_err(|e| format!("cannot write to the server: {e}"))
    }

    /// The next protocol line (anything else on stdout is recorded as dirt and skipped).
    fn read(&mut self) -> Result<Value, String> {
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("no answer within {} s", ANSWER.as_secs()))?;
            self.seen += 1;
            match serde_json::from_str::<Value>(&line) {
                Ok(v) if v["jsonrpc"] == "2.0" => return Ok(v),
                _ => self.dirty.push(line.chars().take(120).collect()),
            }
        }
    }

    /// A request; the response with the same id (as a whole message).
    pub(crate) fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send_raw(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        )?;
        let v = self.read()?;
        if v["id"] != id {
            return Err(format!("answer to request {id} has id {}", v["id"]));
        }
        Ok(v)
    }

    /// `tools/call`: the whole result object (content, structuredContent, isError).
    pub(crate) fn call(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let v = self.request("tools/call", json!({"name": name, "arguments": args}))?;
        if let Some(e) = v.get("error") {
            return Err(format!("{name}: protocol error {e}"));
        }
        let r = v["result"].clone();
        same_json_text(name, &r)?;
        Ok(r)
    }

    /// A tool call that must succeed: its structured content.
    pub(crate) fn tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let r = self.call(name, args)?;
        if r["isError"] != false {
            return Err(format!(
                "{name}: {}",
                r["content"][0]["text"]
                    .as_str()
                    .unwrap_or("error without text")
            ));
        }
        Ok(r["structuredContent"].clone())
    }

    /// A tool call that must be refused with `code`.
    pub(crate) fn refused(&mut self, name: &str, args: Value, code: &str) -> Result<(), String> {
        let r = self.call(name, args)?;
        if r["isError"] == true && r["structuredContent"]["code"] == code {
            return Ok(());
        }
        Err(format!("{name}: expected the error {code}, got {r}"))
    }
}

/// Q-359 (MCP 2025-06-18): every tool answer, success or refusal, has an object `structuredContent`, the summary as the
/// first text block and the same JSON serialized as the last text block.
fn same_json_text(name: &str, r: &Value) -> Result<(), String> {
    let texts: Vec<&str> = r["content"]
        .as_array()
        .map(|c| {
            c.iter()
                .filter_map(|b| (b["type"] == "text").then(|| b["text"].as_str()).flatten())
                .collect()
        })
        .unwrap_or_default();
    let json = texts
        .last()
        .and_then(|t| serde_json::from_str::<Value>(t).ok());
    want(
        r["structuredContent"].is_object()
            && texts.len() == 2
            && json.as_ref() == Some(&r["structuredContent"]),
        || format!("{name}: content text blocks are not [summary, JSON of structuredContent]: {r}"),
    )
}

pub(crate) fn want(cond: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(what())
    }
}

pub(crate) fn pt(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y})
}

pub(crate) fn xy(v: &Value) -> (f64, f64) {
    (
        v[0].as_f64().unwrap_or(f64::NAN),
        v[1].as_f64().unwrap_or(f64::NAN),
    )
}

/// Run script `name` against `exe --mcp`; the report goes to `report`. `sample` = the synthetic sample project file
/// (its folder holds the sample library and receives the work folders). Returns true when every step passed.
pub fn run(name: &str, exe: &Path, report: &Path, sample: &Path) -> bool {
    let t0 = Instant::now();
    // Q-207: the sample folder may be given relative to the working directory (rust.yml). A client names files
    // by absolute paths – in a tool argument a relative path means "relative to the open project's folder".
    let (report, sample) = (
        std::path::absolute(report).unwrap_or_else(|_| report.to_path_buf()),
        std::path::absolute(sample).unwrap_or_else(|_| sample.to_path_buf()),
    );
    let (report, sample) = (report.as_path(), sample.as_path());
    let mut log: Vec<(String, bool, String)> = Vec::new();
    let mut extra = json!({});
    let steps: &[&str] = match name {
        "mcp_m1" => &M1_STEPS,
        "mcp_kicad" => &crate::client_kicad::KICAD_STEPS,
        "mcp_lib" => &crate::client_lib::LIB_STEPS,
        "mcp_harness" => &crate::client_harness::HARNESS_STEPS,
        _ => &[],
    };
    let r = match name {
        "mcp_m1" => m1(exe, report, sample, &mut log, &mut extra),
        "mcp_kicad" => crate::client_kicad::kicad(exe, report, sample, &mut log, &mut extra),
        "mcp_lib" => crate::client_lib::lib(exe, report, sample, &mut log, &mut extra),
        "mcp_harness" => crate::client_harness::harness(exe, report, sample, &mut log, &mut extra),
        _ => {
            log.push((name.to_string(), false, "unknown MCP client script".into()));
            Ok(())
        }
    };
    if let Err(e) = r {
        // the step that failed is the first one not logged yet
        let path = steps
            .get(log.len())
            .copied()
            .unwrap_or("after the last step");
        log.push((path.to_string(), false, e));
    }
    let done = log.iter().filter(|l| l.1).count();
    let total = steps.len().max(1);
    let ok = done == total && log.len() == total;
    let steps: Vec<Value> = log
        .iter()
        .enumerate()
        .map(|(i, (path, ok, detail))| json!({"path": path, "step": i + 1, "ok": ok, "frames": 0, "detail": detail}))
        .collect();
    extra["wall_ms"] = json!(t0.elapsed().as_millis() as u64);
    let rep = json!({"ok": ok, "script": name, "version": tr_ui::VERSION, "os": std::env::consts::OS,
        "steps_total": total, "steps_done": done, "frames": 0, "extra": extra, "steps": steps});
    if let Err(e) = std::fs::write(report, format!("{rep}\n")) {
        eprintln!("cannot write {}: {e}", report.display());
        return false;
    }
    ok
}

fn m1(
    exe: &Path,
    report: &Path,
    sample: &Path,
    log: &mut Vec<(String, bool, String)>,
    extra: &mut Value,
) -> Result<(), String> {
    let sample_dir: PathBuf = sample
        .parent()
        .map(Path::to_path_buf)
        .ok_or("the sample project path has no folder")?;
    let lib = sample_dir.join("Sample.SchLib");
    let work = sample_dir.join("McpWork");
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let config = sample_dir.join("McpConfig");
    std::fs::create_dir_all(&config).map_err(|e| format!("{}: {e}", config.display()))?;
    let s = |p: &Path| p.display().to_string();
    // D-079 (Q-162): the user's Documents folder is a folder of the test; the work folder is allowed with --mcp-root
    let documents = sample_dir.join("McpDocuments");
    let mut peer = Peer::start_with(
        exe,
        &config,
        &report.with_extension("stderr.txt"),
        Some(&documents),
        &[&work],
    )?;
    let r = m1_steps(&mut peer, &s(sample), &s(&lib), &work, log, extra);
    // whatever happened: the server process must not outlive the test
    let _ = peer.child.kill();
    let _ = peer.child.wait();
    r
}

#[allow(clippy::too_many_lines)]
fn m1_steps(
    peer: &mut Peer,
    sample: &str,
    lib: &str,
    work: &Path,
    log: &mut Vec<(String, bool, String)>,
    extra: &mut Value,
) -> Result<(), String> {
    let pass = |log: &mut Vec<(String, bool, String)>, detail: String| {
        let path = M1_STEPS[log.len()];
        log.push((path.to_string(), true, detail));
    };
    const SCH: &str = "Main.SchDoc";

    // 1 initialize
    let v = peer.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "tracetium-mcp-client", "version": tr_ui::VERSION}}),
    )?;
    let init = &v["result"];
    want(
        init["serverInfo"]["name"] == "tracetium" && init["capabilities"]["tools"].is_object(),
        || format!("unexpected initialize result {v}"),
    )?;
    peer.send_raw(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string())?;
    pass(
        log,
        format!(
            "protocol {} server {}",
            init["protocolVersion"], init["serverInfo"]["version"]
        ),
    );

    // 2 tools/list
    let v = peer.request("tools/list", json!({}))?;
    let names: Vec<String> = v["result"]["tools"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for t in [
        "get_status",
        "open_project",
        "create_project",
        "add_document",
        "open_document",
        "get_sheet",
        "get_board",
        "list_parts",
        "list_nets",
        "list_library_parts",
        "get_rules",
        "get_messages",
        "assembly_summary",
        "assembly_check",
        "get_image",
        "place_part",
        "place_wire",
        "place_net_label",
        "place_power_port",
        "annotate",
        "validate",
        "run_drc",
        "generate_outputs",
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
        "filter",
        "list_filter_keywords",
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
        "set_polygon_pour",
        "place_cutout",
        "number_sheets",
        "get_project_options",
        "set_project_options",
        "update_pcb",
        "convert_selection",
        "slice_polygon_pour",
        "combine_polygons",
        "subtract_polygon",
        "explode_polygons",
        "move_board_shape",
        "place_bus",
        "place_bus_entry",
        "place_text",
        "place_text_frame",
        "set_text_frame",
        "fill_title_block",
        "place_sheet_symbol",
        "draw_line",
        "draw_polygon",
        "draw_rectangle",
        "draw_ellipse",
        "draw_arc",
        "list_footprints",
        "set_footprint",
        "add_existing_document",
        "add_rule",
        "delete_rule",
        "place_string",
        "place_arc",
        "place_fill",
        "place_region",
        "set_pour_order",
        "set_net",
        "set_connections",
        "measure_distance",
    ] {
        want(names.iter().any(|n| n == t), || {
            format!("tool {t} is not listed")
        })?;
    }
    pass(log, format!("{} tools", names.len()));

    // 3 get_status
    let st = peer.tool("get_status", json!({}))?;
    want(
        st["project"].is_null() && st["waiting_for_user"].is_null(),
        || format!("{st}"),
    )?;
    pass(log, format!("version {}", st["version"]));

    // 4 create_project (M1 step 1). D-079 (Q-162): a folder that is neither the projects folder nor an --mcp-root
    // folder is refused; without location the project goes into <Documents>/Tracetium/Projects, created when missing
    let sample_dir = work.parent().ok_or("the work folder has no parent")?;
    let outside = sample_dir.join("McpOutside");
    std::fs::create_dir_all(&outside).map_err(|e| format!("{}: {e}", outside.display()))?;
    peer.refused(
        "create_project",
        json!({"location": outside.display().to_string(), "name": "Out"}),
        "not_allowed",
    )?;
    want(!outside.join("Out").exists(), || {
        "a refused create_project wrote files".to_string()
    })?;
    let first = peer.tool("create_project", json!({"name": "First"}))?;
    let projects = sample_dir
        .join("McpDocuments")
        .join("Tracetium")
        .join("Projects");
    want(
        projects.join("First").join("First.PrjPcb").is_file(),
        || {
            format!(
                "no First.PrjPcb in the projects folder {} – {first}",
                projects.display()
            )
        },
    )?;
    let p = peer.tool(
        "create_project",
        json!({"location": work.display().to_string(), "name": "M1"}),
    )?;
    let dir = work.join("M1");
    want(dir.join("M1.PrjPcb").is_file(), || {
        format!("no project file in {}", dir.display())
    })?;
    pass(
        log,
        format!(
            "refused outside; {}; {}",
            first["project"]["file"], p["project"]["file"]
        ),
    );

    // 5 add_document + first save (M1 step 2)
    for (kind, file) in [("schematic", SCH), ("pcb", "Main.PcbDoc")] {
        let d = peer.tool("add_document", json!({"kind": kind}))?;
        let saved = peer.tool(
            "save",
            json!({"document": d["document"], "file_name": file}),
        )?;
        want(
            saved["saved"] == json!([file]) && dir.join(file).is_file(),
            || format!("{file} not saved: {saved}"),
        )?;
    }
    pass(log, "Main.SchDoc, Main.PcbDoc".into());

    // 6 the sample library (M1 step 3)
    let l = peer.tool("list_library_parts", json!({"library": lib}))?;
    let res = l["parts"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["name"] == "RES"))
        .ok_or_else(|| format!("no RES in {l}"))?;
    want(res["pins"] == 2, || format!("RES pins: {res}"))?;
    pass(log, format!("{} components", l["total"]));

    // 7 twenty parts on a 5 x 4 grid
    let mut pins: Vec<[(f64, f64); 2]> = Vec::new();
    for i in 0..20 {
        let at = (
            1000.0 + 1000.0 * f64::from(i % 5),
            1500.0 + 1000.0 * f64::from(i / 5),
        );
        let r = peer.tool(
            "place_part",
            json!({"document": SCH, "name": "RES", "at": pt(at.0, at.1)}),
        )?;
        let o = &r["object"];
        let pin = |n: &str| {
            o["pins"]
                .as_array()
                .and_then(|a| a.iter().find(|p| p["number"] == n))
                .map(|p| xy(&p["at"]))
                .ok_or_else(|| format!("part {i}: no pin {n} in {o}"))
        };
        want(r["undo"] == "Place Part RES" && xy(&o["at"]) == at, || {
            format!("part {i}: {r}")
        })?;
        pins.push([pin("1")?, pin("2")?]);
    }
    pass(log, "20 parts, pins returned".into());

    // 8 a chain pin 2 → pin 1 of the next part, a stub at both ends
    let mut wires = 0;
    for i in 0..19 {
        let (a, b) = (pins[i][1], pins[i + 1][0]);
        let mut points = vec![pt(a.0, a.1)];
        if a.1 != b.1 {
            let mid = a.1 + 500.0;
            for q in [
                (a.0 + 300.0, a.1),
                (a.0 + 300.0, mid),
                (b.0 - 300.0, mid),
                (b.0 - 300.0, b.1),
            ] {
                points.push(pt(q.0, q.1));
            }
        }
        points.push(pt(b.0, b.1));
        let w = peer.tool("place_wire", json!({"document": SCH, "points": points}))?;
        want(w["undo"] == "Place Wire", || format!("{w}"))?;
        wires += 1;
    }
    let (first, last) = (pins[0][0], pins[19][1]);
    let ends = [
        (first, (first.0, first.1 + 200.0)),
        (last, (last.0, last.1 - 200.0)),
    ];
    for (a, b) in ends {
        peer.tool(
            "place_wire",
            json!({"document": SCH, "points": [pt(a.0, a.1), pt(b.0, b.1)]}),
        )?;
        wires += 1;
    }
    pass(log, format!("{wires} wires"));

    // 9 net labels and power ports
    for (i, name) in [(3usize, "MID_A"), (11, "MID_B")] {
        let r = peer.tool(
            "place_net_label",
            json!({"document": SCH, "at": pt(pins[i][1].0, pins[i][1].1), "name": name}),
        )?;
        want(r["undo"] == "Place Net Label", || format!("{r}"))?;
    }
    for ((_, tip), name, style, deg) in [
        (ends[0], "VCC", "Bar", 90),
        (ends[1], "GND", "Power Ground", 270),
    ] {
        let r = peer.tool(
            "place_power_port",
            json!({"document": SCH, "at": pt(tip.0, tip.1), "name": name, "style": style, "orientation": deg}),
        )?;
        want(r["undo"] == "Place Power Port", || format!("{r}"))?;
    }
    pass(log, "MID_A, MID_B, VCC, GND".into());

    // 10 read back
    let count = |peer: &mut Peer, kind: &str| -> Result<u64, String> {
        Ok(peer.tool(
            "get_sheet",
            json!({"document": SCH, "kinds": [kind], "limit": 1}),
        )?["total"]
            .as_u64()
            .unwrap_or(0))
    };
    let got = (
        count(peer, "Component")?,
        count(peer, "Wire")?,
        count(peer, "NetLabel")?,
        count(peer, "PowerPort")?,
    );
    want(got == (20, 21, 2, 2), || {
        format!("components / wires / labels / power ports = {got:?}")
    })?;
    pass(log, format!("{got:?}"));

    // 11 annotate (M1 step 4). First the Annotate window's proposal for another order of processing – a dry run
    // writes nothing
    let by_id = |v: &Value| -> Vec<(u64, String)> {
        let mut m: Vec<(u64, String)> = v["parts"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| {
                        (
                            p["id"].as_u64().unwrap_or(0),
                            p["designator"].as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        m.sort();
        m
    };
    let dry = peer.tool(
        "annotate",
        json!({"mode": "update", "dry_run": true, "order": "across_then_down"}),
    )?;
    let unannotated = by_id(&peer.tool("list_parts", json!({}))?);
    want(
        dry["dry_run"] == true
            && dry["pending"] == 20
            && dry["changed"] == 0
            && dry["proposed"].as_array().is_some_and(|a| {
                a.len() == 20
                    && a.iter()
                        .all(|r| r["proposed"].as_str().is_some_and(|d| !d.ends_with('?')))
            })
            && unannotated.len() == 20
            && unannotated.iter().all(|p| p.1.ends_with('?')),
        || format!("annotate dry run: {dry}; parts {unannotated:?}"),
    )?;
    let a = peer.tool("annotate", json!({"mode": "quiet"}))?;
    want(a["changed"] == 20, || format!("{a}"))?;
    // the window's way: Reset All, another order, Update, Accept, Execute – other numbers on the same parts, one
    // undo step for the sheet; then the first order is stored again
    let quiet = by_id(&peer.tool("list_parts", json!({}))?);
    let upd = peer.tool(
        "annotate",
        json!({"mode": "update", "first": "reset_all", "order": "across_then_down"}),
    )?;
    let other = by_id(&peer.tool("list_parts", json!({}))?);
    let n_upd = upd["changed"].as_u64().unwrap_or(0);
    want(
        n_upd >= 2
            && upd["designators"].as_array().map(Vec::len) == Some(n_upd as usize)
            && upd["failed"] == json!([])
            && upd["configuration"]["order"] == "across_then_down"
            && other != quiet
            && other.iter().all(|p| !p.1.ends_with('?')),
        || format!("annotate update: {upd}"),
    )?;
    let back = peer.tool("undo", json!({"document": "Main.SchDoc"}))?;
    let again = by_id(&peer.tool("list_parts", json!({}))?);
    want(
        back["undone"] == "Annotate Schematics" && again == quiet,
        || format!("undo of annotate update: {back}; {again:?}"),
    )?;
    let none = peer.tool(
        "annotate",
        json!({"mode": "update", "order": "up_then_across"}),
    )?;
    want(
        none["changed"] == 0
            && none["pending"] == 0
            && none["configuration"]["order"] == "up_then_across",
        || format!("annotate update with nothing to do: {none}"),
    )?;
    let parts = peer.tool("list_parts", json!({}))?;
    let mut des: Vec<String> = parts["parts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p["designator"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    des.sort();
    des.dedup();
    want(
        des.len() == 20 && des.iter().all(|d| !d.ends_with('?')),
        || format!("designators {des:?}"),
    )?;
    pass(
        log,
        format!(
            "20 designators numbered; before: dry run of the Annotate window (across then down) proposes 20, writes none; after: Reset All + across then down renumbers {n_upd} parts in one undo step, undone"
        ),
    );

    // 12 validate (M1 step 5)
    let v = peer.tool("validate", json!({}))?;
    want(v["errors"] == 0, || format!("{v}"))?;
    let nets = peer.tool("list_nets", json!({}))?;
    want(nets["total"] == 21, || format!("{} nets", nets["total"]))?;
    for (n, k) in [("VCC", 1), ("GND", 1), ("MID_A", 2), ("MID_B", 2)] {
        let net = nets["nets"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["name"] == n));
        want(
            net.is_some_and(|x| x["pins"].as_array().map(Vec::len) == Some(k)),
            || format!("net {n}: {net:?}"),
        )?;
    }
    pass(log, v["summary"].as_str().unwrap_or_default().to_string());

    // 13 the picture shows the first part (and nothing where nothing is)
    let r = peer.call(
        "get_image",
        json!({"document": SCH, "region": {"x1": 400, "y1": 900, "x2": 2600, "y2": 2100}}),
    )?;
    let (img, d) = picture(&r)?;
    want(img.width() >= 400, || {
        format!("picture only {} px wide", img.width())
    })?;
    let (on_part, off) = (
        drawn_near(&img, &d, 1000.0, 1500.0, 150.0),
        drawn_near(&img, &d, 1500.0, 1100.0, 100.0),
    );
    want(on_part > 50 && off == 0, || {
        format!("{on_part} drawn pixels at the part, {off} on empty sheet; {d}")
    })?;
    pass(
        log,
        format!(
            "{} x {} px, {on_part} px of the part",
            img.width(),
            img.height()
        ),
    );

    // 14 undo / redo
    let u = peer.tool("undo", json!({"document": SCH}))?;
    want(u["undone"] == "Annotate Schematics", || format!("{u}"))?;
    let parts = peer.tool("list_parts", json!({}))?;
    let open = parts["parts"].as_array().map(|a| {
        a.iter()
            .filter(|p| p["designator"].as_str().is_some_and(|d| d.ends_with('?')))
            .count()
    });
    want(open == Some(20), || {
        format!("after undo {open:?} parts are unannotated")
    })?;
    let r = peer.tool("redo", json!({"document": SCH}))?;
    want(r["redone"] == "Annotate Schematics", || format!("{r}"))?;
    pass(log, "Annotate Schematics undone and redone".into());

    // 15 save (M1 step 15, first half)
    let before = std::fs::metadata(work.join("M1").join(SCH))
        .map(|m| m.len())
        .unwrap_or(0);
    let saved = peer.tool("save", json!({}))?;
    let after = std::fs::metadata(work.join("M1").join(SCH))
        .map(|m| m.len())
        .unwrap_or(0);
    want(
        saved["saved"] == json!([SCH]) && saved["still_modified"] == json!([]) && after > before,
        || format!("{saved}; file {before} → {after} bytes"),
    )?;
    pass(log, format!("{SCH} {after} bytes"));

    // 16 the limits hold
    let extra_doc = peer.tool("add_document", json!({"kind": "schematic"}))?["document"].clone();
    peer.refused(
        "save",
        json!({"document": extra_doc, "file_name": "../Escaped.SchDoc"}),
        "outside_project",
    )?;
    want(!work.join("Escaped.SchDoc").exists(), || {
        "a file was written outside the project folder".to_string()
    })?;
    peer.refused("open_project", json!({"path": sample}), "busy")?;
    peer.refused(
        "get_sheet",
        json!({"document": "Nope.SchDoc"}),
        "unknown_document",
    )?;
    peer.tool(
        "save",
        json!({"document": extra_doc, "file_name": "Extra.SchDoc"}),
    )?;
    pass(log, "outside_project, busy, unknown_document".into());

    // sheet edits on the extra sheet (version 1b tools): every call one undo step, the sheet ends as it began
    const EXTRA: &str = "Extra.SchDoc";
    let sheet0 = peer.tool("get_sheet", json!({"document": EXTRA}))?;
    let total0 = sheet0["total"].clone();
    // Q-348: get_sheet reports the sheet's snap on / off next to its snap grid
    want(sheet0["sheet"]["snap_on"].is_boolean(), || {
        format!("get_sheet snap_on: {}", sheet0["sheet"])
    })?;
    let port = peer.tool(
        "place_port",
        json!({"document": EXTRA, "at": pt(1000.0, 1000.0), "name": "OUT"}),
    )?;
    let junction = peer.tool(
        "place_junction",
        json!({"document": EXTRA, "at": pt(1200.0, 1000.0)}),
    )?;
    let no_erc = peer.tool(
        "place_no_erc",
        json!({"document": EXTRA, "at": pt(1400.0, 1000.0)}),
    )?;
    want(
        port["undo"] == "Place Port"
            && junction["undo"] == "Place Junction"
            && no_erc["undo"] == "Place Generic No ERC",
        || format!("{port} / {junction} / {no_erc}"),
    )?;
    let t = peer.tool(
        "set_text",
        json!({"document": EXTRA, "id": port["id"], "text": "OUT_2"}),
    )?;
    want(t["before"] == "OUT" && t["undo"] == "Edit Name", || {
        format!("{t}")
    })?;
    let m = peer.tool(
        "move_objects",
        json!({"document": EXTRA, "ids": [port["id"]], "dx": 0, "dy": 300}),
    )?;
    want(m["undo"] == "Move", || format!("{m}"))?;
    let sel = peer.tool(
        "select",
        json!({"document": EXTRA, "ids": [port["id"], junction["id"]]}),
    )?;
    want(sel["selected"].as_array().map(Vec::len) == Some(2), || {
        format!("{sel}")
    })?;
    let got = peer.tool("get_sheet", json!({"document": EXTRA, "kinds": ["Port"]}))?;
    let moved = xy(&got["objects"][0]["at"]);
    want(
        got["objects"][0]["name"] == "OUT_2" && moved == (1000.0, 1300.0),
        || format!("the port after set_text + move: {got}"),
    )?;
    let del = peer.tool(
        "delete_objects",
        json!({"document": EXTRA, "ids": [port["id"], junction["id"], no_erc["id"]]}),
    )?;
    let total1 = peer.tool("get_sheet", json!({"document": EXTRA}))?["total"].clone();
    want(
        del["deleted"].as_array().map(Vec::len) == Some(3) && total1 == total0,
        || format!("{del}; {total0} → {total1} objects"),
    )?;
    // Delete is one undo step: undo brings all three back, redo removes them again
    peer.tool("undo", json!({"document": EXTRA}))?;
    let back = peer.tool("get_sheet", json!({"document": EXTRA}))?["total"].clone();
    want(back.as_u64() == total0.as_u64().map(|n| n + 3), || {
        format!("after undo of Delete: {back} objects")
    })?;
    peer.tool("redo", json!({"document": EXTRA}))?;
    peer.refused(
        "set_text",
        json!({"document": EXTRA, "id": port["id"], "text": "X"}),
        "not_found",
    )?;
    peer.tool("save", json!({}))?;
    // Tools › Annotation › Number Schematic Sheets through the tool: read, number along the hierarchy with the
    // sheet count, read back, and taken back by one undo per changed sheet (the saved files stay as they are)
    let rows0 = peer.tool("number_sheets", json!({}))?;
    let count = rows0["sheets"].as_array().map_or(0, Vec::len);
    want(count == 2 && rows0["changed"] == 0, || format!("{rows0}"))?;
    let numbered = peer.tool(
        "number_sheets",
        json!({"sheet_numbers": "depth_first", "update_sheet_count": true}),
    )?;
    let mut seen: Vec<String> = numbered["sheets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["sheet_total"] == "2")
        .filter_map(|s| s["sheet_number"].as_str().map(str::to_string))
        .collect();
    seen.sort();
    want(
        seen == ["1", "2"]
            && numbered["undo"] == "Number Schematic Sheets"
            && numbered["modified"].as_array().map(Vec::len) == Some(2),
        || format!("{numbered}"),
    )?;
    let rows1 = peer.tool("number_sheets", json!({}))?;
    want(
        rows1["sheets"].as_array().is_some_and(|a| {
            a.iter().all(|s| {
                numbered["sheets"].as_array().is_some_and(|b| {
                    b.iter().any(|t| {
                        t["document"] == s["document"] && t["sheet_number"] == s["sheet_number"]
                    })
                })
            })
        }),
        || format!("read back: {rows1}"),
    )?;
    for d in numbered["modified"].as_array().into_iter().flatten() {
        let u = peer.tool("undo", json!({"document": d}))?;
        want(u["undone"] == "Number Schematic Sheets", || format!("{u}"))?;
    }
    let rows2 = peer.tool("number_sheets", json!({}))?;
    want(rows2["sheets"] == rows0["sheets"], || {
        format!("after the undo: {rows2}")
    })?;
    let st = peer.tool("get_status", json!({}))?;
    want(
        st["documents"]
            .as_array()
            .is_some_and(|a| a.iter().all(|d| d["modified"] == false)),
        || format!("documents modified after the undo: {st}"),
    )?;
    pass(
        log,
        "port, junction, No ERC placed, renamed, moved, shown, deleted (one undo step each); 2 sheets numbered 1 and 2 of 2, read back, undone".into(),
    );

    // sheet structure on the extra sheet (phase 24): the bus, its entries, the two kinds of text and a sheet symbol
    // are placed, read back, seen in the picture and written by File › Save; then deleted so that the project's
    // sheets are what the later steps expect
    let sheet0 = peer.tool("get_sheet", json!({"document": EXTRA}))?;
    let total0 = sheet0["total"].clone();
    // Q-348: get_sheet reports the sheet's snap on / off next to its snap grid
    want(sheet0["sheet"]["snap_on"].is_boolean(), || {
        format!("get_sheet snap_on: {}", sheet0["sheet"])
    })?;
    let bus = peer.tool(
        "place_bus",
        json!({"document": EXTRA, "points": [pt(600.0, 1600.0), pt(600.0, 2200.0), pt(900.0, 2200.0)]}),
    )?;
    let entry1 = peer.tool(
        "place_bus_entry",
        json!({"document": EXTRA, "at": pt(600.0, 1700.0), "orientation": 270}),
    )?;
    let entry2 = peer.tool(
        "place_bus_entry",
        json!({"document": EXTRA, "at": pt(600.0, 1900.0)}),
    )?;
    let text = peer.tool(
        "place_text",
        json!({"document": EXTRA, "at": pt(1000.0, 2300.0), "text": "Data bus D[0..7]"}),
    )?;
    let frame = peer.tool(
        "place_text_frame",
        json!({"document": EXTRA, "from": pt(1000.0, 1600.0), "to": pt(1800.0, 2000.0),
            "text": "Notes\n1. placed through the assistant\n2. three lines"}),
    )?;
    let symbol = peer.tool(
        "place_sheet_symbol",
        json!({"document": EXTRA, "from": pt(2200.0, 1600.0), "to": pt(2800.0, 2000.0), "name": "Later"}),
    )?;
    // Q-376: the frame's border shown in its own colour (Properties › Border, Border Colour, Border Width)
    let styled = peer.tool(
        "set_text_frame",
        json!({"document": EXTRA, "ids": [frame["id"].clone()], "border_color": "#FF00FF", "border_width": "large"}),
    )?;
    let fo = &styled["objects"][0];
    want(
        styled["undo"] == "Change Text Frame"
            && styled["changed"] == true
            && styled["before"][0]["border"] == false
            && fo["border"] == true
            && fo["border_color"] == "#FF00FF"
            && fo["border_width"] == "large",
        || format!("set_text_frame: {styled}"),
    )?;
    want(
        bus["undo"] == "Place Bus"
            && entry1["undo"] == "Place Bus Entry"
            && entry1["object"]["corner"] == json!([700.0, 1600.0])
            && entry2["object"]["corner"] == json!([700.0, 2000.0])
            && text["undo"] == "Place Text String"
            && frame["undo"] == "Place Text Frame"
            && frame["object"]["text"] == "Notes~11. placed through the assistant~12. three lines"
            && symbol["undo"] == "Place Sheet Symbol"
            && symbol["object"]["sheet_name"] == "Later"
            && symbol["file_name"] == "Later.SchDoc"
            && symbol["child_in_project"] == false,
        || format!("{bus} / {entry1} / {entry2} / {text} / {frame} / {symbol}"),
    )?;
    let got = peer.tool(
        "get_sheet",
        json!({"document": EXTRA, "kinds": ["Bus", "BusEntry", "Label", "TextFrame", "SheetSymbol"]}),
    )?;
    let kinds = |k: &str| {
        got["objects"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|o| o["kind"] == k).count())
    };
    want(
        (
            kinds("Bus"),
            kinds("BusEntry"),
            kinds("Label"),
            kinds("TextFrame"),
            kinds("SheetSymbol"),
        ) == (1, 2, 1, 1, 1),
        || format!("read back: {got}"),
    )?;
    let r = peer.call(
        "get_image",
        json!({"document": EXTRA, "region": {"x1": 300, "y1": 1300, "x2": 3100, "y2": 2500}}),
    )?;
    let (img, d) = picture(&r)?;
    // magenta: red and blue alike, no green (the picture may be dimmed by an overlay, so no absolute levels)
    let frame_px = tinted(&img, |p| {
        let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
        r > 90 && (r - b).abs() < 30 && g * 3 < r
    });
    let (on_bus, on_frame, on_symbol, off) = (
        drawn_near(&img, &d, 600.0, 2050.0, 40.0),
        drawn_near(&img, &d, 1400.0, 1800.0, 300.0),
        drawn_near(&img, &d, 2500.0, 1800.0, 150.0),
        drawn_near(&img, &d, 2000.0, 1400.0, 60.0),
    );
    want(
        on_bus > 0 && on_frame > 20 && on_symbol > 50 && off == 0 && frame_px > 50,
        || {
            format!("drawn pixels: bus {on_bus}, frame {on_frame} (border in #FF00FF: {frame_px}), symbol {on_symbol}, empty sheet {off}; {d}")
        },
    )?;
    // the validation of the project is what it was: a bus, a text and a symbol without entries are in no net
    let v = peer.tool("validate", json!({}))?;
    want(v["errors"] == 0, || format!("{v}"))?;
    peer.tool("save", json!({"document": EXTRA}))?;
    let bytes = std::fs::read(work.join("M1").join(EXTRA)).map_err(|e| format!("{EXTRA}: {e}"))?;
    let records = |n: &str| {
        let pat = format!("|RECORD={n}|");
        bytes
            .windows(pat.len())
            .filter(|w| *w == pat.as_bytes())
            .count()
    };
    let on_disk = (
        records("26"),
        records("37"),
        records("28"),
        records("15"),
        records("32"),
        records("33"),
    );
    want(on_disk == (1, 2, 1, 1, 1, 1), || {
        format!("{EXTRA} on disk holds (bus, entries, frames, symbols, names, file names) = {on_disk:?}")
    })?;
    // #FF00FF stored as BGR 0xFF00FF = 16711935, the border on
    let has = |t: &str| {
        bytes
            .windows(t.len())
            .any(|w| w.eq_ignore_ascii_case(t.as_bytes()))
    };
    want(has("|Color=16711935|") && has("|ShowBorder=T|"), || {
        format!("{EXTRA}: the text frame's border colour / Border box is not in the saved file")
    })?;
    let ids: Vec<Value> = [&bus, &entry1, &entry2, &text, &frame, &symbol]
        .iter()
        .map(|o| o["id"].clone())
        .collect();
    let del = peer.tool("delete_objects", json!({"document": EXTRA, "ids": ids}))?;
    let total1 = peer.tool("get_sheet", json!({"document": EXTRA}))?["total"].clone();
    want(
        del["deleted"].as_array().map(Vec::len) == Some(6) && total1 == total0,
        || format!("{del}; {total0} → {total1} objects"),
    )?;
    peer.tool("save", json!({"document": EXTRA}))?;
    let block = crate::client_lib::m1_title_block(peer, EXTRA)?;
    pass(
        log,
        format!(
            "bus + 2 entries, text, text frame (border #FF00FF, {frame_px} px), sheet symbol Later: read back, drawn ({on_bus} / {on_frame} / {on_symbol} px), on disk {on_disk:?}, deleted; {block}"
        ),
    );

    // sheet drawings on the extra sheet (phase 30): the five tools of Place › Drawing Tools – placed, read back,
    // seen in the picture (the rectangle not filled, the arc only its upper half), written by File › Save, deleted
    let file0 = std::fs::read(work.join("M1").join(EXTRA)).map_err(|e| format!("{EXTRA}: {e}"))?;
    let line = peer.tool(
        "draw_line",
        json!({"document": EXTRA, "points": [pt(600.0, 1600.0), pt(900.0, 1900.0), pt(1200.0, 1900.0)],
            "line_width": "large", "end_shape": "solid_arrow"}),
    )?;
    let polygon = peer.tool(
        "draw_polygon",
        json!({"document": EXTRA, "points": [pt(1400.0, 1600.0), pt(1800.0, 1600.0), pt(1600.0, 2000.0)]}),
    )?;
    let rectangle = peer.tool(
        "draw_rectangle",
        json!({"document": EXTRA, "from": pt(2400.0, 2000.0), "to": pt(2000.0, 1600.0), "filled": false,
            "line_width": "large"}),
    )?;
    let ellipse = peer.tool(
        "draw_ellipse",
        json!({"document": EXTRA, "center": pt(2700.0, 1800.0), "radius_x": 200, "radius_y": 120}),
    )?;
    let arc = peer.tool(
        "draw_arc",
        json!({"document": EXTRA, "center": pt(1000.0, 2250.0), "radius": 150, "start_angle": 0,
            "end_angle": 180, "line_width": "large"}),
    )?;
    want(
        line["undo"] == "Place Line"
            && line["object"]["kind"] == "Polyline"
            && line["object"]["line_width"] == "large"
            && line["object"]["end_shape"] == "solid_arrow"
            && polygon["undo"] == "Place Polygon"
            && polygon["object"]["filled"] == true
            && rectangle["undo"] == "Place Rectangle"
            && rectangle["object"]["filled"] == false
            && rectangle["object"]["at"] == json!([2000.0, 1600.0])
            && rectangle["object"]["corner"] == json!([2400.0, 2000.0])
            && ellipse["undo"] == "Place Ellipse"
            && ellipse["object"]["radius_y"] == 120.0
            && arc["undo"] == "Place Arc"
            && arc["object"]["end_angle"] == 180.0,
        || format!("{line} / {polygon} / {rectangle} / {ellipse} / {arc}"),
    )?;
    let got = peer.tool(
        "get_sheet",
        json!({"document": EXTRA, "kinds": ["Polyline", "Polygon", "Rectangle", "Ellipse", "Arc"]}),
    )?;
    let kinds = |k: &str| {
        got["objects"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|o| o["kind"] == k).count())
    };
    want(
        (
            kinds("Polyline"),
            kinds("Polygon"),
            kinds("Rectangle"),
            kinds("Ellipse"),
            kinds("Arc"),
        ) == (1, 1, 1, 1, 1),
        || format!("read back: {got}"),
    )?;
    let r = peer.call(
        "get_image",
        json!({"document": EXTRA, "region": {"x1": 300, "y1": 1300, "x2": 3100, "y2": 2500}}),
    )?;
    let (img, d) = picture(&r)?;
    let px = [
        drawn_near(&img, &d, 750.0, 1750.0, 30.0), // on the line's slanted segment
        drawn_near(&img, &d, 1600.0, 1750.0, 50.0), // inside the filled polygon
        drawn_near(&img, &d, 2000.0, 1800.0, 30.0), // on the rectangle's left edge
        drawn_near(&img, &d, 2700.0, 1800.0, 50.0), // inside the filled ellipse
        drawn_near(&img, &d, 1000.0, 2400.0, 30.0), // top of the arc
    ];
    let (hollow, no_arc, off) = (
        drawn_near(&img, &d, 2200.0, 1800.0, 80.0), // inside the rectangle that is not filled
        drawn_near(&img, &d, 1000.0, 2100.0, 30.0), // where the lower half of the circle would be
        drawn_near(&img, &d, 2000.0, 1400.0, 60.0),
    );
    // the fills are pale (the factory's light grey on the sheet's paper): compared pixel by pixel with bare paper
    let paper = pixel_at(&img, &d, 2000.0, 1400.0);
    let tint = |x: f64, y: f64| {
        let p = pixel_at(&img, &d, x, y);
        (0..3).any(|i| (i32::from(p[i]) - i32::from(paper[i])).abs() > 8)
    };
    let (in_polygon, in_ellipse, in_rectangle) = (
        tint(1600.0, 1750.0),
        tint(2700.0, 1800.0),
        tint(2200.0, 1800.0),
    );
    want(
        px[0] > 0
            && px[2] > 0
            && px[4] > 0
            && in_polygon
            && in_ellipse
            && !in_rectangle
            && hollow == 0
            && no_arc == 0
            && off == 0,
        || {
            format!("drawn pixels: line, polygon, rectangle edge, ellipse, arc {px:?}; filled: polygon {in_polygon}, ellipse {in_ellipse}, rectangle {in_rectangle}; inside the hollow rectangle {hollow}, below the arc {no_arc}, empty sheet {off}; {d}")
        },
    )?;
    // drawings are pictures: the project validates as before
    let v = peer.tool("validate", json!({}))?;
    want(v["errors"] == 0, || format!("{v}"))?;
    peer.tool("save", json!({"document": EXTRA}))?;
    let file1 = std::fs::read(work.join("M1").join(EXTRA)).map_err(|e| format!("{EXTRA}: {e}"))?;
    let more = |n: &str| {
        let pat = format!("|RECORD={n}|");
        let count = |b: &[u8]| {
            b.windows(pat.len())
                .filter(|w| *w == pat.as_bytes())
                .count()
        };
        count(&file1) as i64 - count(&file0) as i64
    };
    // records 6 polyline, 7 polygon, 14 rectangle, 8 ellipse, 12 arc
    let on_disk = (more("6"), more("7"), more("14"), more("8"), more("12"));
    want(on_disk == (1, 1, 1, 1, 1), || {
        format!("{EXTRA} on disk gained (polyline, polygon, rectangle, ellipse, arc) = {on_disk:?}")
    })?;
    let ids: Vec<Value> = [&line, &polygon, &rectangle, &ellipse, &arc]
        .iter()
        .map(|o| o["id"].clone())
        .collect();
    let del = peer.tool("delete_objects", json!({"document": EXTRA, "ids": ids}))?;
    let total2 = peer.tool("get_sheet", json!({"document": EXTRA}))?["total"].clone();
    want(
        del["deleted"].as_array().map(Vec::len) == Some(5) && total2 == total0,
        || format!("{del}; {total0} → {total2} objects"),
    )?;
    peer.tool("save", json!({"document": EXTRA}))?;
    pass(
        log,
        format!(
            "line, polygon, rectangle, ellipse, arc: read back, drawn ({px:?} px; polygon and ellipse filled, rectangle hollow, the missing half of the arc empty), on disk +{on_disk:?}, deleted"
        ),
    );

    // 17 the sample project: a board with parts, tracks and rules
    peer.tool("open_project", json!({"path": sample}))?;
    let b = peer.tool("get_board", json!({"document": "Demo.PcbDoc"}))?;
    let comps = peer.tool(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "components"}),
    )?;
    let rules = peer.tool("get_rules", json!({"document": "Demo.PcbDoc"}))?;
    let bn = peer.tool("list_nets", json!({"source": "board"}))?;
    want(
        b["summary"]["counts"]["components"] == comps["total"]
            && comps["total"].as_u64().unwrap_or(0) >= 1
            && rules["total"].as_u64().unwrap_or(0) >= 1
            && bn["total"] == b["summary"]["counts"]["nets"],
        || {
            format!(
                "{b} / {} components / {} rules / {} nets",
                comps["total"], rules["total"], bn["total"]
            )
        },
    )?;
    // Q-115: the value of every rule is a sentence, never debug text – also for the kinds without a number
    // (Short-Circuit, Un-Routed Net)
    let value_of = |name: &str| {
        rules["rules"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["name"] == name))
            .and_then(|r| r["value"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    want(
        rules["rules"].as_array().is_some_and(|a| {
            a.iter().all(|r| {
                r["value"].as_str().is_some_and(|v| {
                    !v.is_empty() && !v.contains('{') && !v.contains("Some(") && !v.contains("None")
                })
            })
        }) && value_of("ShortCircuit") == "short circuits not allowed"
            && value_of("UnRoutedNet") == "check for bad connections: yes"
            && value_of("Clearance") == "0.2540 mm",
        || format!("rule values are not sentences: {}", rules["rules"]),
    )?;
    // the classes and the differential pair the sample board file holds
    let classes = peer.tool(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "classes"}),
    )?;
    let pairs = peer.tool(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "differential_pairs"}),
    )?;
    let passives = classes["items"].as_array().and_then(|a| {
        a.iter()
            .find(|c| c["kind"] == "component" && c["name"] == "Passives")
    });
    want(
        passives.is_some_and(|c| c["members"] == json!(["R1"]) && c["auto"] == false)
            && classes["total"] == b["summary"]["counts"]["component_classes"]
            && pairs["total"] == 1
            && pairs["items"][0]["name"] == "DP"
            && pairs["items"][0]["positive"] == "DP_P"
            && pairs["items"][0]["negative"] == "DP_N",
        || format!("classes {classes} / pairs {pairs}"),
    )?;
    // the Filter panel: the GND pads found by an expression are the pads get_board lists for that net; masked,
    // then Clear Filter; the Query Helper's keyword list
    let pads = peer.tool(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "pads", "limit": 1000}),
    )?;
    let gnd_pads = pads["items"]
        .as_array()
        .map(|a| a.iter().filter(|p| p["net"] == "GND").count())
        .unwrap_or(0);
    let found = peer.tool(
        "filter",
        json!({"document": "Demo.PcbDoc", "expression": "(ObjectKind = 'Pad') And (Net = 'GND')", "filtering": "mask"}),
    )?;
    let cleared = peer.tool("filter", json!({"document": "Demo.PcbDoc", "clear": true}))?;
    let words = peer.tool("list_filter_keywords", json!({"mask": "kind"}))?;
    want(
        gnd_pads >= 2
            && found["matched"] == gnd_pads
            && found["ids"].as_array().map(Vec::len) == Some(gnd_pads)
            && found["selected"] == gnd_pads
            && found["kinds"] == json!({"Pad": gnd_pads})
            && found["filtering"] == "mask"
            && cleared["cleared"] == true
            && words["keywords"]
                .as_array()
                .is_some_and(|a| a.contains(&json!("ObjectKind"))),
        || {
            format!(
                "filter: {gnd_pads} GND pads listed; {found}; clear {cleared}; keywords {words}"
            )
        },
    )?;
    pass(
        log,
        format!(
            "{} components, {} rules, {} nets; filter: {gnd_pads} GND pads found, masked, cleared",
            comps["total"], rules["total"], bn["total"]
        ),
    );

    // 18 design rule check (M1 step 13 on the sample board)
    let d = peer.tool("run_drc", json!({}))?;
    let listed = d["listed"].as_array().map(Vec::len).unwrap_or(0) as u64;
    let types = d["by_rule_type"].as_array().map(Vec::len).unwrap_or(0);
    want(
        d["violations"].as_u64().is_some_and(|n| listed <= n) && types >= 1,
        || format!("{d}"),
    )?;
    let m = peer.tool("get_messages", json!({"limit": 5}))?;
    want(
        m["messages"][0]["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("Design Rule Check")),
        || format!("Messages after the check: {m}"),
    )?;
    // the kept result is read without a new run: the same rows, in pages and by rule type; the options are the
    // window's rows
    let all = peer.tool("get_violations", json!({}))?;
    let first = peer.tool("get_violations", json!({"offset": 0, "limit": 1}))?;
    want(
        all["violations"] == d["violations"]
            && all["listed_total"] == d["listed_total"]
            && all["listed"].as_array().map(Vec::len).unwrap_or(0) as u64
                == d["listed_total"].as_u64().unwrap_or(u64::MAX).min(200)
            && (listed == 0 || first["listed"][0] == d["listed"][0]),
        || format!("get_violations {all} after run_drc {d}"),
    )?;
    for t in d["by_rule_type"].as_array().into_iter().flatten() {
        let n = t["violations"].as_u64().unwrap_or(0);
        if n == 0 || d["listed_total"] != d["violations"] {
            continue;
        }
        let of = peer.tool("get_violations", json!({"rule_type": t["name"]}))?;
        want(of["matched"] == n, || {
            format!("{}: {of} against {t}", t["name"])
        })?;
    }
    let opts = peer.tool("get_drc_options", json!({}))?;
    let ticked = opts["rule_types"]
        .as_array()
        .map(|a| a.iter().filter(|r| r["batch"] == true).count())
        .unwrap_or(0);
    want(
        opts["in_file"].is_boolean() && ticked >= 1 && opts["stop_after"].is_u64(),
        || format!("{opts}"),
    )?;
    // the Rules To Check page through the tools: the first rule type with a finding is unticked for the batch check
    // (one undo step), the next run reports that many fewer, undo brings the tick back and the check is as before
    let n_all = d["violations"].as_u64().unwrap_or(0);
    let hit = d["by_rule_type"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["violations"].as_u64().unwrap_or(0) > 0)
        .cloned();
    let mut unticked = String::from("no rule type with a finding to untick");
    if let Some(t) = hit {
        let n = t["violations"].as_u64().unwrap_or(0);
        let set = peer.tool("set_drc_options", json!({"batch_off": [t["name"]]}))?;
        let less = peer.tool("run_drc", json!({}))?;
        let back = peer.tool("undo", json!({"document": "Demo.PcbDoc"}))?;
        let opts2 = peer.tool("get_drc_options", json!({}))?;
        let again = peer.tool("run_drc", json!({}))?;
        want(
            set["undo"] == "Design Rule Checker Options"
                && less["violations"].as_u64() == Some(n_all - n)
                && back["undone"] == "Design Rule Checker Options"
                && opts2["rule_types"] == opts["rule_types"]
                && again["violations"] == d["violations"],
            || {
                format!(
                    "{} unticked: {set}; run {less}; undo {back}; run {again}",
                    t["name"]
                )
            },
        )?;
        unticked = format!(
            "{} unticked for the batch check: {} violations, after undo {} again",
            t["name"].as_str().unwrap_or_default(),
            less["violations"],
            again["violations"]
        );
    }
    pass(
        log,
        format!(
            "{} violations; get_violations reads {} of them; {ticked} rule types ticked for the batch check; {unticked}",
            d["violations"], all["listed_total"]
        ),
    );

    // 19 outputs (M1 step 14 on the sample board)
    let sample_dir = Path::new(sample)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut files = 0;
    for kind in ["gerber", "bom", "pick_place", "netlist"] {
        let o = peer.tool("generate_outputs", json!({"kind": kind}))?;
        let list = o["files"].as_array().cloned().unwrap_or_default();
        want(!list.is_empty(), || format!("{kind}: no files"))?;
        for f in &list {
            let rel = f["path"].as_str().unwrap_or_default();
            let full = sample_dir.join(rel);
            want(
                rel.starts_with("Project Outputs for ")
                    && full.is_file()
                    && f["bytes"].as_u64().unwrap_or(0) > 0,
                || format!("{kind}: {rel} missing or empty"),
            )?;
            files += 1;
        }
    }
    pass(log, format!("{files} files"));

    // 20 the board picture
    let r = peer.call(
        "get_image",
        json!({"document": "Demo.PcbDoc", "width_px": 800}),
    )?;
    let (img, d) = picture(&r)?;
    let at = xy(&comps["items"][0]["pads"][0]["at"]);
    let on_pad = drawn_near(&img, &d, at.0, at.1, 0.4);
    want(
        img.width() >= 400 && d["units"] == "mm" && on_pad > 0,
        || format!("{on_pad} px at the pad {at:?}; {d}"),
    )?;
    pass(log, format!("{} x {} px", img.width(), img.height()));

    // board edits (M1 steps 8, 10 and 11 on the sample board): pad, via, track, a component moved – saved and read back
    const PCB: &str = "Demo.PcbDoc";
    let tracks = peer.tool("get_board", json!({"document": PCB, "part": "tracks"}))?;
    let layer = tracks["items"][0]["layer"]
        .as_str()
        .unwrap_or("Top Layer")
        .to_string();
    let c0 = b["summary"]["counts"].clone();
    let pad = peer.tool(
        "place_pad",
        json!({"at": pt(3.0, 3.0), "name": "MH1", "size": 3.2, "hole": 3.0}),
    )?;
    let via = peer.tool(
        "place_via",
        json!({"at": pt(8.0, 3.0), "diameter": 1.2, "hole": 0.6}),
    )?;
    let track = peer.tool(
        "place_track",
        json!({"layer": layer, "width": 0.3, "points": [pt(8.0, 3.0), pt(12.0, 3.0), pt(14.0, 5.0)]}),
    )?;
    want(
        pad["undo"] == "Place Pad"
            && via["undo"] == "Place Via"
            && track["undo"] == "Place Track"
            && track["ids"].as_array().map(Vec::len) == Some(2),
        || format!("{pad} / {via} / {track}"),
    )?;
    let comp_des = comps["items"][0]["designator"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let was = xy(&comps["items"][0]["at"]);
    let mv = peer.tool(
        "move_component",
        json!({"designator": comp_des, "to": pt(was.0 + 1.0, was.1), "rotate_by": 90}),
    )?;
    want(mv["undo"] == json!(["Move", "Rotate"]), || format!("{mv}"))?;
    // the turn is taken back (one undo step), the move stays
    let u = peer.tool("undo", json!({"document": PCB}))?;
    want(u["undone"] == "Rotate" && u["next_undo"] == "Move", || {
        format!("{u}")
    })?;
    let sel = peer.tool(
        "select",
        json!({"document": PCB, "ids": [pad["id"], via["id"]]}),
    )?;
    want(sel["selected"].as_array().map(Vec::len) == Some(2), || {
        format!("{sel}")
    })?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img, d) = picture(&r)?;
    // the pad is a thin ring around a 3 mm hole: look at the whole pad; the via is copper around its centre
    let on_new_pad = drawn_near(&img, &d, 3.0, 3.0, 1.8);
    let on_new_via = drawn_near(&img, &d, 8.0, 3.0, 0.7);
    want(on_new_pad > 0 && on_new_via > 0, || {
        format!(
            "not in the picture: pad {on_new_pad} px at (3, 3) mm, via {on_new_via} px at (8, 3) mm; {d}"
        )
    })?;
    let saved = peer.tool("save", json!({"document": PCB}))?;
    want(
        saved["saved"] == json!([PCB]) && saved["still_modified"] == json!([]),
        || format!("{saved}"),
    )?;
    peer.tool("open_project", json!({"path": sample}))?;
    let c1 = peer.tool("get_board", json!({"document": PCB}))?["summary"]["counts"].clone();
    let plus = |k: &str, n: u64| c1[k].as_u64() == c0[k].as_u64().map(|v| v + n);
    let comps1 = peer.tool("get_board", json!({"document": PCB, "part": "components"}))?;
    let now = comps1["items"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["designator"] == comp_des.as_str()))
        .map(|c| xy(&c["at"]))
        .unwrap_or((f64::NAN, f64::NAN));
    want(
        plus("pads", 1)
            && plus("vias", 1)
            && plus("tracks", 2)
            && (now.0 - was.0 - 1.0).abs() < 1e-3
            && (now.1 - was.1).abs() < 1e-3,
        || format!("read back: {c0} → {c1}; {comp_des} {was:?} → {now:?}"),
    )?;
    pass(
        log,
        format!("pad MH1, via, 2 track segments, {comp_des} moved 1 mm: in the picture ({on_new_pad} + {on_new_via} px) and in the saved file"),
    );

    // routing and rules (M1 steps 9 and 11 on the sample board): the snap grid, one rule, a connection routed by the
    // interactive router over both layers with two vias – in the picture, saved, read back; then the Smart PDF
    let grid = peer.tool("set_grid", json!({"step": 0.5}))?;
    let rule = peer.tool(
        "set_rule",
        json!({"name": "Clearance", "values": {"CLEARANCE": 0.2}}),
    )?;
    want(
        grid["undo"] == "Set Snap Grid" && rule["undo"] == "Edit Design Rules",
        || format!("{grid} / {rule}"),
    )?;
    let pads = peer.tool("get_board", json!({"document": PCB, "part": "pads"}))?;
    let pad_at = |name: &str| {
        pads["items"]
            .as_array()
            .and_then(|a| a.iter().find(|p| p["name"] == name))
            .map(|p| xy(&p["at"]))
            .unwrap_or((f64::NAN, f64::NAN))
    };
    let (p1, p2) = (pad_at("P1"), pad_at("P2"));
    let mid = |k: f64| pt(p1.0 + (p2.0 - p1.0) * k, p1.1);
    let r1 = peer.tool(
        "route_track",
        json!({"layer": "Top Layer", "from": pt(p1.0, p1.1), "to": mid(0.3), "via_at_end": true}),
    )?;
    want(
        r1["net"] == "DP_P" && r1["continue_at"]["layer"] == "Bottom Layer",
        || format!("first piece: {r1}"),
    )?;
    let at1 = xy(&r1["continue_at"]["at"]);
    let r2 = peer.tool(
        "route_track",
        json!({"layer": "Bottom Layer", "from": pt(at1.0, at1.1), "to": mid(0.7), "via_at_end": true}),
    )?;
    want(r2["continue_at"]["layer"] == "Top Layer", || {
        format!("second piece: {r2}")
    })?;
    let at2 = xy(&r2["continue_at"]["at"]);
    let r3 = peer.tool(
        "route_track",
        json!({"layer": "Top Layer", "from": pt(at2.0, at2.1), "to": pt(p2.0, p2.1)}),
    )?;
    let n_tracks = [&r1, &r2, &r3]
        .iter()
        .map(|r| r["tracks"].as_array().map(Vec::len).unwrap_or(0) as u64)
        .sum::<u64>();
    let n_vias = [&r1, &r2, &r3]
        .iter()
        .map(|r| r["vias"].as_array().map(Vec::len).unwrap_or(0) as u64)
        .sum::<u64>();
    let length = [&r1, &r2, &r3]
        .iter()
        .map(|r| r["length"].as_f64().unwrap_or(0.0))
        .sum::<f64>();
    want(
        n_vias == 2
            && n_tracks >= 3
            && [&r1, &r2, &r3]
                .iter()
                .all(|r| r["undo"] == "Interactive Routing" && r["net"] == "DP_P")
            && (length - (p2.0 - p1.0)).abs() < 0.5,
        || format!("routed {length} mm, {n_tracks} tracks, {n_vias} vias: {r1} / {r2} / {r3}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img, d) = picture(&r)?;
    let on_route = drawn_near(&img, &d, p1.0 + (p2.0 - p1.0) * 0.15, p1.1, 0.15);
    let on_via = drawn_near(&img, &d, at1.0, at1.1, 0.5);
    want(on_route > 0 && on_via > 0, || {
        format!("not in the picture: track {on_route} px, via {on_via} px; {d}")
    })?;
    let c2 = peer.tool("get_board", json!({"document": PCB}))?["summary"]["counts"].clone();
    let saved = peer.tool("save", json!({"document": PCB}))?;
    want(
        saved["saved"] == json!([PCB]) && saved["still_modified"] == json!([]),
        || format!("{saved}"),
    )?;
    peer.tool("open_project", json!({"path": sample}))?;
    let b3 = peer.tool("get_board", json!({"document": PCB}))?;
    let c3 = b3["summary"]["counts"].clone();
    let rules3 = peer.tool("get_rules", json!({"document": PCB}))?;
    let gap = rules3["rules"]
        .as_array()
        .and_then(|a| a.iter().find(|r| r["name"] == "Clearance"))
        .and_then(|r| r["fields"].as_array())
        .and_then(|f| f.iter().find(|f| f["field"] == "CLEARANCE"))
        .map(|f| f["value"].clone())
        .unwrap_or(Value::Null);
    want(
        c3 == c2
            && c3["vias"].as_u64() == c1["vias"].as_u64().map(|v| v + 2)
            && c3["tracks"].as_u64() == c1["tracks"].as_u64().map(|v| v + n_tracks)
            && gap == json!(0.2)
            && b3["summary"]["snap_grid"]["x"] == json!(0.5),
        || {
            format!(
                "read back: {c1} → {c2} → {c3}; clearance {gap}; grid {}",
                b3["summary"]["snap_grid"]
            )
        },
    )?;
    let o = peer.tool("generate_outputs", json!({"kind": "smart_pdf"}))?;
    let rel = o["files"][0]["path"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let head = std::fs::read(sample_dir.join(&rel))
        .map(|b| b.starts_with(b"%PDF-"))
        .unwrap_or(false);
    want(
        rel.starts_with("Project Outputs for ") && rel.ends_with(".pdf") && head,
        || format!("smart_pdf: {o}"),
    )?;
    pass(
        log,
        format!(
            "grid 0.5 mm, clearance 0.2 mm, P1 → P2 routed {length:.3} mm in {n_tracks} segments with {n_vias} vias ({on_route} + {on_via} px): saved and read back; {rel}"
        ),
    );

    // board shape and pours (M1 steps 7 and 12 on the sample board): the shape grows to 50 x 40 mm, a GND pour over the
    // whole board reaches into the new strip, a track of another net is cut out of it by a repour – in the picture, saved, read back
    let shape = peer.tool(
        "set_board_shape",
        json!({"points": [pt(0.0, 0.0), pt(50.0, 0.0), pt(50.0, 40.0), pt(0.0, 40.0)]}),
    )?;
    want(
        shape["undo"] == "Redefine Board Shape"
            && shape["outside"] == json!([])
            && shape["outline"]["bbox"]["max"] == json!([50.0, 40.0]),
        || format!("{shape}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img0, d0) = picture(&r)?;
    let pour = peer.tool(
        "place_polygon_pour",
        json!({"layer": "Top Layer", "net": "GND",
            "points": [pt(2.0, 2.0), pt(48.0, 2.0), pt(48.0, 38.0), pt(2.0, 38.0)]}),
    )?;
    let pour_id = pour["id"].clone();
    let area0 = pour["object"]["copper_area_mm2"].as_f64().unwrap_or(0.0);
    want(
        pour["undo"] == "Place Polygon Pour"
            && pour["object"]["net"] == "GND"
            && pour["object"]["poured"] == true
            && area0 > 200.0
            && area0 <= 46.0 * 36.0 + 0.001,
        || format!("{pour}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img1, d1) = picture(&r)?;
    let (before, after) = (
        pixel_at(&img0, &d0, 45.0, 30.0),
        pixel_at(&img1, &d1, 45.0, 30.0),
    );
    want(
        (0..3).any(|i| (i32::from(before[i]) - i32::from(after[i])).abs() > 40),
        || {
            format!(
                "the pour is not in the picture: pixel at (45, 30) mm {before:?} → {after:?}; {d1}"
            )
        },
    )?;
    peer.tool(
        "place_track",
        json!({"layer": "Top Layer", "net": "SIG", "width": 0.5, "points": [pt(43.0, 10.0), pt(47.0, 10.0)]}),
    )?;
    let re = peer.tool("repour", json!({"ids": [pour_id]}))?;
    let area1 = re["polygons"][0]["copper_area_mm2"].as_f64().unwrap_or(0.0);
    want(
        re["undo"] == "Repour Selected" && area1 > 100.0 && area1 < area0 - 1.0,
        || format!("repour: {area0} → {area1} mm²; {re}"),
    )?;
    let all = peer.tool("repour", json!({}))?;
    want(all["undo"] == "Repour All", || format!("{all}"))?;
    // cutouts (Q-053): a polygon pour cutout takes the copper at (45, 30) mm away again, a board cutout makes a
    // hole through the board – each one undo step in which the pour follows
    let cut = peer.tool(
        "place_cutout",
        json!({"kind": "polygon_pour", "layer": "Top Layer",
            "points": [pt(43.0, 27.0), pt(47.0, 27.0), pt(47.0, 33.0), pt(43.0, 33.0)]}),
    )?;
    let area_cut = cut["repoured"][0]["copper_area_mm2"]
        .as_f64()
        .unwrap_or(0.0);
    want(
        cut["undo"] == "Place Polygon Pour Cutout"
            && cut["object"]["kind"] == "polygon_pour_cutout"
            && cut["repoured"][0]["id"] == pour_id
            && area_cut > 100.0
            && area_cut < area1 - 20.0,
        || format!("polygon pour cutout: {area1} → {area_cut} mm²; {cut}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img2, d2) = picture(&r)?;
    let (poured, cut_px) = (
        pixel_at(&img2, &d2, 45.0, 36.0),
        pixel_at(&img2, &d2, 45.0, 31.0),
    );
    want(
        (0..3).any(|i| (i32::from(poured[i]) - i32::from(cut_px[i])).abs() > 40),
        || {
            format!(
                "the cutout is not in the picture: pour pixel at (45, 36) mm {poured:?}, cutout pixel at (45, 31) mm {cut_px:?}; {d2}"
            )
        },
    )?;
    let back_step = peer.tool("undo", json!({"document": PCB}))?;
    let again = peer.tool("get_board", json!({"document": PCB, "part": "polygons"}))?;
    let area_undone = again["items"]
        .as_array()
        .and_then(|a| a.iter().find(|g| g["id"] == pour_id))
        .and_then(|g| g["copper_area_mm2"].as_f64())
        .unwrap_or(0.0);
    want(
        back_step["undone"] == "Place Polygon Pour Cutout" && (area_undone - area1).abs() < 0.001,
        || format!("undo of the cutout: {area_undone} mm² (was {area1}); {back_step}"),
    )?;
    peer.tool("redo", json!({"document": PCB}))?;
    let hole = peer.tool(
        "place_cutout",
        json!({"kind": "board", "points": [pt(43.0, 14.0), pt(47.0, 14.0), pt(47.0, 18.0), pt(43.0, 18.0)]}),
    )?;
    let area_hole = hole["repoured"][0]["copper_area_mm2"]
        .as_f64()
        .unwrap_or(0.0);
    // the pour keeps its board-edge clearance around the hole too: d = the first enabled Board Outline Clearance rule
    // by priority of the sample (rules3, read before set_board_shape), 0 when there is none; the loss must lie in a
    // window of ± 0.5 mm² (arc segments of the rounded corners) around the 4 x 4 mm hole grown by d (A-139)
    let edge = rules3["rules"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .filter(|r| r["type"] == "Board Outline Clearance" && r["enabled"] == true)
                .min_by_key(|r| r["priority"].as_u64().unwrap_or(u64::MAX))
        })
        .and_then(|r| r["value"].as_str())
        .and_then(|v| v.trim_end_matches(" mm").parse::<f64>().ok())
        .unwrap_or(0.0);
    let (hole_loss, hole_want) = (area_cut - area_hole, grown_square_mm2(4.0, edge));
    want(
        hole["undo"] == "Define Board Cutout"
            && hole["object"]["kind"] == "board_cutout"
            && area_hole > 100.0
            && (hole_loss - hole_want).abs() <= 0.5,
        || {
            format!(
                "board cutout: {area_cut} → {area_hole} mm², lost {hole_loss:.3} mm², expected {hole_want:.3} ± 0.5 mm² (board edge clearance {edge} mm); {hole}"
            )
        },
    )?;
    // the polygon commands (Q-053 phases 4–6). Slice: the question first, then the cut – two pours, a bare strip
    // in the picture – and one undo brings the one pour back
    let cut_line = json!([pt(25.0, 1.0), pt(25.0, 39.0)]);
    let ask = peer.tool(
        "slice_polygon_pour",
        json!({"layer": "Top Layer", "points": cut_line, "dry_run": true}),
    )?;
    want(
        ask["dry_run"] == true
            && ask["pours"][0]["id"] == pour_id
            && ask["pours"][0]["pieces"] == 2,
        || format!("slice dry run: {ask}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img3, d3) = picture(&r)?;
    let sliced = peer.tool(
        "slice_polygon_pour",
        json!({"layer": "Top Layer", "points": cut_line, "width": 1.0}),
    )?;
    want(
        sliced["undo"] == "Slice Polygon Pour"
            && sliced["polygons"].as_array().map(Vec::len) == Some(2)
            && sliced["removed"] == json!([]),
        || format!("slice: {sliced}"),
    )?;
    let r = peer.call("get_image", json!({"document": PCB, "width_px": 800}))?;
    let (img4, d4) = picture(&r)?;
    let (whole, strip) = (
        pixel_at(&img3, &d3, 25.0, 37.0),
        pixel_at(&img4, &d4, 25.0, 37.0),
    );
    want(
        (0..3).any(|i| (i32::from(whole[i]) - i32::from(strip[i])).abs() > 40),
        || {
            format!(
                "the slice is not in the picture: pixel at (25, 37) mm {whole:?} → {strip:?}; {d4}"
            )
        },
    )?;
    let unsliced = peer.tool("undo", json!({"document": PCB}))?;
    let again = peer.tool("get_board", json!({"document": PCB, "part": "polygons"}))?;
    let area_back = again["items"]
        .as_array()
        .and_then(|a| a.iter().find(|g| g["id"] == pour_id))
        .and_then(|g| g["copper_area_mm2"].as_f64())
        .unwrap_or(0.0);
    want(
        unsliced["undone"] == "Slice Polygon Pour" && (area_back - area_hole).abs() < 0.001,
        || format!("undo of the slice: {area_back} mm² (was {area_hole}); {unsliced}"),
    )?;
    // Convert: a frame of four tracks becomes a second polygon pour cutout – an outline with a gap is refused first
    let open = peer.tool(
        "place_track",
        json!({"layer": "Top Layer", "width": 0.2,
            "points": [pt(30.0, 32.0), pt(34.0, 32.0), pt(34.0, 36.0), pt(30.0, 36.0)]}),
    )?;
    let refused = peer.call(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": open["ids"]}),
    )?;
    want(
        refused["isError"] == true
            && refused["structuredContent"]["code"] == "invalid"
            && refused["structuredContent"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("do not form a closed outline")),
        || format!("an open outline must be refused: {refused}"),
    )?;
    let closing = peer.tool(
        "place_track",
        json!({"layer": "Top Layer", "width": 0.2, "points": [pt(30.0, 36.0), pt(30.0, 32.0)]}),
    )?;
    let mut frame_ids = open["ids"].as_array().cloned().unwrap_or_default();
    frame_ids.extend(closing["ids"].as_array().cloned().unwrap_or_default());
    let conv = peer.tool(
        "convert_selection",
        json!({"kind": "cutout", "layer": "Top Layer", "ids": frame_ids}),
    )?;
    let area_conv = conv["repoured"][0]["copper_area_mm2"]
        .as_f64()
        .unwrap_or(0.0);
    want(
        conv["undo"] == "Create Cutout from Selected Primitives"
            && conv["regions"][0]["kind"] == "polygon_pour_cutout"
            && conv["regions"][0]["area_mm2"] == 16.0
            && conv["repoured"][0]["id"] == pour_id
            && area_conv > 100.0
            && area_conv < area_hole - 15.9,
        || format!("convert to a cutout: {area_hole} → {area_conv} mm²; {conv}"),
    )?;
    // Move Board Shape: the outline and its board cutout go 3 mm right and 2 mm up, nothing else – and back by undo
    let moved = peer.tool("move_board_shape", json!({"to": pt(3.0, 2.0)}))?;
    want(
        moved["undo"] == "Move Board Shape"
            && moved["board_cutouts"] == 1
            && moved["outline"]["bbox"] == json!({"min": [3.0, 2.0], "max": [53.0, 42.0]}),
        || format!("move board shape: {moved}"),
    )?;
    let unmoved = peer.tool("undo", json!({"document": PCB}))?;
    want(unmoved["undone"] == "Move Board Shape", || {
        format!("{unmoved}")
    })?;
    let area1 = area_conv;
    let saved = peer.tool("save", json!({"document": PCB}))?;
    want(
        saved["saved"] == json!([PCB]) && saved["still_modified"] == json!([]),
        || format!("{saved}"),
    )?;
    peer.tool("open_project", json!({"path": sample}))?;
    let b4 = peer.tool("get_board", json!({"document": PCB}))?;
    let polys = peer.tool("get_board", json!({"document": PCB, "part": "polygons"}))?;
    let back = polys["items"]
        .as_array()
        .and_then(|a| a.iter().find(|g| g["name"] == pour["object"]["name"]))
        .cloned()
        .unwrap_or(Value::Null);
    let area2 = back["copper_area_mm2"].as_f64().unwrap_or(0.0);
    let regs = peer.tool("get_board", json!({"document": PCB, "part": "regions"}))?;
    let kinds = |k: &str| {
        regs["items"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|g| g["kind"] == k).count())
    };
    want(
        kinds("polygon_pour_cutout") == 2
            && kinds("board_cutout") == 1
            && b4["summary"]["board_cutouts"] == 1,
        || format!("cutouts read back: {regs}; {}", b4["summary"]),
    )?;
    want(
        b4["summary"]["outline"].as_array().map(Vec::len) == Some(4)
            && b4["summary"]["outline"]
                .as_array()
                .is_some_and(|a| a.contains(&json!([50.0, 40.0])))
            && back["net"] == "GND"
            && back["poured"] == true
            && (area2 - area1).abs() < 0.5,
        || format!("read back: {} / {back} (poured {area1} mm²)", b4["summary"]),
    )?;
    pass(
        log,
        format!(
            "board 50 x 40 mm, pour {} {area0:.1} mm², {area_cut:.1} mm² after a track, a repour and a 4 x 6 mm pour cutout (in the picture, undo / redo), {area_hole:.1} mm² after a 4 x 4 mm board cutout (lost {hole_loss:.2} mm², expected {hole_want:.2} ± 0.5 with board edge clearance {edge} mm); sliced in two (in the picture) and undone; {area1:.1} mm² after a frame of tracks converted to a cutout; board shape moved and undone: saved and read back",
            pour["object"]["name"].as_str().unwrap_or_default()
        ),
    );

    // 21 reopen the new project (M1 step 15, second half)
    peer.tool(
        "open_project",
        json!({"path": work.join("M1").display().to_string()}),
    )?;
    let parts2 = peer.tool("list_parts", json!({}))?;
    let nets2 = peer.tool("list_nets", json!({}))?;
    let mut des2: Vec<String> = parts2["parts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p["designator"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    des2.sort();
    want(des2 == des && nets2["nets"] == nets["nets"], || {
        format!("after reopening: {des2:?}; {} nets", nets2["total"])
    })?;
    pass(log, "20 parts, 21 nets read back from the files".into());

    // the M1 board (M1 steps 6–8 and 11–15 on the project made above, not on the sample): the schematic is
    // transferred through the change list, the board gets its shape, the parts are moved onto it, the resistor
    // chain is routed, GND is poured on the bottom layer, rule check, outputs, picture, save – and a second look
    // after reopening finds the board in sync with the schematic
    const M1PCB: &str = "Main.PcbDoc";
    let m1_dir = work.join("M1");
    // GND gets a second place in the schematic (a net with one pin is not transferred): a power port on the pin
    // where the tenth and the eleventh part meet
    let g = peer.tool(
        "place_power_port",
        json!({"document": SCH, "at": pt(pins[9][1].0, pins[9][1].1), "name": "GND", "style": "Power Ground", "orientation": 270}),
    )?;
    // a net class for the board, the way a user defines one: a Parameter Set directive on the net MID_A
    let nc = peer.tool(
        "place_directive",
        json!({"document": SCH, "at": pt(pins[3][1].0, pins[3][1].1), "kind": "parameter_set", "net_class": "Mid"}),
    )?;
    want(
        nc["undo"] == "Place Parameter Set"
            && nc["net"] == "MID_A"
            && nc["parameters"] == json!({"ClassName": "Mid"}),
        || format!("place_directive: {nc}"),
    )?;
    // a component class the way a user defines one: a ClassName parameter on two parts (Properties › Parameters)
    let all_parts = peer.tool("list_parts", json!({"limit": 100}))?;
    let mut ends: Vec<String> = Vec::new();
    for part in all_parts["parts"].as_array().into_iter().flatten().take(2) {
        let sp = peer.tool(
            "set_parameter",
            json!({"document": SCH, "id": part["id"], "name": "ClassName", "value": "Ends"}),
        )?;
        want(
            sp["action"] == "added"
                && sp["undo"] == "Add Parameter"
                && sp["designator"] == part["designator"]
                && sp["component_classes"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|c| c == "Ends")),
            || format!("set_parameter: {sp}"),
        )?;
        ends.push(part["designator"].as_str().unwrap_or_default().to_string());
    }
    ends.sort();
    want(ends.len() == 2, || format!("list_parts: {all_parts}"))?;
    // the project option that lets a ClassName parameter make a class (Project › Project Options…)
    let opts = peer.tool("get_project_options", json!({}))?;
    want(
        opts["class_generation"]["user_defined_component_classes"] == true
            && opts["class_generation"]["sheets"]
                .as_array()
                .is_some_and(|a| {
                    a.iter()
                        .any(|r| r["document"] == SCH && r["component_classes"] == true)
                })
            && opts["differential_pair_suffixes"] == json!([]),
        || format!("get_project_options: {opts}"),
    )?;
    let v = peer.tool("validate", json!({}))?;
    let nets3 = peer.tool("list_nets", json!({}))?;
    let gnd_pins = nets3["nets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == "GND"))
        .and_then(|x| x["pins"].as_array().map(Vec::len));
    want(
        g["undo"] == "Place Power Port"
            && v["errors"] == 0
            && nets3["total"] == 20
            && gnd_pins == Some(3),
        || {
            format!(
                "GND on three pins: {g}; {v}; {} nets, GND {gnd_pins:?}",
                nets3["total"]
            )
        },
    )?;
    // a compile mask (Place › Directives › Compile Mask) over the whole of R20 parks the part: its pins leave the
    // nets; collapsed (Properties › Collapsed) brings them back; the mask is then deleted – the design is as before
    let comps = peer.tool(
        "get_sheet",
        json!({"document": SCH, "kinds": ["Component"], "limit": 100}),
    )?;
    let r20 = comps["objects"]
        .as_array()
        .and_then(|a| a.iter().find(|o| o["designator"] == "R20"))
        .cloned()
        .unwrap_or(Value::Null);
    let mut xs = vec![xy(&r20["at"]).0];
    let mut ys = vec![xy(&r20["at"]).1];
    for pin in r20["pins"].as_array().into_iter().flatten() {
        xs.push(xy(&pin["at"]).0);
        ys.push(xy(&pin["at"]).1);
    }
    let lo = |v: &[f64]| (v.iter().cloned().fold(f64::MAX, f64::min) - 60.0).max(0.0);
    let hi = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max) + 60.0;
    let cm = peer.tool(
        "place_compile_mask",
        json!({"document": SCH, "from": pt(lo(&xs), lo(&ys)), "to": pt(hi(&xs), hi(&ys))}),
    )?;
    let has_r20 = |v: &Value| {
        v.as_array()
            .is_some_and(|a| a.iter().any(|i| *i == r20["id"]))
    };
    let pins_of_r20 = |nets: &Value| -> usize {
        nets["nets"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|n| n["pins"].as_array().into_iter().flatten())
            .filter(|p| p.as_str().is_some_and(|t| t.starts_with("R20-")))
            .count()
    };
    let nets_masked = peer.tool("list_nets", json!({}))?;
    let sheet_masked = peer.tool(
        "get_sheet",
        json!({"document": SCH, "kinds": ["Component"], "limit": 100}),
    )?;
    let marked = sheet_masked["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["masked"] == true)
        .count();
    want(
        r20["pins"].as_array().map(Vec::len) == Some(2)
            && cm["undo"] == "Place Compile Mask"
            && cm["object"]["kind"] == "CompileMask"
            && has_r20(&cm["newly_hidden"])
            && pins_of_r20(&nets3) == 2
            && pins_of_r20(&nets_masked) == 0
            && marked == 1,
        || {
            format!(
                "place_compile_mask over R20 {r20}: {cm}; R20 pins in nets {} → {}, {marked} parts marked",
                pins_of_r20(&nets3),
                pins_of_r20(&nets_masked)
            )
        },
    )?;
    let col = peer.tool(
        "set_compile_mask",
        json!({"document": SCH, "id": cm["id"], "collapsed": true}),
    )?;
    let nets_back = peer.tool("list_nets", json!({}))?;
    let del = peer.tool(
        "delete_objects",
        json!({"document": SCH, "ids": [cm["id"]]}),
    )?;
    let no_mask = peer.tool(
        "get_sheet",
        json!({"document": SCH, "kinds": ["CompileMask"]}),
    )?;
    want(
        col["undo"] == "Change Collapsed"
            && col["changed"] == true
            && has_r20(&col["no_longer_hidden"])
            && col["hidden"] == json!([])
            && nets_back["nets"] == nets3["nets"]
            && no_mask["total"] == 0,
        || format!("set_compile_mask: {col}; delete {del}; masks left {no_mask}"),
    )?;
    let dry = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let n_changes = dry["differences"].as_u64().unwrap_or(0);
    let adds = dry["groups"]
        .as_array()
        .and_then(|a| a.iter().find(|g| g["group"] == "Add Components"))
        .map(|g| g["changes"].clone())
        .unwrap_or(Value::Null);
    let empty = peer.tool("get_board", json!({"document": M1PCB}))?["summary"]["counts"].clone();
    want(
        adds == 20
            && dry["failed_checks"] == 0
            && dry["would_run"] == n_changes
            && dry["done"] == 0
            && empty["components"] == 0,
        || format!("dry run: {dry}; board {empty}"),
    )?;
    let eco = peer.tool("update_pcb", json!({}))?;
    want(
        eco["done"] == n_changes
            && eco["undo"] == "Update PCB Document"
            && eco["placed"].as_array().map(Vec::len) == Some(20)
            && eco["list"] == dry["list"],
        || format!("update_pcb: {eco}"),
    )?;
    // the component class of the sheet came with the transfer: all 20 parts are its members
    let classes = peer.tool("get_board", json!({"document": M1PCB, "part": "classes"}))?;
    let sheet_class = classes["items"].as_array().and_then(|a| {
        a.iter().find(|c| {
            c["kind"] == "component"
                && c["auto"] == false
                && c["members"].as_array().map(Vec::len) == Some(20)
        })
    });
    let mid = classes["items"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["kind"] == "net" && c["name"] == "Mid"));
    let ends_class = classes["items"].as_array().and_then(|a| {
        a.iter()
            .find(|c| c["kind"] == "component" && c["name"] == "Ends")
    });
    want(
        sheet_class.is_some()
            && mid.is_some_and(|c| c["members"] == json!(["MID_A"]))
            && ends_class.is_some_and(|c| c["members"] == json!(ends)),
        || {
            format!("no component class with the 20 parts / no net class Mid = [MID_A] / no component class Ends = {ends:?} after update_pcb: {classes}")
        },
    )?;
    // the parameters of the parts came with them: the two parts of class Ends carry ClassName on the board
    let comps = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    let with_class: Vec<&str> = comps["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["parameters"]["ClassName"] == "Ends")
        .filter_map(|c| c["designator"].as_str())
        .collect();
    want(
        with_class.len() == 2 && with_class.iter().all(|d| ends.iter().any(|e| e == d)),
        || {
            format!("ClassName = Ends on the board components {ends:?}: found {with_class:?} in {comps}")
        },
    )?;
    // one undo step takes the whole transfer back, redo brings it again
    let u = peer.tool("undo", json!({"document": M1PCB}))?;
    let none = peer.tool("get_board", json!({"document": M1PCB}))?["summary"]["counts"].clone();
    let r = peer.tool("redo", json!({"document": M1PCB}))?;
    want(
        u["undone"] == "Update PCB Document"
            && none["components"] == 0
            && r["redone"] == "Update PCB Document",
        || format!("undo / redo of the transfer: {u} / {none} / {r}"),
    )?;
    let shape = peer.tool(
        "set_board_shape",
        json!({"document": M1PCB, "points": [pt(0.0, 0.0), pt(50.0, 0.0), pt(50.0, 40.0), pt(0.0, 40.0)]}),
    )?;
    want(shape["undo"] == "Redefine Board Shape", || {
        format!("{shape}")
    })?;
    // the order of the chain, read from the board: the part after X is the one whose pad 1 is on the net of X's
    // pad 2; the chain starts at the part whose pad 1 has no net (VCC has one pin and is not transferred)
    let read_parts = |peer: &mut Peer| -> Result<Vec<BoardPart>, String> {
        let comps = peer.tool(
            "get_board",
            json!({"document": M1PCB, "part": "components", "limit": 100}),
        )?;
        let mut out = Vec::new();
        for c in comps["items"].as_array().cloned().unwrap_or_default() {
            let pad = |n: &str| {
                c["pads"]
                    .as_array()
                    .and_then(|a| a.iter().find(|p| p["name"] == n))
                    .map(|p| {
                        (
                            xy(&p["at"]),
                            p["net"].as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .ok_or_else(|| format!("no pad {n} in {c}"))
            };
            want(c["footprint"] == "R0603", || format!("{c}"))?;
            out.push((
                c["designator"].as_str().unwrap_or_default().to_string(),
                [pad("1")?, pad("2")?],
            ));
        }
        Ok(out)
    };
    let parts0 = read_parts(peer)?;
    let mut order: Vec<usize> = parts0
        .iter()
        .position(|p| p.1[0].1.is_empty())
        .into_iter()
        .collect();
    while let Some(&last) = order.last() {
        let net = &parts0[last].1[1].1;
        match parts0
            .iter()
            .position(|p| !net.is_empty() && &p.1[0].1 == net)
        {
            Some(next) if !order.contains(&next) => order.push(next),
            _ => break,
        }
    }
    want(parts0.len() == 20 && order.len() == 20, || {
        format!(
            "the chain on the board has {} of {} parts: {parts0:?}",
            order.len(),
            parts0.len()
        )
    })?;
    // a serpentine: five parts left to right, the next five back, so every part's neighbour in the chain is next
    // to it and its pad 2 looks at that neighbour
    for (k, &i) in order.iter().enumerate() {
        let (row, col) = (k / 5, k % 5);
        let col = if row % 2 == 0 { col } else { 4 - col };
        let (des, pads) = &parts0[i];
        let mut a = json!({"document": M1PCB, "designator": des,
            "to": pt(5.0 + 10.0 * col as f64, 5.0 + 10.0 * row as f64)});
        let looks_right = pads[1].0 .0 > pads[0].0 .0;
        if looks_right != (row % 2 == 0) {
            a["rotate_by"] = json!(180);
        }
        let mv = peer.tool("move_component", a)?;
        want(
            mv["undo"]
                .as_array()
                .is_some_and(|l| l.first() == Some(&json!("Move"))),
            || format!("{des}: {mv}"),
        )?;
    }
    let parts = read_parts(peer)?;
    let on_board = |p: (f64, f64)| p.0 > 0.0 && p.0 < 50.0 && p.1 > 0.0 && p.1 < 40.0;
    want(
        parts
            .iter()
            .all(|p| on_board(p.1[0].0) && on_board(p.1[1].0)),
        || format!("the 20 parts are not all on the board: {parts:?}"),
    )?;
    // the chain: pad 2 of every part to pad 1 of the next (19 connections, each its own net). The fifth one (the
    // end of the first row up to the second row) changes the layer: top, a via, bottom, a via, top
    const OVER_BOTTOM: usize = 4;
    let (mut routed, mut length, mut chain_nets) = (0u64, 0.0f64, Vec::new());
    let (mut vias, mut bottom_mid) = (0u64, (f64::NAN, f64::NAN));
    for (n, w) in order.windows(2).enumerate() {
        let (from, to) = (&parts[w[0]], &parts[w[1]]);
        let (a, b) = (from.1[1].0, to.1[0].0);
        let net = from.1[1].1.clone();
        if n == OVER_BOTTOM {
            let mid = |k: f64| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
            let (m1, m2) = (mid(0.3), mid(0.7));
            let r1 = peer.tool(
                "route_track",
                json!({"document": M1PCB, "layer": "Top Layer", "from": pt(a.0, a.1), "to": pt(m1.0, m1.1), "via_at_end": true}),
            )?;
            want(r1["continue_at"]["layer"] == "Bottom Layer", || {
                format!("{}-2 → {}-1, first piece: {r1}", from.0, to.0)
            })?;
            let at1 = xy(&r1["continue_at"]["at"]);
            let r2 = peer.tool(
                "route_track",
                json!({"document": M1PCB, "layer": "Bottom Layer", "from": pt(at1.0, at1.1), "to": pt(m2.0, m2.1), "via_at_end": true}),
            )?;
            want(r2["continue_at"]["layer"] == "Top Layer", || {
                format!("{}-2 → {}-1, second piece: {r2}", from.0, to.0)
            })?;
            let at2 = xy(&r2["continue_at"]["at"]);
            let r3 = peer.tool(
                "route_track",
                json!({"document": M1PCB, "layer": "Top Layer", "from": pt(at2.0, at2.1), "to": pt(b.0, b.1)}),
            )?;
            let pieces = [&r1, &r2, &r3];
            let n_vias = pieces
                .iter()
                .map(|r| r["vias"].as_array().map(Vec::len).unwrap_or(0) as u64)
                .sum::<u64>();
            want(
                n_vias == 2
                    && pieces.iter().all(|r| {
                        r["undo"] == "Interactive Routing"
                            && r["net"] == net.as_str()
                            && r["tracks"].as_array().is_some_and(|t| !t.is_empty())
                    }),
                || {
                    format!(
                        "{}-2 → {}-1 over the bottom layer: {r1} / {r2} / {r3}",
                        from.0, to.0
                    )
                },
            )?;
            for r in pieces {
                routed += r["tracks"].as_array().map(Vec::len).unwrap_or(0) as u64;
                length += r["length"].as_f64().unwrap_or(0.0);
            }
            vias += n_vias;
            bottom_mid = ((at1.0 + at2.0) / 2.0, (at1.1 + at2.1) / 2.0);
            chain_nets.push(net);
            continue;
        }
        let r = peer.tool(
            "route_track",
            json!({"document": M1PCB, "layer": "Top Layer", "from": pt(a.0, a.1), "to": pt(b.0, b.1)}),
        )?;
        want(
            r["undo"] == "Interactive Routing"
                && r["net"] == net.as_str()
                && r["tracks"].as_array().is_some_and(|t| !t.is_empty()),
            || format!("{}-2 → {}-1: {r}", from.0, to.0),
        )?;
        routed += r["tracks"].as_array().map(Vec::len).unwrap_or(0) as u64;
        length += r["length"].as_f64().unwrap_or(0.0);
        chain_nets.push(net);
    }
    chain_nets.sort();
    chain_nets.dedup();
    want(
        chain_nets.len() == 19 && chain_nets.contains(&"GND".to_string()),
        || format!("the chain's nets: {chain_nets:?}"),
    )?;
    // GND: three pads (the end of the chain and the two in its middle, which the chain already joins). The pour
    // goes on the BOTTOM layer (M1 step 12): the pad 2 that carries GND in each place gets a short track away from
    // its part and a via; the pour joins the two vias
    let gnd_pads = parts
        .iter()
        .flat_map(|p| p.1.iter())
        .filter(|p| p.1 == "GND")
        .count();
    want(gnd_pads == 3, || {
        format!("GND pads on the board: {gnd_pads}")
    })?;
    let mut gnd_vias = Vec::new();
    for p in parts.iter().filter(|p| p.1[1].1 == "GND") {
        let (p1, p2) = (p.1[0].0, p.1[1].0);
        let away = if p2.0 > p1.0 { 1.7 } else { -1.7 };
        let r = peer.tool(
            "route_track",
            json!({"document": M1PCB, "layer": "Top Layer", "from": pt(p2.0, p2.1), "to": pt(p2.0 + away, p2.1), "via_at_end": true}),
        )?;
        want(
            r["undo"] == "Interactive Routing"
                && r["net"] == "GND"
                && r["vias"].as_array().map(Vec::len) == Some(1)
                && r["continue_at"]["layer"] == "Bottom Layer",
            || format!("GND via at {}-2: {r}", p.0),
        )?;
        routed += r["tracks"].as_array().map(Vec::len).unwrap_or(0) as u64;
        length += r["length"].as_f64().unwrap_or(0.0);
        vias += 1;
        gnd_vias.push(xy(&r["continue_at"]["at"]));
    }
    want(gnd_vias.len() == 2 && vias == 4, || {
        format!("GND vias: {gnd_vias:?}; {vias} vias in all")
    })?;
    // the picture before the pour: pads, tracks and the bottom-layer piece on the bare board
    let r = peer.call("get_image", json!({"document": M1PCB, "width_px": 800}))?;
    let (img, d) = picture(&r)?;
    let (p_a, p_b) = (parts[order[0]].1[1].0, parts[order[1]].1[0].0);
    let first_pad = parts[order[0]].1[0].0;
    let free = (25.0, 10.0);
    let (on_pad, on_track, on_bottom, on_via) = (
        drawn_near(&img, &d, first_pad.0, first_pad.1, 0.3),
        drawn_near(&img, &d, (p_a.0 + p_b.0) / 2.0, (p_a.1 + p_b.1) / 2.0, 0.2),
        drawn_near(&img, &d, bottom_mid.0, bottom_mid.1, 0.2),
        drawn_near(&img, &d, gnd_vias[0].0, gnd_vias[0].1, 0.5),
    );
    let bare = pixel_at(&img, &d, free.0, free.1);
    want(
        on_pad > 0 && on_track > 0 && on_bottom > 0 && on_via > 0,
        || {
            format!("not in the picture: first pad {on_pad} px, first connection {on_track} px, bottom-layer piece {on_bottom} px, GND via {on_via} px; {d}")
        },
    )?;
    let pour = peer.tool(
        "place_polygon_pour",
        json!({"document": M1PCB, "layer": "Bottom Layer", "net": "GND",
            "points": [pt(1.0, 1.0), pt(49.0, 1.0), pt(49.0, 39.0), pt(1.0, 39.0)]}),
    )?;
    let area = pour["object"]["copper_area_mm2"].as_f64().unwrap_or(0.0);
    want(
        pour["object"]["poured"] == true
            && pour["object"]["net"] == "GND"
            && pour["object"]["layer"] == "Bottom Layer"
            && area > 1500.0,
        || format!("{pour}"),
    )?;
    let re = peer.tool("repour", json!({"document": M1PCB}))?;
    want(re["undo"] == "Repour All", || format!("{re}"))?;
    // the pour's Properties form: two fields the board file holds, each one undo step, read back
    let props = peer.tool(
        "set_polygon_pour",
        json!({"document": M1PCB, "ids": [pour["id"]], "remove_islands_less_than": 1.0,
            "pour_over": "same_net_polygons_only"}),
    )?;
    let pour_set = peer.tool("get_board", json!({"document": M1PCB, "part": "polygons"}))?;
    let islands = |g: &Value| {
        (g["settings"]["remove_islands_less_than"]
            .as_f64()
            .unwrap_or(-1.0)
            - 1.0)
            .abs()
            < 0.001
    };
    want(
        props["steps"]
            == json!([{"field": "pour_over", "undo": "Change Pour Over"},
                {"field": "remove_islands_less_than", "undo": "Change Remove Islands"}])
            && props["unchanged"] == json!([])
            && props["polygons"][0]["poured"] == true
            && pour_set["items"][0] == props["polygons"][0]
            && pour_set["items"][0]["settings"]["pour_over"] == "same_net_polygons_only"
            && islands(&pour_set["items"][0]),
        || format!("set_polygon_pour: {props}; read back {pour_set}"),
    )?;
    // rule check (M1 step 13): none on the finished board; a track laid across two neighbouring connections on
    // purpose is reported; taken back, the board is clean again
    let drc = peer.tool("run_drc", json!({"document": M1PCB}))?;
    want(drc["violations"] == 0, || format!("{drc}"))?;
    let (s1, s2) = (parts[order[0]].1[1].0, parts[order[1]].1[1].0);
    let short = peer.tool(
        "place_track",
        json!({"document": M1PCB, "layer": "Top Layer", "width": 0.3, "points": [pt(s1.0, s1.1), pt(s2.0, s2.1)]}),
    )?;
    let drc_bad = peer.tool("run_drc", json!({"document": M1PCB}))?;
    let bad = drc_bad["violations"].as_u64().unwrap_or(0);
    // the findings are read back by rule type; with the Short-Circuit type unticked for the batch check (the
    // window's Rules To Check page, one undo step) the same board reports fewer, and undo brings the tick back
    let shorts = peer.tool(
        "get_violations",
        json!({"document": M1PCB, "rule_type": "Short-Circuit"}),
    )?;
    let n_short = shorts["matched"].as_u64().unwrap_or(0);
    let opt = peer.tool(
        "set_drc_options",
        json!({"document": M1PCB, "batch_off": ["Short-Circuit"]}),
    );
    let fewer = match &opt {
        // a board made by Add New may carry no options record: then the tool must say so and change nothing
        Err(e) => {
            want(e.contains("options record"), || {
                format!("set_drc_options: {e}")
            })?;
            None
        }
        Ok(o) => {
            want(o["undo"] == "Design Rule Checker Options", || {
                format!("{o}")
            })?;
            let less = peer.tool("run_drc", json!({"document": M1PCB}))?;
            let back = peer.tool("undo", json!({"document": M1PCB}))?;
            want(
                less["violations"].as_u64() == Some(bad - n_short)
                    && back["undone"] == "Design Rule Checker Options",
                || format!("without the short-circuit check: {less}; undo {back}"),
            )?;
            Some(bad - n_short)
        }
    };
    let u = peer.tool("undo", json!({"document": M1PCB}))?;
    let drc_again = peer.tool("run_drc", json!({"document": M1PCB}))?;
    want(
        short["undo"] == "Place Track"
            && bad > 0
            && n_short > 0
            && u["undone"] == "Place Track"
            && drc_again["violations"] == 0,
        || {
            format!("a short on purpose: {bad} violations, {n_short} shorts ({drc_bad}; unticked: {fewer:?}); after undo {u}: {drc_again}")
        },
    )?;
    let mut out_files = 0;
    for kind in ["gerber", "bom", "pick_place", "board_pdf", "smart_pdf"] {
        let o = peer.tool("generate_outputs", json!({"document": M1PCB, "kind": kind}))?;
        let list = o["files"].as_array().cloned().unwrap_or_default();
        want(!list.is_empty(), || format!("M1 {kind}: no files"))?;
        for f in &list {
            let rel = f["path"].as_str().unwrap_or_default();
            want(
                rel.starts_with("Project Outputs for M1")
                    && m1_dir.join(rel).is_file()
                    && f["bytes"].as_u64().unwrap_or(0) > 0,
                || format!("M1 {kind}: {rel} missing or empty"),
            )?;
            out_files += 1;
        }
    }
    // the finished board: the bottom pour is drawn where the board was bare before
    let r = peer.call("get_image", json!({"document": M1PCB, "width_px": 800}))?;
    let (img, d) = picture(&r)?;
    let poured = pixel_at(&img, &d, free.0, free.1);
    // kept beside the project for a person to look at
    let _ = img.save(work.join("M1_board.png"));
    want(poured != bare, || {
        format!("not in the picture: the bottom pour at {free:?} is {poured:?}, as before the pour; {d}")
    })?;
    // the board's width as a dimension below it (Place › Dimension › Linear), for the drawing
    let dim = peer.tool(
        "place_dimension",
        json!({"document": M1PCB, "layer": "Mechanical 1", "from": pt(0.0, 0.0), "to": pt(50.0, 0.0),
            "line_at": pt(25.0, -5.0)}),
    )?;
    want(
        dim["undo"] == "Place Dimension" && dim["object"]["value"] == "50.00mm",
        || format!("place_dimension: {dim}"),
    )?;
    let c_before = peer.tool("get_board", json!({"document": M1PCB}))?["summary"]["counts"].clone();
    let saved = peer.tool("save", json!({}))?;
    want(saved["still_modified"] == json!([]), || format!("{saved}"))?;
    peer.tool(
        "open_project",
        json!({"path": m1_dir.display().to_string()}),
    )?;
    let b_after = peer.tool("get_board", json!({"document": M1PCB}))?;
    let c_after = b_after["summary"]["counts"].clone();
    let sync = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let polys = peer.tool("get_board", json!({"document": M1PCB, "part": "polygons"}))?;
    let dims = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "dimensions"}),
    )?;
    want(
        dims["total"] == 1 && dims["items"][0]["value"] == "50.00mm",
        || format!("the dimension after reopening: {dims}"),
    )?;
    want(
        c_after == c_before
            && c_after["components"] == 20
            && c_after["vias"] == vias
            && c_after["tracks"].as_u64().is_some_and(|t| t >= routed)
            && sync["differences"] == 0
            && polys["items"][0]["poured"] == true
            && polys["items"][0]["layer"] == "Bottom Layer"
            && polys["items"][0]["settings"]["pour_over"] == "same_net_polygons_only"
            && islands(&polys["items"][0])
            && b_after["summary"]["outline"]
                .as_array()
                .is_some_and(|a| a.contains(&json!([50.0, 40.0]))),
        || format!("read back: {c_before} → {c_after}; update_pcb {sync}; pours {polys}"),
    )?;
    extra["m1_board"] = json!({"changes": n_changes, "components": 20, "chain_connections": 19,
        "track_segments": routed, "vias": vias, "routed_mm": (length * 1000.0).round() / 1000.0, "gnd_pour_bottom_mm2": area,
        "drc_violations": drc["violations"], "drc_violations_with_a_short": bad, "output_files": out_files});
    pass(
        log,
        format!(
            "{n_changes} changes done as one undo step, 20 x R0603 on a 50 x 40 mm board, 19 connections routed ({routed} segments, {vias} vias, {length:.1} mm; one over the bottom layer), GND pour on the bottom layer {area:.0} mm² joined by two vias (set_polygon_pour: Pour Over and Remove Islands, read back), DRC {} violations ({bad} with a short made on purpose – {n_short} of them Short-Circuit, {}), {out_files} output files, pictures ({on_pad} + {on_track} + {on_bottom} + {on_via} px before the pour; the pour changes the bare board from {bare:?} to {poured:?}), saved; reopened: same counts, update_pcb finds no differences",
            drc["violations"],
            match fewer {
                Some(n) => format!("{n} with that rule type unticked by set_drc_options"),
                None => "the board file has no checker options record to change".to_string(),
            }
        ),
    );

    // Remove Component through the transfer (Q-096): R20 deleted on the sheet → its row passes the check, the
    // footprint leaves the board in the one undo step and the board is saved without it. The sheet's deletion is
    // then undone (the sheet file never changed) and the transfer places R20 again – the board ends in sync.
    let all_parts = peer.tool("list_parts", json!({"limit": 100}))?;
    let r20 = all_parts["parts"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["designator"] == "R20"))
        .map(|p| p["id"].clone())
        .ok_or_else(|| format!("no R20 in {all_parts}"))?;
    peer.tool("delete_objects", json!({"document": SCH, "ids": [r20]}))?;
    let dry = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let gone_row = dry["changes"].as_array().and_then(|a| {
        a.iter()
            .find(|x| x["group"] == "Remove Components" && x["object"] == "R20")
    });
    want(
        gone_row.is_some_and(|x| x["enabled"] == true && x["check"] == "passed")
            && dry["failed_checks"] == 0,
        || format!("update_pcb dry run after deleting R20: {dry}"),
    )?;
    let removed = peer.tool("update_pcb", json!({}))?;
    let left = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    let has_r20 = |b: &Value| {
        b["items"]
            .as_array()
            .is_some_and(|a| a.iter().any(|c| c["designator"] == "R20"))
    };
    want(
        removed["executed"] == true
            && removed["undo"] == "Update PCB Document"
            && removed["placed"] == json!([])
            && left["total"] == 19
            && !has_r20(&left),
        || format!("update_pcb removal: {removed}; components {left}"),
    )?;
    let saved = peer.tool("save", json!({"document": M1PCB}))?;
    want(
        saved["saved"]
            .as_array()
            .is_some_and(|a| a.iter().any(|d| d == M1PCB))
            && saved["still_modified"]
                .as_array()
                .is_some_and(|a| !a.iter().any(|d| d == M1PCB)),
        || format!("save of the board without R20: {saved}"),
    )?;
    // the board was read anew by the save: still 19, and no R20
    let reread = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    want(reread["total"] == 19 && !has_r20(&reread), || {
        format!("after the save: {reread}")
    })?;
    let back = peer.tool("undo", json!({"document": SCH}))?;
    let again = peer.tool("update_pcb", json!({}))?;
    let full = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    let in_sync = peer.tool("update_pcb", json!({"dry_run": true}))?;
    want(
        again["placed"].as_array().map(Vec::len) == Some(1)
            && again["placed"][0]["designator"] == "R20"
            && full["total"] == 20
            && has_r20(&full)
            && in_sync["differences"] == 0,
        || format!("undo {back}; update_pcb again: {again}; components {full}; then {in_sync}"),
    )?;
    let saved = peer.tool("save", json!({"document": M1PCB}))?;
    want(
        saved["still_modified"]
            .as_array()
            .is_some_and(|a| !a.iter().any(|d| d == M1PCB)),
        || format!("save of the board with R20 again: {saved}"),
    )?;
    pass(
        log,
        format!(
            "R20 deleted on the sheet: Remove Components row passed, {} changes done, 19 components, saved; deletion undone: R20 placed again ({} changes), 20 components, in sync, saved",
            removed["done"], again["done"]
        ),
    );

    // the footprint of a part through tools (phase 25): the project has no footprint library of its own (the
    // transfer took R0603 from the library file the parts name); a second library with R0805 joins the project,
    // R1 gets that footprint in its Properties, the transfer exchanges it on the board, both files are saved
    let none = peer.tool("list_footprints", json!({}))?;
    let lib0805 = Path::new(lib)
        .with_file_name("Sample0805.PcbLib")
        .display()
        .to_string();
    peer.refused(
        "add_existing_document",
        json!({"path": Path::new(lib).with_file_name("Nope.PcbLib").display().to_string()}),
        "failed",
    )?;
    let added = peer.tool("add_existing_document", json!({"path": lib0805}))?;
    let fp_doc = added["document"].clone();
    let listed = peer.tool("list_footprints", json!({}))?;
    want(
        none["total"] == 0
            && added["kind"] == "library"
            && listed["libraries"] == json!([fp_doc])
            && listed["footprints"]
                .as_array()
                .is_some_and(|a| a.len() == 1 && a[0]["name"] == "R0805" && a[0]["pads"] == 2),
        || format!("before {none}; added {added}; then {listed}"),
    )?;
    let all_parts = peer.tool("list_parts", json!({"limit": 100}))?;
    let r1 = all_parts["parts"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["designator"] == "R1"))
        .map(|p| p["id"].clone())
        .ok_or_else(|| format!("no R1 in {all_parts}"))?;
    let changed = peer.tool(
        "set_footprint",
        json!({"document": SCH, "id": r1, "footprint": "R0805"}),
    )?;
    want(
        changed["undo"] == "Change Footprint"
            && changed["before"] == "R0603"
            && changed["designator"] == "R1"
            && changed["in_libraries"] == json!([fp_doc]),
        || format!("{changed}"),
    )?;
    let dry = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let row = dry["changes"].as_array().and_then(|a| {
        a.iter().find(|x| {
            x["object"]
                .as_str()
                .is_some_and(|o| o.contains("R1") && o.contains("R0603 -> R0805"))
        })
    });
    want(
        row.is_some_and(|x| x["enabled"] == true && x["check"] == "passed")
            && dry["failed_checks"] == 0,
        || format!("update_pcb dry run after set_footprint: {dry}"),
    )?;
    let group = row.map(|x| x["group"].to_string()).unwrap_or_default();
    let exchanged = peer.tool("update_pcb", json!({}))?;
    let comps = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    let footprint_of = |b: &Value, d: &str| {
        b["items"].as_array().and_then(|a| {
            a.iter()
                .find(|c| c["designator"] == d)
                .map(|c| c["footprint"].clone())
        })
    };
    want(
        exchanged["executed"] == true
            && exchanged["undo"] == "Update PCB Document"
            && comps["total"] == 20
            && footprint_of(&comps, "R1") == Some(json!("R0805"))
            && footprint_of(&comps, "R2") == Some(json!("R0603")),
        || format!("update_pcb: {exchanged}; components {comps}"),
    )?;
    let saved = peer.tool("save", json!({}))?;
    let reread = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "components", "limit": 100}),
    )?;
    let in_sync = peer.tool("update_pcb", json!({"dry_run": true}))?;
    want(
        saved["still_modified"] == json!([])
            && reread["total"] == 20
            && footprint_of(&reread, "R1") == Some(json!("R0805"))
            && in_sync["differences"] == 0,
        || format!("save {saved}; components {reread}; then {in_sync}"),
    )?;
    pass(
        log,
        format!(
            "no footprint library, then {fp_doc} with R0805; R1 R0603 -> R0805 on the sheet (Change Footprint), row in {group} passed, {} changes done, board R1 = R0805, saved, in sync",
            exchanged["done"]
        ),
    );
    let detail = crate::client_lib::m1_wizard_outside(peer, Path::new(&lib0805))?;
    pass(log, detail);

    // rules created, re-ordered, renamed and deleted through tools (phase 26) on the M1 board: a width rule for
    // one net above the board's own, a clearance no board keeps (the batch check reports it, and no longer once
    // the rule is deleted); the width rule stays and is in the saved file
    let rules_of = |v: &Value, kind: &str| -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = v["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["kind"] == kind)
            .map(|r| {
                (
                    r["name"].as_str().unwrap_or_default().to_string(),
                    r["priority"].as_u64().unwrap_or(0),
                )
            })
            .collect();
        out.sort_by_key(|x| x.1);
        out
    };
    let clearance_violations = |v: &Value| {
        v["by_rule_type"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["rule_type"] == "Clearance"))
            .and_then(|t| t["violations"].as_u64())
    };
    let rules0 = peer.tool("get_rules", json!({"document": M1PCB}))?;
    let widths0 = rules_of(&rules0, "Width");
    let made = peer.tool(
        "add_rule",
        json!({"document": M1PCB, "type": "Width", "name": "Width_Power", "scope1": "InNet('GND')",
            "values": {"MINLIMIT": 0.3, "PREFEREDWIDTH": 0.5, "MAXLIMIT": 1}}),
    )?;
    want(
        made["undo"] == "Edit Design Rules"
            && made["rule"]["priority"] == 1
            && made["rule"]["scope1_text"] == "InNet('GND')"
            && made["rules_of_type"].as_u64() == Some(widths0.len() as u64 + 1),
        || format!("add_rule: {made}; width rules before {widths0:?}"),
    )?;
    peer.refused(
        "add_rule",
        json!({"document": M1PCB, "type": "Width", "name": "Width_Power"}),
        "invalid",
    )?;
    let last = widths0.len() as u64 + 1;
    let moved = peer.tool(
        "set_rule",
        json!({"document": M1PCB, "name": "Width_Power", "priority": last, "new_name": "Width_GND_Net"}),
    )?;
    let rules1 = peer.tool("get_rules", json!({"document": M1PCB}))?;
    let widths1 = rules_of(&rules1, "Width");
    want(
        moved["rule"]["name"] == "Width_GND_Net"
            && moved["rule"]["priority"] == last
            && widths1.last().map(|x| x.0.as_str()) == Some("Width_GND_Net")
            && widths1[..widths1.len() - 1] == widths0[..],
        || format!("set_rule priority + new_name: {moved}; width rules {widths1:?}"),
    )?;
    let base = peer.tool("run_drc", json!({"document": M1PCB}))?;
    let wide = peer.tool(
        "add_rule",
        json!({"document": M1PCB, "type": "Clearance", "name": "Clearance_Wide", "values": {"CLEARANCE": 20}}),
    )?;
    let with_wide = peer.tool("run_drc", json!({"document": M1PCB}))?;
    let gone = peer.tool(
        "delete_rule",
        json!({"document": M1PCB, "name": "Clearance_Wide"}),
    )?;
    let without = peer.tool("run_drc", json!({"document": M1PCB}))?;
    let (v0, v1, v2) = (
        clearance_violations(&base),
        clearance_violations(&with_wide),
        clearance_violations(&without),
    );
    want(
        wide["rule"]["priority"] == 1
            && gone["deleted"] == "Clearance_Wide"
            && gone["undo"] == "Edit Design Rules"
            && v0.is_some()
            && v1 > v0
            && v2 == v0,
        || format!("clearance violations {v0:?} → {v1:?} → {v2:?}; add {wide}; delete {gone}"),
    )?;
    let saved = peer.tool("save", json!({"document": M1PCB}))?;
    let rules2 = peer.tool("get_rules", json!({"document": M1PCB}))?;
    let kept = rules2["rules"]
        .as_array()
        .and_then(|a| a.iter().find(|r| r["name"] == "Width_GND_Net"))
        .cloned()
        .unwrap_or(Value::Null);
    want(
        saved["still_modified"]
            .as_array()
            .is_some_and(|a| !a.iter().any(|d| d == M1PCB))
            && kept["scope1_text"] == "InNet('GND')"
            && kept["priority"] == last
            && rules_of(&rules2, "Clearance") == rules_of(&rules0, "Clearance")
            && rules_of(&rules2, "Width") == widths1,
        || format!("after the save: {rules2}"),
    )?;
    pass(
        log,
        format!(
            "Width_Power created above {} width rule(s), moved to place {last} and renamed Width_GND_Net; Clearance_Wide 20 mm: clearance violations {} → {} → {} after delete_rule; saved, read back",
            widths0.len(),
            v0.unwrap_or(0),
            v1.unwrap_or(0),
            v2.unwrap_or(0)
        ),
    );

    // the board's drawing objects through tools (phase 27), above everything the board holds: a string on the top
    // overlay, a circle on a mechanical layer, a keep-out fill and a solid GND region – listed, seen in the
    // picture where nothing was drawn before, saved and read back from the file
    let sum = peer.tool("get_board", json!({"document": M1PCB}))?["summary"].clone();
    let (bx, by) = (
        sum["bbox"]["min"][0].as_f64().unwrap_or(0.0),
        sum["bbox"]["max"][1].as_f64().unwrap_or(0.0) + 10.0,
    );
    let count = |v: &Value, k: &str| v["counts"][k].as_u64().unwrap_or(0);
    let region = json!({"x1": bx - 2.0, "y1": by - 2.0, "x2": bx + 42.0, "y2": by + 14.0});
    let r = peer.call(
        "get_image",
        json!({"document": M1PCB, "width_px": 800, "region": region}),
    )?;
    let (img0, d0) = picture(&r)?;
    // the four places before anything is there (the picture's background pixel may be board or bare canvas –
    // what counts is that each place changes)
    let spots = [
        (bx + 5.0, by + 1.0, 2.0),
        (bx + 20.0, by + 5.0, 3.5),
        (bx + 28.0, by + 5.0, 1.5),
        (bx + 36.0, by + 5.0, 2.0),
    ];
    let before: Vec<usize> = spots
        .iter()
        .map(|(x, y, h)| drawn_near(&img0, &d0, *x, *y, *h))
        .collect();
    let text = peer.tool(
        "place_string",
        json!({"document": M1PCB, "layer": "Top Overlay", "at": pt(bx, by), "text": "M1 REV A", "height": 2,
            "stroke_width": 0.3}),
    )?;
    let arc = peer.tool(
        "place_arc",
        json!({"document": M1PCB, "layer": "Mechanical 1", "center": pt(bx + 20.0, by + 5.0), "radius": 3,
            "start_angle": 0, "end_angle": 360, "width": 0.3}),
    )?;
    let fill = peer.tool(
        "place_fill",
        json!({"document": M1PCB, "layer": "Keep-Out Layer", "from": pt(bx + 26.0, by + 2.0), "to": pt(bx + 30.0, by + 8.0)}),
    )?;
    let solid = peer.tool(
        "place_region",
        json!({"document": M1PCB, "layer": "Top Layer", "net": "GND",
            "points": [pt(bx + 33.0, by + 2.0), pt(bx + 39.0, by + 2.0), pt(bx + 39.0, by + 8.0), pt(bx + 33.0, by + 8.0)]}),
    )?;
    peer.refused(
        "place_string",
        json!({"document": M1PCB, "layer": "No Such Layer", "at": pt(bx, by), "text": "x"}),
        "not_found",
    )?;
    let sum1 = peer.tool("get_board", json!({"document": M1PCB}))?["summary"].clone();
    want(
        text["undo"] == "Place String"
            && arc["undo"] == "Place Arc"
            && fill["undo"] == "Place Fill"
            && solid["undo"] == "Place Solid Region"
            && solid["object"]["net"] == "GND"
            && solid["object"]["area_mm2"] == 36.0
            && ["texts", "arcs", "fills", "regions"]
                .iter()
                .all(|k| count(&sum1, k) == count(&sum, k) + 1),
        || {
            format!(
                "{text} / {arc} / {fill} / {solid}; counts {} → {}",
                sum["counts"], sum1["counts"]
            )
        },
    )?;
    let r = peer.call(
        "get_image",
        json!({"document": M1PCB, "width_px": 800, "region": region}),
    )?;
    let (img1, d1) = picture(&r)?;
    let after: Vec<usize> = spots
        .iter()
        .map(|(x, y, h)| drawn_near(&img1, &d1, *x, *y, *h))
        .collect();
    want(
        before.iter().all(|n| *n == before[0])
            && after.iter().zip(&before).all(|(a, b)| a.abs_diff(*b) > 10),
        || {
            format!(
                "drawn pixels at string / arc / fill / region: {before:?} before, {after:?} after; {d1}"
            )
        },
    )?;
    let saved = peer.tool("save", json!({"document": M1PCB}))?;
    let sum2 = peer.tool("get_board", json!({"document": M1PCB}))?["summary"].clone();
    let texts = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "texts", "limit": 1000}),
    )?;
    let arcs = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "arcs", "limit": 1000}),
    )?;
    let kept_text = texts["items"].as_array().is_some_and(|a| {
        a.iter().any(|t| {
            t["text"] == "M1 REV A"
                && t["layer"] == "Top Overlay"
                && t["height"] == 2.0
                && t["stroke_width"] == 0.3
        })
    });
    let kept_arc = arcs["items"].as_array().is_some_and(|a| {
        a.iter()
            .any(|x| x["layer"] == "Mechanical 1" && x["radius"] == 3.0 && x["end_angle"] == 360.0)
    });
    want(
        saved["still_modified"]
            .as_array()
            .is_some_and(|a| !a.iter().any(|d| d == M1PCB))
            && kept_text
            && kept_arc
            && ["texts", "arcs", "fills", "regions"]
                .iter()
                .all(|k| count(&sum2, k) == count(&sum1, k)),
        || {
            format!(
                "after the save: counts {}; texts {texts}; arcs {arcs}",
                sum2["counts"]
            )
        },
    )?;
    pass(
        log,
        format!(
            "string M1 REV A (Top Overlay), circle r 3 mm (Mechanical 1), keep-out fill, GND region 36 mm²: listed, drawn ({after:?} px at the four places, {before:?} before), saved, read back"
        ),
    );

    // what the window shows of the board's connections and order (phase 29), on the routed M1 board: a net gets
    // its own connection colour; a track of it is deleted, so one connection is left to route and its line is in
    // the picture in that colour; hidden, it leaves the picture and stays in the list; shown again; a measurement
    // is drawn and cleared; a small pour is brought in front of the GND pour and takes its copper. The track and
    // the pour are taken back by undo, the colour is saved and read back.
    let magenta = |p: [u8; 4]| p[0] > 170 && p[1] < 110 && p[2] > 170;
    let yellow = |p: [u8; 4]| p[0] > 225 && p[1] > 195 && p[1] < 250 && p[2] < 70;
    let shot = |peer: &mut Peer| -> Result<image::RgbaImage, String> {
        let r = peer.call("get_image", json!({"document": M1PCB, "width_px": 1600}))?;
        Ok(picture(&r)?.0)
    };
    let conn0 = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "connections"}),
    )?;
    let tracks = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "tracks", "limit": 1000}),
    )?;
    let Some(track) = tracks["items"].as_array().and_then(|a| {
        a.iter()
            .find(|t| t["net"].is_string() && t["net"] != "GND" && t["component"].is_null())
            .cloned()
    }) else {
        return Err(format!("no routed track of a signal net: {tracks}"));
    };
    let net_name = track["net"].as_str().unwrap_or_default().to_string();
    let img0 = shot(peer)?;
    let colour = peer.tool(
        "set_net",
        json!({"document": M1PCB, "net": net_name, "color": "#FF00FF"}),
    )?;
    let img_routed = shot(peer)?;
    let del = peer.tool(
        "delete_objects",
        json!({"document": M1PCB, "ids": [track["id"]]}),
    )?;
    let conn1 = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "connections"}),
    )?;
    let line = conn1["items"]
        .as_array()
        .and_then(|a| a.iter().find(|l| l["net"] == net_name.as_str()))
        .cloned()
        .unwrap_or(Value::Null);
    want(
        colour["undo"] == "Edit Net"
            && colour["net"]["color"] == "#FF00FF"
            && del["deleted"].as_array().map(Vec::len) == Some(1)
            && conn1["to_route"].as_u64() == conn0["to_route"].as_u64().map(|n| n + 1)
            && line["length_mm"].as_f64().is_some_and(|l| l > 0.0)
            && line.get("hidden").is_none(),
        || format!("{colour}; {del}; connections {conn0} → {conn1}"),
    )?;
    let img_line = shot(peer)?;
    let hide = peer.tool(
        "set_net",
        json!({"document": M1PCB, "net": net_name, "hide_connections": true}),
    )?;
    let conn2 = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "connections"}),
    )?;
    let img_hidden = shot(peer)?;
    let show = peer.tool("set_connections", json!({"document": M1PCB, "show": true}))?;
    let img_shown = shot(peer)?;
    let pink = [&img0, &img_routed, &img_line, &img_hidden, &img_shown].map(|i| tinted(i, magenta));
    want(
        hide["hidden"] == 1
            && conn2["to_route"] == conn1["to_route"]
            && conn2["hidden_nets"] == json!([net_name])
            && conn2["items"].as_array().is_some_and(|a| {
                a.iter()
                    .any(|l| l["net"] == net_name.as_str() && l["hidden"] == true)
            })
            && show["changed"] == 1
            && show["undo"] == "Show Connections"
            && show["hidden"] == 0,
        || format!("{hide}; {conn2}; {show}"),
    )?;
    want(
        pink[0] == pink[1] && pink[2] > pink[1] + 5 && pink[3] == pink[1] && pink[4] == pink[2],
        || {
            format!("pixels in the net's connection colour: before, coloured (routed), line, hidden, shown = {pink:?}")
        },
    )?;
    // the measurement along the open connection: the list's own length
    let (from, to) = (line["from"].clone(), line["to"].clone());
    let ends = json!({"document": M1PCB, "from": {"x": from[0], "y": from[1]}, "to": {"x": to[0], "y": to[1]}});
    peer.tool("set_connections", json!({"document": M1PCB, "show": false}))?;
    let img_m0 = shot(peer)?;
    let meas = peer.tool("measure_distance", ends)?;
    let img_m1 = shot(peer)?;
    let cleared = peer.tool(
        "measure_distance",
        json!({"document": M1PCB, "clear": true}),
    )?;
    let img_m2 = shot(peer)?;
    let gold = [&img_m0, &img_m1, &img_m2].map(|i| tinted(i, yellow));
    let same_length = (meas["distance"]["mm"].as_f64().unwrap_or(-1.0)
        - line["length_mm"].as_f64().unwrap_or(0.0))
    .abs()
        < 0.001;
    want(
        meas["drawn"] == true
            && meas["overlays"] == 1
            && same_length
            && meas["lines"].as_array().map(Vec::len) == Some(3)
            && cleared["cleared"] == 1
            && cleared["overlays"] == 0,
        || format!("{meas}; {cleared}; line {line}"),
    )?;
    want(gold[1] > gold[0] + 5 && gold[2] == gold[0], || {
        format!("pixels in the measurement's colour: before, measured, cleared = {gold:?}")
    })?;
    // back to the routed board: Hide All, Show All, Hide Connections of the net and the deleted track are undone
    // (the measurement made no step); the colour stays
    for label in ["Hide Connections", "Show Connections", "Edit Net", "Delete"] {
        let u = peer.tool("undo", json!({"document": M1PCB}))?;
        want(
            u["undone"].as_str().is_some_and(|l| l.contains(label)),
            || format!("undo, expected {label}: {u}"),
        )?;
    }
    let conn3 = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "connections"}),
    )?;
    want(
        conn3["to_route"] == conn0["to_route"] && conn3["hidden"] == 0,
        || format!("after the undo: {conn3}"),
    )?;

    // the pour order: a 6 x 6 mm pour of the net inside the GND pour of the bottom layer gets no copper while it
    // is poured after it, and its whole area once it is brought to the front
    let polys0 = peer.tool("get_board", json!({"document": M1PCB, "part": "polygons"}))?;
    let Some(big) = polys0["items"].as_array().and_then(|a| {
        a.iter()
            .filter(|g| g["net"] == "GND" && g["poured"] == true)
            .max_by(|x, y| {
                x["copper_area_mm2"]
                    .as_f64()
                    .partial_cmp(&y["copper_area_mm2"].as_f64())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cloned()
    }) else {
        return Err(format!("no poured GND pour: {polys0}"));
    };
    let o = &big["outline"];
    let (cx, cy) = (
        (o[0][0].as_f64().unwrap_or(0.0) + o[2][0].as_f64().unwrap_or(0.0)) / 2.0,
        (o[0][1].as_f64().unwrap_or(0.0) + o[2][1].as_f64().unwrap_or(0.0)) / 2.0,
    );
    let small = peer.tool(
        "place_polygon_pour",
        json!({"document": M1PCB, "layer": big["layer"], "net": net_name,
            "points": [pt(cx - 3.0, cy - 3.0), pt(cx + 3.0, cy - 3.0), pt(cx + 3.0, cy + 3.0), pt(cx - 3.0, cy + 3.0)]}),
    )?;
    peer.tool(
        "set_polygon_pour",
        json!({"document": M1PCB, "ids": [small["id"]], "remove_dead_copper": false}),
    )?;
    // a pour as get_board lists it, with its place in the pour order of its layer (1 = poured first)
    let poly = |peer: &mut Peer, id: &Value| -> Result<Value, String> {
        let l = peer.tool("get_board", json!({"document": M1PCB, "part": "polygons"}))?;
        let mut g = l["items"]
            .as_array()
            .and_then(|a| a.iter().find(|g| &g["id"] == id).cloned())
            .unwrap_or(Value::Null);
        let place = l["pour_order"].as_array().and_then(|layers| {
            layers.iter().find_map(|layer| {
                layer["pours"]
                    .as_array()
                    .and_then(|a| a.iter().position(|x| &x["id"] == id))
            })
        });
        g["pour_order"] = json!(place.map(|k| k + 1));
        Ok(g)
    };
    let (small0, big0) = (poly(peer, &small["id"])?, poly(peer, &big["id"])?);
    let front = peer.tool(
        "set_pour_order",
        json!({"document": M1PCB, "ids": [small["id"]], "to": "front"}),
    )?;
    let (small1, big1) = (poly(peer, &small["id"])?, poly(peer, &big["id"])?);
    let again = peer.tool(
        "set_pour_order",
        json!({"document": M1PCB, "ids": [small["id"]], "to": "front"}),
    )?;
    let back = peer.tool(
        "set_pour_order",
        json!({"document": M1PCB, "ids": [small["id"]], "to": "back_of", "target": big["id"]}),
    )?;
    let small2 = poly(peer, &small["id"])?;
    let area = |g: &Value| g["copper_area_mm2"].as_f64().unwrap_or(-1.0);
    want(
        small0["pour_order"].as_u64() > big0["pour_order"].as_u64()
            && front["changed"] == true
            && front["undo"] == "Bring To Front"
            && front["order"][0]["pours"][0]["id"] == small["id"]
            && small1["pour_order"] == 1
            && again["changed"] == false
            && back["undo"] == "Send To Back Of"
            && small2["pour_order"].as_u64() > Some(1),
        || format!("{small0} / {big0}; {front}; {small1} / {big1}; {again}; {back}; {small2}"),
    )?;
    want(
        area(&small1) > area(&small0) + 10.0
            && area(&big1) < area(&big0) - 10.0
            && (area(&small2) - area(&small0)).abs() < 0.5,
        || {
            format!(
                "copper mm²: small pour {} → {} → {}, GND pour {} → {}",
                area(&small0),
                area(&small1),
                area(&small2),
                area(&big0),
                area(&big1)
            )
        },
    )?;
    for _ in 0..4 {
        peer.tool("undo", json!({"document": M1PCB}))?;
    }
    let polys1 = peer.tool("get_board", json!({"document": M1PCB, "part": "polygons"}))?;
    want(polys1["total"] == polys0["total"], || {
        format!("pours after the undo: {polys1}")
    })?;
    let saved = peer.tool("save", json!({"document": M1PCB}))?;
    peer.tool(
        "open_project",
        json!({"path": work.join("M1").display().to_string()}),
    )?;
    let nets_back = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "nets", "limit": 1000}),
    )?;
    let kept = nets_back["items"].as_array().and_then(|a| {
        a.iter()
            .find(|n| n["name"] == net_name.as_str())
            .map(|n| n["connection_color"].clone())
    });
    let conn4 = peer.tool(
        "get_board",
        json!({"document": M1PCB, "part": "connections"}),
    )?;
    want(
        saved["still_modified"]
            .as_array()
            .is_some_and(|a| !a.iter().any(|d| d == M1PCB))
            && kept == Some(json!("#FF00FF"))
            && conn4["to_route"] == conn0["to_route"],
        || format!("{saved}; colour read back {kept:?}; {conn4}"),
    )?;
    pass(
        log,
        format!(
            "net {net_name}: connection colour #FF00FF, one track deleted = {} to route ({} before), its {} mm line in the picture ({pink:?} px: before, coloured, line, hidden, shown), measured {} (drawn {gold:?} px: before, measured, cleared); 6 x 6 mm pour brought to the front {:.1} → {:.1} mm² (GND pour {:.1} → {:.1}), sent back, undone; colour saved and read back",
            conn1["to_route"],
            conn0["to_route"],
            line["length_mm"],
            meas["lines"][0].as_str().unwrap_or_default(),
            area(&small0),
            area(&small1),
            area(&big0),
            area(&big1)
        ),
    );

    // 22 protocol errors
    let v = peer.request(
        "tools/call",
        json!({"name": "format_disk", "arguments": {}}),
    )?;
    want(v["error"]["code"] == crate::proto::INVALID_PARAMS, || {
        format!("{v}")
    })?;
    let v = peer.request(
        "tools/call",
        json!({"name": "get_sheet", "arguments": {"doc": SCH}}),
    )?;
    want(v["error"]["code"] == crate::proto::INVALID_PARAMS, || {
        format!("{v}")
    })?;
    peer.send_raw("{this is not json")?;
    let v = peer.read()?;
    want(v["error"]["code"] == crate::proto::PARSE_ERROR, || {
        format!("{v}")
    })?;
    want(
        peer.tool("get_status", json!({}))?["project"]["name"] == "M1",
        || "the server did not go on".to_string(),
    )?;
    pass(log, "unknown tool, bad arguments, malformed line".into());

    // 23 stdout cleanliness
    want(peer.dirty.is_empty(), || {
        format!(
            "{} of {} stdout lines are not protocol: {:?}",
            peer.dirty.len(),
            peer.seen,
            peer.dirty.first()
        )
    })?;
    pass(
        log,
        format!("{} lines, {} requests", peer.seen, peer.next_id),
    );

    // 24 closing the pipe does not close the window
    peer.stdin = None;
    std::thread::sleep(Duration::from_millis(1500));
    let state = peer.child.try_wait().map_err(|e| e.to_string())?;
    want(state.is_none(), || {
        format!("the application ended when the client disconnected: {state:?}")
    })?;
    pass(log, "process alive 1.5 s after stdin closed".into());

    extra["m1"] = json!({"1": "PASS", "2": "PASS", "3": "PASS", "4": "PASS", "5": "PASS",
        "6": "PASS (update_pcb: 20 footprints on the M1 board)", "7": "PASS on the M1 board (set_board_shape)",
        "8": "PASS on the M1 board (move_component; the connection lines are the window's)",
        "9": "PASS on the sample board (set_rule, set_grid)", "10": "PASS on the sample board (place_pad, set_grid)",
        "11": "PASS on the M1 board (route_track: the 19 chain connections, one of them over the bottom layer with two vias)",
        "12": "PASS on the M1 board, bottom layer (place_polygon_pour GND joins the vias of its pads, repour)",
        "13": "PASS on the M1 board (0 violations; a short made on purpose is reported; 0 again after undo)", "14": "PASS on the M1 board",
        "15": "PASS (board in sync after reopening)", "16": "not a tool"});
    extra["requests"] = json!(peer.next_id);
    Ok(())
}
