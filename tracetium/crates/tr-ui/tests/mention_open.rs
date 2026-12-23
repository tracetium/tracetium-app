//! Tester issue #3 as reported (open an existing schematic – a note's text overflowed its box and showed a raw object
//! mention). Own test binary: the painter's mention names are process-wide (tr_render::sheet::set_mentions), and
//! tests/mentions.rs sets a different map. Synthetic sample, no private data.
use tr_model::sch::SchKind;

/// Tester issue #3 as reported (open an existing schematic, the note's text overflowed its box): the sample Top sheet's
/// Clip to Area note holds two mentions and more rows than fit – opened in the app, both mentions are drawn as names
/// and the rows below the frame are left out (same check as the installed ui-script `mention`).
#[test]
fn opening_the_sample_draws_mentions_as_names_and_clips_the_note() {
    let dir = std::env::temp_dir().join(format!("tr-ui-mentions-open-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = tr_ui::TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut tr_ui::TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    let st = h.state().last_paint["Top.SchDoc"];
    assert_eq!(st.mentions, 2, "wire net name + designator drawn");
    assert!(
        st.clipped_rows >= 1,
        "rows below the frame left out: {st:?}"
    );
    // the names the painter used: SIG (the wire's net) and R1 (the part on the child sheet)
    let note = h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::TextFrame)
        .next()
        .unwrap()
        .text
        .clone();
    let shown = tr_render::sheet::mention_text(&note);
    assert!(
        shown.starts_with("SIG via R1 keep HIGH"),
        "shown text: {shown}"
    );
    assert!(!shown.contains("@{"));
}
