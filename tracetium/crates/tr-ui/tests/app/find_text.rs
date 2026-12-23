//! Q-408: Edit › Find Text… (Ctrl+F) – the matches become Messages rows with a place, the view goes to the first one,
//! F3 / Shift+F3 and Enter walk them; scope, options, hidden text, the window's keys. Synthetic sample project.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_ui::find_text::{Query, Scope};
use tr_ui::messages::{self, Target};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

fn dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("tr-ui-findtext-{tag}-{}", std::process::id()))
}

fn harness(prj: &std::path::Path, open: &str) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(open);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h.state_mut().messages.clear(); // the beta notice of the editors
    h
}

fn sample(tag: &str, open: &str) -> H {
    let prj = tr_io_refeda::sample::write_sample_project(&dir(tag)).unwrap();
    harness(&prj, open)
}

/// The sample project with a sheet Top.SchDoc of a net label SIG, a note that names it and a net label LIN_TX. (The
/// sample's own Top.SchDoc shows the name through an object mention, which other tests of this process reset.)
fn plain_top(tag: &str, open: &str) -> H {
    let d = dir(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    tr_io_refeda::sample::write_schdoc_records(
        &d.join("Top.SchDoc"),
        &[
            "|RECORD=25|Location.X=400|Location.Y=450|Text=SIG|Color=8388608",
            "|RECORD=28|Location.X=600|Location.Y=300|Corner.X=800|Corner.Y=380|Text=Keep SIG high~1row 2|ShowBorder=T|FontID=1|WordWrap=T",
            "|RECORD=25|Location.X=400|Location.Y=150|Text=LIN_TX|Color=8388608",
        ],
    )
    .unwrap();
    harness(&prj, open)
}

fn key(h: &mut H, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
    h.run();
}

fn find(h: &mut H, q: Query) -> usize {
    h.state_mut().find_text.query = q;
    let n = h.state_mut().find_text_run();
    h.run();
    h.run();
    n
}

fn q(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Default::default()
    }
}

/// Kinds of the selected objects of `doc`.
fn selected(h: &H, doc: &str) -> Vec<SchKind> {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().unwrap().sheet;
    let ids = p.selection.get(doc).cloned().unwrap_or_default();
    ids.iter().map(|i| sheet.get(*i).unwrap().kind).collect()
}

/// The text of the Messages row the search stands on.
fn current(h: &H) -> String {
    let line = messages::state(&h.ctx).selected.expect("selected row");
    h.state().messages[line].clone()
}

/// Ctrl+F, the text, Enter: every sheet is searched, the list starts with a summary, the view goes to the match on
/// the sheet in front; F3 goes on across sheets and wraps, Shift+F3 goes back, Enter in the field is F3.
#[test]
fn ctrl_f_lists_the_matches_and_f3_walks_them() {
    let mut h = plain_top("walk", "Child.SchDoc");
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    assert!(h.query_by_label("Text to find").is_some(), "the window");
    h.event(egui::Event::Text("sig".into()));
    h.run();
    key(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    let m = h.state().messages.clone();
    assert_eq!(
        m[0], "Find Text Demo: \"sig\" – 3 matches in 2 sheets",
        "{m:#?}"
    );
    assert_eq!(m.len(), 4, "{m:#?}");
    assert!(m[1].starts_with("[Info] \"SIG\" – Net Label in Top.SchDoc at ("));
    assert!(m[2].starts_with("[Info] \"Keep SIG high row 2\" – Text Frame in Top.SchDoc at ("));
    assert!(m[3].starts_with("[Info] \"SIG\" – Port in Child.SchDoc at ("));
    // the sheet in front first
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    assert_eq!(selected(&h, "Child.SchDoc"), [SchKind::Port]);
    assert!(h.query_by_label("3 of 3 matches in 2 sheets").is_some());
    // the text field still has the keyboard: F3 there, then Enter
    key(&mut h, egui::Modifiers::NONE, egui::Key::F3);
    assert_eq!(current(&h), m[1]);
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
    assert_eq!(selected(&h, "Top.SchDoc"), [SchKind::NetLabel]);
    key(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(current(&h), m[2]);
    assert_eq!(selected(&h, "Top.SchDoc"), [SchKind::TextFrame]);
    key(&mut h, egui::Modifiers::SHIFT, egui::Key::F3);
    assert_eq!(current(&h), m[1]);
    // Esc closes the window, F3 goes on
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(h.query_by_label("Text to find").is_none());
    for want in [&m[2], &m[3], &m[1]] {
        key(&mut h, egui::Modifiers::NONE, egui::Key::F3);
        assert_eq!(current(&h), *want);
    }
    assert_eq!(h.state().messages, m, "stepping searches nothing again");
    // the columns of the panel
    let r = messages::rows(&m);
    assert!(r.iter().all(|r| r.source == "Find"));
    assert_eq!(r[3].document, "Child.SchDoc");
    assert!(r[3].location.is_some());
    // a found text that is a file name itself does not pass for the document
    assert_eq!(find(&mut h, q("child.schdoc")), 0);
    let line = "[Info] \"Child.SchDoc\" – Sheet File Name in Top.SchDoc at (1.000, 2.000) mm";
    let r = messages::rows(&["Find Text Demo: x".to_string(), line.to_string()]);
    assert_eq!(r[1].document, "Top.SchDoc");
}

/// The buttons, the scope and the check boxes of the window; Ctrl+F again selects the old text, typing replaces it.
#[test]
fn window_options_change_the_result() {
    let mut h = plain_top("options", "Top.SchDoc");
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Find Text…  Ctrl+F").click();
    h.run();
    h.run();
    assert!(h.get_by_label("Find Next").accesskit_node().is_disabled());
    h.event(egui::Event::Text("sig".into()));
    h.run();
    let click = |h: &mut H, label: &str| {
        h.get_by_label(label).click();
        h.run();
        h.run();
    };
    let head = |h: &H| h.state().messages[0].clone();
    click(&mut h, "Current Document");
    click(&mut h, "Find Next");
    assert_eq!(
        head(&h),
        "Find Text Top.SchDoc: \"sig\" – 2 matches in 1 sheet"
    );
    click(&mut h, "Match Case");
    click(&mut h, "Find Next");
    assert_eq!(head(&h), "Find Text Top.SchDoc: \"sig\" – Not found");
    assert!(
        h.query_by_label("Not found").is_some(),
        "said in the window"
    );
    assert_eq!(h.state().messages.len(), 1, "the old rows are replaced");
    click(&mut h, "Match Case");
    // Ctrl+F in front: the text is selected, typing replaces it
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    h.event(egui::Event::Text("L?N".into()));
    h.run();
    click(&mut h, "Find Next");
    assert_eq!(head(&h), "Find Text Top.SchDoc: \"L?N\" – Not found");
    click(&mut h, "Wildcards * ?");
    click(&mut h, "Find Next");
    assert_eq!(
        head(&h),
        "Find Text Top.SchDoc: \"L?N\" – 1 match in 1 sheet"
    );
    click(&mut h, "Whole Words");
    click(&mut h, "Find Next");
    assert_eq!(
        head(&h),
        "Find Text Top.SchDoc: \"L?N\" – Not found",
        "LIN_TX is one word"
    );
    click(&mut h, "Close");
    assert!(h.query_by_label("Text to find").is_none());
    // opened again, a button used: Esc closes it
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    click(&mut h, "Find Previous");
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(h.query_by_label("Text to find").is_none());
}

/// The jump shows the place of the match and selects what a click on it selects: a sheet entry on the edge of its
/// symbol, a designator itself, a pin its part.
#[test]
fn matches_select_their_object_and_centre_on_it() {
    let mut h = sample("place", "Top.SchDoc");
    let centred = |h: &H, doc: &str, x: f64, y: f64| {
        let v = h.state().project.as_ref().unwrap().views[doc];
        let p = v.to_screen(tr_model::units::Point::new(
            tr_model::units::mil(x),
            tr_model::units::mil(y),
        ));
        let (c, tol) = (v.screen.center(), v.screen.width() / 5.0);
        assert!((p - c).length() < tol, "{p:?} is not near {c:?}");
    };
    assert_eq!(find(&mut h, q("LIN_TX")), 1);
    assert_eq!(selected(&h, "Top.SchDoc"), [SchKind::SheetEntry]);
    centred(&h, "Top.SchDoc", 3000.0, 4800.0);
    // (an object mention on Top.SchDoc can show R1 too, see plain_top)
    let r1 = Query {
        whole_words: true,
        ..q("R1")
    };
    h.state_mut().open_document("Child.SchDoc");
    h.run();
    assert!(find(&mut h, r1) >= 1);
    assert!(current(&h).starts_with("[Info] \"R1\" – Designator in Child.SchDoc at ("));
    assert_eq!(selected(&h, "Child.SchDoc"), [SchKind::Designator]);
    centred(&h, "Child.SchDoc", 3200.0, 3050.0);
    let pin = Query {
        whole_words: true,
        hidden: true, // the sample part hides its pin texts
        scope: Scope::Document,
        ..q("2")
    };
    assert!(find(&mut h, pin) >= 1);
    let row = current(&h);
    assert!(
        row.contains("\"2\" – Pin") && row.contains(" of R1 (hidden) in "),
        "{row}"
    );
    assert_eq!(selected(&h, "Child.SchDoc"), [SchKind::Component]);
}

/// A title block shows the value of its special string: the value is found, the name behind it is not. The hidden
/// document parameter that holds it is only counted, with Hidden Text it is a row without a place.
#[test]
fn drawn_text_is_searched_and_hidden_text_only_on_request() {
    let mut h = sample("hidden", "Top.SchDoc");
    assert_eq!(find(&mut h, q("Tracetium sample")), 1);
    let m = h.state().messages.clone();
    assert_eq!(
        m[0],
        "Find Text Demo: \"Tracetium sample\" – 1 match in 1 sheet (1 more in hidden text)"
    );
    assert!(m[1].starts_with("[Info] \"Tracetium sample\" – Text in Top.SchDoc at ("));
    assert_eq!(find(&mut h, q("=Title")), 0);
    let hidden = Query {
        hidden: true,
        ..q("Tracetium sample")
    };
    assert_eq!(find(&mut h, hidden), 2);
    let app = h.state();
    let line = (1..3)
        .find(|i| app.messages[*i].contains("(hidden)"))
        .expect("the hidden row");
    assert_eq!(
        app.messages[line],
        "[Info] \"Tracetium sample\" – Parameter Title (hidden) in Top.SchDoc"
    );
    assert!(app.message_target(line).is_none());
}

/// After Project › Validate the findings stay in the list; F3 from a match walks the matches, from a finding the
/// findings. A check that replaces the list ends the search.
#[test]
fn f3_keeps_to_the_matches_or_to_the_findings() {
    let mut h = plain_top("mixed", "Child.SchDoc");
    // a net label without a wire: one more finding with a place
    let finding = "[Warning] test finding".to_string();
    for _ in 0..2 {
        h.state_mut().push_message_at(messages::Message::at(
            finding.clone(),
            Target::Sheet {
                doc: "Child.SchDoc".into(),
                objects: Vec::new(),
                bbox: tr_model::units::Rect::new(
                    tr_model::units::Point::ORIGIN,
                    tr_model::units::Point::new(1000, 1000),
                ),
            },
        ));
    }
    assert_eq!(find(&mut h, q("SIG")), 3);
    assert_eq!(h.state().messages.len(), 6);
    let at = |h: &H| messages::state(&h.ctx).selected.unwrap();
    assert_eq!(at(&h), 5, "the match on the sheet in front");
    for want in [3, 4, 5, 3] {
        key(&mut h, egui::Modifiers::NONE, egui::Key::F3);
        assert_eq!(at(&h), want);
    }
    h.state_mut().message_jump(0);
    h.run();
    for want in [1, 0] {
        key(&mut h, egui::Modifiers::NONE, egui::Key::F3);
        assert_eq!(at(&h), want);
    }
    // a row added behind the search stays, with its place; the rows of the old search go
    let place = h.state().message_target(0).unwrap().clone();
    h.state_mut()
        .push_message_at(messages::Message::at("[Warning] later finding", place));
    assert_eq!(find(&mut h, q("LIN_TX")), 1);
    let m = h.state().messages.clone();
    assert_eq!(m.len(), 5, "{m:#?}");
    assert_eq!(m[2], "[Warning] later finding");
    assert!(h.state().message_target(2).is_some());
    assert_eq!(m.iter().filter(|l| l.starts_with("Find Text")).count(), 1);
    h.state_mut().validate();
    h.run();
    assert!(!h.state().messages.iter().any(|l| l.contains("Find Text")));
}

/// Edited sheets are searched again: an unsaved name is found, the same question after an edit is a new search.
#[test]
fn an_edit_makes_find_next_search_again() {
    let mut h = sample("edit", "Child.SchDoc");
    assert_eq!(find(&mut h, q("NEW_NET")), 0);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut("Child.SchDoc").unwrap().as_mut().unwrap();
    let port = ed.sheet.of_kind(SchKind::Port).next().unwrap().id;
    ed.modify(port, "Edit", |o| o.name = "NEW_NET".into());
    h.state_mut().find_text_next(true);
    h.run();
    h.run();
    assert!(current(&h).starts_with("[Info] \"NEW_NET\" – Port in Child.SchDoc"));
}

/// Without a project the menu item is disabled and Ctrl+F says why; a board in front leaves the project's sheets.
#[test]
fn without_a_sheet_the_command_says_why() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    assert!(!h.state().find_text.open);
    assert_eq!(
        h.state().messages.last().map(String::as_str),
        Some("Find Text: Open a project with a schematic sheet first.")
    );
    h.get_by_label("Edit").click();
    h.run();
    assert!(h
        .get_by_label("Find Text…  Ctrl+F")
        .accesskit_node()
        .is_disabled());

    let mut h = sample("board", "Demo.PcbDoc");
    h.state_mut().find_text.query.scope = Scope::Document;
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    assert_eq!(h.state().find_text.query.scope, Scope::Project);
    assert!(h
        .get_by_label("Current Document")
        .accesskit_node()
        .is_disabled());
}

/// The names of a harness connector live in the sheet's second record list: they are found and shown.
#[test]
fn harness_connector_texts_are_found() {
    let d = dir("harness");
    std::fs::create_dir_all(&d).unwrap();
    let prj = tr_io_refeda::sample::write_harness_project(&d).unwrap();
    let mut h = harness(&prj, "Harness.SchDoc");
    assert_eq!(find(&mut h, q("C1E2")), 1);
    let m = &h.state().messages;
    let line = m
        .iter()
        .position(|l| l.contains(" – Harness Entry in "))
        .unwrap_or_else(|| panic!("{m:#?}"));
    assert!(h.state_mut().message_jump(line));
}

/// A KiCad project: labels, designators and values of its sheets are found the same way.
#[test]
fn kicad_sheets_are_searched_too() {
    let d = dir("kicad");
    std::fs::create_dir_all(&d).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        let text = std::fs::read_to_string(src.join(f)).unwrap();
        std::fs::write(d.join(f), text.replace("\r\n", "\n")).unwrap();
    }
    let prj = d.join("demo.kicad_pro");
    std::fs::write(
        &prj,
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let mut h = harness(&prj, "demo.kicad_sch");
    assert_eq!(find(&mut h, q("4k7")), 1, "{:#?}", h.state().messages);
    let row = current(&h);
    assert!(
        row.contains("\"4k7\" – ") && row.contains(" of R4 in load.kicad_sch at ("),
        "{row}"
    );
    assert_eq!(h.state().active_doc.as_deref(), Some("load.kicad_sch"));
    assert_eq!(selected(&h, "load.kicad_sch"), [SchKind::Parameter]);
    let whole = Query {
        whole_words: true,
        match_case: true,
        ..q("VOUT")
    };
    assert_eq!(find(&mut h, whole), 3, "two labels and the note");
}

/// A library symbol in front: Current Document searches the symbol, a match selects the pin itself.
#[test]
fn a_library_symbol_is_searched_as_the_current_document() {
    let doc = "Sample.SchLib|RES";
    let mut h = sample("lib", doc);
    let pin = Query {
        scope: Scope::Document,
        hidden: true,
        ..q("2")
    };
    assert!(find(&mut h, pin) >= 1, "{:#?}", h.state().messages);
    assert_eq!(h.state().active_doc.as_deref(), Some(doc));
    assert_eq!(selected(&h, doc), [SchKind::Pin]);
}

/// More matches than the list takes are counted in a row of their own.
#[test]
fn a_long_list_says_how_much_is_left_out() {
    use tr_ui::find_text::MAX_ROWS;
    let d = dir("many");
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let recs: Vec<String> = (0..MAX_ROWS + 5)
        .map(|i| format!("|RECORD=25|Location.X=400|Location.Y={}|Text=N{i}", 10 + i))
        .collect();
    let recs: Vec<&str> = recs.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&d.join("Top.SchDoc"), &recs).unwrap();
    let mut h = harness(&prj, "Top.SchDoc");
    let all = Query {
        scope: Scope::Document,
        ..q("N")
    };
    assert_eq!(find(&mut h, all), MAX_ROWS + 5);
    let m = &h.state().messages;
    assert_eq!(m.len(), MAX_ROWS + 2);
    assert_eq!(
        m[MAX_ROWS + 1],
        "[Info] 5 more matches are not listed – narrow the search"
    );
    // that row is no match: the window gives no place among the matches for it
    h.state_mut().find_text_open();
    let shown = |h: &mut H, line: usize| {
        let mut st = messages::state(&h.ctx);
        st.selected = Some(line);
        messages::set_state(&h.ctx, st);
        h.run();
        h.run();
        let n = MAX_ROWS + 5;
        (
            h.query_by_label(&format!("{line} of {n} matches in 1 sheet"))
                .is_some(),
            h.query_by_label(&format!("{n} matches in 1 sheet"))
                .is_some(),
        )
    };
    assert_eq!(shown(&mut h, MAX_ROWS), (true, false));
    assert_eq!(shown(&mut h, MAX_ROWS + 1), (false, true));
}
