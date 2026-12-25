//! Tools › Component Placement › Arrange Within Rectangle (Q-398): the selected components go into a rectangle given
//! by two clicks, in rows, without overlapping each other or a component that stays; one undo step.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Coord, Point};
use tr_model::{ComponentId, Layer, ObjectId, PadShape, Rect, Side};
use tr_ui::arrange::{arrange, NAME};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

pub(super) fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-arrange-{tag}-{}-{:?}",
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

pub(super) fn lb<'a>(
    h: &'a mut Harness<'static, TracetiumApp>,
) -> &'a mut tr_ui::project::LoadedBoard {
    match h.state_mut().project.as_mut().unwrap().boards.get_mut(DOC) {
        Some(Ok(lb)) => lb,
        _ => panic!("board"),
    }
}

pub(super) fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids.to_vec());
    h.run();
}

pub(super) fn click(h: &mut Harness<'static, TracetiumApp>, q: Point) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(q);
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
    h.run();
}

/// Tools › Component Placement ⏵ open.
pub(super) fn open_menu(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Component Placement ⏵").click();
    h.run();
}

/// Components with one rectangular pad each: (width, height) in mil, on `side`, all piled up at (200, 200) mil.
pub(super) fn add_parts(
    h: &mut Harness<'static, TracetiumApp>,
    prefix: &str,
    sizes: &[(f64, f64)],
    side: Side,
) -> Vec<ObjectId> {
    let at = Point::new(mil(200.0), mil(200.0));
    let layer = Layer::Copper(if side == Side::Top { 0 } else { 1 });
    let ids = lb(h).ed.edit_with("Parts", |b| {
        sizes
            .iter()
            .enumerate()
            .map(|(k, (w, hh))| {
                let c = b.add_component(&format!("{prefix}{}", k + 1), "X", at, 0.0, side);
                b.add_smd_pad(
                    Some(c),
                    "1",
                    at,
                    layer,
                    PadShape::rect(mil(*w), mil(*hh)),
                    None,
                );
                ObjectId::from(c)
            })
            .collect()
    });
    h.run();
    ids
}

fn boxes(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) -> Vec<Rect> {
    let b = lb(h).board();
    ids.iter()
        .map(|i| tr_render::board_pick::component_box(b, ComponentId(i.0)))
        .collect()
}

/// Space between two boxes along the axis on which they are further apart (negative = they overlap).
fn space(a: &Rect, b: &Rect) -> Coord {
    let x = (b.min.x - a.max.x).max(a.min.x - b.max.x);
    let y = (b.min.y - a.max.y).max(a.min.y - b.max.y);
    x.max(y)
}

fn assert_apart(r: &[Rect], gap: Coord) {
    for i in 0..r.len() {
        for j in i + 1..r.len() {
            assert!(
                space(&r[i], &r[j]) >= gap - 300,
                "{i} / {j}: {:?} {:?}",
                r[i],
                r[j]
            );
        }
    }
}

fn assert_inside(outer: &Rect, r: &[Rect]) {
    let o = outer.inflate(300);
    for x in r {
        assert!(o.contains(x.min) && o.contains(x.max), "{x:?} in {outer:?}");
    }
}

pub(super) fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// The whole command as a user runs it: disabled with nothing selected, two clicks, one undo step, undo puts
/// everything back, the saved file reads back equal.
#[test]
fn two_clicks_arrange_the_selection_as_one_undo_step() {
    let (mut h, dir) = harness("clicks");
    open_menu(&mut h);
    assert!(h.get_by_label(NAME).accesskit_node().is_disabled());
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    let ids: Vec<ObjectId> = lb(&mut h)
        .board()
        .components()
        .iter()
        .map(|c| c.id.into())
        .collect();
    assert_eq!(ids.len(), 2);
    select(&mut h, &ids);
    let before = lb(&mut h).board().clone();
    open_menu(&mut h);
    h.get_by_label(NAME).click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardArrange(None)));
    let depth = lb(&mut h).ed.undo_depth();
    click(&mut h, pt(1300.0, 700.0));
    assert!(matches!(
        h.state().tool,
        Some(tr_ui::Tool::BoardArrange(Some(_)))
    ));
    assert_eq!(
        lb(&mut h).ed.undo_depth(),
        depth,
        "one corner moves nothing"
    );
    click(&mut h, pt(800.0, 1000.0));
    assert_eq!(h.state().tool, None);
    let last = h.state().messages.last().cloned().unwrap_or_default();
    assert_eq!(lb(&mut h).ed.undo_depth(), depth + 1, "{last}");
    assert_eq!(lb(&mut h).ed.undo_label(), Some(NAME));
    let r = boxes(&mut h, &ids);
    // the clicks land on the snap grid next to the pointer
    assert_inside(&Rect::new(pt(795.0, 695.0), pt(1305.0, 1005.0)), &r);
    assert_apart(&r, 0);
    let last = h.state().messages.last().cloned().unwrap_or_default();
    assert!(
        last.starts_with("Arrange Within Rectangle: 2 component(s) in"),
        "{last}"
    );
    let after = lb(&mut h).board().clone();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &after),
        None
    );
    lb(&mut h).ed.undo();
    for c in before.components().iter() {
        assert_eq!(
            lb(&mut h).board().component(c.id).unwrap().position,
            c.position
        );
    }
}

/// Esc takes the first corner back, a second Esc leaves the tool; the board is untouched.
#[test]
fn escape_drops_the_corner_then_the_tool() {
    let (mut h, _dir) = harness("esc");
    let ids = add_parts(&mut h, "C", &[(40.0, 40.0)], Side::Top);
    select(&mut h, &ids);
    let depth = lb(&mut h).ed.undo_depth();
    h.state_mut().tool = Some(tr_ui::Tool::BoardArrange(None));
    click(&mut h, pt(800.0, 700.0));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardArrange(None)));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.board_selection.get(DOC), Some(&ids), "still selected");
    assert_eq!(lb(&mut h).ed.undo_depth(), depth);
}

/// Mixed sizes fit into the drawn rectangle: inside it, spaced, tallest first from the upper-left corner.
#[test]
fn rows_start_with_the_tallest_component_in_the_upper_left_corner() {
    let (mut h, _dir) = harness("rows");
    let sizes = [
        (40.0, 20.0),
        (100.0, 80.0),
        (40.0, 20.0),
        (60.0, 60.0),
        (40.0, 20.0),
        (30.0, 50.0),
    ];
    let ids = add_parts(&mut h, "U", &sizes, Side::Top);
    let done = arrange(lb(&mut h), &ids, pt(100.0, 700.0), pt(400.0, 1100.0)).unwrap();
    assert!(!done.enlarged, "{done:?}");
    assert_eq!((done.count, done.moved), (6, 6));
    assert_eq!(done.rect, Rect::new(pt(100.0, 700.0), pt(400.0, 1100.0)));
    let r = boxes(&mut h, &ids);
    assert_inside(&done.rect, &r);
    assert_apart(&r, mil(10.0));
    // every top edge is at most one snap grid step under the row's line
    assert!(r[1].min.x - done.rect.min.x < mil(10.0) && done.rect.max.y - r[1].max.y < mil(10.0));
    assert!(
        r.iter().all(|x| x.min.x >= r[1].min.x - mil(10.0)),
        "the tallest part leads: {r:?}"
    );
    // the equal parts U1, U3, U5 follow each other in designator order (rows down, then to the right)
    let key = |k: usize| (-r[k].max.y, r[k].min.x);
    assert!(key(0) < key(2) && key(2) < key(4), "{r:?}");
}

/// A second run into the same rectangle changes nothing and leaves no undo step.
#[test]
fn arranging_again_changes_nothing() {
    let (mut h, _dir) = harness("again");
    let ids = add_parts(&mut h, "C", &[(40.0, 40.0); 5], Side::Top);
    let (a, b) = (pt(100.0, 700.0), pt(400.0, 1100.0));
    arrange(lb(&mut h), &ids, a, b).unwrap();
    let depth = lb(&mut h).ed.undo_depth();
    let done = arrange(lb(&mut h), &ids, a, b).unwrap();
    assert_eq!(done.moved, 0);
    assert!(done.text().contains("nothing changed"), "{}", done.text());
    assert_eq!(lb(&mut h).ed.undo_depth(), depth);
}

/// Too small for the group: the rectangle grows from its upper-left corner, every component is placed and spaced,
/// and the message says so.
#[test]
fn a_rectangle_too_small_is_enlarged_from_its_upper_left_corner() {
    let (mut h, _dir) = harness("small");
    let ids = add_parts(&mut h, "C", &[(60.0, 40.0); 12], Side::Top);
    let (a, b) = (pt(100.0, 1000.0), pt(150.0, 1100.0));
    let done = arrange(lb(&mut h), &ids, a, b).unwrap();
    assert!(done.enlarged);
    assert_eq!(
        Point::new(done.rect.min.x, done.rect.max.y),
        pt(100.0, 1100.0)
    );
    assert_eq!((done.count, done.moved), (12, 12));
    let r = boxes(&mut h, &ids);
    assert_inside(&done.rect, &r);
    assert_apart(&r, mil(10.0));
    assert!(done.text().contains("was enlarged"), "{}", done.text());
}

/// A locked component stays, is named, and the others go around it; with only locked ones selected nothing happens.
#[test]
fn a_locked_component_stays_and_is_gone_around() {
    let (mut h, _dir) = harness("locked");
    let ids = add_parts(&mut h, "C", &[(60.0, 60.0); 6], Side::Top);
    let keep = ComponentId(ids[2].0);
    // C3 sits in the middle of the rectangle and is locked
    let d = pt(250.0, 1000.0) - pt(200.0, 200.0);
    lb(&mut h).ed.move_by(&ids[2..3], d, "Move");
    lb(&mut h).ed.set_component_locked(keep, true);
    let (a, b) = (pt(100.0, 750.0), pt(400.0, 1100.0));
    let done = arrange(lb(&mut h), &ids, a, b).unwrap();
    assert_eq!(done.locked, vec!["C3".to_string()]);
    assert_eq!(done.count, 5);
    assert!(
        done.text().ends_with("locked, not moved: C3"),
        "{}",
        done.text()
    );
    assert_eq!(
        lb(&mut h).board().component(keep).unwrap().position,
        pt(250.0, 1000.0)
    );
    let r = boxes(&mut h, &ids);
    assert_apart(&r, mil(10.0));
    assert_inside(&done.rect, &r);
    let depth = lb(&mut h).ed.undo_depth();
    let e = arrange(lb(&mut h), &ids[2..3], a, b).unwrap_err();
    assert!(e.contains("locked"), "{e}");
    assert_eq!(lb(&mut h).ed.undo_depth(), depth);
}

/// An unselected component on the other board side does not block the place of an SMD part, one on the same side does.
#[test]
fn only_components_on_the_same_side_are_gone_around() {
    for (side, free) in [(Side::Bottom, true), (Side::Top, false)] {
        let (mut h, _dir) = harness(if free { "bottom" } else { "top" });
        let other = add_parts(&mut h, "B", &[(100.0, 100.0)], side);
        lb(&mut h)
            .ed
            .move_by(&other, pt(150.0, 1050.0) - pt(200.0, 200.0), "Move");
        let ids = add_parts(&mut h, "C", &[(40.0, 40.0)], Side::Top);
        arrange(lb(&mut h), &ids, pt(100.0, 800.0), pt(400.0, 1100.0)).unwrap();
        let (o, c) = (boxes(&mut h, &other)[0], boxes(&mut h, &ids)[0]);
        assert_eq!(space(&o, &c) < 0, free, "{side:?}: {o:?} {c:?}");
    }
}

/// The spacing is the gap of the Component Clearance rule that applies to the components.
#[test]
fn the_component_clearance_rule_gives_the_spacing() {
    let (mut h, _dir) = harness("gap");
    let ids = add_parts(&mut h, "C", &[(40.0, 40.0); 4], Side::Top);
    lb(&mut h).ed.edit_with("Rule", |b| {
        let raw = tr_model::rule_factory::factory_record(24)
            .expect("the factory rule")
            .split('|')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let id = b.add_rule_record(Some(24), raw);
        for (k, v) in [("NAME", "Gap"), ("ENABLED", "TRUE"), ("PRIORITY", "1")] {
            b.set_rule_param(id, k, v);
        }
        b.set_rule_param(id, "SCOPE1EXPRESSION", "All");
        b.set_rule_param(id, "SCOPE2EXPRESSION", "All");
        assert!(b.set_rule_param(id, "GAP", "50mil"));
    });
    let done = arrange(lb(&mut h), &ids, pt(100.0, 600.0), pt(600.0, 1100.0)).unwrap();
    assert!(!done.enlarged);
    let r = boxes(&mut h, &ids);
    assert_apart(&r, mil(50.0));
    assert!(
        space(&r[0], &r[1]) < mil(50.0) + mm(0.2),
        "not wider than the rule and the grid ask for"
    );
}

/// Hundreds of components of mixed sizes from a tiny rectangle: all placed, none overlaps.
#[test]
fn many_components_are_arranged_without_an_overlap() {
    let (mut h, _dir) = harness("many");
    let sizes: Vec<(f64, f64)> = (0..600)
        .map(|k| (20.0 + (k % 7) as f64 * 15.0, 20.0 + (k % 5) as f64 * 12.0))
        .collect();
    let ids = add_parts(&mut h, "R", &sizes, Side::Top);
    let done = arrange(lb(&mut h), &ids, pt(100.0, 1090.0), pt(110.0, 1100.0)).unwrap();
    assert_eq!(done.count, 600);
    let r = boxes(&mut h, &ids);
    assert_inside(&done.rect, &r);
    assert_apart(&r, mil(10.0));
}

/// `n` components of mixed small sizes that stay, on a dense 100 mil pitch over the place of the rectangle.
fn add_dense_field(h: &mut Harness<'static, TracetiumApp>, n: usize) -> Vec<ObjectId> {
    let sizes: Vec<(f64, f64)> = (0..n)
        .map(|k| (50.0 + (k % 4) as f64 * 9.0, 50.0 + (k % 3) as f64 * 11.0))
        .collect();
    let ids = add_parts(h, "F", &sizes, Side::Top);
    let moves: Vec<_> = ids.clone();
    lb(h).ed.edit_with("Field", |b| {
        for (k, id) in moves.iter().enumerate() {
            let at = pt((k % 45) as f64 * 100.0, 1100.0 - (k / 45) as f64 * 100.0);
            b.translate(*id, at - pt(200.0, 200.0));
        }
    });
    ids
}

/// Arrange 2000 components among 2000 that stay: the window, the first one that stays, the number placed and the time.
fn arrange_among_thousands() -> (
    Harness<'static, TracetiumApp>,
    ObjectId,
    usize,
    std::time::Duration,
) {
    let (mut h, _dir) = harness("dense");
    let field = add_dense_field(&mut h, 2000);
    let sizes: Vec<(f64, f64)> = (0..2000)
        .map(|k| (20.0 + (k % 97) as f64, 20.0 + (k % 41) as f64))
        .collect();
    let ids = add_parts(&mut h, "R", &sizes, Side::Top);
    let t = std::time::Instant::now();
    let done = arrange(lb(&mut h), &ids, pt(100.0, 1090.0), pt(110.0, 1100.0)).unwrap();
    (h, field[0], done.count, t.elapsed())
}

/// 2000 components among 2000 that stay: a place is found and nothing overlaps.
#[test]
fn thousands_of_components_go_around_thousands() {
    let (mut h, first, count, _) = arrange_among_thousands();
    assert_eq!(count, 2000);
    let b = lb(&mut h).board();
    let mut all: Vec<Rect> = Vec::new();
    for p in b.pads().iter() {
        let id = p.component.map(ObjectId::from);
        if id.is_some_and(|i| i.0 >= first.0) {
            all.push(p.bbox());
        }
    }
    assert_eq!(all.len(), 4000);
    all.sort_by_key(|r| r.min.x);
    for (i, a) in all.iter().enumerate() {
        for c in all[i + 1..].iter().take_while(|c| c.min.x < a.max.x) {
            assert!(space(a, c) >= -300, "{a:?} {c:?}");
        }
    }
}

/// The window does not hang meanwhile (the time limit is wide: the first version needed minutes).
#[test]
fn timing_thousands_of_components_go_around_thousands_in_a_short_time() {
    let (_, _, count, took) = arrange_among_thousands();
    assert_eq!(count, 2000);
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
}

/// A very thin rectangle grows on its short side first: it stays as long as drawn instead of growing to metres.
#[test]
fn a_thin_rectangle_grows_on_its_short_side_first() {
    let (mut h, _dir) = harness("thin");
    let ids = add_parts(&mut h, "C", &[(60.0, 40.0); 50], Side::Top);
    for (b, long) in [
        (
            pt(1100.0, 1099.0),
            (Rect::width as fn(&Rect) -> Coord, 1000.0),
        ),
        (
            pt(101.0, 100.0),
            (Rect::height as fn(&Rect) -> Coord, 1000.0),
        ),
    ] {
        let done = arrange(lb(&mut h), &ids, pt(100.0, 1100.0), b).unwrap();
        assert!(done.enlarged);
        assert_eq!(long.0(&done.rect), mil(long.1), "{:?}", done.rect);
        let r = boxes(&mut h, &ids);
        assert_inside(&done.rect, &r);
        assert_apart(&r, mil(10.0));
    }
}

/// Reaching beyond the board shape is said in Messages; needing more than the largest allowed side is refused and
/// changes nothing.
#[test]
fn an_enlargement_beyond_the_board_is_said_and_a_huge_one_refused() {
    let (mut h, _dir) = harness("limit");
    let ids = add_parts(&mut h, "C", &[(400.0, 400.0); 12], Side::Top);
    let (a, b) = (pt(1000.0, 500.0), pt(1100.0, 600.0));
    let done = arrange(lb(&mut h), &ids, a, b).unwrap();
    assert!(done.beyond_board);
    assert!(
        done.text().contains("reaches beyond the board shape"),
        "{}",
        done.text()
    );
    let big = add_parts(&mut h, "G", &[(35000.0, 35000.0); 3], Side::Top);
    let depth = lb(&mut h).ed.undo_depth();
    let e = arrange(lb(&mut h), &big, a, b).unwrap_err();
    assert!(e.contains("sides up to 1000 mm"), "{e}");
    assert_eq!(lb(&mut h).ed.undo_depth(), depth);
}

/// Nine parts that need about 700 mm (the board's own two components are in the way) fit from every start size: doubling the drawn one may step over the largest
/// allowed size, which is then tried itself.
#[test]
fn the_largest_allowed_rectangle_is_tried_before_refusing() {
    let (mut h, _dir) = harness("largest");
    let ids = add_parts(&mut h, "G", &[(9000.0, 9000.0); 9], Side::Top);
    for start in [100.0, 130.0, 170.0] {
        let b = pt(100.0 + start, 1100.0 - start);
        let done = arrange(lb(&mut h), &ids, pt(100.0, 1100.0), b).unwrap();
        assert!(
            done.rect.width() < mm(750.0),
            "from {start} mil: {:?}",
            done.rect
        );
    }
}
