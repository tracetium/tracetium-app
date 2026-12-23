//! Properties of `pour::remove_necks` (run 47) on random copper: unions of
//! axis-aligned rectangles, rotated quads, acute triangles and thin bridges,
//! minus random holes – the corner give-back / flat tip cut (run 45) and the
//! fused tail (run 46) included.
//!
//! * the result lies inside the copper (never adds copper next to an
//!   obstacle);
//! * the neck check at the same min width finds no bridge or spur in it
//!   (`neck_sites` takes its residual at `check_radius`, i.e. accepts the
//!   polygonization band); only rare small whole pieces thinned by flat tip
//!   cuts (probe P1d);
//! * it is idempotent up to the polygonization band away from the necks it
//!   removed (found run 47: corners on split edges and rotated right angles
//!   were cut by a second pass – and so by the first on such copper);
//!
//! Not a property: "keeps everything the round opening keeps". The pour
//! erodes with miter joins (flush bridge cuts, `neck_corner_loss.rs`), which
//! near sharp notches also takes copper a 2h disk fits in (seed case 34: a
//! 9 h² lobe) – probe P1c in REFEDA_CHECKS.md asks which RefEDA does.
//! These properties run for both erosion joins (`NeckErosion`, run 53).
//! Run 52 found `Round` breaking property 3 on seed case 116: the opening's
//! arc at a neighbouring corner (short arm, not given back) stood 1.08 h
//! from the next corner's disk centre, inside the old 1.42 h test radius, so
//! the second pass refused a corner the first had kept. Since run 53 the
//! corner test asks whether the disk (`DISK_FIT` = 1.1 h for θ ≥ 90°) and
//! the patch fit, and whether the disk lies in the opening.

use tr_geom::boolean::{self, area, Join, GRID};
use tr_geom::neck;
use tr_geom::pour::{drop_thin_pieces, remove_necks_with, NeckErosion};
use tr_geom::shape::{Coord, NM, UM};
use tr_geom::synth::Rng;

use crate::copper_gen;
use copper_gen::{copper, perimeter};

#[test]
fn remove_necks_properties_on_random_copper() {
    properties(NeckErosion::Miter, None);
}

#[test]
fn remove_necks_properties_on_random_copper_round_erosion() {
    properties(NeckErosion::Round, None);
}

/// Sweep seed 5 (run 55): `remove_necks` left 3-vertex overlay specks
/// 2–3 nm across (cases 31, 66) that `drop_thin_pieces` removed although the
/// neck check (which cleans them away) reports nothing – property 2b
/// failed. Now dropped in `remove_necks` (`pour::SPECK`).
#[test]
fn remove_necks_properties_sweep_seed_5_no_specks() {
    properties(NeckErosion::Miter, Some(5));
}

/// Sweep seeds 13 / 17 (run 55): a neck cut next to a right angle left a
/// small convex bend just past the corner's tangent point, 1.04 h from the
/// disk centre; the second pass's corner test (no other edge within
/// `DISK_FIT` · h) refused the corner the first pass gave back and rounded
/// it (property 3). An edge continuing an arm with a turn ≤ 30° now only
/// needs the disk to fit.
#[test]
fn remove_necks_properties_sweep_seed_13_bend_after_arm() {
    properties(NeckErosion::Miter, Some(13));
}

#[test]
fn remove_necks_properties_sweep_seed_17_bend_after_arm_round() {
    properties(NeckErosion::Round, Some(17));
}

/// Sweep seeds 2 / 9 (run 56): the miter opening cut a shallow side ledge
/// below a corner's tangent point; the first pass gave the kite back and
/// the 0.09 h step it left cut the corner's disk in the second pass, which
/// rounded the corner. An inward step of ≤ `STEP_DEPTH` · h past an arm's
/// far end no longer counts against the disk fit.
#[test]
fn remove_necks_properties_sweep_seed_2_step_past_tangent() {
    properties_with(NeckErosion::Miter, Some(2), false);
}

/// Sweep seed 14 (run 56): the cusps a pass removes between a strip's end
/// and the block it dips into are thin but are removed copper (property 3
/// counts removed pieces ≥ (4 tol)² next to the shrunk ones).
#[test]
fn remove_necks_properties_sweep_seed_14_cusps() {
    properties(NeckErosion::Miter, Some(14));
}

/// Sweep seed 24 (run 56): a 3 nm back-turning jog at a reflex vertex
/// survived `drop_micro(…, 2)` and its miter join notched the copper in the
/// second pass (`pour::MICRO_JOG` = 4).
#[test]
fn remove_necks_properties_sweep_seed_24_reflex_jog() {
    properties_with(NeckErosion::Miter, Some(24), false);
}

/// Sweep seeds 46 / 47 (run 57): the cusp at a flat tip cut's chord end
/// (seed 46 case 102, a 20° spike cut 1.05 h before a reflex vertex) carried
/// a degenerate 3-vertex hole ring (4 nm long, 2 nm²) from the overlay /
/// hair removal; the neck check counted it as a second contact and reported
/// the cusp as a bridge. Hole rings thinner than `HAIR` on average no longer
/// count (`neck::is_hair_ring`).
#[test]
fn remove_necks_properties_sweep_seed_46_hair_hole() {
    properties(NeckErosion::Miter, Some(46));
}

#[test]
fn remove_necks_properties_sweep_seed_47_hair_hole_both_joins() {
    properties(NeckErosion::Miter, Some(47));
    properties(NeckErosion::Round, Some(47));
}

/// Sweep seed 45 (run 57): a round blob whose largest disk is within nm of
/// the check radius kept a 50 nm core when `drop_thin_pieces` eroded it raw,
/// none after `neck::clean` – the check listed it, `Drop` kept it. The
/// erosion now runs on the cleaned piece.
#[test]
fn remove_necks_properties_sweep_seed_45_clean_before_erosion() {
    properties(NeckErosion::Miter, Some(45));
}

/// Sweep seed 29 (run 57): a 6 nm overlay speck survived `remove_necks`
/// (`SPECK` was 4 nm); `drop_thin_pieces` removed it, the check ignores it.
#[test]
fn remove_necks_properties_sweep_seed_29_speck() {
    properties(NeckErosion::Miter, Some(29));
}

/// Sweep seed 42 (run 57): a 2 nm stair at the first pass's tangent point
/// 1 h down a rotated strip's side tilted the arm direction, the side's far
/// vertex missed the arm cone by nm and the second pass rounded a right
/// angle the first had kept (case 46). A farther vertex now also extends the
/// arm when the current far end lies within 2 · `ARM_EPS` of the line to it.
#[test]
fn remove_necks_properties_sweep_seed_42_stair_at_tangent_both_joins() {
    properties(NeckErosion::Miter, Some(42));
    properties(NeckErosion::Round, Some(42));
}

/// Sweep seeds 30 case 97 / 90 case 150, round erosion (run 58): the
/// second pass's arm of a right angle ended at the first pass's tangent
/// point, rounded to the grid 0.3 nm short of h, and the corner the first
/// pass kept was rounded (0.11 h² dent). Arms may now fall `ARM_SLACK`
/// (2 nm) short of the length the corner needs.
#[test]
fn remove_necks_properties_sweep_seeds_30_90_arm_at_tangent_point_round() {
    properties(NeckErosion::Round, Some(30));
    properties(NeckErosion::Round, Some(90));
}

/// Sweep seed 166 case 53 (run 58, both joins): a strip 2h − 0.3 nm wide
/// (a channel at exactly the min width, on the grid) survived the first
/// pass's erosion by offset rounding and vanished in the second (34 h²).
/// `remove_necks` erodes by h − `NECK_SLACK` (5 nm) now.
#[test]
fn remove_necks_properties_sweep_seed_166_exact_min_width_strip_both_joins() {
    properties(NeckErosion::Miter, Some(166));
    properties(NeckErosion::Round, Some(166));
}

/// Sweep seed 72 case 35 (run 58, found with `NECK_SLACK`): a 1 nm ×
/// 217 µm overlay sliver between a corner patch and the opening was left as
/// a piece; `drop_thin_pieces` removed it, the neck check ignores it.
/// `remove_necks` drops pieces of mean width < `SLIVER` (4 nm).
#[test]
fn remove_necks_properties_sweep_seed_72_sliver_piece() {
    properties(NeckErosion::Miter, Some(72));
}

/// Sweep seed 130 case 112 (run 60, both joins): a triangle cut flat at
/// all three tips left a piece whose largest disk is 0.2 µm over the check
/// radius – its core a 11 × 0.45 µm sliver. The check read the piece as a
/// spur off that core (contacts 1, depth 1.5 h) and `drop_thin_pieces` kept
/// it. Both now ignore cores that vanish under a further erosion by
/// `neck::core_noise` (`neck::is_noise_core`): the piece is whole and thin.
#[test]
fn remove_necks_properties_sweep_seed_130_noise_core_both_joins() {
    properties(NeckErosion::Miter, Some(130));
    properties(NeckErosion::Round, Some(130));
}

/// Sweep seed 114 case 95 (run 61, both joins): a piece with a real core
/// and a noise core beside it – dropping every noise core from the check's
/// opening (run 60) left the copper round the noise core as a spur off the
/// real one. The opening stays exact now; only a piece whose cores are ALL
/// noise is taken whole (`neck::raw_sites_sel` / `is_noise_piece`, the test
/// `drop_thin_pieces` applies) – seeds 130 and 126 stay clean.
#[test]
fn remove_necks_properties_sweep_seed_114_noise_core_beside_a_real_one_both_joins() {
    properties(NeckErosion::Miter, Some(114));
    properties(NeckErosion::Round, Some(114));
    properties(NeckErosion::Miter, Some(126));
}

/// Sweep seeds 144 case 39 / 173 case 131 (Round) and 186 case 107 (both
/// joins) – the junction class of run 58 (run 62, DESIGN §7b addendum 23):
/// a flat tip cut through the inscribed disk of a triangle barely larger
/// than the `2h` disk left a lobe beside the chord (144, 173) or a junction
/// at a chord end (186) in which no `2h` disk fits, still joined to other
/// copper – a spur / bridge for the check, removed by a second pass. Now
/// `pour::settle_tips` re-runs the removal around such tips and takes the
/// lobes away in the first pass.
#[test]
fn remove_necks_properties_sweep_seeds_144_173_186_lobes_after_tip_cuts() {
    properties(NeckErosion::Round, Some(144));
    properties(NeckErosion::Round, Some(173));
    properties(NeckErosion::Miter, Some(186));
    properties(NeckErosion::Round, Some(186));
}

/// Sweep seed 244 case 121 (run 62, Miter): a triangular hole whose acute
/// tip carried a back-turning 3–4 nm stair after the first pass kept five
/// vertices through `boolean::drop_micro` (a cleaned triangle was refused
/// as < 4 vertices); the stair's bevel in the second pass's miter erosion
/// broke the 11.5 µm core of a strip 2.11 h wide 0.3 mm away and cut the
/// strip. `drop_micro` now cleans triangles too.
#[test]
fn remove_necks_properties_sweep_seed_244_stair_at_a_triangle_hole_tip() {
    properties(NeckErosion::Miter, Some(244));
}

/// Sweep seeds 265 / 290 / 301 / 427 (run 63): corners the first pass gave
/// back and the second pass refused under the 1.1 h `DISK_FIT` margin –
/// 265 case 105 (Miter): a chord the first pass made on ANOTHER piece 1.04 h
/// from the disk centre (other pieces now only need the disk to fit);
/// 290 case 149 and 301 case 125 (Round): the side continued past the arm's
/// far end through a µm ledge and convex edges the opening left at a refused
/// neighbouring corner (the continuation is now a chain of ≤ 30° total turn,
/// ledges within the band turning nothing); 427 (Miter): a notch the first
/// pass cut, 0.27 h deep past the arm's far end.
#[test]
fn remove_necks_properties_sweep_seeds_265_290_301_427_disk_fit_margin() {
    properties(NeckErosion::Miter, Some(265));
    properties(NeckErosion::Miter, Some(290));
    properties(NeckErosion::Round, Some(290));
    properties(NeckErosion::Round, Some(301));
    // 427 case 92 (Miter): the far side of a notch past the arm's far end,
    // 0.27 h inside the arm's line (STEP_DEPTH 0.25 → 0.3)
    properties(NeckErosion::Miter, Some(427));
}

/// Sweep seeds 456 case 22 and 795 case 22 (Miter, run 64): the first pass's
/// overlay left a zero-width hair in the outer ring (out to a tip h away and
/// back, the ring touching itself at its 2 nm base) at a void wedge's apex
/// inside a junction. It carries no copper, but any later erosion treats it
/// as void and cuts a capsule of radius h around it: the neck check saw a
/// bridge (795, property 2) and the second pass removed the junction plus a
/// V notch in a straight side (456, property 3). `remove_necks` now drops
/// such spikes from its output (`boolean::drop_spikes`, 5 nm).
#[test]
fn remove_necks_properties_sweep_seeds_456_795_hair_spike_in_the_ring() {
    properties(NeckErosion::Miter, Some(456));
    properties(NeckErosion::Miter, Some(795));
}

/// Sweep seed 894 case 70 (Miter, run 65): a strip end meets a block's
/// bottom 1.41 h above the strip's right angle; the reflex vertex there and
/// a notch's reflex corner 2.2 h away are no neck for the round disk, but
/// their miter-grown void corners overlap by 2 µm, so the first pass cut a
/// 9 × 2 µm notch at the reflex vertex. The notch's edge leaves the arm's
/// far end outward and 0.45 µm back down the arm, 1.087 h from the disk
/// centre: the second pass refused the right angle the first had kept. An
/// edge leaving the far end on the void side of the arm's line, at most
/// 20° past the perpendicular, now passes the step test – which also fixes
/// seed 341 case 31 (Miter, open since run 63: a side stepping 22 µm away
/// from the disk centre, its foot 99 nm back along the arm).
#[test]
fn remove_necks_properties_sweep_seeds_341_894_outward_dip_at_arm_end() {
    properties(NeckErosion::Miter, Some(341));
    properties(NeckErosion::Miter, Some(894));
}

/// Sweep seed 1251 case 43 (Round, run 66): `remove_necks` left a 2.5 ×
/// 1.6 µm triangle (above the 1 µm speck size) where a patch grazed the
/// opening at 15 mil; the neck check ignores it as noise (area < noise²) but
/// `drop_thin_pieces` dropped it – property 2b ("only whole thin pieces the
/// check reports go") failed. Such crumbs are now dropped by the neck
/// removal itself (`pour::is_crumb`).
#[test]
fn remove_necks_properties_sweep_seed_1251_crumb_piece() {
    properties(NeckErosion::Round, Some(1251));
    properties(NeckErosion::Miter, Some(1251));
}

/// Sweep seed 1720 case 116 (Round, run 67): a thin L-shaped slot wraps a
/// right-angle copper corner. The slot's outer apex (two void edges at
/// ~69°, reflex for the copper) got a regrowth vertex in the second pass and
/// passed for a curved cusp; its cap cut the corner inside the slot that the
/// corner patches had given back (295 µm² beyond the exemption). Cusp caps
/// now need copper between their sides (`pour::CUSP_PROBE`).
#[test]
fn remove_necks_properties_sweep_seed_1720_void_apex_is_no_cusp() {
    properties(NeckErosion::Round, Some(1720));
    properties(NeckErosion::Miter, Some(1720));
}

/// Sweep seed 2178 case 56 (both joins, run 67): an 8 nm overlay stair the
/// first pass left stood 1e-7 h inside the corner test's 1.1 h circle and
/// the second pass refused a right angle the first had given back – the
/// circle now has a 1 grid unit tolerance.
#[test]
fn remove_necks_properties_sweep_seed_2178_disk_fit_grid_tolerance() {
    properties(NeckErosion::Miter, Some(2178));
    properties(NeckErosion::Round, Some(2178));
}

/// Sweep seeds 742 (Round), 1649, 2069, 2315, 2359 (Miter), run 67: a
/// corner given back next to a thin junction the same pass removed
/// (30–380 µm²) is refused by the second pass. Property 3 counts removed
/// pieces from tol² up (was (4 tol)²); the strict form keeps them out.
#[test]
fn remove_necks_properties_sweep_kite_beside_small_junction_removal() {
    properties(NeckErosion::Round, Some(742));
    for seed in [1649, 2069, 2315, 2359] {
        properties(NeckErosion::Miter, Some(seed));
    }
}

fn properties(join: NeckErosion, seed: Option<u64>) {
    properties_with(join, seed, true);
}

/// `thin_removed`: property 3 also exempts the neighbourhood of thin removed
/// pieces ≥ (4 tol)² (run 56); `false` is the stricter pre-run-56 test the
/// seed 2 / 24 regressions use (`NECK_STRICT=1` for sweeps).
fn properties_with(join: NeckErosion, seed: Option<u64>, thin_removed: bool) {
    let thin_removed = thin_removed && !std::env::var("NECK_STRICT").is_ok_and(|v| v == "1");
    let remove_necks = |cu: &tr_geom::boolean::Shapes, h: Coord, tol: Coord, w| {
        remove_necks_with(cu, h, tol, w, join)
    };
    let tol: Coord = 5 * UM;
    let span: i64 = 12_000_000; // 12 mm
                                // extra seeds: `NECK_SEED=k` (k ≥ 1) runs seed k of the run-55 sweep
                                // formula instead of the fixed one (exploration, DESIGN §7b addendum 16)
    let k = seed.or_else(|| {
        std::env::var("NECK_SEED")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
    });
    let mut r = Rng::new(
        k.map(|k| 0x4e45_434b_5052u64 ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .unwrap_or(0x4e45_434b_5052),
    );
    let cases = 160;
    let mut necked = 0;
    let mut thin_pieces = 0;
    let mut dropped_total = 0;
    // `NECK_DENTS=1`: property 3 failures are listed and counted (stderr,
    // `DENTS n`) instead of failing at the first one (exploration)
    let count_dents = std::env::var("NECK_DENTS").is_ok_and(|v| v == "1");
    let mut dents = 0;
    for case in 0..cases {
        let cu = copper(&mut r, 6 + case % 9, span);
        if cu.is_empty() {
            continue;
        }
        let min_width: Coord = [127, 203, 254, 381][case % 4] * UM;
        let h = min_width / 2;
        let out = remove_necks(&cu, h, tol, None);
        let a_cu = area(&cu);
        let a_out = area(&out);
        if a_cu - a_out > (10 * UM) as f64 * (10 * UM) as f64 {
            necked += 1;
        }
        // 1. inside the copper
        // (overlay vertex rounding: a band of 1 grid step along the boundary)
        let outside = area(&boolean::difference(&out, &cu));
        let band1 = perimeter(&out) * GRID as f64;
        assert!(
            outside <= band1,
            "case {case}: {outside} units² of the result lie outside the copper (band {band1})"
        );
        // 2. no necks left at the same width – except whole small pieces
        //    the flat tip cuts thin out: three 60° tips of a triangle just
        //    larger than the 2h disk, each cut at its 2h chord (RefEDA's P1
        //    reading cuts through the inscribed disk), leave a hexagon whose
        //    chords stand < h from its centre (seed case 115; probe P1d)
        let sites = neck::neck_sites(&out, min_width, tol);
        let (whole, other): (Vec<_>, Vec<_>) = sites.into_iter().partition(|s| s.contacts == 0);
        assert!(
            other.is_empty(),
            "case {case} (min width {min_width}): {} neck sites after remove_necks, first {:?}",
            other.len(),
            other.first()
        );
        for w in &whole {
            assert!(
                w.area <= 6.0 * (h as f64).powi(2),
                "case {case}: thin whole piece of {} h²",
                w.area / (h as f64).powi(2)
            );
            assert!(
                neck::is_flat_cut_piece(w, min_width),
                "case {case}: thin whole piece not exempt under Keep: {w:?}"
            );
        }
        thin_pieces += whole.len();
        // 2b. probe P1d's `Drop` answer removes exactly those whole thin
        //     pieces: no neck site left, and only whole pieces go
        let dropped = drop_thin_pieces(out.clone(), h, tol, None);
        let left = neck::neck_sites(&dropped, min_width, tol);
        assert!(
            left.is_empty(),
            "case {case}: {} neck sites after drop_thin_pieces, first {:?}",
            left.len(),
            left.first()
        );
        let gone = out.len() - dropped.len();
        assert!(
            gone <= whole.len(),
            "case {case}: {gone} pieces dropped, {} thin ones",
            whole.len()
        );
        assert!(dropped.iter().all(|p| out.contains(p)));
        dropped_total += gone;
        // 3. idempotent up to the polygonization band: the round regrowth
        //    is an inscribed polygon (chord tolerance `tol`), so a second
        //    pass may shave up to 2·tol off arcs it made (the band
        //    `neck::check_radius` accepts). Thicker losses only next to a
        //    neck the first pass removed: a corner given back there passed
        //    the corner test on the old copper, and the opening's arc now
        //    comes within 1.42 h of its disk centre (heuristic, DESIGN §7b
        //    addendum 3). Anywhere else nothing thicker may go (found run
        //    47: corners on split edges and rotated right angles were cut
        //    by the second pass – and so in the first pass on such copper).
        //    Removed pieces thinner than the shrink count when ≥ tol²
        let again = remove_necks(&out, h, tol, None);
        let lost = boolean::difference(&out, &again);
        let core = boolean::offset(&lost, -(2 * tol + 10 * NM), Join::Miter(0.5));
        let cut = boolean::difference(&cu, &out);
        let mut removed = boolean::offset(&cut, -(2 * tol + 10 * NM), Join::Miter(0.5));
        // thin removed pieces count too when they are not overlay slivers
        // (run 56, sweep seed 14 case 78: the cusps between a strip's end
        // and the block it dips into, ≤ 10 µm thick but 594 µm² – the
        // second pass then sees the block's side 1.07 h from a corner's
        // disk centre the first pass gave back)
        // Run 67: tol² (was (4 tol)²). Sweep seeds 742 / 1649 / 2069 / 2315
        // / 2359 (and 696 / 1193): the first pass removed a thin junction of
        // 30–380 µm² (a strip end touching a block, a sliver along a side)
        // next to a corner it gave back on the old copper; the second pass
        // then refuses that corner – the same kite-vs-removal class the
        // exemption is for (overlay slivers stay < 1 µm²: a 1 nm hair would
        // need 25 mm of length to reach tol²)
        let thin_min = tol as f64 * tol as f64;
        if thin_removed {
            removed.extend(
                cut.into_iter()
                    .filter(|p| area(&vec![p.clone()]) >= thin_min),
            );
        }
        let near = boolean::offset(&removed, 4 * h, Join::Round(tol));
        let stray = boolean::difference(&core, &near);
        if count_dents && area(&stray) > 1e-6 * area(&lost).max(1.0) {
            eprintln!(
                "DENT case {case} min width {min_width}: {} of {} at {:?}",
                area(&stray),
                area(&lost),
                stray.first().map(|s| s[0][0])
            );
            dents += 1;
            continue;
        }
        assert!(
            area(&stray) <= 1e-6 * area(&lost).max(1.0),
            "case {case}: second pass removed {} units², {} of it thicker than 4·tol away from removed necks, at {:?}",
            area(&lost),
            area(&stray),
            stray.first().map(|s| s[0][0])
        );
    }
    if count_dents {
        eprintln!("DENTS {dents}");
    }
    assert!(
        thin_pieces <= cases / 20,
        "{thin_pieces} thin whole pieces in {cases} cases"
    );
    assert_eq!(
        dropped_total, thin_pieces,
        "drop_thin_pieces removes every thin whole piece"
    );
    // the generator must actually make necks
    assert!(
        necked >= cases / 4,
        "only {necked} / {cases} cases had necks removed"
    );
}

/// Run 54: a strip just wider than `2h` leaving a block's side at a shallow
/// angle keeps its root in the first pass, and a second pass must keep it
/// too. Before run 54 the miter erosion of the second pass met a 1–2 nm
/// stair the first pass's `∩ copper` had left at the reflex mouth vertex,
/// bevelled it h deep into the copper and cut the root (28.7°, 2h + 5 µm:
/// 1.02 h² – the cause of the largest mid-edge "dents" in the extra-seed
/// sweep); the erosion now runs on a copy without such jogs
/// (`boolean::drop_micro`). Strips within ~10 µm of 2h at 15° stay open
/// (the eroded sliver is a few µm wide and the outcome is rounding noise).
#[test]
fn near_threshold_strip_root_survives_second_pass() {
    use tr_geom::boolean::IP;
    let tol: Coord = 5 * UM;
    let w: Coord = 254 * UM;
    let h = w / 2;
    let h2 = (h as f64).powi(2);
    let g = |v: f64| v.round() as i32;
    for join in [NeckErosion::Miter, NeckErosion::Round] {
        for (deg, deltas) in [
            (15.0f64, &[12i64, 20][..]),
            (28.7, &[2, 3, 5, 8, 12, 20][..]),
            (45.0, &[2, 5, 12][..]),
            (70.0, &[2, 5, 12, 20][..]),
        ] {
            for &d_um in deltas {
                let (s, c) = deg.to_radians().sin_cos();
                let sw = (254_000 + d_um * 1000) as f64; // grid = nm
                let (x0, len) = (1_000_000.0, 1_200_000.0);
                let pts = [
                    (0.0, 0.0),
                    (x0, 0.0),
                    (x0 + len * c, -len * s),
                    (x0 + len * c + sw * s, -len * s + sw * c),
                    (x0 + sw / s, 0.0),
                    (3_000_000.0, 0.0),
                    (3_000_000.0, 2_000_000.0),
                    (0.0, 2_000_000.0),
                ];
                let cu = vec![vec![pts
                    .iter()
                    .map(|&(x, y)| IP::new(g(x), g(y)))
                    .collect::<Vec<_>>()]];
                let root = vec![vec![vec![
                    IP::new(800_000, -400_000),
                    IP::new(1_600_000, -400_000),
                    IP::new(1_600_000, 300_000),
                    IP::new(800_000, 300_000),
                ]]];
                let out = remove_necks_with(&cu, h, tol, None, join);
                let again = remove_necks_with(&out, h, tol, None, join);
                let l1 = area(&boolean::intersection(
                    &boolean::difference(&cu, &out),
                    &root,
                )) / h2;
                let l2 = area(&boolean::intersection(
                    &boolean::difference(&out, &again),
                    &root,
                )) / h2;
                assert!(l1 < 1e-3 && l2 < 2e-3, "{join:?} {deg}° 2h + {d_um} µm: root loss pass 1 {l1:.4} h², pass 2 {l2:.4} h²");
            }
        }
    }
}
