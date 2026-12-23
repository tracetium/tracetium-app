//! QUEUE Q-229 Ph2: the sample Top sheet's Clip to Area note (6 rows in a 400-mil frame) opened in the app draws the
//! first four rows, the last two lie below the frame and are hidden – the numbers the installed ui-script `tfzoom`
//! expects at every zoom (the zoom invariance itself: tr-render tests/text_zoom.rs). Synthetic sample, no private data.

/// Lines drawn of the note at the opening view.
#[test]
fn the_sample_note_draws_four_rows_and_hides_two() {
    let dir = std::env::temp_dir().join(format!("tr-ui-frame-zoom-{}", std::process::id()));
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
    assert_eq!(
        (st.clip_frame_lines, st.clipped_rows),
        (4, 2),
        "4 rows drawn, 2 below the frame: {st:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
