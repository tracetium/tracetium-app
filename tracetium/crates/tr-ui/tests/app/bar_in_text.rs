//! A "|" typed into a text of a sheet or a symbol: the file ends the text there, so what followed was gone after the
//! next opening. The field keeps the old text and says why; a `.kicad_sch` file holds a "|" and takes it.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchKind, SchObject};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const CHILD: &str = "Child.SchDoc";

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-bar-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn harness(prj: &Path, doc: &str) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn sample(tag: &str, doc: &str) -> H {
    let prj = tr_io_refeda::sample::write_sample_project(&dir(tag)).unwrap();
    harness(&prj, doc)
}

fn first(h: &H, doc: &str, kind: SchKind) -> SchObject {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().unwrap().sheet;
    sheet.of_kind(kind).next().unwrap().clone()
}

fn select(h: &mut H, doc: &str, o: &SchObject) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(doc.into(), vec![o.id]);
    h.run();
    h.run();
}

fn focused_types(h: &mut H, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("a focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

/// Replace the text of the Properties field showing `old`, then Enter.
fn retype(h: &mut H, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    focused_types(h, new);
}

fn refusals(h: &H, field: &str) -> usize {
    let start = format!("[Warning] {field} of ");
    let lines = h.state().messages.iter();
    lines
        .filter(|l| l.starts_with(&start) && l.contains("\"A|B\" refused – \"|\" cannot be stored"))
        .count()
}

#[test]
fn the_fields_of_a_sheet_refuse_a_bar() {
    let mut h = sample("sheet", CHILD);
    let port = first(&h, CHILD, SchKind::Port);
    select(&mut h, CHILD, &port);
    retype(&mut h, &port.name, "A|B");
    assert_eq!(refusals(&h, "Name"), 1);
    let part = first(&h, CHILD, SchKind::Component);
    select(&mut h, CHILD, &part);
    retype(&mut h, "R1", "A|B");
    retype(&mut h, "10k", "A|B");
    assert_eq!(
        (refusals(&h, "Designator"), refusals(&h, "Comment")),
        (1, 1)
    );
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(CHILD), "every old text stays");
}

#[test]
fn a_net_label_and_a_sheet_symbol_refuse_a_bar() {
    let top = "Top.SchDoc";
    let mut h = sample("top", top);
    let label = first(&h, top, SchKind::NetLabel);
    select(&mut h, top, &label);
    retype(&mut h, "SIG", "A|B");
    let symbol = first(&h, top, SchKind::SheetSymbol);
    select(&mut h, top, &symbol);
    retype(&mut h, "Child.SchDoc", "A|B");
    let lines = &h.state().messages;
    assert_eq!(
        (refusals(&h, "Text"), refusals(&h, "File Name")),
        (1, 1),
        "{lines:?}"
    );
    assert!(!h.state().project.as_ref().unwrap().is_dirty(top));
}

#[test]
fn typing_on_the_sheet_refuses_a_bar() {
    let mut h = sample("f2", CHILD);
    let port = first(&h, CHILD, SchKind::PowerPort);
    select(&mut h, CHILD, &port);
    let view = &h.state().project.as_ref().unwrap().views[CHILD];
    let at = view.to_screen(port.location);
    h.hover_at(at);
    h.run();
    h.key_press(egui::Key::F2);
    h.run();
    h.run();
    focused_types(&mut h, "A|B");
    assert_eq!(refusals(&h, "Text"), 1, "{:?}", h.state().messages);
    assert_eq!(first(&h, CHILD, SchKind::PowerPort).text, port.text);
}

#[test]
fn the_fields_of_a_symbol_refuse_a_bar() {
    let doc = "Sample.SchLib|RES";
    let mut h = sample("lib", doc);
    let pin = first(&h, doc, SchKind::Pin);
    select(&mut h, doc, &pin);
    retype(&mut h, &pin.text, "A|B");
    assert_eq!(refusals(&h, "Designator"), 1, "{:?}", h.state().messages);
    assert_eq!(first(&h, doc, SchKind::Pin).text, pin.text);
}

#[test]
fn a_kicad_sheet_keeps_a_bar() {
    let d = dir("kicad");
    std::fs::create_dir_all(&d).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::copy(src.join(f), d.join(f)).unwrap();
    }
    let prj = d.join("demo.kicad_pro");
    std::fs::write(&prj, "{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n").unwrap();
    let doc = "demo.kicad_sch";
    let mut h = harness(&prj, doc);
    let label = first(&h, doc, SchKind::NetLabel);
    select(&mut h, doc, &label);
    retype(&mut h, &label.text, "A|B");
    assert_eq!(first(&h, doc, SchKind::NetLabel).text, "A|B");
    assert_eq!(h.state_mut().save_all(), [doc]);
    let mut p = tr_ui::project::OpenProject::open(&prj).unwrap();
    let sheet = p.load(doc).unwrap();
    assert!(sheet.of_kind(SchKind::NetLabel).any(|o| o.text == "A|B"));
}
