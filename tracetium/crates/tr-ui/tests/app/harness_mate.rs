//! QUEUE Q-216 ph3: a board connector's Properties show its family from a harness library of Preferences › Harness
//! Libraries and the housings that mate with it (verified = an explicit mate, suggestion = the family rule); a
//! connector whose MPN is in no table shows "unknown family" with the reason. Synthetic KiCad board + library (the
//! same files as the installed ui-script hlmate).
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

const PRO: &str = include_str!("../data/hlmate/demo.kicad_pro");
const PCB: &str = include_str!("../data/hlmate/demo.kicad_pcb");
const LIB: &str = include_str!("../data/hlmate/Syn.TrHlib");

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(By::new().label_contains(t)).next().is_some()
}

fn setup(tag: &str, with_library: bool) -> (TracetiumApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-hlmate-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("demo.kicad_pro"), PRO).unwrap();
    std::fs::write(dir.join("demo.kicad_pcb"), PCB).unwrap();
    std::fs::write(dir.join("Syn.TrHlib"), LIB).unwrap();
    let mut app = TracetiumApp::new();
    app.autosave.suspended = true;
    if with_library {
        app.autosave.prefs.harness_libraries =
            vec![dir.join("Syn.TrHlib").to_string_lossy().to_string()];
    }
    app.open_project(&dir.join("demo.kicad_pro")).unwrap();
    app.open_document("demo.kicad_pcb");
    (app, dir)
}

fn select(app: &mut TracetiumApp, designator: &str) {
    let p = app.project.as_mut().unwrap();
    let b = p.load_board("demo.kicad_pcb").as_ref().unwrap();
    let c =
        b.ed.board
            .component_by_designator(designator)
            .unwrap_or_else(|| panic!("{designator} on the board"));
    let id = tr_model::ObjectId::from(c.id);
    p.board_selection.insert("demo.kicad_pcb".into(), vec![id]);
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

#[test]
fn a_board_connector_shows_its_family_and_the_mating_housings() {
    let (mut app, dir) = setup("found", true);
    select(&mut app, "J1");
    let h = harness(app);
    assert!(has_text(&h, "HARNESS"), "HARNESS section");
    assert!(has_text(&h, "SYN-2.54 crimp"), "family name");
    assert!(has_text(&h, "SYN-B2 (MPN)"), "the MPN and its parameter");
    assert!(has_text(&h, "2 in 1 row(s)"), "positions");
    assert!(has_text(&h, "Mating housings (2)"), "two offered");
    assert!(has_text(&h, "SYN-H2 – verified"), "explicit mate");
    assert!(has_text(&h, "SYN-H2S – suggestion"), "family rule");
    assert!(!has_text(&h, "SYN-H4"), "4 positions: not offered");
    // the original board is only read
    assert_eq!(
        std::fs::read_to_string(dir.join("demo.kicad_pcb")).unwrap(),
        PCB
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_mpn_in_no_table_is_an_unknown_family_with_the_reason() {
    let (mut app, dir) = setup("unknown", true);
    select(&mut app, "J2");
    let h = harness(app);
    assert!(has_text(&h, "unknown family"));
    assert!(has_text(
        &h,
        "the MPN \"SYN-NOPE\" (parameter \"MPN\") is not in the board MPN table of Syn.TrHlib"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_library_in_use_there_is_no_harness_section() {
    let (mut app, dir) = setup("none", false);
    select(&mut app, "J1");
    let h = harness(app);
    assert!(
        has_text(&h, "PARAMETERS ("),
        "the part's Properties are shown"
    );
    assert!(!has_text(&h, "HARNESS"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_listed_library_that_is_missing_is_a_messages_warning() {
    let (mut app, dir) = setup("missing", true);
    app.autosave
        .prefs
        .harness_libraries
        .insert(0, dir.join("Gone.TrHlib").to_string_lossy().to_string());
    select(&mut app, "J1");
    let h = harness(app);
    let app = h.state();
    let warned: Vec<_> = app
        .messages
        .iter()
        .filter(|m| m.contains("harness library") && m.contains("Gone.TrHlib"))
        .collect();
    assert_eq!(warned.len(), 1, "{:?}", app.messages);
    // the lookups continue with the other library
    assert!(has_text(&h, "SYN-H2 – verified"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preferences_add_reorder_and_remove_harness_libraries() {
    let (mut app, dir) = setup("prefs", false);
    app.open_prefs();
    let mut h = harness(app);
    assert!(has_text(&h, "HARNESS LIBRARIES"));
    assert!(has_text(&h, "No harness library in use"));
    for name in ["A.TrHlib", "B.TrHlib"] {
        h.get_by_label("Harness library path field").click();
        h.run();
        h.get_by_label("Harness library path field")
            .type_text(&dir.join(name).to_string_lossy());
        h.run();
        h.get_by_label("Add Library").click();
        h.run();
    }
    // not a .TrHlib
    h.get_by_label("Harness library path field").click();
    h.run();
    h.get_by_label("Harness library path field")
        .type_text("x.txt");
    h.run();
    h.get_by_label("Add Library").click();
    h.run();
    assert!(has_text(&h, "A harness library is a .TrHlib file"));
    // B before A
    let ups: Vec<_> = h.query_all_by_label("Move Up").collect();
    assert_eq!(ups.len(), 2, "one Up per row");
    ups.last().unwrap().click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    let libs = h.state().autosave.prefs.harness_libraries.clone();
    assert_eq!(libs.len(), 2, "{libs:?}");
    assert!(
        libs[0].ends_with("B.TrHlib") && libs[1].ends_with("A.TrHlib"),
        "{libs:?}"
    );
    // Remove the first, Cancel keeps the list
    let app = h.state_mut();
    app.open_prefs();
    h.run();
    h.query_all_by_label("Remove").next().unwrap().click();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().autosave.prefs.harness_libraries.len(), 2);
    h.state_mut().open_prefs();
    h.run();
    h.query_all_by_label("Remove").next().unwrap().click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let libs = h.state().autosave.prefs.harness_libraries.clone();
    assert_eq!(libs.len(), 1);
    assert!(libs[0].ends_with("A.TrHlib"));
    let _ = std::fs::remove_dir_all(&dir);
}
