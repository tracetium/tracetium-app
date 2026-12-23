//! Pick-and-place "Center" point (the model notes Round 11, main's comparison with RefEDA's own P&P): the exact pad
//! bounding box – signed shape offsets, rotated shapes, custom outlines, different top / inner / bottom shapes,
//! hole offsets and slots – checked against an independent reader (gerbonara renders the copper Gerbers; its object
//! bounding boxes per part must equal `pad_bbox_exact`), plus the pad-less (0, 0) option.

use std::collections::HashMap;
use std::process::Command;

use tr_model::{
    units::mm, Board, BoardBuilder, Contour, Hole, HoleKind, Layer, PadShape, PadShapeKind,
    PadStack, Point, Rect, Shape, Side,
};
use tr_out::assembly::{
    pad_bbox_exact, pad_center, pick_and_place_csv, place_point, PlacePoint, PnpOptions, Variant,
};
use tr_out::gerber::{write_gerber, GerberOptions};
use tr_out::image::{layer_image, OutLayer};

const PITCH_MM: f64 = 40.0;
const COLS: usize = 10;

fn have_gerbonara() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.next() % 1_000_000) as f64 / 1_000_000.0 * (hi - lo)
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[(self.next() % v.len() as u64) as usize]
    }
}

fn random_shape(r: &mut Rng) -> PadShape {
    let kind = match r.next() % 7 {
        0 => PadShapeKind::Round,
        1 => PadShapeKind::Rect,
        2 => PadShapeKind::RoundedRect {
            radius_pct: r.pick(&[10, 25, 50, 100]),
        },
        3 => PadShapeKind::Octagon,
        4 => PadShapeKind::Chamfered {
            chamfer_pct: r.pick(&[20, 50]),
            corners: r.pick(&[0b0001, 0b0110, 0b1111]),
        },
        5 => {
            // asymmetric custom outline (an L) away from the pad centre
            let s = mm(r.f(0.4, 1.5));
            let pts = [(0, 0), (3, 0), (3, 1), (1, 1), (1, 2), (0, 2)]
                .map(|(x, y)| Point::new(x * s - s / 2, y * s - s / 3));
            return PadShape::Custom {
                shape: Shape::new(Contour::from_points(pts)),
            };
        }
        _ => PadShapeKind::Round,
    };
    let sx = r.f(0.5, 3.0);
    let sy = if r.next().is_multiple_of(3) {
        sx
    } else {
        r.f(0.5, 3.0)
    };
    let offset = if r.next().is_multiple_of(2) {
        Point::mm(r.f(-1.0, 1.0), r.f(-1.0, 1.0))
    } else {
        Point::ORIGIN
    };
    PadShape::Simple {
        kind,
        size_x: mm(sx),
        size_y: mm(sy),
        offset,
    }
}

/// `n` parts on a grid, each with 1–4 pads of random shapes, offsets, rotations and stacks.
fn board(seed: u64, n: usize) -> Board {
    let mut r = Rng(seed);
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::mm(-PITCH_MM, -PITCH_MM),
        Point::mm(PITCH_MM * COLS as f64, PITCH_MM * (n / COLS + 1) as f64),
    )));
    let rots = [0.0, 90.0, 180.0, 270.0, 30.0, 45.0, 137.5];
    for i in 0..n {
        let c0 = Point::mm(PITCH_MM * (i % COLS) as f64, PITCH_MM * (i / COLS) as f64);
        let side = if r.next().is_multiple_of(3) {
            Side::Bottom
        } else {
            Side::Top
        };
        let c = b.add_component(&format!("U{}", i + 1), "FP", c0, 0.0, side);
        for k in 0..1 + r.next() % 4 {
            let at = c0 + Point::mm(r.f(-6.0, 6.0), r.f(-6.0, 6.0));
            let name = format!("{}", k + 1);
            let id = if r.next().is_multiple_of(2) {
                let layer = if side == Side::Bottom {
                    Layer::Copper(3)
                } else {
                    Layer::Copper(0)
                };
                b.add_smd_pad(Some(c), &name, at, layer, random_shape(&mut r), None)
            } else {
                let mut hole = Hole::round(mm(r.f(0.3, 0.6)), true);
                if r.next().is_multiple_of(3) {
                    hole.offset = Point::mm(r.f(-0.2, 0.2), r.f(-0.2, 0.2));
                }
                let id = b.add_th_pad(Some(c), &name, at, random_shape(&mut r), hole, None);
                let (mid, bottom) = (random_shape(&mut r), random_shape(&mut r));
                let per = r.next().is_multiple_of(3).then(|| random_shape(&mut r));
                if let PadStack::Through {
                    mid: m,
                    bottom: bt,
                    per_layer,
                    ..
                } = &mut b.pad_mut(id).unwrap().stack
                {
                    *m = mid;
                    *bt = bottom;
                    if let Some(p) = per {
                        per_layer.insert(2, p);
                    }
                }
                id
            };
            b.pad_mut(id).unwrap().rotation = r.pick(&rots);
        }
    }
    b.build()
}

/// gerbonara bounding box of all copper objects per grid cell, for the copper layers in `layers` of each part.
fn reader_boxes(
    board: &Board,
    layers: &[u8],
    tag: &str,
) -> HashMap<(i64, i64), (i64, i64, i64, i64)> {
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("place_point_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();
    for &l in layers {
        let mut img = layer_image(board, OutLayer::Copper(l));
        let p = dir.join(format!("l{l}.gbr"));
        std::fs::write(&p, write_gerber(&mut img, board, &GerberOptions::default())).unwrap();
        paths.push(p);
    }
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/flash_bbox.py"))
        .args(&paths)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pitch = (PITCH_MM * 1e6) as i64;
    let mut m: HashMap<(i64, i64), (i64, i64, i64, i64)> = HashMap::new();
    for l in String::from_utf8(out.stdout).unwrap().lines() {
        let v: Vec<i64> = l.split(' ').map(|s| s.parse().unwrap()).collect();
        let (cx, cy) = ((v[0] + v[2]) / 2, (v[1] + v[3]) / 2);
        let key = (
            (cx as f64 / pitch as f64).round() as i64,
            (cy as f64 / pitch as f64).round() as i64,
        );
        let e = m
            .entry(key)
            .or_insert((i64::MAX, i64::MAX, i64::MIN, i64::MIN));
        *e = (e.0.min(v[0]), e.1.min(v[1]), e.2.max(v[2]), e.3.max(v[3]));
    }
    m
}

fn nm(c: tr_model::Coord) -> i64 {
    tr_out::geom::nm(c)
}

fn cell(p: Point) -> (i64, i64) {
    let pitch = PITCH_MM * 1e6;
    (
        (nm(p.x) as f64 / pitch).round() as i64,
        (nm(p.y) as f64 / pitch).round() as i64,
    )
}

/// Union of `pad_bbox_exact` over the part's pads for the given layers (holes excluded: copper only).
fn our_copper_box(board: &Board, c: &tr_model::Component, layers: &[u8]) -> Option<Rect> {
    let mut r = Rect::EMPTY;
    for p in board.pads_of(c.id) {
        let mut q = p.clone();
        q.hole = None;
        let b = pad_bbox_exact(&q, board.copper_count(), layers.iter().copied());
        if b.min.x <= b.max.x {
            r.include(b.min);
            r.include(b.max);
        }
    }
    (r.min.x <= r.max.x).then_some(r)
}

/// gerbonara's rendered copper extent of every part equals the exact pad box (all layers and per layer), ±3 nm
/// (custom outlines flattened identically on both sides; the reader works in float mm).
#[test]
fn exact_pad_box_matches_gerbonara() {
    if !have_gerbonara() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara not installed");
        return;
    }
    let b = board(0x5eed_1234, 120);
    let mut checked = 0;
    let mut conservative_off = 0;
    for layers in [vec![0u8, 1, 2, 3], vec![0], vec![2], vec![3]] {
        let tag = layers.iter().map(|l| l.to_string()).collect::<String>();
        let rb = reader_boxes(&b, &layers, &tag);
        for c in b.components().iter() {
            let ours = our_copper_box(&b, c, &layers);
            let theirs = rb.get(&cell(c.position));
            match (ours, theirs) {
                (None, None) => {}
                (Some(o), Some(&(x0, y0, x1, y1))) => {
                    let d = [
                        nm(o.min.x) - x0,
                        nm(o.min.y) - y0,
                        nm(o.max.x) - x1,
                        nm(o.max.y) - y1,
                    ];
                    assert!(
                        d.iter().all(|e| e.abs() <= 3),
                        "{} layers {layers:?}: ours {o:?} reader ({x0},{y0})-({x1},{y1}) diff {d:?}",
                        c.designator
                    );
                    checked += 1;
                    if layers.len() == 4 {
                        // sensitivity: the model's symmetric `Pad::bbox` (copper only) misses the reader on many parts
                        let mut m = Rect::EMPTY;
                        for p in b.pads_of(c.id) {
                            let mut q = p.clone();
                            q.hole = None;
                            let pb = q.bbox();
                            m.include(pb.min);
                            m.include(pb.max);
                        }
                        if (nm(m.min.x) - x0).abs() > 1000 || (nm(m.max.y) - y1).abs() > 1000 {
                            conservative_off += 1;
                        }
                    }
                }
                (o, t) => panic!(
                    "{} layers {layers:?}: ours {o:?} reader {t:?}",
                    c.designator
                ),
            }
        }
    }
    assert!(checked > 300, "{checked}");
    assert!(
        conservative_off > 30,
        "oracle sensitivity: {conservative_off}"
    );
}

/// The model's conservative `Pad::bbox` would move the centre of an asymmetric part; the exact box does not.
#[test]
fn shape_offset_moves_the_centre_one_way() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = b.add_component("J1", "HDR", Point::mm(10.0, 10.0), 0.0, Side::Top);
    let shape = PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(2.0),
        size_y: mm(1.0),
        offset: Point::mm(0.5, 0.0),
    };
    // two pads 2.54 mm apart, copper offset +0.5 mm in X (the hole stays on the pad position)
    b.add_th_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        shape.clone(),
        Hole::round(mm(0.8), true),
        None,
    );
    b.add_th_pad(
        Some(c),
        "2",
        Point::mm(12.54, 10.0),
        shape,
        Hole::round(mm(0.8), true),
        None,
    );
    let board = b.build();
    let comp = board.component_by_designator("J1").unwrap();
    // copper x: 10 + 0.5 − 1 = 9.5 … 12.54 + 0.5 + 1 = 14.04 → centre 11.77; y ±0.5 → 10
    assert_eq!(
        place_point(&board, comp, PlacePoint::PadCenter),
        Point::mm(11.77, 10.0)
    );
    // rotated 90°: offset turns to +Y
    let mut b = BoardBuilder::from_board(board);
    let ids: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    for id in ids {
        b.pad_mut(id).unwrap().rotation = 90.0;
    }
    let board = b.build();
    let comp = board.component_by_designator("J1").unwrap();
    // x: hole ±0.4 vs copper ±0.5 → 9.5 … 13.04 → 11.27; y: 10 + 0.5 ± 1 → 9.5 … 11.5 → 10.5
    assert_eq!(
        place_point(&board, comp, PlacePoint::PadCenter),
        Point::mm(11.27, 10.5)
    );
}

/// Hole offset (turns with the pad), slot ends (overall length) and a non-plated hole without copper.
#[test]
fn holes_count_with_offset_and_slot_length() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = b.add_component("MH", "SLOT", Point::mm(0.0, 0.0), 0.0, Side::Top);
    let mut slot = Hole::round(mm(1.0), false);
    slot.kind = HoleKind::Slot {
        length: mm(3.0),
        rotation: 0.0,
    };
    let empty = PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: 0,
        size_y: 0,
        offset: Point::ORIGIN,
    };
    let id = b.add_th_pad(Some(c), "", Point::mm(5.0, 5.0), empty, slot, None);
    let board = b.build();
    let p = board.pad(id).unwrap();
    // overall length 3 mm along X: x 3.5 … 6.5, y 4.5 … 5.5 (not 1.5 + 0.5 as the model's conservative box)
    let r = pad_bbox_exact(p, 2, 0..2);
    assert_eq!(r, Rect::new(Point::mm(3.5, 4.5), Point::mm(6.5, 5.5)));
    let mut q = p.clone();
    q.rotation = 90.0;
    assert_eq!(
        pad_bbox_exact(&q, 2, 0..2),
        Rect::new(Point::mm(4.5, 3.5), Point::mm(5.5, 6.5))
    );
    q.rotation = 90.0;
    q.hole = Some(Hole {
        offset: Point::mm(0.3, 0.0),
        ..Hole::round(mm(1.0), true)
    });
    // offset +0.3 in X turns to +0.3 in Y
    assert_eq!(
        pad_bbox_exact(&q, 2, 0..2),
        Rect::new(Point::mm(4.5, 4.8), Point::mm(5.5, 5.8))
    );
}

/// `PadCenterSide`: a bottom part's through-hole pads count with their bottom shape only; SMD pads always count.
#[test]
fn side_variant_uses_the_component_side_shape() {
    let mut b = BoardBuilder::new(4, mm(1.6));
    let c = b.add_component("J2", "HDR", Point::mm(0.0, 0.0), 0.0, Side::Bottom);
    let small = PadShape::round(mm(1.0));
    let id = b.add_th_pad(
        Some(c),
        "1",
        Point::mm(0.0, 0.0),
        small,
        Hole::round(mm(0.5), true),
        None,
    );
    if let PadStack::Through { top, .. } = &mut b.pad_mut(id).unwrap().stack {
        *top = PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mm(4.0),
            size_y: mm(1.0),
            offset: Point::mm(1.0, 0.0),
        };
    }
    b.add_smd_pad(
        Some(c),
        "2",
        Point::mm(0.0, -3.0),
        Layer::Copper(3),
        PadShape::round(mm(1.0)),
        None,
    );
    let board = b.build();
    let comp = board.component_by_designator("J2").unwrap();
    // all layers: x −1 … 3 (top rect), y −3.5 … 0.5 → (1, −1.5)
    assert_eq!(
        place_point(&board, comp, PlacePoint::PadCenter),
        Point::mm(1.0, -1.5)
    );
    // bottom only: x −0.5 … 0.5, y −3.5 … 0.5 → (0, −1.5)
    assert_eq!(
        place_point(&board, comp, PlacePoint::PadCenterSide),
        Point::mm(0.0, -1.5)
    );
}

/// Parts without pads: reference point by default, (0, 0) of the placement origin with `padless_at_origin`.
#[test]
fn padless_parts_at_origin_on_request() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.add_component("SW1", "SW", Point::mm(7.0, 8.0), 90.0, Side::Top);
    let board = b.build();
    let comp = board.component_by_designator("SW1").unwrap();
    assert_eq!(pad_center(&board, comp, PlacePoint::PadCenter), None);
    let mut o = PnpOptions {
        origin: Some(Point::mm(1.0, 1.0)),
        point: PlacePoint::PadCenter,
        ..Default::default()
    };
    let csv = |o: &PnpOptions| {
        String::from_utf8(pick_and_place_csv(&board, &Variant::default(), o)).unwrap()
    };
    assert!(
        csv(&o).contains("SW1,,SW,Top,6.0000,7.0000,90.000\r\n"),
        "{}",
        csv(&o)
    );
    o.padless_at_origin = true;
    assert!(
        csv(&o).contains("SW1,,SW,Top,0.0000,0.0000,90.000\r\n"),
        "{}",
        csv(&o)
    );
    o.point = PlacePoint::Reference;
    assert!(
        csv(&o).contains("SW1,,SW,Top,6.0000,7.0000,90.000\r\n"),
        "reference point ignores the flag"
    );
}

mod bom {
    use tr_model::{units::mm, BoardBuilder, Point, Side};
    use tr_out::assembly::{
        bom_csv, bom_csv_with, bom_lines, bom_lines_with, BomColumn, BomOptions, Variant,
    };

    fn board() -> tr_model::Board {
        let mut b = BoardBuilder::new(2, mm(1.6));
        // (designator, comment, footprint, MPN, tolerance)
        for (d, v, fp, mpn, tol) in [
            ("R1", "10k", "R0603", "MPN-10K", "1%"),
            ("R2", "10K", "R0603", "MPN-10K", "5%"),
            ("R10", "10k", "R0603", "MPN-10K", "1%"),
            ("R3", "10k", "R0805", "MPN-10K", "1%"),
            ("C1", "100n", "C0402", "MPN-100N", ""),
            ("H1", "", "HOLE", "", ""),
        ] {
            let id = b.add_component(d, fp, Point::mm(0.0, 0.0), 0.0, Side::Top);
            let c = b.component_mut(id).unwrap();
            c.comment = v.into();
            if !mpn.is_empty() {
                c.parameters.insert("MPN".into(), mpn.into());
            }
            if !tol.is_empty() {
                c.parameters.insert("Tolerance".into(), tol.into());
            }
        }
        b.build()
    }

    /// Default options keep the old grouping byte for byte.
    #[test]
    fn default_options_are_the_old_bom() {
        let b = board();
        let v = Variant {
            not_fitted: ["R10".to_string()].into(),
        };
        assert_eq!(
            bom_lines(&b, &v),
            bom_lines_with(&b, &v, &BomOptions::default())
        );
        assert_eq!(
            bom_csv(&b, &v),
            bom_csv_with(&b, &v, &BomOptions::default())
        );
        // R1 and R10 differ only in fitted state; R2 in comment and tolerance
        assert_eq!(bom_lines(&b, &v).len(), 6);
    }

    /// Grouped by MPN + footprint (the reference OutJob's columns): R1, R2, R10 are one line; columns outside the
    /// grouping that disagree list their distinct values; not-fitted parts and excluded designators can be left out.
    #[test]
    fn grouping_columns_and_filters() {
        let b = board();
        let mut o = BomOptions {
            group_by: Some(vec![BomColumn::Param("MPN".into()), BomColumn::Footprint]),
            ..Default::default()
        };
        let v = Variant::default();
        let l = bom_lines_with(&b, &v, &o);
        let des: Vec<String> = l.iter().map(|l| l.designators.join(" ")).collect();
        assert_eq!(des, ["C1", "H1", "R1 R2 R10", "R3"]);
        let r = &l[2];
        assert_eq!(r.value, "10k, 10K");
        assert_eq!(
            r.params,
            [
                ("MPN".to_string(), "MPN-10K".to_string()),
                ("Tolerance".to_string(), "1%, 5%".to_string())
            ]
        );
        // a parameter missing on some parts of a line shows as an empty distinct value
        o.group_by = Some(vec![BomColumn::Footprint]);
        let l = bom_lines_with(&b, &v, &o);
        assert_eq!(l.len(), 4);
        // filters
        o.group_by = Some(vec![BomColumn::Param("MPN".into()), BomColumn::Footprint]);
        o.exclude = ["H1".to_string()].into();
        o.omit_not_fitted = true;
        let v = Variant {
            not_fitted: ["R2".to_string()].into(),
        };
        let csv = String::from_utf8(bom_csv_with(&b, &v, &o)).unwrap();
        assert_eq!(
            csv,
            "Line,Quantity,Designators,Value,Footprint,MPN,Tolerance,Fitted\r\n\
             1,1,C1,100n,C0402,MPN-100N,,Yes\r\n\
             2,2,\"R1, R10\",10k,R0603,MPN-10K,1%,Yes\r\n\
             3,1,R3,10k,R0805,MPN-10K,1%,Yes\r\n"
        );
        // without omit_not_fitted the not-fitted part keeps its own "No" line
        o.omit_not_fitted = false;
        let l = bom_lines_with(&b, &v, &o);
        assert_eq!(l.last().unwrap().designators, ["R2"]);
        assert!(!l.last().unwrap().fitted);
    }
}
