//! The tool `fill_title_block`: the special-string texts of the Standard title block, placed once and as ordinary texts.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
    prj: PathBuf,
    /// The new A4 sheet with the Standard title block on.
    doc: String,
}

impl Client {
    fn open(name: &str) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-titleblock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut c = Client::on(prj);
        c.doc = c.ok("add_document", json!({"kind": "schematic"}))["document"]
            .as_str()
            .unwrap()
            .to_string();
        c
    }
    fn on(prj: PathBuf) -> Client {
        let mut c = Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
            prj: prj.clone(),
            doc: String::new(),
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
    fn fill(&mut self) -> Value {
        let doc = self.doc.clone();
        self.ok("fill_title_block", json!({"document": doc}))
    }
    fn sheet(&self) -> &Sheet {
        match self.app.project.as_ref().unwrap().sheets.get(&self.doc) {
            Some(Ok(ed)) => &ed.sheet,
            _ => panic!("{} is not loaded", self.doc),
        }
    }
    /// The free texts of the sheet, sorted.
    fn texts(&self) -> Vec<String> {
        let mut t: Vec<String> = self
            .sheet()
            .of_kind(SchKind::Label)
            .map(|o| o.text.clone())
            .collect();
        t.sort();
        t
    }
}

const ALL: [&str; 6] = [
    "=DocumentNumber",
    "=DrawnBy",
    "=Revision",
    "=SheetNumber",
    "=SheetTotal",
    "=Title",
];

fn status(v: &Value) -> Vec<(String, String)> {
    v["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let s = |k: &str| f[k].as_str().unwrap().to_string();
            (s("field"), s("status"))
        })
        .collect()
}

#[test]
fn the_six_fields_get_ordinary_texts_in_one_undo_step() {
    let mut c = Client::open("six");
    let v = c.fill();
    assert_eq!(v["placed"], 6);
    assert_eq!(v["undo"], "Fill Title Block");
    assert_eq!(v["modified"], json!([c.doc]));
    assert_eq!(c.texts(), ALL);

    // A4 = 11500 x 7600 mil with a 200 mil margin: the block's bottom-left corner is (7800, 200)
    let at: Vec<Value> = v["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| json!([f["field"], f["at"]]))
        .collect();
    assert_eq!(
        at,
        [
            json!(["Title", [7900.0, 750.0]]),
            json!(["DocumentNumber", [8400.0, 450.0]]),
            json!(["Revision", [10400.0, 450.0]]),
            json!(["SheetNumber", [10080.0, 300.0]]),
            json!(["SheetTotal", [10210.0, 300.0]]),
            json!(["DrawnBy", [10300.0, 200.0]]),
        ]
    );
    // the same record place_text makes; only the sheet number is centred on its point
    for f in v["fields"].as_array().unwrap() {
        let o = c
            .sheet()
            .get(SchId(f["id"].as_u64().unwrap() as u32))
            .unwrap();
        let (want, _) = tr_ui::place::text_string_object(o.location, &o.text);
        assert_eq!((o.color, o.font_id), (want.color, want.font_id));
        assert_eq!(o.justification, u8::from(f["field"] == "SheetNumber"));
    }

    let doc = c.doc.clone();
    c.ok("undo", json!({"document": doc}));
    assert!(c.texts().is_empty(), "one undo takes all six back");
}

/// `ReferenceZonesOn=T` hides the zones and moves the block into the sheet corner: 200 mil right and down.
#[test]
fn the_texts_follow_the_block_of_a_sheet_without_reference_zones() {
    let mut c = Client::open("nozones");
    let doc = c.doc.clone();
    let p = c.app.project.as_mut().unwrap();
    p.editor(&doc)
        .unwrap()
        .modify(SchId(0), "Change Sheet", |o| {
            o.props.set("ReferenceZonesOn", "T")
        });
    let v = c.fill();
    assert_eq!(v["placed"], 6);
    assert_eq!(v["fields"][0]["at"], json!([8100.0, 550.0]));
    assert_eq!(v["fields"][5]["at"], json!([10500.0, 0.0]));
    assert_eq!(c.fill()["placed"], 0);
}

#[test]
fn a_repeated_call_adds_nothing_even_after_saving_and_opening_again() {
    let mut c = Client::open("repeat");
    c.fill();
    let again = c.fill();
    assert_eq!(again["placed"], 0);
    assert_eq!(again["undo"], Value::Null);
    assert_eq!(again["modified"], json!([]));
    assert!(status(&again).iter().all(|(_, s)| s == "present"));
    assert_eq!(c.texts(), ALL);

    let doc = c.doc.clone();
    c.ok(
        "save",
        json!({"document": doc, "file_name": "Block.SchDoc"}),
    );
    let mut r = Client::on(c.prj.clone());
    r.doc = "Block.SchDoc".into();
    let reopened = r.fill();
    assert_eq!(reopened["placed"], 0, "{reopened}");
    assert_eq!(r.texts(), ALL);
    let centred = r
        .sheet()
        .of_kind(SchKind::Label)
        .find(|o| o.text == "=SheetNumber")
        .unwrap();
    assert_eq!(
        centred.justification, 1,
        "the centring is in the saved file"
    );

    // one text deleted: only that one comes back
    let title = reopened["fields"][0]["id"].clone();
    let doc = r.doc.clone();
    r.ok("delete_objects", json!({"document": doc, "ids": [title]}));
    assert_eq!(r.fill()["placed"], 1);
    assert_eq!(r.texts(), ALL);
}

#[test]
fn fields_that_already_hold_a_text_are_left_alone() {
    let mut c = Client::open("occupied");
    let doc = c.doc.clone();
    for (x, y, t) in [
        (7950.0, 760.0, "Power supply"), // typed by hand into Title
        (10000.0, 310.0, "=SheetNumber+' / '+SheetTotal"), // both fields of the Sheet cell
        (10400.0, 460.0, "=revision"),   // another spelling
        (3000.0, 3000.0, "=DrawnBy"),    // outside the block: no obstacle
    ] {
        c.ok(
            "place_text",
            json!({"document": doc, "at": {"x": x, "y": y}, "text": t}),
        );
    }
    let v = c.fill();
    let want = [
        ("Title", "occupied"),
        ("DocumentNumber", "placed"),
        ("Revision", "present"),
        ("SheetNumber", "present"),
        ("SheetTotal", "present"),
        ("DrawnBy", "placed"),
    ];
    assert_eq!(
        status(&v),
        want.map(|(f, s)| (f.to_string(), s.to_string()))
    );
    assert_eq!(v["fields"][0]["text"], "Power supply");
    assert_eq!(c.texts().len(), 6);
}

#[test]
fn the_answer_names_the_value_each_text_shows() {
    let mut c = Client::open("values");
    let doc = c.doc.clone();
    c.ok(
        "number_sheets",
        json!({"set": [{"document": doc, "sheet_number": "3", "sheet_total": "7"}]}),
    );
    let v = c.fill();
    assert_eq!(v["fields"][3]["value"], "3");
    assert_eq!(v["fields"][4]["value"], "7");
    let unset = v["unset"].as_array().unwrap();
    assert!(!unset.contains(&json!("SheetNumber")) && !unset.contains(&json!("SheetTotal")));
}

#[test]
fn a_sheet_without_the_measured_block_is_refused_unchanged() {
    let mut c = Client::open("refused");
    // the sample's sheet stores no title block
    c.doc = "Top.SchDoc".into();
    let r = c.tool("fill_title_block", json!({"document": "Top.SchDoc"}));
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(r["structuredContent"]["code"], "invalid");
    assert!(c.texts().iter().all(|t| t != "=Revision"));
    let r = c.tool("fill_title_block", json!({"document": "Demo.PcbDoc"}));
    assert_eq!(r["structuredContent"]["code"], "wrong_document_kind");
}

/// Q-306: the block has one size on every sheet, so the texts stand at the same place from the frame corner; the ANSI
/// block has other fields and is refused.
#[test]
fn an_a3_sheet_is_filled_at_its_own_corner_and_the_ansi_block_is_refused() {
    let mut c = Client::open("a3");
    let set = |c: &mut Client, f: fn(&mut tr_model::sch::SchObject)| {
        let p = c.app.project.as_mut().unwrap();
        let ed = p.sheets.get_mut(&c.doc).unwrap().as_mut().unwrap();
        ed.modify(SchId(0), "Page", f);
    };
    set(&mut c, |o| tr_io_refeda::sheetpage::set_standard_size(o, 1));
    let v = c.fill();
    assert_eq!(v["placed"], 6);
    // A3 = 15500 mil wide, margin 200: the block starts at x 11800, y 200
    assert_eq!(v["fields"][0]["at"], json!([11900.0, 750.0]));
    set(&mut c, |o| {
        tr_io_refeda::sheetpage::set_block_style(o, tr_io_refeda::sheetpage::BlockStyle::Ansi)
    });
    let doc = c.doc.clone();
    let r = c.tool("fill_title_block", json!({"document": doc}));
    assert_eq!(r["structuredContent"]["code"], "invalid", "{r}");
}
