//! Phase 22 (spec R3 §11): `filter` = the Filter panel's Apply Filter (expression, Select / Zoom / Clear Existing,
//! Mask / Dim) and Clear Filter; `list_filter_keywords` = the lists of the Query Helper. The tool writes the panel's
//! fields and calls the panel's own Apply – history, Messages line, selection and masked result are the panel's.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_ui::find_similar::Filtering;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir = std::env::temp_dir().join(format!("tr-mcp-filter-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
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
    fn selection(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .app
            .project
            .as_ref()
            .unwrap()
            .board_selection
            .get(PCB)
            .map(|s| s.iter().map(|i| i.0).collect())
            .unwrap_or_default();
        v.sort_unstable();
        v
    }
    fn revision(&self) -> u64 {
        match self.app.project.as_ref().unwrap().boards.get(PCB) {
            Some(Ok(lb)) => lb.ed.revision,
            _ => panic!("{PCB} is not loaded"),
        }
    }
    /// The ids of the free and component pads of net GND, as get_board lists them.
    fn gnd_pads(&mut self) -> Vec<u64> {
        let r = self.ok(
            "get_board",
            json!({"document": PCB, "part": "pads", "limit": 1000}),
        );
        let mut v: Vec<u64> = r["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["net"] == "GND")
            .map(|p| p["id"].as_u64().unwrap())
            .collect();
        v.sort_unstable();
        v
    }
}

const PCB: &str = "Demo.PcbDoc";
const TOP: &str = "Top.SchDoc";
const GND_PADS: &str = "(ObjectKind = 'Pad') And (Net = 'GND')";

fn sorted(v: &Value) -> Vec<u64> {
    let mut v: Vec<u64> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i.as_u64().unwrap())
        .collect();
    v.sort_unstable();
    v
}

/// Acceptance 1 + 2: the tool finds, selects and reports what the panel's Apply does.
#[test]
fn an_expression_finds_and_selects_what_the_panel_s_apply_does() {
    let mut c = Client::open("apply");
    let want = c.gnd_pads();
    assert!(want.len() >= 2, "the sample board has GND pads: {want:?}");
    let rev = c.revision();
    let r = c.ok("filter", json!({"document": PCB, "expression": GND_PADS}));
    assert_eq!(r["matched"], want.len());
    assert_eq!(sorted(&r["ids"]), want);
    assert_eq!(r["kinds"], json!({"Pad": want.len()}));
    assert_eq!(r["selected"], want.len());
    assert_eq!(r["filtering"], "normal");
    assert_eq!(r["warning"], Value::Null);
    assert_eq!(r["modified"], json!([]));
    assert_eq!(c.selection(), want, "the matches are the selection");
    assert_eq!(c.revision(), rev, "nothing in the document changes");
    let line = format!("Filter: {} matching objects in {PCB}", want.len());
    assert_eq!(r["message"], line);
    assert_eq!(c.app.messages.last().unwrap(), &line);
    // the user sees the expression in the panel, and its PCB history has it first
    assert_eq!(c.app.filter_panel.expr, GND_PADS);
    assert_eq!(c.app.filter_panel.history(true).first().unwrap(), GND_PADS);
    assert!(c.app.filter_panel.history(false).is_empty());
    assert_eq!(c.app.active_doc.as_deref(), Some(PCB));
    // the panel itself on a second application: expression typed, Apply pressed
    let mut w = Client::open("apply-window");
    w.ok("open_document", json!({"document": PCB}));
    w.app.active_doc = Some(PCB.to_string());
    w.app.filter_panel.expr = GND_PADS.to_string();
    w.app.filter_panel.filtering = Filtering::Normal;
    assert_eq!(w.app.filter_panel_apply(), Some(want.len()));
    assert_eq!(w.selection(), c.selection());
    assert_eq!(
        w.app.messages.last(),
        Some(&line),
        "{:?} vs {:?}",
        w.app.messages,
        c.app.messages
    );
    // paging of the ids
    let page = c.ok(
        "filter",
        json!({"document": PCB, "expression": GND_PADS, "offset": 1, "limit": 1}),
    );
    assert_eq!(page["matched"], want.len());
    assert_eq!(page["ids"].as_array().unwrap().len(), 1);
    assert_eq!(page["ids"][0], r["ids"][1]);
}

/// Acceptance 3–5: Mask, Clear Filter, no selection, adding to the selection.
#[test]
fn mask_clear_and_the_selection_options() {
    let mut c = Client::open("mask");
    let want = c.gnd_pads();
    let r = c.ok(
        "filter",
        json!({"document": PCB, "expression": GND_PADS, "filtering": "mask"}),
    );
    assert_eq!(r["filtering"], "mask");
    {
        let f = &c.app.project.as_ref().unwrap().result_filter[PCB];
        assert_eq!(f.mode, Filtering::Mask);
        assert_eq!(f.ids.iter().copied().collect::<Vec<u64>>(), want);
    }
    let cl = c.ok("filter", json!({"document": PCB, "clear": true}));
    assert_eq!(cl["cleared"], true);
    assert!(!c
        .app
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(PCB));
    assert!(
        c.app.messages.last().unwrap().starts_with("Clear Filter:"),
        "{:?}",
        c.app.messages.last()
    );
    assert_eq!(
        c.ok("filter", json!({"document": PCB, "clear": true}))["cleared"],
        false
    );
    // dim, then normal ends it
    c.ok(
        "filter",
        json!({"document": PCB, "expression": GND_PADS, "filtering": "dim"}),
    );
    assert_eq!(
        c.app.project.as_ref().unwrap().result_filter[PCB].mode,
        Filtering::Dim
    );
    c.ok("filter", json!({"document": PCB, "expression": GND_PADS}));
    assert!(!c
        .app
        .project
        .as_ref()
        .unwrap()
        .result_filter
        .contains_key(PCB));
    // select false: the selection stays, the ids are still returned
    let vias = c.ok(
        "filter",
        json!({"document": PCB, "expression": "ObjectKind = 'Via'"}),
    );
    let via_sel = c.selection();
    assert_eq!(via_sel, sorted(&vias["ids"]));
    let r = c.ok(
        "filter",
        json!({"document": PCB, "expression": GND_PADS, "select": false}),
    );
    assert_eq!(sorted(&r["ids"]), want);
    assert_eq!(c.selection(), via_sel);
    assert_eq!(r["selected"], via_sel.len());
    // clear_existing false: added to the selection
    let r = c.ok(
        "filter",
        json!({"document": PCB, "expression": GND_PADS, "clear_existing": false}),
    );
    let mut both = via_sel.clone();
    both.extend(&want);
    both.sort_unstable();
    both.dedup();
    assert_eq!(c.selection(), both);
    assert_eq!(r["selected"], both.len());
}

/// Acceptance 6: a syntax error is refused with its column; an unknown keyword is named with a suggestion.
#[test]
fn errors_and_unknown_keywords_are_said_as_the_panel_says_them() {
    let mut c = Client::open("errors");
    c.ok("filter", json!({"document": PCB, "expression": GND_PADS}));
    let sel = c.selection();
    let history = c.app.filter_panel.history(true).to_vec();
    let said = c.app.messages.len();
    let e = c.err(
        "filter",
        json!({"document": PCB, "expression": "(ObjectKind = 'Pad'"}),
    );
    assert_eq!(e["code"], "invalid");
    let m = e["message"].as_str().unwrap();
    assert!(m.starts_with("Expression: ") && m.contains("column"), "{e}");
    assert_eq!(
        c.app.filter_panel.error.as_deref(),
        Some(m),
        "the panel shows it too"
    );
    assert_eq!(c.selection(), sel);
    assert_eq!(c.app.filter_panel.history(true), history);
    assert_eq!(c.app.messages.len(), said);
    // a typing error in a keyword: nothing matches, and the answer says which word
    let r = c.ok(
        "filter",
        json!({"document": PCB, "expression": "ObjectKnd = 'Pad'", "select": false}),
    );
    assert_eq!(r["matched"], 0);
    let w = r["warning"].as_str().unwrap();
    assert!(
        w.contains("ObjectKnd") || w.to_lowercase().contains("objectknd"),
        "{r}"
    );
    assert!(w.to_lowercase().contains("did you mean objectkind"), "{r}");
    // the tool's own argument rules
    for args in [
        json!({"document": PCB}),
        json!({"document": PCB, "expression": GND_PADS, "clear": true}),
    ] {
        let e = c.err("filter", args.clone());
        assert_eq!(e["code"], "invalid", "{args}: {e}");
    }
    let e = c.err(
        "filter",
        json!({"document": "Demo.OutJob", "expression": GND_PADS}),
    );
    assert_eq!(e["code"], "wrong_document_kind", "{e}");
}

/// Acceptance 7: the same panel on a sheet.
#[test]
fn a_sheet_is_filtered_by_object_kind() {
    let mut c = Client::open("sheet");
    let wires = c.ok(
        "get_sheet",
        json!({"document": TOP, "kinds": ["Wire"], "limit": 1000}),
    );
    let n = wires["total"].as_u64().unwrap();
    assert!(n >= 1, "the sample's top sheet has wires");
    let mut want: Vec<u64> = wires["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_u64().unwrap())
        .collect();
    want.sort_unstable();
    let r = c.ok(
        "filter",
        json!({"document": TOP, "expression": "ObjectKind = 'Wire'", "limit": 1000}),
    );
    assert_eq!(r["matched"], n, "{r}");
    assert_eq!(sorted(&r["ids"]), want);
    assert_eq!(r["kinds"], json!({"Wire": n}));
    let mut sel: Vec<u64> = c.app.project.as_ref().unwrap().selection[TOP]
        .iter()
        .map(|i| u64::from(i.0))
        .collect();
    sel.sort_unstable();
    assert_eq!(sel, want);
    assert_eq!(
        c.app.filter_panel.history(false).first().unwrap(),
        "ObjectKind = 'Wire'"
    );
    // Is<Kind> of a sheet
    let r2 = c.ok("filter", json!({"document": TOP, "expression": "IsWire"}));
    assert_eq!(r2["matched"], n);
}

/// Acceptance 8: the Query Helper's lists.
#[test]
fn the_keyword_lists_are_the_query_helper_s() {
    use tr_ui::find_similar::{helper_keywords, HelperCategory};
    let mut c = Client::open("keywords");
    let a = c.ok("list_filter_keywords", json!({}));
    let words: Vec<&str> = a["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    assert!(
        words.contains(&"ObjectKind") && words.contains(&"Net"),
        "{a}"
    );
    assert_eq!(words, helper_keywords(HelperCategory::Attributes, ""));
    assert_eq!(a["total"], words.len());
    assert!(a["syntax"].as_array().unwrap().contains(&json!("And")));
    let m = c.ok("list_filter_keywords", json!({"mask": "width"}));
    assert!(
        m["total"].as_u64().unwrap() >= 1 && m["total"].as_u64().unwrap() < words.len() as u64,
        "{m}"
    );
    let s = c.ok(
        "list_filter_keywords",
        json!({"category": "system_functions"}),
    );
    assert!(s["keywords"].as_array().unwrap().contains(&json!("Abs")));
    let p = c.ok(
        "list_filter_keywords",
        json!({"category": "pcb_functions", "mask": "In*"}),
    );
    assert_eq!(
        p["keywords"],
        json!(helper_keywords(HelperCategory::PcbFunctions, "In*"))
    );
    assert!(p["total"].as_u64().unwrap() >= 1, "{p}");
}
