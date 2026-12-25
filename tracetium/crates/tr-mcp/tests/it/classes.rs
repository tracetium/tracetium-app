//! Phase 15 (spec R3 §11, after Q-054 phases 1–3): `get_board` reads the classes and the differential pairs of a
//! board – what Update PCB Document brings from the schematic and what the board file already holds. Read only:
//! every answer is compared with the editor's model, a call changes nothing.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::Server;
use tr_model::BoardBuilder;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    /// The sample project in a folder of its own; `edit` changes the board file before the project is opened.
    fn open(name: &str, edit: impl FnOnce(&mut BoardBuilder)) -> Client {
        let dir =
            std::env::temp_dir().join(format!("tr-mcp-classes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj: PathBuf = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let pcb = dir.join(PCB);
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
        let mut b = BoardBuilder::from_board(board);
        edit(&mut b);
        let template = std::fs::read(&pcb).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &pcb).unwrap();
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
    fn part(&mut self, part: &str) -> Value {
        self.ok("get_board", json!({"document": PCB, "part": part}))
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

/// The class `name` of `kind` in an answer of part classes.
fn class<'a>(r: &'a Value, kind: &str, name: &str) -> &'a Value {
    r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == kind && c["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} class {name} in {r}"))
}

#[test]
fn classes_and_pairs_are_read_as_the_model_holds_them() {
    let mut c = Client::open("read", |b| {
        let (gnd, p) = (b.net("GND"), b.net("DP_P"));
        b.add_net_class("Power", vec![gnd]);
        b.add_net_class("Mixed", vec![p, gnd]);
        let bus = b.add_net_class("Empty", Vec::new());
        b.net_class_mut(bus).unwrap().absent = vec!["D3".into()];
        assert!(b.add_to_diff_pair_class("Fast", "DP"));
    });
    let rev = {
        c.ok("get_board", json!({"document": PCB}));
        c.revision()
    };

    // the counts of the summary
    let s = c.ok("get_board", json!({"document": PCB}));
    let n = &s["summary"]["counts"];
    let b = c.board();
    assert_eq!(n["net_classes"], b.net_classes().len());
    assert_eq!(n["net_classes"], 3);
    assert_eq!(n["component_classes"], b.component_classes().len());
    assert_eq!(n["differential_pairs"], 1);
    assert_eq!(n["differential_pair_classes"], b.diff_pair_classes().len());

    // classes: every class of the model, nets first, then components, then pairs – members by name
    let r = c.part("classes");
    let b = c.board();
    let total = b.net_classes().len() + b.component_classes().len() + b.diff_pair_classes().len();
    assert_eq!(r["total"], total);
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), total);
    let kinds: Vec<&str> = items.iter().map(|x| x["kind"].as_str().unwrap()).collect();
    let mut sorted = kinds.clone();
    sorted.sort_by_key(|k| {
        ["net", "component", "differential_pair"]
            .iter()
            .position(|x| x == k)
    });
    assert_eq!(kinds, sorted, "the three groups stay together");
    for nc in b.net_classes().iter() {
        let j = class(&r, "net", &nc.name);
        assert_eq!(j["id"], nc.id.0);
        let want: Vec<String> = nc
            .nets
            .iter()
            .map(|n| b.net_name(Some(*n)).unwrap().to_string())
            .collect();
        assert_eq!(names(&j["members"]), want, "{}", nc.name);
    }
    for cc in b.component_classes() {
        let j = class(&r, "component", &cc.name);
        assert_eq!(names(&j["members"]), cc.members, "{}", cc.name);
        assert_eq!(j["auto"], cc.auto, "{}", cc.name);
    }
    for pc in b.diff_pair_classes() {
        let j = class(&r, "differential_pair", &pc.name);
        assert_eq!(names(&j["members"]), pc.members, "{}", pc.name);
        assert_eq!(j["auto"], pc.auto, "{}", pc.name);
    }
    // … and literally what the file was given
    assert_eq!(names(&class(&r, "net", "Power")["members"]), ["GND"]);
    assert_eq!(
        names(&class(&r, "net", "Mixed")["members"]),
        ["DP_P", "GND"]
    );
    assert!(names(&class(&r, "net", "Empty")["members"]).is_empty());
    let absent = |class_name: &str| class(&r, "net", class_name)["members_without_net"].clone();
    assert_eq!(absent("Empty"), json!(["D3"]));
    assert!(absent("Power").is_null());
    assert_eq!(
        names(&class(&r, "component", "Passives")["members"]),
        ["R1"]
    );
    assert_eq!(class(&r, "component", "Passives")["auto"], false);
    assert_eq!(class(&r, "component", "All Components")["auto"], true);
    assert_eq!(
        names(&class(&r, "differential_pair", "Fast")["members"]),
        ["DP"]
    );

    // paging like every list
    let one = c.ok(
        "get_board",
        json!({"document": PCB, "part": "classes", "offset": 1, "limit": 1}),
    );
    assert_eq!(one["total"], total);
    assert_eq!(one["items"], json!([items[1].clone()]));

    // differential pairs: both nets by name and the user classes the pair is in
    let p = c.part("differential_pairs");
    let b = c.board();
    assert_eq!(p["total"], b.diff_pairs().len());
    let dp = &p["items"][0];
    let m = b.diff_pairs().iter().next().unwrap();
    assert_eq!(dp["id"], m.id.0);
    assert_eq!(dp["name"], "DP");
    assert_eq!(dp["positive"], "DP_P");
    assert_eq!(dp["negative"], "DP_N");
    assert_eq!(names(&dp["classes"]), ["Fast"]);

    // nets: classes and the pair only where there are any
    let nets = c.part("nets");
    let b = c.board();
    for j in nets["items"].as_array().unwrap() {
        let net = b.net_by_name(j["name"].as_str().unwrap()).unwrap();
        let want: Vec<String> = b.classes_of(net.id).map(|x| x.name.clone()).collect();
        match j.get("classes") {
            Some(v) => assert_eq!(names(v), want, "{j}"),
            None => assert!(want.is_empty(), "{j}"),
        }
        assert_eq!(
            j.get("differential_pair").and_then(Value::as_str),
            b.diff_pair_of(net.id).map(|d| d.name.as_str()),
            "{j}"
        );
    }
    let by = |name: &str| {
        nets["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(names(&by("GND")["classes"]), ["Power", "Mixed"]);
    assert_eq!(by("GND").get("differential_pair"), None);
    assert_eq!(names(&by("DP_P")["classes"]), ["Mixed"]);
    assert_eq!(by("DP_P")["differential_pair"], "DP");
    assert_eq!(by("DP_N")["differential_pair"], "DP");
    assert_eq!(by("DP_N").get("classes"), None);

    // reading changes nothing
    assert_eq!(c.revision(), rev);
    let st = c.ok("get_status", json!({}));
    assert!(st["documents"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["modified"] == false));
}

#[test]
fn what_update_pcb_brings_from_the_schematic_is_read_back() {
    let mut c = Client::open("sync", |_| {});
    // two more resistors on the child sheet: Update PCB Document adds them to the sheet's component class
    for x in [3000.0, 4000.0] {
        c.ok(
            "place_part",
            json!({"document": CHILD, "name": "RES", "at": {"x": x, "y": 4000.0}}),
        );
    }
    let a = c.ok("annotate", json!({"mode": "quiet"}));
    assert_eq!(a["changed"], 2, "{a}");
    let before = c.part("classes");
    assert_eq!(
        names(&class(&before, "component", "Child")["members"]),
        ["R1"]
    );

    let r = c.ok("update_pcb", json!({}));
    assert_eq!(r["executed"], true, "{r}");
    // the change list names the class rows in a group of their own
    let member_rows: Vec<&str> = r["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["group"] == "Add Component Class Members")
        .map(|row| row["object"].as_str().unwrap())
        .collect();
    assert_eq!(member_rows, ["R2 to Child", "R3 to Child"], "{r}");
    assert!(r["groups"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["group"] == "Add Component Class Members" && g["changes"] == 2));

    let after = c.part("classes");
    let b = c.board();
    let model = b
        .component_classes()
        .iter()
        .find(|x| x.name == "Child")
        .unwrap();
    let child = names(&class(&after, "component", "Child")["members"]);
    assert_eq!(child, model.members);
    for d in ["R1", "R2", "R3"] {
        assert!(child.iter().any(|m| m == d), "{d} in {child:?}");
    }
    // the hand-made class is the board's own: left alone
    assert_eq!(
        names(&class(&after, "component", "Passives")["members"]),
        ["R1"]
    );

    // one undo step takes the members away again
    c.ok("undo", json!({"document": PCB}));
    let undone = c.part("classes");
    assert_eq!(undone["items"], before["items"]);
}
