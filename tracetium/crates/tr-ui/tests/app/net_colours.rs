//! QUEUE Q-483: View › Set Net Colors – a click on a wire colours its net on every sheet of the project and on the
//! board, Clear takes it away, F5 hides and shows it; the saved files are the same bytes as without colours.
use super::cross_probe::{board, click, focus_tab, revisions, tab, BOARD, CHILD, H, TOP};
use egui::{Color32, Key, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

/// (not red: a No ERC marker and a directive of the sample are red)
const PINK: Color32 = Color32::from_rgb(255, 0, 255);
const BLUE: Color32 = Color32::from_rgb(0, 0, 255);

/// The sample project with a top sheet whose sheet entry SIG is wired: the net of R1 pin 2 goes over both sheets.
fn harness(name: &str, docs: &[&str]) -> (H, PathBuf) {
    let dir = project(name);
    (open(&dir, docs), dir)
}

fn project(name: &str) -> PathBuf {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("tr-ui-netcolours-{id}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    tr_io_refeda::sample::write_schdoc_records(
        &dir.join(TOP),
        &[
            "|RECORD=15|Location.X=100|Location.Y=500|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=CHILDSHT",
            "|RECORD=32|OwnerIndex=1|Location.X=100|Location.Y=510|Text=Child",
            "|RECORD=33|OwnerIndex=1|Location.X=100|Location.Y=390|Text=Child.SchDoc",
            "|RECORD=16|OwnerIndex=1|Side=1|DistanceFromTop=5|Name=SIG|IOType=3|Color=128|AreaColor=8454143|TextColor=128",
            "|RECORD=27|LocationCount=2|X1=300|Y1=450|X2=500|Y2=450|Color=8388608|UniqueID=WIRESIGA",
            "|RECORD=25|Location.X=400|Location.Y=450|Text=SIG|Color=8388608",
        ],
    )
    .unwrap();
    dir
}

fn open(dir: &Path, docs: &[&str]) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    for d in docs {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn menu(h: &mut H, entry: &str) {
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Set Net Colors ⏵").click();
    h.run();
    h.get_by_label(entry).click();
    h.run();
}

fn tap(h: &mut H, doc: &str, p: Point) {
    click(h, doc, p, false, PointerButton::Primary);
}

/// Ids of the coloured objects of a sheet by kind, with their colour.
fn coloured(h: &H, doc: &str) -> Vec<(SchKind, Color32)> {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().unwrap().sheet;
    let map = p.net_colours.sheet(doc).unwrap_or_default();
    let mut ids: Vec<(SchId, Color32)> = map.iter().map(|(i, c)| (*i, *c)).collect();
    ids.sort_by_key(|x| x.0 .0);
    ids.iter()
        .map(|(i, c)| (sheet.get(*i).unwrap().kind, *c))
        .filter(|x| tr_render::net_colours::takes_colour(x.0))
        .collect()
}

fn nets(h: &H) -> Vec<(String, Color32)> {
    let p = h.state().project.as_ref().unwrap();
    let all = p.net_colours.nets().iter();
    all.map(|(n, c)| (n.clone(), *c)).collect()
}

/// Is `c` a colour of a line, or of a vertex of a mesh, in the picture drawn last?
fn drawn(h: &H, c: Color32) -> bool {
    use egui::epaint::{ColorMode, Shape};
    fn has(s: &Shape, c: Color32) -> bool {
        match s {
            Shape::Vec(v) => v.iter().any(|s| has(s, c)),
            Shape::LineSegment { stroke, .. } => stroke.color == c,
            Shape::Path(p) => matches!(p.stroke.color, ColorMode::Solid(x) if x == c),
            Shape::Mesh(m) => m.vertices.iter().any(|v| v.color == c),
            _ => false,
        }
    }
    h.output().shapes.iter().any(|s| has(&s.shape, c))
}

fn said(h: &H, text: &str) -> bool {
    h.state().messages.iter().any(|m| m.contains(text))
}

#[test]
fn a_click_colours_the_net_on_both_sheets_and_the_board() {
    let (mut h, _) = harness("two", &[BOARD, CHILD, TOP]);
    let before = revisions(&h);
    menu(&mut h, "■ Fuchsia");
    assert_eq!(h.state().tool, Some(Tool::NetColour(Some(PINK))));
    tap(&mut h, TOP, at(3500.0, 4500.0));
    assert_eq!(nets(&h), [("SIG".to_string(), PINK)]);
    assert!(
        said(
            &h,
            "Net SIG colored until the project is closed, not saved in a file"
        ),
        "{:?}",
        h.state().messages
    );
    // the wire and the label here; the wire, the port and the junction on the other sheet, not the GND wire
    assert_eq!(
        coloured(&h, TOP),
        [(SchKind::Wire, PINK), (SchKind::NetLabel, PINK)]
    );
    let mut child = coloured(&h, CHILD);
    child.sort_by_key(|x| format!("{:?}", x.0));
    let want = [SchKind::Junction, SchKind::Port, SchKind::Wire];
    assert_eq!(child, want.map(|k| (k, PINK)));
    assert!(drawn(&h, PINK), "the wire is drawn in the colour");
    // the command goes on: another colour for the other net, on the other sheet, by its pin
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    focus_tab(&mut h, CHILD);
    assert!(drawn(&h, PINK));
    menu(&mut h, "■ Blue");
    tap(&mut h, CHILD, at(3000.0, 3300.0));
    assert_eq!(
        nets(&h),
        [("GND".to_string(), BLUE), ("SIG".to_string(), PINK)]
    );
    // the board: the copper of both nets, and F5 hides and shows it
    h.key_press(Key::Escape);
    focus_tab(&mut h, BOARD);
    let copper = |h: &H| {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[BOARD].as_ref().ok().unwrap().board();
        let on = p.net_colours.of_board(BOARD);
        let mut n: Vec<String> = on.keys().map(|n| b.net(*n).unwrap().name.clone()).collect();
        n.sort();
        n
    };
    assert_eq!(copper(&h), ["GND", "SIG"]);
    h.key_press(Key::F5);
    h.run();
    assert!(said(&h, "Net colors hidden (F5 shows them)"));
    assert!(copper(&h).is_empty());
    assert!(coloured(&h, CHILD).is_empty());
    assert_eq!(nets(&h).len(), 2, "hidden, not cleared");
    h.key_press(Key::F5);
    h.run();
    assert_eq!(copper(&h), ["GND", "SIG"]);
    assert_eq!(revisions(&h), before, "nothing was edited");
    assert!(board(&h).nets().iter().count() >= 2);
}

#[test]
fn clearing_one_net_and_all_nets() {
    let (mut h, _) = harness("clear", &[CHILD, TOP]);
    // F5 before any colour says how to get one
    h.key_press(Key::F5);
    h.run();
    assert!(said(&h, "No net has a color yet"));
    menu(&mut h, "■ Fuchsia");
    tap(&mut h, TOP, at(3500.0, 4500.0));
    // free paper: a word, nothing changes, the command goes on
    tap(&mut h, TOP, at(6500.0, 3000.0));
    assert!(said(
        &h,
        "click a wire, a bus, a net label, a port or a pin"
    ));
    assert!(matches!(h.state().tool, Some(Tool::NetColour(_))));
    h.key_press(Key::Escape);
    focus_tab(&mut h, CHILD);
    menu(&mut h, "■ Blue");
    tap(&mut h, CHILD, at(3000.0, 3700.0));
    assert_eq!(nets(&h).len(), 2);
    h.key_press(Key::Escape);
    h.run();
    // the net was coloured on the other sheet; cleared here by its wire
    menu(&mut h, "Clear Net Color");
    tap(&mut h, CHILD, at(4000.0, 2000.0));
    assert_eq!(nets(&h), [("GND".to_string(), BLUE)]);
    assert!(coloured(&h, TOP).is_empty());
    h.key_press(Key::Escape);
    h.run();
    // colouring while hidden shows the colours again
    h.key_press(Key::F5);
    h.run();
    menu(&mut h, "■ Fuchsia");
    tap(&mut h, CHILD, at(4000.0, 2000.0));
    assert!(said(&h, "net colors shown again"));
    assert_eq!(coloured(&h, TOP).len(), 2);
    h.key_press(Key::Escape);
    h.run();
    menu(&mut h, "Clear All Net Colors");
    assert!(nets(&h).is_empty() && coloured(&h, CHILD).is_empty() && coloured(&h, TOP).is_empty());
    assert!(!drawn(&h, PINK) && !drawn(&h, BLUE));
}

#[test]
fn a_colour_goes_with_its_net_when_the_sheet_is_edited() {
    let (mut h, _) = harness("edit", &[CHILD, TOP]);
    menu(&mut h, "■ Fuchsia");
    tap(&mut h, TOP, at(3500.0, 4500.0));
    h.key_press(Key::Escape);
    h.run();
    let ed = |h: &mut H, doc: &str, f: &dyn Fn(&mut tr_edit::SheetEditor)| {
        f(h.state_mut().project.as_mut().unwrap().editor(doc).unwrap());
        h.run();
        h.run();
    };
    ed(&mut h, TOP, &|e| {
        let label = e.sheet.of_kind(SchKind::NetLabel).next().unwrap().id;
        e.modify(label, "Edit", |o| o.text = "DATA".into());
    });
    let now = nets(&h);
    assert_eq!(now.len(), 1, "{now:?}");
    assert_eq!(coloured(&h, TOP).len(), 2);
    assert_eq!(coloured(&h, CHILD).len(), 3);
    // the project closed: the colours are gone
    let file = h.state().project.as_ref().unwrap().file.clone();
    ed(&mut h, TOP, &|e| {
        e.undo();
    });
    h.state_mut().open_project(&file).unwrap();
    h.run();
    assert!(nets(&h).is_empty());
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).unwrap())
        })
        .collect();
    v.sort();
    v
}

/// The same edit saved with and without colours: every file of the project is the same.
#[test]
fn saved_files_do_not_know_the_colours() {
    let (one, two) = (project("save-a"), project("save-b"));
    // (two sample projects are not the same bytes: their ids are random)
    for (name, bytes) in files(&one) {
        std::fs::write(two.join(name), bytes).unwrap();
    }
    let run = |dir: &Path, colours: bool| {
        let mut h = open(dir, &[BOARD, CHILD, TOP]);
        let start = files(dir);
        if colours {
            menu(&mut h, "■ Fuchsia");
            tap(&mut h, TOP, at(3500.0, 4500.0));
            h.key_press(Key::Escape);
            h.run();
            assert_eq!(nets(&h).len(), 1);
            assert!(h.state_mut().save_all().is_empty(), "nothing to save");
            assert_eq!(files(dir), start, "colours alone write nothing");
        }
        assert!(h.state_mut().activate_tab(&tab(TOP)));
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(TOP).unwrap();
        let label = ed.sheet.of_kind(SchKind::NetLabel).next().unwrap().id;
        ed.modify(label, "Edit", |o| o.location.x += mil(100.0));
        h.run();
        assert_eq!(h.state_mut().save_all(), [TOP]);
        let now = files(dir);
        assert_ne!(now, start);
        now
    };
    let (with, without) = (run(&one, true), run(&two, false));
    let names = |v: &[(String, Vec<u8>)]| v.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(&with), names(&without));
    for (a, b) in with.iter().zip(&without) {
        assert!(a == b, "{} differs", a.0);
    }
}
