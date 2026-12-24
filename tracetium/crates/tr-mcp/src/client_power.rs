//! The step of `mcp_lib` (client_lib.rs) that sets up the power analysis of the board made there through
//! `power_get_setup` and `power_set_setup` in the installed app: proposals first, one undo step, an unknown net
//! refused, saved beside the project, there again after reopening, the board file as it was.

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
