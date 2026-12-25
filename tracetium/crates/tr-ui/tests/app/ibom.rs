//! Reports › Interactive BOM (HTML), QUEUE Q-502: disabled without a board, writes one page with all variants and the
//! parts of the ordinary bill of materials.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

const ITEM: &str = "Interactive BOM (HTML)";

fn show(app: TracetiumApp) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn sample(name: &str) -> (std::path::PathBuf, TracetiumApp) {
    let dir = std::env::temp_dir().join(format!("tr-ui-ibom-{name}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    (dir, app)
}

fn data(file: &std::path::Path) -> serde_json::Value {
    let html = std::fs::read_to_string(file).unwrap();
    let (_, rest) = html.split_once("id=\"data\">").unwrap();
    serde_json::from_str(rest.split_once("</script>").unwrap().0).unwrap()
}

#[test]
fn without_a_board_the_command_is_listed_and_disabled() {
    let mut h = show(TracetiumApp::new());
    h.get_by_label("Reports").click();
    h.run();
    assert!(h.get_by_label(ITEM).accesskit_node().is_disabled());
}

#[test]
fn the_menu_writes_one_page_with_every_variant() {
    let (dir, mut app) = sample("menu");
    app.variant = Some("Without R1".into());
    let mut h = show(app);
    h.get_by_label("Reports").click();
    h.run();
    h.get_by_label(ITEM).click();
    h.run_steps(4);
    let file = dir.join("Project Outputs for Demo/BOM/Demo Interactive BOM.html");
    let d = data(&file);
    assert!(h.state().messages[0].starts_with("Interactive BOM Demo → "));
    let toast = h.state().toast.as_ref().unwrap();
    assert_eq!(toast.text, "Interactive BOM written · 1 file");

    let variants = d["variants"].as_array().unwrap();
    let names: Vec<_> = variants
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["[No Variations]", "Without R1", "R1 22k"]);
    assert_eq!(d["first"], 1, "the current variant is shown first");
    let r1 = |i: usize| {
        let lines = variants[i]["lines"].as_array().unwrap();
        let has = |l: &&serde_json::Value| l["parts"][0][0] == "R1";
        lines.iter().find(has).unwrap().clone()
    };
    assert_eq!(
        (&r1(0)["value"], &r1(0)["fitted"]),
        (&"10k".into(), &true.into())
    );
    assert_eq!(r1(1)["fitted"], false);
    assert_eq!(r1(2)["value"], "22k");
    let i = r1(0)["parts"][0][1].as_u64().unwrap() as usize;
    assert_eq!(d["parts"][i]["name"], "R1");

    // the same quantities as Reports › Bill of Materials of each variant
    for (i, name) in [None, Some("Without R1"), Some("R1 22k")]
        .into_iter()
        .enumerate()
    {
        h.state_mut().variant = name.map(String::from);
        let files = h
            .state_mut()
            .generate_outputs("Demo.PcbDoc", tr_ui::OutputKind::Bom);
        let csv = std::fs::read_to_string(&files[0]).unwrap();
        let quantity = |l: &str| l.split(',').nth(1).unwrap().parse::<usize>().unwrap();
        let want: usize = csv.lines().skip(1).map(quantity).sum();
        let lines = variants[i]["lines"].as_array().unwrap();
        let got: usize = lines
            .iter()
            .map(|l| l["parts"].as_array().unwrap().len())
            .sum();
        assert_eq!(got, want, "{name:?}: {csv}");
    }
}

#[test]
fn a_file_that_cannot_be_written_is_an_error() {
    let (dir, mut app) = sample("blocked");
    std::fs::write(dir.join("Project Outputs for Demo"), "a file, no folder").unwrap();
    assert_eq!(app.interactive_bom("Demo.PcbDoc"), None);
    assert!(
        app.messages[0].starts_with("[Error] "),
        "{:?}",
        app.messages
    );
}
