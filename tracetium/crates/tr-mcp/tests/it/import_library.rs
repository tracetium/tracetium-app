//! R14 phase 2 (Q-301 step 4): `import_library_items` – a `.kicad_mod` footprint file imported into a footprint
//! library of the project over MCP: list_footprints returns it with the file's pads, also after reopening; a project
//! without PcbLib gets `<project>.PcbLib`; a taken name, a newer format version, a library outside the project folder
//! and a file of another kind are refused and nothing is written.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/libfp")
        .join(name)
        .display()
        .to_string()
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
    /// (name, pads) of every footprint of `library`.
    fn footprints(&mut self, library: &str) -> Vec<(String, u64)> {
        let r = self.ok("list_footprints", json!({"library": library}));
        r["footprints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap().to_string(),
                    f["pads"].as_u64().unwrap_or(u64::MAX),
                )
            })
            .collect()
    }
}

#[test]
fn an_imported_footprint_is_listed_with_its_pads_and_still_there_after_reopening() {
    let prj = tr_io_refeda::sample::write_sample_project(&folder("ok")).unwrap();
    let mut c = Client::open(&prj);
    let r = c.ok(
        "import_library_items",
        json!({"path": fixture("SOIC-8_v9.kicad_mod"), "library": "Sample.PcbLib"}),
    );
    assert_eq!(
        (
            r["name"].as_str(),
            r["library"].as_str(),
            r["created_library"].as_bool(),
            r["pads"].as_u64()
        ),
        (
            Some("SOIC-8_v9"),
            Some("Sample.PcbLib"),
            Some(false),
            Some(8)
        ),
        "{r}"
    );
    let text = r["text"].as_str().unwrap();
    assert!(
        text.starts_with("Imported SOIC-8_v9 from SOIC-8_v9.kicad_mod into Sample.PcbLib – 8 pads"),
        "{text}"
    );
    assert!(
        r["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("texts not imported")),
        "{r}"
    );
    assert!(c
        .app
        .messages
        .iter()
        .any(|m| m.starts_with("Imported SOIC-8_v9")));
    // a through-hole footprint under another name, library left to the tool (the project's first PcbLib)
    let r = c.ok(
        "import_library_items",
        json!({"path": fixture("Conn_THT_v10.kicad_mod"), "name": "CONN2"}),
    );
    assert_eq!(r["name"], "CONN2", "{r}");
    let lib = r["library"].as_str().unwrap().to_string();
    let fps = c.footprints(&lib);
    assert!(
        fps.contains(&(
            r["name"].as_str().unwrap().to_string(),
            r["pads"].as_u64().unwrap()
        )),
        "{fps:?}"
    );
    let sample = c.footprints("Sample.PcbLib");
    assert!(sample.contains(&("SOIC-8_v9".to_string(), 8)), "{sample:?}");
    let mut again = Client::open(&prj);
    assert_eq!(again.footprints("Sample.PcbLib"), sample);
}

#[test]
fn a_project_without_pcblib_gets_one() {
    let d = folder("bare");
    let prj = d.join("Bare.PrjPcb");
    std::fs::write(&prj, "[Design]\r\nVersion=1.0\r\n").unwrap();
    let mut c = Client::open(&prj);
    let r = c.ok(
        "import_library_items",
        json!({"path": fixture("C_0603_v7.kicad_mod")}),
    );
    assert_eq!(
        (r["library"].as_str(), r["created_library"].as_bool()),
        (Some("Bare.PcbLib"), Some(true)),
        "{r}"
    );
    assert!(
        r["text"]
            .as_str()
            .unwrap()
            .contains("created Bare.PcbLib and added it to the project"),
        "{r}"
    );
    assert!(std::fs::read_to_string(&prj)
        .unwrap()
        .contains("DocumentPath=Bare.PcbLib"));
    let name = r["name"].as_str().unwrap().to_string();
    let mut again = Client::open(&prj);
    assert_eq!(
        again.footprints("Bare.PcbLib"),
        vec![(name, r["pads"].as_u64().unwrap())]
    );
}

#[test]
fn every_refusal_writes_nothing() {
    let prj = tr_io_refeda::sample::write_sample_project(&folder("refuse")).unwrap();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut c = Client::open(&prj);
    c.ok(
        "import_library_items",
        json!({"path": fixture("SOIC-8_v9.kicad_mod"), "library": "Sample.PcbLib"}),
    );
    let bytes = std::fs::read(&lib).unwrap();
    let unchanged = |what: &str| {
        assert!(
            std::fs::read(&lib).unwrap() == bytes,
            "{what}: Sample.PcbLib changed"
        );
    };

    // the name the library already has
    let e = c.err(
        "import_library_items",
        json!({"path": fixture("SOIC-8_v9.kicad_mod"), "library": "Sample.PcbLib"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("already has a footprint SOIC-8_v9"),
        "{e}"
    );
    unchanged("name taken");

    // a newer format version
    let newer = prj.parent().unwrap().join("Newer.kicad_mod");
    let text = std::fs::read_to_string(fixture("SOIC-8_v9.kicad_mod"))
        .unwrap()
        .replace("(version 20241229)", "(version 29991231)");
    std::fs::write(&newer, text).unwrap();
    let e = c.err(
        "import_library_items",
        json!({"path": "Newer.kicad_mod", "name": "NEWER"}),
    );
    assert_eq!(e["code"], "failed", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("newer than the newest"),
        "{e}"
    );
    unchanged("newer format");

    // a file of another kind
    for (path, why) in [
        ("notes.txt", "not a library file this tool imports"),
        ("  ", "the library file to import is missing"),
    ] {
        let e = c.err("import_library_items", json!({"path": path}));
        assert_eq!(e["code"], "invalid", "{e}");
        assert!(e["message"].as_str().unwrap().contains(why), "{path}: {e}");
    }
    // a missing symbol file (Q-301 step 7: .kicad_sym is imported into a SchLib) fails with the reader's reason
    let e = c.err("import_library_items", json!({"path": "part.kicad_sym"}));
    assert_eq!(e["code"], "failed", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains("cannot be read"),
        "{e}"
    );
    unchanged("wrong kind");

    // a library the project does not have
    let e = c.err(
        "import_library_items",
        json!({"path": fixture("C_0603_v7.kicad_mod"), "library": "Nope.PcbLib"}),
    );
    assert_eq!(e["code"], "unknown_document", "{e}");

    // a library outside the project folder: read only for tools
    let other = folder("refuse-outside");
    tr_io_refeda::sample::write_sample_project(&other).unwrap();
    let outside = other.join("Sample0805.PcbLib");
    let outside_bytes = std::fs::read(&outside).unwrap();
    c.ok(
        "add_existing_document",
        json!({"path": outside.display().to_string()}),
    );
    let e = c.err(
        "import_library_items",
        json!({"path": fixture("C_0603_v7.kicad_mod"), "library": "Sample0805.PcbLib"}),
    );
    assert_eq!(e["code"], "outside_project", "{e}");
    assert!(std::fs::read(&outside).unwrap() == outside_bytes);
    unchanged("outside");

    // no project open
    let mut none = Client {
        app: TracetiumApp::new(),
        server: Server::new(),
        id: 0,
    };
    let e = none.err(
        "import_library_items",
        json!({"path": fixture("C_0603_v7.kicad_mod")}),
    );
    assert_eq!(e["code"], "no_project", "{e}");
}

/// Q-301 step 7: a `.kicad_sym` symbol imported over MCP is listed by list_library_parts, placed by place_part with its
/// pins at the file's pin ends, passes validate and goes to the board through update_pcb with its footprint.
#[test]
fn an_imported_symbol_is_listed_placed_and_reaches_the_board() {
    let d = folder("sym");
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let src = d.join("two.kicad_sym");
    std::fs::write(
        &src,
        r#"(kicad_symbol_lib (version 20241209) (generator "hand")
  (symbol "TWO_PIN" (property "Reference" "J") (property "Value" "TWO_PIN") (property "Footprint" "lib:R0603")
    (symbol "TWO_PIN_0_1" (rectangle (start -2.54 1.27) (end 2.54 -1.27) (stroke (width 0.254) (type default)) (fill (type background))))
    (symbol "TWO_PIN_1_1"
      (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))
      (pin passive line (at 5.08 0 180) (length 2.54) (name "B") (number "2")))))
"#,
    )
    .unwrap();
    let mut c = Client::open(&prj);
    let r = c.ok(
        "import_library_items",
        json!({"path": src.display().to_string(), "library": "Sample.SchLib"}),
    );
    assert_eq!(r["library"], "Sample.SchLib", "{r}");
    assert_eq!(r["created_library"], false, "{r}");
    assert_eq!(
        r["parts"],
        json!([{"name": "TWO_PIN", "designator": "J?", "pins": 2, "graphics": 1, "footprint": "R0603"}]),
        "{r}"
    );
    assert!(
        r["text"]
            .as_str()
            .unwrap()
            .starts_with("Imported 1 part from two.kicad_sym into Sample.SchLib: TWO_PIN"),
        "{r}"
    );
    let listed = c.ok("list_library_parts", json!({}));
    assert!(
        listed["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "TWO_PIN" && p["pins"] == 2),
        "{listed}"
    );
    let placed = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "TWO_PIN", "at": {"x": 1500, "y": 700}, "designator": "J1"}),
    );
    let at: Vec<(f64, f64)> = placed["object"]["pins"]
        .as_array()
        .unwrap_or_else(|| panic!("{placed}"))
        .iter()
        .map(|p| (p["at"][0].as_f64().unwrap(), p["at"][1].as_f64().unwrap()))
        .collect();
    assert!(
        at.contains(&(1300.0, 700.0)) && at.contains(&(1700.0, 700.0)),
        "{placed}"
    );
    c.ok("validate", json!({}));
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let rows: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["object"].as_str().is_some_and(|o| o.contains("J1")))
        .collect();
    assert!(!rows.is_empty(), "{dry}");
    assert!(rows.iter().all(|r| r["check"] == "passed"), "{dry}");
    // a name given for a symbol file and a file of another kind are refused
    let e = c.err(
        "import_library_items",
        json!({"path": src.display().to_string(), "name": "X"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
}

#[test]
fn a_step_file_becomes_the_model_of_a_footprint() {
    let dir = folder("model");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let step = dir.join("box.step");
    std::fs::write(&step, tr_io_refeda::sample::SAMPLE_MODEL_STEP).unwrap();
    let mut c = Client::open(&prj);
    let r = c.ok(
        "set_footprint_model",
        json!({"footprint": "R0603", "path": step, "rotation": {"z": 90}, "offset": {"z": 0.1}}),
    );
    let size: Vec<f64> = serde_json::from_value(r["size_mm"].clone()).unwrap();
    assert!(
        (size[0] - 0.8).abs() < 1e-3 && (size[1] - 1.6).abs() < 1e-3,
        "{r}"
    );
    let e = c.err(
        "set_footprint_model",
        json!({"footprint": "R0603", "path": step, "remove": true}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    let r = c.ok(
        "set_footprint_model",
        json!({"footprint": "R0603", "remove": true}),
    );
    assert!(r["text"].as_str().unwrap().contains("1 3D body removed"));
}

#[test]
fn a_changed_library_footprint_comes_to_the_board() {
    let dir = folder("update-footprints");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let step = dir.join("box.step");
    std::fs::write(&step, tr_io_refeda::sample::SAMPLE_MODEL_STEP).unwrap();
    let mut c = Client::open(&prj);
    c.ok(
        "set_footprint_model",
        json!({"footprint": "R0603", "path": step}),
    );
    let dry = c.ok("update_footprints", json!({"dry_run": true}));
    let row = &dry["changed"][0];
    assert_eq!(
        (&row["footprint"], &row["parts"]),
        (&json!("R0603"), &json!(["R1"]))
    );
    let what = row["differences"].as_array().unwrap();
    assert!(what.contains(&json!("3D model")), "{dry}");
    assert_eq!((&dry["updated"], &dry["undo"]), (&json!(0), &json!(null)));
    let e = c.err("update_footprints", json!({"footprints": ["NONE"]}));
    assert_eq!(e["code"], "invalid", "{e}");
    let r = c.ok("update_footprints", json!({"footprints": ["R0603"]}));
    assert_eq!(r["updated"], 1, "{r}");
    let again = c.ok("update_footprints", json!({}));
    assert_eq!(
        (&again["changed"], &again["updated"]),
        (&json!([]), &json!(0))
    );
}
