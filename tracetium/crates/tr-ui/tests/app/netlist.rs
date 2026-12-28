//! Design › Netlist For Project › Protel: the written file and what Messages says about it.
use crate::ui::synthetic_project;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

/// Writes the project option Allow Single Pin Nets into the project file.
fn allow_single_pin_nets(prj: &std::path::Path, key: &str) {
    let text = std::fs::read_to_string(prj).unwrap();
    let lines = text
        .lines()
        .filter(|l| !l.starts_with("NetlistSinglePinNets="));
    let text: String = lines.map(|l| format!("{l}\r\n")).collect();
    let design = format!("[Design]\r\nNetlistSinglePinNets={key}\r\n");
    std::fs::write(prj, text.replacen("[Design]\r\n", &design, 1)).unwrap();
}

/// R4: Design › Netlist For Project › Protel writes the project netlist (same nets as Validate).
#[test]
fn netlist_for_project_protel() {
    let prj = synthetic_project();
    allow_single_pin_nets(&prj, "1"); // both nets of the sample have one pin
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label_contains("Netlist For Project").click();
    h.run();
    h.get_by_label("Protel").click();
    h.run();
    let f = prj
        .parent()
        .unwrap()
        .join("Project Outputs for Demo/Netlist/Demo.NET");
    let t = std::fs::read_to_string(&f).unwrap_or_else(|_| panic!("{:?}", h.state().messages));
    let (comps, nets) = tr_conn::protel::parse_protel(&t);
    assert!(comps.iter().any(|c| c.designator.starts_with("R1")), "{t}");
    assert!(nets.contains_key("SIG"), "{nets:?}");
    assert!(
        h.state().messages[0].starts_with("Netlist Demo:"),
        "{:?}",
        h.state().messages
    );
}

/// The netlist leaves the nets of one pin out while the project does not allow them, and Messages says how many.
#[test]
fn netlist_without_the_nets_of_one_pin() {
    let prj = synthetic_project();
    for (key, want) in [("0", &[][..]), ("1", &["GND", "SIG"])] {
        allow_single_pin_nets(&prj, key);
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        let file = app.export_netlist().unwrap();
        let (_, nets) = tr_conn::protel::parse_protel(&std::fs::read_to_string(file).unwrap());
        assert_eq!(nets.keys().collect::<Vec<_>>(), want, "{key}");
        let counted = format!("{} nets", want.len());
        assert!(app.messages[0].contains(&counted), "{:?}", app.messages);
        let said = app
            .messages
            .iter()
            .any(|m| m.contains("nets of one pin left out of the netlist: 2 "));
        assert_eq!(said, key == "0", "{:?}", app.messages);
    }
}
