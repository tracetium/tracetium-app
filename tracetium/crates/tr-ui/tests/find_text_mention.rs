//! Edit › Find Text… finds the name an object mention shows on a sheet that was not opened yet. Own test binary: the
//! painter's mention names are process-wide (tr_render::sheet::set_mentions), every project another test opens resets
//! them. Synthetic sample, no private data.
use tr_ui::find_text::Query;

/// Only Child.SchDoc is open; the note on Top.SchDoc shows the net SIG and the part R1 through mentions. Both are found
/// there; after the part got another designator the new name is found and the old one is not.
#[test]
fn mentions_on_a_sheet_not_opened_yet_are_found_by_their_names() {
    let dir = std::env::temp_dir().join(format!("tr-ui-findmention-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = tr_ui::TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    assert!(
        !app.project
            .as_ref()
            .unwrap()
            .sheets
            .contains_key("Top.SchDoc"),
        "Top.SchDoc is not loaded"
    );
    let find = |app: &mut tr_ui::TracetiumApp, text: &str| {
        app.find_text.query = Query {
            text: text.into(),
            whole_words: true,
            ..Default::default()
        };
        app.find_text_run()
    };
    let note = |app: &tr_ui::TracetiumApp| {
        app.messages
            .iter()
            .any(|l| l.contains("via R") && l.contains(" – Text Frame in Top.SchDoc at ("))
    };
    assert_eq!(find(&mut app, "SIG"), 3, "{:#?}", app.messages);
    assert!(note(&app), "{:#?}", app.messages);
    assert_eq!(find(&mut app, "R1"), 2, "the note and the designator");
    let p = app.project.as_mut().unwrap();
    let ed = p.sheets.get_mut("Child.SchDoc").unwrap().as_mut().unwrap();
    let des = ed
        .sheet
        .of_kind(tr_model::sch::SchKind::Designator)
        .next()
        .unwrap()
        .id;
    ed.modify(des, "Edit", |o| o.text = "R77".into());
    assert_eq!(find(&mut app, "R77"), 2, "{:#?}", app.messages);
    assert!(note(&app));
    assert_eq!(find(&mut app, "R1"), 0);
}
