use super::*;
use tr_model::units::mm;

type Pixels = image::GrayAlphaImage;

fn png(img: &Pixels) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A picture of `w` × `h` pixels, black where `f` says so.
fn drawn(w: u32, h: u32, f: impl Fn(f64, f64) -> bool) -> Pixels {
    Pixels::from_fn(w, h, |x, y| {
        let black = f(f64::from(x) + 0.5, f64::from(y) + 0.5);
        image::LumaA([if black { 0 } else { 255 }, 255])
    })
}

fn options(width: Coord) -> Options {
    Options {
        width,
        threshold: 128,
        invert: false,
        mirror: false,
        min_line: 0,
        no_holes: false,
    }
}

/// Area in mm² by the shoelace formula, holes taken off.
fn area_mm2(art: &Art) -> f64 {
    art.rings().map(ring_mm2).sum()
}

fn ring_mm2(r: &[Point]) -> f64 {
    let sum: i128 = r
        .iter()
        .zip(r.iter().cycle().skip(1))
        .map(|(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y))
        .sum();
    sum as f64 / 2.0 / (mm(1.0) as f64).powi(2)
}

fn has(r: &[Point], p: (f64, f64)) -> bool {
    let p = Point::new(mm(p.0), mm(p.1));
    let mut inside = false;
    for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 / (b.y - a.y) as f64 * (b.x - a.x) as f64;
            inside ^= (p.x as f64) < x;
        }
    }
    inside
}

fn sound(art: &Art) {
    for a in &art.areas {
        assert!(ring_mm2(&a.outer) > 0.0, "outer line counter-clockwise");
        assert!(a.holes.iter().all(|h| ring_mm2(h) < 0.0));
        for r in std::iter::once(&a.outer).chain(&a.holes) {
            let r: Vec<(f64, f64)> = r.iter().map(|p| (p.x as f64, p.y as f64)).collect();
            assert!(!crosses_itself(&r));
        }
    }
}

/// A ring with a dot in its hole: two areas, one hole, the sizes of the drawing.
#[test]
fn a_ring_has_a_hole_and_the_dot_in_it_is_an_area_of_its_own() {
    let img = drawn(400, 200, |x, y| {
        let r = (x - 100.0).hypot(y - 100.0);
        r < 20.0 || (50.0..90.0).contains(&r)
    });
    let p = read(&png(&img)).unwrap();
    assert_eq!(p.pixels, (400, 200));
    let art = p.trace(&options(mm(40.0)));
    sound(&art);
    assert_eq!((art.width, art.height), (mm(40.0), mm(20.0)));
    assert_eq!((art.areas.len(), art.holes()), (2, 1));
    // 10 pixels per mm; the circle's middle is 10 mm left of the picture's
    let want = std::f64::consts::PI * (2.0_f64.powi(2) + 9.0_f64.powi(2) - 5.0_f64.powi(2));
    assert!(
        (area_mm2(&art) - want).abs() < 0.01 * want,
        "{}",
        area_mm2(&art)
    );
    let ring = art.areas.iter().find(|a| !a.holes.is_empty()).unwrap();
    assert!(has(&ring.outer, (-10.0, 8.5)) && has(&ring.holes[0], (-10.0, 4.5)));
    assert!(!has(&ring.holes[0], (-10.0, 5.5)) && !has(&ring.outer, (-10.0, 9.5)));
}

/// The sides of a square lie on its pixels, right side up and – mirrored – on the other side.
#[test]
fn place_size_mirror_and_inversion() {
    let img = drawn(100, 50, |x, y| x < 20.0 && y < 10.0);
    let p = read(&png(&img)).unwrap();
    let bounds = |a: &Art| {
        let r = &a.areas[0].outer;
        let c = |f: fn(&Point) -> Coord| {
            (
                r.iter().map(f).min().unwrap(),
                r.iter().map(f).max().unwrap(),
            )
        };
        let (x, y) = (c(|p| p.x), c(|p| p.y));
        [x.0, x.1, y.0, y.1].map(|v| (tr_model::units::to_mm(v) * 100.0).round() / 100.0)
    };
    let o = options(mm(10.0));
    let art = p.trace(&o);
    sound(&art);
    assert_eq!(bounds(&art), [-5.0, -3.0, 1.5, 2.5]);
    let mirrored = p.trace(&Options { mirror: true, ..o });
    sound(&mirrored);
    assert_eq!(bounds(&mirrored), [3.0, 5.0, 1.5, 2.5]);
    let inverted = p.trace(&Options { invert: true, ..o });
    sound(&inverted);
    assert_eq!(bounds(&inverted), [-5.0, 5.0, -2.5, 2.5]);
    assert!((area_mm2(&art) + area_mm2(&inverted) - 50.0).abs() < 0.01);
}

/// Squares that touch at a corner stay two areas; white ones become one hole that does not touch the outside.
#[test]
fn corners_that_touch_stay_apart() {
    let board = |x: f64, y: f64| (x < 5.0) == (y < 5.0);
    let p = read(&png(&drawn(10, 10, board))).unwrap();
    let art = p.trace(&options(mm(10.0)));
    sound(&art);
    assert_eq!((art.areas.len(), art.holes()), (2, 0));
    let ring = |x: f64, y: f64| {
        let inner = (2.0..8.0).contains(&x) && (2.0..8.0).contains(&y);
        !(inner && board(x, y))
    };
    let art = read(&png(&drawn(10, 10, ring)))
        .unwrap()
        .trace(&options(mm(10.0)));
    sound(&art);
    assert_eq!((art.areas.len(), art.holes()), (1, 1));
}

/// The smallest line: thinner ones go, one of exactly that width stays, so do the corners of what stays.
#[test]
fn thin_lines_are_left_out() {
    // 0.1 mm per pixel: lines of 0.1, 0.2, 0.3, 0.4 mm and a square of 2 mm with a hair on it
    let img = drawn(200, 100, |x, y| {
        let line = (10.0..90.0).contains(&y)
            && [(10.0, 1.0), (20.0, 2.0), (30.0, 3.0), (40.0, 4.0)]
                .iter()
                .any(|(l, w)| (*l..l + w).contains(&x));
        let square = (100.0..120.0).contains(&x) && (40.0..60.0).contains(&y);
        line || square || ((120.0..190.0).contains(&x) && (50.0..51.0).contains(&y))
    });
    let p = read(&png(&img)).unwrap();
    let count = |line: f64| {
        let art = p.trace(&Options {
            min_line: mm(line),
            ..options(mm(20.0))
        });
        sound(&art);
        art
    };
    assert_eq!(count(0.0).areas.len(), 5);
    assert_eq!(count(0.2).areas.len(), 4);
    assert_eq!(count(0.3).areas.len(), 3);
    assert_eq!(count(0.4).areas.len(), 2);
    let square = count(1.0);
    assert_eq!(square.areas.len(), 1);
    // the hair is gone but for a stub shorter than half a line, the corners are not rounded
    assert!(
        (area_mm2(&square) - 4.0).abs() < 0.06,
        "{}",
        area_mm2(&square)
    );
    assert!(count(2.1).areas.is_empty());
}

/// Grey values place the edge between the pixels; the threshold moves it; what is transparent is not drawn.
#[test]
fn grey_edges_and_transparency() {
    // black up to x = 50.5: the pixel of the edge is half black
    let img = Pixels::from_fn(100, 100, |x, _| {
        image::LumaA([
            if x < 50 {
                0
            } else if x == 50 {
                127
            } else {
                255
            },
            255,
        ])
    });
    let p = read(&png(&img)).unwrap();
    let art = p.trace(&options(mm(100.0)));
    let area = area_mm2(&art) / 100.0;
    assert!((area - 50.5).abs() < 0.35, "{area}");
    let clear = Pixels::from_fn(20, 20, |x, _| {
        image::LumaA([0, if x < 10 { 0 } else { 255 }])
    });
    let art = read(&png(&clear)).unwrap().trace(&options(mm(20.0)));
    assert!((area_mm2(&art) - 200.0).abs() < 0.1);
}

/// Without holes: the pieces cover the same area, and none has a hole.
#[test]
fn an_area_is_cut_into_pieces_without_holes() {
    let img = drawn(300, 100, |x, y| {
        let r = |cx: f64| (x - cx).hypot(y - 50.0);
        !(r(50.0) < 20.0 || r(150.0) < 30.0 || r(250.0) < 5.0)
    });
    let p = read(&png(&img)).unwrap();
    let whole = p.trace(&options(mm(30.0)));
    let cut = p.trace(&Options {
        no_holes: true,
        ..options(mm(30.0))
    });
    sound(&cut);
    assert_eq!((whole.areas.len(), whole.holes()), (1, 3));
    assert!(cut.areas.len() >= 2 && cut.holes() == 0);
    // the pieces overlap a little: a point is in one or two of them exactly when it is in the whole
    let mut seen = [0, 0];
    for i in 0..600 {
        for j in 0..200 {
            let q = (f64::from(i) * 0.05 - 14.987, f64::from(j) * 0.05 - 4.987);
            let n = cut.areas.iter().filter(|a| has(&a.outer, q)).count();
            let a = &whole.areas[0];
            let inside = has(&a.outer, q) && !a.holes.iter().any(|h| has(h, q));
            assert_eq!(n > 0, inside, "{q:?}");
            seen[usize::from(inside)] += 1;
        }
    }
    assert!(seen[0] > 1000 && seen[1] > 1000);
}

/// A plate with 900 holes in rows is cut in reasonable time; far too many holes are not cut at all.
#[test]
fn many_holes_are_cut_and_too_many_are_left() {
    let plate = |n: u32, step: u32| {
        let p = read(&png(&drawn(n * step, n * step, move |x, y| {
            let hole = |v: f64| v % f64::from(step) > f64::from(step) / 2.0;
            !(hole(x) && hole(y) && x < f64::from(n * step - 1) && y < f64::from(n * step - 1))
        })))
        .unwrap();
        p.trace(&Options {
            no_holes: true,
            ..options(mm(60.0))
        })
    };
    let cut = plate(30, 10);
    sound(&cut);
    assert!(cut.holes() == 0 && cut.areas.len() > 30 && !cut.too_many());
    let left = plate(250, 4);
    assert!(left.holes() > 60_000 && left.too_many());
}

/// A noisy picture has edges everywhere: no line crosses itself, none is lost.
#[test]
fn noise_gives_sound_areas() {
    let mut seed = 7_u32;
    let mut grey = Vec::new();
    for _ in 0..120 * 90 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        grey.push((seed >> 16) as u8);
    }
    let img = Pixels::from_fn(120, 90, |x, y| {
        image::LumaA([grey[(y * 120 + x) as usize], 255])
    });
    let p = read(&png(&img)).unwrap();
    for min_line in [0.0, 0.25] {
        for mirror in [false, true] {
            let art = p.trace(&Options {
                min_line: mm(min_line),
                mirror,
                ..options(mm(12.0))
            });
            assert!(!art.areas.is_empty());
            sound(&art);
        }
    }
}

/// A large picture is worked on in fewer cells, its proportions stay exact.
#[test]
fn a_large_picture_keeps_its_size() {
    let img = drawn(3001, 1500, |x, y| {
        (300.0..2700.0).contains(&x) && (300.0..1200.0).contains(&y)
    });
    let p = read(&png(&img)).unwrap();
    assert!(p.w <= GRID as usize && p.h <= GRID as usize);
    let art = p.trace(&options(mm(300.1)));
    assert_eq!(art.areas.len(), 1);
    assert!(art.corners() < 20, "{}", art.corners());
    assert!(
        (area_mm2(&art) - 240.0 * 90.0).abs() < 1.0,
        "{}",
        area_mm2(&art)
    );
}

/// Damaged, cut, empty, foreign and too large files are refused with a reason.
#[test]
fn bad_files_are_refused() {
    let good = png(&drawn(64, 64, |x, _| x < 32.0));
    for n in 0..good.len() {
        let _ = read(&good[..n]); // no panic
        let mut bad = good.clone();
        bad[n] ^= 0xff;
        let _ = read(&bad).map(|p| p.trace(&options(mm(5.0))));
    }
    assert!(read(&good[..good.len() / 2])
        .unwrap_err()
        .contains("damaged"));
    assert!(read(b"").is_err() && read(b"GIF89a\x01\x00\x01\x00").is_err());
    assert!(read(b"hello, this is text")
        .unwrap_err()
        .contains("not a PNG"));
    // a BMP header that promises 60000 x 60000 pixels
    let mut bmp = b"BM".to_vec();
    bmp.extend(54_u32.to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(54_u32.to_le_bytes());
    bmp.extend(40_u32.to_le_bytes());
    bmp.extend(60_000_i32.to_le_bytes());
    bmp.extend(60_000_i32.to_le_bytes());
    bmp.extend(1_u16.to_le_bytes());
    bmp.extend(24_u16.to_le_bytes());
    bmp.extend([0; 24]);
    let why = read(&bmp).unwrap_err();
    assert!(
        why.contains("million") || why.contains("too large"),
        "{why}"
    );
}

/// JPG and BMP are read like PNG.
#[test]
fn jpg_and_bmp_give_the_same_area() {
    let img = image::DynamicImage::ImageLumaA8(drawn(200, 200, |x, y| {
        (x - 100.0).hypot(y - 100.0) < 60.0
    }))
    .to_rgb8();
    for f in [
        image::ImageFormat::Jpeg,
        image::ImageFormat::Bmp,
        image::ImageFormat::Png,
    ] {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, f).unwrap();
        let art = read(&out.into_inner()).unwrap().trace(&options(mm(20.0)));
        assert_eq!(art.areas.len(), 1, "{f:?}");
        let want = std::f64::consts::PI * 36.0;
        assert!(
            (area_mm2(&art) - want).abs() < 0.01 * want,
            "{f:?} {}",
            area_mm2(&art)
        );
    }
}

/// A JPG that ends anywhere before its end marker is refused, also when it has a preview with an end marker of its
/// own in a header; bytes behind the end are not looked at.
#[test]
fn a_cut_jpg_is_refused() {
    let img = image::DynamicImage::ImageLumaA8(drawn(200, 200, |x, y| {
        (x - 100.0).hypot(y - 100.0) < 60.0
    }))
    .to_rgb8();
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    let plain = out.into_inner();
    let mut preview = vec![0xFF, 0xD8, 0xFF, 0xE5, 0, 10];
    preview.extend([0xFF, 0xDA, 0, 2, 7, 7, 0xFF, 0xD9]);
    preview.extend(&plain[2..]);
    for whole in [plain, preview] {
        assert!(read(&whole).is_ok());
        for n in 0..whole.len() {
            assert!(read(&whole[..n]).is_err(), "{n} of {} bytes", whole.len());
        }
        let why = read(&whole[..whole.len() * 3 / 4]).unwrap_err();
        assert!(why.contains("not complete"), "{why}");
        let mut longer = whole;
        longer.extend(*b"more");
        assert!(read(&longer).is_ok());
    }
}

/// A picture over [`GRID`] whose size is no multiple of a cell ends where the picture ends.
#[test]
fn a_picture_that_fills_no_whole_cells_keeps_its_size() {
    for (w, h) in [(3001, 1001), (2049, 1025), (1500, 2999), (20_000, 21)] {
        let mut o = options(mm(100.0));
        o.min_line = 0;
        let art = cells(&drawn(w, h, |_, _| true)).trace(&o);
        let pts = &art.areas[0].outer;
        for (max, size) in [
            (pts.iter().map(|p| p.x).max(), art.width),
            (pts.iter().map(|p| p.y).max(), art.height),
            (pts.iter().map(|p| -p.x).max(), art.width),
            (pts.iter().map(|p| -p.y).max(), art.height),
        ] {
            let off = (max.unwrap() - size / 2).abs();
            assert!(off < mm(0.001), "{w} × {h}: {off}");
        }
        // a line in the middle stays in the middle
        let half = f64::from(w) / 2.0;
        let art = cells(&drawn(w, h, |x, _| x < half)).trace(&o);
        let right = art.areas[0].outer.iter().map(|p| p.x).max().unwrap();
        assert!(
            right.abs() < mm(100.0) / i64::from(w) * 2,
            "{w} × {h}: {right}"
        );
    }
}

/// The distances the thin-line filter works with, against the plain definition.
#[test]
fn distances_are_exact() {
    let (w, h) = (23, 17);
    let mut seed = 3_u32;
    for _ in 0..20 {
        let set: Vec<bool> = (0..w * h)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                !(seed >> 16).is_multiple_of(9)
            })
            .collect();
        let d = distance2(&set, w, h);
        for (i, d) in d.iter().enumerate() {
            let near = (0..w * h).filter(|j| !set[*j]).map(|j| {
                let (dx, dy) = ((i % w).abs_diff(j % w), (i / w).abs_diff(j / w));
                (dx * dx + dy * dy) as i64
            });
            assert_eq!(*d, near.min().unwrap());
        }
    }
}
