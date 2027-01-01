//! Project Options › Options › Allow Single Pin Nets: what Update PCB Document offers for a project whose file does
//! not have the key and whose board was made while named nets of one pad were left out, and what the box adds.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_ui::projopts::{Tab, SINGLE_PIN};
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const KEY: &str = "NetlistSinglePinNets=";

/// The sample project with `design` in place of its line of the option.
fn open(dir: &std::path::Path, design: &str) -> Harness<'static, TracetiumApp> {
    let prj = dir.join("Demo.PrjPcb");
    let text = std::fs::read_to_string(&prj).unwrap();
    let lines = text.lines().filter(|l| !l.starts_with(KEY));
    let text: String = lines.map(|l| format!("{l}\r\n")).collect();
    std::fs::write(
        &prj,
        text.replacen("[Design]\r\n", &format!("[Design]\r\n{design}"), 1),
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn rows(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    let window = h.state().eco.as_ref().expect("the window is open");
    let row = |c: &tr_conn::sync::Change| {
        let group = c.kind.group().title().to_string();
        format!("{group}: {}", c.kind.object())
    };
    window.list.changes.iter().map(row).collect()
}

#[test]
fn an_older_board_is_offered_the_named_nets_and_the_box_offers_the_rest() {
    let dir: PathBuf = std::env::temp_dir().join(format!("tr-ui-singlepin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut h = open(&dir, "");
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0), "in sync");
    // the board as an earlier version left it: the pads that are alone on their net have none; and a new part on the
    // sheet whose pin 1 is not connected
    let project = h.state_mut().project.as_mut().unwrap();
    let editor = project.board_editor(BOARD).unwrap();
    editor.edit_with("Edit", |b| {
        let r1 = b.board().component_by_designator("R1").unwrap().id;
        let pads: Vec<_> = b.board().pads_of(r1).map(|p| p.id).collect();
        for pad in pads {
            b.pad_mut(pad).unwrap().net = None;
        }
    });
    crate::eco::add_part(h.state_mut(), "R2", None);
    let n = h.state_mut().open_eco(BOARD).unwrap();
    let offered = rows(&h);
    for row in ["R1-1 to GND", "R1-2 to SIG", "R2-2 to SIG"] {
        let row = format!("Add Pins To Nets: {row}");
        assert!(offered.contains(&row), "{row} in {offered:?}");
    }
    let lone = offered.iter().any(|r| r.contains("R2-1"));
    assert!(!lone, "a pin nothing names has no net: {offered:?}");
    assert_eq!(h.state_mut().eco_execute(), n, "{:?}", h.state().messages);
    h.state_mut().eco_close();
    assert_eq!(h.state_mut().open_eco(BOARD), Some(0), "in sync again");
    // the box on: the free pin gets its net
    h.state_mut().open_project_options();
    h.state_mut().project_options.as_mut().unwrap().tab = Tab::Options;
    h.run();
    h.get_by_label(SINGLE_PIN).click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let text = std::fs::read_to_string(dir.join("Demo.PrjPcb")).unwrap();
    assert!(text.contains("NetlistSinglePinNets=1\r\n"), "{text}");
    assert_eq!(h.state_mut().open_eco(BOARD), Some(2));
    assert_eq!(
        rows(&h),
        ["Add Nets: NetR2_1", "Add Pins To Nets: R2-1 to NetR2_1"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
