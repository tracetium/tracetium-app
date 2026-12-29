//! The live link against a stand-in that answers like the control channel of SolidCraft 0.72 (the shapes of the
//! answers are recorded from the running program). It says what the link asks for; that SolidCraft does it is not
//! tested here.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tr_io_refeda::sample::write_sample_project;
use tr_mcad::solidcraft::board_design;
use tr_mcad::solidcraft_link::{Do, LiveLink, Place, Plugin, Status};
use tr_model::assembly::Assembly;
use tr_model::assembly_part::PartUse;
use tr_model::our_id::OsIds;

const MM: i64 = 100_000_000;

#[derive(Clone)]
struct Component {
    name: String,
    file: PathBuf,
    /// The bytes read last.
    read: Vec<u8>,
    matrix: Vec<f64>,
    plugin: bool,
}

#[derive(Default)]
struct Design {
    plugin: Option<String>,
    components: Vec<Component>,
    revision: u64,
    asked: Vec<String>,
    /// Held by a joint: a move is put back.
    held: Option<String>,
    not_allowed: bool,
    /// Items that are not taken, with `cannot read this file`.
    refused: Vec<String>,
    /// Nothing is read again.
    busy: bool,
    /// Another design is in front.
    other: bool,
    /// The outline of the board bodies that were cut, mm.
    cut: Option<Vec<[f64; 2]>>,
    thickness: f64,
    /// Nothing can be renamed.
    no_names: bool,
    open: Vec<TcpStream>,
}

struct Program {
    dir: PathBuf,
    port: u16,
    design: Arc<Mutex<Design>>,
}

impl Program {
    fn start(dir: &Path) -> Program {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(format!("{port}.token")), "secret\n").unwrap();
        std::fs::write(dir.join(format!("{port}.pid")), "1 control").unwrap();
        let design = Arc::new(Mutex::new(Design::default()));
        let shared = design.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let stream = stream.unwrap();
                shared
                    .lock()
                    .unwrap()
                    .open
                    .push(stream.try_clone().unwrap());
                let shared = shared.clone();
                std::thread::spawn(move || serve(stream, &shared));
            }
        });
        let dir = dir.to_path_buf();
        Program { dir, port, design }
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.design.lock().unwrap().asked)
    }

    fn close(&self) {
        let _ = std::fs::remove_file(self.dir.join(format!("{}.token", self.port)));
        for s in self.design.lock().unwrap().open.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

fn serve(stream: TcpStream, design: &Mutex<Design>) {
    let mut out = stream.try_clone().unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let q: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(q["token"], "secret");
        let (command, params) = match q["method"].as_str().unwrap() {
            "engine.execute" => (
                q["params"]["command"].as_str().unwrap(),
                &q["params"]["params"],
            ),
            method => (method, &q["params"]),
        };
        let mut a = match design.lock().unwrap().answer(command, params) {
            Ok(r) => json!({"ok": true, "result": r}),
            Err(why) => json!({"ok": false, "error": why}),
        };
        a["id"] = q["id"].clone();
        if writeln!(out, "{a}").is_err() {
            return;
        }
    }
}

impl Design {
    fn answer(&mut self, command: &str, p: &Value) -> Result<Value, String> {
        let text = |k: &str| p[k].as_str().unwrap().to_string();
        let numbers = |k: &str| -> Vec<f64> {
            p[k].as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect()
        };
        Ok(match command {
            "document.revision" => {
                let id = if self.other { "d-2" } else { "d-1" };
                json!({"document_id": id, "revision": self.revision})
            }
            "document.list" => json!({"documents": [
                {"active": false, "name": "Other", "path": null}, {"active": true, "name": "Car", "path": null}
            ]}),
            "plugin.list" => {
                let of = |v: &String| json!({"manifest": {"id": "tracetium", "version": v}, "disabled": false});
                json!({"plugins": self.plugin.iter().map(of).collect::<Vec<_>>()})
            }
            "component.links" => {
                let one = |(n, c): (usize, &Component)| {
                    let importer = match c.plugin {
                        true => json!({"plugin": "tracetium", "format": "tracetium.board"}),
                        false => json!({"format": "step"}),
                    };
                    let mut l = json!({"component": n + 1, "name": c.name, "file": c.file, "importer": importer});
                    match self.not_allowed {
                        true => l["state"] = json!("not_allowed"),
                        false => l["changed"] = json!(std::fs::read(&c.file).unwrap() != c.read),
                    }
                    l
                };
                json!({"links": self.components.iter().enumerate().map(one).collect::<Vec<_>>()})
            }
            "component.list" => {
                let one = |(n, c): (usize, &Component)| {
                    let bodies = match c.plugin {
                        true => vec![format!("PCB ({})", n + 1), "R1".into()],
                        false => vec!["PCB".to_string()],
                    };
                    json!({"id": n + 1, "name": c.name, "bodies": bodies,
                        "occurrences": [{"id": 100 + n, "parent": 0, "transform": columns(&c.matrix)}]})
                };
                json!({"components": self.components.iter().enumerate().map(one).collect::<Vec<_>>()})
            }
            "component.insert_design" | "file.insert_step" => {
                self.revision += 1;
                self.asked.push(format!("insert {}", text("name")));
                assert!(!self.other, "placed in the wrong design");
                if self.refused.contains(&text("name")) {
                    return Err("cannot read this file".into());
                }
                let file = PathBuf::from(text("path"));
                self.components.push(Component {
                    name: text("name"),
                    read: std::fs::read(&file).map_err(|e| e.to_string())?,
                    file,
                    matrix: numbers("matrix"),
                    plugin: command == "component.insert_design",
                });
                json!({})
            }
            "model.body_features" => {
                let link = json!({"id": 3, "name": "MB1"});
                let mut features = vec![link];
                features.extend(
                    self.cut
                        .iter()
                        .map(|_| json!({"id": 9, "name": "Extrude1"})),
                );
                json!({"bodies": [{"body": p["body"], "features": features}]})
            }
            "model.edges" => {
                self.asked.push(format!("edges {}", text("body")));
                let cut = self.cut.as_ref().unwrap();
                let m = &self.components[0].matrix;
                let there = |x: f64, y: f64, z: f64| {
                    let row = |r: usize| {
                        m[r * 4] * x + m[r * 4 + 1] * y + m[r * 4 + 2] * z + m[r * 4 + 3]
                    };
                    json!([row(0), row(1), row(2)])
                };
                let mut edges = Vec::new();
                for z in [0.0, self.thickness] {
                    for (i, a) in cut.iter().enumerate() {
                        let b = cut[(i + 1) % cut.len()];
                        edges.push(json!({
                            "start": there(a[0], a[1], z), "end": there(b[0], b[1], z),
                            "mid": there((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, z),
                            "length": (a[0] - b[0]).hypot(a[1] - b[1])
                        }));
                    }
                }
                json!({"body": p["body"], "edges": edges})
            }
            "component.rename" if self.no_names => {
                self.asked.push("rename refused".into());
                return Err("a linked design keeps it".into());
            }
            "component.rename" => {
                let c = &mut self.components[p["component"].as_u64().unwrap() as usize - 1];
                self.revision += 1;
                self.asked.push(format!("rename {}", c.name));
                c.name = text("name");
                json!({})
            }
            "component.update_links" => {
                if self.busy {
                    return Err("a sketch is open".into());
                }
                self.revision += 1;
                for id in p["components"].as_array().unwrap() {
                    let c = &mut self.components[id.as_u64().unwrap() as usize - 1];
                    self.asked.push(format!("read {}", c.name));
                    c.read = std::fs::read(&c.file).unwrap();
                }
                json!({"failed": [], "warnings": ["Tracetium: Board Demo from Tracetium, 1 parts with a 3D model"]})
            }
            "occurrence.move" => {
                let c = &mut self.components[p["occurrence"].as_u64().unwrap() as usize - 100];
                self.asked.push(format!("move {}", c.name));
                assert!(!self.other, "moved in the wrong design");
                if self.refused.contains(&c.name) {
                    return Err("cannot read this file".into());
                }
                if self.held.as_ref() != Some(&c.name) {
                    self.revision += 1;
                    c.matrix = numbers("to_matrix");
                }
                json!({"transform": columns(&c.matrix)})
            }
            "plugin.install" => {
                assert_eq!(std::fs::read_to_string(text("path")).unwrap(), "package");
                self.plugin = Some("2".into());
                json!({})
            }
            c => return Err(format!("unknown command {c}")),
        })
    }
}

/// SolidCraft takes a matrix by rows and lists it by columns, the identity as nothing.
fn columns(rows: &[f64]) -> Value {
    let row = |r: usize, c: usize| match r {
        3 => f64::from(u8::from(c == 3)),
        _ => rows[r * 4 + c],
    };
    let m: Vec<Vec<f64>> = (0..4)
        .map(|c| (0..4).map(|r| row(r, c)).collect())
        .collect();
    let one = (0..4).all(|c| (0..4).all(|r| m[c][r] == f64::from(u8::from(c == r))));
    if one {
        Value::Null
    } else {
        json!(m)
    }
}

/// A new folder with the sample project and an assembly of its board (`MB1`) and a STEP part (`case`).
fn assembly(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-solidcraft-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_sample_project(&dir).unwrap();
    std::fs::write(dir.join("case.step"), "one").unwrap();
    let mut asm = Assembly::new("Car", &mut OsIds).unwrap();
    asm.add_board(&mut OsIds, "Demo.PrjPcb", "Demo.PcbDoc")
        .unwrap();
    asm.restore_part(PartUse::new(&mut OsIds, "case", "case.step"))
        .unwrap();
    let doc = dir.join("Car.TrMbd");
    std::fs::write(&doc, asm.to_text().unwrap()).unwrap();
    (dir, doc)
}

fn edit(doc: &Path, change: impl FnOnce(&mut Assembly)) {
    let mut asm = Assembly::from_bytes(&std::fs::read(doc).unwrap()).unwrap();
    change(&mut asm);
    std::fs::write(doc, asm.to_text().unwrap()).unwrap();
}

fn shift_board(asm: &mut Assembly, mm: i64) {
    let id = asm.boards().next().unwrap().id();
    let mut b = asm.remove_board(id).unwrap();
    b.transform.origin[0] = mm * MM;
    asm.restore_board(b).unwrap();
}

/// Looks until a saved file counts as written; everything said.
fn looks(link: &mut LiveLink, doc: &Path) -> (Status, Vec<String>) {
    let mut all = Vec::new();
    for _ in 0..3 {
        all.extend(link.look(&[doc.to_path_buf()], true).1);
    }
    (link.look(&[doc.to_path_buf()], true).0, all)
}

fn places(status: &Status, doc: &Path) -> Vec<(String, Place)> {
    let doc = status.docs[doc].as_ref().unwrap();
    doc.rows
        .iter()
        .map(|r| (r.name.clone(), r.place.clone()))
        .collect()
}

fn is(status: &Status, doc: &Path, board: Place, part: Place) {
    let want = [("MB1".to_string(), board), ("case".to_string(), part)];
    assert_eq!(places(status, doc), want);
}

#[test]
fn a_design_follows_the_saved_assembly() {
    let (dir, doc) = assembly("follow");
    let control = dir.join("control");
    let mut link = LiveLink::new("2").in_dir(&control);
    let (s, _) = looks(&mut link, &doc);
    assert!(!s.connected && s.trouble.is_none());
    is(&s, &doc, Place::NotThere, Place::NotThere);

    // it connects by itself; without the plugin nothing is placed
    let p = Program::start(&control);
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(
        (s.connected, &s.plugin, s.design.as_str()),
        (true, &Plugin::Missing, "Car")
    );
    let mut go = |_: &str, _: usize, _: usize| true;
    assert!(link.place(&doc, Do::Add, &mut go).is_err());
    let zip = dir.join("plugin.zip");
    std::fs::write(&zip, "package").unwrap();
    link.install_plugin(&zip).unwrap();

    let said = link.place(&doc, Do::Add, &mut go).unwrap();
    assert_eq!(p.asked(), ["insert MB1", "insert case"], "{said:?}");
    let (s, said) = looks(&mut link, &doc);
    is(&s, &doc, Place::Same, Place::Same);
    assert!(said.is_empty() && p.asked().is_empty(), "{said:?}");
    // a second time there is nothing to place
    link.place(&doc, Do::Add, &mut go).unwrap();
    assert!(p.asked().is_empty());

    // a saved board and a part whose file changed are read again, and only they
    let board = dir.join("Demo.PcbDoc");
    let mut bytes = std::fs::read(&board).unwrap();
    bytes.push(0);
    std::fs::write(&board, bytes).unwrap();
    let (_, said) = looks(&mut link, &doc);
    assert_eq!(
        (p.asked(), said.len()),
        (vec!["read MB1".to_string()], 1),
        "{said:?}"
    );
    std::fs::write(dir.join("case.step"), "other").unwrap();
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["read case"]);

    // moved in the assembly
    edit(&doc, |a| shift_board(a, 15));
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1"]);
    assert_eq!(p.design.lock().unwrap().components[0].matrix[3], 15.0);
    is(&s, &doc, Place::Same, Place::Same);

    // held by a joint: said once, not tried for ever
    p.design.lock().unwrap().held = Some("MB1".into());
    edit(&doc, |a| shift_board(a, 20));
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1"]);
    assert!(said.len() == 1 && said[0].contains("joints"), "{said:?}");
    is(&s, &doc, Place::Elsewhere, Place::Same);
    p.design.lock().unwrap().held = None;
    link.place(&doc, Do::Move, &mut go).unwrap();
    assert_eq!(p.asked(), ["move MB1"]);

    // added and removed
    edit(&doc, |a| {
        let old = a.parts().next().unwrap().id();
        a.remove_part(old).unwrap();
        a.restore_part(PartUse::new(&mut OsIds, "lid", "case.step"))
            .unwrap();
    });
    let (_, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["insert lid"]);
    assert!(
        said.iter()
            .any(|l| l.contains("case is no longer in the assembly")),
        "{said:?}"
    );
    p.close();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_moved_in_the_design_is_left_to_the_user() {
    let (dir, doc) = assembly("mine");
    let p = Program::start(&dir.join("control"));
    p.design.lock().unwrap().plugin = Some("2".into());
    let mut link = LiveLink::new("2").in_dir(&p.dir);
    link.place(&doc, Do::Add, &mut |_, _, _| true).unwrap();
    {
        let mut d = p.design.lock().unwrap();
        (d.components[1].matrix[7], d.revision) = (5.0, d.revision + 1);
        d.asked.clear();
    }
    let (s, _) = looks(&mut link, &doc);
    is(&s, &doc, Place::Same, Place::Elsewhere);
    // a change of the board does not pull the part back
    edit(&doc, |a| shift_board(a, 1));
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1"]);

    // switched off, a save changes nothing, and what was missed then is not done by itself later
    edit(&doc, |a| shift_board(a, 2));
    for _ in 0..3 {
        link.look(std::slice::from_ref(&doc), false);
    }
    let (s, _) = looks(&mut link, &doc);
    assert!(p.asked().is_empty());
    is(&s, &doc, Place::Elsewhere, Place::Elsewhere);
    p.close();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_restarted_program_is_found_again() {
    let (dir, doc) = assembly("restart");
    let control = dir.join("control");
    let p = Program::start(&control);
    p.design.lock().unwrap().plugin = Some("1".into());
    let mut link = LiveLink::new("2").in_dir(&control);
    // an older plugin still reads boards
    link.place(&doc, Do::Add, &mut |_, _, _| true).unwrap();
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(s.plugin, Plugin::Other("1".into()));
    p.close();
    let (s, _) = looks(&mut link, &doc);
    assert!(!s.connected, "{s:?}");

    let again = Program::start(&control);
    {
        let mut d = again.design.lock().unwrap();
        d.components = p.design.lock().unwrap().components.clone();
        d.not_allowed = true;
    }
    let (s, _) = looks(&mut link, &doc);
    assert!(s.connected);
    // why it is not read is said
    let Place::Older(why) = &places(&s, &doc)[0].1 else {
        panic!("{s:?}")
    };
    assert!(why.contains("save the design"), "{why}");
    again.close();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stopped_it_keeps_what_is_placed() {
    let (dir, doc) = assembly("stop");
    let p = Program::start(&dir.join("control"));
    p.design.lock().unwrap().plugin = Some("2".into());
    let mut link = LiveLink::new("2").in_dir(&p.dir);
    link.place(&doc, Do::Add, &mut |name, n, of| {
        assert_eq!((name, of), (["MB1", "case"][n], 2));
        n < 1
    })
    .unwrap();
    let (s, _) = looks(&mut link, &doc);
    is(&s, &doc, Place::Same, Place::NotThere);
    assert_eq!(p.asked(), ["insert MB1"]);
    p.close();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The sample board with 3D bodies on its first part: a STEP model twice and an extruded one.
fn board_with_bodies(path: &Path) -> Vec<u8> {
    const ID: &str = "{0A1B2C3D-0000-4000-8000-000000000603}";
    let body = |props: &str| {
        // head: layer, flags, no net, no polygon, the first component
        let mut r = vec![57u8, 0x0c, 0, 0xff, 0xff, 0xff, 0xff, 0, 0];
        r.extend([0xffu8; 9]);
        let props = format!("|V7_LAYER=MECHANICAL13|MODEL.2D.X=600mil|MODEL.2D.Y=600mil|{props}\0");
        r.extend((props.len() as u32).to_le_bytes());
        r.extend(props.as_bytes());
        r.extend(4u32.to_le_bytes());
        for (x, y) in [
            (5.6e6, 5.8e6),
            (6.4e6, 5.8e6),
            (6.4e6, 6.2e6),
            (5.6e6, 6.2e6),
        ] {
            r.extend(f64::to_le_bytes(x));
            r.extend(f64::to_le_bytes(y));
        }
        let mut out = vec![12u8];
        out.extend((r.len() as u32).to_le_bytes());
        out.extend(r);
        out
    };
    let step = format!("MODEL.MODELTYPE=1|MODELID={ID}|MODEL.3D.DZ=2mil|OVERALLHEIGHT=20mil");
    let extruded = "MODEL.MODELTYPE=0|STANDOFFHEIGHT=4mil|OVERALLHEIGHT=40mil";
    let model = format!("|ID={ID}|NAME=C0603.step|CHECKSUM=1|DZ=0mil|EMBED=TRUE\0");
    let mut models = (model.len() as u32).to_le_bytes().to_vec();
    models.extend(model.as_bytes());
    let text = tr_3d::synth::chip_0603().to_string();
    let text = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);

    tr_io_refeda::sample::write_sample_pcbdoc(path).unwrap();
    let mut file = cfb::open_rw(path).unwrap();
    file.create_storage("/ComponentBodies6").unwrap();
    file.create_storage("/Models").unwrap();
    for (name, bytes) in [
        (
            "/ComponentBodies6/Data",
            [body(&step), body(extruded), body(&step)].concat(),
        ),
        ("/Models/Data", models),
        ("/Models/0", text),
    ] {
        file.create_stream(name).unwrap().write_all(&bytes).unwrap();
    }
    file.flush().unwrap();
    drop(file);
    std::fs::read(path).unwrap()
}

/// The names of the bodies are the designators, as many as the STEP text has solids.
#[test]
fn a_board_becomes_a_design_with_named_bodies() {
    let (dir, _) = assembly("design");
    let bytes = board_with_bodies(&dir.join("Bodies.PcbDoc"));
    let d = board_design("Demo.PcbDoc", &bytes).unwrap();
    let design: Value = serde_json::from_str(&d.json).unwrap();
    let import = &design["features"][0];
    let names: Vec<&str> = import["body_names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(names[0], "PCB");
    // the board, the model placed twice (its text is in the file once), the extruded body
    let step = import["step"].as_str().unwrap();
    let solids = tr_3d::synth::chip_0603()
        .to_string()
        .matches("MANIFOLD_SOLID_BREP(")
        .count();
    assert_eq!(names.len(), 1 + 2 * solids + 1);
    assert_eq!(step.matches("MANIFOLD_SOLID_BREP(").count(), 1 + solids + 1);
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &bytes).unwrap();
    for n in &names[1..] {
        let part = n.split(" (").next().unwrap();
        assert!(
            board.components().iter().any(|c| c.designator == part),
            "{n}"
        );
    }
    let report: Value = serde_json::from_str(&d.report).unwrap();
    assert!(report["summary"]
        .as_str()
        .unwrap()
        .starts_with("Board Demo from Tracetium"));
    // the same file gives the same design, so nothing drawn against it loses its reference
    assert_eq!(board_design("Demo.PcbDoc", &bytes).unwrap().json, d.json);
    // a damaged file is an error, never a crash
    for cut in [0, 10, 600, bytes.len() / 2] {
        let _ = board_design("Demo.PcbDoc", &bytes[..cut]);
    }
    assert!(board_design("Demo.PcbDoc", b"no board").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What the reader of the board could not use is in the report SolidCraft shows, and parts are counted only when their
/// body is there.
#[test]
fn damaged_records_are_in_the_report() {
    let (dir, _) = assembly("damaged");
    let file = dir.join("Bodies.PcbDoc");
    board_with_bodies(&file);
    let put = |name: &str, bytes: &[u8]| {
        let mut f = cfb::open_rw(&file).unwrap();
        f.create_stream(name).unwrap().write_all(bytes).unwrap();
        f.flush().unwrap();
        drop(f);
        let bytes = std::fs::read(&file).unwrap();
        let d = board_design("Demo.PcbDoc", &bytes).unwrap();
        let (_, read) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &bytes).unwrap();
        (serde_json::from_str::<Value>(&d.report).unwrap(), read)
    };
    let lines = |r: &Value| -> Vec<String> {
        let items = r["items"].as_array().unwrap().iter();
        let records = items.filter(|i| i["code"] == "record");
        records
            .map(|i| i["message"].as_str().unwrap().to_string())
            .collect()
    };
    let (report, read) = put("/Pads6/Data", &[2, 1, 0, 0, 0, 0]);
    assert!(!read.skipped.is_empty());
    let said = lines(&report);
    assert!(read.skipped.iter().all(|l| said.contains(l)), "{said:?}");

    // without the data of the model only the extruded body is left
    let summary = |r: &Value| r["summary"].as_str().unwrap().to_string();
    let all = summary(&report);
    let (report, _) = put("/ComponentBodies6/Data", &[]);
    assert_ne!(summary(&report), all);
    assert!(summary(&report).contains(", 0 parts"), "{report}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The assembly placed in a design, and what is needed to go on from there.
fn placed(tag: &str) -> (PathBuf, PathBuf, Program, LiveLink) {
    let (dir, doc) = assembly(tag);
    let p = Program::start(&dir.join("control"));
    p.design.lock().unwrap().plugin = Some("2".into());
    let mut link = LiveLink::new("2").in_dir(&p.dir);
    link.place(&doc, Do::Add, &mut |_, _, _| true).unwrap();
    looks(&mut link, &doc);
    p.asked();
    (dir, doc, p, link)
}

fn add_parts(doc: &Path, names: &[&str]) {
    edit(doc, |a| {
        for n in names {
            a.restore_part(PartUse::new(&mut OsIds, n, "case.step"))
                .unwrap();
        }
    });
}

#[test]
fn a_refused_item_does_not_stop_the_others() {
    let (dir, doc, p, mut link) = placed("refused");
    p.design.lock().unwrap().refused = vec!["MB1".into(), "bad".into()];
    edit(&doc, |a| shift_board(a, 20));
    add_parts(&doc, &["bad", "good"]);
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1", "insert bad", "insert good"]);
    let of = |name: &str| said.iter().filter(|l| l.contains(name)).count();
    assert_eq!((said.len(), of("MB1"), of("bad")), (3, 1, 1), "{said:?}");
    assert!(said.iter().all(|l| l.contains("Car")), "{said:?}");
    let state: Vec<Place> = places(&s, &doc).into_iter().map(|(_, p)| p).collect();
    assert_eq!(
        state,
        [Place::Elsewhere, Place::NotThere, Place::Same, Place::Same]
    );
    // not again every second, but it does come in once SolidCraft takes it
    assert!(looks(&mut link, &doc).1.is_empty() && p.asked().is_empty());
    p.design.lock().unwrap().refused.clear();
    std::thread::sleep(std::time::Duration::from_secs(11));
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1", "insert bad"], "{said:?}");
    assert!(places(&s, &doc).iter().all(|(_, p)| *p == Place::Same));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_joint_is_said_once_next_to_a_refused_item() {
    let (dir, doc, p, mut link) = placed("joint");
    {
        let mut d = p.design.lock().unwrap();
        (d.held, d.refused) = (Some("MB1".into()), vec!["bad".into()]);
    }
    edit(&doc, |a| shift_board(a, 20));
    add_parts(&doc, &["bad"]);
    let (_, mut said) = looks(&mut link, &doc);
    said.extend(looks(&mut link, &doc).1);
    assert_eq!(p.asked(), ["move MB1", "insert bad"]);
    assert_eq!(said.len(), 2, "{said:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_goes_to_another_design() {
    let (dir, doc) = assembly("other");
    let p = Program::start(&dir.join("control"));
    p.design.lock().unwrap().plugin = Some("2".into());
    let mut link = LiveLink::new("2").in_dir(&p.dir);
    let design = p.design.clone();
    let mut switch = |_: &str, n: usize, _: usize| {
        design.lock().unwrap().other = n == 1;
        true
    };
    let said = link.place(&doc, Do::Add, &mut switch).unwrap();
    assert_eq!(p.asked(), ["insert MB1"]);
    assert!(
        said.len() == 2 && said[1].starts_with("[Error]") && said[1].contains("case"),
        "{said:?}"
    );
    // back in the first design the rest can be placed
    p.design.lock().unwrap().other = false;
    link.place(&doc, Do::Add, &mut |_, _, _| true).unwrap();
    assert_eq!(p.asked(), ["insert case"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_designator_renames_the_component() {
    let (dir, doc, p, mut link) = placed("rename");
    edit(&doc, |a| {
        let id = a.boards().next().unwrap().id();
        let mut b = a.remove_board(id).unwrap();
        b.designator = "MB7".into();
        b.transform.origin[0] = 5 * MM;
        a.restore_board(b).unwrap();
    });
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename MB1", "move MB7"], "{said:?}");
    assert_eq!(places(&s, &doc)[0], ("MB7".to_string(), Place::Same));
    assert_eq!(p.design.lock().unwrap().components.len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_reason_goes_when_the_board_is_read_by_hand() {
    let (dir, doc, p, mut link) = placed("hand");
    p.design.lock().unwrap().busy = true;
    let board = dir.join("Demo.PcbDoc");
    let mut bytes = std::fs::read(&board).unwrap();
    bytes.push(0);
    std::fs::write(&board, &bytes).unwrap();
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(
        places(&s, &doc)[0].1,
        Place::Older("a sketch is open".into())
    );
    {
        let mut d = p.design.lock().unwrap();
        d.components[0].read = bytes;
        d.revision += 1;
    }
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(places(&s, &doc)[0].1, Place::Same);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Another program took the port of a SolidCraft that was killed.
#[test]
fn timing_a_silent_port_does_not_hold_the_link() {
    let (dir, doc) = assembly("silent");
    let control = dir.join("control");
    std::fs::create_dir_all(&control).unwrap();
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    std::fs::write(control.join(format!("{port}.token")), "x").unwrap();
    std::fs::write(control.join(format!("{port}.pid")), "1 control").unwrap();
    let start = std::time::Instant::now();
    let (s, _) = LiveLink::new("2").in_dir(&control).look(&[doc], true);
    assert!(!s.connected && start.elapsed().as_secs() < 30);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn is_named(status: &Status, doc: &Path, name: &str, place: Place) {
    assert!(places(status, doc).contains(&(name.into(), place)));
}

/// Moves the first component in the design, as a user does it there.
fn drag(p: &Program, x: f64) {
    let mut d = p.design.lock().unwrap();
    d.components[0].matrix[3] = x;
    d.revision += 1;
}

#[test]
fn moved_on_both_sides_it_is_left_to_the_user() {
    let (dir, doc, p, mut link) = placed("both");
    drag(&p, 30.0);
    edit(&doc, |a| shift_board(a, 40));
    let (s, said) = looks(&mut link, &doc);
    assert!(p.asked().is_empty());
    assert!(
        said.len() == 1 && said[0].contains("MB1 was moved here and"),
        "{said:?}"
    );
    is(&s, &doc, Place::Elsewhere, Place::Same);
    // said once; also a further move here leaves it there
    edit(&doc, |a| shift_board(a, 41));
    assert!(looks(&mut link, &doc).1.is_empty() && p.asked().is_empty());
    // a new designator still reaches it, and a further move here leaves it there
    edit(&doc, |a| {
        let id = a.boards().next().unwrap().id();
        let mut b = a.remove_board(id).unwrap();
        b.designator = "MB7".into();
        a.restore_board(b).unwrap();
    });
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename MB1"], "{said:?}");
    is_named(&s, &doc, "MB7", Place::Elsewhere);
    edit(&doc, |a| shift_board(a, 43));
    assert!(looks(&mut link, &doc).1.is_empty() && p.asked().is_empty());
    // put back by hand it follows again
    link.place(&doc, Do::Move, &mut |_, _, _| true).unwrap();
    assert_eq!(p.asked(), ["move MB7"]);
    edit(&doc, |a| shift_board(a, 42));
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB7"]);
    is_named(&s, &doc, "MB7", Place::Same);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_board_moved_there_is_offered_here() {
    let (dir, doc, p, mut link) = placed("offered");
    drag(&p, 12.5);
    let (s, said) = looks(&mut link, &doc);
    assert!(p.asked().is_empty() && said.is_empty(), "{said:?}");
    let row = s.docs[&doc].as_ref().unwrap().rows[0].clone();
    assert_eq!(row.place, Place::Elsewhere);
    assert_eq!(
        (row.at.unwrap().origin, row.saved.origin),
        ([12 * MM + MM / 2, 0, 0], [0; 3])
    );
    // taken over and saved: nothing is moved, both have it there
    edit(&doc, |a| {
        let id = a.boards().next().unwrap().id();
        let mut b = a.remove_board(id).unwrap();
        b.transform = row.at.unwrap();
        a.restore_board(b).unwrap();
    });
    let (s, said) = looks(&mut link, &doc);
    assert!(p.asked().is_empty() && said.is_empty(), "{said:?}");
    is(&s, &doc, Place::Same, Place::Same);

    // moved on both sides: said once, nothing is decided for the user
    drag(&p, 30.0);
    edit(&doc, |a| shift_board(a, 40));
    let (s, said) = looks(&mut link, &doc);
    assert!(p.asked().is_empty());
    assert!(
        said.len() == 1 && said[0].contains("MB1 was moved here and"),
        "{said:?}"
    );
    is(&s, &doc, Place::Elsewhere, Place::Same);
    assert!(looks(&mut link, &doc).1.is_empty());
    // only that one is put back, and from then on it follows again
    link.put_back(&doc, "MB1").unwrap();
    assert_eq!(p.asked(), ["move MB1"]);
    edit(&doc, |a| shift_board(a, 41));
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB1"]);
    is(&s, &doc, Place::Same, Place::Same);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_board_cut_there_is_offered_here() {
    let (dir, doc, p, mut link) = placed("cut");
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &bytes).unwrap();
    let old = board.outline().clone();
    let mm = |v: i64| v as f64 / MM as f64;
    let mut corners: Vec<[f64; 2]> = old
        .vertices
        .iter()
        .map(|v| [mm(v.p.x), mm(v.p.y)])
        .collect();
    assert!(
        corners.len() == 4 && !old.has_arcs(),
        "the sample is a rectangle"
    );
    {
        let mut d = p.design.lock().unwrap();
        d.thickness = board.stackup().thickness() as f64 / MM as f64;
        d.cut = Some(corners.clone());
        d.components[0].matrix[3] = 70.0;
        d.revision += 1;
    }
    // a cut that takes nothing off is no change
    let outline = |s: &Status| s.docs[&doc].as_ref().unwrap().rows[0].outline.clone();
    let (s, _) = looks(&mut link, &doc);
    assert_eq!((outline(&s), p.asked().len()), (None, 1));

    // the first corner taken off
    let [x, y] = corners[0];
    let towards = |to: [f64; 2]| {
        [
            x + (to[0] - x).signum() * f64::from(to[0] != x) * 3.0,
            y + (to[1] - y).signum() * f64::from(to[1] != y) * 3.0,
        ]
    };
    let (last, next) = (towards(corners[3]), towards(corners[1]));
    corners.splice(0..1, [last, next]);
    {
        let mut d = p.design.lock().unwrap();
        d.cut = Some(corners.clone());
        d.revision += 1;
    }
    let (s, said) = looks(&mut link, &doc);
    let new = outline(&s).unwrap().new.unwrap();
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(p.asked(), ["edges PCB (1)"], "asked once for a change");
    assert_eq!(new.vertices.len(), 5);
    let kept = old.vertices[1..].iter().all(|v| new.vertices.contains(v));
    assert!(kept, "what was not cut stays exactly as it was");
    let taken = (old.signed_area().abs() - new.signed_area().abs()) / (MM as f64).powi(2);
    assert!((taken - 4.5).abs() < 1e-3, "{taken}");
    // the board opened alone tells the same
    let alone = dir.join("Demo.PcbDoc");
    let (s, _) = looks(&mut link, &alone);
    assert_eq!(
        s.docs[&alone].as_ref().unwrap().rows[0]
            .outline
            .clone()
            .unwrap()
            .new
            .unwrap(),
        new
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_name_is_tried_again() {
    let (dir, doc, p, mut link) = placed("noname");
    p.design.lock().unwrap().no_names = true;
    let name = |to: &str| {
        edit(&doc, |a| {
            let id = a.boards().next().unwrap().id();
            let mut b = a.remove_board(id).unwrap();
            b.designator = to.into();
            a.restore_board(b).unwrap();
        });
    };
    name("MB7");
    let (_, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename refused"]);
    assert!(
        said.len() == 1 && said[0].contains("MB7 was not renamed"),
        "{said:?}"
    );
    p.design.lock().unwrap().no_names = false;
    std::thread::sleep(std::time::Duration::from_secs(11));
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename MB1"]);
    assert_eq!(p.design.lock().unwrap().components.len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_items_change_their_designators() {
    let (dir, doc, p, mut link) = placed("swap");
    std::fs::write(dir.join("lid.step"), "two").unwrap();
    edit(&doc, |a| {
        a.restore_part(PartUse::new(&mut OsIds, "lid", "lid.step"))
            .unwrap();
    });
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["insert lid"]);
    edit(&doc, |a| {
        let ids: Vec<_> = a.parts().map(|p| p.id()).collect();
        let mut parts: Vec<_> = ids.iter().map(|i| a.remove_part(*i).unwrap()).collect();
        for p in &mut parts {
            p.designator = if p.designator == "lid" { "case" } else { "lid" }.into();
        }
        for p in parts {
            a.restore_part(p).unwrap();
        }
    });
    let (s, said) = looks(&mut link, &doc);
    let mut asked = p.asked();
    asked.sort();
    assert_eq!(asked, ["rename case", "rename lid"], "{said:?}");
    assert!(places(&s, &doc).iter().all(|(_, p)| *p == Place::Same));
    let d = p.design.lock().unwrap();
    let names: Vec<_> = d
        .components
        .iter()
        .map(|c| {
            (
                c.name.as_str(),
                c.file.file_name().unwrap().to_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(names[1..], [("lid", "case.step"), ("case", "lid.step")]);
    drop(d);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_only_item_gets_another_designator() {
    let (dir, doc, p, mut link) = placed("only");
    // the assembly has nothing else in the design
    edit(&doc, |a| {
        let id = a.parts().next().unwrap().id();
        a.remove_part(id).unwrap();
    });
    looks(&mut link, &doc);
    let name = |to: &str, x: i64| {
        edit(&doc, |a| {
            let id = a.boards().next().unwrap().id();
            let mut b = a.remove_board(id).unwrap();
            b.designator = to.into();
            a.restore_board(b).unwrap();
            shift_board(a, x);
        });
    };
    name("MB7", 0);
    let (s, said) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename MB1"], "{said:?}");
    assert_eq!(places(&s, &doc), [("MB7".into(), Place::Same)]);
    // refused once, together with a move: both are done later, and it is still followed after that
    p.design.lock().unwrap().no_names = true;
    name("MB8", 15);
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename refused"]);
    p.design.lock().unwrap().no_names = false;
    std::thread::sleep(std::time::Duration::from_secs(11));
    looks(&mut link, &doc);
    assert_eq!(p.asked(), ["rename MB7", "move MB8"]);
    edit(&doc, |a| shift_board(a, 16));
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move MB8"]);
    assert_eq!(places(&s, &doc), [("MB8".into(), Place::Same)]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_item_takes_the_designator_of_a_renamed_one() {
    let (dir, doc, p, mut link) = placed("reuse");
    edit(&doc, |a| {
        let id = a.parts().next().unwrap().id();
        let mut old = a.remove_part(id).unwrap();
        old.designator = "zcase".into();
        a.restore_part(old).unwrap();
        a.restore_part(PartUse::new(&mut OsIds, "case", "case.step"))
            .unwrap();
    });
    let (s, said) = looks(&mut link, &doc);
    let mut asked = p.asked();
    asked.sort();
    assert_eq!(asked, ["insert case", "rename case"], "{said:?}");
    assert_eq!(places(&s, &doc).len(), 3);
    assert!(places(&s, &doc).iter().all(|(_, p)| *p == Place::Same));
    let names = |p: &Program| -> Vec<String> {
        let d = p.design.lock().unwrap();
        d.components.iter().map(|c| c.name.clone()).collect()
    };
    assert_eq!(names(&p), ["MB1", "zcase", "case"]);

    // two of one file change their designators: the components keep what is drawn against them
    edit(&doc, |a| {
        let ids: Vec<_> = a.parts().map(|p| p.id()).collect();
        let mut parts: Vec<_> = ids.iter().map(|i| a.remove_part(*i).unwrap()).collect();
        for p in &mut parts {
            p.designator = if p.designator == "case" {
                "zcase"
            } else {
                "case"
            }
            .into();
        }
        for p in parts {
            a.restore_part(p).unwrap();
        }
    });
    looks(&mut link, &doc);
    p.asked();
    assert_eq!(names(&p), ["MB1", "case", "zcase"]);

    // one is taken out and another added under its name, somewhere else
    edit(&doc, |a| {
        let id = a.parts().find(|p| p.designator == "case").unwrap().id();
        a.remove_part(id).unwrap();
        let mut new = PartUse::new(&mut OsIds, "case", "case.step");
        new.transform.origin[0] = 9 * MM;
        a.restore_part(new).unwrap();
    });
    let (s, _) = looks(&mut link, &doc);
    assert_eq!(p.asked(), ["move case"]);
    assert!(places(&s, &doc).iter().all(|(_, p)| *p == Place::Same));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_item_takes_the_designator_of_a_removed_one() {
    for at_once in [false, true] {
        let (dir, doc, p, mut link) = placed(if at_once { "taken1" } else { "taken2" });
        edit(&doc, |s| {
            for (name, x) in [("a", 1), ("b", 2)] {
                let mut part = PartUse::new(&mut OsIds, name, "case.step");
                part.transform.origin[0] = x * MM;
                s.restore_part(part).unwrap();
            }
        });
        looks(&mut link, &doc);
        let part = |s: &mut Assembly, name: &str| {
            let id = s.parts().find(|p| p.designator == name).unwrap().id();
            s.remove_part(id).unwrap()
        };
        let mut removed = None;
        edit(&doc, |s| removed = Some(part(s, "a")));
        if !at_once {
            looks(&mut link, &doc);
        }
        edit(&doc, |s| {
            let mut b = part(s, "b");
            b.designator = "a".into();
            s.restore_part(b).unwrap();
        });
        p.asked();
        let (s, said) = looks(&mut link, &doc);
        assert_eq!(p.asked(), ["rename b"], "{said:?}");
        assert!(places(&s, &doc).contains(&("a".into(), Place::Same)));
        edit(&doc, |s| {
            let mut b = part(s, "a");
            b.transform.origin[0] = 7 * MM;
            s.restore_part(b).unwrap();
        });
        let (s, said) = looks(&mut link, &doc);
        assert_eq!(p.asked(), ["move a"], "{said:?}");
        assert!(places(&s, &doc).contains(&("a".into(), Place::Same)));
        let there = |p: &Program| -> Vec<(String, f64)> {
            let d = p.design.lock().unwrap();
            let new = d.components[2..].iter();
            new.map(|c| (c.name.clone(), c.matrix[3])).collect()
        };
        assert_eq!(there(&p), [("a".into(), 1.0), ("a".into(), 7.0)]);

        // both taken out and the first one back again: it is its own component, nothing is placed twice
        edit(&doc, |s| drop(part(s, "a")));
        looks(&mut link, &doc);
        let mut back = removed.unwrap();
        back.designator = "a".into();
        edit(&doc, |s| s.restore_part(back).unwrap());
        looks(&mut link, &doc);
        assert_eq!(there(&p).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
