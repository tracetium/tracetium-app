//! Phase 21 (spec R3 §11): `set_polygon_pour` = the Properties form of the selected polygon pours. Every given field
//! is the form's own change (`tr_ui::pour_edit::PourProp`) – one undo step with the form's label, in the form's
//! order; a refused call changes nothing; `get_board` reads the settings back.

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
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-pourprops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        Client::reopen(&prj)
    }
    fn reopen(prj: &std::path::Path) -> Client {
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
        r["structuredContent"].clone()
    }
    fn err(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert_eq!(r["isError"], true, "{name}: {r}");
        r["structuredContent"].clone()
    }
    fn loaded(&self) -> &tr_ui::project::LoadedBoard {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn board(&self) -> &tr_model::Board {
        self.loaded().board()
    }
    fn revision(&self) -> u64 {
        self.loaded().ed.revision
    }
    fn depth(&self) -> usize {
        self.loaded().ed.undo_depth()
    }
    /// A GND pour over most of the top layer; its id and its json.
    fn pour(&mut self) -> (u64, Value) {
        let r = self.ok(
            "place_polygon_pour",
            json!({"layer": "Top Layer", "net": "GND", "points": rect(2.0, 2.0, 38.0, 28.0)}),
        );
        (r["id"].as_u64().unwrap(), r["object"].clone())
    }
    fn polygon(&mut self, id: u64) -> Value {
        self.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["id"] == id)
            .unwrap_or_else(|| panic!("no polygon {id}"))
            .clone()
    }
}

const PCB: &str = "Demo.PcbDoc";

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Value {
    json!([{"x": x1, "y": y1}, {"x": x2, "y": y1}, {"x": x2, "y": y2}, {"x": x1, "y": y2}])
}

fn grid(mm: f64) -> tr_model::Coord {
    tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(mm)))
}

fn fields(r: &Value) -> Vec<(String, String)> {
    r["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["field"].as_str().unwrap().to_string(),
                s["undo"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Acceptance 1: a solid pour becomes a hatched one in one call – four undo steps with the form's labels, less
/// copper, the values read back; four undos restore the solid pour.
#[test]
fn a_solid_pour_is_hatched_in_one_call_and_every_field_is_one_undo_step() {
    let mut c = Client::open("hatch");
    let (id, o) = c.pour();
    assert_eq!(o["settings"]["fill_mode"], "solid", "{o}");
    assert_eq!(o["settings"]["pour_over"], "all_same_net_objects");
    assert_eq!(o["auto_naming"], true);
    assert!(
        o["settings"].get("track_width").is_none(),
        "a solid pour has no tracks"
    );
    let solid = o["copper_area_mm2"].as_f64().unwrap();
    let (fill0, settings0) = {
        let g = c.board().polygon(tr_model::PolygonId(id)).unwrap();
        (g.fill.clone(), g.settings)
    };
    let depth = c.depth();
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "hatch_mode": "horizontal", "grid_size": 1.5, "track_width": 0.3,
            "fill_mode": "hatched"}),
    );
    assert_eq!(
        fields(&r),
        [
            ("fill_mode", "Change Polygon Fill Mode"),
            ("track_width", "Change Polygon Track Width"),
            ("grid_size", "Change Polygon Grid Size"),
            ("hatch_mode", "Change Polygon Hatch Mode"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string())),
        "the form's order, whatever the order of the arguments"
    );
    assert_eq!(r["unchanged"], json!([]));
    assert_eq!(r["undo"], "Change Polygon Hatch Mode");
    assert_eq!(r["modified"], json!([PCB]));
    assert_eq!(c.depth(), depth + 4);
    let g = &r["polygons"][0];
    assert_eq!(
        g["settings"]["fill_mode"], "hatched",
        "the answer lists the pour as get_board does: {g}"
    );
    let back = c.polygon(id);
    assert_eq!(&back, g);
    let s = &back["settings"];
    assert_eq!(s["hatch_mode"], "horizontal");
    assert_eq!(s["grid_size"], 1.5);
    assert_eq!(s["track_width"], 0.3);
    let hatched = back["copper_area_mm2"].as_f64().unwrap();
    assert!(
        hatched > 1.0 && hatched < solid * 0.6,
        "tracks 0.3 mm every 1.5 mm: {hatched} mm² of {solid} mm² solid"
    );
    // the pour is the selection, as if the user had opened its Properties
    assert_eq!(
        c.app.project.as_ref().unwrap().board_selection[PCB],
        vec![tr_model::ObjectId::from(tr_model::PolygonId(id))]
    );
    // the same values the form's own change writes
    {
        use tr_ui::pour_edit::{set_prop, FillKind, PourProp};
        let mut w = Client::open("hatch-window");
        let (wid, _) = w.pour();
        let wid = tr_model::PolygonId(wid);
        let Some(Ok(lb)) = w.app.project.as_mut().unwrap().boards.get_mut(PCB) else {
            panic!()
        };
        for p in [
            PourProp::FillMode(FillKind::Hatched),
            // a typed length goes onto the file's grid, in the form and in the tool
            PourProp::TrackWidth(grid(0.3)),
            PourProp::GridSize(grid(1.5)),
            PourProp::HatchMode(tr_model::HatchMode::Horizontal),
        ] {
            set_prop(lb, true, &[wid], &p);
        }
        let (a, b) = (
            c.board().polygon(tr_model::PolygonId(id)).unwrap(),
            w.board().polygon(wid).unwrap(),
        );
        assert_eq!(a.settings, b.settings);
        assert_eq!(a.fill, b.fill);
    }
    // four undos: the solid pour with its copper
    for label in [
        "Change Polygon Hatch Mode",
        "Change Polygon Grid Size",
        "Change Polygon Track Width",
        "Change Polygon Fill Mode",
    ] {
        assert_eq!(c.ok("undo", json!({"document": PCB}))["undone"], label);
    }
    let g = c.board().polygon(tr_model::PolygonId(id)).unwrap();
    assert_eq!(g.settings, settings0);
    assert_eq!(g.fill, fill0);
    assert_eq!(c.polygon(id)["copper_area_mm2"], solid);
}

/// Acceptance 2: the tick boxes and widths of section FILL are read back; the same call again makes no step.
#[test]
fn the_fill_settings_are_read_back_and_an_unchanged_value_makes_no_step() {
    let mut c = Client::open("fill");
    let (id, _) = c.pour();
    let args = json!({"ids": [id], "pour_over": "none", "necks_obey_rules": true,
        "remove_islands_less_than": 2.5, "arc_approximation": 0.02, "remove_dead_copper": false});
    let r = c.ok("set_polygon_pour", args.clone());
    assert_eq!(
        fields(&r),
        [
            ("pour_over", "Change Pour Over"),
            ("remove_dead_copper", "Change Remove Dead Copper"),
            ("remove_islands_less_than", "Change Remove Islands"),
            ("necks_obey_rules", "Change Remove Necks"),
            ("arc_approximation", "Change Arc Approximation"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    let s = c.polygon(id)["settings"].clone();
    assert_eq!(s["pour_over"], "none");
    assert_eq!(s["necks_obey_rules"], true);
    assert_eq!(s["remove_dead_copper"], false);
    assert_eq!(s["arc_approximation"], 0.02);
    let isl = s["remove_islands_less_than"].as_f64().unwrap();
    assert!(
        (isl - 2.5).abs() < 0.001,
        "stored in whole file units²: {isl}"
    );
    // Obey Rules: the width is the Min Width of the Width rule of the pour's net
    let rules = c.ok("get_rules", json!({"document": PCB}));
    let min_width = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "Width")
        .find_map(|r| {
            r["fields"]
                .as_array()?
                .iter()
                .find(|f| f["field"] == "MINLIMIT")?["value"]
                .as_f64()
        })
        .unwrap_or_else(|| panic!("no Width rule in {rules}"));
    assert_eq!(s["remove_necks_less_than"], min_width, "{s}");
    // a typed neck width is refused while the rule gives it
    let (rev, depth) = (c.revision(), c.depth());
    let e = c.err(
        "set_polygon_pour",
        json!({"ids": [id], "remove_necks_less_than": 0.4}),
    );
    assert_eq!(e["code"], "invalid");
    assert!(e["message"].as_str().unwrap().contains("Obey Rules"), "{e}");
    // the same call again: every field unchanged, no undo step
    let r = c.ok("set_polygon_pour", args);
    assert_eq!(r["steps"], json!([]));
    assert_eq!(
        r["unchanged"],
        json!([
            "pour_over",
            "remove_dead_copper",
            "remove_islands_less_than",
            "necks_obey_rules",
            "arc_approximation"
        ])
    );
    assert_eq!(r["modified"], json!([]));
    assert_eq!((c.revision(), c.depth()), (rev, depth));
    // Obey Rules off in the same call: the typed width is taken
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "remove_necks_less_than": 0.4, "necks_obey_rules": false}),
    );
    assert_eq!(
        fields(&r).iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
        ["necks_obey_rules", "remove_necks_less_than"]
    );
    let s = c.polygon(id)["settings"].clone();
    assert_eq!(s["remove_necks_less_than"], 0.4);
    assert_eq!(s["necks_obey_rules"], false);
}

/// Acceptance 3: net, layer, Auto Naming and the name.
#[test]
fn net_layer_and_name_follow_the_form() {
    let mut c = Client::open("net");
    let (id, o) = c.pour();
    assert_eq!(o["name"], "GND_L01_P000");
    // No Net: Auto Naming renames
    let r = c.ok("set_polygon_pour", json!({"ids": [id], "net": ""}));
    assert_eq!(
        fields(&r),
        [("net".to_string(), "Change Polygon Net".to_string())]
    );
    let g = c.polygon(id);
    assert_eq!(g["net"], Value::Null);
    assert_ne!(g["name"], "GND_L01_P000", "{g}");
    assert!(g["name"].as_str().unwrap().contains("_L01_P"), "{g}");
    // the copper moves to the other side
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "net": "gnd", "layer": "Bottom Layer"}),
    );
    assert_eq!(r["steps"].as_array().unwrap().len(), 2);
    let g = c.polygon(id);
    assert_eq!(g["net"], "GND", "a net is found whatever its case");
    assert_eq!(g["layer"], "Bottom Layer");
    assert!(g["name"].as_str().unwrap().starts_with("GND_L"), "{g}");
    assert!(!g["name"].as_str().unwrap().starts_with("GND_L01"), "{g}");
    assert_eq!(g["poured"], true);
    // the name cannot be typed while Auto Naming is on …
    let rev = c.revision();
    let e = c.err("set_polygon_pour", json!({"ids": [id], "name": "PLANE"}));
    assert_eq!(e["code"], "invalid");
    assert!(
        e["message"].as_str().unwrap().contains("Auto Naming"),
        "{e}"
    );
    assert_eq!(c.revision(), rev);
    // … and is taken in the call that switches it off
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "name": " PLANE ", "auto_naming": false}),
    );
    assert_eq!(
        fields(&r),
        [
            ("auto_naming", "Change Polygon Auto Naming"),
            ("name", "Rename Polygon")
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    let g = c.polygon(id);
    assert_eq!(g["name"], "PLANE");
    assert_eq!(g["auto_naming"], false);
    // a typed name stays when the net changes
    c.ok("set_polygon_pour", json!({"ids": [id], "net": "SIG"}));
    assert_eq!(c.polygon(id)["name"], "PLANE");
    // the two state boxes are plain edits
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "locked": true, "ignore_online_drc": true}),
    );
    assert_eq!(
        fields(&r),
        [
            ("locked", "Change Polygon Locked"),
            ("ignore_online_drc", "Change Polygon Ignore Violations")
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    let g = c.polygon(id);
    assert_eq!(
        (&g["locked"], &g["ignore_online_drc"]),
        (&json!(true), &json!(true))
    );
}

/// Acceptance 4: Shelve takes the copper away, Restore pours the same copper again.
#[test]
fn a_pour_is_shelved_and_restored() {
    let mut c = Client::open("shelve");
    let (id, o) = c.pour();
    let area = o["copper_area_mm2"].as_f64().unwrap();
    let r = c.ok("set_polygon_pour", json!({"ids": [id], "shelved": true}));
    assert_eq!(
        fields(&r),
        [("shelved".to_string(), "Shelve Polygon".to_string())]
    );
    let g = c.polygon(id);
    assert_eq!(g["shelved"], true);
    assert_eq!(g["poured"], false);
    assert_eq!(g["copper_regions"], 0);
    let r = c.ok("set_polygon_pour", json!({"ids": [id], "shelved": false}));
    assert_eq!(r["undo"], "Restore Polygon");
    let g = c.polygon(id);
    assert_eq!(g["shelved"], false);
    assert_eq!(g["poured"], true);
    assert_eq!(g["copper_area_mm2"], area);
}

/// Acceptance 5: what the form does not offer is refused before anything is written.
#[test]
fn a_refused_call_changes_nothing() {
    let mut c = Client::open("refuse");
    let (id, _) = c.pour();
    let (id2, _) = {
        let r = c.ok(
            "place_polygon_pour",
            json!({"layer": "Bottom Layer", "net": "GND", "points": rect(2.0, 2.0, 20.0, 20.0)}),
        );
        (r["id"].as_u64().unwrap(), ())
    };
    let (rev, depth) = (c.revision(), c.depth());
    for (args, code, word) in [
        (json!({"ids": [id]}), "invalid", "at least one field"),
        (
            json!({"ids": [999999], "locked": true}),
            "not_found",
            "999999",
        ),
        (
            json!({"ids": [id], "net": "NO_SUCH_NET"}),
            "not_found",
            "NO_SUCH_NET",
        ),
        (
            json!({"ids": [id], "layer": "Top Overlay"}),
            "not_found",
            "copper layer",
        ),
        // the first field alone would be fine: nothing of the call is written
        (
            json!({"ids": [id], "pour_over": "none", "track_width": 0.3}),
            "invalid",
            "solid",
        ),
        (json!({"ids": [id], "grid_size": 1.0}), "invalid", "hatched"),
        (
            json!({"ids": [id], "hatch_mode": "45"}),
            "invalid",
            "hatched",
        ),
        (
            json!({"ids": [id], "fill_mode": "outline_only", "hatch_mode": "45"}),
            "invalid",
            "hatched",
        ),
        (
            json!({"ids": [id, id2], "auto_naming": false, "name": "A"}),
            "invalid",
            "ONE",
        ),
        (
            json!({"ids": [id], "auto_naming": false, "name": "A|B"}),
            "invalid",
            "`|`",
        ),
        (
            json!({"ids": [id], "auto_naming": false, "name": "   "}),
            "invalid",
            "not empty",
        ),
        (
            json!({"ids": [id], "fill_mode": "hatched", "track_width": 0.000001}),
            "invalid",
            "track_width",
        ),
    ] {
        let e = c.err("set_polygon_pour", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains(word)
                || e["hint"].as_str().unwrap_or_default().contains(word),
            "{args}: {e}"
        );
        assert_eq!((c.revision(), c.depth()), (rev, depth), "{args}");
    }
    // the schema refuses a value outside the lists before the tool runs
    for args in [
        json!({"ids": [id], "fill_mode": "dotted"}),
        json!({"ids": [id], "track_width": 0}),
        json!({"ids": [], "locked": true}),
        json!({"ids": [id], "colour": "red"}),
    ] {
        c.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": c.id, "method": "tools/call",
            "params": {"name": "set_polygon_pour", "arguments": args}});
        let resp = c.server.handle(&mut c.app, &line.to_string()).unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(v["error"]["code"], -32602, "{args}: {v}");
        assert_eq!(c.revision(), rev, "{args}");
    }
    // two pours at once: one step for both
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id, id2], "remove_dead_copper": false}),
    );
    assert_eq!(r["polygons"].as_array().unwrap().len(), 2);
    assert_eq!(c.depth(), depth + 1);
    assert_eq!(c.polygon(id2)["settings"]["remove_dead_copper"], false);
}

/// Acceptance 6: what the board file holds survives save and reopen; what it cannot hold yet makes File › Save
/// refuse with the reason, and the value set back saves again. Q-121 part 2: a hatched pour is saved; Q-440: so
/// is a shelved pour with a net.
#[test]
fn solid_hatched_and_shelved_pours_are_saved() {
    let mut c = Client::open("save");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let (id, _) = c.pour();
    c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "pour_over": "same_net_polygons_only", "necks_obey_rules": true,
            "remove_islands_less_than": 1.25, "arc_approximation": 0.02}),
    );
    let want = c.polygon(id);
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client::reopen(&prj);
    let back = d.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == want["name"])
        .unwrap_or_else(|| panic!("the pour {} is not in the saved board", want["name"]))
        .clone();
    for k in [
        "fill_mode",
        "pour_over",
        "necks_obey_rules",
        "remove_necks_less_than",
        "remove_islands_less_than",
        "arc_approximation",
        "remove_dead_copper",
    ] {
        assert_eq!(back["settings"][k], want["settings"][k], "{k}");
    }
    // File › Save reads the board anew: the pour has a new id
    let id = c.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == want["name"])
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // Q-121 part 2: a hatched pour is saved (as its tracks, N-051) and reopens hatched
    c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "fill_mode": "hatched"}),
    );
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client::reopen(&prj);
    let back = d.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == want["name"])
        .unwrap_or_else(|| {
            panic!(
                "the hatched pour {} is not in the saved board",
                want["name"]
            )
        })
        .clone();
    assert_eq!(back["settings"]["fill_mode"], json!("hatched"), "{back}");
    // Q-440: a shelved pour with a net is saved and reopens shelved, on the same net
    let id = c.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == want["name"])
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    c.ok("set_polygon_pour", json!({"ids": [id], "shelved": true}));
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client::reopen(&prj);
    let back = d.ok("get_board", json!({"document": PCB, "part": "polygons"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == want["name"])
        .unwrap_or_else(|| {
            panic!(
                "the shelved pour {} is not in the saved board",
                want["name"]
            )
        })
        .clone();
    assert_eq!(back["net"], want["net"], "{back}");
    assert_eq!(back["shelved"], json!(true), "{back}");
    let id = back["id"].as_u64().unwrap();
    // restored: saved again
    c.ok("set_polygon_pour", json!({"ids": [id], "shelved": false}));
    let saved = c.ok("save", json!({"document": PCB}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
}

/// With Tools › PCB Preferences › Repour Polygons After Modification off the copper stays and the pour waits.
#[test]
fn automatic_repour_off_leaves_the_copper_and_lists_the_pour_as_modified() {
    let mut c = Client::open("norepour");
    let (id, o) = c.pour();
    c.app.board_defaults.no_auto_repour = true;
    let r = c.ok(
        "set_polygon_pour",
        json!({"ids": [id], "fill_mode": "hatched"}),
    );
    assert_eq!(r["modified_pours"], json!([id]));
    assert_eq!(
        r["polygons"][0]["copper_area_mm2"], o["copper_area_mm2"],
        "the old copper until repour"
    );
    let p = c.ok("repour", json!({"which": "modified"}));
    assert!(
        p["polygons"][0]["copper_area_mm2"].as_f64().unwrap()
            < o["copper_area_mm2"].as_f64().unwrap(),
        "{p}"
    );
}
