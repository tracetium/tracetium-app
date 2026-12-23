//! Tester issue #4 (sheet / title-block parameters and the logo missing): the sample Top.SchDoc carries a document
//! parameter Title, a "=Title" text and an embedded logo – the logo is decoded from the Storage stream and drawn.
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

#[test]
fn the_title_block_logo_is_drawn() {
    let dir = std::env::temp_dir().join(format!("tr-ui-tblock-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    let st = h.state().last_paint["Top.SchDoc"];
    assert_eq!(st.images, 1, "logo drawn from its texture");
    // Q-231: =Title and =PartA+'-'+PartB drawn as values, the expression with an unknown name behind the marker
    assert!(st.special_resolved >= 2, "{st:?}");
    assert_eq!(st.special_unresolved, 1, "{st:?}");
    let sheet = &h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet;
    assert_eq!(
        tr_render::sheet::special_string(sheet, "=Title"),
        "Tracetium sample"
    );
    assert_eq!(
        tr_render::sheet::special_string(sheet, "=PartA+'-'+PartB"),
        "TR-7"
    );
}

#[test]
fn decode_png() {
    let png = tr_ui::decode_image(tr_io_refeda::sample::SAMPLE_LOGO).expect("png");
    assert_eq!(png.size, [64, 64]);
}

/// Owner 2026-11-07 (Nightly 5c88e54 drew the schematic dark): the open sheet is drawn in the document's own colours
/// by default and its border shows the reference zones (sample Top.SchDoc: A4, BorderOn → 1…4 / A…D on both sides).
#[test]
fn the_sheet_keeps_its_document_colours_and_shows_reference_zones() {
    let dir = std::env::temp_dir().join(format!("tr-ui-zones-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    assert!(
        !tr_render::palette::brand(),
        "documents in their own colours by default"
    );
    let st = h.state().last_paint["Top.SchDoc"];
    assert_eq!(st.zone_labels, 16, "A4 reference zones, both sides");
    let sheet = &h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet;
    assert_eq!(
        sheet.reference_zones(),
        Some((4, 4, tr_model::units::mil(200.0)))
    );
}
