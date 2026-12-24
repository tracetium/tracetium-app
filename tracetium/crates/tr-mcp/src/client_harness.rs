//! The script `mcp_harness` of the test client ([`crate::client`], QUEUE Q-430): the four read-only harness tools of
//! the installed application, `harness_library_summary`, `connector_family`, `mating_parts` and `contact_options`.
//! The project is the synthetic KiCad board of the ui-script hlmate with `Syn.TrHlib` beside it (written by the
//! installed-app test). The expected values are written here by hand from those files, not computed by the lookups.

use crate::client::{want, Peer};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tr_ui::autosave::Prefs;

/// The steps of `mcp_harness`, in order.
pub const HARNESS_STEPS: [&str; 7] = [
    "initialize, tools/list: the four harness tools, read-only",
    "no library in use: the lookups say so; the summary reads Syn.TrHlib inside the project folder",
    "Syn.TrHlib in Preferences: harness_library_summary (in use, counts); a library outside the project is refused",
    "connector_family: J1 = SYN-2.54 crimp header with 2 positions, J2 unknown with the reason, J9 not on the board",
    "mating_parts J1: SYN-H2 verified, SYN-H2S suggestion, SYN-H4 not offered (positions); a page of one",
    "contact_options SYN-H2: SYN-C1 fits 0.3 mm2, plating warning against Au, 0.1 mm2 rejected",
    "nothing written, stdout protocol-only, the window stays when stdin closes",
];

const TOOLS: [&str; 4] = [
    "harness_library_summary",
    "connector_family",
    "mating_parts",
    "contact_options",
];
const LIB: &str = "Syn.TrHlib";
const FILES: [&str; 3] = ["demo.kicad_pro", "demo.kicad_pcb", LIB];

/// `mcp_harness`: two server processes one after the other, without and with the library in Preferences.
pub(crate) fn harness(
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
    let before = contents(&dir)?;
    let config = |name: &str, libraries: Vec<String>| -> Result<PathBuf, String> {
        let c = dir.join(name);
        std::fs::create_dir_all(&c).map_err(|e| format!("{}: {e}", c.display()))?;
        // the file Tools › Preferences… writes; the window itself is the ui-script hlmate
        Prefs {
            harness_libraries: libraries,
            ..Prefs::default()
        }
        .save(&c)?;
        Ok(c)
    };

    let bare = config("McpConfigNoLibrary", Vec::new())?;
    let mut peer = Peer::start(exe, &bare, &report.with_extension("stderr0.txt"))?;
    let r = without_library(&mut peer, &dir, log);
    let first = peer.next_id;
    end(&mut peer);
    r?;

    let used = config("McpConfig", vec![dir.join(LIB).display().to_string()])?;
    let mut peer = Peer::start(exe, &used, &report.with_extension("stderr.txt"))?;
    let r = with_library(&mut peer, &dir, &before, log);
    extra["requests"] = json!(first + peer.next_id);
    end(&mut peer);
    r
}

/// Whatever happened: the server process must not outlive the test.
fn end(peer: &mut Peer) {
    let _ = peer.child.kill();
    let _ = peer.child.wait();
}

fn contents(dir: &Path) -> Result<Vec<Vec<u8>>, String> {
    FILES
        .iter()
        .map(|n| std::fs::read(dir.join(n)).map_err(|e| format!("{n}: {e}")))
        .collect()
}

fn pass(log: &mut Vec<(String, bool, String)>, detail: String) {
    let path = HARNESS_STEPS[log.len()];
    log.push((path.to_string(), true, detail));
}

fn handshake(peer: &mut Peer) -> Result<(), String> {
    let v = peer.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "tracetium-mcp-client", "version": tr_ui::VERSION}}),
    )?;
    want(v["result"]["serverInfo"]["name"] == "tracetium", || {
        format!("unexpected initialize result {v}")
    })?;
    peer.send_raw(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string())
}

fn protocol_only(peer: &Peer) -> Result<(), String> {
    want(peer.dirty.is_empty(), || {
        format!(
            "{} of {} stdout lines are not protocol: {:?}",
            peer.dirty.len(),
            peer.seen,
            peer.dirty.first()
        )
    })
}

fn open(peer: &mut Peer, dir: &Path) -> Result<(), String> {
    let project = dir.join("demo.kicad_pro").display().to_string();
    let p = peer.tool("open_project", json!({"path": project}))?;
    want(p["project"]["format"] == "kicad", || format!("{p}"))
}

fn without_library(
    peer: &mut Peer,
    dir: &Path,
    log: &mut Vec<(String, bool, String)>,
) -> Result<(), String> {
    handshake(peer)?;
    let v = peer.request("tools/list", json!({}))?;
    let tools = v["result"]["tools"].as_array().cloned().unwrap_or_default();
    for name in TOOLS {
        let t = tools.iter().find(|t| t["name"] == name);
        want(
            t.is_some_and(|t| t["annotations"]["readOnlyHint"] == true),
            || format!("{name} is not listed as a read-only tool: {t:?}"),
        )?;
    }
    pass(log, format!("{} of {} tools", TOOLS.len(), tools.len()));

    open(peer, dir)?;
    for (name, args) in [
        ("connector_family", json!({"designator": "J1"})),
        ("mating_parts", json!({"designator": "J1"})),
        (
            "contact_options",
            json!({"housing_mpn": "SYN-H2", "wire_um2": 300_000, "insulation": 1.2}),
        ),
    ] {
        peer.refused(name, args.clone(), "not_found")?;
        let r = peer.call(name, args)?;
        want(
            r["structuredContent"]["message"] == "No harness library is in use",
            || format!("{name}: {r}"),
        )?;
    }
    let s = peer.tool("harness_library_summary", json!({"path": LIB}))?;
    want(
        s["in_use"] == false && s["position"].is_null() && s["name"] == "Syn",
        || format!("{s}"),
    )?;
    pass(log, format!("3 lookups refused; {LIB} read, not in use"));
    protocol_only(peer)
}

fn with_library(
    peer: &mut Peer,
    dir: &Path,
    before: &[Vec<u8>],
    log: &mut Vec<(String, bool, String)>,
) -> Result<(), String> {
    handshake(peer)?;
    open(peer, dir)?;

    let s = peer.tool("harness_library_summary", json!({"path": LIB}))?;
    want(
        s["in_use"] == true
            && s["position"] == 1
            && s["name"] == "Syn"
            && s["counts"] == json!({"families": 1, "housings": 3, "contacts": 1, "board_mpns": 1})
            && s["families"][0]["name"] == "SYN-2.54 crimp"
            && s["families"][0]["pitch_mm"] == 2.54
            && s["incomplete"] == json!([]),
        || format!("{s}"),
    )?;
    peer.refused(
        "harness_library_summary",
        json!({"path": "../Other.TrHlib"}),
        "not_allowed",
    )?;
    pass(log, format!("{}", s["counts"]));

    let j1 = peer.tool("connector_family", json!({"designator": "J1"}))?;
    let f = &j1["family"];
    want(
        j1["document"] == "demo.kicad_pcb"
            && j1["known"] == true
            && j1["mpn"] == "SYN-B2"
            && f["name"] == "SYN-2.54 crimp"
            && f["library"] == LIB
            && f["role"] == "header"
            && f["positions"] == 2
            && j1["warnings"] == json!([])
            && j1["not_read"] == json!([]),
        || format!("{j1}"),
    )?;
    let j2 = peer.tool("connector_family", json!({"designator": "J2"}))?;
    want(
        j2["known"] == false
            && j2["family"].is_null()
            && j2["reason"]
                == "the MPN \"SYN-NOPE\" (parameter \"MPN\") is not in the board MPN table of Syn.TrHlib",
        || format!("{j2}"),
    )?;
    peer.refused("connector_family", json!({"designator": "J9"}), "not_found")?;
    pass(
        log,
        format!("J1 {} {}, J2: {}", f["name"], f["role"], j2["reason"]),
    );

    let m = peer.tool("mating_parts", json!({"designator": "J1"}))?;
    let mates: Vec<Value> = m["mates"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| json!([x["mpn"], x["compat"], x["offered"], x["mismatch"]]))
                .collect()
        })
        .unwrap_or_default();
    want(
        m["total"] == 3
            && m["offered"] == 2
            && mates
                == [
                    json!(["SYN-H2", "verified", true, null]),
                    json!(["SYN-H2S", "suggestion", true, null]),
                    json!(["SYN-H4", "incompatible", false, "positions"]),
                ],
        || format!("{m}"),
    )?;
    let page = peer.tool(
        "mating_parts",
        json!({"designator": "J1", "offset": 1, "limit": 1}),
    )?;
    want(
        page["total"] == 3
            && page["mates"].as_array().map_or(0, Vec::len) == 1
            && page["mates"][0]["mpn"] == "SYN-H2S",
        || format!("{page}"),
    )?;
    pass(log, format!("{}", json!(mates)));

    let mut wire = |area: u32, plating: Option<&str>| -> Result<Value, String> {
        let mut a = json!({"housing_mpn": "SYN-H2", "wire_um2": area, "insulation": 1.2});
        if let Some(p) = plating {
            a["mate_plating"] = json!(p);
        }
        peer.tool("contact_options", a)
    };
    let (fit, gold, thin) = (
        wire(300_000, None)?,
        wire(300_000, Some("Au"))?,
        wire(100_000, None)?,
    );
    want(
        fit["housing"]["library"] == LIB
            && fit["fits"].as_array().map_or(0, Vec::len) == 1
            && fit["fits"][0]["mpn"] == "SYN-C1"
            && fit["fits"][0]["warning"].is_null()
            && fit["rejected"] == json!([]),
        || format!("0.3 mm²: {fit}"),
    )?;
    want(
        gold["fits"][0]["mpn"] == "SYN-C1"
            && gold["fits"][0]["warning"] == "mixed plating: Sn contact against a Au mate",
        || format!("against Au: {gold}"),
    )?;
    want(
        thin["fits"] == json!([])
            && thin["rejected"][0]["mpn"] == "SYN-C1"
            && thin["rejected"][0]["reason"]
                == "wire 0.1 mm² is below the contact's minimum 0.2 mm²",
        || format!("0.1 mm²: {thin}"),
    )?;
    pass(
        log,
        format!(
            "{}; {}; {}",
            fit["fits"][0]["mpn"], gold["fits"][0]["warning"], thin["rejected"][0]["reason"]
        ),
    );

    let after = contents(dir)?;
    for (name, (a, b)) in FILES.iter().zip(before.iter().zip(&after)) {
        want(a == b, || format!("{name} was changed"))?;
    }
    protocol_only(peer)?;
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
            "{} files unchanged; {} stdout lines for {requests} requests",
            FILES.len(),
            peer.seen
        ),
    );
    Ok(())
}
