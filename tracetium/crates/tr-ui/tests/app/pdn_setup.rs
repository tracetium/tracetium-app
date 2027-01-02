//! The power analysis setup of a board as a document of the application, without its panel: one undo step for one
//! change, its own file beside the project, and no byte of a design file changed.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tr_model::our_id::OurId;
use tr_pdn_tree::edit;
use tr_pdn_tree::settings::{DeviceKind, LoadCurrent, NetRole, PowerNetwork};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-pdns-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn open(prj: &Path) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app
}

/// Every file of the project folder with its bytes.
fn files(prj: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let dir = std::fs::read_dir(prj.parent().unwrap()).unwrap();
    let paths = dir.map(|e| e.unwrap().path());
    paths
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect()
}

fn take(app: &mut TracetiumApp, net: &str, role: NetRole) -> Result<bool, String> {
    app.edit_power_setup(DOC, "Tick Net", |doc, basis, ids| {
        edit::take_net(doc, &basis.netlist, net, role, ids).map(|_| ())
    })
}

/// Two nets and R1 as a load of 0.5 A between them.
fn fill(app: &mut TracetiumApp) {
    assert_eq!(take(app, "SIG", NetRole::Supply), Ok(true));
    assert_eq!(take(app, "GND", NetRole::Ground), Ok(true));
    let made = app.edit_power_setup(DOC, "Add Device", |doc, basis, ids| {
        let c = edit::component_ref(&basis.netlist.components[0]);
        let net = doc.nets[0].id;
        let id = edit::add_part(doc, &basis.netlist, &c, net, edit::Part::Load, ids)?;
        set_current(doc, id, 500_000);
        Ok(())
    });
    assert_eq!(made, Ok(true));
}

fn set_current(doc: &mut PowerNetwork, id: OurId, ua: i64) {
    let d = doc.devices.iter_mut().find(|d| d.id == id).unwrap();
    let DeviceKind::Load { current, .. } = &mut d.kind else {
        panic!("a load")
    };
    *current = LoadCurrent::Total(Some(ua));
}

fn setup(app: &mut TracetiumApp) -> Option<PowerNetwork> {
    app.power_setup(DOC).unwrap().cloned()
}

/// D8: saved beside the project and read back equal; every other file keeps its bytes, and the board is not marked.
#[test]
fn a_setup_is_saved_beside_the_project_and_the_board_keeps_its_bytes() {
    let prj = project("save");
    let before = files(&prj);
    let mut app = open(&prj);
    assert_eq!(setup(&mut app), None);
    fill(&mut app);
    let made = setup(&mut app).unwrap();
    assert_eq!(made.board.as_deref(), Some(DOC));
    assert_eq!(app.unsaved_power_setups(), [DOC]);
    assert_eq!(app.power_setup_name(DOC), "Demo.TrPdn");
    assert!(app.dirty_documents().is_empty(), "no design file changed");
    assert_eq!(files(&prj), before, "nothing is written before the save");
    assert!(app.save_power_setup(DOC));
    assert!(app.unsaved_power_setups().is_empty());

    let mut after = files(&prj);
    let own = prj.with_file_name("Demo.TrPdn");
    let text = after.remove(&own).expect("the setup file");
    assert_eq!(after, before);

    let mut again = open(&prj);
    // the file has its own order of nets and devices
    let read = setup(&mut again).unwrap();
    assert_eq!(read.to_text(), made.to_text());
    // reading marks nothing, and a save without a change writes the same bytes (D-162)
    assert!(again.unsaved_power_setups().is_empty());
    assert!(again.save_power_setup(DOC));
    assert_eq!(files(&prj)[&own], text);
}

/// Each change is one step; undo back to the saved state is not a change.
#[test]
fn each_change_is_one_step_and_undo_reaches_the_saved_state() {
    let prj = project("undo");
    let mut app = open(&prj);
    fill(&mut app);
    let label = |app: &TracetiumApp| {
        let s = app.pdn.setups.get(DOC).unwrap();
        (
            s.undo_label().map(str::to_string),
            s.redo_label().map(str::to_string),
        )
    };
    let full = setup(&mut app);
    assert_eq!(label(&app), (Some("Add Device".into()), None));
    assert!(app.save_power_setup(DOC));
    assert!(app.undo_power_setup(DOC, true));
    assert!(setup(&mut app).unwrap().devices.is_empty());
    assert_eq!(
        label(&app),
        (Some("Tick Net".into()), Some("Add Device".into()))
    );
    assert_eq!(app.unsaved_power_setups(), [DOC]);
    assert!(app.undo_power_setup(DOC, false));
    assert_eq!(setup(&mut app), full);
    assert!(app.unsaved_power_setups().is_empty(), "as saved");
    for _ in 0..3 {
        assert!(app.undo_power_setup(DOC, true));
    }
    assert!(!app.undo_power_setup(DOC, true), "nothing left");
    // a change that changes nothing is no step
    assert_eq!(
        app.edit_power_setup(DOC, "Nothing", |_, _, _| Ok(())),
        Ok(false)
    );
    // a new change ends what could be repeated
    assert_eq!(take(&mut app, "SIG", NetRole::Supply), Ok(true));
    assert!(!app.undo_power_setup(DOC, false));
}

/// A change that is refused, or leaves a document that breaks the format, changes nothing.
#[test]
fn a_refused_change_leaves_the_setup_as_it_was() {
    let mut app = open(&project("refused"));
    fill(&mut app);
    let before = setup(&mut app);
    assert!(take(&mut app, "NO_SUCH_NET", NetRole::Supply).is_err());
    let broken = app.edit_power_setup(DOC, "Break", |doc, _, _| {
        doc.nets.clear();
        Ok(())
    });
    assert!(broken.is_err());
    assert_eq!(setup(&mut app), before);
    assert_eq!(
        app.pdn.setups.get(DOC).unwrap().undo_label(),
        Some("Add Device")
    );
    assert!(app.power_basis("Other.PcbDoc").is_err());
}

/// A file that cannot be read is named and never written over.
#[test]
fn an_unreadable_file_is_reported_and_kept() {
    let prj = project("broken");
    let own = prj.with_file_name("Demo.TrPdn");
    std::fs::write(&own, "{ not a setup").unwrap();
    let mut app = open(&prj);
    let e = app.power_setup(DOC).unwrap_err();
    assert!(e.contains("Demo.TrPdn"), "{e}");
    assert!(take(&mut app, "SIG", NetRole::Supply).is_err());
    assert!(!app.save_power_setup(DOC));
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "{ not a setup");
}

/// A setup lives as long as its project is open: it is not saved into another project with a board of the same name,
/// and changes that were not saved are gone when the project is opened again.
#[test]
fn a_setup_does_not_outlive_its_project() {
    let (a, b) = (project("life_a"), project("life_b"));
    let mut app = open(&a);
    fill(&mut app);
    app.close_project_now();
    assert!(app.unsaved_power_setups().is_empty());
    assert!(app.pdn.setups.get(DOC).is_none());
    app.open_project(&b).unwrap();
    assert!(!app.undo_power_setup(DOC, true));
    assert!(!app.save_power_setup(DOC));
    assert!(!b.with_file_name("Demo.TrPdn").exists());
    // straight from one project into the other, without closing the first
    fill(&mut app);
    app.open_project(&a).unwrap();
    assert!(!app.save_power_setup(DOC));
    assert!(!a.with_file_name("Demo.TrPdn").exists());
    // the same project again: what its file holds, here nothing
    fill(&mut app);
    app.open_project(&a).unwrap();
    assert_eq!(setup(&mut app), None);
}

/// What is known about the design is read again with the project, and after a change of its options.
#[test]
fn the_design_is_read_again_with_the_project_and_its_options() {
    let prj = project("basis");
    let mut app = open(&prj);
    assert_eq!(app.power_basis(DOC).unwrap().netlist.components.len(), 1);
    app.close_project_now();
    let sheet = prj.with_file_name("Child.SchDoc");
    std::fs::copy(prj.with_file_name("Top.SchDoc"), &sheet).unwrap();
    app.open_project(&prj).unwrap();
    // something else loads the sheets first
    app.project.as_mut().unwrap().compiled_netlist();
    let basis = app.power_basis(DOC).unwrap();
    assert_eq!(basis.netlist.components.len(), 0);

    let same = app.power_basis(DOC).unwrap();
    assert!(std::sync::Arc::ptr_eq(&basis, &same), "nothing changed");
    let mut text = std::fs::read_to_string(&prj).unwrap();
    text.push_str("[Notes]\r\nText=longer\r\n");
    std::fs::write(&prj, text).unwrap();
    let new = app.power_basis(DOC).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&basis, &new));
}

/// Files that no board can use are named once and stay as they are.
#[test]
fn passed_over_files_are_named() {
    let prj = project("passed");
    let mut app = open(&prj);
    fill(&mut app);
    assert!(app.save_power_setup(DOC));
    let own = prj.with_file_name("Demo.TrPdn");
    let text = std::fs::read_to_string(&own).unwrap();
    let cut = prj.with_file_name("Demo (2).TrPdn");
    std::fs::write(&cut, &text[..text.len() / 2]).unwrap();
    std::fs::write(&own, text.replace(DOC, "Gone.PcbDoc")).unwrap();
    let mut app = open(&prj);
    app.messages.clear();
    assert_eq!(setup(&mut app), None);
    let said = |app: &TracetiumApp, text: &str| {
        let all = app.messages.iter();
        all.filter(|m| m.contains(text)).count()
    };
    assert_eq!(said(&app, "Demo (2).TrPdn"), 1, "{:?}", app.messages);
    assert_eq!(said(&app, "Gone.PcbDoc is not in the project"), 1);
    let before = files(&prj);
    fill(&mut app);
    assert!(app.save_power_setup(DOC));
    let mut after = files(&prj);
    assert!(after
        .remove(&prj.with_file_name("Demo (3).TrPdn"))
        .is_some());
    assert_eq!(after, before);
}

/// Files that have the name of a temporary file keep their content; a failed save leaves nothing behind.
#[test]
fn a_save_touches_no_file_but_its_own() {
    let prj = project("temp");
    let own = prj.with_file_name("Demo.TrPdn");
    for name in [
        "Demo.TrPdn.tmp",
        "Demo.TrPdn.2.tmp",
        "Demo.TrPdn.tracetium-tmp",
    ] {
        std::fs::write(prj.with_file_name(name), "not ours").unwrap();
    }
    let before = files(&prj);
    let mut app = open(&prj);
    fill(&mut app);
    for _ in 0..2 {
        assert!(app.save_power_setup(DOC));
        let mut after = files(&prj);
        assert!(after.remove(&own).is_some());
        assert_eq!(after, before);
    }
    // the place of the setup is taken by a folder: said, still unsaved, nothing left behind
    assert!(app.undo_power_setup(DOC, true));
    std::fs::remove_file(&own).unwrap();
    std::fs::create_dir(&own).unwrap();
    std::fs::write(own.join("x"), "x").unwrap();
    assert!(!app.save_power_setup(DOC));
    assert_eq!(app.unsaved_power_setups(), [DOC]);
    assert!(app
        .messages
        .iter()
        .any(|m| m.contains("Demo.TrPdn not saved")));
    assert_eq!(files(&prj), before);
}
