//! R14 phase 3 (Q-302 step 3): `create_symbol` – a new library part over MCP that the placement tools see at once,
//! that `place_part` places with its pins where the answer says, that reaches the board through `update_pcb` with
//! its footprint and that is still there after the project is opened again; every error code of the tool.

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
    let dir = std::env::temp_dir().join(format!("tr-mcp-symbol-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Client {
    fn new() -> Client {
        Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        }
    }
    /// The sample project (Sample.SchLib is its first schematic library, Sample.PcbLib holds R0603).
    fn sample(name: &str) -> (Client, PathBuf) {
        let prj = tr_io_refeda::sample::write_sample_project(&folder(name)).unwrap();
        (Client::reopen(&prj), prj)
    }
    fn reopen(prj: &Path) -> Client {
        let mut c = Client::new();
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
    fn library_part(&mut self, library: &str, part: &str) -> Option<Value> {
        let l = self.ok("list_library_parts", json!({"library": library}));
        l["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == part)
            .cloned()
    }
}

/// LDO3 of the plan: GND 1 bottom, VOUT 2 right, VIN 3 left.
fn ldo(name: &str, footprint: &str) -> Value {
    json!({"name": name, "prefix": "U", "comment": "LDO 3.3V", "description": "3.3 V regulator",
        "footprint": footprint,
        "pins": [{"number": "1", "name": "GND", "type": "power", "side": "bottom"},
            {"number": 2, "name": "VOUT", "type": "output", "side": "right"},
            {"number": "3", "name": "VIN", "type": "input", "side": "left"}]})
}

fn point(v: &Value) -> (f64, f64) {
    (v[0].as_f64().unwrap(), v[1].as_f64().unwrap())
}

#[test]
fn a_created_part_is_listed_placed_and_still_there_after_reopening() {
    let (mut c, prj) = Client::sample("place");
    let r = c.ok("create_symbol", ldo("LDO3", "R0603"));
    assert_eq!(
        (r["library"].as_str(), r["created_library"].as_bool()),
        (Some("Sample.SchLib"), Some(false))
    );
    assert_eq!(
        (r["part"].as_str(), r["designator"].as_str()),
        (Some("LDO3"), Some("U?"))
    );
    assert_eq!(r["footprint"], "R0603");
    assert_eq!(r["warnings"], json!([]));
    let pins: Vec<(String, (f64, f64))> = r["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["number"].as_str().unwrap().to_string(),
                point(&p["point"]),
            )
        })
        .collect();
    assert_eq!(
        pins,
        [
            ("1".to_string(), (100.0, -500.0)),
            ("2".to_string(), (900.0, -100.0)),
            ("3".to_string(), (-300.0, -100.0)),
        ]
    );
    assert!(c
        .app
        .messages
        .iter()
        .any(|m| m == "Created part LDO3 in Sample.SchLib (saved)"));

    // list_library_parts and place_part see it at once (the placement library was reloaded)
    let listed = c.ok("list_library_parts", json!({}));
    let part = listed["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "LDO3")
        .cloned()
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(
        (part["pins"].as_u64(), part["designator"].as_str()),
        (Some(3), Some("U?"))
    );
    assert_eq!(part["description"], "3.3 V regulator");
    let placed = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "LDO3", "at": {"x": 1500, "y": 700}, "designator": "U1"}),
    );
    let placed_pins: Vec<(String, (f64, f64))> = placed["object"]["pins"]
        .as_array()
        .unwrap_or_else(|| panic!("{placed}"))
        .iter()
        .map(|p| {
            (
                p["number"].as_str().unwrap_or_default().to_string(),
                point(&p["at"]),
            )
        })
        .collect();
    // the comment given to create_symbol comes with the part
    assert_eq!(placed["object"]["comment"], "LDO 3.3V", "{placed}");
    for (n, (x, y)) in &pins {
        assert!(
            placed_pins.contains(&(n.clone(), (1500.0 + x, 700.0 + y))),
            "pin {n}: {placed_pins:?}"
        );
    }
    c.ok("validate", json!({}));

    // a second part in the same session: the placement library is reloaded again
    c.ok("create_symbol", ldo("LDO3B", "R0603"));
    c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "LDO3B", "at": {"x": 2500, "y": 700}, "designator": "U2"}),
    );
    c.ok("save", json!({}));

    // the library file holds both parts after the project is opened again
    let mut again = Client::reopen(&prj);
    for name in ["LDO3", "LDO3B", "RES"] {
        assert!(
            again.library_part("Sample.SchLib", name).is_some(),
            "{name}"
        );
    }
}

#[test]
fn the_footprint_of_a_created_part_reaches_the_board_through_update_pcb() {
    let (mut c, _) = Client::sample("board");
    c.ok(
        "create_symbol",
        json!({"name": "TWO", "prefix": "J", "footprint": "R0603",
            "pins": [{"number": 1, "name": "A", "side": "left"}, {"number": 2, "name": "B", "side": "right"}]}),
    );
    c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "TWO", "at": {"x": 1500, "y": 700}, "designator": "J1"}),
    );
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let rows: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["object"].as_str().is_some_and(|o| o.contains("J1")))
        .collect();
    assert!(!rows.is_empty(), "{dry}");
    assert!(rows.iter().all(|r| r["check"] == "passed"), "{dry}");
    let run = c.ok("update_pcb", json!({}));
    assert_eq!(run["executed"], true, "{run}");
    let board = c.ok(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "components"}),
    );
    let j1 = board["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{board}"))
        .iter()
        .find(|k| k["designator"] == "J1")
        .cloned()
        .unwrap_or_else(|| panic!("{board}"));
    assert_eq!(j1["footprint"], "R0603", "{j1}");
}

/// Q-377 (owner MCP test 2026-12-18): the picture of a part made by `create_symbol` showed pin numbers only – the
/// solid body was written after the pins and a sheet is painted in record order, so the body covered every pin name.
/// The placed, saved and re-read part paints each pin name with no filled shape over it afterwards.
#[test]
fn the_picture_of_a_placed_created_part_shows_its_pin_names() {
    use egui::{Color32, Shape};
    let (mut c, prj) = Client::sample("pin-names");
    c.ok("create_symbol", ldo("LDO3", "R0603"));
    c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "LDO3", "at": {"x": 1500, "y": 700}, "designator": "U1"}),
    );
    c.ok("save", json!({}));
    let sheet = tr_io_refeda::schdoc::read_schdoc(&prj.with_file_name("Top.SchDoc")).unwrap();
    // record order of the part: its body rectangle before its pins
    let comp = sheet
        .objects
        .iter()
        .position(|o| o.kind == tr_model::sch::SchKind::Component && o.name == "LDO3")
        .expect("LDO3 on the sheet");
    let child = |kind| {
        sheet
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.kind == kind && o.owner.map(|w| w.0 as usize) == Some(comp))
            .map(|(i, _)| i)
            .collect::<Vec<usize>>()
    };
    let (body, pins) = (
        child(tr_model::sch::SchKind::Rectangle),
        child(tr_model::sch::SchKind::Pin),
    );
    assert_eq!((body.len(), pins.len()), (1, 3));
    assert!(
        pins.iter().all(|&p| body[0] < p),
        "body {body:?} pins {pins:?}"
    );
    // the painted shapes: every pin name is there and nothing filled lies over it
    let ctx = egui::Context::default();
    let mut names = 0;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(egui::LayerId::background());
        let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1600.0, 1000.0));
        let mut v = tr_render::view::View::new(screen);
        v.fit(
            tr_model::units::Rect::new(
                tr_model::units::Point::ORIGIN,
                tr_model::units::Point::new(sheet.width, sheet.height),
            ),
            0.02,
        );
        let (shapes, _) = tr_render::sheet::sheet_shapes(&painter, &v, &sheet);
        let filled = |s: &Shape| match s {
            Shape::Path(p) => p.fill != Color32::TRANSPARENT,
            Shape::Rect(r) => r.fill != Color32::TRANSPARENT,
            _ => false,
        };
        for (i, s) in shapes.iter().enumerate() {
            let Shape::Text(t) = s else { continue };
            if !["GND", "VOUT", "VIN"].contains(&t.galley.job.text.as_str()) {
                continue;
            }
            names += 1;
            let at = t.visual_bounding_rect().center();
            let over = shapes[i + 1..]
                .iter()
                .any(|s| filled(s) && s.visual_bounding_rect().contains(at));
            assert!(!over, "pin name {} is painted over", t.galley.job.text);
        }
    });
    full.textures_delta.clear();
    assert_eq!(names, 3, "the three pin names are painted");
}

/// Q-361 (owner MCP test 2026-12-16): place_part comment=... was refused for a part made without a comment; the text
/// now becomes the placed part's Comment in the same single undo step of the placement.
#[test]
fn a_comment_given_at_placement_reaches_the_board_and_the_bom() {
    let (mut c, _) = Client::sample("comment");
    c.ok(
        "create_symbol",
        json!({"name": "TWO", "prefix": "R", "footprint": "R0603",
            "pins": [{"number": 1, "name": "A", "side": "left"}, {"number": 2, "name": "B", "side": "right"}]}),
    );
    let placed = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "TWO", "at": {"x": 1500, "y": 700}, "designator": "R9",
            "comment": "330R"}),
    );
    assert_eq!(placed["object"]["comment"], "330R", "{placed}");
    assert_eq!(placed["undo"], "Place Part TWO", "{placed}");
    let run = c.ok("update_pcb", json!({}));
    assert_eq!(run["executed"], true, "{run}");
    let board = c.ok(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "components"}),
    );
    let r9 = board["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{board}"))
        .iter()
        .find(|k| k["designator"] == "R9")
        .cloned()
        .unwrap_or_else(|| panic!("{board}"));
    assert_eq!(r9["comment"], "330R", "{r9}");
    let out = c.ok("generate_outputs", json!({"kind": "bom"}));
    let dir = c.app.project.as_ref().unwrap().dir.clone();
    let bom: String = out["files"]
        .as_array()
        .unwrap_or_else(|| panic!("{out}"))
        .iter()
        .map(|f| std::fs::read_to_string(dir.join(f["path"].as_str().unwrap())).unwrap_or_default())
        .collect();
    let row = bom
        .lines()
        .find(|l| l.contains("R9"))
        .unwrap_or_else(|| panic!("{bom}"));
    assert!(row.contains("330R"), "{row}");
}

/// A part made and placed without a comment carries its own name on the sheet, on the board and in the BOM (measured);
/// the library keeps the `*`.
#[test]
fn a_part_placed_without_a_comment_carries_its_name_to_the_board_and_the_bom() {
    let (mut c, _) = Client::sample("no-comment");
    c.ok(
        "create_symbol",
        json!({"name": "TWO", "prefix": "R", "footprint": "R0603",
            "pins": [{"number": 1, "name": "A", "side": "left"}, {"number": 2, "name": "B", "side": "right"}]}),
    );
    let placed = c.ok(
        "place_part",
        json!({"document": "Top.SchDoc", "name": "TWO", "at": {"x": 1500, "y": 700}, "designator": "R9"}),
    );
    assert_eq!(placed["object"]["comment"], "TWO", "{placed}");
    c.ok("update_pcb", json!({}));
    let board = c.ok(
        "get_board",
        json!({"document": "Demo.PcbDoc", "part": "components"}),
    );
    let r9 = board["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["designator"] == "R9")
        .unwrap();
    assert_eq!(r9["comment"], "TWO", "{r9}");
    let out = c.ok("generate_outputs", json!({"kind": "bom"}));
    let dir = c.app.project.as_ref().unwrap().dir.clone();
    let bom: String = out["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| std::fs::read_to_string(dir.join(f["path"].as_str().unwrap())).unwrap_or_default())
        .collect();
    let row = bom
        .lines()
        .find(|l| l.contains("R9"))
        .expect("R9 in the BOM");
    assert!(row.contains("TWO") && !row.contains('*'), "{row}");
}

#[test]
fn a_project_without_schlib_gets_one_and_unknown_footprints_are_warned() {
    let d = folder("bare");
    tr_io_refeda::sample::write_sample_pcblib(&d.join("Sample.PcbLib")).unwrap();
    let prj = d.join("Bare.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Sample.PcbLib\r\n",
    )
    .unwrap();
    let mut c = Client::reopen(&prj);
    let r = c.ok("create_symbol", ldo("LDO3", "SOT23"));
    assert_eq!(
        (r["library"].as_str(), r["created_library"].as_bool()),
        (Some("Bare.SchLib"), Some(true))
    );
    assert_eq!(r["footprint"], Value::Null);
    assert!(
        r["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w
                == "no project footprint library holds SOT23 – the part has no footprint model"),
        "{r}"
    );
    assert!(std::fs::read_to_string(&prj)
        .unwrap()
        .contains("DocumentPath=Bare.SchLib"));
    let status = c.ok("get_status", json!({}));
    assert!(
        status["documents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["document"] == "Bare.SchLib"),
        "{status}"
    );
    assert!(c.library_part("Bare.SchLib", "LDO3").is_some());
}

#[test]
fn every_error_code_of_create_symbol() {
    // no_project
    let mut none = Client::new();
    let e = none.err("create_symbol", ldo("LDO3", "R0603"));
    assert_eq!(e["code"], "no_project", "{e}");

    let (mut c, prj) = Client::sample("errors");
    let d = prj.parent().unwrap().to_path_buf();
    let lib = d.join("Sample.SchLib");
    let before = std::fs::read(&lib).unwrap();
    let mut twice = ldo("LDO3", "R0603");
    twice["pins"][1]["number"] = json!("1");
    let mut off_grid = ldo("LDO3", "R0603");
    off_grid["pins"][0]["position"] = json!(150);
    let mut bad_prefix = ldo("LDO3", "R0603");
    bad_prefix["prefix"] = json!("U1");
    let mut taken = ldo("RES", "R0603");
    taken["name"] = json!("res");
    let mut outside = ldo("LDO3", "R0603");
    outside["library"] = json!("..\\Elsewhere.SchLib");
    let mut intlib = ldo("LDO3", "R0603");
    intlib["library"] = json!("Sample.IntLib");
    std::fs::write(d.join("Stray.SchLib"), b"not mine").unwrap();
    let mut stray = ldo("LDO3", "R0603");
    stray["library"] = json!("Stray.SchLib");
    for (args, code) in [
        (twice, "invalid"),
        (off_grid, "invalid"),
        (bad_prefix, "invalid"),
        (taken, "invalid"),
        (intlib, "invalid"),
        (stray, "invalid"),
        (outside, "outside_project"),
    ] {
        let e = c.err("create_symbol", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    assert_eq!(std::fs::read(d.join("Stray.SchLib")).unwrap(), b"not mine");
    assert!(!d.parent().unwrap().join("Elsewhere.SchLib").exists());
    assert_eq!(std::fs::read(&lib).unwrap(), before, "nothing written");

    // failed: the project's library cannot be read
    std::fs::write(&lib, b"broken").unwrap();
    let mut c = Client::reopen(&prj);
    let e = c.err("create_symbol", ldo("LDO3", "R0603"));
    assert_eq!(e["code"], "failed", "{e}");
    assert_eq!(std::fs::read(&lib).unwrap(), b"broken");
}

/// tracetium#69-r1-1: a numeric pin number is a whole number – 1.0 and 2e0 are the pins "1" and "2" that meet the
/// pads 1 and 2 of R0603; a fraction is refused and nothing is written.
#[test]
fn numeric_pin_numbers_are_whole_numbers_and_fractions_are_refused() {
    let (mut c, prj) = Client::sample("numeric");
    let lib = prj.parent().unwrap().join("Sample.SchLib");
    // raw JSON text: 1.0 and 2e0 reach the server as written
    let line = r#"{"jsonrpc": "2.0", "id": 900, "method": "tools/call", "params": {"name": "create_symbol",
        "arguments": {"name": "NUM", "footprint": "R0603", "pins": [{"number": 1.0, "name": "A"},
        {"number": 2e0, "name": "B", "side": "right"}]}}}"#;
    let resp: Value = serde_json::from_str(&c.server.handle(&mut c.app, line).unwrap()).unwrap();
    let r = &resp["result"];
    assert_eq!(r["isError"], false, "{resp}");
    let numbers: Vec<&str> = r["structuredContent"]["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["number"].as_str().unwrap())
        .collect();
    assert_eq!(numbers, ["1", "2"], "{resp}");
    let part = tr_io_refeda::schlib::read_schlib(&lib)
        .unwrap()
        .into_iter()
        .find(|p| p.name == "NUM")
        .unwrap();
    let mut written: Vec<String> = part
        .objects
        .iter()
        .filter(|o| o.kind == tr_model::sch::SchKind::Pin)
        .map(|o| o.props.get("Designator").unwrap_or_default().to_string())
        .collect();
    written.sort();
    assert_eq!(written, ["1", "2"]);
    let before = std::fs::read(&lib).unwrap();
    let mut frac = ldo("FRAC", "R0603");
    frac["pins"][1]["number"] = json!(1.5);
    let e = c.err("create_symbol", frac);
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("1.5 is not a whole number"),
        "{e}"
    );
    assert_eq!(std::fs::read(&lib).unwrap(), before, "nothing written");
}
