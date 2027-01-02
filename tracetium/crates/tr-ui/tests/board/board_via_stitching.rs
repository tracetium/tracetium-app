//! Tools › Via Stitching: which vias fit, measured again here with plain distances; the design rule check after it;
//! the window, undo, the group and what is left of it after saving.

use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions};
use tr_model::pcb::{KeepoutGeom, KeepoutRestrict, PourSettings, RegionKind};
use tr_model::shape::{Contour, Shape};
use tr_model::units::Rect;
use tr_model::{
    mm, Board, BoardBuilder, Hole, Layer, NetId, ObjectId, PadShape, Point, RuleKind, Scope,
};
use tr_ui::palette::{PaletteCmd, PaletteItem};
use tr_ui::via_stitching::plan::{add, plan, Options, Plan, IN_PLANE, OFF_BOARD, ON_PAD};
use tr_ui::TracetiumApp;

const LAST: u8 = 3;
const CLEARANCE: f64 = 0.25;
const HOLES: f64 = 0.4;
const EDGE: f64 = 0.5;
/// Results this close to a limit (mm) are not compared: the check has a tolerance with tests of its own.
const UNSURE: f64 = 0.004;

struct Rng(u64);

impl Rng {
    /// A length in mm between `from` and `to`, in steps of 0.01.
    fn mm(&mut self, from: f64, to: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let steps = ((to - from) * 100.0) as u64;
        from + ((self.0 >> 11) % steps) as f64 / 100.0
    }
}

type P = (f64, f64);

/// All points within `r` of the segment `a`–`b`, on the layers `from..=to`, mm.
struct Rod {
    a: P,
    b: P,
    r: f64,
    /// Radius of the hole in the middle, 0 = none.
    hole: f64,
    gnd: bool,
    pad: bool,
}

fn to_segment(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = match len2 {
        0.0 => 0.0,
        _ => (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0),
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// How deep `p` is inside the rings (mm); negative outside.
fn depth(p: P, rings: &[Vec<P>]) -> f64 {
    let (mut inside, mut near) = (false, f64::INFINITY);
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            near = near.min(to_segment(p, *a, b));
            if (a.1 > p.1) != (b.1 > p.1) {
                let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
                inside ^= x > p.0;
            }
        }
    }
    if inside {
        near
    } else {
        -near
    }
}

fn mm_of(p: Point) -> P {
    (p.x as f64 / 1e8, p.y as f64 / 1e8)
}

fn at(p: P) -> Point {
    Point::mm(p.0, p.1)
}

fn round(d: f64) -> PadShape {
    let kind = tr_model::PadShapeKind::Round;
    let (size_x, size_y, offset) = (mm(d), mm(d), Point::ORIGIN);
    PadShape::Simple {
        kind,
        size_x,
        size_y,
        offset,
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x0, y0), Point::mm(x1, y1)))
}

fn rules(b: &mut BoardBuilder) {
    let all = || (Scope::All, Scope::All);
    for (name, kind) in [
        ("gap", RuleKind::Clearance { gap: mm(CLEARANCE) }),
        ("holes", RuleKind::HoleToHoleClearance { gap: mm(HOLES) }),
        ("edge", RuleKind::BoardOutlineClearance { gap: mm(EDGE) }),
    ] {
        b.add_rule(name, 1, all().0, all().1, kind);
    }
}

/// 40 × 30 mm, four layers, GND poured on the outer two, other things at random on all of them.
fn random_board(seed: u64) -> (Board, NetId, Vec<Rod>) {
    let mut r = Rng(seed * 7919 + 1);
    let mut b = BoardBuilder::new(LAST + 1, 0);
    b.outline(rect(0.0, 0.0, 40.0, 30.0));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    rules(&mut b);
    let mut rods = Vec::new();
    let place = |r: &mut Rng| (r.mm(2.0, 38.0), r.mm(2.0, 28.0));
    for i in 0..14u8 {
        let (a, w) = (place(&mut r), 0.2);
        let e = (r.mm(2.0, 38.0), a.1 + r.mm(-3.0, 3.0));
        b.add_track(
            Layer::Copper(i % (LAST + 1)),
            at(a),
            at(e),
            mm(w),
            Some(sig),
        );
        rods.push((a, e, w / 2.0, 0.0, false, false));
    }
    for i in 0..24 {
        let (p, net) = (place(&mut r), if i % 2 == 0 { gnd } else { sig });
        let (d, hole) = (1.4, 0.8);
        match i % 3 {
            0 => drop(b.add_via(at(p), mm(d), mm(hole), Some(net))),
            1 => {
                let drill = Hole::round(mm(hole), true);
                b.add_th_pad(None, "1", at(p), round(d), drill, Some(net));
            }
            _ => {
                let side = Layer::Copper(if i % 4 < 2 { 0 } else { LAST });
                b.add_smd_pad(None, "1", at(p), side, round(d), Some(net));
            }
        }
        let hole = if i % 3 == 2 { 0.0 } else { hole / 2.0 };
        rods.push((p, p, d / 2.0, hole, net == gnd, true));
    }
    for l in [0, LAST] {
        let area = rect(-1.0, -1.0, 41.0, 31.0);
        let set = PourSettings::default();
        b.add_polygon("GND", Layer::Copper(l), area, Some(gnd), set);
    }
    pour(&mut b);
    let rods = rods.into_iter().map(|(a, b, r, hole, gnd, pad)| Rod {
        a,
        b,
        r,
        hole,
        gnd,
        pad,
    });
    (b.build(), gnd, rods.collect())
}

fn pour(b: &mut BoardBuilder) {
    let mut g = tr_geom::model::from_model(b.board());
    let rule = tr_geom::model::ModelClearance::new(b.board());
    tr_geom::model::pour_all(&mut g, b, &rule);
}

fn options(net: NetId, pitch: f64) -> Options {
    Options {
        net,
        layers: BTreeSet::from([0, LAST]),
        pitch: mm(pitch),
        offset_rows: false,
        diameter: mm(0.6),
        hole: mm(0.3),
        inside: None,
    }
}

fn run(b: &Board, o: &Options) -> Plan {
    plan(b, o, &AtomicBool::new(false)).unwrap().unwrap()
}

/// What the check finds, without the names of objects.
fn violations(b: &Board) -> Vec<String> {
    let all = BatchOptions {
        stop_after: 0,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &all, &AtomicBool::new(false), &mut |_| ());
    let rows = r.violations.iter();
    let mut rows: Vec<String> = rows.map(|v| format!("{} {:?}", v.message, v.at)).collect();
    rows.sort();
    rows
}

fn placed(b: &Board, o: &Options, p: &Plan) -> BoardBuilder {
    let mut e = BoardBuilder::from_board(b.clone());
    add(&mut e, o, &p.at);
    e
}

/// The fills of the pours on `layer` as rings in mm.
fn fills(b: &Board, layer: u8) -> Vec<Vec<Vec<P>>> {
    let on = b
        .polygons()
        .iter()
        .filter(|p| p.layer == Layer::Copper(layer));
    let shapes = on.flat_map(|p| p.fill.iter().flatten());
    let ring = |c: &Contour| c.flatten(100).into_iter().map(mm_of).collect::<Vec<P>>();
    let rings = |s: &Shape| {
        std::iter::once(&s.outer)
            .chain(&s.holes)
            .map(ring)
            .collect()
    };
    shapes.map(rings).collect()
}

#[test]
fn the_vias_are_those_that_plain_distances_allow() {
    let (mut fit, mut out) = (0, 0);
    for seed in 1..=12 {
        let (b, gnd, rods) = random_board(seed);
        let mut o = options(gnd, 1.3);
        o.offset_rows = seed % 2 == 0;
        let found = run(&b, &o);
        let found: BTreeSet<Point> = found.at.into_iter().collect();
        let copper = [fills(&b, 0), fills(&b, LAST)];
        let (r, h) = (0.3, 0.15);
        let mut grid = BTreeSet::new();
        for row in 0..24 {
            for column in -1..32 {
                let half = if o.offset_rows && row % 2 == 1 {
                    0.65
                } else {
                    0.0
                };
                let p = (column as f64 * 1.3 + half, row as f64 * 1.3);
                // the smallest distance to spare over all limits; below 0 = the via must not be there
                let mut spare = f64::INFINITY;
                for islands in &copper {
                    let deep = islands.iter().map(|i| depth(p, i) - r);
                    spare = spare.min(deep.fold(f64::NEG_INFINITY, f64::max));
                }
                let edge = p.0.min(40.0 - p.0).min(p.1).min(30.0 - p.1);
                spare = spare.min(edge - r - EDGE);
                for x in &rods {
                    let d = to_segment(p, x.a, x.b);
                    if !x.gnd {
                        spare = spare.min(d - x.r - r - CLEARANCE);
                    }
                    if x.pad {
                        spare = spare.min(d - x.r - r);
                    }
                    if x.hole > 0.0 {
                        spare = spare.min(d - x.hole - h - HOLES);
                    }
                }
                let p = tr_model::units::file_len;
                let q = Point::new(p(mm(column as f64 * 1.3 + half)), p(mm(row as f64 * 1.3)));
                grid.insert(q);
                if spare.abs() > UNSURE {
                    let has = found.contains(&q);
                    assert_eq!(has, spare > 0.0, "board {seed}, {q:?}: {spare} mm to spare");
                    *(if has { &mut fit } else { &mut out }) += 1;
                }
            }
        }
        assert!(
            found.is_subset(&grid),
            "board {seed}: a via beside the grid"
        );
    }
    assert!(fit > 1500 && out > 1500, "{fit} fit, {out} do not");
}

#[test]
fn the_check_finds_nothing_new_before_and_after_a_repour() {
    for seed in 1..=8 {
        let (b, gnd, _) = random_board(seed);
        let o = options(gnd, 0.9);
        let p = run(&b, &o);
        assert!(p.at.len() > 100);
        let before = violations(&b);
        let mut e = placed(&b, &o, &p);
        let new = |b: &Board| -> Vec<String> {
            let now = violations(b).into_iter();
            now.filter(|v| !before.contains(v)).collect()
        };
        assert_eq!(new(e.board()), Vec::<String>::new(), "board {seed}");
        pour(&mut e);
        assert_eq!(new(e.board()), Vec::<String>::new(), "board {seed} poured");
        // a second run finds every place taken
        assert_eq!(run(e.board(), &o).at, [], "board {seed} again");
    }
}

/// The point (mm) as the file can store it.
fn near(x: f64, y: f64) -> Point {
    let f = |v: f64| tr_model::units::file_len(mm(v));
    Point::new(f(x), f(y))
}

/// Two GND areas of 20 × 20 mm on two layers, nothing else.
fn plain_board() -> (BoardBuilder, NetId) {
    let mut b = BoardBuilder::new(LAST + 1, 0);
    b.outline(rect(0.0, 0.0, 20.0, 20.0));
    let gnd = b.net("GND");
    rules(&mut b);
    for l in [0, LAST] {
        let shape = Shape {
            outer: rect(1.0, 1.0, 19.0, 19.0),
            holes: Vec::new(),
        };
        b.add_region(Layer::Copper(l), shape, RegionKind::Copper, Some(gnd));
    }
    (b, gnd)
}

#[test]
fn the_grid_follows_the_origin_the_offset_and_the_selection() {
    let (mut b, gnd) = plain_board();
    let mut o = options(gnd, 2.0);
    let all = run(b.board(), &o);
    assert_eq!((all.at.len(), all.left()), (81, 0));
    b.origin(Point::mm(0.5, 0.5));
    let moved = run(b.board(), &o).at;
    let grid: Vec<Point> = (0..9).map(|i| near(0.5 + 2.0 * i as f64, 2.5)).collect();
    assert!(grid[1..].iter().all(|p| moved.contains(p)), "{moved:?}");
    b.origin(Point::ORIGIN);
    o.offset_rows = true;
    let offset = run(b.board(), &o).at;
    let row = |y: f64| -> Vec<i64> {
        let row = offset.iter().filter(|p| p.y == near(0.0, y).y);
        row.map(|p| (p.x + 500) / mm(1.0)).collect()
    };
    assert_eq!(row(2.0), [3, 5, 7, 9, 11, 13, 15, 17]);
    assert_eq!(row(4.0), [2, 4, 6, 8, 10, 12, 14, 16, 18]);
    // a small fill inside: only there
    let (lo, hi) = (Point::mm(3.0, 3.0), Point::mm(9.0, 9.0));
    let small = b.add_fill(Layer::Copper(0), lo, hi, 0.0, Some(gnd));
    o.offset_rows = false;
    o.inside = Some(vec![small.into()]);
    assert_eq!(run(b.board(), &o).at.len(), 9);
    // no copper on a third layer
    o.layers.insert(1);
    assert_eq!(run(b.board(), &o), Plan::default());
}

#[test]
fn pads_cutouts_keepouts_and_the_other_new_vias_are_kept_clear() {
    let (mut b, gnd) = plain_board();
    let o = options(gnd, 2.0);
    let gone = |b: &Board, p: Point| !run(b, &o).at.contains(&p);
    let (pad, hole, zone) = (near(4.0, 4.0), near(10.0, 10.0), near(16.0, 4.0));
    for p in [pad, hole, zone] {
        assert!(!gone(b.board(), p));
    }
    // a pad of the same net: solder would run into the via
    b.add_smd_pad(None, "1", pad, Layer::Copper(LAST), round(1.0), Some(gnd));
    b.add_cutout(rect(9.5, 9.5, 10.5, 10.5));
    b.add_keepout(
        tr_model::LayerSet::One(Layer::Copper(0)),
        KeepoutGeom::Area(Shape {
            outer: rect(15.0, 3.0, 17.0, 5.0),
            holes: Vec::new(),
        }),
        KeepoutRestrict::default(),
    );
    let p = run(b.board(), &o);
    for x in [pad, hole, zone] {
        assert!(!p.at.contains(&x), "{x:?}");
    }
    assert_eq!(p.at.len(), 78);
    assert_eq!((p.left_out[ON_PAD], p.left_out[OFF_BOARD]), (1, 1));
    // holes closer than the rule wants: those between the others go
    let mut close = options(gnd, 0.65);
    close.inside = None;
    let p = run(b.board(), &close);
    let holes = "Hole To Hole Clearance";
    assert!(
        p.left_out[holes] > 100 && p.at.len() > 100,
        "{:?}",
        p.left_out
    );
    let far = |a: &Point, b: &Point| {
        let (a, b) = (mm_of(*a), mm_of(*b));
        (a.0 - b.0).hypot(a.1 - b.1) > 0.3 + HOLES - UNSURE
    };
    for (i, a) in p.at.iter().enumerate() {
        assert!(p.at[..i].iter().all(|b| far(a, b)));
    }
}

#[test]
fn planes_count_as_copper_and_other_planes_stay_whole() {
    let mut b = BoardBuilder::new(4, 0);
    b.outline(rect(0.0, 0.0, 30.0, 30.0));
    let (gnd, _) = (b.net("GND"), b.net("VCC"));
    rules(&mut b);
    let mut st = tr_model::Stackup::simple(4, mm(1.6));
    for e in &mut st.entries {
        let tr_model::StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = e
        else {
            continue;
        };
        if let 1 | 2 = *index {
            *kind = tr_model::CopperKind::Plane;
            *plane_net = Some(if *index == 1 { "GND" } else { "VCC" }.into());
        }
    }
    b.stackup(st);
    let (lo, hi) = (Point::mm(5.0, 5.0), Point::mm(25.0, 25.0));
    b.add_fill(Layer::Copper(0), lo, hi, 0.0, Some(gnd));
    let mut o = options(gnd, 1.2);
    o.layers = BTreeSet::from([0, 1]);
    let p = run(b.board(), &o);
    assert!(
        p.at.len() > 60 && p.left_out[IN_PLANE] > 60,
        "{:?}",
        p.left_out
    );
    let before = violations(b.board());
    let now = violations(placed(b.board(), &o, &p).board());
    let new: Vec<&String> = now.iter().filter(|v| !before.contains(v)).collect();
    assert_eq!(new, Vec::<&String>::new());
    // copper that reaches beyond the planes, which end before the board edge
    let (lo, hi) = (Point::mm(0.3, 0.3), Point::mm(29.7, 29.7));
    for l in [0, 3] {
        b.add_fill(Layer::Copper(l), lo, hi, 0.0, Some(gnd));
    }
    o.layers = BTreeSet::from([0, 3]);
    assert!(run(b.board(), &o).at.len() > p.at.len());
}

#[test]
fn numbers_that_make_no_sense_are_refused_with_a_reason() {
    let (b, gnd) = plain_board();
    let no = |change: fn(&mut Options)| {
        let mut o = options(gnd, 2.0);
        change(&mut o);
        plan(b.board(), &o, &AtomicBool::new(false)).unwrap_err()
    };
    assert!(no(|o| o.hole = o.diameter).contains("hole"));
    assert!(no(|o| o.pitch = o.diameter).contains("grid"));
    assert!(no(|o| o.layers = BTreeSet::from([0])).contains("two layers"));
    let tiny = no(|o| (o.pitch, o.diameter, o.hole) = (3000, 2000, 1000));
    assert!(tiny.contains("larger grid"), "{tiny}");
}

#[test]
#[ignore = "a time, run it alone in a release build"]
fn a_large_board_takes_seconds() {
    let mut e = BoardBuilder::from_board(tr_out::synth::synth_board(3, 4, 30_000));
    let gnd = e
        .board()
        .nets()
        .iter()
        .find(|n| n.name == "GND")
        .unwrap()
        .id;
    for l in [0, 3] {
        let area = rect(1.0, 1.0, 199.0, 149.0);
        let set = PourSettings::default();
        e.add_polygon("GND", Layer::Copper(l), area, Some(gnd), set);
    }
    pour(&mut e);
    let b = e.build();
    let t = std::time::Instant::now();
    let p = run(&b, &options(gnd, 2.5));
    println!("{} vias, {:?}, {:?}", p.at.len(), p.left_out, t.elapsed());
}

const DOC: &str = "Demo.PcbDoc";

/// The sample project with GND copper of 10 × 10 mm on both sides of a free corner of its board.
fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let id = std::thread::current().id();
    let name = format!("tr-ui-stitch-{tag}-{}-{id:?}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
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

fn editor<'h>(h: &'h mut Harness<'static, TracetiumApp>) -> &'h mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap()
}

fn on_grid(x: f64, y: f64) -> Point {
    let at = |v: f64| tr_model::units::file_len(mm(v));
    Point::new(at(x), at(y))
}

/// GND copper on the first and the last layer from `left` to `right` (mm).
fn copper(h: &mut Harness<'static, TracetiumApp>, left: f64, right: f64) -> Vec<ObjectId> {
    editor(h).edit_with("Copper", |b| {
        let gnd = b.net("GND");
        let last = b.board().copper_count() - 1;
        let (lo, hi) = (on_grid(left, 3.0), on_grid(right, 13.0));
        let fill = |l: u8| b.add_fill(Layer::Copper(l), lo, hi, 0.0, Some(gnd)).into();
        [0, last].map(fill).to_vec()
    })
}

fn menu(h: &mut Harness<'static, TracetiumApp>, command: &str) {
    for label in ["Tools", "Via Stitching"] {
        h.get_by_label_contains(label).click();
        h.run();
    }
    h.get_by_label(command).click();
    h.run();
}

fn wait(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    for _ in 0..400 {
        if h.query_by_label(label).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    panic!("no {label}");
}

fn stitches(h: &mut Harness<'static, TracetiumApp>) -> usize {
    let b = &editor(h).board;
    let far = |v: &&tr_model::Via| v.position.x > mm(16.0) && v.position.y < mm(13.0);
    b.vias().iter().filter(far).count()
}

#[test]
fn the_window_shows_the_vias_first_and_the_group_goes_away_as_one() {
    let (mut h, _dir) = harness("group");
    let fills = copper(&mut h, 16.0, 26.0);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), fills);
    h.run();
    menu(&mut h, "Add Stitching Vias…");
    wait(&mut h, "12 vias fit.");
    h.step();
    let shown = tr_ui::via_stitching::previewed(&h.ctx, DOC);
    assert_eq!((shown, stitches(&mut h)), (12, 0));
    // another option counts again
    h.get_by_label("Offset every second row").click();
    h.step();
    wait(&mut h, "Place 11 Vias");
    h.get_by_label("Place 11 Vias").click();
    h.run();
    assert_eq!(stitches(&mut h), 11);
    assert!(h.query_by_label("Place 11 Vias").is_none());
    assert_eq!(tr_ui::via_stitching::previewed(&h.ctx, DOC), 0);
    let said = h.state().messages.last().unwrap().clone();
    assert!(said.contains("11 vias of GND placed"), "{said}");
    assert!(said.contains("ordinary vias"), "{said}");
    // one step back and forth
    assert!(editor(&mut h).undo());
    assert_eq!(stitches(&mut h), 0);
    assert!(editor(&mut h).redo());
    // a moved via is no longer one of the group; saving does not end it
    let one = editor(&mut h).board.vias().iter().last().unwrap().id;
    editor(&mut h).move_by(&[one.into()], Point::mil(5.0, 0.0), "Move");
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    h.run();
    menu(&mut h, "Remove Stitching Vias");
    assert_eq!(stitches(&mut h), 1);
    let said = "Remove Stitching Vias: 10 vias of GND removed";
    assert_eq!(h.state().messages.last().unwrap(), said);
    assert!(editor(&mut h).undo());
    assert_eq!(stitches(&mut h), 11);
}

#[test]
fn the_commands_say_why_they_cannot_run() {
    let (mut h, _dir) = harness("why");
    let command = || PaletteItem::Command(PaletteCmd::AddStitchingVias);
    let ctx = h.ctx.clone();
    h.state_mut().run_palette(&ctx, command());
    let said = h.state().messages.last().unwrap().clone();
    assert!(said.contains("copper areas on two layers"), "{said}");
    for label in ["Tools", "Via Stitching"] {
        h.get_by_label_contains(label).click();
        h.run();
    }
    for label in ["Add Stitching Vias…", "Remove Stitching Vias"] {
        let item = h.get_by_label(label);
        assert!(item.accesskit_node().is_disabled(), "{label}");
    }
    let mut empty = TracetiumApp::new();
    empty.run_palette(&ctx, command());
    let said = empty.messages.last().unwrap();
    assert!(said.contains("Open a board first"), "{said}");
}

#[test]
fn a_group_of_several_is_chosen_by_a_selected_via_and_ends_with_the_project() {
    let (mut h, dir) = harness("two");
    let place = |h: &mut Harness<'static, TracetiumApp>, left: f64, right: f64, label: &str| {
        let fills = copper(h, left, right);
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(DOC.into(), fills);
        h.run();
        menu(h, "Add Stitching Vias…");
        wait(h, label);
        h.get_by_label(label).click();
        h.run();
    };
    place(&mut h, 16.0, 20.5, "Place 3 Vias");
    let first = stitches(&mut h);
    place(&mut h, 21.0, 26.0, "Place 6 Vias");
    let both = stitches(&mut h);
    assert_eq!((first, both), (3, 9));
    let id = editor(&mut h).board.vias().iter().last().unwrap().id;
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), vec![id.into()]);
    h.run();
    menu(&mut h, "Remove Stitching Vias");
    assert_eq!(stitches(&mut h), first);
    // opened again, they are ordinary vias
    let app = h.state_mut();
    app.project.as_mut().unwrap().save_board(DOC).unwrap();
    app.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    app.open_document(DOC);
    h.run();
    assert_eq!(stitches(&mut h), first);
    h.get_by_label_contains("Tools").click();
    h.run();
    h.get_by_label_contains("Via Stitching").click();
    h.run();
    let item = h.get_by_label("Remove Stitching Vias");
    assert!(item.accesskit_node().is_disabled());
}
