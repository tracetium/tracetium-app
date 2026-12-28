//! Add in a schematic and in a PCB library takes the typed name; an empty field gives the next free default name and a
//! name the library already has adds nothing.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::{Tab, TracetiumApp};

fn add(h: &mut Harness<'static, TracetiumApp>, field: &str, name: &str) {
    if !name.is_empty() {
        h.query_all(by().role(Role::TextInput))
            .find(|n| n.accesskit_node().placeholder() == Some(field))
            .unwrap_or_else(|| panic!("the field {field:?}"))
            .focus();
        h.run();
        h.query_all(by().role(Role::TextInput))
            .find(|n| n.is_focused())
            .expect("focused field")
            .type_text(name);
        h.run();
    }
    h.get_by_label("Add").click();
    h.run();
    h.run();
}

#[test]
fn a_library_takes_the_typed_name_of_a_new_item() {
    let dir = std::env::temp_dir().join(format!("tr-ui-libaddname-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let at = prj.parent().unwrap().to_path_buf();
    let footprints = || -> Vec<String> {
        let l = tr_io_refeda::pcblib::read_pcblib(&at.join("Sample.PcbLib")).unwrap();
        l.into_iter().map(|f| f.name).collect()
    };
    let symbols = || -> Vec<String> {
        let l = tr_io_refeda::schlib::read_schlib(&at.join("Sample.SchLib")).unwrap();
        l.into_iter().map(|c| c.name).collect()
    };
    let (fp0, sym0) = (footprints().len(), symbols().len());
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Sample.PcbLib");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    assert!(h
        .state()
        .open_tabs()
        .contains(&Tab::Document("Sample.PcbLib".into())));
    let field = "Name of a new footprint";
    add(&mut h, field, "PH3-RA");
    add(&mut h, field, "");
    assert_eq!(footprints().len(), fp0 + 2);
    assert!(footprints().contains(&"PH3-RA".to_string()));
    assert!(footprints().contains(&"PCBComponent_1".to_string()));
    add(&mut h, field, "ph3-ra");
    assert_eq!(footprints().len(), fp0 + 2, "a taken name adds nothing");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m == "Not added – the library already has ph3-ra"));
    h.state_mut().open_document("Sample.SchLib");
    h.run();
    add(&mut h, "Name of a new component", "THERMISTOR");
    assert_eq!(symbols().len(), sym0 + 1, "{:?}", h.state().messages);
    assert!(symbols().contains(&"THERMISTOR".to_string()));
    // a name the file would cut at the bar is refused, and stays in the field
    add(&mut h, "Name of a new component", "A|B");
    assert_eq!(symbols().len(), sym0 + 1, "a name with a bar adds nothing");
    let last = h.state().messages.last().cloned().unwrap_or_default();
    assert!(
        last.starts_with("Not added – ") && last.contains("without"),
        "{last}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
