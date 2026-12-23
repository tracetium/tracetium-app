//! Phase 14 (spec R3 §11): `annotate` mode update = the Annotate window through its own model – configuration,
//! Reset All / Reset Duplicates, Update Changes List, Accept Changes, Execute Changes. The proposal and the written
//! designators are the ones the window gives with the same configuration; a dry run writes nothing.

use serde_json::{json, Value};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    /// A new project with two saved sheets, four resistors `R?` in a 2 x 2 grid on each, and a board.
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-annotate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        tr_io_refeda::sample::write_sample_project(&dir.join("lib")).unwrap();
        let lib = dir.join("lib").join("Sample.SchLib").display().to_string();
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        };
        // D-079: the test folder stands in for the application's projects folder
        c.app.projects_dir = Some(dir.clone());
        c.ok(
            "create_project",
            json!({"location": dir.display().to_string(), "name": "A"}),
        );
        for file in [TOP, CHILD] {
            let d = c.ok("add_document", json!({"kind": "schematic"}))["document"].clone();
            c.ok("save", json!({"document": d, "file_name": file}));
            for (x, y) in [(1000, 1000), (3000, 1000), (1000, 3000), (3000, 3000)] {
                c.ok(
                    "place_part",
                    json!({"document": file, "name": "RES", "library": lib, "at": {"x": x, "y": y}}),
                );
            }
        }
        let d = c.ok("add_document", json!({"kind": "pcb"}))["document"].clone();
        c.ok("save", json!({"document": d, "file_name": "Brd.PcbDoc"}));
        c.ok("save", json!({}));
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
}

fn parts(c: &mut Client) -> Vec<(String, u64, String)> {
    let mut v: Vec<(String, u64, String)> = c.ok("list_parts", json!({}))["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["document"].as_str().unwrap().to_string(),
                p["id"].as_u64().unwrap(),
                p["designator"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    v.sort();
    v
}

fn proposal(r: &Value) -> Vec<(String, u64, String)> {
    let mut v: Vec<(String, u64, String)> = r["proposed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["document"].as_str().unwrap().to_string(),
                p["id"].as_u64().unwrap(),
                p["proposed"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    v.sort();
    v
}

/// What the Annotate window proposes on `app` after `set` changed its configuration and Update Changes List.
fn window_proposal(
    app: &mut TracetiumApp,
    set: impl FnOnce(&mut tr_edit::annotate::Settings),
) -> Vec<(String, u64, String)> {
    app.open_annotate();
    let w = app.annotate.as_mut().unwrap();
    set(&mut w.settings);
    w.update_changes();
    let mut v: Vec<(String, u64, String)> = (0..w.parts.len())
        .filter(|&i| w.proposed[i] != w.original[i])
        .map(|i| {
            let a = &w.parts[i];
            let suffix = if a.parts > 1 {
                tr_model::sch::part_suffix(w.proposed[i].part)
            } else {
                String::new()
            };
            (
                w.docs[a.sheet].clone(),
                u64::from(a.component.0),
                format!("{}{suffix}", w.proposed[i].designator),
            )
        })
        .collect();
    v.sort();
    v
}

const TOP: &str = "One.SchDoc";
const CHILD: &str = "Two.SchDoc";

#[test]
fn a_dry_run_is_the_proposal_of_the_annotate_window_and_writes_nothing() {
    let mut c = Client::open("dry");
    c.ok("annotate", json!({"mode": "reset"}));
    let reset = parts(&mut c);
    assert!(reset.iter().all(|p| p.2.contains('?')), "{reset:?}");
    let stored = c.app.annotate_settings.clone();
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let prj_text = std::fs::read(&prj).unwrap();
    let lines = c.app.messages.len();

    let r = c.ok("annotate", json!({"mode": "update", "dry_run": true}));
    assert_eq!(r["dry_run"], true);
    assert_eq!(r["changed"], 0);
    assert_eq!(r["modified"], json!([]));
    assert_eq!(r["designators"], json!([]));
    let got = proposal(&r);
    assert_eq!(r["pending"], got.len());
    assert_eq!(got.len(), reset.len(), "every reset part gets a proposal");
    assert!(got.iter().all(|p| !p.2.contains('?')), "{got:?}");
    assert_eq!(r["configuration"]["order"], "up_then_across");
    assert_eq!(r["configuration"]["sheets"].as_array().unwrap().len(), 2);
    assert_eq!(got.len(), 8);
    // nothing written, no window left, the stored configuration and the project file as they were
    assert_eq!(parts(&mut c), reset);
    assert!(c.app.annotate.is_none() && c.app.annotate_eco.is_none());
    assert_eq!(c.app.annotate_settings, stored);
    assert_eq!(std::fs::read(&prj).unwrap(), prj_text);
    assert_eq!(c.app.messages.len(), lines);
    // the window's own proposal on a second application
    let mut w = Client::open("dry-window");
    w.ok("annotate", json!({"mode": "reset"}));
    assert_eq!(window_proposal(&mut w.app, |_| {}), got);

    // another order of processing numbers the same parts differently – as in the window
    let r2 = c.ok(
        "annotate",
        json!({"mode": "update", "dry_run": true, "order": "across_then_down", "location": "part"}),
    );
    let got2 = proposal(&r2);
    // the window's own model with the same choices (it recollects the places when Location changes)
    let mut w2 = Client::open("dry-window2");
    w2.ok("annotate", json!({"mode": "reset"}));
    w2.app.open_annotate();
    let mut dlg = w2.app.annotate.take().unwrap();
    dlg.settings.order = tr_edit::annotate::Order::AcrossThenDown;
    dlg.settings.location = tr_edit::annotate::LocationOf::Part;
    w2.app.annotate_relocate(&mut dlg);
    dlg.update_changes();
    let mut want: Vec<(String, u64, String)> = (0..dlg.parts.len())
        .filter(|&i| dlg.proposed[i] != dlg.original[i])
        .map(|i| {
            let a = &dlg.parts[i];
            let suffix = if a.parts > 1 {
                tr_model::sch::part_suffix(dlg.proposed[i].part)
            } else {
                String::new()
            };
            (
                dlg.docs[a.sheet].clone(),
                u64::from(a.component.0),
                format!("{}{suffix}", dlg.proposed[i].designator),
            )
        })
        .collect();
    want.sort();
    assert_eq!(got2, want);
    assert_ne!(
        got2, got,
        "the sample's parts are numbered in another order"
    );

    // per sheet: a start index and a suffix on one sheet, the other sheet left out
    let r3 = c.ok(
        "annotate",
        json!({"mode": "update", "dry_run": true, "sheets": [
            {"document": CHILD, "start_index": 100, "suffix": "_X"},
            {"document": TOP, "include": false}]}),
    );
    let got3 = proposal(&r3);
    assert!(!got3.is_empty());
    assert!(got3.iter().all(|p| p.0 == CHILD), "{got3:?}");
    for p in &got3 {
        let digits: String = p.2.chars().filter(char::is_ascii_digit).collect();
        assert!(
            digits.parse::<u32>().unwrap() >= 100 && p.2.contains("_X"),
            "{p:?}"
        );
    }
    let child = &r3["configuration"]["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["document"] == CHILD)
        .unwrap()
        .clone();
    assert_eq!(child["start_index"], 100);
    assert_eq!(child["suffix"], "_X");
    assert_eq!(c.app.annotate_settings, stored, "a dry run stores nothing");
}

#[test]
fn update_writes_the_proposal_like_accept_and_execute_of_the_window() {
    let mut c = Client::open("update");
    c.ok("annotate", json!({"mode": "reset"}));
    let reset = parts(&mut c);
    let prj = c.app.project.as_ref().unwrap().file.clone();
    let args = json!({"mode": "update", "order": "across_then_down",
        "sheets": [{"document": CHILD, "start_index": 100}]});
    let mut dry = args.clone();
    dry["dry_run"] = json!(true);
    let want = proposal(&c.ok("annotate", dry));
    let r = c.ok("annotate", args);
    assert_eq!(r["dry_run"], false);
    assert_eq!(r["changed"], reset.len());
    assert_eq!(r["failed"], json!([]));
    assert_eq!(r["designators"].as_array().unwrap().len(), reset.len());
    let mut modified: Vec<String> = r["modified"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_str().unwrap().to_string())
        .collect();
    modified.sort();
    assert_eq!(modified, [TOP, CHILD]);
    let now = parts(&mut c);
    assert_eq!(now, want, "the sheets hold the proposal of the dry run");
    assert!(now.iter().filter(|p| p.0 == CHILD).all(|p| {
        p.2.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .unwrap()
            >= 100
    }));
    assert!(c.app.annotate.is_none() && c.app.annotate_eco.is_none());
    assert_eq!(
        c.app.messages.last().unwrap(),
        &format!(
            "Annotate Schematics: {} designators changed on 2 sheets (One.SchDoc, Two.SchDoc)",
            reset.len()
        )
    );
    // the configuration is stored like the window stores it: for the session and in the project file
    assert_eq!(
        c.app.annotate_settings.order,
        tr_edit::annotate::Order::AcrossThenDown
    );
    let text = String::from_utf8_lossy(&std::fs::read(&prj).unwrap()).to_string();
    let docs = c.app.schematic_docs();
    let read = tr_ui::annotate::settings_from_project(&text, &docs, &Default::default());
    assert_eq!(read.order, tr_edit::annotate::Order::AcrossThenDown);
    assert_eq!(
        read.sheets
            .iter()
            .find(|s| s.doc == CHILD)
            .unwrap()
            .start_index,
        Some(100)
    );

    // the window on a second application: same configuration, Update, Accept, Execute → the same designators
    let mut w = Client::open("update-window");
    w.ok("annotate", json!({"mode": "reset"}));
    w.app.open_annotate();
    {
        let dlg = w.app.annotate.as_mut().unwrap();
        dlg.settings.order = tr_edit::annotate::Order::AcrossThenDown;
        dlg.settings
            .sheets
            .iter_mut()
            .find(|s| s.doc == CHILD)
            .unwrap()
            .start_index = Some(100);
        dlg.update_changes();
    }
    w.app.annotate_close(true);
    assert_eq!(w.app.annotate_eco_execute(), reset.len());
    w.app.annotate_eco = None;
    assert_eq!(parts(&mut w), now);
    assert_eq!(w.app.messages.last(), c.app.messages.last());

    // one undo step per sheet, with the window's label
    for d in [TOP, CHILD] {
        let u = c.ok("undo", json!({"document": d}));
        assert_eq!(u["undone"], "Annotate Schematics", "{d}");
    }
    assert_eq!(parts(&mut c), reset);
    for d in [TOP, CHILD] {
        c.ok("redo", json!({"document": d}));
    }
    assert_eq!(parts(&mut c), now);

    // nothing left to do: no change order, nothing changed
    let lines = c.app.messages.len();
    let r = c.ok("annotate", json!({"mode": "update"}));
    assert_eq!(r["changed"], 0);
    assert_eq!(r["pending"], 0);
    assert_eq!(r["modified"], json!([]));
    assert_eq!(c.app.messages.len(), lines);
    assert!(c.app.annotate.is_none() && c.app.annotate_eco.is_none());
    // quiet uses the stored order afterwards: reset, quiet = the same numbers again on the sheet without a start index
    c.ok("annotate", json!({"mode": "reset"}));
    c.ok("annotate", json!({"mode": "quiet"}));
    assert_eq!(parts(&mut c), now);

    // Reset All first, then another order: everything is numbered again in one call
    let r = c.ok(
        "annotate",
        json!({"mode": "update", "first": "reset_all", "order": "up_then_across",
            "sheets": [{"document": CHILD, "start_index": 0}]}),
    );
    assert!(r["changed"].as_u64().unwrap() > 0, "{r}");
    let renumbered = parts(&mut c);
    assert_ne!(renumbered, now);
    assert!(renumbered.iter().all(|p| !p.2.contains('?')));
    let mut w2 = Client::open("update-window2");
    w2.ok("annotate", json!({"mode": "reset"}));
    w2.ok("annotate", json!({"mode": "quiet"}));
    assert_eq!(
        renumbered,
        parts(&mut w2),
        "= a fresh quiet run with the default configuration"
    );
}

#[test]
fn what_the_window_would_not_do_is_refused() {
    let mut c = Client::open("refused");
    c.ok("annotate", json!({"mode": "reset"}));
    let reset = parts(&mut c);
    let stored = c.app.annotate_settings.clone();
    for (args, code) in [
        (
            json!({"mode": "quiet", "order": "across_then_down"}),
            "invalid",
        ),
        (json!({"mode": "force", "dry_run": true}), "invalid"),
        (
            json!({"mode": "update", "sheets": [{"document": "Nowhere.SchDoc", "include": false}]}),
            "unknown_document",
        ),
        (
            json!({"mode": "update", "sheets": [{"document": "Brd.PcbDoc", "include": false}]}),
            "wrong_document_kind",
        ),
    ] {
        let e = c.err("annotate", args.clone());
        assert_eq!(e["code"], code, "{args}: {e}");
    }
    assert!(c.app.annotate.is_none(), "a refused call leaves no window");
    assert_eq!(c.app.annotate_settings, stored);
    // the user's own Annotate window is open: the tool waits
    c.app.open_annotate();
    let e = c.err("annotate", json!({"mode": "update"}));
    assert_eq!(e["code"], "busy");
    assert!(c.app.annotate.is_some(), "the user's window is left alone");
    c.app.annotate = None;
    assert_eq!(parts(&mut c), reset);
}
