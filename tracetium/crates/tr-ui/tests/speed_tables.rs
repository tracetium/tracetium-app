//! Speed tables: how long a board and a sheet of a given size take to read, to draw for the first time, to draw
//! again when zoomed in, to save after one edit and (board) to check against the design rules.
//!
//! The documents are made in code, so the table can be repeated anywhere. A plain test run takes the small sizes once
//! and only looks at the results, never at the times: a time limit belongs to the `timing_*` tests. The table:
//!
//! ```text
//! TR_SPEED_TABLES=full cargo test --release -p tr-ui --test speed_tables -- --nocapture --test-threads=1
//! ```
//!
//! What a row measures:
//! - read: the file from its bytes to the model
//! - first draw: the model to the triangles of the first frame, everything in the window (a board: with its scene);
//!   every run starts without laid-out texts, which egui keeps from one frame to the next
//! - whole view: the next frames of the same view
//! - zoomed in: a frame of a window a tenth of the document wide, in its middle
//! - pointer …: View › Cursor Information and Highlight Net Under Cursor with a pour over the bottom side: the work the
//!   first move after an edit does once, a move, and the frame with the net of the pour bright
//! - highlight, masked result: the bright copy of the poured net (Ctrl + click, or the pointer) and of the pour (Find
//!   Similar Objects), made once
//! - after an edit …: the scene again after one object moved that leaves the pour alone, all of it anew and with the
//!   pour of the scene before
//! - pour the bottom side, scene after it: Repour of a pour over the bottom side, and the scene with its new copper
//! - open, poured: that board from the bytes of its file to its scene
//! - save: the whole file again after one object moved
//! - rule check: Tools › Design Rule Check with its default options
use egui::{Context, LayerId, Painter, Pos2};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tr_model::sch::{SchKind, Sheet};
use tr_model::units::{mil, Point, Rect};
use tr_model::{Board, BoardBuilder, Contour, Layer, Side, SourceLink, TextRole};
use tr_render::view::View;

/// Objects of one cell of the board: a part with two pads and two texts and a silkscreen line, four tracks and a via.
const BOARD_CELL: usize = 10;
/// Records of one cell of the sheet: a part, its body, two pins, two texts, a wire and a net label.
const SHEET_CELL: usize = 8;
/// Least and most runs of one measurement, and the time after which no further one starts.
const RUNS: (usize, usize) = (5, 50);
const TIME_FOR_ONE: Duration = Duration::from_secs(10);

fn full() -> bool {
    std::env::var("TR_SPEED_TABLES").is_ok_and(|v| v == "full")
}

/// The times of one measurement in ms.
struct Times(Vec<f64>);

impl Times {
    /// Run `f` often enough for a p95 (once in a plain test run) and hand out its last result.
    fn of<T>(mut f: impl FnMut() -> T) -> (Times, T) {
        Self::after(|| (), |()| f())
    }

    /// As `of`, with something new for every run that `prepare` makes outside the measured time.
    fn after<P, T>(prepare: impl Fn() -> P, mut f: impl FnMut(&P) -> T) -> (Times, T) {
        let start = Instant::now();
        let mut ms = Vec::new();
        loop {
            let p = prepare();
            let t = Instant::now();
            let r = std::hint::black_box(f(&p));
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
            let n = ms.len();
            if !full() || n >= RUNS.1 || (n >= RUNS.0 && start.elapsed() > TIME_FOR_ONE) {
                return (Times(ms), r);
            }
        }
    }

    /// The smallest time that `percent` of the runs do not exceed (nearest rank).
    fn percentile(&self, percent: usize) -> f64 {
        let mut v = self.0.clone();
        v.sort_by(f64::total_cmp);
        v[(v.len() * percent).div_ceil(100).max(1) - 1]
    }
}

/// One table; printed row by row, so a long run shows where it is.
struct Table {
    what: &'static str,
}

impl Table {
    fn new(what: &'static str) -> Self {
        println!(
            "\n| {what} | objects | step | runs | p50 ms | p95 ms |\n|---|---:|---|---:|---:|---:|"
        );
        Table { what }
    }
    fn row(&self, objects: usize, step: &str, t: &Times) {
        println!(
            "| {} | {objects} | {step} | {} | {:.2} | {:.2} |",
            self.what,
            t.0.len(),
            t.percentile(50),
            t.percentile(95)
        );
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-speed-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// `n` objects or a few more in square cells of 200 mil: pads 100 mil apart, tracks 8 mil wide on both sides, no two
/// nets closer than the default clearance.
fn board(n: usize) -> Board {
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Speed", &blank).unwrap();
    let mut b = BoardBuilder::from_board(b);
    let library = tmp("Speed.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&library).unwrap();
    let part = tr_io_refeda::pcblib::read_pcblib(&library).unwrap()[0].placed("Speed.PcbLib");
    let _ = std::fs::remove_file(&library);
    let cells = n.div_ceil(BOARD_CELL);
    let side = (cells as f64).sqrt().ceil() as usize;
    let edge = 200.0 * side as f64 + 100.0;
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::new(mil(edge), mil(edge)),
    )));
    let (top, bottom) = (Layer::Copper(0), Layer::Copper(1));
    for i in 0..cells {
        let (x, y) = (
            100.0 + 200.0 * (i % side) as f64,
            100.0 + 200.0 * (i / side) as f64,
        );
        let p = |dx: f64, dy: f64| Point::new(mil(x + dx), mil(y + dy));
        // every 100th cell starts a pair of nets: a few names with many objects each, like supplies and buses
        let (na, nb) = (
            b.net(&format!("A{}", i / 100)),
            b.net(&format!("B{}", i / 100)),
        );
        let name = format!("R{}", i + 1);
        let c = b.add_component_copy(&part.component, &part.parts);
        b.set_footprint_records(c, part.records.clone());
        let m = b.component_mut(c).unwrap();
        (m.designator, m.comment) = (name.clone(), "10k".into());
        m.source = Some(SourceLink {
            footprint_library: m.library.clone(),
            ..SourceLink::default()
        });
        let pads: Vec<_> = b.board().pads_of(c).map(|p| p.id).collect();
        for (id, net) in pads.into_iter().zip([na, nb]) {
            b.pad_mut(id).unwrap().net = Some(net);
        }
        let silk = Layer::Overlay(Side::Top);
        for (role, text, dy) in [
            (TextRole::Designator, name.as_str(), 30.0),
            (TextRole::Comment, "10k", -45.0),
        ] {
            let at = Point::new(mil(-20.0), mil(dy));
            let id = b.add_text(silk, at, mil(20.0), text);
            let t = b.text_mut(id).unwrap();
            (t.component, t.role) = (Some(c), role);
        }
        b.translate(c, p(0.0, 0.0));
        let w = mil(8.0);
        b.add_track(top, p(-30.0, 0.0), p(-30.0, 60.0), w, Some(na));
        b.add_track(top, p(-30.0, 60.0), p(40.0, 60.0), w, Some(na));
        b.add_track(top, p(30.0, 0.0), p(30.0, -60.0), w, Some(nb));
        b.add_via(p(30.0, -60.0), mil(24.0), mil(12.0), Some(nb));
        b.add_track(bottom, p(30.0, -60.0), p(-40.0, -60.0), w, Some(nb));
    }
    b.build()
}

/// The objects of a board that are counted: what its user placed.
fn count(b: &Board) -> usize {
    b.pads().len() + b.tracks().len() + b.vias().len() + b.texts().len()
}

/// `n` records or a few more in cells of 1000 × 600 mil, 40 cells side by side at most.
fn sheet_records(n: usize) -> Vec<String> {
    let cells = n.div_ceil(SHEET_CELL);
    let side = ((cells as f64).sqrt().ceil() as usize).min(40);
    let mut r = Vec::new();
    for i in 0..cells {
        let (x, y) = (50 + 100 * (i % side), 50 + 60 * (i / side));
        let owner = r.len() + 1; // record 0 is the sheet
        r.push(format!("|RECORD=1|Location.X={x}|Location.Y={y}|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=S{i:07}"));
        r.push(format!("|RECORD=14|OwnerIndex={owner}|OwnerPartId=1|Location.X={}|Location.Y={}|Corner.X={}|Corner.Y={}|Color=128|AreaColor=11599871|IsSolid=T", x - 10, y - 4, x + 10, y + 4));
        r.push(format!("|RECORD=2|OwnerIndex={owner}|OwnerPartId=1|Location.X={}|Location.Y={y}|PinLength=10|PinConglomerate=34|Electrical=4|Designator=1|Name=A", x - 10));
        r.push(format!("|RECORD=2|OwnerIndex={owner}|OwnerPartId=1|Location.X={}|Location.Y={y}|PinLength=10|PinConglomerate=32|Electrical=4|Designator=2|Name=B", x + 10));
        r.push(format!("|RECORD=34|OwnerIndex={owner}|Location.X={}|Location.Y={}|Text=R{}|Name=Designator|Color=8388608|FontID=1", x - 10, y + 6, i + 1));
        r.push(format!("|RECORD=41|OwnerIndex={owner}|Location.X={}|Location.Y={}|Text=10k|Name=Comment|Color=8388608|FontID=1", x - 10, y - 14));
        r.push(format!(
            "|RECORD=27|LocationCount=3|X1={0}|Y1={y}|X2={1}|Y2={y}|X3={1}|Y3={2}|Color=8388608",
            x + 20,
            x + 40,
            y + 20
        ));
        r.push(format!(
            "|RECORD=25|Location.X={}|Location.Y={}|Text=N{i}|Color=8388608|FontID=1",
            x + 40,
            y + 20
        ));
    }
    r
}

/// A window of 1600 × 1000 points that shows `r`.
fn window(r: Rect) -> View {
    let size = egui::vec2(1600.0, 1000.0);
    let mut v = View::new(egui::Rect::from_min_size(Pos2::ZERO, size));
    v.fit(r, 0.0);
    v
}

/// The middle tenth of `r`.
fn middle(r: Rect) -> Rect {
    let (c, d) = (r.center(), Point::new(r.width() / 20, r.height() / 20));
    Rect::new(c - d, c + d)
}

/// One frame: the drawing list of `paint` and its triangles. Returns how many there are.
fn frame(ctx: &Context, paint: impl Fn(&Painter)) -> usize {
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        paint(&ui.ctx().layer_painter(LayerId::background()));
    });
    out.textures_delta.clear();
    ctx.tessellate(out.shapes, out.pixels_per_point)
        .iter()
        .map(|p| match &p.primitive {
            egui::epaint::Primitive::Mesh(m) => m.indices.len() / 3,
            egui::epaint::Primitive::Callback(_) => 0,
        })
        .sum()
}

/// A context whose fonts are ready and that has no text of a document laid out yet: the first frame of a program pays
/// for the fonts once, not for the document.
fn context() -> Context {
    let ctx = Context::default();
    frame(&ctx, |p| {
        let font = egui::FontId::proportional(12.0);
        p.text(
            Pos2::ZERO,
            egui::Align2::LEFT_TOP,
            "R1",
            font,
            egui::Color32::WHITE,
        );
    });
    ctx
}

/// What the pointer adds to a frame, on `b` with a poured net that has a hole for every via.
fn pointer_rows(table: &Table, n: usize, b: &Board, view: &View) {
    use tr_render::{board::paint_board, board_hover, board_part};
    let mut e = BoardBuilder::from_board(b.clone());
    let net = e.net("GND");
    let mut copper = tr_model::Shape::new(b.outline().clone());
    copper.holes = (b.vias().iter())
        .map(|v| Contour::circle(v.position, v.diameter / 2 + mil(8.0)))
        .collect();
    let pour = e.add_polygon(
        "GND",
        Layer::Copper(1),
        b.outline().clone(),
        Some(net),
        Default::default(),
    );
    e.polygon_mut(pour).unwrap().fill = Some(vec![copper]);
    let b = e.build();
    let (t, index) = Times::of(|| board_hover::HoverIndex::new(&b));
    table.row(n, "pointer, first move", &t);
    let c = b.outline().bbox().center();
    let at = Point::new(c.x / mil(200.0) * mil(200.0), c.y / mil(200.0) * mil(200.0));
    let find = || {
        let hit = index.copper_at(&b, at, mil(1.0), &|_| true, None);
        (hit, index.component_at(at))
    };
    let (t, (hit, _)) = Times::of(find);
    table.row(n, "pointer, a move", &t);
    assert_eq!(hit.and_then(|h| h.net), Some(net));
    let scene = tr_render::board::build_scene(&b);
    let nets = [net].into();
    let (t, bright) = Times::of(|| board_part::net_scene(&b, Some(&scene), &nets));
    table.row(n, "highlight, a new net", &t);
    let ids = b.polygons().iter().map(|g| g.id.0).collect();
    let (t, _) = Times::of(|| board_part::id_scene(&b, Some(&scene), &ids));
    table.row(n, "masked result, new", &t);
    let mut e = BoardBuilder::from_board(b.clone());
    e.translate(b.texts().iter().next().unwrap().id, Point::new(mil(1.0), 0));
    let edited = e.build();
    let (t, anew) = Times::of(|| tr_render::board::build_scene(&edited));
    table.row(n, "after an edit, all anew", &t);
    let (t, kept) = Times::of(|| tr_render::board::rebuild_scene(&edited, &[], &scene, &[]).0);
    table.row(n, "after an edit", &t);
    for (a, k) in anew.layers.iter().zip(&kept.layers) {
        assert!(a.pos == k.pos && a.idx == k.idx);
    }
    let ctx = context();
    let mut triangles = [0; 2];
    for (k, step) in ["whole view, poured", "the same, net bright"]
        .into_iter()
        .enumerate()
    {
        let (t, all) = Times::of(|| {
            frame(&ctx, |p| {
                paint_board(p, view, &scene, &|_| true, None);
                if k == 1 {
                    let tint = tr_render::palette::PCB_HOVER_NET;
                    board_hover::paint_tint(p, view, &bright, &|_| true, tint);
                }
            })
        });
        table.row(n, step, &t);
        triangles[k] = all;
    }
    assert!(triangles[1] > triangles[0]);
}

/// A pour over the bottom side of `b`: poured by Repour, and in the file.
fn pour_rows(table: &Table, n: usize, b: &Board, blank: &[u8]) {
    let mut e = BoardBuilder::from_board(b.clone());
    let net = e.net("GND");
    let outline = b.outline().clone();
    // nothing on the board belongs to this net, so none of the copper is connected
    let how = tr_model::PourSettings {
        remove_dead_copper: false,
        ..Default::default()
    };
    e.add_polygon("GND", Layer::Copper(1), outline, Some(net), how);
    let bare = e.build();
    let (t, (poured, _)) = Times::of(|| tr_ui::repour(&bare, None));
    table.row(n, "pour the bottom side", &t);
    let holes = |b: &Board| -> usize {
        let fills = b.polygons().iter().flat_map(|g| g.fill.iter().flatten());
        fills.map(|s| s.holes.len()).sum()
    };
    assert!(holes(&poured) > n / 20, "{} holes", holes(&poured));
    let before = tr_render::board::build_scene(&bare);
    let (t, _) = Times::of(|| tr_render::board::rebuild_scene(&poured, &[], &before, &[]));
    table.row(n, "scene after it", &t);
    let path = tmp("Poured.PcbDoc");
    tr_io_refeda::pcbwrite::write_pcbdoc(&poured, blank, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let (t, (read, _)) = Times::of(|| {
        let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Poured", &bytes).unwrap();
        let scene = tr_render::board::build_scene(&b);
        (b, scene)
    });
    table.row(n, "open, poured", &t);
    assert_eq!(holes(&read), holes(&poured));
}

#[test]
fn board_speed_table() {
    let sizes: &[usize] = if full() {
        &[1_000, 10_000, 100_000]
    } else {
        &[1_000]
    };
    let table = Table::new("board");
    for &size in sizes {
        // the file as Save writes it: every object added to an empty board
        let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
        let path = tmp("Speed.PcbDoc");
        let made = board(size);
        tr_io_refeda::pcbwrite::write_pcbdoc(&made, &blank, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let n = count(&made);
        assert!(n >= size, "{n} objects");

        let (t, b) = Times::of(|| {
            tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Speed", &bytes)
                .unwrap()
                .0
        });
        table.row(n, "read", &t);
        assert_eq!(count(&b), n, "every object is read back");
        assert_eq!(b.components().len(), made.components().len());

        let ctx = context();
        let all = window(b.outline().bbox());
        let near = window(middle(b.outline().bbox()));
        let draw = |ctx: &Context, v: &View, scene: &tr_render::board::BoardScene| {
            frame(ctx, |p| {
                tr_render::board::paint_board(p, v, scene, &|_| true, None);
            })
        };
        let (t, triangles) = Times::after(context, |new| {
            draw(new, &all, &tr_render::board::build_scene(&b))
        });
        table.row(n, "first draw", &t);
        assert!(triangles > n, "{triangles} triangles");
        let scene = tr_render::board::build_scene(&b);
        let (t, _) = Times::of(|| draw(&ctx, &all, &scene));
        table.row(n, "whole view", &t);
        let (t, triangles) = Times::of(|| draw(&ctx, &near, &scene));
        table.row(n, "zoomed in", &t);
        assert!(triangles > 0);

        pointer_rows(&table, n, &b, &all);
        pour_rows(&table, n, &made, &blank);

        let mut e = BoardBuilder::from_board(b.clone());
        let id = b.tracks().iter().find(|t| t.net.is_some()).unwrap().id;
        let by = Point::new(mil(1.0), 0);
        e.translate(id, by);
        let to = b.track(id).unwrap().end + by;
        let edited = e.build();
        let (t, _) = Times::of(|| {
            tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &bytes, &path).unwrap();
        });
        table.row(n, "save", &t);
        let again = std::fs::read(&path).unwrap();
        let (again, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Speed", &again).unwrap();
        assert_eq!(count(&again), n);
        assert!(
            again.tracks().iter().any(|t| t.end == to),
            "the edit is saved"
        );

        let (t, r) = Times::of(|| {
            let opts = tr_check::batch::BatchOptions::default();
            let go = std::sync::atomic::AtomicBool::new(false);
            tr_check::batch::run_batch(&b, &opts, &go, &mut |_| {})
        });
        table.row(n, "rule check", &t);
        assert!(!r.cancelled);
        assert_eq!(r.kinds.get(&tr_check::ViolationKind::Clearance), None);
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn sheet_speed_table() {
    let sizes: &[usize] = if full() { &[100, 1_000, 5_000] } else { &[100] };
    let table = Table::new("sheet");
    for &size in sizes {
        let records = sheet_records(size);
        let path = tmp("Speed.SchDoc");
        let refs: Vec<&str> = records.iter().map(String::as_str).collect();
        tr_io_refeda::sample::write_schdoc_records(&path, &refs).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let n = records.len();
        assert!(n >= size);

        let (t, s) =
            Times::of(|| tr_io_refeda::schdoc::read_schdoc_bytes("Speed.SchDoc", &bytes).unwrap());
        table.row(n, "read", &t);
        assert_eq!(s.of_kind(SchKind::Component).count(), n / SHEET_CELL);

        let ctx = context();
        // the parts, not the paper: a large test sheet goes beyond it
        let used = s.live().filter(|o| o.kind == SchKind::Component);
        let mut area = Rect::new(Point::ORIGIN, Point::new(mil(1000.0), mil(1000.0)));
        for o in used {
            area.max.x = area.max.x.max(o.location.x + mil(500.0));
            area.max.y = area.max.y.max(o.location.y + mil(300.0));
        }
        let draw = |ctx: &Context, v: &View, s: &Sheet| {
            frame(ctx, |p| {
                tr_render::sheet::paint_sheet(p, v, s);
            })
        };
        let (t, triangles) = Times::after(context, |new| draw(new, &window(area), &s));
        table.row(n, "first draw", &t);
        assert!(triangles > n, "{triangles} triangles");
        let (t, _) = Times::of(|| draw(&ctx, &window(area), &s));
        table.row(n, "whole view", &t);
        let (t, triangles) = Times::of(|| draw(&ctx, &window(middle(area)), &s));
        table.row(n, "zoomed in", &t);
        assert!(triangles > 0);

        let mut ed = tr_edit::SheetEditor::new(s.clone());
        let wire = s.of_kind(SchKind::Wire).next().unwrap();
        let (id, was) = (wire.id, wire.points[0]);
        ed.move_by(&[id], Point::new(0, mil(10.0)), "Move");
        let (t, _) = Times::of(|| {
            tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&bytes), &path).unwrap();
        });
        table.row(n, "save", &t);
        let again = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
        assert_eq!(again.live().count(), s.live().count());
        assert_ne!(again.get(id).unwrap().points[0], was, "the edit is saved");
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn percentiles_are_measured_times() {
    let t = Times((1..=20).rev().map(f64::from).collect());
    assert_eq!((t.percentile(50), t.percentile(95)), (10.0, 19.0));
    let one = Times(vec![3.0]);
    assert_eq!((one.percentile(50), one.percentile(95)), (3.0, 3.0));
}
