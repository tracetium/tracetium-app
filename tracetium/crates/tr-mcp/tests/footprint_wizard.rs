//! Q-300 step 3 (R14 §8.1-2): the tool footprint_wizard = Tools › IPC Compliant Footprint Wizard… › Finish. Chip 0805,
//! SOIC-8, SOT-23 and QFN-16 go into the project's PcbLib and list_footprints returns them (also after reopening);
//! the pads equal those of the window's Finish with the same input (bit-identical as read back); a project without
//! footprint library gets `<project>.PcbLib`; wrong input, an existing name, a library outside the project folder and
//! a KiCad project are refused and nothing is written.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_ui::fpwizard::{Family, FpWizard};
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(prj: &Path) -> Client {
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
        let mut s = r["structuredContent"].clone();
        s["text"] = r["content"][0]["text"].clone();
        s
    }
    fn err(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert_eq!(r["isError"], true, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn footprints(&mut self, library: &str) -> Vec<String> {
        let r = self.ok("list_footprints", json!({"library": library}));
        r["footprints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_string())
            .collect()
    }
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-mcp-fpwizard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sample(tag: &str) -> PathBuf {
    tr_io_refeda::sample::write_sample_project(&dir(tag)).unwrap()
}

/// The pads of footprint `name` in library `lib` with every stored field (positions and sizes in file units, the
/// rotation as bits).
fn pads(lib: &Path, name: &str) -> Vec<String> {
    let fps = tr_io_refeda::pcblib::read_pcblib(lib).unwrap();
    let f = fps
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{name} not in {}", lib.display()));
    let mut v: Vec<String> = f
        .board
        .pads()
        .iter()
        .map(|p| {
            format!(
                "{} {:?} {:?} {:?} {:?} {:?}",
                p.name,
                p.position,
                p.rotation.to_bits(),
                p.stack,
                p.solder_mask,
                p.paste_mask
            )
        })
        .collect();
    v.sort();
    v
}

/// The window's Finish (`add_generated_footprint`, what the Finish button calls) of the wizard `w` into the
/// Sample.PcbLib of a fresh sample project; the library path.
fn window_finish(tag: &str, w: &FpWizard) -> PathBuf {
    let prj = sample(tag);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let g = w.generate().unwrap();
    app.project
        .as_mut()
        .unwrap()
        .add_generated_footprint("Sample.PcbLib", &g)
        .unwrap();
    prj.parent().unwrap().join("Sample.PcbLib")
}

fn typed(f: Family, fields: &[(&str, &str, &str)]) -> FpWizard {
    let mut w = FpWizard::new("Sample.PcbLib");
    w.set_family(f);
    for (k, a, b) in fields {
        let d = w.dims.iter_mut().find(|d| d.key == *k).unwrap();
        d.min = a.to_string();
        d.max = b.to_string();
    }
    w
}

#[test]
fn four_families_go_into_the_project_library_as_the_window_makes_them() {
    let prj = sample("four");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut c = Client::open(&prj);
    // Chip 0805 resistor; the T range has more than 3 decimals – the window would get them as typed
    let chip = c.ok(
        "footprint_wizard",
        json!({"family": "chip", "dimensions": {"L": {"min": 1.85, "max": 2.15}, "W": {"min": 1.1, "max": 1.4},
            "T": {"min": 0.2625, "max": 0.7375}, "H": {"min": 0.4, "max": 0.6}}}),
    );
    assert_eq!(chip["name"], "RESC2013X60N");
    assert_eq!(chip["library"], "Sample.PcbLib");
    assert_eq!(chip["created_library"], false);
    assert_eq!(chip["pads"], 2);
    assert_eq!(
        chip["dimensions"]["T"],
        json!({"min": "0.2625", "max": "0.7375"})
    );
    let text = chip["text"].as_str().unwrap();
    assert!(
        text.starts_with("Added RESC2013X60N to ") && text.contains("no undo step"),
        "{text}"
    );
    let soic = c.ok(
        "footprint_wizard",
        json!({"family": "soic", "pins": 8, "pitch": 1.27}),
    );
    assert_eq!(
        (soic["name"].as_str(), soic["pads"].as_u64()),
        (Some("SOIC127P600X175-8N"), Some(8))
    );
    // the density letter reaches the maths (equality with the window per density: tr-ui tests/app/wizard_spec.rs)
    let most = c.ok(
        "footprint_wizard",
        json!({"family": "soic", "density": "M"}),
    );
    assert_eq!(
        (most["name"].as_str(), most["density"].as_str()),
        (Some("SOIC127P600X175-8M"), Some("M"))
    );
    let sot = c.ok(
        "footprint_wizard",
        json!({"family": "sot23", "name": "SOT23_L"}),
    );
    assert_eq!(
        (sot["name"].as_str(), sot["pads"].as_u64()),
        (Some("SOT23_L"), Some(3))
    );
    let qfn = c.ok(
        "footprint_wizard",
        json!({"family": "qfn", "pins": 16, "pitch": 0.5, "exposed_pad": {"x": 1.65, "y": 1.65}}),
    );
    assert_eq!(qfn["pads"], 17);
    let qfn_name = qfn["name"].as_str().unwrap().to_string();
    let names = c.footprints("Sample.PcbLib");
    for n in [
        "R0603",
        "RESC2013X60N",
        "SOIC127P600X175-8N",
        "SOIC127P600X175-8M",
        "SOT23_L",
        &qfn_name,
    ] {
        assert!(names.iter().any(|x| x == n), "{n} not in {names:?}");
    }
    // the window's Finish with the same fields typed: the same pads, bit for bit as stored
    let mut w = typed(
        Family::Chip,
        &[
            ("L", "1.85", "2.15"),
            ("W", "1.1", "1.4"),
            ("T", "0.2625", "0.7375"),
            ("H", "0.4", "0.6"),
        ],
    );
    assert_eq!(
        pads(&lib, "RESC2013X60N"),
        pads(&window_finish("w-chip", &w), "RESC2013X60N")
    );
    w = typed(Family::Soic, &[]);
    assert_eq!(
        pads(&lib, "SOIC127P600X175-8N"),
        pads(&window_finish("w-soic", &w), "SOIC127P600X175-8N")
    );
    w = typed(Family::Sot23, &[]);
    w.name = "SOT23_L".into();
    assert_eq!(
        pads(&lib, "SOT23_L"),
        pads(&window_finish("w-sot", &w), "SOT23_L")
    );
    w = typed(Family::Qfn, &[]);
    w.ep = ("1.65".into(), "1.65".into());
    assert_eq!(
        pads(&lib, &qfn_name),
        pads(&window_finish("w-qfn", &w), &qfn_name)
    );
    // the window shows what the assistant did: Messages line of Finish; the library re-reads the same after reopen
    assert!(c
        .app
        .messages
        .iter()
        .any(|m| m.starts_with("Added SOIC127P600X175-8N to ")));
    let before = pads(&lib, &qfn_name);
    let mut c = Client::open(&prj);
    assert_eq!(c.footprints("Sample.PcbLib").len(), names.len());
    assert_eq!(pads(&lib, &qfn_name), before);
}

#[test]
fn a_project_without_footprint_library_gets_one() {
    let d = dir("nolib");
    let prj = d.join("Board.PrjPcb");
    std::fs::write(&prj, "[Design]\r\nVersion=1.0\r\n").unwrap();
    let mut c = Client::open(&prj);
    assert!(c.ok("list_footprints", json!({}))["libraries"]
        .as_array()
        .unwrap()
        .is_empty());
    let r = c.ok("footprint_wizard", json!({"family": "chip"}));
    assert_eq!(r["library"], "Board.PcbLib");
    assert_eq!(r["created_library"], true);
    let text = r["text"].as_str().unwrap();
    assert!(
        text.contains(
            "the project had no footprint library: created it and added it to the project"
        ),
        "{text}"
    );
    assert!(d.join("Board.PcbLib").is_file());
    let status = c.ok("get_status", json!({}));
    assert!(
        status["documents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["document"] == "Board.PcbLib"),
        "{status}"
    );
    assert_eq!(c.footprints("Board.PcbLib"), ["RESC1608X55N"]);
    // the second call writes into the library the first one made
    let r = c.ok("footprint_wizard", json!({"family": "melf"}));
    assert_eq!(
        (r["library"].as_str(), r["created_library"].as_bool()),
        (Some("Board.PcbLib"), Some(false))
    );
    // after reopening the project the library is its document
    let mut c = Client::open(&prj);
    assert_eq!(c.footprints("Board.PcbLib").len(), 2);
}

#[test]
fn two_libraries_the_answer_names_the_one_used() {
    let prj = sample("two");
    let pdir = prj.parent().unwrap().to_path_buf();
    std::fs::copy(pdir.join("Sample0805.PcbLib"), pdir.join("Second.PcbLib")).unwrap();
    let mut c = Client::open(&prj);
    c.ok("add_existing_document", json!({"path": "Second.PcbLib"}));
    let r = c.ok("footprint_wizard", json!({"family": "qfp"}));
    assert_eq!(r["library"], "Sample.PcbLib");
    assert!(
        r["warnings"][0]
            .as_str()
            .unwrap()
            .contains("the project has 2 PcbLib documents, used Sample.PcbLib"),
        "{r}"
    );
    let r = c.ok(
        "footprint_wizard",
        json!({"family": "qfp", "library": "second.pcblib"}),
    );
    assert_eq!(r["library"], "Second.PcbLib");
    assert_eq!(r["warnings"], json!([]));
}

#[test]
fn refusals_write_nothing() {
    let prj = sample("refuse");
    let pdir = prj.parent().unwrap().to_path_buf();
    let lib = pdir.join("Sample.PcbLib");
    let bytes = std::fs::read(&lib).unwrap();
    let mut c = Client::open(&prj);
    // a family the wizard has not: the schema names the families (protocol error, nothing runs)
    let line = json!({"jsonrpc": "2.0", "id": 99, "method": "tools/call",
        "params": {"name": "footprint_wizard", "arguments": {"family": "sot223"}}});
    let resp: Value =
        serde_json::from_str(&c.server.handle(&mut c.app, &line.to_string()).unwrap()).unwrap();
    let m = resp["error"]["message"].as_str().unwrap_or_default();
    assert!(
        m.contains("family must be one of") && m.contains("\"sot23\""),
        "{resp}"
    );
    let e = c.err("footprint_wizard", json!({"family": "soic", "pins": 7}));
    assert_eq!(
        (e["code"].as_str(), e["message"].as_str()),
        (
            Some("invalid"),
            Some("Pins: a dual-row package needs an even pin count")
        )
    );
    let e = c.err(
        "footprint_wizard",
        json!({"family": "chip", "dimensions": {"L": {"min": 1.7, "max": 1.5}}}),
    );
    assert_eq!(e["message"], "Body length L: min is larger than max");
    let e = c.err(
        "footprint_wizard",
        json!({"family": "soic", "dimensions": {"W": {"min": 1.0}}}),
    );
    assert_eq!(
        e["message"],
        "Dimension \"W\": SOIC / SOP has E, L, b, D, E1, H, A1"
    );
    let e = c.err("footprint_wizard", json!({"family": "chip", "pins": 2}));
    assert_eq!(e["message"], "Pins: Chip has no pin count");
    // a name the library already has
    let e = c.err(
        "footprint_wizard",
        json!({"family": "chip", "name": "R0603"}),
    );
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("already has a footprint R0603"),
        "{e}"
    );
    // a library not of the project
    let e = c.err(
        "footprint_wizard",
        json!({"family": "chip", "library": "Nope.PcbLib"}),
    );
    assert_eq!(e["code"], "unknown_document");
    assert_eq!(
        std::fs::read(&lib).unwrap(),
        bytes,
        "Sample.PcbLib unchanged"
    );
    // a library outside the project folder: read-only for tools
    let other = dir("refuse-outside");
    tr_io_refeda::sample::write_sample_project(&other).unwrap();
    let outside = other.join("Sample0805.PcbLib");
    let outside_bytes = std::fs::read(&outside).unwrap();
    c.ok(
        "add_existing_document",
        json!({"path": outside.display().to_string()}),
    );
    let e = c.err(
        "footprint_wizard",
        json!({"family": "chip", "library": "Sample0805.PcbLib"}),
    );
    assert_eq!(e["code"], "outside_project", "{e}");
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("library can name another"),
        "{e}"
    );
    assert_eq!(std::fs::read(&outside).unwrap(), outside_bytes);
    // waiting for the user: refused before anything is computed
    c.app.open_add_existing();
    let e = c.err("footprint_wizard", json!({"family": "chip"}));
    assert_eq!(e["code"], "busy");
    c.app.add_existing = None;
    assert_eq!(std::fs::read(&lib).unwrap(), bytes);
}

#[test]
fn a_kicad_project_gets_no_pcblib() {
    let d = dir("kicad");
    let board = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/board7/board.kicad_pcb");
    let text = std::fs::read_to_string(board)
        .unwrap()
        .replace("\r\n", "\n");
    std::fs::write(d.join("demo.kicad_pcb"), text).unwrap();
    std::fs::write(
        d.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut c = Client::open(&d.join("demo.kicad_pro"));
    let e = c.err("footprint_wizard", json!({"family": "chip"}));
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains("has no PcbLib"),
        "{e}"
    );
    assert!(!d.join("demo.PcbLib").exists());
}

#[test]
fn the_tool_is_listed_and_changes_documents() {
    let t = tr_mcp::tools::all()
        .into_iter()
        .find(|t| t.name == "footprint_wizard")
        .expect("footprint_wizard in tools/list");
    assert!(t.edits && !t.read_only);
    assert_eq!(t.input["required"], json!(["family"]));
}

/// tracetium#70-r1-1: a whole pin count written as 12.0 or 1.4e1 is that count, not the family's default 8; a
/// fraction, 0 or a count past 1000 is refused and nothing is written.
#[test]
fn whole_number_pin_counts_are_kept_and_other_counts_refused() {
    let prj = sample("pincount");
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut c = Client::open(&prj);
    for (id, name, pins, want) in [(901, "TWELVE", "12.0", 12), (902, "FOURTEEN", "1.4e1", 14)] {
        // raw JSON text: the count reaches the server as written
        let line = format!(
            r#"{{"jsonrpc": "2.0", "id": {id}, "method": "tools/call", "params": {{"name": "footprint_wizard",
            "arguments": {{"family": "soic", "pins": {pins}, "name": "{name}"}}}}}}"#
        );
        let resp: Value =
            serde_json::from_str(&c.server.handle(&mut c.app, &line).unwrap()).unwrap();
        assert_eq!(resp["result"]["isError"], false, "{resp}");
        assert_eq!(resp["result"]["structuredContent"]["pads"], want, "{resp}");
        assert_eq!(pads(&lib, name).len(), want as usize, "{name}");
    }
    let bytes = std::fs::read(&lib).unwrap();
    // the tool table's schema (integer, 1 to 1000) refuses these before the tool runs; the tool itself refuses
    // them too (library.rs unit test pin_counts)
    for (pins, said) in [
        ("12.5", "pins must be an integer"),
        ("0", "pins must be at least 1"),
        ("-4", "pins must be at least 1"),
        ("1001", "pins must be at most 1000"),
    ] {
        let line = format!(
            r#"{{"jsonrpc": "2.0", "id": 903, "method": "tools/call", "params": {{"name": "footprint_wizard",
            "arguments": {{"family": "soic", "pins": {pins}, "name": "BAD"}}}}}}"#
        );
        let resp: Value =
            serde_json::from_str(&c.server.handle(&mut c.app, &line).unwrap()).unwrap();
        let m = resp["error"]["message"].as_str().unwrap_or_default();
        assert!(m.contains(said), "{pins}: {resp}");
    }
    assert_eq!(std::fs::read(&lib).unwrap(), bytes, "nothing written");
}
