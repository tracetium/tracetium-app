//! Q-509 Tools › Symbol Wizard…: a table of pins pasted into the window or read from a CSV file becomes a part of the
//! schematic library, which is then read again, edited, placed on a sheet and saved like any other part.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{PinElectrical, SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const LIB: &str = "Sample.SchLib";
const SHEET: &str = "Top.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-symwizard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(LIB);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

fn fill(h: &mut Harness<'static, TracetiumApp>, label: &str, text: &str) {
    h.get(
        by().label(label)
            .predicate(|n| matches!(n.role(), Role::TextInput | Role::MultilineTextInput)),
    )
    .focus();
    h.run();
    h.event(egui::Event::Paste(text.into()));
    h.run();
}

fn finish_is_on(h: &Harness<'static, TracetiumApp>) -> bool {
    !h.get_by_label("Finish").accesskit_node().is_disabled()
}

fn component(dir: &Path, name: &str) -> Vec<SchObject> {
    let lib = tr_io_refeda::schlib::read_schlib(&dir.join(LIB)).unwrap();
    let c = lib.into_iter().find(|c| c.name == name);
    c.unwrap_or_else(|| panic!("{name} in the library")).objects
}

fn pins(objects: &[SchObject]) -> Vec<&SchObject> {
    objects.iter().filter(|o| o.kind == SchKind::Pin).collect()
}

const TABLE: &str = "Pin table, paste it from a spreadsheet:";

/// 100 pins of two groups as copied from a spreadsheet.
fn hundred() -> String {
    let mut t = "Pin\tName\tType\tSide\tGroup\n".to_string();
    for n in 1..=100 {
        let (name, kind, group) = match n {
            7 => ("~{RESET}".to_string(), "Input", "Core"),
            1..=50 => (format!("P{n}"), "I/O", "Core"),
            _ => (format!("V{n}"), "Power", "Supply"),
        };
        t += &format!("{n}\t{name}\t{kind}\t\t{group}\n");
    }
    t
}

#[test]
fn a_hundred_pasted_pins_become_a_part_that_can_be_edited_and_placed() {
    let (mut h, dir) = harness("hundred");
    click(&mut h, "Symbol Wizard…");
    assert!(!finish_is_on(&h));
    fill(&mut h, TABLE, &hundred());
    h.get_by_label("100 pins, 1 part");
    click(&mut h, "One part per group");
    h.get_by_label("100 pins, 2 parts");
    assert!(!finish_is_on(&h), "no name yet");
    fill(&mut h, "Name:", "MCU100");
    assert!(finish_is_on(&h));
    click(&mut h, "Finish");
    assert!(h.state().symbol_wizard.is_none());
    let said = h.state().messages.last().unwrap().clone();
    assert!(said.starts_with("Added MCU100 to "), "{said}");
    assert!(said.ends_with("100 pins, 2 parts"), "{said}");

    // the file
    let objects = component(&dir, "MCU100");
    assert_eq!(objects[0].part_count, 3, "stored as parts + 1");
    let all = pins(&objects);
    assert_eq!(all.len(), 100);
    let reset = all.iter().find(|p| p.text == "7").unwrap();
    assert_eq!(reset.name, "R\\E\\S\\E\\T\\");
    assert_eq!(reset.electrical, Some(PinElectrical::Input));
    assert_eq!(reset.owner_part, 1);
    for part in [1, 2] {
        let of: Vec<_> = all.iter().filter(|p| p.owner_part == part).collect();
        assert_eq!(of.len(), 50);
        let mut ends: Vec<Point> = of.iter().map(|p| p.pin_end()).collect();
        assert!(ends
            .iter()
            .all(|e| e.x % mil(100.0) == 0 && e.y % mil(100.0) == 0));
        ends.sort_by_key(|e| (e.x, e.y));
        ends.dedup();
        assert_eq!(ends.len(), 50, "no two pins at one place");
        let bodies = objects
            .iter()
            .filter(|o| o.kind == SchKind::Rectangle && o.owner_part == part);
        assert_eq!(bodies.count(), 1);
    }

    // the part opens in the symbol editor, a change of it is saved
    let doc = format!("{LIB}|MCU100");
    h.state_mut().open_document(&doc);
    h.run();
    let ed = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .editor(&doc)
        .unwrap();
    let id = ed.sheet.objects.iter().find(|o| o.text == "8").unwrap().id;
    ed.modify(id, "Test", |o| o.name = "SDA".into());
    let p = h.state_mut().project.as_mut().unwrap();
    p.save_lib_component(&doc).unwrap();
    let objects = component(&dir, "MCU100");
    let all = pins(&objects);
    let name = |n: &str| all.iter().find(|p| p.text == n).unwrap().name.clone();
    assert_eq!(
        (name("8"), name("7")),
        ("SDA".into(), "R\\E\\S\\E\\T\\".into())
    );
    assert_eq!(all.len(), 100);

    // placed on a sheet, saved and read again: part A with its 50 pins connected where they are drawn
    h.state_mut().open_document(SHEET);
    h.run();
    h.state_mut().tool = Some(Tool::Part("MCU100".into(), objects.clone()));
    h.run();
    let view = h.state().project.as_ref().unwrap().views[SHEET];
    let pos = view.to_screen(Point::new(mil(6000.0), mil(6000.0)));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.state_mut().tool = None;
    h.state_mut().save_interactive(SHEET);
    let sheet = tr_io_refeda::schdoc::read_schdoc(&dir.join(SHEET)).unwrap();
    let part = sheet
        .of_kind(SchKind::Component)
        .find(|c| c.name == "MCU100")
        .expect("placed part in the saved sheet");
    assert_eq!((part.current_part, part.part_count), (1, 3));
    let placed: Vec<_> = sheet
        .children(part.id)
        .filter(|o| o.kind == SchKind::Pin && o.owner_part == 1)
        .collect();
    assert_eq!(placed.len(), 50);
    let origin = part.location;
    for p in placed {
        let lib = all.iter().find(|q| q.text == p.text).unwrap();
        assert_eq!(p.pin_end(), lib.pin_end() + origin, "pin {}", p.text);
        assert_eq!(p.name, lib.name);
    }
}

#[test]
fn rows_with_a_problem_are_named_and_keep_finish_off_until_they_are_repaired() {
    let (mut h, dir) = harness("rows");
    let before = std::fs::read(dir.join(LIB)).unwrap();
    click(&mut h, "Tools");
    // the panel of the library has a button of the same name further left
    h.query_all_by_label("Symbol Wizard…")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap()
        .click();
    h.run();
    fill(&mut h, "Name:", "BAD");
    fill(&mut h, TABLE, "1,A,analog\n2,B,in\n2,C,out\n4,D,\n");
    h.get_by_label("unknown type \"analog\"");
    h.get_by_label("number 2 is also on line 3");
    h.get_by_label("number 2 is also on line 2");
    h.get_by_label("no type");
    h.get_by_label("4 rows cannot be used, line 1: unknown type \"analog\"");
    assert!(!finish_is_on(&h));
    // the rows without a known type get the chosen one, the twice given number stays a problem
    h.get_by_label("2 rows without a known type:");
    click(&mut h, "Set Type");
    assert!(h.query_by_label("no type").is_none());
    h.get_by_label("2 rows cannot be used, line 3: number 2 is also on line 4");
    assert!(!finish_is_on(&h));
    let text = h.state().symbol_wizard.as_ref().unwrap().text.clone();
    assert!(
        text.contains("1\tA\tPassive\t") && text.contains("4\tD\tPassive\t"),
        "{text}"
    );
    // the number is typed into its row
    let cell = h
        .query_all(by().role(Role::TextInput))
        .rfind(|n| n.value().as_deref() == Some("2"))
        .unwrap();
    cell.focus();
    h.run();
    h.key_press(egui::Key::End);
    h.event(egui::Event::Text("3".into()));
    h.run();
    assert!(finish_is_on(&h));
    click(&mut h, "Cancel");
    assert!(h.state().symbol_wizard.is_none());
    assert_eq!(std::fs::read(dir.join(LIB)).unwrap(), before);
}

#[test]
fn a_csv_file_is_read_and_a_taken_name_writes_nothing() {
    let (mut h, dir) = harness("csv");
    let csv = dir.join("pins.csv");
    std::fs::write(
        &csv,
        "Name;Pin;Type;Part\nIN+;3;in;A\nIN-;2;in;A\nOUT;1;out;A\nV+;8;power;B\n",
    )
    .unwrap();
    click(&mut h, "Symbol Wizard…");
    fill(&mut h, "CSV file:", "missing.csv");
    click(&mut h, "Load CSV");
    h.get_by_label_contains("missing.csv: ");
    h.state_mut().symbol_wizard.as_mut().unwrap().csv = csv.display().to_string();
    h.run();
    click(&mut h, "Load CSV");
    assert!(h.query_by_label_contains("missing.csv: ").is_none());
    h.get_by_label("4 pins, 2 parts");
    let taken = tr_io_refeda::schlib::read_schlib(&dir.join(LIB)).unwrap()[0]
        .name
        .clone();
    let before = std::fs::read(dir.join(LIB)).unwrap();
    fill(&mut h, "Name:", &taken.to_lowercase());
    click(&mut h, "Finish");
    h.get_by_label_contains("already has a part");
    assert_eq!(std::fs::read(dir.join(LIB)).unwrap(), before);
    h.state_mut().symbol_wizard.as_mut().unwrap().name = "OPA".into();
    h.run();
    click(&mut h, "Finish");
    let objects = component(&dir, "OPA");
    let numbers: Vec<_> = pins(&objects)
        .iter()
        .map(|p| (p.text.clone(), p.owner_part))
        .collect();
    let want = [("3", 1), ("2", 1), ("1", 1), ("8", 2)];
    assert_eq!(numbers, want.map(|(n, k)| (n.to_string(), k)));
}

#[test]
fn the_menu_item_is_off_without_a_library_and_a_typed_table_is_asked_about() {
    let (mut h, _) = harness("menu");
    h.state_mut().open_symbol_wizard(LIB);
    let project = tr_ui::project_windows::Gone::Project;
    assert!(h.state().unapplied_windows(project).is_empty());
    h.state_mut().symbol_wizard.as_mut().unwrap().text = "1,A,in".into();
    assert_eq!(h.state().unapplied_windows(project), ["Symbol Wizard"]);
    h.state_mut().symbol_wizard = None;
    h.state_mut().open_document(SHEET);
    h.run();
    click(&mut h, "Tools");
    let item = h.query_all_by_label("Symbol Wizard…").last().unwrap();
    assert!(item.accesskit_node().is_disabled());
}

/// The text of the pin table as the window has it.
fn table_text(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().symbol_wizard.as_ref().unwrap().text.clone()
}

#[test]
fn a_table_with_lost_rows_cannot_be_rewritten_from_the_list() {
    let (mut h, _dir) = harness("quote");
    click(&mut h, "Symbol Wizard…");
    fill(&mut h, "Name:", "QUOTE");
    // the quote on line 2 takes in lines 3 and 4; in the second table it ends in the middle of line 3
    for (table, why) in [
        (
            "1,A,\n2,B,in,,\"Core\n3,C,in\n4,D,out",
            "a quote is never closed",
        ),
        (
            "1,A,\n2,B,in,,\"Core\n3,\"C\",in\n4,D,out",
            "text follows the closing quote",
        ),
    ] {
        h.state_mut().symbol_wizard.as_mut().unwrap().text = table.into();
        h.run();
        assert!(h.query_by_label_contains(why).is_some(), "{why}");
        assert!(h
            .query_by_label_contains("Correct the text of the table first")
            .is_some());
        assert!(h.get_by_label("Set Type").accesskit_node().is_disabled());
        click(&mut h, "Set Type");
        assert_eq!(table_text(&h), table);
        assert!(!finish_is_on(&h));
    }
    // more rows than the wizard takes
    let long: String = (1..=5003).map(|n| format!("{n},P{n},\n")).collect();
    h.state_mut().symbol_wizard.as_mut().unwrap().text = long.clone();
    h.run();
    click(&mut h, "Set Type");
    assert_eq!(table_text(&h), long);
    assert!(!finish_is_on(&h));
    // a table that is whole again can be changed
    h.state_mut().symbol_wizard.as_mut().unwrap().text =
        "1,A,\n2,B,in,,\"Core\"\n3,C,in\n4,D,out".into();
    h.run();
    click(&mut h, "Set Type");
    assert!(finish_is_on(&h));
    assert_eq!(table_text(&h).lines().count(), 5);
}
