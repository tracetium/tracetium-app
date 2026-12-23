//! Phase 7 (spec R3 §3 "grows with the heavy-block items", after Q-044): `update_pcb` = Design › Update PCB Document.
//! The tool opens the Engineering Change Order window's own state, runs its Validate Changes and Execute Changes and
//! closes it again: the same rows, the same single undo step and the same Messages lines as the window; a dry run and
//! a refused call change nothing and leave no window behind.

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
        let dir = std::env::temp_dir().join(format!("tr-mcp-eco-{name}-{}", std::process::id()));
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
    fn board(&self) -> &tr_model::Board {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.board(),
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn revision(&self) -> u64 {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.ed.revision,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    fn undo_depth(&mut self) -> usize {
        let p = self.app.project.as_mut().unwrap();
        p.board_editor(PCB).unwrap().undo_depth()
    }
    /// Two more resistors from the sample library on the child sheet, numbered by Annotate: R2 and R3.
    fn two_new_parts(&mut self) {
        for x in [3000.0, 4000.0] {
            let r = self.ok(
                "place_part",
                json!({"document": CHILD, "name": "RES", "at": {"x": x, "y": 4000.0}}),
            );
            assert_eq!(r["undo"], "Place Part RES");
        }
        let a = self.ok("annotate", json!({"mode": "quiet"}));
        assert_eq!(a["changed"], 2, "{a}");
    }
}

const PCB: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn rows(r: &Value) -> Vec<String> {
    r["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "{} {}",
                c["action"].as_str().unwrap(),
                c["object"].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn a_project_in_sync_has_no_differences_and_no_window() {
    let mut c = Client::open("sync");
    let rev = {
        c.ok("get_board", json!({"document": PCB}));
        c.revision()
    };
    for dry in [true, false] {
        let r = c.ok("update_pcb", json!({"dry_run": dry}));
        assert_eq!(r["differences"], 0, "{r}");
        assert_eq!(r["changes"], json!([]));
        assert_eq!(r["modified"], json!([]));
        assert!(r["undo"].is_null());
        assert!(
            r["message"]
                .as_str()
                .unwrap()
                .starts_with("Update PCB Document Demo.PcbDoc: no differences"),
            "{r}"
        );
    }
    assert!(c.app.eco.is_none());
    assert_eq!(c.revision(), rev);
}

#[test]
fn a_dry_run_lists_and_validates_the_window_s_rows_and_changes_nothing() {
    let mut c = Client::open("dry");
    c.two_new_parts();
    c.ok("get_board", json!({"document": PCB}));
    let (rev, depth, messages) = (c.revision(), c.undo_depth(), c.app.messages.len());
    let r = c.ok("update_pcb", json!({"dry_run": true}));
    // the rows of the window, in its order
    assert_eq!(
        c.app.open_eco(PCB),
        Some(r["total"].as_u64().unwrap() as usize)
    );
    let w = c.app.eco.take().unwrap();
    let want: Vec<String> = w
        .list
        .changes
        .iter()
        .map(|x| format!("{} {}", x.kind.action(), x.kind.object()))
        .collect();
    assert_eq!(rows(&r), want);
    assert!(
        want.contains(&"Add R2 (R0603)".to_string())
            && want.contains(&"Add R3 (R0603)".to_string()),
        "{want:?}"
    );
    let n = want.len();
    assert_eq!(r["differences"], n);
    assert_eq!(r["dry_run"], true);
    assert_eq!(r["executed"], false);
    assert_eq!(r["done"], 0);
    assert_eq!(r["would_run"], n);
    assert_eq!(r["failed_checks"], 0);
    assert_eq!(r["placed"], json!([]));
    assert!(r["undo"].is_null());
    assert_eq!(r["modified"], json!([]));
    for row in r["changes"].as_array().unwrap() {
        assert_eq!(row["check"], "passed", "{row}");
        assert!(row["done"].is_null());
        assert_eq!(row["enabled"], true);
        assert_eq!(row["will_run"], true);
    }
    let groups: Vec<&str> = r["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    assert_eq!(groups[0], "Add Components");
    assert_eq!(r["groups"][0]["changes"], 2);
    // paging of the rows
    let page = c.ok(
        "update_pcb",
        json!({"dry_run": true, "offset": 1, "limit": 1}),
    );
    assert_eq!(page["total"], n);
    assert_eq!(rows(&page), [want[1].clone()]);
    assert_eq!(page["list"], r["list"], "the same list has the same name");
    // nothing changed, nothing stays open
    assert!(c.app.eco.is_none());
    assert_eq!(c.revision(), rev);
    assert_eq!(c.undo_depth(), depth);
    assert!(c.board().component_by_designator("R2").is_none());
    assert_eq!(
        c.app.messages.len(),
        messages,
        "a dry run writes no Messages line"
    );
}

#[test]
fn execute_is_one_undo_step_like_the_window_saved_and_in_sync_again() {
    let mut c = Client::open("run");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    c.two_new_parts();
    c.ok("get_board", json!({"document": PCB}));
    let depth = c.undo_depth();
    let comps = c.board().components().len();

    // the window's own result on a second application with the same edits
    let mut win = Client::open("run-window");
    win.two_new_parts();
    assert!(win.app.open_eco(PCB).is_some());
    win.app.eco_validate();
    let done_window = win.app.eco_execute();
    win.app.eco_close();
    assert!(done_window > 0);

    let r = c.ok("update_pcb", json!({}));
    assert_eq!(r["done"], done_window, "{r}");
    assert_eq!(r["executed"], true);
    assert_eq!(r["undo"], "Update PCB Document");
    assert_eq!(r["modified"], json!([PCB]));
    for row in r["changes"].as_array().unwrap() {
        assert_eq!(row["done"], "passed", "{row}");
    }
    assert_eq!(c.undo_depth(), depth + 1, "ONE undo step");
    assert!(c.app.eco.is_none(), "the window does not stay open");
    assert_eq!(c.board().components().len(), comps + 2);
    // the same board as the window makes
    // (a placed part's unique id is drawn anew in every application, so the schematic links are left out)
    let facts = |b: &tr_model::Board| -> Vec<String> {
        b.components()
            .iter()
            .map(|x| {
                let pads: Vec<String> = b
                    .pads_of(x.id)
                    .map(|p| format!("{}={:?}@{:?}", p.name, b.net_name(p.net), p.position))
                    .collect();
                format!(
                    "{} {} {} {:?} {} {:?} {pads:?}",
                    x.designator, x.footprint, x.comment, x.position, x.rotation, x.side
                )
            })
            .collect()
    };
    assert_eq!(facts(c.board()), facts(win.board()));
    assert_eq!(c.board().nets().len(), win.board().nets().len());
    assert_eq!(c.board().tracks().len(), win.board().tracks().len());
    assert_eq!(c.board().texts().len(), win.board().texts().len());
    // the placed parts come back with their position, right of the outline, and are the selection
    let placed = r["placed"].as_array().unwrap();
    let names: Vec<&str> = placed
        .iter()
        .map(|p| p["designator"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["R2", "R3"]);
    let right = tr_model::units::to_mm(c.board().outline().bbox().max.x);
    for p in placed {
        assert_eq!(p["footprint"], "R0603");
        assert!(
            p["at"][0].as_f64().unwrap() > right,
            "{p} vs outline {right}"
        );
    }
    assert_eq!(
        c.app.project.as_ref().unwrap().board_selection[PCB].len(),
        2
    );
    assert_eq!(c.app.active_doc.as_deref(), Some(PCB));
    // Messages: the window's summary line
    assert!(
        r["message"].as_str().unwrap().starts_with(&format!(
            "Update PCB Document {PCB}: {done_window} of {done_window} changes done"
        )),
        "{r}"
    );
    assert!(c
        .app
        .messages
        .iter()
        .any(|m| m == r["message"].as_str().unwrap()));
    // the placed part can be moved by its designator
    let m = c.ok(
        "move_component",
        json!({"designator": "R2", "to": {"x": 5.0, "y": 5.0}}),
    );
    assert_eq!(m["undo"], json!(["Move"]));
    c.ok("undo", json!({"document": PCB}));
    // undo / redo of the transfer
    let u = c.ok("undo", json!({"document": PCB}));
    assert_eq!(u["undone"], "Update PCB Document");
    assert_eq!(c.board().components().len(), comps);
    let again = c.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(again["list"], {
        let mut d = Client::open("run-list");
        d.two_new_parts();
        d.ok("update_pcb", json!({"dry_run": true}))["list"].clone()
    });
    let re = c.ok("redo", json!({"document": PCB}));
    assert_eq!(re["redone"], "Update PCB Document");
    assert_eq!(
        c.ok("update_pcb", json!({"dry_run": true}))["differences"],
        0
    );
    // saved and read back by a second application: in sync
    let saved = c.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client::reopen(&prj);
    let r2 = d.ok("update_pcb", json!({}));
    assert_eq!(r2["differences"], 0, "{r2}");
    let b = d.ok("get_board", json!({"document": PCB, "part": "components"}));
    let des: Vec<&str> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["designator"].as_str().unwrap())
        .collect();
    assert!(des.contains(&"R2") && des.contains(&"R3"), "{des:?}");
}

#[test]
fn rows_are_left_out_by_number_with_the_list_they_belong_to() {
    let mut c = Client::open("choose");
    c.two_new_parts();
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let list = dry["list"].as_str().unwrap().to_string();
    let all = dry["changes"].as_array().unwrap().clone();
    let r3 = all.iter().find(|x| x["object"] == "R3 (R0603)").unwrap()["id"].clone();
    let rev = c.revision();
    // row numbers without the list they come from; a row the list does not have; a list that is not this one
    let e = c.err("update_pcb", json!({"disable": [r3]}));
    assert_eq!(e["code"], "invalid", "{e}");
    let e = c.err("update_pcb", json!({"list": list, "disable": [9999]}));
    assert_eq!(e["code"], "not_found", "{e}");
    let e = c.err(
        "update_pcb",
        json!({"list": "0000000000000000", "disable": [r3]}),
    );
    assert_eq!(e["code"], "invalid", "{e}");
    assert!(e["message"].as_str().unwrap().contains("nothing was done"));
    assert_eq!(c.revision(), rev);
    assert!(c.app.eco.is_none());
    // the dry run with the row off: what needs it waits for it
    let d2 = c.ok(
        "update_pcb",
        json!({"dry_run": true, "list": list, "disable": [r3]}),
    );
    assert_eq!(d2["disabled"], 1);
    let waiting = d2["waiting"].as_u64().unwrap();
    let off = d2["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == r3)
        .unwrap();
    assert_eq!(off["enabled"], false);
    assert!(off["check"].is_null());
    for x in d2["changes"].as_array().unwrap() {
        if x["needs"] == r3 {
            assert_eq!(x["will_run"], false);
            assert_eq!(x["message"], format!("needs change #{r3}"));
        }
    }
    // executed: R2 is on the board, R3 is not; the rest is proposed again
    let r = c.ok("update_pcb", json!({"list": list, "disable": [r3]}));
    assert_eq!(
        r["done"].as_u64().unwrap(),
        all.len() as u64 - 1 - waiting,
        "{r}"
    );
    assert!(c.board().component_by_designator("R2").is_some());
    assert!(c.board().component_by_designator("R3").is_none());
    assert_eq!(r["placed"].as_array().unwrap().len(), 1);
    let rest = c.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(rest["differences"].as_u64().unwrap(), 1 + waiting);
    assert_ne!(rest["list"], dry["list"]);
    // the old list's numbers are refused now
    let e = c.err("update_pcb", json!({"list": list, "disable": [r3]}));
    assert_eq!(e["code"], "invalid", "{e}");
}

#[test]
fn what_stops_the_command_in_the_window_is_the_tool_s_error_and_nothing_changes() {
    // parts that are not annotated
    let mut c = Client::open("unannotated");
    c.ok(
        "place_part",
        json!({"document": CHILD, "name": "RES", "at": {"x": 3000.0, "y": 4000.0}}),
    );
    c.ok("get_board", json!({"document": PCB}));
    let rev = c.revision();
    for dry in [true, false] {
        let e = c.err("update_pcb", json!({"dry_run": dry}));
        assert_eq!(e["code"], "failed", "{e}");
        let m = e["message"].as_str().unwrap();
        assert!(
            m.contains("1 part(s) are not annotated") && m.contains("Annotate Schematics"),
            "{m}"
        );
    }
    assert!(c.app.eco.is_none());
    assert_eq!(c.revision(), rev);

    // a row whose check fails: nothing is executed, the row is named; with the row disabled the rest runs
    let mut c = Client::open("failing");
    c.two_new_parts();
    c.ok("get_board", json!({"document": PCB}));
    // the board loses R1's schematic part: delete R1 on the sheet → Remove Component. Since Q-096 that row is saved
    // into a board file – unless the file has a stream the removal pass does not know: one is put into it here, so
    // the row still fails its check ("cannot be saved in this version: the board file's stream … is not known")
    {
        use std::io::Write;
        let file = std::env::temp_dir()
            .join(format!("tr-mcp-eco-failing-{}", std::process::id()))
            .join(PCB);
        let mut f = cfb::open_rw(&file).unwrap();
        f.create_storage("/Mystery6").unwrap();
        f.create_stream("/Mystery6/Data")
            .unwrap()
            .write_all(&[1, 2, 3])
            .unwrap();
        f.flush().unwrap();
    }
    let sheet = c.ok(
        "get_sheet",
        json!({"document": CHILD, "kinds": ["Component"]}),
    );
    let r1 = sheet["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["designator"] == "R1")
        .unwrap()["id"]
        .clone();
    c.ok("delete_objects", json!({"document": CHILD, "ids": [r1]}));
    let (rev, depth) = (c.revision(), c.undo_depth());
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let bad: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["check"] == "failed")
        .collect();
    assert!(!bad.is_empty(), "{dry}");
    assert_eq!(dry["failed_checks"], bad.len());
    assert!(
        bad.iter().all(|x| x["message"]
            .as_str()
            .unwrap()
            .contains("cannot be saved in this version")),
        "{bad:?}"
    );
    let e = c.err("update_pcb", json!({}));
    assert_eq!(e["code"], "invalid", "{e}");
    let m = e["message"].as_str().unwrap();
    assert!(
        m.contains("nothing was executed") && m.contains("cannot be saved in this version"),
        "{m}"
    );
    assert_eq!(c.revision(), rev);
    assert_eq!(c.undo_depth(), depth);
    assert!(c.app.eco.is_none());
    let ids: Vec<Value> = bad.iter().map(|x| x["id"].clone()).collect();
    let r = c.ok("update_pcb", json!({"list": dry["list"], "disable": ids}));
    assert!(r["done"].as_u64().unwrap() > 0, "{r}");
    assert_eq!(c.undo_depth(), depth + 1);
    assert!(c.board().component_by_designator("R2").is_some());
    assert!(
        c.board().component_by_designator("R1").is_some(),
        "R1 stays"
    );
}

#[test]
fn refused_while_the_window_is_open_and_while_the_user_holds_a_tool() {
    let mut c = Client::open("busy");
    c.two_new_parts();
    c.ok("get_board", json!({"document": PCB}));
    let rev = c.revision();
    // the user has the Engineering Change Order window open: no tool edits behind it
    assert!(c.app.open_eco(PCB).is_some());
    for (tool, args) in [
        ("update_pcb", json!({})),
        ("update_pcb", json!({"dry_run": true})),
        (
            "move_component",
            json!({"designator": "R1", "to": {"x": 1.0, "y": 1.0}}),
        ),
    ] {
        let e = c.err(tool, args);
        assert_eq!(e["code"], "busy", "{tool}: {e}");
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("Engineering Change Order"),
            "{e}"
        );
    }
    let st = c.ok("get_status", json!({}));
    assert_eq!(
        st["waiting_for_user"],
        "the Engineering Change Order window"
    );
    assert!(c.app.eco.is_some(), "the user's window is left alone");
    assert_eq!(c.revision(), rev);
    c.app.eco_close();
    assert_eq!(
        c.ok("update_pcb", json!({"dry_run": true}))["dry_run"],
        true
    );
    // a document of another kind is not a board
    let e = c.err("update_pcb", json!({"document": CHILD}));
    assert_eq!(e["code"], "wrong_document_kind", "{e}");
}

/// Phase 23 (Q-096 on main): a part deleted on the sheet is taken off the board by the transfer – the Remove
/// Component row passes its check, runs inside the one undo step and is SAVED into the board file.
#[test]
fn a_part_deleted_on_the_sheet_is_removed_from_the_board_and_saved() {
    let mut c = Client::open("remove");
    let prj = c.app.project.as_ref().unwrap().file.clone();
    // three resistors on the sheet and on the board
    c.two_new_parts();
    c.ok("update_pcb", json!({}));
    let comps = c.board().components().len();
    let pads = c.board().pads().len();
    let pads_of = |c: &Client, d: &str| {
        let b = c.board();
        let x = b.component_by_designator(d).expect("on the board");
        b.pads_of(x.id).count()
    };
    let r3_pads = pads_of(&c, "R3");
    assert!(r3_pads >= 2);
    let part = |c: &mut Client, d: &str| -> Value {
        let sheet = c.ok(
            "get_sheet",
            json!({"document": CHILD, "kinds": ["Component"]}),
        );
        sheet["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["designator"] == d)
            .unwrap_or_else(|| panic!("{d} on the sheet"))["id"]
            .clone()
    };
    let r3 = part(&mut c, "R3");
    c.ok("delete_objects", json!({"document": CHILD, "ids": [r3]}));
    let depth = c.undo_depth();
    // the list: R3's removal, switched on and with a passed check
    let dry = c.ok("update_pcb", json!({"dry_run": true}));
    let removal: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["group"] == "Remove Components")
        .collect();
    assert_eq!(removal.len(), 1, "{dry}");
    assert_eq!(removal[0]["object"], "R3");
    assert_eq!(removal[0]["enabled"], true, "{dry}");
    assert_eq!(removal[0]["check"], "passed", "{dry}");
    assert_eq!(dry["failed_checks"], 0, "{dry}");
    assert_eq!(dry["mass_removal"], Value::Null, "{dry}");
    assert_eq!(c.undo_depth(), depth, "a dry run changes nothing");
    let r = c.ok("update_pcb", json!({}));
    assert_eq!(r["executed"], true, "{r}");
    assert_eq!(r["undo"], "Update PCB Document");
    assert_eq!(r["placed"], json!([]));
    assert_eq!(c.undo_depth(), depth + 1, "ONE undo step");
    assert!(c.board().component_by_designator("R3").is_none());
    assert_eq!(c.board().components().len(), comps - 1);
    assert_eq!(c.board().pads().len(), pads - r3_pads);
    assert_eq!(
        c.ok("update_pcb", json!({"dry_run": true}))["differences"],
        0
    );
    // undo brings the footprint back, redo takes it away again
    assert_eq!(
        c.ok("undo", json!({"document": PCB}))["undone"],
        "Update PCB Document"
    );
    assert!(c.board().component_by_designator("R3").is_some());
    c.ok("redo", json!({"document": PCB}));
    assert!(c.board().component_by_designator("R3").is_none());
    // saved – the writer takes the records out of the board file – and read back by a second application
    let saved = c.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
    let mut d = Client::reopen(&prj);
    let b = d.ok("get_board", json!({"document": PCB, "part": "components"}));
    assert_eq!(b["total"], comps - 1, "{b}");
    let des: Vec<&str> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["designator"].as_str().unwrap())
        .collect();
    assert!(
        des.contains(&"R1") && des.contains(&"R2") && !des.contains(&"R3"),
        "{des:?}"
    );
    assert_eq!(d.board().pads().len(), pads - r3_pads);
    assert_eq!(d.ok("update_pcb", json!({}))["differences"], 0);

    // most of the schematic gone: the list proposes the removals switched off and says why; switched on by number
    // they run (the first board saved above lost objects, so it was read anew – continue on `d`)
    for name in ["R1", "R2"] {
        let id = part(&mut d, name);
        d.ok("delete_objects", json!({"document": CHILD, "ids": [id]}));
    }
    let comps = d.board().components().len();
    let dry = d.ok("update_pcb", json!({"dry_run": true}));
    assert_eq!(dry["mass_removal"]["proposed_removals"], 2, "{dry}");
    assert_eq!(dry["would_run"], 0, "{dry}");
    let nothing = d.ok("update_pcb", json!({}));
    assert_eq!(nothing["done"], 0, "{nothing}");
    assert_eq!(d.board().components().len(), comps);
    let off: Vec<Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["enabled"] == false)
        .map(|x| x["id"].clone())
        .collect();
    let r = d.ok("update_pcb", json!({"list": dry["list"], "enable": off}));
    assert_eq!(r["executed"], true, "{r}");
    assert_eq!(d.board().components().len(), comps - 2);
    assert!(d.board().component_by_designator("R1").is_none());
    let saved = d.ok("save", json!({}));
    assert_eq!(saved["still_modified"], json!([]), "{saved}");
}
