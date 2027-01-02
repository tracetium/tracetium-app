//! QUEUE Q-070 (P-schematic-0012 … 0019, KB-0022, KB-0461): Tools › Annotation – the Annotate window (order of
//! processing, Update Changes List, Reset All / Reset Duplicates, locks, Accept Changes → Engineering Change Order → Execute = one undo step per sheet),
//! Reset Schematic Designators / Reset Duplicate Schematic Designators / Force Annotate with their confirmation and
//! Annotate Schematics Quietly. Synthetic two-sheet project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const A: &str = "A.SchDoc";
const B: &str = "B.SchDoc";

/// Component record + designator + Comment (record numbers: the component is record `n`, OwnerIndex = n).
fn part(n: usize, x: i32, y: i32, des: &str, lib: &str, parts: i32, extra: &str) -> Vec<String> {
    vec![
        format!("|RECORD=1|LibReference={lib}|PartCount={}|Location.X={x}|Location.Y={y}|CurrentPartId=1|Color=128{extra}", parts + 1),
        format!("|RECORD=34|OwnerIndex={n}|Location.X={}|Location.Y={}|Text={des}|Name=Designator|Color=8388608", x + 20, y + 10),
        format!("|RECORD=41|OwnerIndex={n}|Location.X={}|Location.Y={}|Text={lib}|Name=Comment|Color=8388608", x + 20, y - 10),
    ]
}

fn write_project(dir: &std::path::Path) -> std::path::PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut a = Vec::new();
    for (i, (x, y, d, lib, parts, extra)) in [
        (100, 500, "R?", "RES", 1, ""),
        (300, 500, "R?", "RES", 1, ""),
        (500, 500, "R1", "RES", 1, ""),
        (100, 200, "U?", "DUAL", 2, ""),
        (300, 200, "U?", "DUAL", 2, ""),
        (500, 200, "R?", "RES", 1, "|DesignatorLocked=T"),
    ]
    .into_iter()
    .enumerate()
    {
        a.extend(part(1 + 3 * i, x, y, d, lib, parts, extra));
    }
    let refs: Vec<&str> = a.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&dir.join(A), &refs).unwrap();
    let b = part(1, 100, 100, "R?", "RES", 1, "");
    let refs: Vec<&str> = b.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&dir.join(B), &refs).unwrap();
    let prj = dir.join("Ann.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n[Document2]\r\nDocumentPath=B.SchDoc\r\n",
    )
    .unwrap();
    prj
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-annotate-{tag}-{}", std::process::id()));
    let prj = write_project(&dir);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(A);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// Designators (with the part letter of multi-part parts) of a sheet in file order.
fn designators(h: &Harness<'static, TracetiumApp>, doc: &str) -> Vec<String> {
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets.get(doc).unwrap().as_ref().unwrap();
    ed.sheet
        .of_kind(SchKind::Designator)
        .map(|d| ed.sheet.designator_shown(d).to_string())
        .collect()
}

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label_contains("Annotation").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

#[test]
fn annotate_window_update_accept_undo_save() {
    let (mut h, dir) = harness("dialog");
    menu(&mut h, "Annotate Schematics…");
    assert!(h.state().annotate.is_some(), "the Annotate window is open");
    h.get_by_label("Across Then Down").click();
    h.run();
    h.get_by_label("Update Changes List").click();
    h.run();
    // Q-305: the Sub columns hold plain part numbers, no letters: the two U? are both part 1, proposed 1 and 2
    assert!(h.query_all_by_label("B").next().is_none());
    assert!(h.query_all_by_label("1").count() >= 3);
    assert!(h.query_all_by_label("2").next().is_some());
    let w = h.state().annotate.clone().unwrap();
    let got: Vec<String> = w
        .proposed
        .iter()
        .zip(&w.parts)
        .map(|(c, p)| {
            if p.parts > 1 {
                format!("{}{}", c.designator, tr_model::sch::part_suffix(c.part))
            } else {
                c.designator.clone()
            }
        })
        .collect();
    // KB-0022: R1 kept, the R? numbered in order, the two U? parts share U1, the locked R? stays, sheet B goes on
    assert_eq!(got, ["R2", "R3", "R1", "U1A", "U1B", "R?", "R4"]);
    assert!(
        w.info.as_deref().unwrap().starts_with(
            "Update Changes List: 5 changes since the previous state, 5 since the original state"
        ),
        "{:?}",
        w.info
    );
    h.get_by_label("5 parts will change");
    h.get_by_label("Accept Changes (Create ECO)").click();
    h.run();
    assert!(h.state().annotate.is_none(), "Accept closes the window");
    // Q-073 (P-schematic-0017): the Engineering Change Order – one Annotate Component row per changed part
    {
        let e = h
            .state()
            .annotate_eco
            .as_ref()
            .expect("the change order window is open");
        let objs: Vec<String> = e.rows.iter().map(|r| e.object(r)).collect();
        assert_eq!(
            objs,
            [
                "R? -> R2",
                "R? -> R3",
                "U?A -> U1A",
                "U?A -> U1B",
                "R? -> R4"
            ]
        );
    }
    assert_eq!(
        designators(&h, A),
        ["R?", "R?", "R1", "U?A", "U?A", "R?"],
        "nothing written before Execute"
    );
    h.get_by_label("Validate Changes").click();
    h.run();
    h.get_by_label("Validate Changes: 5 of 5 enabled changes can be executed");
    h.get_by_label("Execute Changes").click();
    h.run();
    h.get_by_label("Execute Changes: 5 of 5 changes done");
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().annotate_eco.is_none());
    assert_eq!(designators(&h, A), ["R2", "R3", "R1", "U1A", "U1B", "R?"]);
    assert_eq!(designators(&h, B), ["R4"]);
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Annotate Schematics: 5 designators changed on 2 sheets (A.SchDoc, B.SchDoc)"
    );
    // one undo step per sheet
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(A).unwrap();
        assert_eq!(ed.undo_label(), Some("Annotate Schematics"));
        assert!(ed.undo());
        assert!(!ed.can_undo());
    }
    assert_eq!(designators(&h, A), ["R?", "R?", "R1", "U?A", "U?A", "R?"]);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(A).unwrap().redo());
    }
    assert_eq!(
        h.state().dirty_documents(),
        vec![A.to_string(), B.to_string()]
    );
    assert_eq!(h.state_mut().save_all().len(), 2);
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(A)).unwrap();
    let des: Vec<String> = back
        .of_kind(SchKind::Designator)
        .map(|d| back.designator_shown(d).to_string())
        .collect();
    assert_eq!(des, ["R2", "R3", "R1", "U1A", "U1B", "R?"]);
    // the configuration stays for the next time (Annotate Quietly uses it)
    assert_eq!(
        h.state().annotate_settings.order,
        tr_edit::annotate::Order::AcrossThenDown
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reset_all_reset_duplicates_and_locks_in_the_window() {
    let (mut h, dir) = harness("locks");
    menu(&mut h, "Annotate Schematics…");
    h.get_by_label("Reset All").click();
    h.run();
    let w = h.state().annotate.clone().unwrap();
    assert_eq!(w.proposed[2].designator, "R?", "R1 reset");
    // lock the first part in the list (designator) and the second U part (sub-part)
    {
        let w = h.state_mut().annotate.as_mut().unwrap();
        w.parts[0].designator_locked = true;
        w.parts[4].part_locked = true;
    }
    h.get_by_label("Across Then Down").click();
    h.run();
    h.get_by_label("Update Changes List").click();
    h.run();
    let w = h.state().annotate.clone().unwrap();
    let got: Vec<(String, i32)> = w
        .proposed
        .iter()
        .map(|c| (c.designator.clone(), c.part))
        .collect();
    assert_eq!(
        got,
        [
            ("R?".into(), 1),
            ("R1".into(), 1),
            ("R2".into(), 1),
            ("U1".into(), 1),
            ("U2".into(), 1),
            ("R?".into(), 1),
            ("R3".into(), 1)
        ],
        "a locked designator stays, a locked sub-part A cannot join U1 (A taken)"
    );
    h.get_by_label("Accept Changes (Create ECO)").click();
    h.run();
    h.get_by_label("Execute Changes").click();
    h.run();
    h.get_by_label("Close").click();
    h.run();
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets.get(A).unwrap().as_ref().unwrap();
    let comps: Vec<_> = ed.sheet.of_kind(SchKind::Component).collect();
    assert!(
        comps[0].props.flag("DesignatorLocked"),
        "the lock is written"
    );
    assert!(comps[4].props.flag("PartIDLocked"));
    // Reset Duplicates in the window: make two R1 and reset the duplicates
    drop(comps);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(B).unwrap();
        let d = ed.sheet.of_kind(SchKind::Designator).next().unwrap().id;
        ed.modify(d, "Edit", |o| o.text = "R1".into());
    }
    menu(&mut h, "Annotate Schematics…");
    h.get_by_label("Reset Duplicates").click();
    h.run();
    let w = h.state().annotate.clone().unwrap();
    assert_eq!(w.proposed[1].designator, "R1", "the first R1 keeps it");
    assert_eq!(
        w.proposed[6].designator, "R?",
        "the duplicate on B is reset (KB-0461)"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().annotate.is_none(), "Esc closes the window");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reset_quietly_force_from_the_menu() {
    let (mut h, dir) = harness("menu");
    h.state_mut().annotate_settings.order = tr_edit::annotate::Order::AcrossThenDown;
    menu(&mut h, "Annotate Schematics Quietly");
    assert_eq!(designators(&h, A), ["R2", "R3", "R1", "U1A", "U1B", "R?"]);
    assert_eq!(designators(&h, B), ["R4"]);
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Annotate Schematics Quietly: 5 designators changed on 2 sheets (A.SchDoc, B.SchDoc)"
    );
    menu(&mut h, "Reset Schematic Designators…");
    h.get_by_label("Continue?");
    h.get_by_label_contains("6 designators will be reset");
    h.get_by_label("No").click();
    h.run();
    assert_eq!(designators(&h, B), ["R4"], "No changes nothing");
    menu(&mut h, "Reset Schematic Designators…");
    h.get_by_label("Yes").click();
    h.run();
    assert_eq!(designators(&h, A), ["R?", "R?", "R?", "U?A", "U?B", "R?"]);
    assert_eq!(designators(&h, B), ["R?"]);
    // Force = reset + annotate again (from R? state the same numbering, R1 now included)
    menu(&mut h, "Force Annotate All Schematics…");
    h.get_by_label_contains("0 designators will be reset");
    h.get_by_label("Yes").click();
    h.run();
    assert_eq!(designators(&h, A), ["R1", "R2", "R3", "U1A", "U1B", "R?"]);
    assert_eq!(designators(&h, B), ["R4"]);
    // a duplicate made by hand: Reset Duplicate Schematic Designators resets the second one only
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(B).unwrap();
        let d = ed.sheet.of_kind(SchKind::Designator).next().unwrap().id;
        ed.modify(d, "Edit", |o| o.text = "R2".into());
    }
    menu(&mut h, "Reset Duplicate Schematic Designators…");
    h.get_by_label_contains("1 duplicate designators will be reset");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(designators(&h, A), ["R1", "R2", "R3", "U1A", "U1B", "R?"]);
    assert_eq!(designators(&h, B), ["R?"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-073 (P-schematic-0012 / 0013): the settings live in the project file – `[Annotate]` and the per-document
/// keys are written over the old text, and read back over the session's defaults.
#[test]
fn annotate_settings_round_trip_through_the_project_text() {
    use tr_edit::annotate::{MatchParam, Order, Scope, Settings};
    use tr_ui::annotate::{settings_from_project, settings_to_project};
    let docs = vec![A.to_string(), B.to_string()];
    // a corpus-like project: the defaults RefEDA writes
    let text = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\nAnnotationEnabled=1\r\nAnnotateStartValue=1\r\nAnnotationIndexControlEnabled=0\r\nAnnotateSuffix=\r\nAnnotateScope=All\r\nAnnotateOrder=0\r\nDoLibraryUpdate=1\r\n\r\n[Document2]\r\nDocumentPath=B.SchDoc\r\nAnnotationEnabled=1\r\nAnnotateStartValue=1\r\nAnnotationIndexControlEnabled=0\r\nAnnotateSuffix=\r\nAnnotateScope=All\r\nAnnotateOrder=1\r\n\r\n[Annotate]\r\nSortOrder=3\r\nSortLocation=0\r\nReplaceSubparts=0\r\nMatchParameter1=Comment\r\nMatchStrictly1=1\r\nMatchParameter2=Library Reference\r\nMatchStrictly2=1\r\nPhysicalNamingFormat=$Component_$RoomName\r\n";
    let s = settings_from_project(text, &docs, &Settings::default());
    assert_eq!(s.order, Order::AcrossThenDown);
    assert!(s.replace_sub_parts);
    assert_eq!(s.matching, tr_edit::annotate::default_matching());
    assert_eq!((s.sheets[0].order, s.sheets[1].order), (1, 2));
    // writing the same settings back changes nothing
    assert_eq!(settings_to_project(text, &s), text);
    let mut t = s.clone();
    t.order = Order::UpThenAcross;
    t.replace_sub_parts = false;
    t.matching = vec![MatchParam {
        name: "Value".into(),
        strict: false,
    }];
    t.sheets[1].include = false;
    t.sheets[1].start_index = Some(100);
    t.sheets[1].suffix = "_B".into();
    t.sheets[1].order = 1;
    t.sheets[0].order = 2;
    t.sheets[0].scope = Scope::OnlySelected;
    let out = settings_to_project(text, &t);
    assert!(out.contains("[Annotate]\r\nSortOrder=0\r\nSortLocation=0\r\nReplaceSubparts=1\r\nMatchParameter1=Value\r\nMatchStrictly1=0\r\nPhysicalNamingFormat=$Component_$RoomName\r\n"), "{out}");
    assert!(out.contains("[Document2]\r\nDocumentPath=B.SchDoc\r\nAnnotationEnabled=0\r\nAnnotateStartValue=100\r\nAnnotationIndexControlEnabled=1\r\nAnnotateSuffix=_B\r\nAnnotateScope=All\r\nAnnotateOrder=0\r\n"), "{out}");
    // an unknown scope name is not invented: the stored All stays, the order moves
    assert!(out.contains("DocumentPath=A.SchDoc\r\nAnnotationEnabled=1\r\nAnnotateStartValue=1\r\nAnnotationIndexControlEnabled=0\r\nAnnotateSuffix=\r\nAnnotateScope=All\r\nAnnotateOrder=1\r\nDoLibraryUpdate=1\r\n"), "{out}");
    let back = settings_from_project(&out, &docs, &Settings::default());
    assert_eq!(back.order, Order::UpThenAcross);
    assert!(!back.replace_sub_parts);
    assert_eq!(back.matching, t.matching);
    assert_eq!(back.sheets[1].start_index, Some(100));
    assert_eq!(back.sheets[1].suffix, "_B");
    assert!(!back.sheets[1].include);
    assert_eq!((back.sheets[0].order, back.sheets[1].order), (2, 1));
    // a project without any annotation keys keeps the session's settings
    let bare = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n";
    assert_eq!(settings_from_project(bare, &docs, &t).matching, t.matching);
}

/// QUEUE Q-073 (P-schematic-0013 / 0015): Replace Sub-Parts, the Matching Options list with its context menu, the
/// Proposed Change List selection (Select All With '?', Designator › Lock Selected) – and the settings are stored in
/// the project file when the window closes, then read back by the next Annotate window.
#[test]
fn matching_list_selection_and_settings_kept_in_the_project() {
    let (mut h, dir) = harness("q073");
    menu(&mut h, "Annotate Schematics…");
    h.get_by_label("Replace Sub-Parts").click();
    h.run();
    assert!(
        !h.state()
            .annotate
            .as_ref()
            .unwrap()
            .settings
            .replace_sub_parts
    );
    // Matching Options: select Comment, right-click › Disable Selected
    h.get_by_label("Comment").click();
    h.run();
    h.get_by_label("Comment").click_secondary();
    h.run();
    h.get_by_label("Disable Selected").click();
    h.run();
    let names: Vec<String> = h
        .state()
        .annotate
        .as_ref()
        .unwrap()
        .settings
        .matching
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(names, ["Library Reference"]);
    // right-click Library Reference › Disable Strict Matching On All
    h.get_by_label("Library Reference").click_secondary();
    h.run();
    h.get_by_label("Disable Strict Matching On All").click();
    h.run();
    assert!(!h.state().annotate.as_ref().unwrap().settings.matching[0].strict);
    // Proposed Change List: right-click R1 › Selection › Select All With '?', then Designator › Lock Selected
    h.query_all_by_label("R1").next().unwrap().click_secondary();
    h.run();
    h.get_by_label("Selection ⏵").click();
    h.run();
    h.get_by_label("Select All With '?'").click();
    h.run();
    assert_eq!(
        h.state().annotate.as_ref().unwrap().sel.len(),
        6,
        "every part ending in ?"
    );
    h.get_by_label("6 rows selected");
    // a right-click on a selected row keeps the selection (on an unselected one it selects just that row)
    h.query_all_by_label("R?").next().unwrap().click_secondary();
    h.run();
    h.get_by_label("Designator ⏵").click();
    h.run();
    h.get_by_label("Lock Selected").click();
    h.run();
    let w = h.state().annotate.clone().unwrap();
    let locked: Vec<bool> = w.parts.iter().map(|p| p.designator_locked).collect();
    assert_eq!(locked, [true, true, false, true, true, true, true]);
    h.get_by_label("Update Changes List").click();
    h.run();
    assert_eq!(
        h.state().annotate.as_ref().unwrap().proposed,
        h.state().annotate.as_ref().unwrap().original,
        "locked parts get no number"
    );
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().annotate.is_none());
    let text = std::fs::read_to_string(dir.join("Ann.PrjPcb")).unwrap();
    assert!(text.contains("[Annotate]\r\nSortOrder=0\r\nSortLocation=0\r\nReplaceSubparts=1\r\nMatchParameter1=Library Reference\r\nMatchStrictly1=0\r\n"), "{text}");
    assert!(text.contains("[Document2]\r\nDocumentPath=B.SchDoc\r\nAnnotationEnabled=1\r\nAnnotateStartValue=1\r\nAnnotationIndexControlEnabled=0\r\nAnnotateSuffix=\r\nAnnotateScope=All\r\nAnnotateOrder=1\r\n"), "{text}");
    // a new session (fresh app) reads them back from the project
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("Ann.PrjPcb")).unwrap();
    app.open_annotate();
    let s = &app.annotate.as_ref().unwrap().settings;
    assert!(!s.replace_sub_parts);
    assert_eq!(s.matching.len(), 1);
    assert_eq!(s.matching[0].name, "Library Reference");
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-073 (P-schematic-0022 / 0159 … 0162): Tools › Annotation › Number Schematic Sheets… – Auto Sheet Number
/// depth first, Auto Document Number, Update Sheet Count, a number typed in place; OK writes the sheets' own
/// SheetNumber / DocumentNumber / SheetTotal parameters (one undo step per sheet) and they survive save → reopen;
/// Automatic Sheet Numbering goes to the project file.
#[test]
fn number_schematic_sheets_writes_the_sheet_parameters() {
    let (mut h, dir) = harness("sheetnum");
    menu(&mut h, "Number Schematic Sheets…");
    assert!(h.state().sheet_numbering.is_some());
    h.get_by_label("Auto Sheet Number").click();
    h.run();
    h.get_by_label("Sheets Hierarchical Structure - Depth First")
        .click();
    h.run();
    h.get_by_label("Auto Document Number").click();
    h.run();
    h.get_by_label("Sheets Hierarchical Structure - Breadth First")
        .click();
    h.run();
    h.get_by_label("Update Sheet Count").click();
    h.run();
    {
        let w = h.state_mut().sheet_numbering.as_mut().unwrap();
        let got: Vec<(String, String, String)> = w
            .rows
            .iter()
            .map(|r| {
                (
                    r.sheet_number.clone(),
                    r.document_number.clone(),
                    r.sheet_total.clone(),
                )
            })
            .collect();
        // two top sheets (no sheet symbols) in project order
        assert_eq!(
            got,
            [
                ("1".into(), "1".into(), "2".into()),
                ("2".into(), "2".into(), "2".into())
            ]
        );
        // typed in place
        w.rows[1].document_number = "DOC-B".into();
    }
    h.get_by_label("2 sheets will change");
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().sheet_numbering.is_none());
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Number Schematic Sheets: 2 sheets changed (A.SchDoc, B.SchDoc)"
    );
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(B).unwrap();
        assert_eq!(ed.undo_label(), Some("Number Schematic Sheets"));
        assert_eq!(
            tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, "DocumentNumber").map(|x| x.1),
            Some("DOC-B".to_string())
        );
        // one step: undo takes all three parameters away
        assert!(ed.undo());
        assert_eq!(
            tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, "SheetNumber"),
            None
        );
        assert!(ed.redo());
    }
    assert_eq!(h.state_mut().save_all().len(), 2);
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(B)).unwrap();
    for (n, v) in [
        ("SheetNumber", "2"),
        ("DocumentNumber", "DOC-B"),
        ("SheetTotal", "2"),
    ] {
        assert_eq!(
            tr_io_refeda::schdoc::sheet_parameter(&back, n)
                .map(|x| x.1)
                .as_deref(),
            Some(v),
            "{n}"
        );
    }
    // the window again: the values come from the sheets; Automatic Sheet Numbering on → the project option
    menu(&mut h, "Number Schematic Sheets…");
    assert_eq!(
        h.state().sheet_numbering.as_ref().unwrap().rows[1].document_number,
        "DOC-B"
    );
    assert_eq!(h.state().sheet_numbering.as_ref().unwrap().pending(), 0);
    h.get_by_label("Automatic Sheet Numbering (Project Option)")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let text = std::fs::read_to_string(dir.join("Ann.PrjPcb")).unwrap();
    assert!(
        text.starts_with("[Design]\r\nVersion=1.0\r\nAutoSheetNumbering=1\r\n"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-108 (UX baseline): in the Sheet Numbering For Project window Enter inside a number cell only ends the edit;
/// Enter with no cell being edited = OK (the default button) – the sheets change and the window closes.
#[test]
fn sheet_numbering_enter_ends_a_cell_edit_else_it_is_ok() {
    let (mut h, dir) = harness("sheetnum_enter");
    menu(&mut h, "Number Schematic Sheets…");
    assert!(h.state().sheet_numbering.is_some());
    // type into the second sheet's Document Number cell and end the edit with Enter
    let id = egui::Id::new(("sheetnum_doc", 1usize));
    h.state_mut().sheet_numbering.as_mut().unwrap().rows[1].document_number = String::new();
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().sheet_numbering.is_some(),
        "Enter in a cell keeps the window open"
    );
    assert!(!h.ctx.memory(|m| m.has_focus(id)), "the edit ended");
    h.get_by_label("Auto Document Number").click();
    h.run();
    h.get_by_label("Sheets Hierarchical Structure - Depth First")
        .click();
    h.run();
    let pending = h.state().sheet_numbering.as_ref().unwrap().pending();
    assert!(pending > 0);
    // no cell has the keyboard now: Enter = OK
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().sheet_numbering.is_none(),
        "Enter = OK closes the window"
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Number Schematic Sheets: ")),
        "{:?}",
        h.state().messages
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-073 (P-schematic-0017): the annotation's change order validates against the sheets – a part edited after
/// the Annotate window read it fails Validate and is not executed; a disabled row is left out.
#[test]
fn annotate_change_order_validates_and_skips_disabled_rows() {
    let (mut h, _dir) = harness("eco073");
    menu(&mut h, "Annotate Schematics…");
    h.get_by_label("Across Then Down").click();
    h.run();
    h.get_by_label("Update Changes List").click();
    h.run();
    h.get_by_label("Accept Changes (Create ECO)").click();
    h.run();
    // the first R? is edited behind the window; the row of sheet B is disabled
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(A).unwrap();
        let d = ed.sheet.of_kind(SchKind::Designator).next().unwrap().id;
        ed.modify(d, "Edit", |o| o.text = "R9".into());
    }
    h.state_mut().annotate_eco.as_mut().unwrap().rows[4].enabled = false;
    h.run();
    h.get_by_label("Validate Changes").click();
    h.run();
    h.get_by_label("Validate Changes: 3 of 4 enabled changes can be executed");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(designators(&h, A), ["R9", "R3", "R1", "U1A", "U1B", "R?"]);
    assert_eq!(designators(&h, B), ["R?"], "disabled row not executed");
    let e = h.state().annotate_eco.as_ref().unwrap();
    assert!(matches!(e.rows[0].done, Some(Err(_))));
    assert_eq!(e.rows[4].done, None);
}

/// QUEUE Q-106 (D-106, RefEDA Item 6d): Tools › Annotation › Back Annotate Schematics… lists the WAS-IS / ECO files of
/// the project folder; a click on the WAS file opens the Annotate window with its changes proposed (old designator
/// case-insensitive, new verbatim; a record naming a locked designator, a missing part and an invalid line are counted,
/// the rest applied; every part with the old designator gets the new one). The ECO file is refused with the reason.
#[test]
fn back_annotate_from_a_was_file_proposes_the_changes() {
    let (mut h, dir) = harness("backannot");
    std::fs::write(
        dir.join("PCB1 22.11.2026 12-45-38.WAS"),
        "r1 R9\nR? R5\nU? U4\nQ1 Q2\nbad\n",
    )
    .unwrap();
    std::fs::write(dir.join("old.ECO"), "whatever\r\n").unwrap();
    menu(&mut h, "Back Annotate Schematics…");
    assert!(
        h.state().back_annotate.is_some(),
        "the Choose WAS-IS File window is open"
    );
    // the ECO file: refused, nothing proposed, the window stays with the reason
    h.get_by_label("ECO file old.ECO").click();
    h.run();
    assert!(h.state().annotate.is_none());
    let e = h
        .state()
        .back_annotate
        .as_ref()
        .unwrap()
        .error
        .clone()
        .unwrap();
    assert!(e.contains("ECO files are not read yet"), "{e}");
    h.get_by_label("WAS-IS file PCB1 22.11.2026 12-45-38.WAS")
        .click();
    h.run();
    assert!(h.state().back_annotate.is_none(), "the file window closes");
    let w = h
        .state()
        .annotate
        .clone()
        .expect("the Annotate window is open");
    let got: Vec<&str> = w.proposed.iter().map(|c| c.designator.as_str()).collect();
    // A: R?, R?, R1, U?, U?, R? locked; B: R? – the R? record names a locked part: not applied
    assert_eq!(got, ["R?", "R?", "R9", "U4", "U4", "R?", "R?"]);
    let info = w.info.clone().unwrap();
    assert!(
        info.starts_with(
            "Errors found during WAS-IS processing: 1 Invalid Records / 1 Attempts to change locked designators / 1 \
             Missing Parts."
        ),
        "{info}"
    );
    assert!(info.contains("3 change(s) proposed"), "{info}");
    let msgs = h.state().messages.join("\n");
    assert!(msgs.contains("line 5: invalid record"), "{msgs}");
    assert!(msgs.contains("line 4: no part Q1"), "{msgs}");
    assert!(
        msgs.contains("line 2: R? has a locked designator"),
        "{msgs}"
    );
    h.get_by_label("3 parts will change");
    h.get_by_label("Accept Changes (Create ECO)").click();
    h.run();
    h.get_by_label("Execute Changes").click();
    h.run();
    // both U? parts (two separate components, sub-part A each) become U4 – no collision check, as in RefEDA (varC)
    assert_eq!(designators(&h, A), ["R?", "R?", "R9", "U4A", "U4A", "R?"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-355: Number Schematic Sheets leaves a locked value alone and names it – also a parameter locked while the
/// window is open, and with Automatic Sheet Numbering on; the lock beside the cell unlocks it, OK writes number and
/// lock in one undo step.
#[test]
fn number_schematic_sheets_keeps_a_locked_value_until_it_is_unlocked() {
    let (mut h, dir) = harness("sheetnumlock");
    let add = |h: &mut Harness<'static, TracetiumApp>, doc: &str, name: &str, v: &str| {
        let ed = h.state_mut().project.as_mut().unwrap().editor(doc).unwrap();
        ed.change_and_add(
            vec![],
            vec![tr_io_refeda::schdoc::new::sheet_parameter(name, v)],
            "Add",
        );
        tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, name)
            .unwrap()
            .0
    };
    let lock = |h: &mut Harness<'static, TracetiumApp>, doc: &str, id| {
        let ed = h.state_mut().project.as_mut().unwrap().editor(doc).unwrap();
        tr_ui::place::set_parameter_locked(ed, id, true).unwrap();
    };
    let value = |h: &mut Harness<'static, TracetiumApp>, doc: &str, name: &str| {
        let ed = h.state_mut().project.as_mut().unwrap().editor(doc).unwrap();
        let (id, v) = tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, name).unwrap();
        (v, ed.sheet.get(id).unwrap().value_locked())
    };
    let number = add(&mut h, A, "SheetNumber", "SH-07");
    let total = add(&mut h, B, "SheetTotal", "9");
    lock(&mut h, A, number);
    menu(&mut h, "Number Schematic Sheets…");
    let w = h.state_mut().sheet_numbering.as_mut().unwrap();
    w.auto_sheet_number(tr_ui::sheetnum::NumScheme::DepthFirst);
    w.update_sheet_count();
    // locked behind the open window
    lock(&mut h, B, total);
    h.run();
    h.get_by_label("Locked, not changed: SheetNumber of A.SchDoc, SheetTotal of B.SchDoc");
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Number Schematic Sheets: 2 sheets changed (A.SchDoc, B.SchDoc); locked, not changed: SheetNumber of \
         A.SchDoc, SheetTotal of B.SchDoc"
    );
    assert_eq!(value(&mut h, A, "SheetNumber"), ("SH-07".into(), true));
    assert_eq!(value(&mut h, B, "SheetNumber"), ("2".into(), false));
    assert_eq!(value(&mut h, B, "SheetTotal"), ("9".into(), true));
    // the project option passes them by as well
    menu(&mut h, "Number Schematic Sheets…");
    h.get_by_label("Automatic Sheet Numbering (Project Option)")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(value(&mut h, A, "SheetNumber"), ("SH-07".into(), true));
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Number Schematic Sheets: nothing to change; locked, not changed: SheetNumber of A.SchDoc, SheetTotal of \
         B.SchDoc"
    );
    // unlocked in the window
    menu(&mut h, "Number Schematic Sheets…");
    h.get_by_label("Unlock SheetNumber of A.SchDoc").click();
    h.run();
    h.get_by_label("1 sheets will change");
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(value(&mut h, A, "SheetNumber"), ("1".into(), false));
    let ed = h.state_mut().project.as_mut().unwrap().editor(A).unwrap();
    assert!(ed.undo());
    assert_eq!(value(&mut h, A, "SheetNumber"), ("SH-07".into(), true));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-460: Undo behind the open Sheet Numbering window: the window shows the number the sheet has now. A number given by
/// Auto Sheet Number or typed stays, also one that was the sheet's before the undo.
#[test]
fn the_sheet_numbering_window_follows_an_undo_and_keeps_its_own_numbers() {
    let (mut h, dir) = harness("sheetnumundo");
    let edit = |h: &mut Harness<'static, TracetiumApp>, doc: &str, n: &str, d: &str| {
        let ed = h.state_mut().project.as_mut().unwrap().editor(doc).unwrap();
        let add = [("SheetNumber", n), ("DocumentNumber", d)]
            .map(|(name, v)| tr_io_refeda::schdoc::new::sheet_parameter(name, v));
        ed.change_and_add(vec![], add.to_vec(), "Add");
    };
    let undo = |h: &mut Harness<'static, TracetiumApp>, doc: &str| {
        assert!(h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .editor(doc)
            .unwrap()
            .undo());
        h.run();
    };
    let shown = |h: &Harness<'static, TracetiumApp>| -> Vec<(String, String)> {
        let w = h.state().sheet_numbering.as_ref().unwrap();
        let row =
            |r: &tr_ui::sheetnum::SheetNumRow| (r.sheet_number.clone(), r.document_number.clone());
        w.rows.iter().map(row).collect()
    };
    let is = |n: &str, d: &str| (n.to_string(), d.to_string());
    edit(&mut h, A, "1", "OLD-A");
    edit(&mut h, B, "7", "OLD-B");
    menu(&mut h, "Number Schematic Sheets…");
    assert_eq!(shown(&h), [is("1", "OLD-A"), is("7", "OLD-B")]);
    // only read: gone with the undo
    undo(&mut h, B);
    assert_eq!(shown(&h), [is("1", "OLD-A"), is("", "")]);
    h.get_by_label("0 sheets will change");
    // the same number as the sheet's, and one typed
    let w = h.state_mut().sheet_numbering.as_mut().unwrap();
    w.auto_sheet_number(tr_ui::sheetnum::NumScheme::DepthFirst);
    w.rows[1].document_number = "NEW-B".into();
    h.run();
    h.get_by_label("1 sheets will change");
    undo(&mut h, A);
    assert_eq!(shown(&h), [is("1", ""), is("2", "NEW-B")]);
    h.get_by_label("2 sheets will change");
    h.get_by_label("OK").click();
    h.run();
    for (doc, n) in [(A, "1"), (B, "2")] {
        let ed = h.state_mut().project.as_mut().unwrap().editor(doc).unwrap();
        let v = tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, "SheetNumber");
        assert_eq!(v.unwrap().1, n, "{doc}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
