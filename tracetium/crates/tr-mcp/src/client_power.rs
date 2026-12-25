//! The steps of `mcp_lib` (client_lib.rs) for the power analysis in the installed app. [`setup_step`]: the board made
//! there, through `power_get_setup` and `power_set_setup` – proposals first, one undo step, an unknown net refused, saved
//! beside the project, there again after reopening, the board file as it was. [`impedance_step`]: the sample with planes.

use std::path::Path;

use serde_json::{json, Value};

use crate::client::{want, Peer};

/// The setup file of `Main.PcbDoc`.
const SETUP: &str = "Main.TrPdn";

/// C1 feeds `VIN`, D1 leads on to `VOUT`, C2 draws from it. `dir`: the project folder, `board`: the board's file name.
pub(crate) fn setup_step(peer: &mut Peer, dir: &Path, board: &str) -> Result<String, String> {
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let board_before = read(board)?;
    let empty = peer.tool("power_get_setup", json!({}))?;
    let ground = |r: &Value| {
        let nets = r["proposals"].as_array().into_iter().flatten();
        nets.filter(|p| p["net"] == "GND" && p["role"] == "ground")
            .count()
            == 1
    };
    want(empty["rails"] == json!([]) && ground(&empty), || {
        format!("a board without a setup: {empty}")
    })?;
    let rail = |net: &str, role: &str| json!({"net": net, "role": role});
    peer.refused(
        "power_set_setup",
        json!({"rails": [rail("VIN", "supply"), rail("NOPE", "supply")]}),
        "not_found",
    )?;
    let made = peer.tool(
        "power_set_setup",
        json!({"rails": [rail("VIN", "supply"), rail("VOUT", "supply"), rail("GND", "ground")],
            "devices": [
                {"designator": "C1", "kind": "source", "pos": {"net": "VIN"}, "neg": {"net": "GND"},
                    "voltage_v": 5, "output_resistance_ohm": 0},
                {"designator": "D1", "kind": "series", "a": {"net": "VIN"}, "b": {"net": "VOUT"},
                    "resistance_ohm": 0.1, "drop_v": 0.3},
                {"designator": "C2", "kind": "load", "pos": {"net": "VOUT"}, "neg": {"net": "GND"},
                    "current_a": 0.35}],
            "limits": {"max_drop_percent": "confirm"}, "copper": {"plating_um": 25}}),
    )?;
    want(
        made["complete"] == true
            && made["setup_document"] == SETUP
            && made["rails"][1]["voltage_v"] == 4.7
            && made["limits"]["max_drop_percent"]["state"] == "set",
        || format!("the setup: {made}"),
    )?;
    peer.tool("undo", json!({"document": SETUP}))?;
    let undone = peer.tool("power_get_setup", json!({}))?;
    peer.tool("redo", json!({"document": SETUP}))?;
    let saved = peer.tool("save", json!({"document": SETUP}))?;
    want(
        undone["rails"] == json!([]) && saved["saved"] == json!([SETUP]) && read(SETUP).is_ok(),
        || format!("undo {undone}, save {saved}"),
    )?;
    peer.tool("open_project", json!({"path": dir.display().to_string()}))?;
    let again = peer.tool("power_get_setup", json!({}))?;
    want(
        ["rails", "devices", "limits"]
            .iter()
            .all(|k| again[k] == made[k])
            && again["unsaved"] == false
            && read(board)? == board_before,
        || format!("after reopening {again}, before {made}"),
    )?;
    Ok(format!("3 nets, 3 devices in {SETUP}, {board} as it was"))
}

/// |Z| at `f` Hz of C1 (10 µF, 5 mΩ, 1 nH) beside C2 to C4 (100 nF, 20 mΩ, 0.5 nH), worked out here: this far down the
/// few nanohenries of planes and vias are nothing.
fn in_parallel(f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f;
    let (mut g, mut b) = (0.0, 0.0);
    for (n, c, r, l) in [(1.0, 10e-6, 0.005, 1e-9), (3.0, 100e-9, 0.02, 0.5e-9)] {
        let x: f64 = w * l - 1.0 / (w * c);
        g += n * r / (r * r + x * x);
        b += n * x / (r * r + x * x);
    }
    1.0 / g.hypot(b)
}

/// The impedance of P3V3 of the sample `PowerPlanes` in the folder `dir`, seen from U1.
pub(crate) fn impedance_step(peer: &mut Peer, dir: &Path) -> Result<String, String> {
    const DOC: &str = "PowerPlanes.TrPdn";
    let board = dir.join("PowerPlanes.PcbDoc");
    let read = || std::fs::read(&board).map_err(|e| format!("{}: {e}", board.display()));
    let before = read()?;
    let project = dir.join("PowerPlanes.PrjPcb").display().to_string();
    peer.tool("open_project", json!({"path": project}))?;
    peer.tool(
        "power_set_setup",
        json!({"rails": [{"net": "P3V3", "role": "supply"}, {"net": "GND", "role": "ground"}]}),
    )?;
    let set = |more: Value| {
        let mut args = more;
        args["rail"] = json!("P3V3");
        args
    };
    let rail = || json!({"rail": "P3V3"});
    peer.refused(
        "power_set_impedance",
        set(json!({"load": "U99"})),
        "not_found",
    )?;
    peer.tool("power_set_impedance", set(json!({"load": "U1"})))?;
    let open = peer.tool("power_run_impedance", rail())?;
    let missing = open["missing"].to_string();
    want(
        open["result"].is_null() && missing.contains("ESR") && missing.contains("Loss tangent"),
        || format!("a run without ESR, ESL and loss tangent: {open}"),
    )?;
    // up to 5 MHz one capacitor more is enough
    let values = json!({"loss_tangent": 0.02, "f_max_hz": 5_000_000, "f_min_hz": 10_000,
        "target": {"supply_v": 3.3, "ripple_percent": 5, "step_a": 0.05},
        "capacitors": [{"designators": ["C1"], "esr_ohm": 0.005, "esl_nh": 1},
            {"designators": ["C2", "C3", "C4"], "esr_ohm": 0.02, "esl_nh": 0.5}]});
    peer.tool("power_set_impedance", set(values))?;
    let done = peer.tool(
        "power_run_impedance",
        json!({"rail": "P3V3", "at_hz": [10_000]}),
    )?;
    let ohm = done["result"]["at"][0]["ohm"].as_f64().unwrap_or(0.0);
    let hand = in_parallel(1e4);
    want((ohm / hand - 1.0).abs() < 0.005, || {
        format!("{ohm} Ohm at 10 kHz, by hand {hand}: {done}")
    })?;
    // a target just below what the rail has now
    let highest = done["result"]["highest"]["ohm"].as_f64().unwrap_or(0.0);
    let changed = peer.tool(
        "power_set_impedance",
        set(json!({"target": {"step_a": 0.165 / (highest * 0.995)}})),
    )?;
    let proposed = peer.tool("power_propose_capacitors", rail())?;
    let p = &proposed["proposal"];
    want(
        changed["result"]["outdated"] == false
            && p["target_met"] == true
            && p["add"][0]["place"] == "C5"
            && p["outdated"] == false,
        || format!("the proposal: {proposed}"),
    )?;
    let other = peer.tool("power_set_impedance", set(json!({"loss_tangent": 0.03})))?;
    want(
        other["result"]["outdated"] == true && other["proposal"]["outdated"] == true,
        || format!("after another loss tangent: {other}"),
    )?;
    peer.tool("undo", json!({"document": DOC}))?;
    peer.tool("save", json!({"document": DOC}))?;
    want(read()? == before && dir.join(DOC).is_file(), || {
        format!("{} was changed or {DOC} is not there", board.display())
    })?;
    Ok(format!(
        "{ohm} Ohm at 10 kHz, by hand {hand:.5}; proposal: {}",
        p["verdict"]
    ))
}
