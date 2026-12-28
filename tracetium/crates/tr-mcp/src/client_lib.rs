//! The installed-app proof of `footprint_wizard` and `create_symbol` (`tracetium --ui-script mcp_lib <report> <sample
//! project>`, Q-302 step 4, Q-330 = Q-300 step 4): a project made through tools has no library at all;
//! `footprint_wizard` makes its footprint library with Chip 0805, SOIC-8, SOT-23 and QFN-16, `create_symbol` makes
//! its schematic library with two new parts whose footprint links name the Chip 0805 footprint, the parts go on a
//! sheet, through `update_pcb` onto the board, are routed with a rule check of 0 violations, saved, and after the
//! project is opened again both libraries list what was made and the board is in sync with the sheet. Q-301 step 8:
//! `import_library_items` adds a `.kicad_mod` footprint and a `.kicad_sym` symbol (files outside the project folder)
//! to the same two libraries; they are listed, and still there after reopening. Also here: the `mcp_m1` step that refuses the wizard while the project's
//! only footprint library lies outside the project folder ([`m1_wizard_outside`]) and the one that fills a title block
//! ([`m1_title_block`]).
//! Kept out of client.rs (G23: client.rs stays under its size ceiling).

use crate::client::{pt, want, xy, Peer};
use crate::client_pict::{drawn_near, picture};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The steps of `mcp_lib`, in order (the report's `steps_total`).
pub const LIB_STEPS: [&str; 13] = [
    "initialize, tools/list: footprint_wizard, create_symbol and import_library_items are listed",
    "create_project Lib (no schematic or footprint library) in an --mcp-root folder, add_document schematic + pcb saved, list_footprints: none",
    "footprint_wizard Chip 0805: a new Lib.PcbLib, created and added to the project; SOIC-8, SOT-23, QFN-16 into it; list_footprints shows the four with their pads",
    "create_symbol CAP: a new Lib.SchLib, created and added to the project, footprint = the Chip 0805 footprint",
    "create_symbol LED into the same library: list_library_parts shows both at once",
    "import_library_items: C_0603_v7.kicad_mod (outside the project) into Lib.PcbLib with its 2 pads, TWO_PIN of a .kicad_sym into Lib.SchLib linked to that footprint; both listed",
    "sheet: place_part C?, D?, C?, two wires, net labels VIN / VOUT, GND power ports, annotate quiet, validate 0 errors",
    "update_pcb: the three parts arrive on the board with the Chip 0805 footprint",
    "board: set_board_shape 30 x 20 mm, move_component, route_track VIN / VOUT on the top layer and GND over the bottom layer with two vias, run_drc 0 violations",
    "save; open_project again: the five footprints in Lib.PcbLib, the three parts in Lib.SchLib, the board as saved, update_pcb finds no differences",
    "power_get_setup: proposals and no rails; power_set_setup: an unknown net refused, then a source, a series part and a load in one undo step, saved as Main.TrPdn, there again after open_project, the board file unchanged",
    "PowerPlanes of the sample folder: power_set_impedance, power_run_impedance names the missing ESR, ESL and loss tangent, with them it answers the numbers worked out by hand, power_propose_capacitors fills a free place, a changed value makes the result outdated; saved as PowerPlanes.TrPdn, the board file unchanged",
    "stdout carried protocol lines only; the window stays when stdin closes",
];

const SCH: &str = "Main.SchDoc";
const PCB: &str = "Main.PcbDoc";
const LIB: &str = "Lib.SchLib";
const FPLIB: &str = "Lib.PcbLib";
/// The footprints `footprint_wizard` makes (the window's IPC-7351B names; Q-300 tests/footprint_wizard.rs) and their
/// pad counts: Chip 0805 capacitor, SOIC-8, SOT-23, QFN-16 with an exposed pad.
pub(crate) const WIZARD: [(&str, u64); 4] = [
    ("CAPC2013X60N", 2),
    ("SOIC127P600X175-8N", 8),
    ("SOT23_3N", 3),
    ("QFN16_EP", 17),
];
const CHIP: &str = WIZARD[0].0;
/// The comment `create_symbol` gives CAP; it comes with the placed parts C1 and C2; LED is made without one
/// and shows its name when placed.
const CAP_COMMENT: &str = "100n";
/// The footprint file `import_library_items` reads (the hand-written fixture of tr-io-kicad, built into the binary and
/// written outside the project folder at run time) and the symbol file that names it.
const IMPORT_FP: &str = "C_0603_v7";
const IMPORT_FP_FILE: &str =
    include_str!("../../tr-io-kicad/tests/fixtures/libfp/C_0603_v7.kicad_mod");
const IMPORT_SYM_FILE: &str = r#"(kicad_symbol_lib (version 20241209) (generator "hand")
  (symbol "TWO_PIN" (property "Reference" "J") (property "Value" "TWO_PIN") (property "Footprint" "lib:C_0603_v7")
    (symbol "TWO_PIN_0_1" (rectangle (start -2.54 1.27) (end 2.54 -1.27) (stroke (width 0.254) (type default)) (fill (type background))))
    (symbol "TWO_PIN_1_1"
      (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))
      (pin passive line (at 5.08 0 180) (length 2.54) (name "B") (number "2")))))
"#;

/// Run `mcp_lib`: the work folders go beside `sample`.
pub(crate) fn lib(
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
    let work = sample_dir.join("McpWork");
    let config = sample_dir.join("McpConfig");
    for d in [&work, &config] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let mut peer = Peer::start_with(
        exe,
        &config,
        &report.with_extension("stderr.txt"),
        Some(&sample_dir.join("McpDocuments")),
        &[&work],
    )?;
    let import = sample_dir.join("McpImport");
    std::fs::create_dir_all(&import).map_err(|e| format!("{}: {e}", import.display()))?;
    let r = lib_steps(&mut peer, &sample_dir, &work, &import, log, extra);
    // whatever happened: the server process must not outlive the test
    let _ = peer.child.kill();
    let _ = peer.child.wait();
    r
}

/// A part placed on the sheet: its two pin points (pin 1, pin 2), mil.
fn two_pins(r: &Value) -> Result<[(f64, f64); 2], String> {
    let pin = |n: &str| {
        r["object"]["pins"]
            .as_array()
            .and_then(|a| a.iter().find(|p| p["number"] == n))
            .map(|p| xy(&p["at"]))
            .ok_or_else(|| format!("no pin {n} in {r}"))
    };
    Ok([pin("1")?, pin("2")?])
}

/// A two-pad part on the board: (designator, footprint, [(pad position mm, net); pad 1, pad 2]).
type Placed = (String, String, [((f64, f64), String); 2]);

fn board_parts(peer: &mut Peer) -> Result<Vec<Placed>, String> {
    let comps = peer.tool(
        "get_board",
        json!({"document": PCB, "part": "components", "limit": 100}),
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
        out.push((
            c["designator"].as_str().unwrap_or_default().to_string(),
            c["footprint"].as_str().unwrap_or_default().to_string(),
            [pad("1")?, pad("2")?],
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// A two-pin part for `create_symbol`: pin 1 on the left, pin 2 on the right, the Chip 0805 footprint.
fn two_pin_symbol(
    name: &str,
    prefix: &str,
    comment: &str,
    description: &str,
    pins: [&str; 2],
) -> Value {
    json!({"name": name, "prefix": prefix, "comment": comment, "description": description, "footprint": CHIP,
        "pins": [{"number": "1", "name": pins[0], "type": "passive", "side": "left"},
            {"number": "2", "name": pins[1], "type": "passive", "side": "right"}]})
}

#[allow(clippy::too_many_lines)]
fn lib_steps(
    peer: &mut Peer,
    sample_dir: &Path,
    work: &Path,
    import: &Path,
    log: &mut Vec<(String, bool, String)>,
    extra: &mut Value,
) -> Result<(), String> {
    let pass = |log: &mut Vec<(String, bool, String)>, detail: String| {
        let path = LIB_STEPS[log.len()];
        log.push((path.to_string(), true, detail));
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
    let tools = v["result"]["tools"].as_array().cloned().unwrap_or_default();
    for name in ["footprint_wizard", "create_symbol", "import_library_items"] {
        want(tools.iter().any(|t| t["name"] == name), || {
            format!("{name} is not among the {} tools", tools.len())
        })?;
    }
    pass(log, format!("{} tools", tools.len()));

    // 2 a new project without any library
    let p = peer.tool(
        "create_project",
        json!({"location": work.display().to_string(), "name": "Lib"}),
    )?;
    let dir = work.join("Lib");
    want(dir.join("Lib.PrjPcb").is_file(), || {
        format!("no project file in {}: {p}", dir.display())
    })?;
    for (kind, file) in [("schematic", SCH), ("pcb", PCB)] {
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
    let status = peer.tool("get_status", json!({}))?;
    let libs = status["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| {
            d["document"].as_str().is_some_and(|n| {
                let n = n.to_ascii_lowercase();
                n.ends_with(".schlib") || n.ends_with(".pcblib")
            })
        })
        .count();
    let none = peer.tool("list_footprints", json!({}))?;
    want(
        libs == 0
            && !dir.join(LIB).exists()
            && !dir.join(FPLIB).exists()
            && none["total"] == 0
            && none["libraries"] == json!([]),
        || format!("the new project already has a library: {status}; list_footprints {none}"),
    )?;
    pass(
        log,
        "Lib.PrjPcb with Main.SchDoc and Main.PcbDoc, no library, list_footprints: 0".into(),
    );

    // 3 the footprint wizard: the first footprint makes the project's footprint library, the others go into it
    let calls = [
        json!({"family": "chip", "kind": "capacitor", "dimensions": {"L": {"min": 1.85, "max": 2.15},
            "W": {"min": 1.1, "max": 1.4}, "T": {"min": 0.25, "max": 0.75}, "H": {"min": 0.4, "max": 0.6}}}),
        json!({"family": "soic", "pins": 8, "pitch": 1.27}),
        json!({"family": "sot23", "name": WIZARD[2].0}),
        json!({"family": "qfn", "pins": 16, "pitch": 0.5, "exposed_pad": {"x": 1.65, "y": 1.65}, "name": WIZARD[3].0}),
    ];
    for (i, (args, (name, pads))) in calls.into_iter().zip(WIZARD).enumerate() {
        let r = peer.tool("footprint_wizard", args)?;
        want(
            r["name"] == name
                && r["pads"] == pads
                && r["library"] == FPLIB
                && r["created_library"] == (i == 0)
                && r["warnings"] == json!([]),
            || format!("footprint_wizard {name}: {r}"),
        )?;
    }
    let in_project = std::fs::read_to_string(dir.join("Lib.PrjPcb")).unwrap_or_default();
    let fps = peer.tool("list_footprints", json!({}))?;
    let mut listed: Vec<(String, u64)> = fps["footprints"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            (
                f["name"].as_str().unwrap_or_default().to_string(),
                f["pads"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    listed.sort();
    let mut wanted: Vec<(String, u64)> = WIZARD.iter().map(|(n, p)| (n.to_string(), *p)).collect();
    wanted.sort();
    want(
        fps["libraries"] == json!([FPLIB])
            && listed == wanted
            && dir.join(FPLIB).is_file()
            && in_project.contains("DocumentPath=Lib.PcbLib"),
        || format!("list_footprints after the wizard: {fps}"),
    )?;
    pass(
        log,
        format!("{FPLIB} created and in the project: {listed:?}"),
    );

    // 4 the first part makes the library
    let cap = peer.tool(
        "create_symbol",
        two_pin_symbol("CAP", "C", CAP_COMMENT, "Capacitor", ["1", "2"]),
    )?;
    let in_project = std::fs::read_to_string(dir.join("Lib.PrjPcb")).unwrap_or_default();
    want(
        cap["library"] == LIB
            && cap["created_library"] == true
            && cap["part"] == "CAP"
            && cap["designator"] == "C?"
            && cap["footprint"] == CHIP
            && cap["warnings"] == json!([])
            && cap["pins"].as_array().map(Vec::len) == Some(2)
            && dir.join(LIB).is_file()
            && in_project.contains("DocumentPath=Lib.SchLib"),
        || format!("create_symbol CAP: {cap}"),
    )?;
    pass(
        log,
        format!(
            "{} in {}, pins {}",
            cap["part"], cap["library"], cap["pins"]
        ),
    );

    // 5 a second part into the same library: the placement tools see both at once
    let led = peer.tool(
        "create_symbol",
        two_pin_symbol("LED", "D", "", "Light emitting diode", ["A", "K"]),
    )?;
    let listed = peer.tool("list_library_parts", json!({"library": LIB}))?;
    let part = |name: &str| {
        listed["parts"]
            .as_array()
            .and_then(|a| a.iter().find(|p| p["name"] == name))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let (lcap, lled) = (part("CAP"), part("LED"));
    want(
        led["library"] == LIB
            && led["created_library"] == false
            && led["footprint"] == CHIP
            && lcap["pins"] == 2
            && lcap["designator"] == "C?"
            && lled["pins"] == 2
            && lled["designator"] == "D?"
            && lled["description"] == "Light emitting diode",
        || format!("create_symbol LED: {led}; list_library_parts {listed}"),
    )?;
    pass(log, format!("{} parts in {LIB}", listed["total"]));

    // 6 Q-301: a footprint file and a symbol file from outside the project folder into the same two libraries
    let fp_file = import.join(format!("{IMPORT_FP}.kicad_mod"));
    let sym_file = import.join("two.kicad_sym");
    for (f, text) in [(&fp_file, IMPORT_FP_FILE), (&sym_file, IMPORT_SYM_FILE)] {
        std::fs::write(f, text).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let fp = peer.tool(
        "import_library_items",
        json!({"path": fp_file.display().to_string(), "library": FPLIB}),
    )?;
    let sym = peer.tool(
        "import_library_items",
        json!({"path": sym_file.display().to_string(), "library": LIB}),
    )?;
    let fps = peer.tool("list_footprints", json!({"library": FPLIB}))?;
    let parts = peer.tool("list_library_parts", json!({"library": LIB}))?;
    let fp_pads = fps["footprints"]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["name"] == IMPORT_FP))
        .map(|f| f["pads"].clone());
    let two_pin = parts["parts"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["name"] == "TWO_PIN"))
        .map(|p| (p["pins"].clone(), p["designator"].clone()));
    want(
        fp["name"] == IMPORT_FP
            && fp["library"] == FPLIB
            && fp["created_library"] == false
            && fp["pads"] == 2
            && sym["library"] == LIB
            && sym["created_library"] == false
            && sym["parts"]
                == json!([{"name": "TWO_PIN", "designator": "J?", "pins": 2, "graphics": 1, "footprint": IMPORT_FP}])
            && fps["footprints"].as_array().map(Vec::len) == Some(WIZARD.len() + 1)
            && fp_pads == Some(json!(2))
            && two_pin == Some((json!(2), json!("J?")))
            && parts["total"] == 3,
        || {
            format!("import_library_items {fp}; {sym}; list_footprints {fps}; list_library_parts {parts}")
        },
    )?;
    pass(
        log,
        format!(
            "{IMPORT_FP} ({} pads) into {FPLIB}, TWO_PIN into {LIB} with footprint {IMPORT_FP}; {} parts listed",
            fp["pads"], parts["total"]
        ),
    );

    // 7 the sheet: C1 – D1 – C2 in one row, VIN between C1 and D1, VOUT between D1 and C2, GND at both ends
    let mut pins = Vec::new();
    for (i, name) in ["CAP", "LED", "CAP"].into_iter().enumerate() {
        let r = peer.tool(
            "place_part",
            json!({"document": SCH, "name": name, "at": pt(1000.0 + 2000.0 * i as f64, 2000.0)}),
        )?;
        let placed = r["object"]["comment"].as_str();
        let comment = placed == Some(if name == "CAP" { CAP_COMMENT } else { name });
        want(comment && r["undo"] == format!("Place Part {name}"), || {
            format!("place_part {name}: {r}")
        })?;
        pins.push(two_pins(&r)?);
    }
    for (a, b) in [(pins[0][1], pins[1][0]), (pins[1][1], pins[2][0])] {
        want(a.1 == b.1, || format!("pins not in one row: {pins:?}"))?;
        let w = peer.tool(
            "place_wire",
            json!({"document": SCH, "points": [pt(a.0, a.1), pt(b.0, b.1)]}),
        )?;
        want(w["undo"] == "Place Wire", || format!("{w}"))?;
    }
    for (at, name) in [(pins[0][1], "VIN"), (pins[1][1], "VOUT")] {
        let r = peer.tool(
            "place_net_label",
            json!({"document": SCH, "at": pt(at.0, at.1), "name": name}),
        )?;
        want(r["undo"] == "Place Net Label", || format!("{r}"))?;
    }
    for at in [pins[0][0], pins[2][1]] {
        let r = peer.tool(
            "place_power_port",
            json!({"document": SCH, "at": pt(at.0, at.1), "name": "GND", "style": "Power Ground", "orientation": 270}),
        )?;
        want(r["undo"] == "Place Power Port", || format!("{r}"))?;
    }
    let a = peer.tool("annotate", json!({"mode": "quiet"}))?;
    let parts = peer.tool("list_parts", json!({}))?;
    let mut des: Vec<String> = parts["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["designator"].as_str().map(str::to_string))
        .collect();
    des.sort();
    let v = peer.tool("validate", json!({}))?;
    let nets = peer.tool("list_nets", json!({}))?;
    let net = |name: &str| -> Vec<String> {
        let mut pins: Vec<String> = nets["nets"]
            .as_array()
            .and_then(|a| a.iter().find(|n| n["name"] == name))
            .and_then(|n| n["pins"].as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        pins.sort();
        pins
    };
    want(
        a["changed"] == 3
            && des == ["C1", "C2", "D1"]
            && v["errors"] == 0
            && net("VIN") == ["C1-2", "D1-1"]
            && net("VOUT") == ["C2-1", "D1-2"]
            && net("GND") == ["C1-1", "C2-2"],
        || format!("annotate {a}; parts {des:?}; validate {v}; nets {nets}"),
    )?;
    pass(
        log,
        format!(
            "{des:?}, nets VIN / VOUT / GND, validate {} errors",
            v["errors"]
        ),
    );

    // 8 the transfer: the footprint links of the new parts name the wizard's Chip 0805 of the project's library
    let dry = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let adds = dry["groups"]
        .as_array()
        .and_then(|a| a.iter().find(|g| g["group"] == "Add Components"))
        .map(|g| g["changes"].clone())
        .unwrap_or(Value::Null);
    want(adds == 3 && dry["failed_checks"] == 0, || {
        format!("update_pcb dry run: {dry}")
    })?;
    let eco = peer.tool("update_pcb", json!({}))?;
    let placed = board_parts(peer)?;
    want(
        eco["done"] == dry["differences"]
            && placed.len() == 3
            && placed.iter().all(|p| p.1 == CHIP),
        || format!("update_pcb: {eco}; board {placed:?}"),
    )?;
    pass(
        log,
        format!("{} changes, {} x {CHIP}", eco["done"], placed.len()),
    );

    // 9 the board: the three parts in a row, pad 2 to the right; VIN and VOUT on the top layer, GND from the two
    // outer pads over a via each and the bottom layer
    let shape = peer.tool(
        "set_board_shape",
        json!({"document": PCB, "points": [pt(0.0, 0.0), pt(30.0, 0.0), pt(30.0, 20.0), pt(0.0, 20.0)]}),
    )?;
    want(shape["undo"] == "Redefine Board Shape", || {
        format!("{shape}")
    })?;
    for (des, x) in [("C1", 6.0), ("D1", 15.0), ("C2", 24.0)] {
        let p = placed
            .iter()
            .find(|p| p.0 == des)
            .ok_or_else(|| format!("no {des} on the board: {placed:?}"))?;
        let mut args = json!({"document": PCB, "designator": des, "to": pt(x, 10.0)});
        if p.2[1].0 .0 < p.2[0].0 .0 {
            args["rotate_by"] = json!(180);
        }
        let mv = peer.tool("move_component", args)?;
        want(
            mv["undo"]
                .as_array()
                .is_some_and(|l| l.first() == Some(&json!("Move"))),
            || format!("{des}: {mv}"),
        )?;
    }
    let row = board_parts(peer)?;
    let pad = |des: &str, n: usize| {
        row.iter()
            .find(|p| p.0 == des)
            .map(|p| p.2[n].clone())
            .ok_or_else(|| format!("no {des} on the board: {row:?}"))
    };
    let (c1, d1, c2) = (
        [pad("C1", 0)?, pad("C1", 1)?],
        [pad("D1", 0)?, pad("D1", 1)?],
        [pad("C2", 0)?, pad("C2", 1)?],
    );
    want(
        [&c1, &d1, &c2]
            .iter()
            .all(|p| p[1].0 .0 > p[0].0 .0 && p.iter().all(|q| q.0 .1 > 0.0 && q.0 .1 < 20.0)),
        || format!("the parts are not in a row on the board: {row:?}"),
    )?;
    let (mut tracks, mut vias) = (0usize, 0usize);
    for (a, b, name) in [(&c1[1], &d1[0], "VIN"), (&d1[1], &c2[0], "VOUT")] {
        let r = peer.tool(
            "route_track",
            json!({"document": PCB, "layer": "Top Layer", "from": pt(a.0 .0, a.0 .1), "to": pt(b.0 .0, b.0 .1)}),
        )?;
        want(
            r["undo"] == "Interactive Routing"
                && r["net"] == name
                && a.1 == name
                && b.1 == name
                && r["tracks"].as_array().is_some_and(|t| !t.is_empty()),
            || format!("{name}: {r}"),
        )?;
        tracks += r["tracks"].as_array().map_or(0, Vec::len);
    }
    let mut gnd_vias = Vec::new();
    for (p, away) in [(&c1[0], -1.7), (&c2[1], 1.7)] {
        let r = peer.tool(
            "route_track",
            json!({"document": PCB, "layer": "Top Layer", "from": pt(p.0 .0, p.0 .1), "to": pt(p.0 .0 + away, p.0 .1), "via_at_end": true}),
        )?;
        want(
            r["net"] == "GND"
                && r["vias"].as_array().map(Vec::len) == Some(1)
                && r["continue_at"]["layer"] == "Bottom Layer",
            || format!("GND via: {r}"),
        )?;
        tracks += r["tracks"].as_array().map_or(0, Vec::len);
        vias += 1;
        gnd_vias.push(xy(&r["continue_at"]["at"]));
    }
    let (g1, g2) = (gnd_vias[0], gnd_vias[1]);
    let r = peer.tool(
        "route_track",
        json!({"document": PCB, "layer": "Bottom Layer", "from": pt(g1.0, g1.1), "to": pt(g2.0, g2.1)}),
    )?;
    want(
        r["net"] == "GND" && r["tracks"].as_array().is_some_and(|t| !t.is_empty()),
        || format!("GND over the bottom layer: {r}"),
    )?;
    tracks += r["tracks"].as_array().map_or(0, Vec::len);
    let drc = peer.tool("run_drc", json!({"document": PCB}))?;
    want(drc["violations"] == 0, || format!("run_drc: {drc}"))?;
    pass(
        log,
        format!("{tracks} track segments, {vias} vias, DRC 0 violations"),
    );

    // 10 saved; opened again: the library parts, the board and the sheet in sync
    let counts = peer.tool("get_board", json!({"document": PCB}))?["summary"]["counts"].clone();
    let saved = peer.tool("save", json!({}))?;
    want(saved["still_modified"] == json!([]), || format!("{saved}"))?;
    peer.tool("open_project", json!({"path": dir.display().to_string()}))?;
    let again = peer.tool("get_board", json!({"document": PCB}))?["summary"]["counts"].clone();
    let sync = peer.tool("update_pcb", json!({"dry_run": true}))?;
    let listed = peer.tool("list_library_parts", json!({"library": LIB}))?;
    let names: Vec<&str> = listed["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["name"].as_str())
        .collect();
    let fps = peer.tool("list_footprints", json!({"library": FPLIB}))?;
    let mut fp_names: Vec<&str> = fps["footprints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["name"].as_str())
        .collect();
    fp_names.sort_unstable();
    let mut fp_wanted: Vec<&str> = WIZARD.iter().map(|w| w.0).chain([IMPORT_FP]).collect();
    fp_wanted.sort_unstable();
    let drc = peer.tool("run_drc", json!({"document": PCB}))?;
    want(
        again == counts
            && fp_names == fp_wanted
            && again["components"] == 3
            && again["vias"] == vias
            && sync["differences"] == 0
            && names.contains(&"CAP")
            && names.contains(&"LED")
            && names.contains(&"TWO_PIN")
            && drc["violations"] == 0,
        || {
            format!(
                "after reopening: board {again} (saved {counts}); update_pcb {sync}; library {names:?}; footprints {fp_names:?}; DRC {drc}"
            )
        },
    )?;
    pass(
        log,
        format!("board {again}; update_pcb 0 differences; {FPLIB} {fp_names:?}; {LIB} {names:?}"),
    );

    // 11 the setup of the power analysis of this board
    let detail = crate::client_power::setup_step(peer, &dir, PCB)?;
    pass(log, detail);

    // 12 the impedance of a rail
    let planes = sample_dir.join("PowerPlanes");
    let detail = crate::client_power::impedance_step(peer, &planes)?;
    pass(log, detail);

    // 13 the protocol checks of every script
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
        format!("{} stdout lines for {requests} requests", peer.seen),
    );
    extra["requests"] = json!(requests);
    Ok(())
}

/// `mcp_m1`, after the Sample0805 step (Q-330): the M1 project's only footprint library is `Sample0805.PcbLib` beside
/// the sample, outside the project folder – `footprint_wizard` (Chip 0805) is refused with `outside_project`, the
/// library file is not touched, `list_footprints` still lists R0805 alone and `update_pcb` still finds the board in
/// sync (R1 = R0805, the other parts R0603 from the library file the parts name). The detail of the step.
pub(crate) fn m1_wizard_outside(peer: &mut Peer, lib0805: &Path) -> Result<String, String> {
    let before = std::fs::read(lib0805).map_err(|e| format!("{}: {e}", lib0805.display()))?;
    let v = peer.request(
        "tools/call",
        json!({"name": "footprint_wizard", "arguments": {"family": "chip", "kind": "capacitor"}}),
    )?;
    let r = &v["result"];
    let after = std::fs::read(lib0805).unwrap_or_default();
    let fps = peer.tool("list_footprints", json!({}))?;
    let sync = peer.tool("update_pcb", json!({"dry_run": true}))?;
    want(
        r["isError"] == true
            && r["structuredContent"]["code"] == "outside_project"
            && after == before
            && fps["footprints"]
                .as_array()
                .is_some_and(|a| a.len() == 1 && a[0]["name"] == "R0805")
            && sync["differences"] == 0,
        || format!("footprint_wizard {v}; list_footprints {fps}; update_pcb {sync}"),
    )?;
    Ok(format!(
        "footprint_wizard refused ({}): {}; Sample0805.PcbLib unchanged, list_footprints R0805 only, update_pcb 0 differences",
        r["structuredContent"]["code"],
        r["structuredContent"]["message"].as_str().unwrap_or_default()
    ))
}

/// `mcp_m1`, part of the sheet structure step (Q-403): `fill_title_block` on the A4 sheet `doc` puts the six texts into
/// its Standard title block – seen in the picture where the Title field was empty before –, a second call adds
/// nothing, one undo takes them back and the saved file is what it was. The detail of the step.
pub(crate) fn m1_title_block(peer: &mut Peer, doc: &str) -> Result<String, String> {
    // the Title field with empty sheet to its left: the picture's bottom-left pixel is the background of drawn_near
    let view = json!({"document": doc, "region": {"x1": 7300, "y1": 700, "x2": 8300, "y2": 1500}});
    // around the first letters of the Title value: below the caption, clear of the block's lines
    let title_px = |peer: &mut Peer| -> Result<usize, String> {
        let (img, d) = picture(&peer.call("get_image", view.clone())?)?;
        Ok(drawn_near(&img, &d, 7970.0, 790.0, 45.0))
    };
    let empty = title_px(peer)?;
    let filled = peer.tool("fill_title_block", json!({"document": doc}))?;
    let shown = title_px(peer)?;
    let again = peer.tool("fill_title_block", json!({"document": doc}))?;
    let undone = peer.tool("undo", json!({"document": doc}))?;
    let cleared = title_px(peer)?;
    peer.tool("save", json!({"document": doc}))?;
    want(
        filled["placed"] == 6
            && filled["undo"] == "Fill Title Block"
            && again["placed"] == 0
            && undone["undone"] == "Fill Title Block"
            && empty == 0
            && shown > 20
            && cleared == 0,
        || format!("{filled} / {again} / {undone}; Title field px {empty}, {shown}, {cleared}"),
    )?;
    Ok(format!(
        "title block filled with 6 texts (Title field {shown} px), again 0, undone"
    ))
}
