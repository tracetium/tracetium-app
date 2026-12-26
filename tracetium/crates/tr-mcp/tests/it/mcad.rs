//! QUEUE Q-237 step 2: the tool `get_mcad_snapshot` answers what is saved, only from the folders it may read.

use serde_json::json;
use std::path::PathBuf;
use tr_mcp::session::call;
use tr_model::assembly::Assembly;
use tr_model::our_id::OsIds;
use tr_ui::TracetiumApp;

struct Folder(PathBuf);
impl Folder {
    fn new(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("tr-mcp-snap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_open_project_and_nothing_outside_its_folder() {
    let (ours, other) = (Folder::new("ours"), Folder::new("other"));
    let prj = tr_io_refeda::sample::write_sample_project(&ours.0).unwrap();
    let away = tr_io_refeda::sample::write_sample_project(&other.0).unwrap();
    let mut app = TracetiumApp::new();
    app.projects_dir = None;
    let ask = |app: &mut TracetiumApp, a| call(app, "get_mcad_snapshot", &a);

    let none = ask(&mut app, json!({})).unwrap_err();
    assert_eq!(none.code, "no_project");
    let closed = ask(&mut app, json!({"project": away.display().to_string()})).unwrap_err();
    assert_eq!(closed.code, "not_allowed");

    app.open_project(&prj).unwrap();
    let messages = app.messages.clone();
    let d = ask(&mut app, json!({})).unwrap().data;
    let boards = d["boards"].as_array().unwrap();
    assert_eq!(boards.len(), 1);
    assert!(boards[0]["parts_total"].as_u64().unwrap() > 0);
    assert_eq!(
        boards[0]["parts"].as_array().unwrap().len() as u64,
        boards[0]["parts_total"].as_u64().unwrap()
    );
    assert_eq!((&d["left_out"], &d["unsaved"]), (&json!([]), &json!([])));
    assert_eq!(app.messages, messages);
    assert!(app.dirty_documents().is_empty());

    // a board of the same folder by its relative path; the same data as the project gives
    let b = ask(&mut app, json!({"project": "Demo.PcbDoc"}))
        .unwrap()
        .data;
    assert_eq!(b["boards"][0]["source_sha256"], boards[0]["source_sha256"]);
    let id = boards[0]["board_id"].as_str().unwrap();
    assert!(ask(&mut app, json!({"board": id})).is_ok());
    let unknown = ask(&mut app, json!({"board": "nope"})).unwrap_err();
    assert_eq!(unknown.code, "not_found");
    assert!(unknown.hint.unwrap().contains(id));

    for p in [away.display().to_string(), "../../etc/x.PrjPcb".to_string()] {
        let e = ask(&mut app, json!({"project": p})).unwrap_err();
        assert_eq!(e.code, "not_allowed", "{}", e.message);
    }
    // the folder allowed at start
    app.mcp_project_roots.push(other.0.clone());
    assert!(ask(&mut app, json!({"project": away.display().to_string()})).is_ok());
}

/// A relative path is checked against the folder it is opened from, and an assembly inside an allowed folder does not
/// open the boards outside it.
#[test]
fn a_relative_path_and_an_assembly_do_not_lead_outside() {
    let (ours, other) = (Folder::new("rel-ours"), Folder::new("rel-other"));
    tr_io_refeda::sample::write_sample_project(&ours.0).unwrap();
    tr_io_refeda::sample::write_sample_project(&other.0).unwrap();
    let mut app = TracetiumApp::new();
    app.projects_dir = None;
    app.mcp_project_roots.push(ours.0.clone());

    // a file of the working folder, which is not allowed, under a name the allowed folder has too
    let here = PathBuf::from("Cargo.toml");
    assert!(here.is_file());
    std::fs::write(ours.0.join("Cargo.toml"), "").unwrap();
    let e = call(
        &mut app,
        "get_mcad_snapshot",
        &json!({"project": "Cargo.toml"}),
    )
    .unwrap_err();
    assert_eq!(e.code, "not_allowed", "{}", e.message);

    let other_name = other.0.file_name().unwrap().to_str().unwrap();
    for (project, code) in [
        (format!("../{other_name}/Demo.PrjPcb"), Some("not_allowed")),
        (
            format!("../{other_name}/Gone/x.PrjPcb"),
            Some("not_allowed"),
        ),
        ("Demo.PrjPcb".to_string(), None),
    ] {
        let mut asm = Assembly::new("Pair", &mut OsIds).unwrap();
        asm.add_board(&mut OsIds, &project, "Demo.PcbDoc").unwrap();
        let file = ours.0.join("Pair.TrMbd");
        std::fs::write(&file, asm.to_text().unwrap()).unwrap();
        let got = call(
            &mut app,
            "get_mcad_snapshot",
            &json!({"project": file.display().to_string()}),
        );
        assert_eq!(got.as_ref().err().map(|e| e.code), code);
    }
}

/// The library a project names outside the folder is not opened, and the answer says so.
#[test]
fn a_library_outside_is_named_and_not_opened() {
    let (ours, other) = (Folder::new("lib-ours"), Folder::new("lib-other"));
    let prj = tr_io_refeda::sample::write_sample_project(&ours.0).unwrap();
    std::fs::write(other.0.join("Away.PcbLib"), "no library").unwrap();
    let text = std::fs::read_to_string(&prj).unwrap();
    let n = text.matches("[Document").count() + 1;
    let other_name = other.0.file_name().unwrap().to_str().unwrap();
    let away = format!("[Document{n}]\r\nDocumentPath=../{other_name}/Away.PcbLib\r\n");
    std::fs::write(&prj, format!("{text}\r\n{away}")).unwrap();
    let mut app = TracetiumApp::new();
    app.projects_dir = None;
    app.mcp_project_roots.push(ours.0.clone());
    let given = json!({"project": prj.display().to_string()});
    let d = call(&mut app, "get_mcad_snapshot", &given).unwrap().data;
    let said = d["warnings"].to_string();
    assert!(
        said.contains("Away.PcbLib") && said.contains("not opened"),
        "{said}"
    );
    assert!(!said.contains("unparseable"), "{said}");
}
