//! QUEUE Q-445: a large board drawn from the graphics memory looks as the painter draws it. Both pictures go through
//! egui's own renderer into a texture and are compared pixel by pixel.
use super::{device, serial, wgpu_dev as wgpu};
use egui::{Color32, Context, LayerId, Painter, Pos2, Rect};
use std::sync::Arc;
use tr_model::shape::{Contour, Shape};
use tr_model::units::{mm, Point};
use tr_model::{Board, BoardBuilder, Layer, RegionKind};
use tr_render::board::{build_scene, paint_board, paint_ghosts, paint_mono, BoardScene};
use tr_render::board_sink::set_mesh_sink;
use tr_render::View;
use tr_ui::board_gpu::BoardGpu;
use tr_ui::gpu3d::{read_rgba, Core, Target};

/// The program window in points, and the canvas in it: neither starts at the corner nor fills the window.
const WINDOW: [f32; 2] = [640.0, 480.0];
const CANVAS: Rect = Rect {
    min: Pos2::new(90.0, 50.0),
    max: Pos2::new(610.0, 460.0),
};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    let p = Point::mm;
    Contour::from_points([p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)])
}

/// 100 mm x 80 mm, `n` x `n` cells: a pour with a square opening in every cell on the bottom, slanted tracks on the
/// top, vias. Every mesh is large enough to be taken.
fn board(n: usize) -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(rect(0.0, 0.0, 100.0, 80.0));
    let mut pour = Shape::new(rect(0.5, 0.5, 99.5, 79.5));
    let (dx, dy) = (98.0 / n as f64, 78.0 / n as f64);
    for i in 0..n * n {
        let (x, y) = (1.0 + (i % n) as f64 * dx, 1.0 + (i / n) as f64 * dy);
        pour.holes
            .push(rect(x, y, x + 0.4 * dx, y + 0.4 * dy).reversed());
        b.add_track(
            Layer::Copper(0),
            Point::mm(x, y),
            Point::mm(x + 0.9 * dx, y + 0.6 * dy),
            mm(0.3 * dy),
            None,
        );
        b.add_via(
            Point::mm(x + 0.7 * dx, y + 0.2 * dy),
            mm(0.3 * dy),
            mm(0.15 * dy),
            None,
        );
    }
    b.add_region(Layer::Copper(1), pour, RegionKind::Copper, None);
    b.build()
}

fn view(at: (f64, f64), px_per_mm: f64) -> View {
    let mut v = View::new(CANVAS);
    v.scale = px_per_mm / mm(1.0) as f64;
    v.center = (at.0 * mm(1.0) as f64, at.1 * mm(1.0) as f64);
    v
}

/// egui with its renderer and a texture in place of the program window.
struct Screen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    ctx: Context,
    renderer: egui_wgpu::Renderer,
    target: Target,
    /// Pixels per point.
    ppp: f32,
    /// Milliseconds of the program in the last frame, without the drawing.
    handed_over: f64,
}

impl Screen {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ppp: f32,
        format: wgpu::TextureFormat,
    ) -> Screen {
        let size = WINDOW.map(|n| (n * ppp) as u32);
        let mut target = Core::new(device, 1).target(device, size);
        target.color = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: target.color.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Screen {
            renderer: egui_wgpu::Renderer::new(
                device,
                format,
                egui_wgpu::RendererOptions {
                    dithering: std::env::var_os("TR_DIAG_PLAIN").is_none(),
                    ..Default::default()
                },
            ),
            device: device.clone(),
            queue: queue.clone(),
            ctx: Context::default(),
            target,
            ppp,
            handed_over: 0.0,
        }
    }

    /// One frame: the picture, and the number of draws that came from the graphics memory.
    fn frame(&mut self, paint: &dyn Fn(&Painter)) -> (Vec<u8>, usize) {
        let start = std::time::Instant::now();
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW.into())),
            ..Default::default()
        };
        let id = input.viewport_id;
        input
            .viewports
            .entry(id)
            .or_default()
            .native_pixels_per_point = Some(self.ppp);
        let mut full = self.ctx.run_ui(input, |ui| {
            paint(&ui.ctx().layer_painter(LayerId::background()));
        });
        let from_card = (full.shapes.iter())
            .filter(|s| matches!(s.shape, egui::Shape::Callback(_)))
            .count();
        let jobs = (self.ctx).tessellate(std::mem::take(&mut full.shapes), self.ppp);
        for (id, deltas) in &full.textures_delta.set {
            for d in deltas {
                (self.renderer).update_texture(&self.device, &self.queue, *id, d);
            }
        }
        full.textures_delta.clear();
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.target.size,
            pixels_per_point: self.ppp,
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        (self.renderer).update_buffers(&self.device, &self.queue, &mut enc, &jobs, &screen);
        self.handed_over = start.elapsed().as_secs_f64() * 1e3;
        let out = self.target.color.create_view(&Default::default());
        let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        (self.renderer).render(&mut pass.forget_lifetime(), &jobs, &screen);
        self.queue.submit([enc.finish()]);
        let img = read_rgba(&self.device, &self.queue, &self.target);
        (img, from_card)
    }
}

/// The same frame by the painter alone and from the graphics memory. Returns the number of draws taken by the card.
fn same(screen: &mut Screen, gpu: &Arc<BoardGpu>, at: &str, paint: &dyn Fn(&Painter)) -> usize {
    let mut plain = Screen::new(
        &screen.device,
        &screen.queue,
        screen.ppp,
        screen.target.color.format(),
    );
    let (want, none) = plain.frame(paint);
    assert_eq!(none, 0, "{at}: no sink, no draw from the card");
    set_mesh_sink(&screen.ctx, gpu.clone());
    gpu.begin_frame();
    screen.frame(paint);
    gpu.begin_frame();
    let (got, from_card) = screen.frame(paint);
    let differ = |by: u8| {
        (want.chunks_exact(4).zip(got.chunks_exact(4)))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > by))
            .count()
    };
    let pixels = want.len() / 4;
    let first = &want[..4];
    let drawn = want.chunks_exact(4).filter(|p| *p != first).count();
    assert!(drawn * 4 > pixels, "{at}: a picture with a board on it");
    // an edge through the middle of a pixel may fall on either side of it; egui's dither noise is one step
    let edge = differ(1);
    eprintln!("{at}: {from_card} from the card, {edge} of {pixels} pixels differ");
    let mut hist = [0usize; 256];
    for (a, b) in want.chunks_exact(4).zip(got.chunks_exact(4)) {
        let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max();
        hist[d.unwrap_or(0) as usize] += 1;
    }
    let hist: Vec<_> = hist.iter().enumerate().filter(|x| *x.1 > 0).collect();
    eprintln!("DIAG {at}: {hist:?}");
    from_card
}

fn draw(scene: &BoardScene, v: View) -> impl Fn(&Painter) + '_ {
    move |p: &Painter| {
        paint_board(&p.with_clip_rect(CANVAS), &v, scene, &|_| true, None);
    }
}

#[test]
fn a_board_from_the_card_looks_as_painted() {
    let _serial = serial();
    let Some((_, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let scene = build_scene(&board(60));
    for (ppp, format) in [
        (1.0, wgpu::TextureFormat::Rgba8Unorm),
        (1.5, wgpu::TextureFormat::Rgba8Unorm),
        (1.0, wgpu::TextureFormat::Rgba8UnormSrgb),
    ] {
        let mut screen = Screen::new(&dev, &q, ppp, format);
        let gpu = Arc::new(BoardGpu::new(
            dev.clone(),
            q.clone(),
            screen.target.color.format(),
        ));
        for (px_per_mm, at) in [
            (5.0, (50.0, 40.0)),
            (3.3, (47.0, 44.0)),
            (9.0, (20.0, 60.0)),
        ] {
            let v = view(at, px_per_mm);
            let name = format!("{px_per_mm} px/mm, {ppp} px per point, {format:?}");
            assert!(same(&mut screen, &gpu, &name, &draw(&scene, v)) >= 3);
            // one colour, half of the canvas, and see-through copies on top of the board
            let mono = |p: &Painter| {
                let half = CANVAS.with_max_x(300.0);
                paint_mono(
                    &p.with_clip_rect(CANVAS),
                    &v,
                    &scene,
                    &|_| true,
                    None,
                    Color32::GRAY,
                );
                paint_ghosts(&p.with_clip_rect(half), &v, &scene.layers, &|_| true, 2);
            };
            assert!(same(&mut screen, &gpu, &format!("{name}, mono"), &mono) >= 3);
        }
        // the painter keeps a small part of the board and a faded canvas
        let near = draw(&scene, view((20.0, 60.0), 200.0));
        assert_eq!(same(&mut screen, &gpu, "near", &near), 0);
        let faded = |p: &Painter| {
            let mut p = p.clone();
            p.set_opacity(0.5);
            draw(&scene, view((50.0, 40.0), 5.0))(&p);
        };
        assert_eq!(same(&mut screen, &gpu, "faded", &faded), 0);
    }
}

/// The corners go to the card once, in the second frame; a changed or closed board and one not drawn for long leave it.
#[test]
fn the_card_keeps_the_boards_in_use() {
    let _serial = serial();
    let Some((_, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let mut screen = Screen::new(&dev, &q, 1.0, wgpu::TextureFormat::Rgba8Unorm);
    let gpu = Arc::new(BoardGpu::new(
        dev.clone(),
        q.clone(),
        screen.target.color.format(),
    ));
    set_mesh_sink(&screen.ctx, gpu.clone());
    let v = view((50.0, 40.0), 5.0);
    let scene = build_scene(&board(60));
    let mut frame = |scene: &BoardScene| {
        gpu.begin_frame();
        screen.frame(&draw(scene, v)).1
    };
    assert_eq!(
        frame(&scene),
        0,
        "a board of one frame stays with the painter"
    );
    assert_eq!(gpu.uploaded(), 0);
    let taken = frame(&scene);
    let meshes = gpu.uploaded();
    assert!(taken >= 3 && meshes >= 3, "{taken} draws, {meshes} meshes");
    // the same corners in a copy of the scene (an undo step, a second window) are not sent again
    assert_eq!(frame(&scene.clone()), taken);
    assert_eq!(gpu.uploaded(), meshes);
    // an edit builds the scene anew
    let edited = build_scene(&board(61));
    drop(scene);
    assert_eq!(frame(&edited), 0);
    assert_eq!(gpu.uploaded(), 0, "the old board is gone");
    assert_eq!(frame(&edited), taken);
    // behind another tab for long
    for _ in 0..1000 {
        gpu.begin_frame();
    }
    assert_eq!(gpu.uploaded(), 0);
}

/// All boards together stay within the limit: a board not drawn any more makes room, one that is drawn does not, and
/// what has no room is drawn by the painter.
#[test]
fn the_card_is_not_filled_beyond_the_limit() {
    let _serial = serial();
    let Some((_, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut screen = Screen::new(&dev, &q, 1.0, format);
    let (a, b) = (build_scene(&board(60)), build_scene(&board(60)));
    let large = |s: &BoardScene| -> Vec<u64> {
        (s.layers.iter().chain([&s.holes]))
            .filter(|l| l.idx.len() / 3 >= 4096)
            .map(|l| l.pos.len() as u64 * 8 + l.idx.len() as u64 * 4)
            .collect()
    };
    let (sizes, v) = (large(&a), view((50.0, 40.0), 5.0));
    let all: u64 = sizes.iter().sum();
    let gpu = Arc::new(BoardGpu::new(dev.clone(), q.clone(), format).with_limit(all));
    set_mesh_sink(&screen.ctx, gpu.clone());
    let mut frame = |paint: &dyn Fn(&Painter)| {
        gpu.begin_frame();
        screen.frame(paint).1
    };
    let (first, second) = (draw(&a, v), draw(&b, v));
    frame(&first);
    assert_eq!((frame(&first), gpu.uploaded()), (sizes.len(), sizes.len()));
    // both in view: the second one has no room
    let both = |p: &Painter| {
        first(p);
        second(p);
    };
    for _ in 0..3 {
        assert_eq!((frame(&both), gpu.uploaded()), (sizes.len(), sizes.len()));
    }
    // the first one behind another tab: its room goes to the second one
    let got: Vec<usize> = (0..4).map(|_| frame(&second)).collect();
    assert_eq!(got[3], sizes.len(), "{got:?}");
    assert_eq!(gpu.uploaded(), sizes.len());
    assert_eq!(frame(&first), 0, "a new entry waits a frame");
    // a limit below one mesh: everything by the painter
    let none = Arc::new(BoardGpu::new(dev.clone(), q.clone(), format).with_limit(100));
    assert_eq!(same(&mut screen, &none, "no room", &draw(&a, v)), 0);
    assert_eq!(none.uploaded(), 0);
}

/// Not a check: prints the time the program needs for a frame's board (paint, tessellate, hand over to the card) and
/// what it sends, by the painter alone and from the graphics memory. The time of the card itself is not in it.
/// `cargo test --release -p tr-ui --test gpu3d measure_ -- --ignored --nocapture` (about 6 minutes without a graphics card)
#[test]
#[ignore = "measurement"]
fn measure_the_time_of_a_large_board() {
    let _serial = serial();
    let Some((_, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    for n in [60, 200, 350] {
        let scene = build_scene(&board(n));
        let layers = || scene.layers.iter().chain([&scene.holes]);
        let count: usize = layers().map(|l| l.idx.len() / 3).sum();
        println!("{count} triangles");
        for px_per_mm in [5.0, 20.0, 100.0] {
            let v = view((33.0, 27.0), px_per_mm);
            let time = |on_card: bool| {
                let mut screen = Screen::new(&dev, &q, 1.0, format);
                let gpu = Arc::new(BoardGpu::new(dev.clone(), q.clone(), format));
                if on_card {
                    set_mesh_sink(&screen.ctx, gpu.clone());
                }
                let mut t: Vec<[f64; 2]> = (0..14)
                    .map(|_| {
                        gpu.begin_frame();
                        let start = std::time::Instant::now();
                        screen.frame(&draw(&scene, v));
                        [screen.handed_over, start.elapsed().as_secs_f64() * 1e3]
                    })
                    .collect();
                // the frame that sends the corners
                let upload = t[1][0];
                t.sort_by(|a, b| a[0].total_cmp(&b[0]));
                (t[t.len() / 2], upload)
            };
            let (([a, a_all], _), ([b, b_all], up)) = (time(false), time(true));
            println!("  {px_per_mm:>5} px/mm: {a:.2} -> {b:.2} ms (second frame {up:.1}); with this machine's drawing {a_all:.0} -> {b_all:.0} ms");
        }
    }
}
