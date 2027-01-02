//! The 3D view of a multi-board assembly draws through the same graphics path as the board's 3D view: the placed
//! scene of `assembly_3d::place` goes through `gpu3d::Core` with its depth buffer. These tests look at the picture
//! that path draws, with pixels and no stored picture: two boards of the synthetic sample, the second one 20 mm up
//! and turned half a turn about X (bottom side up), as the app test of the stacked assembly arranges them.
//!
//! To tell the boards apart in the picture each one is painted in one colour of its own (lower red, upper blue);
//! geometry, normals and draw groups stay as `place` makes them.
use super::{device, serial, wgpu_dev as wgpu, BG};
use tr_model::assembly::{Axis, Transform};
use tr_model::units::mm;
use tr_ui::assembly_3d::{fit_oriented, place, FIRST_PITCH, FIRST_YAW};
use tr_ui::gpu3d::{read_rgba, Core};
use tr_ui::view3d::{build_scene, Camera, Scene3d};

const W: u32 = 400;
const H: u32 = 300;
const LOWER: [f32; 3] = [1.0, 0.0, 0.0];
const UPPER: [f32; 3] = [0.0, 0.0, 1.0];

/// The 3D scene of the synthetic sample board (40 × 30 mm, board origin in its lower left corner).
fn sample_board() -> Scene3d {
    let dir = std::env::temp_dir().join(format!("tr-ui-gpu3d-asm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let pcb = dir.join("Demo.PcbDoc");
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
    let s = build_scene(&b, Some(&pcb));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!s.tris.is_empty());
    s
}

/// Placement of the upper board: 20 mm up, half a turn about X. The half turn runs through the board's origin and
/// mirrors Y, so with the origin in the board's corner the turned board would lie beside the lower one, not over
/// it; its origin therefore also moves by the board's extent in Y, and the two outlines lie exactly over each other.
fn upper_placement(board: &Scene3d) -> Transform {
    let y = mm(f64::from(board.min[1] + board.max[1]));
    Transform {
        origin: [0, y, mm(20.0)],
        ..Transform::IDENTITY
    }
    .quarter_turned(Axis::X, 2)
}

/// `s` with every triangle in `color`.
fn painted(s: &Scene3d, color: [f32; 3]) -> Scene3d {
    let mut s = s.clone();
    for t in &mut s.tris {
        t.color = color;
    }
    s
}

/// The picture of `s` from `cam`, `W` × `H`, RGBA.
fn picture(core: &Core, dev: &wgpu::Device, q: &wgpu::Queue, s: &Scene3d, cam: &Camera) -> Vec<u8> {
    let mesh = core.upload(dev, q, s);
    let t = core.target(dev, [W, H]);
    core.render(dev, q, &t, &mesh, s, cam, [W as f32, H as f32], BG);
    read_rgba(dev, q, &t)
}

fn view_rect() -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(W as f32, H as f32))
}

fn is_lower(p: &[u8]) -> bool {
    p[0] > 100 && p[1] < 40 && p[2] < 40
}

fn is_upper(p: &[u8]) -> bool {
    p[2] > 100 && p[0] < 40 && p[1] < 40
}

/// Pixels of the lower and of the upper board in `img`.
fn count(img: &[u8]) -> (usize, usize) {
    let px = img.chunks_exact(4);
    (
        px.clone().filter(|p| is_lower(p)).count(),
        px.filter(|p| is_upper(p)).count(),
    )
}

/// The pixel under the scene point `p`.
fn at<'a>(img: &'a [u8], cam: &Camera, p: [f32; 3]) -> &'a [u8] {
    let s = cam.project(p, view_rect()).0;
    let (x, y) = (s.x.floor() as u32, s.y.floor() as u32);
    assert!(x < W && y < H, "{p:?} is outside the picture");
    let i = ((y * W + x) * 4) as usize;
    &img[i..i + 4]
}

/// The two painted boards placed; `upper_first` lists the upper board first (the depth buffer, not the order,
/// decides what is seen).
fn stack(board: &Scene3d, upper_first: bool) -> Scene3d {
    let (lo, up) = (painted(board, LOWER), painted(board, UPPER));
    let (lower, upper) = ((Transform::IDENTITY, &lo), (upper_placement(board), &up));
    if upper_first {
        place(&[upper, lower])
    } else {
        place(&[lower, upper])
    }
}

#[test]
fn both_boards_of_a_stacked_assembly_are_seen_from_its_first_view() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let board = sample_board();
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let s = stack(&board, false);
    assert_eq!(s.parts.len(), 2);
    // the upper board lies 20 mm over the lower one, bottom side up, over the same outline
    assert!(
        (s.max[2] - (20.0 - board.min[2])).abs() < 1e-3,
        "{:?}",
        s.max
    );
    assert!((s.min[1] - board.min[1]).abs() < 1e-3 && (s.max[1] - board.max[1]).abs() < 1e-3);
    let cam = fit_oriented(&s, view_rect(), FIRST_YAW, FIRST_PITCH);
    let img = picture(&core, &dev, &q, &s, &cam);
    let (lower, upper) = count(&img);
    // each board alone, from the very same camera
    let alone = |t: Transform, color| {
        let one = place(&[(t, &painted(&board, color))]);
        count(&picture(&core, &dev, &q, &one, &cam))
    };
    let (lower_alone, _) = alone(Transform::IDENTITY, LOWER);
    let (_, upper_alone) = alone(upper_placement(&board), UPPER);
    eprintln!("first view: lower {lower} of {lower_alone} px, upper {upper} of {upper_alone} px");
    let picture_px = (W * H) as usize;
    assert!(lower_alone > picture_px / 50 && upper_alone > picture_px / 50);
    // nothing lies over the upper board; the lower one is partly behind it, most of it is in sight
    assert!(
        upper * 100 >= upper_alone * 98,
        "upper {upper} of {upper_alone}"
    );
    assert!(lower * 4 >= lower_alone, "lower {lower} of {lower_alone}");
    assert!(
        lower < lower_alone,
        "the upper board hides a part of the lower one"
    );
    // the camera keeps both whole boards in the picture: no board pixel on its edge
    let edge = |x: u32, y: u32| {
        let i = ((y * W + x) * 4) as usize;
        is_lower(&img[i..i + 4]) || is_upper(&img[i..i + 4])
    };
    assert!(
        !(0..W).any(|x| edge(x, 0) || edge(x, H - 1))
            && !(0..H).any(|y| edge(0, y) || edge(W - 1, y)),
        "a board is cut by the edge of the first view"
    );
}

#[test]
fn the_upper_board_covers_the_lower_one_from_the_top_and_the_lower_one_covers_it_from_below() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let board = sample_board();
    let core = Core::new(&dev, Core::samples_for(&adapter));
    // points inside the common outline, 2 mm away from its edges, at the height of each board's middle
    let inner: Vec<[f32; 2]> = (0..5)
        .flat_map(|i| (0..5).map(move |k| (i, k)))
        .map(|(i, k)| {
            let f = |a: f32, b: f32, n: i32| a + 2.0 + (b - a - 4.0) * n as f32 / 4.0;
            [
                f(board.min[0], board.max[0], i),
                f(board.min[1], board.max[1], k),
            ]
        })
        .collect();
    for upper_first in [false, true] {
        let s = stack(&board, upper_first);
        let top = Camera::fit(&s, view_rect());
        let below = Camera {
            pitch: std::f32::consts::PI,
            ..top
        };
        let mid = (s.min[2] + s.max[2]) / 2.0;
        for (cam, name, want_upper) in [(top, "top", true), (below, "below", false)] {
            let img = picture(&core, &dev, &q, &s, &cam);
            let (lower, upper) = count(&img);
            eprintln!(
                "upper listed first {upper_first}, from {name}: lower {lower} px, upper {upper} px"
            );
            for p in &inner {
                let c = at(&img, &cam, [p[0], p[1], mid]);
                let ok = if want_upper { is_upper(c) } else { is_lower(c) };
                assert!(
                    ok,
                    "upper listed first {upper_first}, from {name}: {c:?} at {p:?} (lower {lower} px, upper {upper} px)"
                );
            }
            // the board behind shows nowhere: the outlines are the same
            let (seen, hidden) = if want_upper {
                (upper, lower)
            } else {
                (lower, upper)
            };
            assert!(
                seen > 0 && hidden * 100 <= seen,
                "upper listed first {upper_first}, from {name}: seen {seen} px, hidden board {hidden} px"
            );
        }
    }
}

#[test]
fn an_assembly_of_one_unplaced_board_gives_the_picture_of_the_plain_board() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let board = sample_board();
    let asm = place(&[(Transform::IDENTITY, &board)]);
    assert_eq!(asm.tris.len(), board.tris.len());
    assert_eq!((asm.min, asm.max), (board.min, board.max));
    let core = Core::new(&dev, Core::samples_for(&adapter));
    for (name, cam) in [
        (
            "first view",
            fit_oriented(&board, view_rect(), FIRST_YAW, FIRST_PITCH),
        ),
        ("top view", Camera::fit(&board, view_rect())),
    ] {
        let plain = picture(&core, &dev, &q, &board, &cam);
        let drawn = plain
            .chunks_exact(4)
            .filter(|p| [p[0], p[1], p[2]] != [10, 20, 30])
            .count();
        assert!(drawn > (W * H) as usize / 50, "{name}: {drawn} px drawn");
        let one = picture(&core, &dev, &q, &asm, &cam);
        let differ = plain
            .chunks_exact(4)
            .zip(one.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        eprintln!("{name}: {drawn} px drawn, {differ} px differ");
        assert_eq!(
            differ, 0,
            "{name}: the assembly differs from the board in {differ} px"
        );
    }
}
