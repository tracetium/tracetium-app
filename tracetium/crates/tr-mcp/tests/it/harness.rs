//! QUEUE Q-216 ph4 step 4: the read-only tools `harness_library_summary`, `connector_family`, `mating_parts` and
//! `contact_options`. The synthetic KiCad board and library are the files of the Properties test (tr-ui
//! tests/data/hlmate, ui-script hlmate): J1 = SYN-B2 (in the board MPN table), J2 = SYN-NOPE (in no table). Every
//! answer is compared with a direct call of the pure lookup on the same library.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_model::harness_lib::{BoardMpn, Family, HarnessLibrary, Plating, Role};
use tr_model::harness_lookup::{self, LibRef, Wire, DEFAULT_MPN_PARAMS};
use tr_ui::TracetiumApp;

const PRO: &str = include_str!("../../../tr-ui/tests/data/hlmate/demo.kicad_pro");
const PCB: &str = include_str!("../../../tr-ui/tests/data/hlmate/demo.kicad_pcb");
const LIB: &str = include_str!("../../../tr-ui/tests/data/hlmate/Syn.TrHlib");

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
    dir: PathBuf,
}

impl Client {
    /// The project open, `Syn.TrHlib` (inside the project folder) the one library of Preferences when `with_lib`.
    fn new(tag: &str, with_lib: bool) -> Client {
        let dir = temp(tag);
        std::fs::write(dir.join("demo.kicad_pro"), PRO).unwrap();
        std::fs::write(dir.join("demo.kicad_pcb"), PCB).unwrap();
        std::fs::write(dir.join("Syn.TrHlib"), LIB).unwrap();
        let mut app = TracetiumApp::new();
        app.autosave.suspended = true;
        if with_lib {
            app.autosave.prefs.harness_libraries = vec![s(&dir.join("Syn.TrHlib"))];
        }
        app.open_project(&dir.join("demo.kicad_pro")).unwrap();
        app.messages.clear();
        Client {
            app,
            server: Server::new(),
            id: 0,
            dir,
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
        serde_json::from_str(&resp).unwrap()
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args)["result"].clone();
        assert_eq!(r["isError"], false, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn err(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args)["result"].clone();
        assert_eq!(r["isError"], true, "{name}: {r}");
        r["structuredContent"].clone()
    }
    /// The project's files and the library are as written.
    fn unchanged(&self) {
        for (name, text) in [
            ("demo.kicad_pro", PRO),
            ("demo.kicad_pcb", PCB),
            ("Syn.TrHlib", LIB),
        ] {
            assert_eq!(
                std::fs::read_to_string(self.dir.join(name)).unwrap(),
                text,
                "{name}"
            );
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-mcp-harness-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn syn() -> HarnessLibrary {
    HarnessLibrary::from_bytes(LIB.as_bytes()).unwrap()
}

fn mpn_params() -> Vec<String> {
    DEFAULT_MPN_PARAMS.iter().map(|p| p.to_string()).collect()
}

/// The lookup of J1 / J2 as the pure function gives it (their parameters and pad count from demo.kicad_pcb).
fn direct_lookup(lib: &HarnessLibrary, designator: &str) -> harness_lookup::BoardLookup {
    let params: &[(&str, &str)] = match designator {
        "J1" => &[("MPN", "SYN-B2"), ("Manufacturer", "Synthetic")],
        _ => &[("MPN", "SYN-NOPE")],
    };
    let libs = [LibRef {
        name: "Syn.TrHlib",
        lib,
    }];
    harness_lookup::board_lookup(&libs, params.iter().copied(), &mpn_params(), Some(2))
}

#[test]
fn connector_family_and_mating_parts_equal_the_lookups_of_the_library() {
    let mut c = Client::new("family", true);
    let lib = syn();
    let want = direct_lookup(&lib, "J1");
    let m = want.found.as_ref().expect("SYN-B2 is in the table");

    let r = c.ok("connector_family", json!({"designator": "J1"}));
    assert_eq!(r["document"], "demo.kicad_pcb");
    assert_eq!(r["designator"], "J1");
    assert_eq!(r["known"], true, "{r}");
    assert_eq!(
        (&r["mpn"], &r["mpn_parameter"], &r["maker"]),
        (&json!(want.mpn), &json!(want.mpn_param), &json!(want.maker))
    );
    assert_eq!(
        r["family"],
        json!({
            "name": m.facts.family_name,
            "id": m.facts.family.map(|f| f.to_string()),
            "library": "Syn.TrHlib",
            "row": m.row.to_string(),
            "role": "header",
            "positions": 2,
            "rows": 1,
            "keying": "",
        })
    );
    assert_eq!(r["family"]["name"], "SYN-2.54 crimp");
    assert_eq!(r["warnings"], json!(want.warnings));
    assert_eq!(r["notes"], json!(want.notes));
    assert_eq!(r["reason"], json!(want.reason));
    assert_eq!(r["libraries"], json!([s(&c.dir.join("Syn.TrHlib"))]));
    assert_eq!(r["not_read"], json!([]));
    assert_eq!(r["libraries_of_assembly"], Value::Null);

    // the project by its file name and by its path: the same answer
    for project in [
        json!("demo.kicad_pro"),
        json!(s(&c.dir.join("demo.kicad_pro"))),
    ] {
        let again = c.ok(
            "connector_family",
            json!({"project": project, "designator": "J1"}),
        );
        assert_eq!(again, r);
    }

    // every housing judged, as harness_lookup::mating_parts orders and words it
    let libs = [LibRef {
        name: "Syn.TrHlib",
        lib: &lib,
    }];
    let mates = harness_lookup::mating_parts(&libs, &m.facts);
    let r = c.ok("mating_parts", json!({"designator": "J1"}));
    assert_eq!(r["total"], mates.len());
    assert_eq!(r["offered"], 2);
    let got: Vec<(String, String, String)> = r["mates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["mpn"].as_str().unwrap().to_string(),
                x["compat"].as_str().unwrap().to_string(),
                x["reason"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let direct: Vec<(String, String, String)> = mates
        .iter()
        .map(|o| (o.mpn.clone(), o.compat.word().to_string(), o.reason.clone()))
        .collect();
    assert_eq!(got, direct);
    assert_eq!(
        got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(),
        ["SYN-H2", "SYN-H2S", "SYN-H4"]
    );
    assert_eq!(r["mates"][2]["mismatch"], "positions");
    assert_eq!(r["mates"][2]["offered"], false);
    assert_eq!(r["mates"][0]["mismatch"], Value::Null);
    assert_eq!(r["lookup"]["family"]["name"], "SYN-2.54 crimp");
    // paging
    let page = c.ok(
        "mating_parts",
        json!({"designator": "J1", "offset": 1, "limit": 1}),
    );
    assert_eq!(page["total"], 3);
    assert_eq!(page["mates"].as_array().unwrap().len(), 1);
    assert_eq!(page["mates"][0]["mpn"], "SYN-H2S");

    // read-only: no Messages line, no undo step, every file as it was
    assert!(c.app.messages.is_empty(), "{:?}", c.app.messages);
    let p = c.app.project.as_ref().unwrap();
    assert!(!p.is_dirty("demo.kicad_pcb"));
    c.unchanged();
    for name in [
        "harness_library_summary",
        "connector_family",
        "mating_parts",
        "contact_options",
    ] {
        let t = tr_mcp::tools::all()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is not in the tool table"));
        assert!(t.read_only && !t.edits, "{name}");
    }
}

#[test]
fn an_unknown_family_and_an_unknown_designator() {
    let mut c = Client::new("unknown", true);
    let want = direct_lookup(&syn(), "J2");
    assert!(want.found.is_none());
    // a designator in another case finds the one component of that name
    let r = c.ok("connector_family", json!({"designator": "j2"}));
    assert_eq!(r["designator"], "J2");
    assert_eq!(r["known"], false, "{r}");
    assert_eq!(r["family"], Value::Null);
    assert_eq!(r["reason"], json!(want.reason));
    assert_eq!(
        r["reason"],
        "the MPN \"SYN-NOPE\" (parameter \"MPN\") is not in the board MPN table of Syn.TrHlib"
    );
    let r = c.ok("mating_parts", json!({"designator": "J2"}));
    assert_eq!((&r["total"], &r["offered"]), (&json!(0), &json!(0)));
    assert_eq!(r["lookup"]["known"], false);

    let e = c.err("connector_family", json!({"designator": "J9"}));
    assert_eq!(e["code"], "not_found");
    assert_eq!(e["message"], "The board demo.kicad_pcb has no component J9");
    assert!(e["hint"].as_str().unwrap().contains("J1, J2"), "{e}");
    let e = c.err("mating_parts", json!({"designator": "J9"}));
    assert_eq!(e["code"], "not_found");

    // another project than the open one
    let e = c.err(
        "connector_family",
        json!({"project": "other.kicad_pro", "designator": "J1"}),
    );
    assert_eq!(e["code"], "not_found");
    assert!(
        e["message"].as_str().unwrap().contains("is not open"),
        "{e}"
    );
    // a board document that is not one
    let e = c.err(
        "connector_family",
        json!({"designator": "J1", "document": "nope.kicad_pcb"}),
    );
    assert_eq!(e["code"], "unknown_document");
    c.unchanged();
}

#[test]
fn without_a_library_in_use_the_tools_say_so() {
    let mut c = Client::new("none", false);
    for (name, args) in [
        ("connector_family", json!({"designator": "J1"})),
        ("mating_parts", json!({"designator": "J1"})),
        (
            "contact_options",
            json!({"housing_mpn": "SYN-H2", "wire_um2": 300000, "insulation": 1.2}),
        ),
    ] {
        let e = c.err(name, args);
        assert_eq!(e["code"], "not_found", "{name}");
        assert_eq!(e["message"], "No harness library is in use", "{name}");
        assert!(
            e["hint"].as_str().unwrap().contains("Harness Libraries"),
            "{name}"
        );
    }
    // without an open project there is no board
    let mut bare = Client::new("bare", true);
    bare.app.project = None;
    let e = bare.err("connector_family", json!({"designator": "J1"}));
    assert_eq!(e["code"], "no_project");
}

#[test]
fn a_missing_library_is_named_and_the_lookups_continue() {
    let mut c = Client::new("missing", true);
    let gone = s(&c.dir.join("Gone.TrHlib"));
    c.app
        .autosave
        .prefs
        .harness_libraries
        .insert(0, gone.clone());
    let r = c.ok("connector_family", json!({"designator": "J1"}));
    assert_eq!(r["known"], true);
    assert_eq!(r["family"]["library"], "Syn.TrHlib");
    let not_read = r["not_read"].as_array().unwrap();
    assert_eq!(not_read.len(), 1, "{r}");
    let line = not_read[0].as_str().unwrap();
    assert!(
        line.starts_with("harness library ") && line.contains("Gone.TrHlib"),
        "{line}"
    );
    // the summary of the missing file: in use, but not read
    let e = c.err("harness_library_summary", json!({"path": gone}));
    assert_eq!(e["code"], "failed");
    assert!(e["message"].as_str().unwrap().contains("not read"), "{e}");
    // no Messages line from a tool
    assert!(c.app.messages.is_empty(), "{:?}", c.app.messages);
}

#[test]
fn contact_options_equal_the_contact_filter() {
    let mut c = Client::new("contacts", true);
    let lib = syn();
    let h = lib.housings.iter().find(|h| h.mpn == "SYN-H2").unwrap();
    let cases = [
        (300_000_u64, 1.2_f64, None),
        (100_000, 1.2, None),
        (300_000, 1.7, None),
        (300_000, 1.2, Some("Au")),
    ];
    for (area, ins, plating) in cases {
        let mut args = json!({"housing_mpn": "syn-h2", "wire_um2": area, "insulation": ins});
        if let Some(p) = plating {
            args["mate_plating"] = json!(p);
        }
        let r = c.ok("contact_options", args.clone());
        let want = harness_lookup::contact_options(
            &lib,
            h,
            Wire {
                area_um2: area,
                insulation: tr_model::units::mm(ins),
            },
            plating.and_then(Plating::from_word),
        );
        assert_eq!(r["housing"]["mpn"], "SYN-H2", "{args}");
        assert_eq!(r["housing"]["library"], "Syn.TrHlib");
        let fits: Vec<(String, Option<String>)> = want
            .fits
            .iter()
            .map(|f| (f.mpn.clone(), f.warning.clone()))
            .collect();
        let got: Vec<(String, Option<String>)> = r["fits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["mpn"].as_str().unwrap().to_string(),
                    f["warning"].as_str().map(str::to_string),
                )
            })
            .collect();
        assert_eq!(got, fits, "{args}");
        let rejected: Vec<Value> = want
            .rejected
            .iter()
            .map(|x| json!({"id": x.id.to_string(), "mpn": x.mpn, "reason": x.reason}))
            .collect();
        assert_eq!(r["rejected"], json!(rejected), "{args}");
        assert_eq!(r["reason"], json!(want.reason), "{args}");
    }
    let r = c.ok(
        "contact_options",
        json!({"housing_mpn": "SYN-H2", "wire_um2": 100000, "insulation": 1.2}),
    );
    assert_eq!(r["fits"], json!([]));
    assert_eq!(
        r["rejected"][0]["reason"],
        "wire 0.1 mm² is below the contact's minimum 0.2 mm²"
    );
    let r = c.ok(
        "contact_options",
        json!({"housing_mpn": "SYN-H2", "wire_um2": 300000, "insulation": 1.2, "mate_plating": "Au"}),
    );
    assert_eq!(
        r["fits"][0]["warning"],
        "mixed plating: Sn contact against a Au mate"
    );

    // an MPN no library holds
    let e = c.err(
        "contact_options",
        json!({"housing_mpn": "SYN-X9", "wire_um2": 300000, "insulation": 1.2}),
    );
    assert_eq!(e["code"], "not_found");
    assert_eq!(
        e["message"],
        "No housing \"SYN-X9\" in the harness libraries in use"
    );
    // no wire, no default gauge: the call is refused before it runs
    for args in [
        json!({"housing_mpn": "SYN-H2", "insulation": 1.2}),
        json!({"housing_mpn": "SYN-H2", "wire_um2": 300000}),
        json!({"housing_mpn": "SYN-H2", "wire_um2": 0, "insulation": 1.2}),
        json!({"housing_mpn": "SYN-H2", "wire_um2": 300000, "insulation": 0}),
    ] {
        let v = c.tool("contact_options", args.clone());
        assert!(v.get("error").is_some(), "{args}: {v}");
    }
    c.unchanged();
}

#[test]
fn the_summary_reads_only_libraries_in_use_or_inside_the_project() {
    let mut c = Client::new("summary", true);
    let lib = syn();
    let path = s(&c.dir.join("Syn.TrHlib"));
    let r = c.ok("harness_library_summary", json!({"path": path}));
    assert_eq!(r["in_use"], true, "{r}");
    assert_eq!(r["position"], 1);
    assert_eq!(r["id"], lib.id.to_string());
    assert_eq!(r["name"], "Syn");
    assert_eq!(
        r["counts"],
        json!({"families": 1, "housings": 3, "contacts": 1, "board_mpns": 1})
    );
    assert_eq!(r["families"][0]["name"], "SYN-2.54 crimp");
    assert_eq!(r["families"][0]["pitch_mm"], 2.54);
    assert_eq!(r["incomplete"], json!([]));

    // inside the project folder, not in use (relative to the project folder)
    c.app.autosave.prefs.harness_libraries.clear();
    let r = c.ok("harness_library_summary", json!({"path": "Syn.TrHlib"}));
    assert_eq!(
        (&r["in_use"], &r["position"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(r["name"], "Syn");

    // outside both: refused, the file is not read
    let other = temp("summary-outside");
    let outside = other.join("Other.TrHlib");
    std::fs::write(&outside, LIB).unwrap();
    for p in [s(&outside), "../x/Other.TrHlib".to_string()] {
        let e = c.err("harness_library_summary", json!({"path": p}));
        assert_eq!(e["code"], "not_allowed", "{p}: {e}");
    }
    // the same file is readable once it is in use
    c.app.autosave.prefs.harness_libraries = vec![s(&outside)];
    let r = c.ok("harness_library_summary", json!({"path": s(&outside)}));
    assert_eq!(r["in_use"], true);
    // not a harness library
    let e = c.err(
        "harness_library_summary",
        json!({"path": s(&c.dir.join("demo.kicad_pcb"))}),
    );
    assert_eq!(e["code"], "invalid");
    // a broken library inside the folder: the reader's error
    std::fs::write(c.dir.join("Broken.TrHlib"), "{ not a library").unwrap();
    let e = c.err("harness_library_summary", json!({"path": "Broken.TrHlib"}));
    assert_eq!(e["code"], "failed");
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn the_open_assemblys_own_libraries_come_first() {
    let mut c = Client::new("assembly", true);
    // Own.TrHlib holds SYN-B2 too, in another family; the assembly lists it
    let mut ids = tr_model::our_id::SeededIds::new(216);
    let mut own = HarnessLibrary::new("Own", &mut ids);
    let mut fam = Family::new(&mut ids);
    fam.name = "OWN-2.54".into();
    fam.maker = "Synthetic".into();
    fam.pitch = tr_model::units::mm(2.54);
    fam.source = "measured".into();
    let mut row = BoardMpn::new(&mut ids);
    row.mpn = "SYN-B2".into();
    row.family = Some(fam.id);
    row.role = Some(Role::Header);
    row.positions = 2;
    row.source = "measured".into();
    own.families.push(fam);
    own.board_mpns.push(row);
    std::fs::write(c.dir.join("Own.TrHlib"), own.to_text().unwrap()).unwrap();
    let mut asm = tr_model::assembly::Assembly::new("Box", &mut ids).unwrap();
    asm.set_harness_libraries(&["Own.TrHlib"]).unwrap();
    let key = s(&c.dir.join("Box.TrMbd"));
    c.app.assembly_docs.insert(
        key.clone(),
        tr_ui::assembly_doc::AssemblyDoc::new(c.dir.join("Box.TrMbd"), asm),
    );

    let r = c.ok("connector_family", json!({"designator": "J1"}));
    assert_eq!(r["libraries_of_assembly"], key.as_str());
    assert_eq!(
        r["libraries"],
        json!([s(&c.dir.join("Own.TrHlib")), s(&c.dir.join("Syn.TrHlib"))])
    );
    assert_eq!(r["family"]["name"], "OWN-2.54", "{r}");
    assert_eq!(r["family"]["library"], "Own.TrHlib");
    assert_eq!(
        r["notes"],
        json!(["\"SYN-B2\" is also in Syn.TrHlib; Own.TrHlib is listed first and wins"])
    );
    // the assembly's library is in use: its summary is position 1
    let r = c.ok(
        "harness_library_summary",
        json!({"path": s(&c.dir.join("Own.TrHlib"))}),
    );
    assert_eq!((&r["in_use"], &r["position"]), (&json!(true), &json!(1)));
}
