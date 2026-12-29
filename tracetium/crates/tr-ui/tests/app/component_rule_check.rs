//! QUEUE Q-508 – Reports › Component Rule Check: a clean library reports nothing, what is wrong in the editor is
//! listed, a click opens the component and selects the objects, a check can be switched off, the list goes to a CSV
//! file, and nothing is changed by any of it.
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_check::library::{LibCheck, Limits};
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_ui::component_rule_check::Row;
use tr_ui::TracetiumApp;

const SYMBOLS: &str = "Sample.SchLib";
const FOOTPRINTS: &str = "Sample.PcbLib";
const RES: &str = "Sample.SchLib|RES";
const R0603: &str = "Sample.PcbLib|R0603";
const MENU: &str = "Component Rule Check…";

fn window(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-libcheck-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

fn check(h: &mut Harness<'static, TracetiumApp>) {
    click(h, "Reports");
    click(h, MENU);
}

fn rows(h: &Harness<'static, TracetiumApp>) -> Vec<Row> {
    let w = &h.state().component_rule_check;
    w.result.as_ref().unwrap().rows.clone()
}

fn checks(h: &Harness<'static, TracetiumApp>) -> Vec<LibCheck> {
    rows(h).iter().map(|r| r.finding.check).collect()
}

#[test]
fn clean_libraries_report_nothing() {
    for (doc, tag, said) in [
        (SYMBOLS, "cleansym", "1 symbol in Sample.SchLib, 0 findings"),
        ("Dual.SchLib", "cleandual", ""),
    ] {
        let mut h = window(tag, doc);
        check(&mut h);
        let result = h.state().component_rule_check.result.clone().unwrap();
        if said.is_empty() {
            // the two-part gate of the sample names no footprint, that is all
            assert_eq!(checks(&h), [LibCheck::NoFootprint]);
        } else {
            assert_eq!((result.rows, result.notes), (vec![], vec![]));
            h.get_by_label("Nothing found.");
            let line = format!("Component Rule Check: {said}");
            assert_eq!(h.state().messages.last(), Some(&line));
        }
    }
}

#[test]
fn an_unsaved_mistake_in_a_symbol_is_found_and_shown() {
    let mut h = window("symbol", RES);
    let p = h.state_mut().project.as_mut().unwrap();
    let file = p.resolve(SYMBOLS);
    let on_disk = std::fs::read(&file).unwrap();
    let ed = p.sheets.get_mut(RES).unwrap().as_mut().unwrap();
    let mut pins = (ed.sheet.objects.iter_mut()).filter(|o| o.kind == SchKind::Pin);
    let pin = pins.nth(1).unwrap();
    pin.text = "3".into();
    pin.location.y += mil(50.0);
    let pin = pin.id;
    let before = ed.sheet.clone();
    check(&mut h);
    assert_eq!(
        checks(&h),
        [
            LibCheck::MissingPins,
            LibCheck::PinOffGrid,
            LibCheck::PinWithoutPad,
            LibCheck::PadWithoutPin
        ]
    );
    // the click goes to the pin, from another document in front
    h.state_mut().open_document("Top.SchDoc");
    h.run();
    click(&mut h, "pin 3 has no pad in R0603");
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(h.state().active_doc.as_deref(), Some(RES));
    assert_eq!(p.selection[RES], [pin]);
    // nothing is repaired
    assert_eq!(p.sheets[RES].as_ref().unwrap().sheet, before);
    assert_eq!(std::fs::read(&file).unwrap(), on_disk);
    // the pad that has no pin is shown where it is, in the footprint the symbol names
    click(&mut h, "pad 2 of R0603 has no pin");
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(h.state().active_doc.as_deref(), Some(R0603));
    let board = &p.boards[R0603].as_ref().unwrap().ed.board;
    let named_2 = board.pads().iter().filter(|p| p.name == "2");
    let named_2: Vec<u64> = named_2.map(|p| p.id.0).collect();
    let selected: Vec<u64> = p.board_selection[R0603].iter().map(|o| o.0).collect();
    assert_eq!((selected.len(), selected), (1, named_2));

    // two checks off: their findings leave the list and the file, and stay off for the next run
    for name in ["Missing pins", "Pin without a pad"] {
        h.get_by_role_and_label(Role::CheckBox, name).click();
        h.run();
    }
    h.get_by_label("2 more switched off");
    assert!(h.query_by_label("pin 3 has no pad in R0603").is_none());
    click(&mut h, "Check Again");
    assert!(h.query_by_label("no pin 2").is_none());
    click(&mut h, "Export CSV");
    let csv = file.with_file_name("Project Outputs for Demo");
    let csv = csv.join("Component Rule Check - Sample.SchLib.csv");
    h.get_by_label(&format!("Written to {}", csv.display()));
    let lines = std::fs::read_to_string(csv).unwrap();
    let lines: Vec<&str> = lines.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "Component,Check,Finding");
    assert!(lines[1].starts_with("RES,Pin off grid,\"pin 3 connects at "));
    assert_eq!(lines[2], "RES,Pad without a pin,pad 2 of R0603 has no pin");
    // the grid of the window decides
    h.state_mut().component_rule_check.limits = Limits {
        pin_grid: mil(50.0),
        ..Limits::default()
    };
    click(&mut h, "Check Again");
    assert!(!checks(&h).contains(&LibCheck::PinOffGrid));
}

#[test]
fn a_mistake_in_a_footprint_is_found_and_shown() {
    let mut h = window("footprint", FOOTPRINTS);
    check(&mut h);
    // the chip of the sample library has no 3D body
    assert_eq!(checks(&h), [LibCheck::NoBody]);
    let p = h.state_mut().project.as_mut().unwrap();
    p.load_board(R0603).as_ref().unwrap();
    let ed = p.board_editor(R0603).unwrap();
    let pads: Vec<_> = ed.board.pads().iter().map(|p| p.id).collect();
    let mut b = tr_model::BoardBuilder::from_board(ed.board.clone());
    b.pad_mut(pads[1]).unwrap().name = "1".into();
    ed.board = b.build();
    click(&mut h, "Check Again");
    assert_eq!(checks(&h), [LibCheck::DuplicatePads, LibCheck::NoBody]);
    click(&mut h, "2 pads have the name 1");
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(h.state().active_doc.as_deref(), Some(R0603));
    let selected: Vec<u64> = p.board_selection[R0603].iter().map(|o| o.0).collect();
    assert_eq!(selected, pads.iter().map(|p| p.0).collect::<Vec<_>>());
    // a finding about the whole component only opens it
    h.state_mut().open_document("Top.SchDoc");
    h.run();
    click(&mut h, "the footprint has no 3D body");
    assert_eq!(h.state().active_doc.as_deref(), Some(R0603));
}

#[test]
fn an_integrated_library_shows_the_side_of_the_finding() {
    let mut h = window("integrated", "Sample.IntLib");
    check(&mut h);
    let rows = rows(&h);
    let side = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().intlib_symbols["Sample.IntLib"]
    };
    let at = rows.iter().position(|r| !r.symbol).unwrap();
    h.state_mut().component_rule_check_show(at);
    h.run();
    assert!(!side(&h));
    // a symbol finding: the symbols come to the front
    let w = &mut h.state_mut().component_rule_check;
    let r = w.result.as_mut().unwrap();
    r.rows[at].symbol = true;
    r.rows[at].component = "RES".into();
    h.state_mut().component_rule_check_show(at);
    h.run();
    assert!(side(&h));
    assert_eq!(h.state().active_doc.as_deref(), Some("Sample.IntLib"));
}

#[test]
fn a_footprint_the_project_does_not_have_is_named() {
    let mut h = window("absent", RES);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(RES).unwrap().as_mut().unwrap();
    let mut models = (ed.sheet.objects.iter_mut()).filter(|o| o.kind == SchKind::Implementation);
    models.next().unwrap().props.set("ModelName", "R9999");
    check(&mut h);
    assert_eq!(checks(&h), []);
    let note = "pins not compared with pads, the project has no library with R9999";
    h.get_by_label(note);
    let line = h.state().messages.last().unwrap();
    assert!(line.ends_with(note), "{line}");
}

#[test]
fn the_command_says_why_it_is_not_possible_and_the_window_goes_with_the_project() {
    let mut h = window("why", "Top.SchDoc");
    h.state_mut().component_rule_check_open();
    assert!(h.state().component_rule_check.result.is_none());
    let said = "Component Rule Check: Open a schematic or footprint library first";
    assert_eq!(h.state().messages.last().map(String::as_str), Some(said));
    h.state_mut().open_document(FOOTPRINTS);
    h.run();
    check(&mut h);
    assert!(h.state().component_rule_check.result.is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().component_rule_check.result.is_none());
}

#[test]
fn escape_closes_the_window_after_a_jump() {
    // the board opened by the click shows its beta notice, which must not take the front from the window
    let mut h = window("escape", FOOTPRINTS);
    check(&mut h);
    click(&mut h, "the footprint has no 3D body");
    let at = h
        .get_by_role_and_label(Role::CheckBox, "No 3D body")
        .rect()
        .center();
    h.hover_at(at);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(5);
    }
    h.get_by_label("1 more switched off");
    h.run_steps(5);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().component_rule_check.result.is_none());
}

#[test]
fn libraries_of_one_file_name_keep_a_csv_file_each() {
    let mut h = window("twocsv", FOOTPRINTS);
    check(&mut h);
    let outputs = {
        let p = h.state().project.as_ref().unwrap();
        p.resolve(FOOTPRINTS)
            .with_file_name("Project Outputs for Demo")
    };
    // the report of two libraries called Parts.PcbLib, in two folders of the project
    let export = |h: &mut Harness<'static, TracetiumApp>, library: &str, component: &str| {
        let w = &mut h.state_mut().component_rule_check;
        let r = w.result.as_mut().unwrap();
        r.library = library.into();
        r.rows[0].component = component.into();
        h.state().component_rule_check_csv()
    };
    let first = export(&mut h, "passives/Parts.PcbLib", "R0603").unwrap();
    let second = export(&mut h, "connectors\\Parts.PcbLib", "HDR2").unwrap();
    let name = "Component Rule Check - Parts.PcbLib.csv";
    assert_eq!(first, outputs.join("passives").join(name));
    assert_eq!(second, outputs.join("connectors").join(name));
    let line = |p: &std::path::Path| {
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .nth(1)
            .map(String::from)
    };
    assert_eq!(
        line(&first).as_deref(),
        Some("R0603,No 3D body,the footprint has no 3D body")
    );
    assert_eq!(
        line(&second).as_deref(),
        Some("HDR2,No 3D body,the footprint has no 3D body")
    );
    // the same library again: the same file, the same bytes
    let bytes = std::fs::read(&first).unwrap();
    assert_eq!(
        export(&mut h, "passives/Parts.PcbLib", "R0603").unwrap(),
        first
    );
    assert_eq!(std::fs::read(&first).unwrap(), bytes);
    // a library in the project folder keeps the place it had
    let root = export(&mut h, FOOTPRINTS, "R0603").unwrap();
    assert_eq!(
        root,
        outputs.join("Component Rule Check - Sample.PcbLib.csv")
    );

    // two libraries of the project that would still share a file: nothing is written over the other's report
    let kept = export(&mut h, "up/Parts.PcbLib", "R0603").unwrap();
    std::fs::write(&kept, "kept").unwrap();
    let p = h.state_mut().project.as_mut().unwrap();
    let is_library = |d: &&tr_model::sch::ProjectDoc| d.path == FOOTPRINTS;
    let mut other = p.project.documents.iter().find(is_library).unwrap().clone();
    other.path = "..\\Parts.PcbLib".into();
    p.project.documents.push(other);
    let refused = export(&mut h, "up/Parts.PcbLib", "R0603").unwrap_err();
    assert!(
        refused.starts_with("Not written – the report of ..\\Parts.PcbLib has the same file"),
        "{refused}"
    );
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "kept");
}
