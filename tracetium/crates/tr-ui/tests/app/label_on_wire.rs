//! Q-478 (PARITY P-schematic-0006): Place › Net Label dropped near the middle of a wire snaps onto it and names the
//! wire's net; two labels of the same name on one sheet join their wires into one net; Ctrl+Z splits them again.
//! Synthetic sheet: two resistors R1 / R2, pin 1 of each on its own L-shaped wire, nothing else connects them.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_io_refeda::sample::write_schdoc_records;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Label.SchDoc";

fn harness() -> (Harness<'static, TracetiumApp>, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-label-on-wire-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut recs: Vec<String> = Vec::new();
    for (k, (part, x)) in [("R1", 300), ("R2", 600)].into_iter().enumerate() {
        let owner = 1 + k * 4;
        recs.push(format!("|RECORD=1|Location.X={x}|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=PART{part}"));
        recs.push(format!("|RECORD=2|OwnerIndex={owner}|OwnerPartId=1|Location.X={x}|Location.Y=320|PinLength=20|PinConglomerate=33|Electrical=4|Designator=1|Name=1"));
        recs.push(format!("|RECORD=2|OwnerIndex={owner}|OwnerPartId=1|Location.X={x}|Location.Y=280|PinLength=20|PinConglomerate=35|Electrical=4|Designator=2|Name=2"));
        recs.push(format!(
            "|RECORD=34|OwnerIndex={owner}|Location.X={}|Location.Y=305|Text={part}|Name=Designator",
            x + 20
        ));
    }
    // pin 1 end (x, 340) up to (x, 400), then right to (x + 200, 400)
    for x in [300, 600] {
        recs.push(format!(
            "|RECORD=27|LocationCount=3|X1={x}|Y1=340|X2={x}|Y2=400|X3={}|Y3=400",
            x + 200
        ));
    }
    let refs: Vec<&str> = recs.iter().map(String::as_str).collect();
    write_schdoc_records(&dir.join(DOC), &refs).unwrap();
    let prj = dir.join("Label.PrjPcb");
    std::fs::write(
        &prj,
        format!("[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath={DOC}\r\n"),
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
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
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

/// The net labels on the sheet as (name, location).
fn labels(h: &Harness<'static, TracetiumApp>) -> Vec<(String, Point)> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::NetLabel && !o.deleted)
        .map(|o| (o.text.clone(), o.location))
        .collect()
}

/// (net name of R1-1, pins on it, net name of R2-1, pins on it) as Validate and every output compile them.
fn nets(h: &mut Harness<'static, TracetiumApp>) -> (String, usize, String, usize) {
    let (nl, errs) = h.state_mut().project.as_mut().unwrap().compiled_netlist();
    assert!(errs.is_empty(), "{errs:?}");
    let a = nl.net_of("R1", "1").expect("net of R1-1");
    let b = nl.net_of("R2", "1").expect("net of R2-1");
    (a.name.clone(), a.pins.len(), b.name.clone(), b.pins.len())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn net_label_on_wire_joins_net() {
    let (mut h, dir) = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(p(x, y));
    // before: two separate nets of one pin each, no labels
    let (na, ca, nb, cb) = nets(&mut h);
    assert_eq!((ca, cb), (1, 1), "{na} / {nb}");
    assert_ne!(na, nb);
    assert!(labels(&h).is_empty());
    // a new user: Place menu › Net Label, Tab pauses, Net Name SIG, Resume
    h.hover_at(at(4000.0, 5000.0));
    h.run();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Net Label  P, N").click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::NetLabel));
    h.hover_at(at(4000.0, 5000.0));
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().placement_paused);
    retype(&mut h, "NetLabel1", "SIG");
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    // dropped 30 mil off the middle of the first wire's horizontal run (y = 4000): it lands on the wire
    click(&mut h, at(4030.0, 4030.0));
    let l = labels(&h);
    assert_eq!(l, [("SIG".to_string(), p(4000.0, 4000.0))], "on the wire");
    let (na, ca, nb, cb) = nets(&mut h);
    assert_eq!(
        (na.as_str(), ca),
        ("SIG", 1),
        "the label names its wire's net"
    );
    assert_ne!(nb, "SIG", "the other wire is not touched");
    assert_eq!(cb, 1);
    // the same name dropped near the second wire: one net SIG of both pins
    click(&mut h, at(6970.0, 3970.0));
    let l = labels(&h);
    assert_eq!(l.len(), 2, "{l:?}");
    assert_eq!(l[1], ("SIG".to_string(), p(7000.0, 4000.0)), "on the wire");
    assert_eq!(
        nets(&mut h),
        ("SIG".to_string(), 2, "SIG".to_string(), 2),
        "same-name labels on a sheet join"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    // Ctrl+Z takes the second label away: the nets split again
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(labels(&h).len(), 1);
    let (na, ca, nb, cb) = nets(&mut h);
    assert_eq!((na.as_str(), ca, cb), ("SIG", 1, 1), "{nb}");
    assert_ne!(nb, "SIG");
    let _ = std::fs::remove_dir_all(dir);
}
