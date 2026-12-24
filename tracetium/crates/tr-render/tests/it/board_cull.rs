//! QUEUE Q-445: a frame hands on only the copper near the window, and nothing that shows is missing. The expected
//! triangles come from the scene itself and an exact test "does this triangle reach into the window" that shares no
//! code with the painter.
use egui::{Color32, Context, LayerId, Mesh, Pos2, Rect, Shape as EShape};
use tr_model::layer::Layer;
use tr_model::shape::{Contour, Shape};
use tr_model::units::{mm, Point};
use tr_model::{Board, BoardBuilder, PadShape, RegionKind};
use tr_render::board::{build_scene, paint_board, paint_mono, BoardScene, LayerMesh};
use tr_render::view::View;

const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);
/// The canvas does not start at the corner of the program window.
const CANVAS: Rect = Rect {
    min: Pos2::new(210.0, 90.0),
    max: Pos2::new(1010.0, 690.0),
};

fn window(at: (f64, f64), px_per_mm: f64) -> View {
    let mut v = View::new(CANVAS);
    v.scale = px_per_mm / mm(1.0) as f64;
    v.center = (at.0 * mm(1.0) as f64, at.1 * mm(1.0) as f64);
    v
}

fn circle(x: f64, y: f64, r: f64, n: usize) -> Contour {
    Contour::from_points((0..n).map(|i| {
        let a = i as f64 / n as f64 * std::f64::consts::TAU;
        Point::mm(x + r * a.cos(), y + r * a.sin())
    }))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    let p = Point::mm;
    Contour::from_points([p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)])
}

/// 100 mm x 80 mm: a pour over the whole board with `holes` x `holes` round openings on the bottom; on the top long
/// and thick lines across the board, short tracks, pads, an arc, a fill, a small area and vias.
fn board(holes: usize, rows: usize) -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(rect(0.0, 0.0, 100.0, 80.0));
    let mut pour = Shape::new(rect(0.5, 0.5, 99.5, 79.5));
    let (dx, dy) = (100.0 / holes as f64, 80.0 / holes as f64);
    for i in 0..holes * holes {
        let (x, y) = ((i % holes) as f64 + 0.5, (i / holes) as f64 + 0.5);
        pour.holes
            .push(circle(x * dx, y * dy, 0.3 * dy.min(dx), 16));
    }
    b.add_region(BOTTOM, pour, RegionKind::Copper, None);
    b.add_track(
        TOP,
        Point::mm(1.0, 1.0),
        Point::mm(99.0, 79.0),
        mm(8.0),
        None,
    );
    b.add_track(
        TOP,
        Point::mm(-5.0, 60.0),
        Point::mm(105.0, 61.0),
        mm(0.1),
        None,
    );
    b.add_arc(
        TOP,
        Point::mm(50.0, 40.0),
        mm(30.0),
        10.0,
        200.0,
        mm(2.0),
        None,
    );
    b.add_fill(TOP, Point::mm(70.0, 5.0), Point::mm(95.0, 12.0), 30.0, None);
    b.add_region(
        TOP,
        Shape::new(circle(20.0, 60.0, 6.0, 40)),
        RegionKind::Copper,
        None,
    );
    for i in 0..rows * rows {
        let step = 80.0 / rows as f64;
        let (x, y) = ((i % rows) as f64 * step, (i / rows) as f64 * step);
        b.add_track(
            TOP,
            Point::mm(x, y),
            Point::mm(x + 0.8 * step, y + 0.4 * step),
            mm(0.15),
            None,
        );
        b.add_smd_pad(
            None,
            "1",
            Point::mm(x + 0.5 * step, y),
            TOP,
            PadShape::rect(mm(0.6), mm(0.3)),
            None,
        );
        if i % 3 == 0 {
            b.add_via(Point::mm(x, y + 0.5 * step), mm(0.5), mm(0.25), None);
        }
    }
    b.build()
}

type Tri = [Pos2; 3];

fn triangles(m: &Mesh) -> Vec<Tri> {
    m.indices
        .chunks_exact(3)
        .map(|t| [0, 1, 2].map(|k| m.vertices[t[k] as usize].pos))
        .collect()
}

/// The whole layer on the screen of `v`.
fn whole(v: &View, lm: &LayerMesh) -> Vec<Tri> {
    let c = v.screen.center();
    lm.idx
        .chunks_exact(3)
        .map(|t| {
            [0, 1, 2].map(|k| {
                let p = lm.pos[t[k] as usize];
                Pos2::new(
                    c.x + ((p[0] - v.center.0) * v.scale) as f32,
                    c.y - ((p[1] - v.center.1) * v.scale) as f32,
                )
            })
        })
        .collect()
}

/// Has the triangle a point in common with `r`? (separating axes: the two of the box, the three of the triangle)
fn reaches(t: &Tri, r: Rect) -> bool {
    let p = t.map(|q| [f64::from(q.x), f64::from(q.y)]);
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
    .map(|q| [f64::from(q.x), f64::from(q.y)]);
    let apart = |a: [f64; 2]| {
        let span = |q: &[[f64; 2]]| {
            q.iter()
                .map(|q| q[0] * a[0] + q[1] * a[1])
                .fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)))
        };
        let ((l0, h0), (l1, h1)) = (span(&p), span(&corners));
        h0 < l1 || h1 < l0
    };
    let normal = |i: usize| {
        let (a, b) = (p[i], p[(i + 1) % 3]);
        [a[1] - b[1], b[0] - a[0]]
    };
    !(apart([1.0, 0.0])
        || apart([0.0, 1.0])
        || (0..3).any(|i| normal(i) != [0.0; 2] && apart(normal(i))))
}

/// A program window without an edge: only the painter's own area limits what is drawn.
const ENDLESS: Rect = Rect {
    min: Pos2::new(-1e9, -1e9),
    max: Pos2::new(1e9, 1e9),
};

fn input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(ENDLESS),
        ..Default::default()
    }
}

/// The meshes one frame hands on, `clip` = what the painter may draw on.
fn meshes(scene: &BoardScene, v: &View, clip: Rect, mono: bool) -> Vec<std::sync::Arc<Mesh>> {
    let ctx = Context::default();
    let mut full = ctx.run_ui(input(), |ui| {
        let p = ui.ctx().layer_painter(LayerId::background());
        let p = p.with_clip_rect(clip);
        if mono {
            paint_mono(&p, v, scene, &|_| true, None, Color32::GRAY);
        } else {
            paint_board(&p, v, scene, &|_| true, None);
        }
    });
    full.textures_delta.clear();
    std::mem::take(&mut full.shapes)
        .into_iter()
        .filter_map(|s| match s.shape {
            EShape::Mesh(m) => Some(m),
            _ => None,
        })
        .collect()
}

/// Every triangle of the scene that reaches into `clip` is handed on, in the order of the scene, and nothing that is
/// not in the scene. Returns (handed on, all, reaching in).
fn check(scene: &BoardScene, v: &View, clip: Rect, mono: bool, at: &str) -> (usize, usize, usize) {
    let drawn: Vec<Tri> = meshes(scene, v, clip, mono)
        .iter()
        .flat_map(|m| triangles(m))
        .collect();
    let all: Vec<Tri> = (scene.layers.iter().chain([&scene.holes]))
        .flat_map(|lm| whole(v, lm))
        .collect();
    let (mut next, mut inside) = (drawn.iter().peekable(), 0);
    for t in &all {
        let taken = next.next_if(|d| *d == t).is_some();
        if reaches(t, clip) {
            inside += 1;
            assert!(taken, "{at}: {t:?} reaches into {clip:?} and is missing");
        }
    }
    assert_eq!(next.count(), 0, "{at}: triangles the scene does not have");
    (drawn.len(), all.len(), inside)
}

#[test]
fn nothing_that_shows_is_missing_at_any_place_and_zoom() {
    let scene = build_scene(&board(12, 20));
    // from the whole board to a fraction of a millimetre
    for px_per_mm in [0.5, 5.0, 8.0, 23.7, 100.0, 1500.0, 40_000.0] {
        for i in 0..64 {
            // places spread over the board and past its edges, its corners among them
            let (x, y) = ((i % 8) as f64 / 7.0, (i / 8) as f64 / 7.0);
            let v = window((x * 110.0 - 5.0, y * 90.0 - 5.0), px_per_mm);
            let at = format!("{px_per_mm} px/mm, place {i}");
            check(&scene, &v, CANVAS, i % 2 == 0, &at);
        }
    }
}

/// The window's edge runs exactly along, just beside or through an object.
#[test]
fn objects_on_the_edge_of_the_window_stay() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.add_track(
        TOP,
        Point::mm(0.0, 0.0),
        Point::mm(40.0, 0.0),
        mm(2.0),
        None,
    );
    b.add_smd_pad(
        None,
        "1",
        Point::mm(20.0, -40.0),
        TOP,
        PadShape::round(mm(1.0)),
        None,
    );
    let scene = build_scene(&b.build());
    let half = f64::from(CANVAS.height()) / 2.0 / 20.0;
    let count = |y: f64| {
        let v = window((20.0, y), 20.0);
        check(&scene, &v, CANVAS, false, &format!("centre at y {y}")).0
    };
    // the upper edge of the 2 mm line lies 1 mm above its centre line; a pixel is 0.05 mm
    let edge = 1.0 + half;
    assert_eq!(count(edge + 0.2), 0, "4 pixels past the line");
    for inside in [-0.06, -0.01, 0.0, 0.01] {
        assert!(count(edge + inside) > 0, "{inside} mm from the edge");
    }
}

/// A line thicker than the window is high, with both edges and both ends far outside: the window is all copper.
#[test]
fn a_line_thicker_than_the_window_fills_it() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.add_track(
        TOP,
        Point::mm(-50.0, 0.0),
        Point::mm(50.0, 0.0),
        mm(20.0),
        None,
    );
    let scene = build_scene(&b.build());
    let v = window((3.0, 2.0), 1000.0);
    assert!(check(&scene, &v, CANVAS, false, "thick line").2 > 0);
}

/// The painter's area can be smaller than the canvas (a panel over it): only that area counts.
#[test]
fn a_part_of_the_canvas_is_enough() {
    let scene = build_scene(&board(12, 20));
    let v = window((50.0, 40.0), 8.0);
    let corner = Rect::from_min_size(CANVAS.min, egui::vec2(60.0, 40.0));
    let (part, _, _) = check(&scene, &v, corner, false, "corner");
    let (canvas, _, _) = check(&scene, &v, CANVAS, false, "canvas");
    assert!(part > 0 && part * 10 < canvas, "{part} of {canvas}");
}

/// The point of the change, as counts: a small part of a large board costs a small part of its triangles, also of
/// one pour over the whole board; the whole board is handed on as before.
#[test]
fn a_small_window_costs_a_small_part_of_the_board() {
    let scene = build_scene(&board(40, 60));
    let (n, all, _) = check(&scene, &window((50.0, 40.0), 5.0), CANVAS, false, "all");
    assert_eq!(n, all, "the whole board is in the window");
    let (n, all, inside) = check(&scene, &window((33.0, 27.0), 100.0), CANVAS, false, "zoom");
    assert!(all > 80_000, "{all}");
    assert!(n * 50 < all, "{n} of {all} triangles");
    assert!(n < 2 * inside + 200, "{n} triangles for {inside} that show");
    // nothing of the board in the window: no mesh at all
    let away = window((500.0, 500.0), 5.0);
    assert!(meshes(&scene, &away, CANVAS, false).is_empty());
}

/// Not a check: prints the time of a frame's board with and without the change (a painter without an edge draws
/// everything, as before). `cargo test --release -p tr-render --test it board_cull -- --ignored --nocapture`
#[test]
#[ignore = "measurement"]
fn measure_the_time_of_a_frame() {
    for (name, holes, rows) in [
        ("small board", 12, 20),
        ("large board", 60, 230),
        ("very large board", 100, 400),
    ] {
        let scene = build_scene(&board(holes, rows));
        let count: usize = scene.layers.iter().map(|l| l.idx.len() / 3).sum();
        println!("{name}: {count} triangles");
        for px_per_mm in [5.0, 20.0, 100.0, 1000.0] {
            let v = window((33.0, 27.0), px_per_mm);
            let time = |clip: Rect| {
                let ctx = Context::default();
                let mut t: Vec<f64> = (0..25)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        let mut full = ctx.run_ui(input(), |ui| {
                            let p = ui.ctx().layer_painter(LayerId::background());
                            paint_board(&p.with_clip_rect(clip), &v, &scene, &|_| true, None);
                        });
                        let prims = ctx.tessellate(std::mem::take(&mut full.shapes), 1.0);
                        std::hint::black_box(&prims);
                        let ms = start.elapsed().as_secs_f64() * 1e3;
                        full.textures_delta.clear();
                        ms
                    })
                    .collect();
                t.sort_by(f64::total_cmp);
                t[t.len() / 2]
            };
            let sent = |clip: Rect| -> usize {
                meshes(&scene, &v, clip, false)
                    .iter()
                    .map(|m| m.vertices.len() * 20 + m.indices.len() * 4)
                    .sum()
            };
            println!(
                "  {px_per_mm:>6} px/mm: {:.2} -> {:.2} ms, {:.2} -> {:.2} MB for the GPU",
                time(ENDLESS),
                time(CANVAS),
                sent(ENDLESS) as f64 / 1e6,
                sent(CANVAS) as f64 / 1e6,
            );
        }
    }
}
