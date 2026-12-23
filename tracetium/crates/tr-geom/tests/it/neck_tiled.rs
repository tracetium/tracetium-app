//! Tiled neck removal equals untiled neck removal on random copper (run 48).
//!
//! `TiledPour` runs `remove_necks` per tile on the copper inside the tile
//! grown by `neck_reach(min_width) + 2 tol + 10 µm`, with that grown
//! rectangle as `window` (corners on it are clip artefacts and get nothing
//! back), and keeps the part inside the tile. `pour_props.rs` compares the
//! tiled and the untiled pour by area only; this test compares the copper
//! itself, on the neck-heavy generator of `neck_props.rs` (rotated strips,
//! acute tips 8°–80°, holes) with tile grids at random offsets, so seams and
//! margin edges cut through tips, corner arms and bridges:
//!
//! * the symmetric difference, eroded by the polygonization band
//!   (2 tol + 10 nm: the round regrowth places its chord vertices from each
//!   tile's own erosion), is empty – no corner given back on one side only,
//!   no tip cut differently, no bridge kept in a tile that cannot see both
//!   of its ends.

use tr_geom::boolean::{self, area, Join, Shapes};
use tr_geom::pour::{neck_reach, rect_shapes, remove_necks};
use tr_geom::shape::{BBox, Coord, Pt, MM, NM, UM};
use tr_geom::synth::Rng;

use crate::copper_gen;
use copper_gen::copper;

/// `NECK_TILED_SEED=k` (k ≥ 1) runs seed k instead of the fixed one
/// (exploration sweeps, run 68; same mixing as `neck_props.rs`'s `NECK_SEED`).
fn sweep_seed(fixed: u64, seed: Option<u64>) -> u64 {
    match seed.or_else(|| {
        std::env::var("NECK_TILED_SEED")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
    }) {
        Some(k) => fixed ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15),
        None => fixed,
    }
}

/// What `TiledPour::pour_tile` does with the neck removal, without the
/// obstacles: per tile, the copper in the margin rectangle, opened with that
/// rectangle as window, clipped back to the tile; the tiles' union.
fn tiled_remove_necks(cu: &Shapes, h: Coord, tol: Coord, origin: Pt, tile: Coord) -> Shapes {
    let bb = boolean::shape_bboxes(cu)
        .into_iter()
        .reduce(|a, b| a.union(b))
        .expect("copper");
    assert!(origin.x <= bb.min.x && origin.y <= bb.min.y);
    let margin = neck_reach(2 * h) + 2 * tol + 10 * UM;
    let mut parts: Vec<Shapes> = Vec::new();
    let (mut x, mut tiles) = (origin.x, 0);
    while x < bb.max.x {
        let mut y = origin.y;
        while y < bb.max.y {
            let rect = BBox {
                min: Pt::new(x, y),
                max: Pt::new(x + tile, y + tile),
            };
            let mrect = rect.inflate(margin);
            let sub = boolean::intersection(cu, &rect_shapes(mrect));
            if !sub.is_empty() {
                let out = remove_necks(&sub, h, tol, Some(mrect));
                parts.push(boolean::intersection(&out, &rect_shapes(rect)));
            }
            tiles += 1;
            y += tile;
        }
        x += tile;
    }
    assert!(tiles >= 4);
    boolean::union_all(parts.iter())
}

#[test]
fn tiled_remove_necks_equals_untiled_on_random_copper() {
    tiled_equals_untiled(None);
}

// Run 68, tiled sweep (`NECK_TILED_SEED` 1–120 failed 48 times before):
// seed 10 – a 20° tip measured 20° + 2.6e-8 in a tile (arm toward the clip
// vertex) and 20° − ε untiled (FLAT_TIP_EPS_DEG); seed 4 – a block and the
// copper across a 7 µm slot were one piece untiled and two in a tile
// (LOCAL_PIECE); seed 7 – a 4.5 nm overlay stair made a cusp side "turn" in
// one tile (CUSP_SIMPLIFY); seed 21 – a 7° spike's corner inside the side
// walk in some tiles only (CUSP_ARC_TURN_COS)
#[test]
fn tiled_remove_necks_sweep_seed_10_twenty_degree_tip() {
    tiled_equals_untiled(Some(10));
}

#[test]
fn tiled_remove_necks_sweep_seed_4_local_piece() {
    tiled_equals_untiled(Some(4));
}

#[test]
fn tiled_remove_necks_sweep_seeds_7_21_cusp_sides() {
    tiled_equals_untiled(Some(7));
    tiled_equals_untiled(Some(21));
}

// Run 69 (run-68 code: tiled failed 11 / 200 seeds): seed 48 – a cusp side
// ended at the far copper vertex untiled and short of it in a tile whose
// clip corner the opening rounded (turn test on the extended sides, turns
// only within (CUSP_WALK + 1) h); seed 12 – a straight regrowth chain's end
// vertex in mid-edge in some tiles only (collinear vertices dropped); seed
// 65 – a tile's opened copy of a copper corner 7 grid units off (CUSP_MATCH)
#[test]
fn tiled_remove_necks_sweep_seeds_12_48_65_cusp_side_extent() {
    tiled_equals_untiled(Some(12));
    tiled_equals_untiled(Some(48));
    tiled_equals_untiled(Some(65));
}

// Run 70 (run-69 code: tiled failed 4 / 200 seeds): seeds 42 / 68 – a cusp
// side holding only the chain's end (the opened ring ran on straight along
// the copper edge past the walk limit untiled, to a tangent point at a
// rounded clip corner in a tile) is read as that straight run; seeds 20 / 93
// – a reflex copper vertex the opened ring runs straight through came as a
// 2-unit jog pair in a tile (collinear test with projection slack); seed 157
// – a 13 nm jog pair on a side (CUSP_COLLINEAR 4); seed 111 – a 0.5 nm
// eroded needle kept in a tile only regrew a whole strip (eroded slivers
// dropped)
#[test]
fn tiled_remove_necks_sweep_seeds_20_42_68_93_111_157_sides_and_slivers() {
    for k in [20, 42, 68, 93, 111, 157] {
        tiled_equals_untiled(Some(k));
    }
}

// Run 72, tiled sweep 201–400: seeds 234 / 298 / 364 – a tile's opened side
// carried a 4.2-unit jog pair on a straight copper edge 0.24 h from the chain
// (CUSP_COLLINEAR 10, was 4); seed 378 – a shallow reflex copper vertex came
// back 10+ nm off (CUSP_SIDE_VERT); seed 325 – a two-vertex side shorter
// than h / 2 runs on along the copper edge like a one-vertex side (a tile
// clipped that edge and rounded the clip corner)
#[test]
fn tiled_remove_necks_sweep_seeds_234_298_325_364_378_jogs_and_short_sides() {
    for k in [234, 298, 325, 364, 378] {
        tiled_equals_untiled(Some(k));
    }
}

// Run 72, tiled sweep 401–800: seed 602 – a one-vertex side's copper edge
// extension took the copper's next edge although the opened ring ran on
// straight there (a hole's apex next to the copper vertex, the web between
// them opened away); a tile that clipped the side short read the copper's
// turn as an arc turn and capped the cusp. Seed 620 (not analysed) passes
// with the same change
#[test]
fn tiled_remove_necks_sweep_seeds_602_620_extension_off_the_opening() {
    for k in [602, 620] {
        tiled_equals_untiled(Some(k));
    }
}

fn tiled_equals_untiled(seed: Option<u64>) {
    let tol: Coord = 5 * UM;
    let span_nm: i64 = 12_000_000; // 12 mm, the generator works on the 1 nm grid
    let mut r = Rng::new(sweep_seed(0x7449_4c45_4e4b, seed));
    let cases = 240;
    let mut differing = 0;
    let mut max_xor = 0.0f64;
    let um2 = (UM * UM) as f64;
    // `NECK_TILED_CASE=c` runs only case c of the seed (debugging)
    let only_case = std::env::var("NECK_TILED_CASE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok());
    for case in 0..cases {
        let cu = copper(&mut r, 6 + case % 9, span_nm);
        if cu.is_empty() {
            continue;
        }
        let min_width: Coord = [127, 203, 254, 381][case % 4] * UM;
        let h = min_width / 2;
        let tile = r.range(1, 4) * MM + r.range(0, 999) * UM;
        // grid origin left of / below the copper, at a random phase
        let bb = boolean::shape_bboxes(&cu)
            .into_iter()
            .reduce(|a, b| a.union(b))
            .expect("copper");
        let origin = Pt::new(
            bb.min.x - r.range(0, tile / UM) * UM,
            bb.min.y - r.range(0, tile / UM) * UM,
        );
        if only_case.is_some_and(|c| c != case) {
            continue;
        }
        // copper that fits in fewer than 4 tiles tests no seam crossing
        // (run 71: sweep seeds 216 / 348 tripped `tiled_remove_necks`'
        // assert on such a case) – skipped, after the case's draws
        let steps = |lo: Coord, hi: Coord| (hi - lo + tile - 1) / tile;
        if steps(origin.x, bb.max.x) * steps(origin.y, bb.max.y) < 4 {
            continue;
        }
        let full = remove_necks(&cu, h, tol, None);
        let tiled = tiled_remove_necks(&cu, h, tol, origin, tile);
        let x = boolean::xor(&full, &tiled);
        let ax = area(&x);
        max_xor = max_xor.max(ax);
        if ax > 0.0 {
            differing += 1;
        }
        let band = 2 * tol + 10 * NM;
        let core = boolean::offset(&x, -band, Join::Miter(0.5));
        assert!(
            area(&core) <= 1.0, // units² (100 units per nm)
            "case {case} (min width {min_width}, tile {tile}, origin {origin:?}): tiled and untiled differ by {:.1} µm², {:.3} µm² of it thicker than {band} units, at {:?}",
            ax / um2,
            area(&core) / um2,
            core.first().map(|s| boolean::pt(s[0][0]))
        );
    }
    println!(
        "neck tiled: {differing} / {cases} cases differ within the band, largest XOR {:.1} µm²",
        max_xor / um2
    );
}

/// Rotate by k·90° about the origin and translate, exactly (overlay grid).
fn moved(s: &Shapes, k: u32, dx: i32, dy: i32) -> Shapes {
    s.iter()
        .map(|sh| {
            sh.iter()
                .map(|ring| {
                    ring.iter()
                        .map(|p| {
                            let (x, y) = match k % 4 {
                                0 => (p.x, p.y),
                                1 => (-p.y, p.x),
                                2 => (-p.x, -p.y),
                                _ => (p.y, -p.x),
                            };
                            boolean::IP::new(x + dx, y + dy)
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// Neck removal commutes with exact moves (translations, quarter turns) up
/// to the polygonization band: decisions come from the integer copper, so
/// moving the board must not move a corner give-back or a tip cut.
#[test]
fn remove_necks_commutes_with_exact_moves() {
    commutes_with_moves(None);
}

// Run 68, moves sweep: seeds 68 / 72 – the opening recomputed a reflex vertex
// 1 nm off the copper's in one quarter turn only, so the cusp's regrowth chain
// ran on along the side (cusp vertices on the copper boundary within CUSP_ON);
// seed 31 – a 1 nm stair at a side's corner hid its turn; seed 28 – a
// regrowth intersection point 1.7 nm off the edge (CUSP_ON 4, was 1.5)
#[test]
fn remove_necks_moves_sweep_seeds_28_31_68_72_cusp_chains() {
    for k in [28, 31, 68, 72] {
        commutes_with_moves(Some(k));
    }
}

// Run 72, moves sweep: seeds 320 / 325 – a reflex copper vertex between
// edges 5–6° apart came back from the opening 10 / 19 nm along the edge in
// one half turn only (ill-conditioned offset-edge intersection); the side
// walk and its copper-edge extension stopped there (CUSP_SIDE_VERT 250 nm)
#[test]
fn remove_necks_moves_sweep_seeds_320_325_shallow_reflex_vertex() {
    for k in [320, 325] {
        commutes_with_moves(Some(k));
    }
}

fn commutes_with_moves(seed: Option<u64>) {
    let tol: Coord = 5 * UM;
    let span_nm: i64 = 12_000_000;
    let mut r = Rng::new(sweep_seed(0x4d4f_5645, seed));
    let cases = 120;
    let mut max_xor = 0.0f64;
    let um2 = (UM * UM) as f64;
    // `NECK_TILED_CASE=c` runs only case c of the seed (debugging)
    let only_case = std::env::var("NECK_TILED_CASE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok());
    for case in 0..cases {
        let cu = copper(&mut r, 6 + case % 9, span_nm);
        if cu.is_empty() {
            continue;
        }
        let min_width: Coord = [127, 203, 254, 381][case % 4] * UM;
        let h = min_width / 2;
        let k = (case % 4) as u32;
        let (dx, dy) = (
            r.range(-50_000_000, 50_000_000) as i32,
            r.range(-50_000_000, 50_000_000) as i32,
        );
        if only_case.is_some_and(|c| c != case) {
            continue;
        }
        let a = moved(&remove_necks(&cu, h, tol, None), k, dx, dy);
        let b = remove_necks(&moved(&cu, k, dx, dy), h, tol, None);
        let x = boolean::xor(&a, &b);
        let ax = area(&x);
        max_xor = max_xor.max(ax);
        let band = 2 * tol + 10 * NM;
        let core = boolean::offset(&x, -band, Join::Miter(0.5));
        assert!(
            area(&core) <= 1.0,
            "case {case} (min width {min_width}, quarter turns {k}, shift {dx}, {dy} nm): moved result and result of the moved copper differ by {:.1} µm², {:.3} µm² thicker than the band, at {:?}",
            ax / um2,
            area(&core) / um2,
            core.first().map(|s| boolean::pt(s[0][0]))
        );
    }
    println!("neck moves: largest XOR {:.1} µm²", max_xor / um2);
}

/// Degenerate inputs: copper pinched at vertices, duplicate / collinear
/// vertices, pieces far smaller than the disk, `h` from 1 nm to beyond the
/// copper, windows cutting through or missing the copper – no panic,
/// deterministic, result ⊆ copper (band 1 grid step along the boundary).
#[test]
fn remove_necks_survives_degenerate_inputs() {
    let mut r = Rng::new(0xde6e_4e4b);
    let tol: Coord = 2 * UM;
    for case in 0..200 {
        let scale = [2_000i64, 50_000, 400_000, 12_000_000][case % 4]; // nm
        let mut cu = copper(&mut r, 3 + case % 7, scale);
        // two squares meeting in one vertex, a ring with a repeated vertex and a
        // collinear one
        let s = (scale / 4).max(4) as i32;
        let (ox, oy) = (r.range(0, scale) as i32, r.range(0, scale) as i32);
        let sq = |x: i32, y: i32| {
            vec![vec![
                boolean::IP::new(x, y),
                boolean::IP::new(x + s, y),
                boolean::IP::new(x + s, y),
                boolean::IP::new(x + s, y + s / 2),
                boolean::IP::new(x + s, y + s),
                boolean::IP::new(x, y + s),
            ]]
        };
        cu.push(sq(ox, oy));
        cu.push(sq(ox + s, oy + s));
        let h: Coord = [NM, 100 * NM, 10 * UM, 63 * UM, 500 * UM, 20 * MM][r.range(0, 5) as usize];
        let window = match r.range(0, 2) {
            0 => None,
            1 => Some(BBox::around(
                Pt::new(ox as Coord * NM, oy as Coord * NM),
                s as Coord * NM,
                s as Coord * NM,
            )),
            _ => Some(BBox::around(Pt::new(-MM, -MM), UM, UM)),
        };
        let a = remove_necks(&cu, h, tol, window);
        let b = remove_necks(&cu, h, tol, window);
        assert_eq!(a, b, "case {case}: not deterministic");
        let norm = boolean::union_all(std::iter::once(&cu));
        let outside = area(&boolean::difference(&a, &norm));
        let band = copper_gen::perimeter(&a) * boolean::GRID as f64;
        assert!(outside <= band.max(1.0), "case {case} (scale {scale} nm, h {h}): {outside} units² outside the copper (band {band})");
    }
}

/// Run 73 (pour-level tiled sweep, `pour_props.rs`
/// `random_neck_pours_tiled_equal_untiled_as_copper` case 3): two holes of
/// one copper piece touching in a vertex. The two copper corners there are
/// right angles whose edges sit on different hole rings; the neck removal
/// saw a reflex vertex on each ring and kept the opening's rounding (−0.17
/// mm² here), while a tile tracing the same copper as one figure-8 hole gave
/// both corners back. Both forms, both joins: nothing lost.
#[test]
fn remove_necks_gives_back_corners_where_two_holes_touch() {
    use tr_geom::boolean::IP;
    use tr_geom::pour::{remove_necks_with, NeckErosion};
    let sq = |x0: i32, y0: i32, x1: i32, y1: i32| {
        vec![
            IP::new(x0, y0),
            IP::new(x1, y0),
            IP::new(x1, y1),
            IP::new(x0, y1),
        ]
    };
    let big: Shapes = vec![vec![sq(0, 0, 3_000_000, 3_000_000)]];
    let h1: Shapes = vec![vec![sq(500_000, 500_000, 1_500_000, 1_500_000)]];
    let h2: Shapes = vec![vec![sq(1_500_000, 1_500_000, 2_500_000, 2_500_000)]];
    let cu = boolean::difference(&boolean::difference(&big, &h1), &h2);
    let fig8 = boolean::split_pinched(cu.clone());
    assert_ne!(cu, fig8, "the overlay should give two touching hole rings");
    for form in [&cu, &fig8] {
        for e in [NeckErosion::Miter, NeckErosion::Round] {
            let out = remove_necks_with(form, 190 * UM, 5 * UM, None, e);
            assert_eq!(
                area(&out),
                area(form),
                "{e:?}, rings {:?}",
                form[0].iter().map(|r| r.len()).collect::<Vec<_>>()
            );
        }
    }
}
