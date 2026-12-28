//! Manufacturability check of fabrication files (QUEUE Q-151): the Gerber / drill / job files the output writers
//! make from a board, read back and checked, give the findings of the check of the board itself (same check,
//! severity, layer and place). Known differences: the place of a copper island may be another point of the same
//! island; a too-thin text is one finding at the middle of its strokes (the design check marks the text's anchor);
//! the text height cannot be checked from files.

use crate::common;

use common::{p, MM, UM};
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{run, CheckState, DfmCheck, DfmResult, Limit, Limits, Number, Profile};
use tr_check::fab::{read_fab, read_fab_dir, run_fab};
use tr_check::Severity;
use tr_model::{
    Board, BoardBuilder, Contour, Expansion, Hole, HoleKind, Layer, PadShape, PadShapeKind, Point,
    PourSettings, Rect, Shape, Side,
};

const TOP: Layer = Layer::Copper(0);
const BOT: Layer = Layer::Copper(1);

fn files_of(b: &Board) -> Vec<(String, Vec<u8>)> {
    let opts = tr_out::gerber::GerberOptions::default();
    let mut files = tr_out::fabrication_set(b, &opts);
    let job = tr_out::gbrjob::gerber_job(b, &files, &opts);
    files.push(job);
    files.into_iter().map(|f| (f.name, f.bytes)).collect()
}

fn violations_board() -> Board {
    let dir = std::env::temp_dir().join(format!("tr-check-fab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Violations.PcbDoc");
    tr_io_refeda::sample::write_violations_pcbdoc(&path).unwrap();
    tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap().0
}

fn lim(min_um: i64, rec_um: Option<i64>) -> Option<Limit> {
    Some(Limit {
        min: min_um * UM,
        recommended: rec_um.map(|r| r * UM),
        unverified: false,
    })
}

/// Every limit of the check.
fn all_limits() -> Profile {
    Profile {
        id: "all".into(),
        name: "Every limit".into(),
        process: "test".into(),
        copper_layers: vec![2, 4],
        thickness_mm: vec![1.6],
        verified: Some("2026-11-19".into()),
        capability_page: None,
        note: String::new(),
        limits: Limits {
            track_width: lim(100, Some(127)),
            clearance: lim(100, Some(127)),
            annular_ring: lim(130, None),
            via_annular_ring: None,
            drill: lim(200, None),
            drill_max: Some(6 * MM),
            aspect_ratio: Some(Number {
                value: 8.0,
                unverified: false,
            }),
            hole_to_hole: lim(250, None),
            copper_to_edge: lim(300, None),
            copper_sliver: lim(127, None),
            acute_angle_deg: Some(Number {
                value: 90.0,
                unverified: false,
            }),
            copper_islands: true,
            mask_bridge: lim(100, None),
            mask_expansion: lim(25, Some(50)),
            silk_to_pad: lim(150, None),
            silk_line_width: lim(150, None),
            silk_text_height: lim(1000, None),
        },
        user: false,
    }
}

/// A board with something for every check: thin and close tracks, an acute corner, rotated / rounded / free pads,
/// tented and too-tight mask openings, small and close holes, a slot, a stored pour with a neck and an island,
/// thin legend lines over a pad, a low legend text.
fn zoo() -> Board {
    let mut b = BoardBuilder::new(2, 2 * MM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(40_000, 30_000))));
    let (a, c, gnd) = (b.net("A"), b.net("C"), b.net("GND"));
    // thin track, close tracks, acute corner
    b.add_track(TOP, p(2_000, 2_000), p(10_000, 2_000), 90 * UM, Some(a));
    b.add_track(TOP, p(2_000, 2_300), p(10_000, 2_300), 150 * UM, Some(c));
    b.add_track(BOT, p(12_000, 2_000), p(18_000, 2_000), 200 * UM, Some(a));
    b.add_track(BOT, p(12_000, 2_000), p(17_000, 3_500), 200 * UM, Some(a));
    // a track near the edge
    b.add_track(TOP, p(20_000, 200), p(26_000, 200), 200 * UM, Some(c));
    b.add_arc(TOP, p(30_000, 5_000), 2 * MM, 0.0, 90.0, 200 * UM, Some(c));
    // surface pads
    let u1 = b.add_component("U1", "X", p(10_000, 10_000), 0.0, Side::Top);
    let p1 = b.add_smd_pad(
        Some(u1),
        "1",
        p(8_000, 10_000),
        TOP,
        PadShape::rect(MM, 600 * UM),
        Some(a),
    );
    b.pad_mut(p1).unwrap().rotation = 45.0;
    let rr = PadShape::Simple {
        kind: PadShapeKind::RoundedRect { radius_pct: 50 },
        size_x: 1200 * UM,
        size_y: 800 * UM,
        offset: Point::ORIGIN,
    };
    let p2 = b.add_smd_pad(Some(u1), "2", p(10_000, 10_000), TOP, rr, Some(c));
    b.pad_mut(p2).unwrap().solder_mask = Expansion::Manual(10 * UM);
    let ob = PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: 1500 * UM,
        size_y: 700 * UM,
        offset: Point::ORIGIN,
    };
    let p3 = b.add_smd_pad(Some(u1), "3", p(12_000, 10_000), TOP, ob, Some(gnd));
    b.pad_mut(p3).unwrap().rotation = 30.0;
    // two pads whose openings leave a thin mask web
    let p4 = b.add_smd_pad(
        Some(u1),
        "4",
        p(14_000, 10_000),
        TOP,
        PadShape::rect(600 * UM, MM),
        Some(a),
    );
    let p5 = b.add_smd_pad(
        Some(u1),
        "5",
        p(14_750, 10_000),
        TOP,
        PadShape::rect(600 * UM, MM),
        Some(c),
    );
    for id in [p4, p5] {
        b.pad_mut(id).unwrap().solder_mask = Expansion::Manual(50 * UM);
    }
    // a tented pad and a bottom pad
    let p6 = b.add_smd_pad(
        Some(u1),
        "6",
        p(16_000, 10_000),
        TOP,
        PadShape::round(800 * UM),
        Some(gnd),
    );
    b.pad_mut(p6).unwrap().solder_mask = Expansion::None;
    b.add_smd_pad(
        Some(u1),
        "7",
        p(18_000, 10_000),
        BOT,
        PadShape::rect(800 * UM, 800 * UM),
        Some(gnd),
    );
    // a free pad shape
    let tri = Shape::new(Contour::from_points([
        p(-600, -400),
        p(600, -400),
        p(0, 600),
    ]));
    b.add_smd_pad(
        Some(u1),
        "8",
        p(20_000, 10_000),
        TOP,
        PadShape::Custom { shape: tri },
        Some(c),
    );
    // holes: small drill, thin ring, two close vias, a deep small hole, a slot, a hole without plating
    b.add_via(p(5_000, 20_000), 400 * UM, 150 * UM, Some(gnd));
    b.add_via(p(7_000, 20_000), 500 * UM, 300 * UM, Some(gnd));
    b.add_via(p(9_000, 20_000), 450 * UM, 300 * UM, Some(a));
    b.add_via(p(9_500, 20_000), 450 * UM, 300 * UM, Some(c));
    let j1 = b.add_component("J1", "X", p(25_000, 20_000), 0.0, Side::Top);
    let mut slot = Hole::round(800 * UM, true);
    slot.kind = HoleKind::Slot {
        length: 2 * MM,
        rotation: 0.0,
    };
    b.add_th_pad(
        Some(j1),
        "1",
        p(25_000, 20_000),
        PadShape::rect(1500 * UM, 2600 * UM),
        slot,
        Some(gnd),
    );
    b.add_th_pad(
        Some(j1),
        "2",
        p(28_000, 20_000),
        PadShape::round(1600 * UM),
        Hole::round(MM, true),
        Some(a),
    );
    b.add_th_pad(
        None,
        "",
        p(35_000, 25_000),
        PadShape::round(3 * MM),
        Hole::round(3 * MM, false),
        None,
    );
    // a stored pour on the bottom: a piece with a neck that holds a via, and an island
    let pg = b.add_polygon(
        "GND_BOT",
        BOT,
        Contour::rect(Rect::new(p(20_000, 12_000), p(38_000, 18_000))),
        Some(gnd),
        PourSettings::default(),
    );
    let neck = Shape::new(Contour::from_points([
        p(20_000, 12_000),
        p(26_000, 12_000),
        p(26_000, 13_970),
        p(28_000, 13_970),
        p(28_000, 12_000),
        p(30_000, 12_000),
        p(30_000, 16_000),
        p(28_000, 16_000),
        p(28_000, 14_030),
        p(26_000, 14_030),
        p(26_000, 16_000),
        p(20_000, 16_000),
    ]));
    let island = Shape::new(Contour::rect(Rect::new(
        p(34_000, 12_000),
        p(38_000, 14_000),
    )));
    b.polygon_mut(pg).unwrap().fill = Some(vec![neck, island]);
    b.add_via(p(22_000, 15_000), 600 * UM, 300 * UM, Some(gnd));
    // legend: a thin line, a line over pad 2, a low text
    let silk = Layer::Overlay(Side::Top);
    b.add_track(silk, p(2_000, 25_000), p(8_000, 25_000), 100 * UM, None);
    b.add_track(silk, p(9_000, 10_000), p(11_000, 10_000), 200 * UM, None);
    b.add_text(silk, p(2_000, 27_000), 600 * UM, "LOW");
    b.build()
}

fn check(b: &Board, pr: &Profile) -> DfmResult {
    run(b, pr, &AtomicBool::new(false), &mut |_| {})
}

fn row(f: &tr_check::dfm::DfmFinding) -> String {
    let v = &f.violation;
    format!(
        "{:?} {:?} {:?} ({:.3}, {:.3}) {}",
        f.check,
        v.severity,
        v.layer,
        v.at.x as f64 / MM as f64,
        v.at.y as f64 / MM as f64,
        v.message
    )
}

/// Findings of `a` without a partner in `b` (same check, severity and layer; place within `tol`, any place for an
/// island).
fn unmatched(a: &DfmResult, b: &DfmResult, tol: i64) -> Vec<String> {
    let mut used = vec![false; b.findings.len()];
    let mut out = Vec::new();
    for f in &a.findings {
        let v = &f.violation;
        let hit = b.findings.iter().enumerate().position(|(k, g)| {
            let w = &g.violation;
            !used[k]
                && g.check == f.check
                && w.severity == v.severity
                && w.layer == v.layer
                && (f.check == DfmCheck::CopperIsland || {
                    // a text is its strokes in a file: the finding sits at the middle of them, not at the text's anchor
                    let t = if f.check == DfmCheck::SilkLineWidth {
                        2 * MM
                    } else {
                        tol
                    };
                    (w.at.x - v.at.x).abs() <= t && (w.at.y - v.at.y).abs() <= t
                })
        });
        match hit {
            Some(k) => used[k] = true,
            None => out.push(row(f)),
        }
    }
    out
}

fn same_findings(design: &DfmResult, fab: &DfmResult) {
    let lost = unmatched(design, fab, 100 * UM);
    let extra = unmatched(fab, design, 100 * UM);
    assert!(
        lost.is_empty() && extra.is_empty(),
        "only in the design check:\n{}\nonly in the file check:\n{}\nfile notes: {:?}",
        lost.join("\n"),
        extra.join("\n"),
        fab.notes
    );
}

/// Acceptance (R5 §8.3): the files of the sample Violations board give the findings of the board.
#[test]
fn the_files_of_the_sample_board_give_the_findings_of_the_board() {
    let b = violations_board();
    let pr = all_limits();
    let design = check(&b, &pr);
    assert!(
        design.findings.len() >= 7,
        "{:?}",
        design.findings.iter().map(row).collect::<Vec<_>>()
    );
    let fab = read_fab(&files_of(&b), 2 * MM).unwrap();
    let got = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
    same_findings(&design, &got);
    // and with every bundled maker profile
    for pr in tr_check::dfm::bundled_profiles() {
        let design = check(&b, &pr);
        let got = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
        same_findings(&design, &got);
        assert_eq!(
            (design.errors(), design.warnings()),
            (got.errors(), got.warnings()),
            "{}",
            pr.id
        );
    }
}

#[test]
fn the_files_of_a_board_with_every_kind_of_finding_give_its_findings() {
    let b = zoo();
    let pr = all_limits();
    let design = check(&b, &pr);
    for c in [
        DfmCheck::TrackWidth,
        DfmCheck::Clearance,
        DfmCheck::AnnularRing,
        DfmCheck::Drill,
        DfmCheck::AspectRatio,
        DfmCheck::HoleToHole,
        DfmCheck::CopperToEdge,
        DfmCheck::CopperSliver,
        DfmCheck::AcidTrap,
        DfmCheck::CopperIsland,
        DfmCheck::MaskBridge,
        DfmCheck::MaskOpening,
        DfmCheck::SilkOverPad,
        DfmCheck::SilkLineWidth,
        DfmCheck::SilkTextHeight,
    ] {
        assert!(
            design.findings.iter().any(|f| f.check == c),
            "the zoo has no {c:?} finding: {:?}",
            design.findings.iter().map(row).collect::<Vec<_>>()
        );
    }
    let fab = read_fab(&files_of(&b), 1_600 * UM).unwrap();
    // the job file states the thickness, every mask opening belongs to a pad or via: nothing to note
    assert!(fab.notes.is_empty(), "{:?}", fab.notes);
    assert_eq!(fab.board.stackup().thickness(), b.stackup().thickness());
    let got = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
    // the legend text height cannot be read from files: not checked, said so
    let mut design_wo_text = design.clone();
    design_wo_text
        .findings
        .retain(|f| f.check != DfmCheck::SilkTextHeight);
    same_findings(&design_wo_text, &got);
    let row_t = got
        .summary
        .iter()
        .find(|s| s.check == DfmCheck::SilkTextHeight)
        .unwrap();
    assert_eq!(row_t.state, CheckState::NotInFiles);
    assert!(got
        .findings
        .iter()
        .all(|f| f.check != DfmCheck::SilkTextHeight));
    // what became of the board: holes, pads, the outline
    let f = &fab.board;
    assert_eq!(f.vias().len(), b.vias().len());
    assert_eq!(f.pads().len(), b.pads().len());
    assert_eq!(f.copper_count(), 2);
    assert_eq!(
        f.outline().signed_area().abs(),
        b.outline().signed_area().abs()
    );
    let slot = f
        .pads()
        .iter()
        .find(|p| {
            p.hole
                .is_some_and(|h| matches!(h.kind, HoleKind::Slot { .. }))
        })
        .unwrap();
    assert_eq!(slot.position, p(25_000, 20_000));
    assert!(f.pads().iter().any(|p| p.hole.is_some_and(|h| !h.plated)));
    // pad names and designators from the attributes
    let u1 = f.component_by_designator("U1").unwrap();
    assert_eq!(f.pads_of(u1.id).count(), 8);
    // the tented pad stays tented, the tight one keeps its expansion
    let pad = |name: &str| f.pads_of(u1.id).find(|p| p.name == name).unwrap().clone();
    assert_eq!(pad("6").solder_mask, Expansion::None);
    assert_eq!(pad("2").solder_mask, Expansion::Manual(10 * UM));
    assert_eq!(pad("1").rotation, 45.0);
}

/// Files without net attributes: one net per piece of connected copper, the same findings.
#[test]
fn files_without_net_attributes_get_their_nets_from_touching_copper() {
    let b = zoo();
    let pr = all_limits();
    let stripped: Vec<(String, Vec<u8>)> = files_of(&b)
        .into_iter()
        .map(|(n, bytes)| {
            let t = String::from_utf8(bytes.clone()).unwrap_or_default();
            if n.ends_with(".gbr") {
                let kept: Vec<&str> = t.lines().filter(|l| !l.starts_with("%TO.N")).collect();
                (n, kept.join("\n").into_bytes())
            } else {
                (n, bytes)
            }
        })
        .collect();
    let fab = read_fab(&stripped, 2 * MM).unwrap();
    assert!(fab.nets_from_copper);
    assert!(
        fab.notes.iter().any(|n| n.contains("no net attributes")),
        "{:?}",
        fab.notes
    );
    let got = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
    let with = run_fab(
        &read_fab(&files_of(&b), 2 * MM).unwrap(),
        &pr,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    for c in [
        DfmCheck::Clearance,
        DfmCheck::TrackWidth,
        DfmCheck::AnnularRing,
        DfmCheck::MaskBridge,
    ] {
        let n = |r: &DfmResult| r.findings.iter().filter(|f| f.check == c).count();
        assert_eq!(n(&got), n(&with), "{c:?}");
    }
}

#[test]
fn missing_files_are_named_and_no_copper_is_refused() {
    let b = zoo();
    let only_copper: Vec<_> = files_of(&b)
        .into_iter()
        .filter(|(n, _)| n.starts_with("copper"))
        .collect();
    let fab = read_fab(&only_copper, 1_600 * UM).unwrap();
    let all = fab.notes.join("\n");
    for w in [
        "thickness",
        "No board outline",
        "No drill file",
        "No solder mask file",
    ] {
        assert!(all.contains(w), "{w}: {all}");
    }
    let none: Vec<_> = files_of(&b)
        .into_iter()
        .filter(|(n, _)| n.starts_with("silk"))
        .collect();
    let e = read_fab(&none, 1_600 * UM).unwrap_err();
    assert!(e.starts_with("no copper layer"), "{e}");
    // a folder
    let dir = std::env::temp_dir().join(format!("tr-check-fab-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (n, bytes) in files_of(&b) {
        std::fs::write(dir.join(n), bytes).unwrap();
    }
    std::fs::write(dir.join("readme.txt"), b"hello").unwrap();
    let fab = read_fab_dir(&dir, 1_600 * UM).unwrap();
    assert!(fab
        .files
        .iter()
        .any(|u| u.name == "readme.txt" && u.what.starts_with("not used")));
    assert!(fab
        .files
        .iter()
        .any(|u| u.name == "copper_l1.gbr" && u.what == "copper L1"));
    assert!(fab
        .files
        .iter()
        .any(|u| u.name == "drill_pth.drl" && u.what == "drill plated L1–L2"));
    let _ = Severity::Error;
}

/// The strokes of one text are one finding, not one per stroke.
#[test]
fn the_strokes_of_a_thin_text_are_one_finding() {
    let b = zoo();
    let fab = read_fab(&files_of(&b), 2 * MM).unwrap();
    let got = run_fab(&fab, &all_limits(), &AtomicBool::new(false), &mut |_| {});
    let thin: Vec<_> = got
        .findings
        .iter()
        .filter(|f| f.check == DfmCheck::SilkLineWidth)
        .collect();
    assert_eq!(
        thin.len(),
        2,
        "{:?}",
        thin.iter().map(|f| row(f)).collect::<Vec<_>>()
    );
    let text = thin.iter().find(|f| f.violation.objects.len() > 1).unwrap();
    assert!(
        text.violation
            .message
            .contains("14 silkscreen lines close together (a text or a drawing) on Top Overlay"),
        "{}",
        text.violation.message
    );
    let s = got
        .summary
        .iter()
        .find(|s| s.check == DfmCheck::SilkLineWidth)
        .unwrap();
    assert_eq!(s.errors, 2);
}
/// As many vias and copper tracks are read back from the files as the board has.
fn assert_same_copper(read: &Board, board: &Board) {
    let copper = |b: &Board| {
        (b.tracks().iter())
            .filter(|t| matches!(t.layer, Layer::Copper(_)))
            .count()
    };
    assert_eq!(read.vias().len(), board.vias().len());
    assert_eq!(copper(read), copper(board));
}

#[test]
fn the_files_of_the_largest_synthetic_board_are_read_and_checked() {
    let s = tr_geom::synth::generate(&tr_geom::synth::GenSpec::budget());
    let profile = tr_check::dfm::bundled_profiles()
        .into_iter()
        .find(|p| p.id == "jlcpcb-4l")
        .unwrap();
    let fab = read_fab(&files_of(&s.board), 1_600 * UM).unwrap();
    let r = run_fab(&fab, &profile, &AtomicBool::new(false), &mut |_| {});
    assert!(!r.cancelled);
    assert_same_copper(&fab.board, &s.board);
}

/// Budget: the files of the largest synthetic board are read and checked in under ten seconds (release build).
#[test]
fn timing_budget_the_files_of_the_largest_synthetic_board() {
    let s = tr_geom::synth::generate(&tr_geom::synth::GenSpec::budget());
    let files = files_of(&s.board);
    let profile = tr_check::dfm::bundled_profiles()
        .into_iter()
        .find(|p| p.id == "jlcpcb-4l")
        .unwrap();
    let t = std::time::Instant::now();
    let fab = read_fab(&files, 1_600 * UM).unwrap();
    let read = t.elapsed().as_secs_f64();
    let r = run_fab(&fab, &profile, &AtomicBool::new(false), &mut |_| {});
    let secs = t.elapsed().as_secs_f64();
    println!("DFM of the files of the budget board: read {read:.2} s, total {secs:.2} s, {} errors, {} warnings", r.errors(), r.warnings());
    assert!(!r.cancelled);
    assert_same_copper(&fab.board, &s.board);
    if !cfg!(debug_assertions) {
        assert!(secs < 10.0, "{secs:.2} s");
    }
}

/// A 4-layer board with blind and buried vias, an inner track and a pour on an inner layer: the drill files of
/// every span are read back into vias of that span.
#[test]
fn blind_and_buried_vias_and_inner_layers_read_back() {
    let mut b = BoardBuilder::new(4, 1_600 * UM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(30_000, 20_000))));
    let (a, gnd) = (b.net("A"), b.net("GND"));
    b.add_via_span(p(5_000, 5_000), 300 * UM, 100 * UM, 0, 1, Some(a));
    b.add_via_span(p(10_000, 5_000), 260 * UM, 100 * UM, 1, 2, Some(a));
    b.add_via(p(15_000, 5_000), 500 * UM, 150 * UM, Some(gnd));
    b.add_track(
        Layer::Copper(1),
        p(5_000, 5_000),
        p(10_000, 5_000),
        80 * UM,
        Some(a),
    );
    let pg = b.add_polygon(
        "GND_L3",
        Layer::Copper(2),
        Contour::rect(Rect::new(p(12_000, 2_000), p(28_000, 18_000))),
        Some(gnd),
        PourSettings::default(),
    );
    b.polygon_mut(pg).unwrap().fill = Some(vec![Shape::new(Contour::rect(Rect::new(
        p(12_000, 2_000),
        p(28_000, 18_000),
    )))]);
    let board = b.build();
    let mut pr = all_limits();
    pr.limits.aspect_ratio = Some(Number {
        value: 2.0,
        unverified: false,
    });
    let design = check(&board, &pr);
    assert!(
        design
            .findings
            .iter()
            .filter(|f| f.check == DfmCheck::AspectRatio)
            .count()
            >= 2
    );
    let files = files_of(&board);
    assert!(files.iter().any(|(n, _)| n == "drill_l1_l2.drl"));
    let fab = read_fab(&files, 1_000 * UM).unwrap();
    assert_eq!(fab.board.copper_count(), 4);
    let spans: Vec<(u8, u8)> = fab
        .board
        .vias()
        .iter()
        .map(|v| (v.from.min(v.to), v.from.max(v.to)))
        .collect();
    for s in [(0, 1), (1, 2), (0, 3)] {
        assert!(spans.contains(&s), "{spans:?}");
    }
    let got = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
    same_findings(&design, &got);
    // copper balance: the inner pour covers most of its layer, the outer layers little
    let cu: std::collections::BTreeMap<u8, f64> = got.copper.iter().copied().collect();
    assert_eq!(cu.len(), 4);
    assert!((cu[&2] - 256.0 / 600.0 * 100.0).abs() < 1.0, "{cu:?}");
    assert!(cu[&0] < 1.0 && cu[&3] < 1.0, "{cu:?}");
    let dcu: std::collections::BTreeMap<u8, f64> = design.copper.iter().copied().collect();
    for (k, v) in &cu {
        assert!(
            (v - dcu[k]).abs() < 0.5,
            "layer {k}: design {} files {v}",
            dcu[k]
        );
    }
}

/// The report page names what was checked, every check and every finding with a link to its place.
#[test]
fn the_report_page_lists_checks_balance_notes_and_findings() {
    use tr_check::dfm_report::{balance_text, file_name, html, DfmReportInfo};
    let b = zoo();
    let fab = read_fab(&files_of(&b), 2 * MM).unwrap();
    let pr = all_limits();
    let res = run_fab(&fab, &pr, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(file_name("Main.PcbDoc"), "DFM Check - Main.html");
    let page = html(
        &fab.board,
        &DfmReportInfo {
            board: "Zoo.PcbDoc",
            project: "Zoo",
            date: "2026-11-19 03:00",
            elapsed_ms: Some(12.0),
            files: Some("/tmp/gerber"),
        },
        &pr,
        &res,
    );
    assert!(page.contains("<title>DFM Check – Zoo.PcbDoc</title>"));
    assert!(page.contains("the fabrication files in /tmp/gerber"));
    assert!(page.contains(&format!(
        "{} errors, {} warnings",
        res.errors(),
        res.warnings()
    )));
    assert!(
        page.contains("not checked – the files do not carry it"),
        "text height"
    );
    assert_eq!(
        page.matches("tracetium://Zoo.PcbDoc?at=").count(),
        res.findings.len()
    );
    assert!(page.contains("<h2>Copper balance</h2>"));
    let t = balance_text(&[(0, 40.0), (1, 10.0), (2, 70.0), (3, 35.0)]).unwrap();
    assert_eq!(t, "copper balance: L1 40 %, L2 10 %, L3 70 %, L4 35 %; opposite layers differ by at most 60 % (L2 / L3)");
}
