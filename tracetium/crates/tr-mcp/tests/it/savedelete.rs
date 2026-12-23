//! Q-401 (S1, owner's MCP session on 0.8.129): delete_objects of 14 wires and 2 junctions, then save and
//! open_project – in the file the children of part J3 (pins, designator, comment) pointed one record too far
//! (OwnerIndex + 1), the part's body was doubled and 3 wires shared one UniqueID. The deleted objects come before
//! the part in record order and the sheet was saved before (the raw records re-read after a save are what the next
//! save writes, Q-375). After every save the reopened file must hold exactly the live sheet: every part keeps its own
//! children, nothing doubled, every UniqueID once.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tr_mcp::Server;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_ui::TracetiumApp;

const SCH: &str = "Top.SchDoc";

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
        // a sheet loads on first use
        c.ok("get_sheet", json!({"document": SCH, "limit": 1}));
        c
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert!(v.get("error").is_none(), "{name}: protocol error {v}");
        assert_eq!(v["result"]["isError"], false, "{name}: {v}");
        v["result"]["structuredContent"].clone()
    }
    fn sheet(&self) -> Sheet {
        match self.app.project.as_ref().unwrap().sheets.get(SCH) {
            Some(Ok(ed)) => ed.sheet.clone(),
            _ => panic!("{SCH} is not loaded"),
        }
    }
}

/// Every live object as text: kind, place, geometry, texts and its owner as a live index (so a child that points to
/// the wrong record, a doubled body or a lost object all show up as a difference).
fn shape(sheet: &Sheet) -> Vec<String> {
    let idx: HashMap<SchId, usize> = sheet.live().enumerate().map(|(k, o)| (o.id, k)).collect();
    sheet
        .live()
        .map(|o| {
            format!(
                "{:?} at {:?} pts {:?} text {:?} name {:?} owner {:?}",
                o.kind,
                o.location,
                o.points,
                o.text,
                o.name,
                o.owner.map(|w| idx.get(&w).copied())
            )
        })
        .collect()
}

/// Children per part designator: what the owner saw broken (J3's pins, designator and comment).
fn parts(sheet: &Sheet) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = sheet
        .live()
        .filter(|o| o.kind == SchKind::Component)
        .map(|p| {
            let des = sheet
                .children(p.id)
                .find(|c| c.kind == SchKind::Designator && !c.deleted)
                .map(|d| d.text.clone())
                .unwrap_or_default();
            (des, sheet.children(p.id).filter(|c| !c.deleted).count())
        })
        .collect();
    v.sort();
    v
}

/// `UniqueID`s in the saved file that more than one record carries.
fn duplicate_unique_ids(file: &Path) -> Vec<String> {
    let bytes = std::fs::read(file).unwrap();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for rec in bytes.split(|b| *b == 0).map(String::from_utf8_lossy) {
        if let Some(i) = rec.find("|UniqueID=") {
            let rest = &rec[i + 10..];
            let id = rest.split('|').next().unwrap_or("").to_string();
            *seen.entry(id).or_default() += 1;
        }
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(id, n)| format!("{id} x{n}"))
        .collect()
}

fn assert_reopen_equals(prj: &Path, file: &Path, mem: &Sheet, step: &str) {
    let dups = duplicate_unique_ids(file);
    assert!(dups.is_empty(), "{step}: duplicate UniqueIDs {dups:?}");
    let back = Client::open(prj).sheet();
    assert_eq!(
        parts(&back),
        parts(mem),
        "{step}: part children after reopen"
    );
    assert_eq!(shape(&back), shape(mem), "{step}: reopened sheet != memory");
}

#[test]
fn deleting_wires_and_junctions_before_a_part_keeps_the_part_whole_after_save_and_reopen() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-savedelete-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let file = dir.join(SCH);
    let mut c = Client::open(&prj);
    let lib = c.app.project.as_ref().unwrap().dir.join("Sample.SchLib");

    // 14 wires and 2 junctions first (record order before the part), saved: the next save writes re-read raw records
    let mut gone = Vec::new();
    for k in 0..14 {
        let y = 2000 + 100 * k;
        let w = c.ok(
            "place_wire",
            json!({"document": SCH, "points": [{"x": 3000, "y": y}, {"x": 3400, "y": y}]}),
        );
        gone.push(w["id"].as_u64().unwrap());
    }
    for k in 0..2 {
        let j = c.ok(
            "place_junction",
            json!({"document": SCH, "at": {"x": 3000, "y": 2000 + 100 * k}}),
        );
        gone.push(j["id"].as_u64().unwrap());
    }
    c.ok("save", json!({"document": SCH}));
    // the part J3 after them, saved again
    c.ok(
        "place_part",
        json!({"document": SCH, "name": "RES", "at": {"x": 4000, "y": 2000},
            "designator": "J3", "library": lib.display().to_string()}),
    );
    // more records after the deleted ones than there are deleted ones (the owner's USB sheet): a second part and
    // 20 wires, so a raw record shifted by the deleted count lands on a live object
    c.ok(
        "place_part",
        json!({"document": SCH, "name": "RES", "at": {"x": 4000, "y": 3000},
            "designator": "J4", "library": lib.display().to_string()}),
    );
    for k in 0..20 {
        let y = 4000 + 100 * k;
        c.ok(
            "place_wire",
            json!({"document": SCH, "points": [{"x": 6000, "y": y}, {"x": 6300 + 10 * k, "y": y}]}),
        );
    }
    c.ok("save", json!({"document": SCH}));
    let before = c.sheet();
    assert!(parts(&before).iter().any(|(d, n)| d == "J3" && *n > 1));
    assert_reopen_equals(&prj, &file, &before, "save with J3");

    // the owner's step: delete the 14 wires and 2 junctions, save, open_project
    let d = c.ok("delete_objects", json!({"document": SCH, "ids": gone}));
    assert_eq!(d["deleted"].as_array().unwrap().len(), 16);
    c.ok("save", json!({"document": SCH}));
    let mem = c.sheet();
    assert_eq!(parts(&mem), parts(&before), "delete took part children");
    assert_reopen_equals(&prj, &file, &mem, "save after delete");

    // and once more in the same session: a new wire, another delete (a part of the sample), save, reopen
    c.ok(
        "place_wire",
        json!({"document": SCH, "points": [{"x": 5000, "y": 5000}, {"x": 5400, "y": 5000}]}),
    );
    let first_part = mem
        .live()
        .find(|o| o.kind == SchKind::Component)
        .map(|o| o.id.0 as u64)
        .unwrap();
    c.ok(
        "delete_objects",
        json!({"document": SCH, "ids": [first_part]}),
    );
    c.ok("save", json!({"document": SCH}));
    let mem2 = c.sheet();
    assert_reopen_equals(&prj, &file, &mem2, "second save after delete");

    // and from the reopened project: delete the wire placed last, save, reopen
    let mut c2 = Client::open(&prj);
    let last_wire = c2
        .sheet()
        .live()
        .filter(|o| o.kind == SchKind::Wire)
        .map(|o| o.id.0 as u64)
        .last()
        .unwrap();
    c2.ok(
        "delete_objects",
        json!({"document": SCH, "ids": [last_wire]}),
    );
    c2.ok("save", json!({"document": SCH}));
    let mem3 = c2.sheet();
    assert_reopen_equals(&prj, &file, &mem3, "save after reopen + delete");
    let _ = std::fs::remove_dir_all(&dir);
}
