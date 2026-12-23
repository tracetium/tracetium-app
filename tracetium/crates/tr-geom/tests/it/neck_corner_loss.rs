//! How much copper the pour's min-width opening takes at convex corners
//! (run 40, DESIGN.md §7b addendum 2). The opening (radius `h = min_neck / 2`)
//! also rounds every convex corner of the fill, which a neck removal that only
//! cuts narrow passages would keep sharp. Whether RefEDA rounds them is
//! UNVERIFIED; these tests bound what the difference can cost in main's
//! a local reference test XOR oracle: per convex corner of interior angle θ the opening
//! removes `h² (cot(θ/2) − (π − θ)/2)` – 0.00086 mm² for a right angle at the
//! RefEDA default of 5 mil, 0.017 mm² for a 20° tip.

use tr_geom::boolean::{area, ip, Shapes};
use tr_geom::neck::opening;
use tr_geom::shape::{Coord, Pt, MM, UM};

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

fn poly(pts: &[(Coord, Coord)]) -> Shapes {
    vec![vec![pts.iter().map(|&(x, y)| ip(Pt::new(x, y))).collect()]]
}

/// Area removed by an opening of radius `h` at a convex corner of interior angle `theta`.
fn corner_loss(h: f64, theta: f64) -> f64 {
    h * h * (1.0 / (theta / 2.0).tan() - (std::f64::consts::PI - theta) / 2.0)
}

fn mm2(a: f64) -> f64 {
    a / (MM as f64 * MM as f64)
}

#[test]
fn right_angle_corners_lose_h2_times_one_minus_pi_over_4() {
    let h = 5 * MIL / 2;
    let tol = 5 * UM;
    let sq = poly(&[(0, 0), (50 * MM, 0), (50 * MM, 50 * MM), (0, 50 * MM)]);
    let lost = mm2(area(&sq) - area(&opening(&sq, h, tol)));
    let want = 4.0 * mm2(corner_loss(h as f64, std::f64::consts::FRAC_PI_2));
    // polygonized disks (chord tolerance `tol`) leave a little more copper
    assert!(
        lost > 0.5 * want && lost < 1.5 * want,
        "lost {lost} mm², model {want} mm²"
    );
    assert!(lost < 0.01, "4 right-angle corners at 5 mil: {lost} mm²");
}

#[test]
fn acute_tip_loss_matches_the_corner_formula() {
    let h = 5 * MIL / 2;
    let tol = 5 * UM;
    // isosceles triangle, 20° tip at the origin, 10 mm long: the two base
    // corners are 80° each
    let l = 10 * MM;
    let half = 10f64.to_radians();
    let y = (l as f64 * half.tan()) as Coord;
    let tri = poly(&[(0, 0), (l, -y), (l, y)]);
    let lost = mm2(area(&tri) - area(&opening(&tri, h, tol)));
    let want =
        mm2(corner_loss(h as f64, 20f64.to_radians())
            + 2.0 * corner_loss(h as f64, 80f64.to_radians()));
    assert!(
        lost > 0.8 * want && lost < 1.25 * want,
        "lost {lost} mm², model {want} mm²"
    );
}

#[test]
fn corner_loss_is_small_against_the_corpus_xor() {
    // a pour with 400 convex cusps of 30° (two pad clearances meeting) at
    // 5 mil necks: well under 1 % of main's 689 mm² XOR sum
    let per = mm2(corner_loss((5 * MIL / 2) as f64, 30f64.to_radians()));
    assert!(400.0 * per < 6.89, "{}", 400.0 * per);
}

// ---- RefEDA probe P1 (main R20261105T0308, black box): the POUR's neck
// removal keeps corners. `neck::opening` above stays the DRC's morphology
// (neck sites); the pour uses `pour::remove_necks` since run 45.

fn mm(v: f64) -> Coord {
    (v * MM as f64).round() as Coord
}

fn vertices(s: &Shapes) -> Vec<Pt> {
    s.iter()
        .flatten()
        .flatten()
        .map(|p| tr_geom::boolean::pt(*p))
        .collect()
}

#[test]
fn probe_p1_square_keeps_its_corners_at_5_mil() {
    let h = 5 * MIL / 2;
    let sq = poly(&[
        (mm(10.0), mm(10.0)),
        (mm(60.0), mm(10.0)),
        (mm(60.0), mm(60.0)),
        (mm(10.0), mm(60.0)),
    ]);
    let out = tr_geom::pour::remove_necks(&sq, h, 5 * UM, None);
    let a = mm2(area(&out));
    println!("P1 square: {a:.6} mm²");
    // RefEDA: one region, the four zone corners exactly, 2500.0000 mm²
    assert!((a - 2500.0).abs() < 1e-6, "{a}");
    let v = vertices(&out);
    for c in [(10.0, 10.0), (60.0, 10.0), (60.0, 60.0), (10.0, 60.0)] {
        let c = Pt::new(mm(c.0), mm(c.1));
        assert!(
            v.iter()
                .any(|p| (p.x - c.x).abs() <= 2 * tr_geom::boolean::GRID
                    && (p.y - c.y).abs() <= 2 * tr_geom::boolean::GRID),
            "corner {c:?} lost"
        );
    }
    // idempotent
    let again = tr_geom::pour::remove_necks(&out, h, 5 * UM, None);
    assert!((mm2(area(&again)) - a).abs() < 1e-9);
}

#[test]
fn probe_p1_acute_tips_are_cut_flat_by_a_neck_width_chord() {
    let h = 5 * MIL / 2;
    let tri = poly(&[
        (mm(10.0), mm(10.0)),
        (mm(60.0), mm(10.0)),
        (mm(60.0), mm(60.0)),
    ]);
    let out = tr_geom::pour::remove_necks(&tri, h, 5 * UM, None);
    let a = mm2(area(&out));
    println!("P1 triangle: {a:.6} mm², vertices {:?}", vertices(&out));
    // RefEDA: 1249.9805 mm², 5 vertices – each 45° tip cut by a 0.127 mm chord
    assert!((a - 1249.9805).abs() < 2e-4, "{a}");
    // the model: per tip h² / tan(θ/2)
    let want = 1250.0 - 2.0 * mm2((h as f64).powi(2) / 22.5f64.to_radians().tan());
    assert!((a - want).abs() < 1e-5, "{a} vs model {want}");
    let v = vertices(&out);
    assert_eq!(v.len(), 5, "{v:?}");
    // RefEDA's cut points (mm, 4 decimals) and the 90° corner kept; RefEDA's
    // own points sit up to 0.8 µm off the exact chord (0.1265 mm long, ends
    // 0.1657 / 0.1649 mm from the tip, not 2 × 0.16593), so 1 µm
    for c in [
        (10.1166, 10.1166),
        (10.1657, 10.0),
        (60.0, 59.8343),
        (59.8834, 59.8834),
        (60.0, 10.0),
    ] {
        let c = Pt::new(mm(c.0), mm(c.1));
        assert!(
            v.iter()
                .any(|p| (p.x - c.x).abs() <= UM && (p.y - c.y).abs() <= UM),
            "no vertex at {c:?}: {v:?}"
        );
    }
}

#[test]
fn neck_removal_still_removes_a_thin_bridge() {
    // two 5 mm squares joined by a 0.1 mm wide, 2 mm long bridge: at 5 mil the
    // bridge goes, the squares keep their corners (incl. where the bridge was)
    let h = 5 * MIL / 2;
    let s = poly(&[
        (0, 0),
        (mm(5.0), 0),
        (mm(5.0), mm(2.45)),
        (mm(7.0), mm(2.45)),
        (mm(7.0), 0),
        (mm(12.0), 0),
        (mm(12.0), mm(5.0)),
        (mm(7.0), mm(5.0)),
        (mm(7.0), mm(2.55)),
        (mm(5.0), mm(2.55)),
        (mm(5.0), mm(5.0)),
        (0, mm(5.0)),
    ]);
    let out = tr_geom::pour::remove_necks(&s, h, 5 * UM, None);
    assert_eq!(out.len(), 2, "bridge kept");
    let a = mm2(area(&out));
    assert!((a - 50.0).abs() < 1e-4, "{a}");
}

/// Run 47: a rectangle rotated by an arbitrary angle has integer vertices,
/// so its right angles come out at 90° ± ~1e-5 rad. The acute-tip test used
/// `cos θ < −1e-9`, so about half of them were cut flat (−h² each) instead of
/// kept sharp. Every corner must be kept, at every rotation.
#[test]
fn rotated_rectangles_keep_all_four_corners() {
    let h = 5 * MIL / 2;
    let (cx, cy) = (mm(30.0), mm(30.0));
    let (hw, hh) = (mm(7.3), mm(3.1));
    let mut cut = 0;
    for k in 0..90 {
        let a = (k as f64 * 4.0 + 0.37).to_radians();
        let (c, s) = (a.cos(), a.sin());
        let pts: Vec<(Coord, Coord)> = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
            .iter()
            .map(|&(x, y)| {
                (
                    cx + (x as f64 * c - y as f64 * s).round() as Coord,
                    cy + (x as f64 * s + y as f64 * c).round() as Coord,
                )
            })
            .collect();
        let r = poly(&pts);
        let out = tr_geom::pour::remove_necks(&r, h, 5 * UM, None);
        let lost = area(&r) - area(&out);
        // a flat-cut right angle loses h², a rounded one 0.21 h²; a kept one
        // only the regrowth's 1–2 nm slivers along the edges (≤ 0.03 h² here)
        if lost > 0.1 * (h as f64).powi(2) {
            cut += 1;
            println!(
                "rotation {:.2}°: lost {:.3} h²",
                a.to_degrees(),
                lost / (h as f64).powi(2)
            );
        }
    }
    assert_eq!(cut, 0, "{cut} of 90 rotated rectangles lost corners");
}

/// Run 47: overlay output splits straight edges (a 1–2 nm stair where
/// another boundary met the edge, e.g. a tangent point of an earlier
/// regrowth). A corner whose edge was split closer than its tangent point
/// failed the edge-length test, and the far part of the split edge counted
/// as "another edge near the disk centre" – the corner was rounded. Corner
/// arms are now maximal straight runs (`pour::corner_patches`).
#[test]
fn corners_on_split_edges_are_kept() {
    let h = 5 * MIL / 2;
    let g = tr_geom::boolean::GRID;
    // a 5 × 3 mm rectangle whose bottom edge has a 1 nm stair 30 µm from the
    // lower-left corner (< h = 63.5 µm) and whose left edge carries an extra
    // collinear-ish vertex 20 µm above that corner
    let s = poly(&[
        (0, 0),
        (mm(0.030), 0),
        (mm(0.030), g),
        (mm(5.0), g),
        (mm(5.0), mm(3.0)),
        (0, mm(3.0)),
        (g, mm(0.020)),
    ]);
    let out = tr_geom::pour::remove_necks(&s, h, 5 * UM, None);
    let lost = area(&s) - area(&out);
    let hh = (h as f64).powi(2);
    println!("split-edge rectangle: lost {:.4} h²", lost / hh);
    // four right angles kept: nothing but rounding slivers goes (a rounded
    // corner would take (1 − π/4) h² = 0.21 h²)
    assert!(lost < 0.1 * hh, "lost {:.4} h²", lost / hh);
    let v = vertices(&out);
    assert!(
        v.iter().any(|p| p.x.abs() <= 2 * g && p.y.abs() <= 2 * g),
        "lower-left corner lost"
    );
}

/// Probe P1c (run 52): the erosion join of the neck removal as one constant
/// (`model::NECK_EROSION`, `Miter` today). (a) two 5 mm squares joined by a
/// 0.1 × 2 mm bridge at 5 mil: `Miter` cuts the bridge flush (50.0000 mm²),
/// `Round` (exact disk opening) leaves a small lens stub in each bridge
/// mouth, inside the bridge (0.98 h² for both mouths). (b) a 0.3 mm strip
/// leaving a 5 mm square's side at 25°–60°: both joins give the same copper
/// (a lone notch: the miter spike of the erosion is thin and the round
/// regrowth fills it), so probe P1c(b) cannot tell the answers apart – the
/// joins differ only where a spike meets other eroded boundary (a bridge
/// mouth, neck_props seed case 34). Both answers pinned; the default path =
/// the constant.
#[test]
fn probe_p1c_bridge_mouth_and_notch_both_answers() {
    use tr_geom::boolean::{difference, intersection};
    use tr_geom::pour::{remove_necks, remove_necks_with, NeckErosion};
    let h = 5 * MIL / 2;
    let tol = 5 * UM;
    let bridge = poly(&[
        (0, 0),
        (mm(5.0), 0),
        (mm(5.0), mm(2.45)),
        (mm(7.0), mm(2.45)),
        (mm(7.0), 0),
        (mm(12.0), 0),
        (mm(12.0), mm(5.0)),
        (mm(7.0), mm(5.0)),
        (mm(7.0), mm(2.55)),
        (mm(5.0), mm(2.55)),
        (mm(5.0), mm(5.0)),
        (0, mm(5.0)),
    ]);
    let squares = [
        poly(&[(0, 0), (mm(5.0), 0), (mm(5.0), mm(5.0)), (0, mm(5.0))]),
        poly(&[
            (mm(7.0), 0),
            (mm(12.0), 0),
            (mm(12.0), mm(5.0)),
            (mm(7.0), mm(5.0)),
        ]),
    ];
    let both: Shapes = squares.iter().flat_map(|s| s.iter().cloned()).collect();
    let miter = remove_necks_with(&bridge, h, tol, None, NeckErosion::Miter);
    let round = remove_necks_with(&bridge, h, tol, None, NeckErosion::Round);
    assert_eq!(miter.len(), 2, "miter: the bridge goes");
    assert!(
        (mm2(area(&miter)) - 50.0).abs() < 1e-4,
        "miter: flush, {}",
        mm2(area(&miter))
    );
    assert_eq!(round.len(), 2, "round: the bridge goes too");
    let stub = difference(&round, &both);
    let a_stub = area(&stub);
    let h2 = (h as f64).powi(2);
    println!(
        "P1c(a): miter {:.6} mm², round {:.6} mm², stubs {:.3} h²",
        mm2(area(&miter)),
        mm2(area(&round)),
        a_stub / h2
    );
    // each mouth keeps the part of the bridge a 2h disk centred in the
    // square reaches: two thin lenses, well under h² together
    assert!(
        a_stub > 0.01 * h2 && a_stub < 1.5 * h2,
        "round: lens stubs of {} h²",
        a_stub / h2
    );
    // the squares themselves are untouched (corners kept by the patches)
    assert!((mm2(area(&intersection(&round, &both))) - 50.0).abs() < 1e-4);
    for deg in [25.0f64, 30.0, 35.0, 45.0, 60.0] {
        let (s, c) = deg.to_radians().sin_cos();
        let (len, base) = (4.0, 0.3 / s);
        let notch = poly(&[
            (0, 0),
            (mm(5.0), 0),
            (mm(5.0), mm(3.0)),
            (mm(5.0 + len * s), mm(3.0 + len * c)),
            (mm(5.0 + len * s), mm(3.0 + base + len * c)),
            (mm(5.0), mm(3.0 + base)),
            (mm(5.0), mm(5.0)),
            (0, mm(5.0)),
        ]);
        let (nm, nr) = (
            remove_necks_with(&notch, h, tol, None, NeckErosion::Miter),
            remove_necks_with(&notch, h, tol, None, NeckErosion::Round),
        );
        let extra = area(&difference(&nr, &nm));
        let less = area(&difference(&nm, &nr));
        assert!(
            extra < 0.01 * h2 && less < 0.01 * h2,
            "{deg}°: the joins agree at a lone notch"
        );
        println!("P1c(b) {deg}°: miter {:.6} mm², round {:.6} mm², round keeps {:.3} h² more, {:.4} h² less", mm2(area(&nm)), mm2(area(&nr)), extra / h2, less / h2);
    }
    // the default path = the constant
    let dflt = remove_necks(&bridge, h, tol, None);
    let want = if tr_geom::model::NECK_EROSION == NeckErosion::Miter {
        &miter
    } else {
        &round
    };
    assert_eq!(area(&dflt), area(want));
    assert_eq!(
        tr_geom::pour::PourOpts::default().neck_erosion,
        NeckErosion::Miter
    );
}

/// Probe P1d (REFEDA_CHECKS.md, run 54): an isolated equilateral triangle of
/// side 0.85 mm at "remove necks" 15 mil (h = 0.1905 mm). Its inscribed
/// disk (r 0.245 mm) holds a 2h disk, so the opening keeps it; the three
/// 60° tips are cut flat at their 2h chords, which stand 0.16 mm from the
/// centre – a hexagon no 2h disk fits in, which the neck check reports.
/// `Keep` (the constant until RefEDA answers) leaves it, `Drop`
/// ([`drop_thin_pieces`]) removes it. Guards for `Drop`: a triangle of side
/// 1.3 mm (hexagon wide enough), a strip exactly 2h wide and a thin piece
/// wider than `THIN_PIECE_SPAN` · h stay; with a window only pieces strictly
/// inside it go.
#[test]
fn probe_p1d_thin_flat_cut_triangle_both_answers() {
    use tr_geom::neck::neck_sites;
    use tr_geom::pour::{drop_thin_pieces, remove_necks, PourOpts, ThinPieces, THIN_PIECE_SPAN};
    use tr_geom::shape::BBox;
    let w = 15 * MIL;
    let h = w / 2;
    let tol = 5 * UM;
    let tri = |side: f64, x0: f64| {
        let ht = side * 3f64.sqrt() / 2.0;
        poly(&[
            (mm(x0), 0),
            (mm(x0 + side), 0),
            (mm(x0 + side / 2.0), mm(ht)),
        ])
    };
    let small = remove_necks(&tri(0.85, 0.0), h, tol, None);
    assert_eq!(small.len(), 1, "Keep: the opening keeps the small triangle");
    let n_small = small[0][0].len();
    let sites = neck_sites(&small, w, tol);
    println!(
        "P1d: small triangle → {n_small}-gon of {:.6} mm², {} neck site(s)",
        mm2(area(&small)),
        sites.len()
    );
    assert!(n_small >= 6, "three flat tip cuts");
    assert_eq!(
        remove_necks(&tri(0.85, 0.0), h, tol, None),
        small,
        "deterministic"
    );
    assert!(
        !sites.is_empty() && sites.iter().all(|s| s.contacts == 0),
        "the hexagon is thinner than the min width"
    );
    assert!(
        drop_thin_pieces(small.clone(), h, tol, None).is_empty(),
        "Drop: the hexagon goes"
    );
    // a larger triangle keeps a 2h disk after its tip cuts
    let big = remove_necks(&tri(1.3, 3.0), h, tol, None);
    assert_eq!(big.len(), 1);
    assert!(neck_sites(&big, w, tol).is_empty());
    assert_eq!(
        drop_thin_pieces(big.clone(), h, tol, None),
        big,
        "Drop keeps a piece a 2h disk fits in"
    );
    // a strip 2h + 2 µm wide (the opening keeps it, ends rounded; one of
    // exactly 2h erodes to nothing and goes in the opening already) stays
    let sw = w + 2 * UM;
    let strip = poly(&[(mm(6.0), 0), (mm(7.0), 0), (mm(7.0), sw), (mm(6.0), sw)]);
    let strip_out = remove_necks(&strip, h, tol, None);
    assert_eq!(strip_out.len(), 1);
    assert!(area(&strip_out) > 0.9 * area(&strip));
    assert_eq!(drop_thin_pieces(strip_out.clone(), h, tol, None), strip_out);
    // locality: a thin piece wider than the span stays (a 1.9 h × 7 h bar)
    let bar = poly(&[
        (mm(9.0), 0),
        (mm(9.0) + (THIN_PIECE_SPAN + 1) * h, 0),
        (mm(9.0) + (THIN_PIECE_SPAN + 1) * h, 19 * h / 10),
        (mm(9.0), 19 * h / 10),
    ]);
    assert_eq!(drop_thin_pieces(bar.clone(), h, tol, None), bar);
    // window: the hexagon goes when strictly inside, stays when touching
    let bb = BBox {
        min: Pt::new(-mm(1.0), -mm(1.0)),
        max: Pt::new(mm(2.0), mm(2.0)),
    };
    assert!(drop_thin_pieces(small.clone(), h, tol, Some(bb)).is_empty());
    let edge = BBox {
        min: Pt::new(mm(0.3), -mm(1.0)),
        max: Pt::new(mm(2.0), mm(2.0)),
    };
    assert_eq!(drop_thin_pieces(small.clone(), h, tol, Some(edge)), small);
    // the default = the constant
    assert_eq!(PourOpts::default().thin_pieces, ThinPieces::Keep);
    // probe P1d answered (R20261105T2309): RefEDA drops the piece (run 59)
    assert_eq!(tr_geom::model::THIN_PIECES, ThinPieces::Drop);
}

/// Probe P1b (RefEDA R20261105T2309): the probe-P1 square at 5 mil necks
/// with two round clearances r 0.75 mm whose centres stand 1.55 mm apart
/// (a 0.05 mm web between them). RefEDA removes the web – one hole of
/// 3.5925 mm² around both – and ends each copper cusp in a straight chord
/// parallel to the line of centres, at the first pair of arc vertices whose
/// span is ≥ 0.127 mm ((±0.0687, ±0.2548) mm from the midpoint). tr-geom
/// (`model::CUSP_CUT`, run 60) cuts at exactly 2h = 0.127 mm
/// ((±0.0635, ±0.2372) mm for exact circles); without the cut the cusp ends
/// in the opening's h-disk arc. Both answers pinned; the default path = the
/// constant.
#[test]
fn probe_p1b_curved_cusp_flat_cut_both_answers() {
    use tr_geom::boolean::{difference, inflated};
    use tr_geom::pour::{remove_necks, remove_necks_cusps, NeckErosion};
    use tr_geom::shape::Shape;
    let h = 5 * MIL / 2;
    let tol = 5 * UM;
    let sq = poly(&[
        (mm(10.0), mm(10.0)),
        (mm(60.0), mm(10.0)),
        (mm(60.0), mm(60.0)),
        (mm(10.0), mm(60.0)),
    ]);
    let mut holes: Shapes = Vec::new();
    for x in [35.0 - 0.775, 35.0 + 0.775] {
        holes.extend(inflated(
            &Shape::Circle {
                c: Pt::new(mm(x), mm(35.0)),
                r: mm(0.75),
            },
            0,
            tol,
            true,
        ));
    }
    let cu = difference(&sq, &holes);
    let hole_area = |s: &Shapes| 2500.0 - mm2(area(s));
    let flat = remove_necks_cusps(&cu, h, tol, None, NeckErosion::Miter, true);
    let round = remove_necks_cusps(&cu, h, tol, None, NeckErosion::Miter, false);
    let (af, ar) = (hole_area(&flat), hole_area(&round));
    println!(
        "P1b: hole flat {af:.6} mm², round {ar:.6} mm², circles {:.6} mm² (RefEDA 3.5925)",
        2500.0 - mm2(area(&cu))
    );
    // the web goes in both: one piece with one hole
    for s in [&flat, &round] {
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].len(), 2, "one hole round both clearances");
    }
    // the flat cut takes the h-disk segments beyond the chords: ≈ 0.005 mm²
    // per cusp (DESIGN addendum 20)
    let more = af - ar;
    assert!(
        more > 0.006 && more < 0.014,
        "flat cut removes {more} mm² more"
    );
    // near RefEDA's hole: the rest is arc polygonization (tr-geom's circles
    // are fine circumscribed polygons, RefEDA's hole has 46 vertices in
    // all) and the snapped chord (≈ 0.002 mm² per cusp farther out)
    assert!((af - 3.5925).abs() < 0.02, "{af}");
    // chord corners at (35 ± 0.0635, 35 ± 0.2372) mm (circle polygonization: 10 µm)
    let v: Vec<Pt> = flat
        .iter()
        .flatten()
        .flatten()
        .map(|p| tr_geom::boolean::pt(*p))
        .collect();
    for (dx, dy) in [
        (-0.0635, 0.2372),
        (0.0635, 0.2372),
        (-0.0635, -0.2372),
        (0.0635, -0.2372),
    ] {
        let c = Pt::new(mm(35.0 + dx), mm(35.0 + dy));
        assert!(
            v.iter()
                .any(|p| (p.x - c.x).abs() <= 10 * UM && (p.y - c.y).abs() <= 10 * UM),
            "no chord corner near {c:?}"
        );
    }
    // the cut is stable: a second pass keeps the chords (it may only round
    // the obtuse chord corners on the arc chords, < 1 µm² each)
    let again = remove_necks_cusps(&flat, h, tol, None, NeckErosion::Miter, true);
    let lost = mm2(area(&flat) - area(&again));
    assert!(lost.abs() < 1e-5, "second pass removed {lost} mm²");
    // the default path = the constant
    let dflt = remove_necks(&cu, h, tol, None);
    assert_eq!(
        area(&dflt),
        area(if tr_geom::model::CUSP_CUT {
            &flat
        } else {
            &round
        })
    );
}

/// Run 60: a straight tip sharper than `FLAT_TIP_MIN_DEG` (no corner patch)
/// is no curved cusp: it keeps the opening's arc with the cusp cut on or off
/// (UNVERIFIED, probe P1e – a flat cut at its 2h chord would take nearly
/// half the h-disk, 1.35 h² at 10°).
#[test]
fn sharp_straight_tip_keeps_the_opening() {
    use tr_geom::pour::{remove_necks_cusps, NeckErosion};
    let h = 5 * MIL / 2;
    let tol = 5 * UM;
    let half = 5f64.to_radians(); // 10° tip at the origin, along +x
    let l = 10.0;
    let y = l * half.tan();
    // a square body behind the tip keeps copper vertices in the ring
    let tri = poly(&[
        (0, 0),
        (mm(l), -mm(y)),
        (mm(l + 3.0), -mm(y)),
        (mm(l + 3.0), mm(y)),
        (mm(l), mm(y)),
    ]);
    let on = remove_necks_cusps(&tri, h, tol, None, NeckErosion::Miter, true);
    let off = remove_necks_cusps(&tri, h, tol, None, NeckErosion::Miter, false);
    assert_eq!(area(&on), area(&off));
    let v: Vec<Pt> = on
        .iter()
        .flatten()
        .flatten()
        .map(|p| tr_geom::boolean::pt(*p))
        .collect();
    let xmin = v.iter().map(|p| p.x).min().unwrap() as f64;
    let apex = h as f64 / half.sin() - h as f64;
    assert!(
        (xmin - apex).abs() < 2.0 * UM as f64,
        "tip at {xmin}, disk apex {apex}"
    );
}

/// Run 64 (neck sweep seed 429 case 142, DESIGN §7b addendum 25): the
/// `Miter` erosion extends an acute void wedge (an outline notch, here 30°)
/// by up to h / sin(θ/2) – 3.9 h at 30° – past its apex. Where that spike
/// crosses the eroded copper in front of the apex (a band 2.2 h wide to a
/// cut-out), the round regrowth leaves a V notch in the cut-out's edge
/// although no neck is there (the `Round` erosion keeps the band whole).
/// UNVERIFIED – probe P1f in REFEDA_CHECKS.md uses exactly this geometry
/// (Probe-P1 board, "Remove necks" 15 mil).
#[test]
fn probe_p1f_acute_notch_miter_spike_notches_a_cutout_edge() {
    use tr_geom::pour::{remove_necks_with, NeckErosion};
    let h = 15 * MIL / 2;
    let tol = 5 * UM;
    let f = |v: f64| (v * MM as f64).round() as Coord;
    let half = 15f64.to_radians();
    let apex = 10.0 + 1.0 / half.tan(); // 13.7321
    let x0 = apex + 2.2 * 0.1905; // cut-out's left edge, 14.1512
    let mut cu = poly(&[
        (f(10.0), f(10.0)),
        (f(60.0), f(10.0)),
        (f(60.0), f(60.0)),
        (f(10.0), f(60.0)),
        (f(10.0), f(36.0)),
        (f(apex), f(35.0)),
        (f(10.0), f(34.0)),
    ]);
    cu[0].push(
        poly(&[
            (f(x0), f(34.0)),
            (f(x0), f(36.0)),
            (f(x0 + 2.0), f(36.0)),
            (f(x0 + 2.0), f(34.0)),
        ])[0][0]
            .clone(),
    );
    let band = poly(&[
        (f(x0 - 0.2), f(34.0)),
        (f(x0), f(34.0)),
        (f(x0), f(36.0)),
        (f(x0 - 0.2), f(36.0)),
    ]);
    let at_edge = |join| {
        let out = remove_necks_with(&cu, h, tol, None, join);
        let lost = tr_geom::boolean::difference(&cu, &out);
        let notch = tr_geom::boolean::intersection(&lost, &band);
        let bb = tr_geom::boolean::shape_bboxes(&notch)
            .into_iter()
            .reduce(|a, b| a.union(b));
        (mm2(area(&notch)), bb)
    };
    let (miter, bb) = at_edge(NeckErosion::Miter);
    let (round, _) = at_edge(NeckErosion::Round);
    assert!(
        round < 1e-6,
        "round erosion notches the cut-out edge: {round} mm²"
    );
    // today: a V notch ≈ 0.0058 mm², ≈ 62 µm deep, ≈ 0.27 mm tall, centred on y = 35
    assert!((0.004..0.008).contains(&miter), "miter notch {miter} mm²");
    let bb = bb.unwrap();
    let depth = (f(x0) - bb.min.x) as f64 / UM as f64;
    let tall = (bb.max.y - bb.min.y) as f64 / UM as f64;
    assert!(
        (40.0..90.0).contains(&depth) && (200.0..350.0).contains(&tall),
        "notch {depth} µm deep, {tall} µm tall"
    );
}
