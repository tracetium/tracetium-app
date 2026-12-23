//! Q-353 step 3 (D4): File › New › Project… › Template – the list (`<Empty>` + the usable folders, a folder with two
//! `.PrjPcb` counted as skipped in the hover), a project created from a template (renamed project file, copied
//! documents, listed in the Projects panel), Multi-board clears and disables Template and Description, and a missing
//! templates folder offers Create Templates Folder (Q-353-p2-3). Synthetic sample project, never a corpus file.
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness(
    tag: &str,
    make_templates: bool,
) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-q353-tmpl-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tdir = dir.join("Templates");
    if make_templates {
        tr_io_refeda::sample::write_sample_project(&tdir.join("Starter")).unwrap();
        let two = tdir.join("Two");
        std::fs::create_dir_all(&two).unwrap();
        std::fs::write(two.join("A.PrjPcb"), "[Design]\r\n").unwrap();
        std::fs::write(two.join("B.PrjPcb"), "[Design]\r\n").unwrap();
    }
    let mut app = TracetiumApp::new();
    app.templates_dir = Some(tdir);
    app.open_new_project();
    let np = app.new_project.as_mut().unwrap();
    np.location = dir.join("new").to_string_lossy().to_string();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn combo_value(h: &Harness<'static, TracetiumApp>) -> Option<String> {
    h.query_all(by().role(egui::accesskit::Role::ComboBox))
        .map(|n| n.value())
        .next()
        .flatten()
}

fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn template_listed_chosen_and_created() {
    let (mut h, dir) = harness("create", true);
    assert_eq!(combo_value(&h).as_deref(), Some("<Empty>"));
    let l = h
        .state()
        .new_project
        .as_ref()
        .unwrap()
        .templates
        .clone()
        .unwrap();
    assert_eq!(l.items.len(), 1, "only Starter is usable");
    assert_eq!(l.items[0].0.name, "Starter");
    assert_eq!(l.skipped, 1, "Two holds two .PrjPcb files");
    // the hover of the list says where templates come from and what was skipped
    h.query_all(by().role(egui::accesskit::Role::ComboBox))
        .next()
        .unwrap()
        .hover();
    // the tooltip waits for its delay (0.5 s at 5 ms per step)
    h.run_steps(150);
    assert!(h.query_by_label_contains("1 folders skipped").is_some());
    h.query_all(by().role(egui::accesskit::Role::ComboBox))
        .next()
        .unwrap()
        .click();
    h.run();
    h.run();
    h.get_by_label("Starter").click();
    h.run();
    h.run();
    assert_eq!(combo_value(&h).as_deref(), Some("Starter"));
    assert!(
        h.query_by_label("<Empty>").is_none(),
        "picking an entry closes the Template list"
    );
    {
        let np = h.state_mut().new_project.as_mut().unwrap();
        np.name = "Gamma".into();
        np.description = "first board".into();
    }
    h.run();
    h.get_by_label("Create").click();
    h.run();
    h.run();
    let file = dir.join("new").join("Gamma").join("Gamma.PrjPcb");
    assert!(
        file.is_file(),
        "the project file is renamed after the project"
    );
    assert!(
        file.with_file_name("Child.SchDoc").is_file(),
        "documents copied"
    );
    let p = h.state().project.as_ref().expect("opened");
    assert_eq!(p.file, file);
    assert_eq!(p.description, "first board");
    assert!(
        h.query_by_label("Child.SchDoc").is_some(),
        "Projects panel lists the copied documents"
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Created Gamma from template Starter: ")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn multiboard_clears_template_and_disables_fields() {
    let (mut h, dir) = harness("mbd", true);
    let t = h
        .state()
        .new_project
        .as_ref()
        .unwrap()
        .templates
        .clone()
        .unwrap()
        .items[0]
        .0
        .clone();
    h.state_mut().new_project.as_mut().unwrap().template = Some(t);
    h.run();
    assert_eq!(combo_value(&h).as_deref(), Some("Starter"));
    assert!(!disabled(&h, "Open Folder"));
    h.get_by_label("Multi-board").click();
    h.run();
    h.run();
    let np = h.state().new_project.as_ref().unwrap();
    assert!(np.template.is_none(), "leaving PCB clears the template");
    assert_eq!(combo_value(&h).as_deref(), Some("<Empty>"));
    let combo = h
        .query_all(by().role(egui::accesskit::Role::ComboBox))
        .next()
        .unwrap();
    assert!(
        combo.accesskit_node().is_disabled(),
        "Template off for Multi-board"
    );
    assert!(disabled(&h, "Open Folder"));
    let desc = h
        .query_all(by().role(egui::accesskit::Role::TextInput))
        .nth(1)
        .unwrap();
    assert!(
        desc.accesskit_node().is_disabled(),
        "Description off for Multi-board"
    );
    assert!(h
        .query_by_label("this session only – not saved yet")
        .is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_templates_folder_offers_create() {
    let (mut h, dir) = harness("missing", false);
    let tdir = dir.join("Templates");
    assert!(h.query_by_label("Open Folder").is_none());
    assert!(
        !disabled(&h, "Create Templates Folder"),
        "the empty state has its action"
    );
    h.get_by_label("Create Templates Folder").click();
    h.run();
    h.run();
    assert!(tdir.is_dir());
    let m = &h.state().messages;
    assert!(m
        .iter()
        .any(|l| l.starts_with("Created the templates folder ")));
    assert!(m
        .iter()
        .any(|l| l.contains("no file manager hook in this window")));
    assert!(!disabled(&h, "Open Folder"), "the folder exists now");
    assert!(h.query_by_label("Create Templates Folder").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
