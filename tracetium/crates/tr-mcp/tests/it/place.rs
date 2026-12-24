//! Schematic work through the tools only (spec R3 §8 C, D): a project from nothing, parts from the synthetic sample
//! library, wires, net labels, power ports, annotation, validation, save and reopen – and every tool call is one
//! undo step that Edit › Undo takes back.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn new() -> Client {
        Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        }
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
}

fn empty_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-mcp-place-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The synthetic sample library (a separate folder – libraries are read from anywhere).
fn sample_library(name: &str) -> String {
    let dir = empty_dir(&format!("{name}-lib"));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    dir.join("Sample.SchLib").display().to_string()
}

fn xy(v: &Value) -> (f64, f64) {
    (v[0].as_f64().unwrap(), v[1].as_f64().unwrap())
}

fn pt(p: (f64, f64)) -> Value {
    json!({"x": p.0, "y": p.1})
}

#[test]
fn a_small_schematic_from_nothing_through_tools_only() {
    let root = empty_dir("m1");
    let lib = sample_library("m1");
    let mut c = Client::new();
    c.app.projects_dir = Some(root.clone());

    // M1 step 1: a new project in an empty folder
    let e = c.err(
        "create_project",
        json!({"location": root.join("missing").display().to_string(), "name": "M1"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "create_project",
        json!({"location": root.display().to_string(), "name": "bad/name"}),
    );
    assert_eq!(e["code"], "failed");
    assert!(
        c.app.new_project.is_none(),
        "the Create Project window does not stay open"
    );
    let p = c.ok(
        "create_project",
        json!({"location": root.display().to_string(), "name": "M1"}),
    );
    let dir = root.join("M1");
    assert_eq!(
        PathBuf::from(p["project"]["file"].as_str().unwrap()),
        dir.join("M1.PrjPcb")
    );
    assert!(dir.join("M1.PrjPcb").is_file());
    // the same name again: the existing project file is never overwritten
    let e = c.err(
        "create_project",
        json!({"location": root.display().to_string(), "name": "M1"}),
    );
    assert_eq!(e["code"], "failed");

    // M1 step 2: a schematic and a board, saved under their names
    let sch = c.ok("add_document", json!({"kind": "schematic"}))["document"]
        .as_str()
        .unwrap()
        .to_string();
    let pcb = c.ok("add_document", json!({"kind": "pcb"}))["document"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        c.ok("save", json!({"document": sch, "file_name": "Main.SchDoc"}))["saved"],
        json!(["Main.SchDoc"])
    );
    assert_eq!(
        c.ok("save", json!({"document": pcb, "file_name": "Main.PcbDoc"}))["saved"],
        json!(["Main.PcbDoc"])
    );
    // the reference tool leaves out a sheet whose section is the last one of the file
    let text = std::fs::read_to_string(dir.join("M1.PrjPcb")).unwrap();
    assert!(
        text.ends_with("[Document1]\r\nDocumentPath=Main.SchDoc\r\n[Document2]\r\nDocumentPath=Main.PcbDoc\r\n[Configuration1]\r\nName=\r\n"),
        "{text}"
    );
    assert!(dir.join("Main.SchDoc").is_file() && dir.join("Main.PcbDoc").is_file());

    // M1 step 3: 20 parts from the sample library, wires, net labels, power ports
    let e = c.err("list_library_parts", json!({}));
    assert_eq!(
        e["code"], "not_found",
        "an empty project has no library of its own"
    );
    let e = c.err(
        "list_library_parts",
        json!({"library": dir.join("M1.PrjPcb").display().to_string()}),
    );
    assert_eq!(e["code"], "invalid", "only schematic libraries are read");
    let l = c.ok("list_library_parts", json!({"library": lib}));
    let res = l["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "RES")
        .expect("RES in the sample library")
        .clone();
    assert_eq!(res["pins"], 2);
    let e = c.err(
        "place_part",
        json!({"document": "Main.SchDoc", "name": "NOPE", "at": pt((1000.0, 1000.0))}),
    );
    assert_eq!(e["code"], "not_found");
    let e = c.err(
        "place_part",
        json!({"document": "Main.SchDoc", "name": "RES", "at": pt((-50.0, 1000.0))}),
    );
    assert_eq!(e["code"], "invalid", "outside the sheet");
    let e = c.err(
        "place_part",
        json!({"document": "Main.PcbDoc", "name": "RES", "at": pt((1000.0, 1000.0))}),
    );
    assert_eq!(e["code"], "wrong_document_kind");

    let mut pins: Vec<[(f64, f64); 2]> = Vec::new();
    for i in 0..20 {
        let at = (
            1000.0 + 1000.0 * (i % 5) as f64,
            1500.0 + 1000.0 * (i / 5) as f64,
        );
        let r = c.ok(
            "place_part",
            json!({"document": "Main.SchDoc", "name": "res", "at": pt(at)}),
        );
        assert_eq!(r["undo"], "Place Part RES");
        let o = &r["object"];
        assert_eq!(o["kind"], "Component");
        assert_eq!(xy(&o["at"]), at);
        let p = o["pins"].as_array().unwrap();
        assert_eq!(p.len(), 2);
        let by = |n: &str| xy(&p.iter().find(|x| x["number"] == n).unwrap()["at"]);
        pins.push([by("1"), by("2")]);
    }
    // a chain: pin 2 of each part to pin 1 of the next; from the end of a row the wire runs back between the rows
    for i in 0..19 {
        let (a, b) = (pins[i][1], pins[i + 1][0]);
        let mut points = vec![pt(a)];
        if a.1 != b.1 {
            let mid = a.1 + 500.0;
            for q in [
                (a.0 + 300.0, a.1),
                (a.0 + 300.0, mid),
                (b.0 - 300.0, mid),
                (b.0 - 300.0, b.1),
            ] {
                points.push(pt(q));
            }
        }
        points.push(pt(b));
        let w = c.ok(
            "place_wire",
            json!({"document": "Main.SchDoc", "points": points}),
        );
        assert_eq!(w["undo"], "Place Wire");
        assert_eq!(w["object"]["kind"], "Wire");
    }
    let e = c.err(
        "place_wire",
        json!({"document": "Main.SchDoc", "points": [pt((100.0, 100.0)), pt((100.0, 100.0))]}),
    );
    assert_eq!(e["code"], "invalid");
    // stubs at both ends of the chain: a power port on each, two net labels in the middle of the chain
    let (first, last) = (pins[0][0], pins[19][1]);
    for (end, name, style, dir_deg) in [
        (first, "VCC", "Bar", 90),
        (last, "GND", "Power Ground", 270),
    ] {
        let tip = (end.0, end.1 + if dir_deg == 90 { 200.0 } else { -200.0 });
        c.ok(
            "place_wire",
            json!({"document": "Main.SchDoc", "points": [pt(end), pt(tip)]}),
        );
        let r = c.ok(
            "place_power_port",
            json!({"document": "Main.SchDoc", "at": pt(tip), "name": name, "style": style, "orientation": dir_deg}),
        );
        assert_eq!(r["undo"], "Place Power Port");
        assert_eq!(r["object"]["text"], name);
    }
    let e = c.err(
        "place_power_port",
        json!({"document": "Main.SchDoc", "at": pt(first), "name": "X", "style": "Lightning"}),
    );
    assert_eq!(e["code"], "invalid");
    assert!(e["hint"].as_str().unwrap().contains("Power Ground"));
    for (i, name) in [(3usize, "MID_A"), (11, "MID_B")] {
        let r = c.ok(
            "place_net_label",
            json!({"document": "Main.SchDoc", "at": pt(pins[i][1]), "name": name}),
        );
        assert_eq!(r["undo"], "Place Net Label");
    }

    // M1 step 4: annotate – R? becomes R1 … R20
    let parts = c.ok("list_parts", json!({}));
    assert_eq!(parts["total"], 20);
    let unannotated = parts["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["designator"].as_str().unwrap().ends_with('?'))
        .count();
    let a = c.ok("annotate", json!({"mode": "quiet"}));
    assert_eq!(a["changed"], unannotated);
    assert_eq!(a["designators"].as_array().unwrap().len(), unannotated);
    let parts = c.ok("list_parts", json!({}));
    let mut names: Vec<String> = parts["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["designator"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 20, "20 different designators: {names:?}");
    assert!(names.iter().all(|n| !n.ends_with('?')));

    // M1 step 5: validate – the chain gives 21 nets, the named ones carry their names, nothing is an error
    let v = c.ok("validate", json!({}));
    assert_eq!(v["errors"], 0, "{v}");
    let nets = c.ok("list_nets", json!({}));
    assert_eq!(nets["total"], 21);
    let net = |n: &str| {
        nets["nets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == n)
            .unwrap_or_else(|| panic!("net {n} in {nets}"))
            .clone()
    };
    assert_eq!(net("VCC")["pins"].as_array().unwrap().len(), 1);
    assert_eq!(net("GND")["pins"].as_array().unwrap().len(), 1);
    assert_eq!(net("MID_A")["pins"].as_array().unwrap().len(), 2);
    assert_eq!(net("MID_B")["pins"].as_array().unwrap().len(), 2);

    // M1 step 15: save, then a fresh application reads the same parts and nets from the files
    let s = c.ok("save", json!({}));
    assert_eq!(s["saved"], json!(["Main.SchDoc"]));
    let mut c2 = Client::new();
    c2.ok("open_project", json!({"path": dir.display().to_string()}));
    assert_eq!(c2.ok("list_parts", json!({}))["total"], 20);
    let again = c2.ok("list_nets", json!({}));
    assert_eq!(again["nets"], nets["nets"]);
    assert_eq!(c2.ok("validate", json!({}))["errors"], 0);
    // nothing was written outside the project folder
    let mut around: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    around.sort();
    assert_eq!(around, ["M1"]);
}

#[test]
fn every_tool_call_is_one_undo_step() {
    let root = empty_dir("undo");
    let lib = sample_library("undo");
    let mut c = Client::new();
    c.app.projects_dir = Some(root.clone());
    c.ok(
        "create_project",
        json!({"location": root.display().to_string(), "name": "U", "create_folder": false}),
    );
    assert!(root.join("U.PrjPcb").is_file());
    let sch = c.ok("add_document", json!({"kind": "schematic"}))["document"]
        .as_str()
        .unwrap()
        .to_string();
    c.ok("save", json!({"document": sch, "file_name": "S.SchDoc"}));
    let start = c.app.project.as_ref().unwrap().sheets["S.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .clone();

    // a comment the Properties field refuses: the tool says so instead of placing something else
    let e = c.err(
        "place_part",
        json!({"document": "S.SchDoc", "name": "RES", "at": pt((2000.0, 2000.0)), "library": lib, "comment": "4|7"}),
    );
    assert_eq!(e["code"], "invalid");
    let e = c.err(
        "place_part",
        json!({"document": "S.SchDoc", "name": "RES", "at": pt((2000.0, 2000.0)), "designator": "a|b"}),
    );
    assert_eq!(e["code"], "invalid");
    assert!(
        !c.app.project.as_ref().unwrap().is_dirty("S.SchDoc"),
        "a refused call changes nothing"
    );
    let calls: Vec<(&str, Value)> = vec![
        (
            "place_part",
            json!({"document": "S.SchDoc", "name": "RES", "at": pt((2000.0, 2000.0)), "library": lib,
            "designator": "R7", "mirror": true, "rotation": 90}),
        ),
        (
            "place_wire",
            json!({"document": "S.SchDoc", "points": [pt((1000.0, 1000.0)), pt((1500.0, 1000.0)), pt((1500.0, 1400.0))]}),
        ),
        (
            "place_net_label",
            json!({"document": "S.SchDoc", "at": pt((1200.0, 1000.0)), "name": "A0"}),
        ),
        (
            "place_power_port",
            json!({"document": "S.SchDoc", "at": pt((1500.0, 1400.0)), "name": "+3V3"}),
        ),
        ("annotate", json!({"mode": "reset"})),
    ];
    let mut labels = Vec::new();
    for (tool, args) in &calls {
        let depth = c
            .app
            .project
            .as_mut()
            .unwrap()
            .editor("S.SchDoc")
            .unwrap()
            .undo_depth();
        let r = c.ok(tool, args.clone());
        let ed = c.app.project.as_mut().unwrap().editor("S.SchDoc").unwrap();
        assert_eq!(ed.undo_depth(), depth + 1, "{tool} = one undo step");
        labels.push(ed.undo_label().unwrap().to_string());
        if *tool == "place_part" {
            assert_eq!(r["object"]["designator"], "R7");
            assert_eq!(r["object"]["rotation"], 90);
            assert_eq!(r["object"]["mirrored"], true);
        }
    }
    assert_eq!(
        labels,
        [
            "Place Part RES",
            "Place Wire",
            "Place Net Label",
            "Place Power Port",
            "Annotate Schematics"
        ],
        "the undo history reads like the menu commands"
    );
    let full = c.app.project.as_ref().unwrap().sheets["S.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .clone();
    for label in labels.iter().rev() {
        assert_eq!(
            c.ok("undo", json!({"document": "S.SchDoc"}))["undone"],
            label.as_str()
        );
    }
    let ed = c.app.project.as_mut().unwrap().editor("S.SchDoc").unwrap();
    let live = |s: &tr_model::sch::Sheet| s.live().cloned().collect::<Vec<_>>();
    assert_eq!(
        live(&ed.sheet),
        live(&start),
        "N undos give the sheet of before"
    );
    for label in &labels {
        assert_eq!(
            c.ok("redo", json!({"document": "S.SchDoc"}))["redone"],
            label.as_str()
        );
    }
    let ed = c.app.project.as_mut().unwrap().editor("S.SchDoc").unwrap();
    assert_eq!(live(&ed.sheet), live(&full));
}

#[test]
fn the_tools_place_what_the_click_places() {
    // the same constructors and commands as the canvas handler's click (tr_ui::place): equal objects, ids aside
    let lib = sample_library("same");
    let prj = PathBuf::from(&lib).with_file_name("Demo.PrjPcb");
    let mut c = Client::new();
    c.ok("open_project", json!({"path": prj.display().to_string()}));
    c.ok(
        "place_wire",
        json!({"document": "Top.SchDoc", "points": [pt((6000.0, 2000.0)), pt((6500.0, 2000.0))]}),
    );
    c.ok(
        "place_net_label",
        json!({"document": "Top.SchDoc", "at": pt((6100.0, 2000.0)), "name": "N1"}),
    );
    c.ok("place_power_port", json!({"document": "Top.SchDoc", "at": pt((6500.0, 2000.0)), "name": "VCC", "orientation": 90}));
    let ed = c
        .app
        .project
        .as_mut()
        .unwrap()
        .editor("Top.SchDoc")
        .unwrap();
    let n = ed.sheet.objects.len();
    let strip = |o: &tr_model::sch::SchObject| {
        let mut o = o.clone();
        o.id = tr_model::sch::SchId(0);
        o.props.remove("UniqueID");
        o
    };
    use tr_io_refeda::schdoc::new;
    use tr_model::units::Point;
    let mut wire = new::wire(&[Point::mil(6000.0, 2000.0), Point::mil(6500.0, 2000.0)]);
    let width = tr_ui::SheetPlaceDefaults::default().wire_width;
    if wire.line_width != width {
        wire.line_width = width;
        wire.touch();
    }
    let want = [
        wire,
        new::net_label(Point::mil(6100.0, 2000.0), "N1"),
        new::power_port(
            Point::mil(6500.0, 2000.0),
            "VCC",
            tr_ui::place::power_style_by_name("Bar").unwrap(),
            1,
        ),
    ];
    for (got, want) in ed.sheet.objects[n - 3..].iter().zip(&want) {
        assert_eq!(strip(got), strip(want));
    }
}

/// Q-162 (D-079): create_project only creates projects in the application's projects folder (created when missing;
/// the default when location is omitted) and in folders allowed with --mcp-root; anywhere else it is refused with
/// not_allowed and a hint that names the folder to allow. The Create Project window is not limited.
#[test]
fn create_project_only_in_the_projects_folder_and_allowed_roots() {
    let base = empty_dir("roots");
    let docs = base.join("Documents");
    let projects = tr_ui::newproject::projects_dir_in(&docs).unwrap();
    let elsewhere = base.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let mut c = Client::new();
    c.app.projects_dir = Some(projects.clone());

    // outside: refused, nothing written, the hint says how to allow the folder
    let e = c.err(
        "create_project",
        json!({"location": elsewhere.display().to_string(), "name": "Out"}),
    );
    assert_eq!(e["code"], "not_allowed", "{e}");
    assert_eq!(
        e["message"].as_str().unwrap(),
        format!(
            "create_project creates projects only in {} – {} is outside it",
            projects.display(),
            elsewhere.display()
        )
    );
    assert!(e["hint"]
        .as_str()
        .unwrap()
        .contains(&format!("--mcp-root \"{}\"", elsewhere.display())));
    assert!(!elsewhere.join("Out").exists() && !projects.exists());
    // `..` out of the projects folder is outside too
    std::fs::create_dir_all(&projects).unwrap();
    let up = projects.join("..").join("..");
    let e = c.err(
        "create_project",
        json!({"location": up.display().to_string(), "name": "Up"}),
    );
    assert_eq!(e["code"], "not_allowed", "{e}");
    std::fs::remove_dir_all(&projects).unwrap();

    // location omitted: the projects folder, created when missing
    let p = c.ok("create_project", json!({"name": "First"}));
    let file = projects.join("First").join("First.PrjPcb");
    assert!(file.is_file());
    assert_eq!(PathBuf::from(p["project"]["file"].as_str().unwrap()), file);
    // a folder inside the projects folder that exists is fine; a missing one is not created
    std::fs::create_dir_all(projects.join("group")).unwrap();
    c.ok(
        "create_project",
        json!({"location": projects.join("group").display().to_string(), "name": "Second"}),
    );
    assert!(projects.join("group/Second/Second.PrjPcb").is_file());
    let e = c.err(
        "create_project",
        json!({"location": projects.join("nope").display().to_string(), "name": "Third"}),
    );
    assert_eq!(e["code"], "invalid", "{e}");

    // --mcp-root: that folder (and folders inside it) is allowed as well
    c.app.mcp_project_roots.push(elsewhere.clone());
    c.ok(
        "create_project",
        json!({"location": elsewhere.display().to_string(), "name": "Out"}),
    );
    assert!(elsewhere.join("Out/Out.PrjPcb").is_file());
    let other = base.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let e = c.err(
        "create_project",
        json!({"location": other.display().to_string(), "name": "No"}),
    );
    assert_eq!(e["code"], "not_allowed", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains(&format!(
            "only in {}, {} – {} is outside all of them",
            projects.display(),
            elsewhere.display(),
            other.display()
        )),
        "{e}"
    );

    // Q-207 (rust.yml 44567886095, ui-script mcp_m1 step 4): a RELATIVE location is the server's working
    // directory, not a path inside an allowed folder – it was let through and the project was created there
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let rel = PathBuf::from(format!("q207-create-rel-{}", std::process::id()));
    let _gone = Gone(rel.clone());
    std::fs::create_dir_all(rel.join("outside")).unwrap();
    assert!(rel.is_relative());
    let e = c.err(
        "create_project",
        json!({"location": rel.join("outside").display().to_string(), "name": "Rel"}),
    );
    assert_eq!(e["code"], "not_allowed", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains(&format!(
            "{} is outside all of them",
            std::path::absolute(rel.join("outside")).unwrap().display()
        )),
        "{e}"
    );
    assert!(!rel.join("outside/Rel").exists());
    assert!(!elsewhere.join(&rel).exists() && !projects.join(&rel).exists());
    // a relative folder that IS allowed (--mcp-root given relative, as on a command line) still works
    c.app.mcp_project_roots.push(rel.join("outside"));
    let p = c.ok(
        "create_project",
        json!({"location": rel.join("outside").display().to_string(), "name": "Rel"}),
    );
    assert!(rel.join("outside/Rel/Rel.PrjPcb").is_file());
    let file = PathBuf::from(p["project"]["file"].as_str().unwrap());
    assert!(file.is_absolute(), "{}", file.display());
    c.app.mcp_project_roots.pop();
    // a projects folder that is relative itself (location omitted): created there, opened with an absolute file
    c.app.projects_dir = Some(rel.join("docs").join("Tracetium").join("Projects"));
    let p = c.ok("create_project", json!({"name": "Dflt"}));
    assert!(rel
        .join("docs/Tracetium/Projects/Dflt/Dflt.PrjPcb")
        .is_file());
    assert_eq!(
        PathBuf::from(p["project"]["file"].as_str().unwrap()),
        std::path::absolute(rel.join("docs/Tracetium/Projects/Dflt/Dflt.PrjPcb")).unwrap()
    );
    c.app.projects_dir = Some(projects.clone());

    // no projects folder known and no --mcp-root: nothing may be created, and location is required
    let mut bare = Client::new();
    let e = bare.err("create_project", json!({"name": "X"}));
    assert_eq!(e["code"], "invalid", "{e}");
    let e = bare.err(
        "create_project",
        json!({"location": other.display().to_string(), "name": "X"}),
    );
    assert_eq!(e["code"], "not_allowed", "{e}");
    assert!(!other.join("X").exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// Q-400: place_off_sheet_connector places what the click places and tells it from a power port.
#[test]
fn an_off_sheet_connector_is_placed_like_by_the_click() {
    let lib = sample_library("offsheet");
    let prj = PathBuf::from(&lib).with_file_name("Demo.PrjPcb");
    let mut c = Client::new();
    c.ok("open_project", json!({"path": prj.display().to_string()}));
    let r = c.ok(
        "place_off_sheet_connector",
        json!({"document": "Top.SchDoc", "at": pt((6500.0, 2000.0)), "name": "LINK", "style": "Right", "orientation": 90}),
    );
    assert_eq!(r["undo"], "Place Off Sheet Connector");
    assert_eq!(r["object"]["off_sheet_connector"], true);
    assert_eq!(r["object"]["style"], "Right");
    assert_eq!(r["object"]["rotation"], 90);
    let p = c.app.project.as_mut().unwrap();
    let ed = p.editor("Top.SchDoc").unwrap();
    let mut got = ed.sheet.objects.last().unwrap().clone();
    let at = tr_model::units::Point::mil(6500.0, 2000.0);
    let mut want = tr_io_refeda::schdoc::new::off_sheet_connector(at, "LINK", 1, 1);
    for o in [&mut got, &mut want] {
        o.id = tr_model::sch::SchId(0);
        o.props.remove("UniqueID");
    }
    assert_eq!(got, want);
    // a power port says nothing about connectors
    let r = c.ok(
        "place_power_port",
        json!({"document": "Top.SchDoc", "at": pt((7000.0, 2000.0)), "name": "VCC"}),
    );
    assert!(r["object"].get("off_sheet_connector").is_none());
}
