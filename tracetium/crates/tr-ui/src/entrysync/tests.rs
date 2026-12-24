use super::*;
use crate::TracetiumApp;
use std::path::{Path, PathBuf};
use tr_model::units::{mil, Point};

const TOP: &str = "Top.SchDoc";
const CHILD: &str = "Child.SchDoc";

/// A fresh sample project: the symbol Child with the entries IN_POS (output) and LIN_TX (input), the child sheet
/// with the port SIG (bidirectional).
fn sample(name: &str) -> (PathBuf, TracetiumApp) {
    let dir = std::env::temp_dir().join(format!("tr-ui-entrysync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (dir, open(&prj))
}

fn open(prj: &Path) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app
}

fn only(app: &mut TracetiumApp) -> SymbolSync {
    let mut all = app.entry_sync_symbols(None, &BTreeSet::new());
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn names(rows: &[Row]) -> Vec<String> {
    let io = |r: &Row| format!("{} {}", r.key.name, r.key.io_name());
    rows.iter().map(io).collect()
}

fn links(s: &SymbolSync) -> Vec<String> {
    s.found.links.iter().map(|l| l.0.key.name.clone()).collect()
}

fn keys(rows: &[Row]) -> BTreeSet<Key> {
    rows.iter().map(|r| r.key.clone()).collect()
}

/// Run `command` on everything unmatched.
fn run(app: &mut TracetiumApp, command: Command) -> Result<String, String> {
    let s = only(app);
    app.entry_sync_run(&s, command, &keys(&s.found.entries), &keys(&s.found.ports))
}

fn editor<'a>(app: &'a mut TracetiumApp, doc: &str) -> &'a mut tr_edit::SheetEditor {
    let p = app.project.as_mut().unwrap();
    p.load(doc).unwrap();
    p.editor(doc).unwrap()
}

fn place(app: &mut TracetiumApp, doc: &str, o: SchObject) -> SchId {
    editor(app, doc).add(o, "test")
}

fn port(name: &str, io: u8) -> SchObject {
    tr_io_refeda::schdoc::new::port_typed(Point::mil(7000.0, 7000.0), name, io, None)
}

#[test]
fn what_has_no_partner_is_listed_on_its_side() {
    let (_dir, mut app) = sample("list");
    let s = only(&mut app);
    assert_eq!((s.name.as_str(), s.child.as_deref()), ("Child", Ok(CHILD)));
    assert_eq!(names(&s.found.entries), ["IN_POS Output", "LIN_TX Input"]);
    assert_eq!(names(&s.found.ports), ["SIG Bidirectional"]);
    assert!(s.found.links.is_empty() && !s.synchronized());
}

#[test]
fn a_different_type_keeps_a_pair_apart_and_is_named() {
    let (_dir, mut app) = sample("type");
    place(&mut app, CHILD, port("LIN_TX", 1));
    let s = only(&mut app);
    let row = s.found.entries.iter().find(|r| r.key.name == "LIN_TX");
    let note = row.unwrap().note.as_deref();
    assert_eq!(note, Some("the port of this name is Output"));
    let mut harness = port("IN_POS", 1);
    harness.props.set("HarnessType", "BUS_T");
    place(&mut app, CHILD, harness);
    let s = only(&mut app);
    let row = s.found.entries.iter().find(|r| r.key.name == "IN_POS");
    let note = row.unwrap().note.as_deref();
    assert_eq!(note, Some("the port of this name has harness type BUS_T"));
}

#[test]
fn adding_both_ways_synchronizes_the_symbol_and_survives_saving() {
    let (dir, mut app) = sample("add");
    let s = only(&mut app);
    let (entries, ports) = (keys(&s.found.entries), keys(&s.found.ports));
    let said = app.entry_sync_run(&s, Command::AddPorts, &entries, &ports);
    assert_eq!(said.unwrap(), "2 ports added to Child.SchDoc");
    let said = app.entry_sync_run(&s, Command::AddEntries, &entries, &ports);
    assert_eq!(said.unwrap(), "1 sheet entry added to Top.SchDoc");
    let s = only(&mut app);
    assert!(s.synchronized());
    assert_eq!(links(&s), ["IN_POS", "LIN_TX", "SIG"]);
    app.save_all();
    let mut again = open(&dir.join("Demo.PrjPcb"));
    let s = only(&mut again);
    assert!(s.synchronized(), "after saving: {:?}", s.found);
    // each command was one undo step
    editor(&mut app, TOP).undo();
    editor(&mut app, CHILD).undo();
    let s = only(&mut app);
    assert_eq!((s.found.entries.len(), s.found.ports.len()), (2, 1));
}

#[test]
fn new_ports_touch_nothing_on_the_child_sheet() {
    let (_dir, mut app) = sample("clear");
    // a long wire where the first port would go
    let wire = [Point::mil(300.0, 7000.0), Point::mil(3000.0, 7000.0)];
    place(&mut app, CHILD, tr_io_refeda::schdoc::new::wire(&wire));
    run(&mut app, Command::AddPorts).unwrap();
    let sheet = &editor(&mut app, CHILD).sheet;
    let size = tr_model::units::Rect::new(Point::ORIGIN, Point::new(sheet.width, sheet.height));
    let new: Vec<_> = sheet
        .of_kind(SchKind::Port)
        .filter(|o| o.name != "SIG")
        .collect();
    assert_eq!(new.len(), 2);
    for o in new {
        let body = tr_render::pick::extent_box(sheet, o).unwrap();
        assert!(size.contains(body.min) && size.contains(body.max));
        for other in sheet.live().filter(|x| x.owner.is_none() && x.id != o.id) {
            if other.kind == SchKind::Sheet {
                continue;
            }
            let b = place::drawn_box(sheet, other);
            assert!(!b.intersects(&body), "{} on {:?}", o.name, other.kind);
        }
    }
}

#[test]
fn a_new_entry_avoids_other_entries_and_wire_ends() {
    let (_dir, mut app) = sample("slot");
    // the sample's wire ends on the right edge 500 mil below the top, LIN_TX sits at 200 mil
    for k in 1..=5 {
        place(&mut app, CHILD, port(&format!("OUT{k}"), 1));
    }
    run(&mut app, Command::AddEntries).unwrap();
    let top = &editor(&mut app, TOP).sheet;
    let slot = |o: &SchObject| (o.style, o.radius / mil(100.0));
    let mut right: Vec<_> = top
        .of_kind(SchKind::SheetEntry)
        .filter(|o| o.name.starts_with("OUT"))
        .map(slot)
        .collect();
    right.sort();
    assert_eq!(right, [(1, 1), (1, 3), (1, 4), (1, 6), (1, 7)]);
}

#[test]
fn a_full_symbol_grows_and_keeps_the_text_under_it() {
    let (_dir, mut app) = sample("grow");
    for k in 0..20 {
        place(&mut app, CHILD, port(&format!("D{k:02}"), 2));
    }
    let said = run(&mut app, Command::AddEntries).unwrap();
    assert!(said.ends_with("the sheet symbol was made taller for them"));
    let top = &editor(&mut app, TOP).sheet;
    let symbol = top.of_kind(SchKind::SheetSymbol).next().unwrap();
    let bottom = symbol.corner.unwrap().y;
    assert!(bottom < mil(4000.0));
    let mut places = BTreeSet::new();
    for e in top.children(symbol.id) {
        match e.kind {
            SchKind::SheetEntry => {
                assert!(
                    symbol.location.y - e.radius > bottom,
                    "{} is inside",
                    e.name
                );
                assert!(
                    places.insert((e.style, e.radius)),
                    "{} has its own place",
                    e.name
                );
            }
            SchKind::SheetFileName => assert_eq!(e.location.y, bottom - mil(100.0)),
            _ => {}
        }
    }
    editor(&mut app, TOP).undo();
    let top = &editor(&mut app, TOP).sheet;
    let symbol = top.of_kind(SchKind::SheetSymbol).next().unwrap();
    assert_eq!(symbol.corner.unwrap().y, mil(4000.0), "one undo step");
}

#[test]
fn a_symbol_without_room_below_is_left_alone() {
    let (_dir, mut app) = sample("room");
    for k in 0..120 {
        place(&mut app, CHILD, port(&format!("D{k:03}"), 2));
    }
    let why = run(&mut app, Command::AddEntries).unwrap_err();
    assert!(why.starts_with("The sheet has no room"), "{why}");
    assert!(!editor(&mut app, TOP).is_dirty());
}

#[test]
fn a_pair_is_linked_by_the_name_and_types_of_either_side() {
    let (_dir, mut app) = sample("rename");
    let s = only(&mut app);
    let entry: BTreeSet<Key> = [s.found.entries[1].key.clone()].into();
    let ports = keys(&s.found.ports);
    app.entry_sync_run(&s, Command::NameUsingEntry, &entry, &ports)
        .unwrap();
    let now = only(&mut app);
    assert_eq!(links(&now), ["LIN_TX"]);
    let o = editor(&mut app, CHILD).sheet.of_kind(SchKind::Port).next();
    assert_eq!(o.unwrap().props.get("IOType"), Some("2"));
    editor(&mut app, CHILD).undo();
    app.entry_sync_run(&s, Command::NameUsingPort, &entry, &ports)
        .unwrap();
    assert_eq!(links(&only(&mut app)), ["SIG"]);
    let s = only(&mut app);
    let why = app.entry_sync_run(&s, Command::NameUsingPort, &entry, &BTreeSet::new());
    assert_eq!(why.unwrap_err(), "Select one sheet entry and one port");
}

#[test]
fn a_repeated_entry_belongs_to_the_port_it_repeats() {
    let (_dir, mut app) = sample("repeat");
    let symbol = only(&mut app).symbol;
    let new = tr_io_refeda::schdoc::new::sheet_entry;
    let entry = new(symbol, 0, mil(300.0), "Repeat(SIG)", 3);
    let id = place(&mut app, TOP, entry);
    assert_eq!(links(&only(&mut app)), ["SIG"]);
    let n = renamed(
        editor(&mut app, TOP).sheet.get(id).unwrap(),
        &Key {
            name: "OUT".into(),
            ..Key::default()
        },
        false,
    );
    assert_eq!(
        (n.name.as_str(), n.props.get("IOType")),
        ("Repeat(OUT)", None)
    );
    assert_eq!(tr_conn::repeated_entry("Repeat()"), None);
    assert_eq!(tr_conn::repeated_entry("Repeater"), None);
    assert_eq!(tr_conn::repeated_entry("čřžšěý(A)"), None);
}

#[test]
fn deleting_removes_only_the_chosen_objects() {
    let (_dir, mut app) = sample("delete");
    let s = only(&mut app);
    let entry: BTreeSet<Key> = [s.found.entries[0].key.clone()].into();
    app.entry_sync_run(&s, Command::DeleteEntries, &entry, &BTreeSet::new())
        .unwrap();
    assert_eq!(names(&only(&mut app).found.entries), ["LIN_TX Input"]);
    let said = run(&mut app, Command::DeletePorts).unwrap();
    assert_eq!(said, "1 port deleted from Child.SchDoc");
    assert!(only(&mut app).found.ports.is_empty());
}

#[test]
fn a_broken_link_is_kept_apart_and_not_added_twice() {
    let (_dir, mut app) = sample("broken");
    run(&mut app, Command::AddEntries).unwrap();
    let s = only(&mut app);
    let at = (s.doc.clone(), s.symbol);
    let broken = BTreeSet::from(["SIG".to_string()]);
    let s = app.entry_sync_symbols(Some(&at), &broken).remove(0);
    assert!(s.found.links.is_empty());
    assert_eq!(names(&s.found.ports), ["SIG Bidirectional"]);
    let ports = keys(&s.found.ports);
    let why = app.entry_sync_run(&s, Command::AddEntries, &BTreeSet::new(), &ports);
    assert!(why.unwrap_err().starts_with("SIG exists on both sheets"));
}

#[test]
fn a_symbol_without_a_sheet_says_why() {
    let (_dir, mut app) = sample("lost");
    let symbol = only(&mut app).symbol;
    let ed = editor(&mut app, TOP);
    let file = ed
        .sheet
        .children(symbol)
        .find(|o| o.kind == SchKind::SheetFileName)
        .map(|o| o.id)
        .unwrap();
    let mut child_for = |name: &str| {
        editor(&mut app, TOP).modify(file, "test", |o| o.text = name.into());
        only(&mut app).child
    };
    let not_here = "Lost.SchDoc is not part of the project".to_string();
    assert_eq!(child_for("Lost.SchDoc"), Err(not_here));
    let own = "The sheet symbol names its own sheet".to_string();
    assert_eq!(child_for(TOP), Err(own));
    assert_eq!(child_for(""), Err("The sheet symbol names no file".into()));
}

#[test]
fn a_kicad_project_is_synchronized_by_name_and_saved() {
    let dir = std::env::temp_dir().join(format!("tr-ui-entrysync-kicad-{}", std::process::id()));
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
    let s = only(&mut app);
    assert_eq!(links(&s), ["IN"]);
    assert!(s.synchronized());
    let (parent, child) = (s.doc.clone(), s.child.clone().unwrap());
    let pin = |n: &str, d: f64, shape: &str| {
        tr_io_kicad::sch_read::new_sheet_pin(s.symbol, 1, mil(d), n, shape)
    };
    place(&mut app, &parent, pin("OUT", 100.0, "output"));
    run(&mut app, Command::AddPorts).unwrap();
    // the other way round: a label without its pin
    let sheet = &editor(&mut app, &child).sheet;
    let mut label = sheet.of_kind(SchKind::Port).next().unwrap().clone();
    (label.name, label.text) = ("EN".into(), "EN".into());
    label.location = label.location + Point::mil(0.0, -1000.0);
    place(&mut app, &child, label);
    run(&mut app, Command::AddEntries).unwrap();
    assert!(only(&mut app).synchronized());
    let written = app.save_all();
    assert_eq!(written.len(), 2, "{:?}", app.messages);
    let s = only(&mut open(&prj));
    assert!(s.synchronized());
    assert_eq!(links(&s), ["EN", "IN", "OUT"]);
    let out = s
        .found
        .links
        .iter()
        .find(|l| l.0.key.name == "OUT")
        .unwrap();
    assert_eq!((out.0.key.io_type, out.1.key.io_type), (1, 1));
}

#[test]
fn a_new_entry_lands_on_no_end_of_a_port_or_bus_entry_and_on_no_other_entry() {
    use tr_io_refeda::schdoc::new;
    let (_dir, mut app) = sample("ends");
    let symbol = only(&mut app).symbol;
    let left = editor(&mut app, TOP).sheet.get(symbol).unwrap().location;
    let slot = |k: i64| Point::new(left.x, left.y - mil(100.0 * k as f64));
    let step = |x: f64, y: f64| Point::new(mil(x), mil(y));
    // slot 1: the far end of a port; slot 2: the far end of a bus entry; slot 3: an entry of a neighbour symbol
    let far = new::port_typed(slot(1) - step(500.0, 0.0), "OTHER", 2, Some(mil(500.0)));
    place(&mut app, TOP, far);
    let bus = new::bus_entry(slot(2) - step(100.0, 100.0), slot(2));
    place(&mut app, TOP, bus);
    let mut neighbour = editor(&mut app, TOP).sheet.get(symbol).unwrap().clone();
    neighbour.location = left - step(1000.0, 0.0);
    neighbour.corner = Some(Point::new(left.x, left.y - mil(800.0)));
    let neighbour = place(&mut app, TOP, neighbour);
    let (entry, _) = crate::place::sheet_entry_object(false, neighbour, 1, mil(300.0), "N", 2);
    place(&mut app, TOP, entry);
    let all = app.entry_sync_symbols(None, &BTreeSet::new());
    let s = all.into_iter().find(|s| s.symbol == symbol).unwrap();
    let ports = keys(&s.found.ports);
    app.entry_sync_run(&s, Command::AddEntries, &BTreeSet::new(), &ports)
        .unwrap();
    let top = &editor(&mut app, TOP).sheet;
    let sig = top.children(symbol).find(|o| o.name == "SIG").unwrap();
    let at = tr_edit::sheet_entry_point(top, sig).unwrap();
    assert_eq!((sig.style, at), (0, slot(4)));
}

#[test]
fn a_symbol_that_grows_over_something_says_so() {
    let (_dir, mut app) = sample("over");
    for k in 0..20 {
        place(&mut app, CHILD, port(&format!("D{k:02}"), 2));
    }
    let symbol = only(&mut app).symbol;
    let corner = editor(&mut app, TOP).sheet.get(symbol).unwrap().corner;
    let below = corner.unwrap() - Point::new(mil(300.0), mil(300.0));
    let label = tr_io_refeda::schdoc::new::net_label(below, "UNDER");
    place(&mut app, TOP, label);
    let said = run(&mut app, Command::AddEntries).unwrap();
    assert!(said.ends_with("lies over objects below it now"), "{said}");
}

#[test]
fn a_port_used_by_another_symbol_of_the_sheet_is_marked() {
    let (_dir, mut app) = sample("shared");
    let first = only(&mut app).symbol;
    run(&mut app, Command::AddEntries).unwrap();
    // a second symbol of the same child sheet without entries
    let top = editor(&mut app, TOP);
    let mut copy = top.sheet.get(first).unwrap().clone();
    let kids: Vec<_> = top.sheet.children(first).cloned().collect();
    copy.location.x -= mil(3000.0);
    copy.corner = copy.corner.map(|c| Point::new(c.x - mil(3000.0), c.y));
    let second = place(&mut app, TOP, copy);
    for k in kids.iter().filter(|k| k.kind != SchKind::SheetEntry) {
        let mut k = k.clone();
        k.owner = Some(second);
        if k.kind == SchKind::SheetName {
            k.text = "Second".into();
        }
        place(&mut app, TOP, k);
    }
    let all = app.entry_sync_symbols(None, &BTreeSet::new());
    let s = all.iter().find(|s| s.symbol == second).unwrap();
    let sig = s.found.ports.iter().find(|r| r.key.name == "SIG").unwrap();
    let note = sig.note.as_deref().unwrap();
    assert!(note.contains("has a sheet entry for this port"), "{note}");
}
