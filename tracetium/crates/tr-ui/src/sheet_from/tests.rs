use super::*;
use crate::TracetiumApp;
use std::path::{Path, PathBuf};

const TOP: &str = "Top.SchDoc";
const CHILD: &str = "Child.SchDoc";

/// The sample project: Top.SchDoc with the symbol of Child.SchDoc, which holds the port SIG.
fn sample(name: &str) -> (PathBuf, TracetiumApp) {
    let dir = std::env::temp_dir().join(format!("tr-ui-sheet-from-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (dir, open(&prj))
}

fn open(prj: &Path) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app
}

fn editor<'a>(app: &'a mut TracetiumApp, doc: &str) -> &'a mut tr_edit::SheetEditor {
    let p = app.project.as_mut().unwrap();
    p.load(doc).unwrap();
    p.editor(doc).unwrap()
}

/// A second child sheet outside the hierarchy with ports of every type, two names twice and a harness port.
fn add_parts(app: &mut TracetiumApp) -> String {
    let doc = app.add_new_document(NewDocKind::Schematic).unwrap();
    let ports = [
        ("CLK", 2, 5000.0),
        ("DATA", 3, 4500.0),
        ("READY", 1, 4000.0),
        ("CLK", 2, 3500.0),
        ("ANY", 0, 3000.0),
        ("DATA", 1, 2500.0),
        ("BUS", 0, 2000.0),
    ];
    let ed = editor(app, &doc);
    for (name, io, y) in ports {
        let mut o = new::port_typed(Point::mil(3000.0, y), name, io, None);
        if name == "BUS" {
            o.props.set("HarnessType", "SPI");
        }
        ed.add(o, "test");
    }
    doc
}

/// Place the symbol of `child` on `parent` with the upper left corner at `at`; returns it.
fn place(app: &mut TracetiumApp, parent: &str, child: &str, at: Point) -> SchId {
    app.start_symbol_from_sheet(parent, child).unwrap();
    let Some(crate::Tool::SymbolFromSheet(t)) = app.tool.take() else {
        panic!("no symbol on the pointer");
    };
    let ed = editor(app, parent);
    t.place(parent, ed, at).unwrap();
    assert_eq!(ed.undo_label(), Some(SYMBOL_FROM_SHEET));
    let found = ed
        .sheet
        .of_kind(SchKind::SheetSymbol)
        .find(|s| s.location == at);
    found.unwrap().id
}

fn set_file(app: &mut TracetiumApp, doc: &str, symbol: SchId, name: &str) {
    let ed = editor(app, doc);
    let mut text = ed
        .sheet
        .children(symbol)
        .find(|o| o.kind == SchKind::SheetFileName)
        .unwrap()
        .clone();
    text.text = name.into();
    ed.change_and_add(vec![text], Vec::new(), "test");
}

fn keys(k: &[Key]) -> Vec<(String, u8)> {
    k.iter().map(|k| (k.name.clone(), k.io_type)).collect()
}

fn errors(app: &mut TracetiumApp) -> Vec<String> {
    app.validate();
    let mut e: Vec<String> = app
        .messages
        .iter()
        .filter(|m| m.starts_with("[Error]"))
        .cloned()
        .collect();
    e.sort();
    e
}

#[test]
fn sheet_to_symbol_to_sheet_gives_the_same_ports_after_saving() {
    let (dir, mut app) = sample("round");
    let parts = add_parts(&mut app);
    let before = errors(&mut app);
    let at = Point::mil(5000.0, 6000.0);
    let symbol = place(&mut app, TOP, &parts, at);
    // names once, outputs on the right edge, each edge in the order of the sheet
    let top = &editor(&mut app, TOP).sheet;
    let entries: Vec<_> = top
        .children(symbol)
        .filter(|o| o.kind == SchKind::SheetEntry)
        .map(|o| (o.name.clone(), o.style, o.radius, o.location))
        .collect();
    let e = |n: &str, side, mils| (n.to_string(), side, mil(mils), Point::ORIGIN);
    assert_eq!(
        entries,
        [
            e("CLK", 0, 100.0),
            e("DATA", 0, 200.0),
            e("READY", 1, 100.0),
            e("ANY", 0, 300.0)
        ],
        "an entry has an edge and a distance, no place of its own"
    );
    let s = top.get(symbol).unwrap();
    assert_eq!(s.location, at);
    assert!(at.y - s.corner.unwrap().y >= mil(400.0));
    // the two sheets are synchronized but for the harness port and the second type of DATA
    let all = app.entry_sync_symbols(None, &Default::default());
    let sync = all.iter().find(|s| s.symbol == symbol).unwrap();
    assert_eq!(sync.child.as_deref(), Ok(parts.as_str()));
    assert!(sync.found.entries.is_empty());
    // back: another file name, a new sheet
    set_file(&mut app, TOP, symbol, "Again.SchDoc");
    let again = app.create_sheet_from_symbol(TOP, symbol).unwrap();
    assert_eq!(again, "Again.SchDoc");
    assert!(!dir.join("Again.SchDoc").exists(), "not saved by itself");
    let want = [("CLK", 2), ("DATA", 3), ("ANY", 0), ("READY", 1)];
    let want: Vec<(String, u8)> = want.iter().map(|(n, t)| (n.to_string(), *t)).collect();
    let ports = Connections::of_sheet(&editor(&mut app, &again).sheet);
    assert_eq!(keys(&ports.keys), want);
    // at the lower left, one below the other
    let mut lowest = i64::MAX;
    for o in editor(&mut app, &again).sheet.of_kind(SchKind::Port) {
        assert_eq!(o.location.x, MARGIN);
        lowest = lowest.min(o.location.y);
    }
    assert_eq!(lowest, MARGIN);
    assert_eq!(errors(&mut app), before, "Validate finds nothing new");
    // Save All asks for the name of each new sheet
    while !app.dirty_documents().is_empty() {
        app.save_all();
        if app.save_as.is_some() {
            app.confirm_save_as().unwrap();
        }
    }
    let mut app = open(&dir.join("Demo.PrjPcb"));
    let ports = Connections::of_sheet(&editor(&mut app, "Again.SchDoc").sheet);
    assert_eq!(keys(&ports.keys), want);
    let all = app.entry_sync_symbols(None, &Default::default());
    let sync = all
        .iter()
        .find(|s| s.child.as_deref() == Ok("Again.SchDoc"))
        .unwrap();
    assert!(sync.synchronized(), "{:?}", sync.found);
    assert_eq!(sync.found.links.len(), 4);
}

#[test]
fn harness_ports_are_left_out_and_counted_and_the_first_type_counts() {
    let (_dir, mut app) = sample("harness");
    let parts = add_parts(&mut app);
    app.start_symbol_from_sheet(TOP, &parts).unwrap();
    let Some(crate::Tool::SymbolFromSheet(t)) = app.tool.take() else {
        panic!("no symbol on the pointer");
    };
    let line = t.place(TOP, editor(&mut app, TOP), Point::mil(5000.0, 6000.0));
    assert_eq!(
        line.unwrap(),
        "Create Sheet Symbol From Sheet: U_Sheet1 for Sheet1.SchDoc placed with 4 sheet entries; \
         left out harness ports: 1; I/O type of the first one taken for DATA"
    );
    // on another sheet the symbol is refused
    let e = t.place(CHILD, editor(&mut app, CHILD), Point::ORIGIN);
    assert!(e.unwrap_err().contains("was made for Top.SchDoc"));
    // the entries the other way round
    let top = editor(&mut app, TOP);
    let symbol = top.sheet.of_kind(SchKind::SheetSymbol).last().unwrap().id;
    let mut o = new::sheet_entry(symbol, 0, mil(100.0), "SPI", 0);
    o.props.set("HarnessType", "SPI");
    top.add(o, "test");
    set_file(&mut app, TOP, symbol, "New.SchDoc");
    app.create_sheet_from_symbol(TOP, symbol).unwrap();
    let said = app.messages.last().unwrap();
    assert!(
        said.contains("4 ports; left out harness entries: 1"),
        "{said}"
    );
}

#[test]
fn each_command_is_one_undo_step() {
    let (_dir, mut app) = sample("undo");
    let parts = add_parts(&mut app);
    let count = |app: &mut TracetiumApp, d: &str| editor(app, d).sheet.live().count();
    let n = count(&mut app, TOP);
    let symbol = place(&mut app, TOP, &parts, Point::mil(5000.0, 6000.0));
    assert_eq!(count(&mut app, TOP), n + 7);
    editor(&mut app, TOP).undo();
    assert_eq!(count(&mut app, TOP), n);
    editor(&mut app, TOP).redo();
    set_file(&mut app, TOP, symbol, "New.SchDoc");
    let new = app.create_sheet_from_symbol(TOP, symbol).unwrap();
    let ed = editor(&mut app, &new);
    assert_eq!(ed.undo_label(), Some(SHEET_FROM_SYMBOL));
    ed.undo();
    assert_eq!(ed.sheet.of_kind(SchKind::Port).count(), 0);
    assert_eq!(ed.undo_label(), None);
}

#[test]
fn a_second_symbol_gets_its_own_designator() {
    let (_dir, mut app) = sample("names");
    let parts = add_parts(&mut app);
    for (n, want) in ["U_Sheet1", "U_Sheet1_2", "U_Sheet1_3"].iter().enumerate() {
        let at = Point::mil(5000.0, 6000.0 - 1000.0 * n as f64);
        let symbol = place(&mut app, TOP, &parts, at);
        let top = &editor(&mut app, TOP).sheet;
        let name = top
            .children(symbol)
            .find(|o| o.kind == SchKind::SheetName)
            .unwrap();
        assert_eq!(name.text, *want);
    }
}

#[test]
fn an_existing_file_or_document_is_never_replaced() {
    let (dir, mut app) = sample("existing");
    let symbol = |app: &mut TracetiumApp| {
        let top = &editor(app, TOP).sheet;
        let id = top.of_kind(SchKind::SheetSymbol).next().unwrap().id;
        id
    };
    let symbol = symbol(&mut app);
    let docs = app.schematic_docs();
    let e = app.create_sheet_from_symbol(TOP, symbol).unwrap_err();
    assert!(e.contains("Child.SchDoc is in the project already"), "{e}");
    std::fs::write(dir.join("Taken.SchDoc"), b"mine").unwrap();
    for (name, why) in [
        ("Taken.SchDoc", "exists already and is not replaced"),
        ("", "names no file"),
        ("Taken", "is not the name of one schematic sheet"),
        ("A.SchDoc;B.SchDoc", "cannot contain ;"),
        ("A?.SchDoc", "cannot contain ?"),
        (" .SchDoc", "not a usable file name"),
        ("..SchDoc", "not a usable file name"),
    ] {
        set_file(&mut app, TOP, symbol, name);
        let e = app.create_sheet_from_symbol(TOP, symbol).unwrap_err();
        assert!(e.contains(why), "{name}: {e}");
    }
    assert_eq!(app.schematic_docs(), docs);
    assert_eq!(std::fs::read(dir.join("Taken.SchDoc")).unwrap(), b"mine");
    // a file that turns up before the first save stays too
    set_file(&mut app, TOP, symbol, "Late.SchDoc");
    app.create_sheet_from_symbol(TOP, symbol).unwrap();
    std::fs::write(dir.join("Late.SchDoc"), b"mine").unwrap();
    let p = app.project.as_mut().unwrap();
    let e = p.save_new("Late.SchDoc").unwrap_err();
    assert!(e.contains("never overwritten"), "{e}");
    assert_eq!(std::fs::read(dir.join("Late.SchDoc")).unwrap(), b"mine");
}

#[test]
fn a_sheet_is_not_put_into_itself() {
    let (_dir, mut app) = sample("loop");
    let why = app.start_symbol_from_sheet(TOP, TOP).unwrap_err();
    assert!(why.contains("The sheet the symbol goes to"), "{why}");
    let why = app.start_symbol_from_sheet(CHILD, TOP).unwrap_err();
    assert!(why.contains("would contain each other"), "{why}");
    assert!(app.tool.is_none());
}

#[test]
fn many_ports_go_on_in_a_second_column_and_too_many_are_refused() {
    let (_dir, mut app) = sample("many");
    let sheet = add_parts(&mut app);
    let sheet = &editor(&mut app, &sheet).sheet;
    let keys = |n: usize| -> Vec<Key> {
        let key = |i| Key {
            name: format!("P{i}"),
            ..Default::default()
        };
        (0..n).map(key).collect()
    };
    let ports = ports_at_lower_left(sheet, &keys(60)).unwrap();
    let inside = |p: Point| {
        let (w, h) = (sheet.width - MARGIN, sheet.height - MARGIN);
        (MARGIN..=w).contains(&p.x) && (MARGIN..=h).contains(&p.y)
    };
    assert!(ports.iter().all(|o| inside(o.location)));
    let places: std::collections::BTreeSet<_> =
        ports.iter().map(|o| (o.location.x, o.location.y)).collect();
    assert_eq!(places.len(), 60);
    let e = ports_at_lower_left(sheet, &keys(5000)).unwrap_err();
    assert!(e.contains("no room for 5000 ports"), "{e}");
}

#[test]
fn a_kicad_sheet_is_refused_with_the_reason() {
    let dir = std::env::temp_dir().join(format!("tr-ui-sheet-from-kicad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in std::fs::read_dir(demo).unwrap() {
        let f = f.unwrap();
        std::fs::copy(f.path(), dir.join(f.file_name())).unwrap();
    }
    let prj = dir.join("demo.kicad_pro");
    std::fs::write(&prj, "{}").unwrap();
    let mut app = open(&prj);
    let doc = app.schematic_docs()[0].clone();
    app.active_doc = Some(doc.clone());
    assert_eq!(app.sheet_from_refusal().as_deref(), Some(NOT_IN_KICAD));
    let symbol = editor(&mut app, &doc)
        .sheet
        .of_kind(SchKind::SheetSymbol)
        .next()
        .unwrap()
        .id;
    let e = app.create_sheet_from_symbol(&doc, symbol).unwrap_err();
    assert_eq!(e, NOT_IN_KICAD);
}
