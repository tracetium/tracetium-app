//! Properties › Document Options › Page Options (Q-347, Q-306): the sheet follows at once, one undo step per change,
//! saved and read back; a value the page cannot have is refused with a Messages line; `.kicad_sch` is read-only here.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_io_refeda::sheetpage::{sheet_page, BlockStyle, SheetPage};
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-sheetpage-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1400.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn ed<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::SheetEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.sheets.get_mut(DOC).unwrap().as_mut().unwrap()
}

fn page(h: &mut Harness<'static, TracetiumApp>) -> SheetPage {
    sheet_page(&ed(h).sheet).unwrap()
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

/// Open the drop-down that shows `now` and pick `item`.
fn pick(h: &mut Harness<'static, TracetiumApp>, now: &str, item: &str) {
    h.get_by_value(now).click();
    h.run();
    click(h, item);
}

/// The text field that shows `value` (its text is a node of its own with the same value).
fn field<'a>(h: &'a Harness<'static, TracetiumApp>, value: &'a str) -> egui_kittest::Node<'a> {
    let by = egui_kittest::kittest::By::new();
    h.get(by.role(egui::accesskit::Role::TextInput).value(value))
}

/// Type `text` into the Properties field that shows `now`.
fn type_into(h: &mut Harness<'static, TracetiumApp>, now: &str, text: &str) {
    field(h, now).click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    field(h, now).type_text(text);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

#[test]
fn sheet_size_and_switches_change_the_sheet_one_undo_step_each() {
    let mut h = harness();
    assert_eq!(page(&mut h).style, Some(0));
    pick(&mut h, "A4", "A2");
    let e = ed(&mut h);
    assert_eq!(e.undo_label(), Some("Change Sheet Size"));
    assert_eq!(
        (e.sheet.width, e.sheet.height),
        (mil(22300.0), mil(15700.0))
    );
    assert_eq!(e.sheet.reference_zones(), Some((8, 4, mil(300.0))));
    click(&mut h, "Reference Zones");
    assert_eq!(ed(&mut h).sheet.reference_zones(), None);
    click(&mut h, "Sheet Border");
    assert!(!ed(&mut h).sheet.border);
    click(&mut h, "Show Title Block");
    assert!(page(&mut h).title_block);
    pick(&mut h, "Standard", "ANSI");
    assert_eq!(page(&mut h).block_style, BlockStyle::Ansi);

    let path = std::env::temp_dir().join(format!("tr-ui-sheetpage-{}.SchDoc", std::process::id()));
    tr_io_refeda::schdoc::write_schdoc(&ed(&mut h).sheet, None, &path).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(sheet_page(&back), Some(page(&mut h)), "read back");

    for _ in 0..5 {
        assert!(ed(&mut h).undo());
    }
    let e = ed(&mut h);
    assert!(!e.undo(), "five changes, five steps");
    assert_eq!((e.sheet.width, e.sheet.height), (mil(11500.0), mil(7600.0)));
    assert_eq!(e.sheet.reference_zones(), Some((4, 4, mil(200.0))));
    assert!(ed(&mut h).redo());
    assert_eq!(ed(&mut h).sheet.width, mil(22300.0), "redo");
}

#[test]
fn a_custom_page_starts_as_the_sheet_is_and_refuses_impossible_values() {
    let mut h = harness();
    pick(&mut h, "A4", "Custom");
    let p = page(&mut h);
    assert_eq!(p.style, None);
    assert_eq!((p.page.width, p.page.height), (mil(11500.0), mil(7600.0)));
    assert_eq!((p.page.x_zones, p.page.y_zones), (4, 4));
    type_into(&mut h, "11500mil", "13000");
    type_into(&mut h, "7600mil", "9in");
    type_into(&mut h, "200mil", "250mil");
    let p = page(&mut h).page;
    assert_eq!((p.width, p.height), (mil(13000.0), mil(9000.0)));
    assert_eq!(p.margin, mil(250.0));
    assert_eq!(ed(&mut h).sheet.width, mil(13000.0));

    type_into(&mut h, "250mil", "5000mil");
    assert_eq!(page(&mut h).page, p, "refused: nothing changed");
    let line = h.state().messages.iter().any(|l| {
        l.contains("Margin of Document Options") && l.contains("less than half of the width")
    });
    assert!(line, "{:?}", h.state().messages);
}

#[test]
fn a_kicad_sheet_shows_its_size_and_no_page_controls() {
    let mut h = harness();
    ed(&mut h).sheet.header.remove("HEADER");
    h.run();
    h.get_by_label("11500mil × 7600mil");
    h.get_by_label("The page of a .kicad_sch sheet cannot be changed here.");
    assert!(h.query_by_label("Sheet Border").is_none());
}

/// A damaged file with a custom page of size 0: the refusal names the way out, and that way works.
#[test]
fn a_zero_sized_custom_page_can_be_mended() {
    let mut h = harness();
    ed(&mut h).modify(tr_model::sch::SchId(0), "Damage", |o| {
        for (key, value) in [("UseCustomSheet", "T"), ("CustomX", "0"), ("CustomY", "0")] {
            o.props.set(key, value);
        }
    });
    let e = ed(&mut h);
    assert_eq!((e.sheet.width, e.sheet.height), (0, 0));
    h.run();
    pick(&mut h, "Custom", "A4");
    pick(&mut h, "A4", "Custom");
    let p = page(&mut h);
    assert_eq!((p.style, p.page.width), (None, mil(11500.0)));
    type_into(&mut h, "11500mil", "0");
    let line = |l: &String| l.contains("Sheet Size A4, then Custom");
    assert!(h.state().messages.iter().any(line));
}
