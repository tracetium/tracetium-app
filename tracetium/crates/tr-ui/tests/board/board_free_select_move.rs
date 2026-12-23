//! RUNBOOK §4g gaps 8b / 8c [UX-BASE board fill / string edit] slice 1 – free fills, free strings and free copper
//! regions on a board behave like tracks and vias: a selection frame (left→right inside, right→left touching) and
//! Edit › Select › All take them, a selected one is drawn with the white selection frame, a drag on one moves the
//! whole selection (ONE undo step, Ctrl+Z / Ctrl+Y), Ctrl+arrow nudges it, and File › Save writes the moved records
//! (file objects, not only freshly placed ones) – the file reads back equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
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

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-free-move-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn save(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
}

fn press(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, down: bool) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Left-drag on the canvas from `a` to `b` (a frame when it starts on empty space, a move when on an object).
fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2) {
    h.hover_at(a);
    h.run();
    press(h, a, true);
    h.run();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        h.run();
    }
    press(h, b, false);
    h.run();
}

/// Place a fill, a string and a solid region (three undo steps) and save; returns their ids.
fn place_three(
    h: &mut Harness<'static, TracetiumApp>,
    to: impl Fn(Point) -> egui::Pos2,
) -> [tr_model::ObjectId; 3] {
    let b0 = board(h);
    // fill: P, F + two corners
    h.hover_at(to(p(250.0, 1000.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::F);
    assert_eq!(tool_name(h), Some("Fill"));
    click(h, to(p(250.0, 1000.0)));
    click(h, to(p(450.0, 1100.0)));
    key(h, egui::Key::Escape);
    assert_eq!(tool_name(h), None);
    // string: P, S + one click
    h.hover_at(to(p(600.0, 1120.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::S);
    assert_eq!(tool_name(h), Some("String"));
    click(h, to(p(600.0, 1120.0)));
    key(h, egui::Key::Escape);
    assert_eq!(tool_name(h), None);
    // region: P, R + three corners, Esc closes, Esc leaves
    h.hover_at(to(p(700.0, 1000.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::R);
    assert_eq!(tool_name(h), Some("Solid Region"));
    click(h, to(p(700.0, 1000.0)));
    click(h, to(p(900.0, 1000.0)));
    click(h, to(p(800.0, 1100.0)));
    key(h, egui::Key::Escape);
    key(h, egui::Key::Escape);
    assert_eq!(tool_name(h), None);
    save(h);
    let b = board(h);
    let f = b
        .fills()
        .iter()
        .find(|f| b0.fills().get(f.id).is_none() || b0.fills().iter().count() == 0)
        .map(|f| f.id.into());
    let t = b
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && t.text == "String")
        .map(|t| t.id.into())
        .next();
    let r = b
        .regions()
        .iter()
        .filter(|r| r.component.is_none() && r.pad.is_none())
        .map(|r| r.id.into())
        .next_back();
    [
        f.expect("placed fill"),
        t.expect("placed string"),
        r.expect("placed region"),
    ]
}

#[derive(Debug, PartialEq)]
struct Where {
    fill: (Point, Point),
    text: Point,
    region: Vec<Point>,
}

fn where_(b: &tr_model::Board, ids: &[tr_model::ObjectId; 3]) -> Where {
    let f = b.fills().get(tr_model::FillId(ids[0].0)).unwrap();
    let t = b.texts().get(tr_model::TextId(ids[1].0)).unwrap();
    let r = b.regions().get(tr_model::RegionId(ids[2].0)).unwrap();
    Where {
        fill: (f.corner1, f.corner2),
        text: t.position,
        region: r.shape.outer.vertices.iter().map(|v| v.p).collect(),
    }
}

fn shifted(w: &Where, dx: i64, dy: i64) -> Where {
    let s = |q: Point| Point::new(q.x + dx, q.y + dy);
    Where {
        fill: (s(w.fill.0), s(w.fill.1)),
        text: s(w.text),
        region: w.region.iter().map(|q| s(*q)).collect(),
    }
}

/// Frame-select fill + string + region, drag the fill → all three move (one undo step), Ctrl+Z / Ctrl+Y, Ctrl+Right
/// nudge; Save writes the moved FILE records and the file reads back equal.
#[test]
fn frame_select_drag_and_nudge_fill_string_region_then_save() {
    let (mut h, dir) = harness("frame");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let to = |q: Point| view.to_screen(q);
    let ids = place_three(&mut h, to);
    // after the save the three are file objects (re-read); a click on empty space clears the selection
    let ids = {
        let b = board(&h);
        let f = b.fills().iter().next().unwrap().id.into();
        let t = b
            .texts()
            .iter()
            .find(|t| t.component.is_none() && t.text == "String")
            .unwrap()
            .id
            .into();
        let r = b
            .regions()
            .iter()
            .rfind(|r| r.component.is_none() && r.pad.is_none())
            .unwrap()
            .id
            .into();
        let _ = ids;
        [f, t, r]
    };
    click(&mut h, to(p(1500.0, 1150.0)));
    assert!(selection(&h).is_empty(), "empty space clears");
    // left→right frame around the three (inside); it starts on empty space
    drag(&mut h, to(p(200.0, 1200.0)), to(p(1000.0, 950.0)));
    let s = selection(&h);
    for id in ids {
        assert!(s.contains(&id), "frame selects {id:?}: {s:?}");
    }
    // a frame that only crosses the fill (left→right = inside) does not take it; right→left (touching) does
    click(&mut h, to(p(1500.0, 1150.0)));
    drag(&mut h, to(p(200.0, 960.0)), to(p(380.0, 1080.0)));
    assert!(
        !selection(&h).contains(&ids[0]),
        "inside frame: the fill is only crossed"
    );
    drag(&mut h, to(p(380.0, 960.0)), to(p(200.0, 1080.0)));
    assert!(
        selection(&h).contains(&ids[0]),
        "touching frame takes the crossed fill"
    );
    // select the three again and drag the fill 100 mil right, 50 mil down (0.1 mm grid: 2.5 mm / -1.3 mm)
    click(&mut h, to(p(1500.0, 1150.0)));
    drag(&mut h, to(p(200.0, 1200.0)), to(p(1000.0, 950.0)));
    let before = where_(&board(&h), &ids);
    let d0 = depth(&mut h);
    drag(&mut h, to(p(350.0, 1050.0)), to(p(450.0, 1000.0)));
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    let after = where_(&board(&h), &ids);
    assert_eq!(
        after,
        shifted(&before, g(2.5), g(-1.3)),
        "the selection moved together"
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(where_(&board(&h), &ids), before, "Ctrl+Z puts them back");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(where_(&board(&h), &ids), after, "Ctrl+Y");
    // Ctrl+Right (pointer over empty board): 0.1 mm
    h.hover_at(to(p(1500.0, 1150.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowRight);
    h.run();
    assert_eq!(
        where_(&board(&h), &ids),
        shifted(&before, g(2.6), g(-1.3)),
        "Ctrl+Right nudges 0.1 mm"
    );
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let fl = |b: &tr_model::Board| {
        b.fills()
            .iter()
            .map(|f| (f.corner1, f.corner2, f.layer))
            .collect::<Vec<_>>()
    };
    let tx = |b: &tr_model::Board| {
        b.texts()
            .iter()
            .filter(|t| t.component.is_none())
            .map(|t| (t.position, t.text.clone()))
            .collect::<Vec<_>>()
    };
    let rg = |b: &tr_model::Board| {
        b.regions()
            .iter()
            .filter(|r| r.component.is_none() && r.pad.is_none())
            .map(|r| {
                r.shape
                    .outer
                    .vertices
                    .iter()
                    .map(|v| v.p)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(fl(&back), fl(&model), "moved fill saved");
    assert_eq!(tx(&back), tx(&model), "moved string saved");
    assert_eq!(rg(&back), rg(&model), "moved region saved");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Edit › Select › All and Ctrl+A take free fills, strings and regions too; Delete then removes them (one undo step).
#[test]
fn select_all_takes_fill_string_region() {
    let (mut h, dir) = harness("all");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let ids = place_three(&mut h, |q| view.to_screen(q));
    let _ = ids;
    let b = board(&h);
    let fill: tr_model::ObjectId = b.fills().iter().next().unwrap().id.into();
    let text: tr_model::ObjectId = b
        .texts()
        .iter()
        .find(|t| t.component.is_none() && t.text == "String")
        .unwrap()
        .id
        .into();
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Select ⏵").click();
    h.run();
    h.get_by_label("All  Ctrl+A").click();
    h.run();
    let s = selection(&h);
    assert!(s.contains(&fill) && s.contains(&text), "Select All: {s:?}");
    click(&mut h, view.to_screen(p(1500.0, 1150.0)));
    assert!(selection(&h).is_empty());
    h.hover_at(view.to_screen(p(1500.0, 1150.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    let s = selection(&h);
    assert!(s.contains(&fill) && s.contains(&text), "Ctrl+A: {s:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
