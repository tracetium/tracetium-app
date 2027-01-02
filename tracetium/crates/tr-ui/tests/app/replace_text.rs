//! Q-409: Edit › Replace Text… (Ctrl+H) – what changes and what stays, the question for every match and for
//! designators, one undo step on each sheet, the summary, the saved files. Synthetic sheets.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_edit::SheetEditor;
use tr_model::sch::{SchId, SchKind};
use tr_ui::replace_text::{Objects, Which, NAME};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const TOP: &str = "Top.SchDoc";
const CHILD: &str = "Child.SchDoc";

/// A part R1 with a shown pin name VCC, the comment "VCC ref" and a locked parameter; two net labels, a frame of two
/// lines, a title block string and the hidden document parameter it shows.
const TOP_RECORDS: [&str; 10] = [
    "|RECORD=1|Location.X=100|Location.Y=100|CurrentPartId=1|PartCount=2|LibReference=A",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=110|Location.Y=100|PinLength=20|PinConglomerate=56|Designator=1|Name=VCC",
    "|RECORD=34|OwnerIndex=1|Location.X=60|Location.Y=120|Text=R1|Name=Designator|FontID=1",
    "|RECORD=41|OwnerIndex=1|Location.X=60|Location.Y=80|Text=VCC ref|Name=Comment|FontID=1",
    "|RECORD=41|OwnerIndex=1|Location.X=60|Location.Y=60|Text=VCC fixed|Name=Note|FontID=1|ReadOnlyState=3",
    "|RECORD=25|Location.X=400|Location.Y=500|Text=VCC|Color=8388608",
    "|RECORD=25|Location.X=400|Location.Y=450|Text=VCC_IN|Color=8388608",
    "|RECORD=28|Location.X=600|Location.Y=300|Corner.X=800|Corner.Y=380|Text=VCC rail~1row 2|ShowBorder=T|FontID=1|WordWrap=T",
    "|RECORD=4|Location.X=820|Location.Y=80|Text==Title|Color=8388608|FontID=1",
    "|RECORD=41|Location.X=0|Location.Y=0|Text=VCC board|Name=Title|IsHidden=T",
];

/// A port and a power port VCC, a port VDD and the parts R2 and R3 (its designator locked).
const CHILD_RECORDS: [&str; 7] = [
    "|RECORD=18|Location.X=500|Location.Y=200|Width=60|Height=10|Name=VCC|IOType=3|Color=128",
    "|RECORD=17|Location.X=300|Location.Y=400|Orientation=1|Text=VCC|Style=2|Color=128",
    "|RECORD=18|Location.X=500|Location.Y=600|Width=60|Height=10|Name=VDD|IOType=3|Color=128",
    "|RECORD=1|Location.X=100|Location.Y=100|CurrentPartId=1|PartCount=2|LibReference=B",
    "|RECORD=34|OwnerIndex=4|Location.X=60|Location.Y=120|Text=R2|Name=Designator|FontID=1",
    "|RECORD=1|Location.X=200|Location.Y=100|CurrentPartId=1|PartCount=2|LibReference=B|DesignatorLocked=T",
    "|RECORD=34|OwnerIndex=6|Location.X=160|Location.Y=120|Text=R3|Name=Designator|FontID=1",
];

fn dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tr-ui-replace-{tag}-{}", std::process::id()))
}

fn harness(prj: &Path, open: &str) -> H {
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

fn project(tag: &str) -> H {
    let d = dir(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    for (doc, records) in [(TOP, &TOP_RECORDS[..]), (CHILD, &CHILD_RECORDS[..])] {
        tr_io_refeda::sample::write_schdoc_records(&d.join(doc), records).unwrap();
    }
    harness(&prj, TOP)
}

fn key(h: &mut H, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
    h.run();
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

/// Ctrl+H, the text to find, Tab, what to put there.
fn ask(h: &mut H, find: &str, with: &str) {
    key(h, egui::Modifiers::COMMAND, egui::Key::H);
    h.event(egui::Event::Text(find.into()));
    h.run();
    h.get_by_label("Replace with").focus();
    h.run();
    h.event(egui::Event::Text(with.into()));
    h.run();
}

fn ed<'a>(h: &'a mut H, doc: &str) -> &'a mut SheetEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.load(doc).unwrap();
    p.sheets.get_mut(doc).unwrap().as_mut().unwrap()
}

/// The stored texts of the kind, in file order.
fn stored(h: &mut H, doc: &str, k: SchKind) -> Vec<String> {
    let s = &ed(h, doc).sheet;
    let name = matches!(k, SchKind::Port | SchKind::SheetEntry);
    s.of_kind(k)
        .map(|o| if name { &o.name } else { &o.text }.clone())
        .collect()
}

fn undo(h: &mut H, doc: &str) {
    let e = ed(h, doc);
    assert_eq!(e.undo_label(), Some(NAME), "{doc}");
    assert!(e.undo());
    assert!(!e.can_undo(), "one undo step on {doc}");
}

/// Without the prompt every stored text of both sheets changes at once, one undo step each; what is drawn from
/// elsewhere, locked, a pin of a placed part or hidden stays and is counted; the merge with a used name is told.
#[test]
fn replace_all_changes_the_stored_texts_of_every_sheet_and_counts_the_rest() {
    let mut h = project("all");
    ask(&mut h, "VCC", "VDD");
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VDD", "VDD_IN"]);
    assert_eq!(stored(&mut h, TOP, SchKind::TextFrame), ["VDD rail~1row 2"]);
    assert_eq!(
        stored(&mut h, TOP, SchKind::Parameter),
        ["VDD ref", "VCC fixed", "VCC board"]
    );
    assert_eq!(stored(&mut h, TOP, SchKind::Label), ["=Title"]);
    assert_eq!(stored(&mut h, CHILD, SchKind::Port), ["VDD", "VDD"]);
    assert_eq!(stored(&mut h, CHILD, SchKind::PowerPort), ["VDD"]);
    let pin = ed(&mut h, TOP).sheet.of_kind(SchKind::Pin).next().unwrap();
    assert_eq!(pin.name, "VCC");
    let m = h.state().messages.clone();
    assert_eq!(
        m[0],
        "Replace Text Demo: \"VCC\" → \"VDD\" – 6 texts changed on 2 sheets; not changed: pins of placed parts (1), \
         locked (1), drawn from a value stored elsewhere (1) (1 more in hidden text)"
    );
    assert_eq!(
        m[1],
        "[Warning] \"VDD\" was \"VCC\", \"VDD\" before the replace – check that they should be the same"
    );
    assert_eq!(m.len(), 8, "{m:#?}");
    assert!(m[2].starts_with("[Info] \"VCC\" → \"VDD\" – Net Label in Top.SchDoc at ("));
    let rows = tr_ui::messages::rows(&m);
    assert!(rows.iter().all(|r| r.source == "Find"), "{rows:#?}");
    assert_eq!(rows[7].document, CHILD);
    assert!(
        h.query_by_label_contains("; different names are now the same, see Messages")
            .is_some(),
        "the window sums up too"
    );
    undo(&mut h, TOP);
    undo(&mut h, CHILD);
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VCC", "VCC_IN"]);
}

/// The prompt shows every match with its place and changes nothing before the end; Skip leaves one, Finish the rest.
/// Enter presses Replace This.
#[test]
fn the_prompt_asks_for_each_match_and_applies_the_answers_at_the_end() {
    let mut h = project("prompt");
    ask(&mut h, "VCC", "{CC=DD}");
    click(&mut h, "Current Document");
    click(&mut h, "Replace");
    // from the top of the sheet down
    assert!(h
        .query_by_label("Match 1 of 4: Net Label in Top.SchDoc")
        .is_some());
    assert!(h.query_by_label("\"VCC\" → \"VDD\"").is_some());
    let label = ed(&mut h, TOP).sheet.of_kind(SchKind::NetLabel).next();
    let label = label.unwrap().id;
    let selected = |h: &H| h.state().project.as_ref().unwrap().selection[TOP].clone();
    assert_eq!(selected(&h), [label], "the match is selected");
    assert!(
        h.get_by_label("Close").accesskit_node().is_disabled(),
        "the fields wait for the answer"
    );
    key(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    assert!(h
        .query_by_label("Match 2 of 4: Net Label in Top.SchDoc")
        .is_some());
    assert!(!ed(&mut h, TOP).can_undo(), "nothing is changed yet");
    click(&mut h, "Skip");
    assert!(h
        .query_by_label("\"VCC rail row 2\" → \"VDD rail row 2\"")
        .is_some());
    click(&mut h, "Replace This");
    assert!(h
        .query_by_label("Match 4 of 4: Parameter Comment of R1 in Top.SchDoc")
        .is_some());
    click(&mut h, "Finish");
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VDD", "VCC_IN"]);
    assert_eq!(stored(&mut h, TOP, SchKind::TextFrame), ["VDD rail~1row 2"]);
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter)[0], "VCC ref");
    assert!(
        h.state().messages[0].contains("2 texts changed on 1 sheet; not changed: skipped (2), ")
    );
    undo(&mut h, TOP);
    // Replace Rest: the first is skipped, the others follow without a question
    click(&mut h, "Replace");
    click(&mut h, "Skip");
    click(&mut h, "Replace Rest");
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VCC", "VDD_IN"]);
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter)[0], "VDD ref");
}

/// Esc and Cancel end the question without a change, a second Esc closes the window.
#[test]
fn a_canceled_run_changes_nothing() {
    let mut h = project("cancel");
    ask(&mut h, "VCC", "VDD");
    for by_key in [true, false] {
        click(&mut h, "Replace");
        click(&mut h, "Replace This");
        if by_key {
            key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
        } else {
            click(&mut h, "Cancel");
        }
        assert!(h.query_by_label("Canceled, nothing changed").is_some());
        assert!(!ed(&mut h, TOP).can_undo() && !ed(&mut h, CHILD).can_undo());
    }
    assert!(h.state().messages.is_empty());
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(h.query_by_label("Replace with").is_none(), "closed");
}

/// Designators change without the prompt only after a question, unless Designators Only asks for them; one locked
/// against annotation never.
#[test]
fn designators_are_changed_only_when_asked_for() {
    let mut h = project("designators");
    let all = |h: &mut H| {
        let mut v = stored(h, TOP, SchKind::Designator);
        v.extend(stored(h, CHILD, SchKind::Designator));
        v
    };
    ask(&mut h, "r", "X");
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    // R1, R2, "VCC ref" and "VCC rail row 2"
    assert!(h
        .query_by_label(
            "2 designators of the 4 matching texts would change. Change designators too?"
        )
        .is_some());
    click(&mut h, "Keep Designators");
    assert_eq!(all(&mut h), ["R1", "R2", "R3"]);
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter)[0], "VCC Xef");
    assert_eq!(stored(&mut h, TOP, SchKind::TextFrame), ["VCC Xail~1Xow 2"]);
    undo(&mut h, TOP);
    click(&mut h, "Replace All");
    click(&mut h, "Change Designators");
    assert_eq!(all(&mut h), ["X1", "X2", "R3"]);
    undo(&mut h, TOP);
    undo(&mut h, CHILD);
    click(&mut h, "Designators Only");
    click(&mut h, "Replace All");
    assert_eq!(all(&mut h), ["X1", "X2", "R3"], "no question");
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter)[0], "VCC ref");
}

/// Net Identifiers Only and Selected / Not Selected narrow the run; an empty net name is refused.
#[test]
fn the_choices_narrow_what_is_changed() {
    let mut h = project("narrow");
    let first: SchId = {
        let s = &ed(&mut h, TOP).sheet;
        s.of_kind(SchKind::NetLabel).next().unwrap().id
    };
    let select = |h: &mut H, ids: Vec<SchId>| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.insert(TOP.into(), ids);
    };
    let labels = |h: &mut H| stored(h, TOP, SchKind::NetLabel);
    ask(&mut h, "vcc", "V");
    h.state_mut().replace_text.prompt = false;
    h.state_mut().replace_text.job.which = Which::Nets;
    h.state_mut().replace_text_run();
    assert_eq!(labels(&mut h), ["V", "V_IN"]);
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter)[0], "VCC ref");
    undo(&mut h, TOP);
    undo(&mut h, CHILD);
    for (objects, want) in [
        (Objects::Selected, ["V", "VCC_IN"]),
        (Objects::NotSelected, ["VCC", "V_IN"]),
    ] {
        select(&mut h, vec![first]);
        h.state_mut().replace_text.job.objects = objects;
        h.state_mut().replace_text_run();
        assert_eq!(labels(&mut h), want);
        undo(&mut h, TOP);
    }
    h.state_mut().replace_text.job.objects = Objects::All;
    h.state_mut().replace_text.job.with = String::new();
    h.state_mut().messages.clear();
    h.state_mut().replace_text_run();
    assert_eq!(labels(&mut h), ["VCC", "_IN"]);
    assert!(h.state().messages[0].contains("new text empty, too long or with a \"|\" ("));
    h.state_mut().replace_text.job.query.text = "nowhere".into();
    h.state_mut().messages.clear();
    h.state_mut().replace_text_run();
    assert_eq!(
        h.state().messages,
        ["Replace Text Demo: \"nowhere\" → \"\" – Not found"]
    );
}

/// The menu opens the window with the text of Find Text and closes that one; a changed sheet is saved and read back.
#[test]
fn it_takes_over_from_find_text_and_the_result_is_saved() {
    let mut h = project("save");
    h.state_mut().find_text.query.text = "VCC_IN".into();
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    click(&mut h, "Edit");
    click(&mut h, "Replace Text…  Ctrl+H");
    assert!(h.query_by_label("Find Next").is_none(), "one window");
    assert_eq!(h.state().replace_text.job.query.text, "VCC_IN");
    h.get_by_label("Replace with").focus();
    h.run();
    h.event(egui::Event::Text("V_IN".into()));
    h.run();
    key(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    assert!(h
        .query_by_label("Match 1 of 1: Net Label in Top.SchDoc")
        .is_some());
    click(&mut h, "Replace This");
    h.state_mut().project.as_mut().unwrap().save(TOP).unwrap();
    let s = tr_io_refeda::schdoc::read_schdoc(&dir("save").join(TOP)).unwrap();
    let names: Vec<&str> = s
        .of_kind(SchKind::NetLabel)
        .map(|o| o.text.as_str())
        .collect();
    assert_eq!(names, ["VCC", "V_IN"]);
    // and back to Find Text
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    assert!(h.query_by_label("Replace with").is_none());
}

/// In a symbol of a library the pins are its own: their names change.
#[test]
fn pins_of_a_library_symbol_are_changed() {
    let doc = "Sample.SchLib|RES";
    let prj = tr_io_refeda::sample::write_sample_project(&dir("lib")).unwrap();
    let mut h = harness(&prj, doc);
    let pins = |h: &mut H| -> Vec<(String, String)> {
        let s = &ed(h, doc).sheet;
        s.of_kind(SchKind::Pin)
            .map(|o| (o.text.clone(), o.name.clone()))
            .collect()
    };
    let before = pins(&mut h);
    ask(&mut h, "?", "{1=7}{A=IN}");
    let r = &mut h.state_mut().replace_text;
    r.prompt = false;
    r.job.query.hidden = true;
    r.job.query.wildcards = true;
    r.job.query.whole_words = true;
    r.job.query.scope = tr_ui::find_text::Scope::Document;
    h.state_mut().replace_text_run();
    let after = pins(&mut h);
    assert_eq!(before[0], ("1".into(), "A".into()));
    assert_eq!(after[0], ("7".into(), "IN".into()));
    assert_eq!(after[1..], before[1..]);
    let e = ed(&mut h, doc);
    assert!(e.undo() && !e.can_undo(), "number and name in one step");
}

/// A KiCad sheet keeps the name of a port in two places of the model; the new name reaches the file.
#[test]
fn a_port_of_a_kicad_sheet_is_renamed_in_its_file() {
    let d = dir("kicad");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::copy(src.join(f), d.join(f)).unwrap();
    }
    let prj = d.join("demo.kicad_pro");
    std::fs::write(
        &prj,
        "{\n  \"meta\": {\"filename\": \"demo.kicad_pro\", \"version\": 1}\n}\n",
    )
    .unwrap();
    let mut h = harness(&prj, "load.kicad_sch");
    ask(&mut h, "IN", "SUPPLY");
    let r = &mut h.state_mut().replace_text;
    r.prompt = false;
    r.job.which = Which::Nets;
    r.job.query.whole_words = true;
    h.state_mut().replace_text_run();
    let head = h.state().messages[0].clone();
    assert!(head.contains("2 texts changed on 2 sheets"), "{head}");
    for (doc, was, now) in [
        (
            "load.kicad_sch",
            "(hierarchical_label \"IN\"",
            "(hierarchical_label \"SUPPLY\"",
        ),
        ("demo.kicad_sch", "(pin \"IN\"", "(pin \"SUPPLY\""),
    ] {
        let old = std::fs::read_to_string(d.join(doc)).unwrap();
        assert!(old.contains(was));
        h.state_mut().project.as_mut().unwrap().save(doc).unwrap();
        let new = std::fs::read_to_string(d.join(doc)).unwrap();
        assert_eq!(new, old.replace(was, now), "only the name changed");
    }
    // the same for a name typed on the sheet or in Properties
    let e = ed(&mut h, "load.kicad_sch");
    let port = e.sheet.of_kind(SchKind::Port).next().unwrap().id;
    tr_ui::place::edit_text(e, port, "FEED");
    let p = h.state_mut().project.as_mut().unwrap();
    p.save("load.kicad_sch").unwrap();
    let new = std::fs::read_to_string(d.join("load.kicad_sch")).unwrap();
    assert!(new.contains("(hierarchical_label \"FEED\""));
}

/// The questions select the match they show; at the end the user's own selection is back, which the next run goes by.
/// What the user selects during the questions stays.
#[test]
fn the_selection_before_the_questions_is_back_at_their_end() {
    let mut h = project("selection");
    let first = {
        let s = &ed(&mut h, TOP).sheet;
        s.of_kind(SchKind::NetLabel).next().unwrap().id
    };
    let part = ed(&mut h, TOP).sheet.of_kind(SchKind::Component).next();
    let part = part.unwrap().id;
    fn sel(h: &mut H) -> &mut Vec<SchId> {
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.entry(TOP.into()).or_default()
    }
    *sel(&mut h) = vec![first];
    ask(&mut h, "VCC", "V");
    click(&mut h, "Not Selected");
    for end in ["Cancel", "Finish", "Skip"] {
        click(&mut h, "Replace");
        assert_ne!(*sel(&mut h), [first], "the match is shown");
        while h.query_by_label("Finish").is_some() {
            click(&mut h, "Skip");
            if h.query_by_label(end).is_some() {
                click(&mut h, end);
            }
        }
        assert_eq!(*sel(&mut h), [first], "{end}");
    }
    click(&mut h, "Replace");
    *sel(&mut h) = vec![part];
    click(&mut h, "Cancel");
    assert_eq!(*sel(&mut h), [part], "chosen meanwhile");
    *sel(&mut h) = vec![first];
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VCC", "V_IN"]);
}

/// Ctrl+F during the questions opens Find Text: the run ends without a change and the user's own selection is back,
/// so the next run with "Not Selected" leaves out the right object.
#[test]
fn find_text_opened_during_the_questions_gives_the_selection_back() {
    let mut h = project("selection_find");
    let first = {
        let s = &ed(&mut h, TOP).sheet;
        s.of_kind(SchKind::NetLabel).next().unwrap().id
    };
    fn sel(h: &mut H) -> &mut Vec<SchId> {
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.entry(TOP.into()).or_default()
    }
    let before = stored(&mut h, TOP, SchKind::NetLabel);
    *sel(&mut h) = vec![first];
    ask(&mut h, "VCC", "V");
    click(&mut h, "Not Selected");
    click(&mut h, "Replace");
    assert_ne!(*sel(&mut h), [first], "the match is shown");
    key(&mut h, egui::Modifiers::COMMAND, egui::Key::F);
    assert!(h.query_by_label("Find Next").is_some());
    assert!(h.query_by_label("Finish").is_none(), "the questions ended");
    assert_eq!(*sel(&mut h), [first]);
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), before);
    h.state_mut().find_text.query.text = "VCC".into(); // Replace Text takes it over
    click(&mut h, "Edit");
    click(&mut h, "Replace Text…  Ctrl+H");
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VCC", "V_IN"]);
}

/// A question ends with its project: nothing of the next one, with sheets of the same names, is changed.
#[test]
fn another_project_ends_the_question() {
    let mut h = project("first");
    let prj = dir("second");
    let prj = tr_io_refeda::sample::write_sample_project(&prj).unwrap();
    for (doc, records) in [(TOP, &TOP_RECORDS[..]), (CHILD, &CHILD_RECORDS[..])] {
        tr_io_refeda::sample::write_schdoc_records(&dir("second").join(doc), records).unwrap();
    }
    ask(&mut h, "VCC", "VDD");
    for close_first in [false, true] {
        click(&mut h, "Replace");
        assert!(h.query_by_label("Replace Rest").is_some());
        if close_first {
            h.state_mut().close_project_now();
        }
        h.state_mut().open_project(&prj).unwrap();
        h.state_mut().open_document(TOP);
        h.run();
        h.run();
        assert!(h.query_by_label("Replace Rest").is_none(), "{close_first}");
        assert!(!ed(&mut h, TOP).can_undo() && !ed(&mut h, CHILD).can_undo());
    }
}

/// A sheet name that shows a parameter is drawn from elsewhere, like a text string that does.
#[test]
fn a_sheet_name_that_shows_a_parameter_stays() {
    let mut h = project("sheetname");
    let e = ed(&mut h, TOP);
    let title = e.sheet.of_kind(SchKind::Label).next().unwrap().id;
    let mut name = e.sheet.get(title).unwrap().clone();
    name.kind = SchKind::SheetName;
    e.sheet.objects.iter_mut().for_each(|o| {
        if o.id == title {
            *o = name.clone();
        }
    });
    ask(&mut h, "board", "=x");
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    assert_eq!(stored(&mut h, TOP, SchKind::SheetName), ["=Title"]);
    let m = &h.state().messages[0];
    assert!(m.contains("drawn from a value stored elsewhere (1)"), "{m}");
    let with_title = |h: &mut H| {
        let e = ed(h, TOP);
        let p = e.sheet.of_kind(SchKind::Parameter).last().unwrap().id;
        e.modify(p, "Title", |x| x.text = "The Title Here".into());
    };
    with_title(&mut h);
    h.state_mut().replace_text.job.query.text = "Title".into();
    h.state_mut().replace_text.job.with = "Name".into();
    h.state_mut().replace_text_run();
    assert_eq!(stored(&mut h, TOP, SchKind::SheetName), ["=Title"]);
}

/// Every pair of names that became one is told: both changed by the run, one of them skipped, parts without a number.
#[test]
fn names_that_become_one_are_told_after_the_answers() {
    let mut h = project("merge");
    let warned = |h: &mut H| -> Vec<String> {
        let m = std::mem::take(&mut h.state_mut().messages);
        let w = m.into_iter().map(|m| m.to_string());
        w.filter(|m| m.starts_with("[Warning]")).collect()
    };
    let warning = |new: &str, were: &str| {
        format!("[Warning] \"{new}\" was {were} before the replace – check that they should be the same")
    };
    ask(&mut h, "V*", "SAME");
    h.state_mut().replace_text.prompt = false;
    h.state_mut().replace_text.job.query.wildcards = true;
    h.state_mut().replace_text.job.which = Which::Nets;
    h.state_mut().replace_text_run();
    let all = warning("SAME", "\"VCC\", \"VCC_IN\", \"VDD\"");
    assert_eq!(warned(&mut h), [all]);
    // the same name everywhere, under a new name: nothing to tell
    h.state_mut().replace_text.job.query.text = "SAME".into();
    h.state_mut().replace_text.job.with = "OTHER".into();
    h.state_mut().replace_text_run();
    assert_eq!(warned(&mut h), [""; 0]);
    let parts = |h: &mut H, find: &str, with: &str| {
        let r = &mut h.state_mut().replace_text;
        r.job.which = Which::Designators;
        r.job.query.text = find.into();
        r.job.with = with.into();
        h.state_mut().replace_text_run();
    };
    parts(&mut h, "R?", "R9");
    assert_eq!(warned(&mut h), [warning("R9", "\"R1\", \"R2\"")]);
    // "R?" is no name: two parts that were both R? are two parts
    h.state_mut().replace_text.job.query.wildcards = false;
    parts(&mut h, "R9", "R?");
    warned(&mut h);
    parts(&mut h, "R?", "R7");
    assert_eq!(warned(&mut h), [warning("R7", "\"R?\", \"R?\"")]);
    // a match skipped in the questions keeps its name
    h.state_mut().replace_text.prompt = true;
    h.state_mut().replace_text.job.query.wildcards = true;
    parts(&mut h, "R*", "R3");
    h.run();
    h.run();
    click(&mut h, "Replace This");
    click(&mut h, "Skip");
    assert_eq!(warned(&mut h), [warning("R3", "\"R3\", \"R7\"")]);
}

/// A parameter whose value alone is read-only (`ReadOnlyState=2`) stays like a locked one.
#[test]
fn a_read_only_value_is_not_replaced() {
    let mut h = project("half-locked");
    let e = ed(&mut h, TOP);
    let of_name = |n: &str| e.sheet.live().find(|o| o.name == n).unwrap().id;
    let (comment, note) = (of_name("Comment"), of_name("Note"));
    for id in [comment, note] {
        e.modify(id, "test", |o| {
            o.locked = false;
            o.half_lock = Some(tr_model::sch::HalfLock::Value);
        });
    }
    ask(&mut h, "VCC", "VDD");
    click(&mut h, "Prompt On Replace");
    click(&mut h, "Replace All");
    let kept = ["VCC ref", "VCC fixed", "VCC board"];
    assert_eq!(stored(&mut h, TOP, SchKind::Parameter), kept);
    assert_eq!(stored(&mut h, TOP, SchKind::NetLabel), ["VDD", "VDD_IN"]);
}
