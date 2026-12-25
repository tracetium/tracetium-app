//! Batch DRC on synthetic boards: one board that breaks every check, one that keeps every rule (spec Q-041 §9).
use crate::common;

use common::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, TypeState, ViolationKind};
use tr_model::{Layer, RuleKind, RuleType, Scope};

fn run(b: &tr_model::Board, o: &BatchOptions) -> tr_check::BatchResult {
    run_batch(b, o, &AtomicBool::new(false), &mut |_| {})
}

fn by_kind(r: &tr_check::BatchResult) -> BTreeMap<ViolationKind, usize> {
    let mut m = BTreeMap::new();
    for v in &r.violations {
        *m.entry(v.detail).or_default() += 1;
    }
    m
}

#[test]
fn clean_board_has_no_violation_and_every_checked_type_in_the_summary() {
    let r = run(&clean_board(), &BatchOptions::default());
    for v in &r.violations {
        println!("{}", v.message);
    }
    assert_eq!(r.total, 0);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.summary.len(), 24);
    assert!(r
        .summary
        .iter()
        .all(|s| s.state == TypeState::Checked && s.count == 0 && s.rules == 1));
    assert!(!r.cancelled);
}

#[test]
fn zoo_board_reports_every_check_kind_once() {
    let b = zoo_board();
    let r = run(&b, &BatchOptions::default());
    for v in &r.violations {
        println!(
            "{:?} | {} | rule {:?} | at {:?}",
            v.detail, v.message, v.rule_name, v.at
        );
    }
    let k = by_kind(&r);
    use ViolationKind::*;
    // the crossing tracks are a short AND a clearance violation with gap 0 (the reference lists both)
    let want = [
        (Short, 1),
        (Clearance, 2),
        (Keepout, 2),
        (BoardEdge, 1),
        (UnroutedNet, 1),
        (UnconnectedPin, 1),
        (UnpouredPolygon, 1),
        (Width, 1),
        (RoutingLayer, 1),
        (ViaStyle, 1),
        (HoleSize, 1),
        (HoleToHole, 1),
        (AnnularRing, 2),
        (Height, 1),
    ];
    for (kind, n) in want {
        assert_eq!(k.get(&kind).copied().unwrap_or(0), n, "{kind:?}");
    }
    assert_eq!(r.total, r.violations.len());
    // shorts are listed first
    assert_eq!(r.violations[0].detail, Short);
    // every violation names its rule and the objects; the message carries both values in mm
    for v in &r.violations {
        assert!(!v.rule_name.is_empty(), "{}", v.message);
        assert!(!v.objects.is_empty(), "{}", v.message);
        assert!(!v.bbox.is_empty(), "{}", v.message);
    }
    let clr = r
        .violations
        .iter()
        .find(|v| v.detail == Clearance && v.actual == Some(100 * UM))
        .expect("the 100 µm clearance pair");
    assert_eq!(
        clr.message,
        "Clearance: 0.100 mm < 0.200 mm between Track (CLR1) and Track (CLR2) on Top Layer"
    );
    assert_eq!(clr.nets, ["CLR1", "CLR2"]);
    assert_eq!(clr.layer, Some(Layer::Copper(0)));
    let w = r.violations.iter().find(|v| v.detail == Width).unwrap();
    assert_eq!(
        w.message,
        "Width: 0.100 mm < 0.150 mm at Track (THIN) on Top Layer"
    );
    let open = r
        .violations
        .iter()
        .find(|v| v.detail == UnroutedNet)
        .unwrap();
    assert_eq!(
        open.message,
        "Un-Routed Net: net OPEN is in 2 pieces that are not connected"
    );
    assert_eq!(open.objects.len(), 2);
    let h = r.violations.iter().find(|v| v.detail == Height).unwrap();
    assert_eq!(h.message, "Height: 8.000 mm > 5.000 mm at Component U1");
    let pin = r
        .violations
        .iter()
        .find(|v| v.detail == UnconnectedPin)
        .unwrap();
    assert_eq!(
        pin.message,
        "Un-Connected Pin: Pad U1-1 has no net and no track"
    );
    // summary counts = listed counts per type
    let count = |t: RuleType| r.summary.iter().find(|s| s.ty == t).unwrap().count;
    assert_eq!(count(RuleType::Clearance), 4);
    assert_eq!(count(RuleType::ShortCircuit), 1);
    assert_eq!(count(RuleType::RoutingVias), 1);
}

#[test]
fn unticked_types_are_not_run_but_named() {
    // KB-0106: a type with enabled rules that is not ticked must be visible in the summary
    let b = zoo_board();
    let mut o = BatchOptions::default();
    o.types.remove(&RuleType::UnRoutedNet);
    o.types.remove(&RuleType::Clearance);
    let r = run(&b, &o);
    let k = by_kind(&r);
    assert!(!k.contains_key(&ViolationKind::UnroutedNet));
    assert!(!k.contains_key(&ViolationKind::Clearance));
    assert!(!k.contains_key(&ViolationKind::Keepout));
    assert_eq!(k[&ViolationKind::Short], 1);
    let s = r
        .summary
        .iter()
        .find(|s| s.ty == RuleType::UnRoutedNet)
        .unwrap();
    assert_eq!((s.state, s.count, s.rules), (TypeState::NotTicked, 0, 1));
    assert!(r
        .warnings
        .iter()
        .any(|w| w
            == "Un-Routed Net: 1 rule(s) enabled, but the type is not ticked for the batch check"));
}

/// Q-041 phase 5: the board's own Design Rule Checker options decide what a batch run looks at – a type unticked in
/// the file's Batch list is not run (and named), the file's limit is the listing limit; no record = the defaults.
#[test]
fn board_options_pick_the_types_and_the_listing_limit() {
    use tr_model::{BoardBuilder, DrcList, DrcOptions};
    let b = zoo_board();
    let d = BatchOptions::for_board(&b);
    let all = BatchOptions::default();
    assert_eq!(
        (d.types.clone(), d.stop_after),
        (all.types.clone(), all.stop_after)
    );
    // a record that ticks everything this version checks except Width, limit 3
    let ords: Vec<String> = tr_check::checked_types()
        .filter(|t| *t != RuleType::Width)
        .filter_map(|t| t.info().map(|i| i.ordinal))
        .collect::<std::collections::BTreeSet<u8>>()
        .into_iter()
        .map(|o| o.to_string())
        .collect();
    let kv = |k: &str, v: &str| (k.to_string(), v.to_string());
    let opts = DrcOptions::from_record(vec![
        kv("RECORD", "DesignRuleCheckerOptions"),
        kv("MAXVIOLATIONCOUNT", "3"),
        kv("RULESETTOCHECK", &format!("{},64,67", ords.join(","))),
        kv("ONLINERULESETTOCHECK", "0"),
    ]);
    assert_eq!(opts.ticked(DrcList::Batch, &RuleType::Width), Some(false));
    let mut bb = BoardBuilder::from_board(b);
    bb.set_drc_options(opts);
    let b = bb.build();
    let o = BatchOptions::for_board(&b);
    assert_eq!(o.stop_after, 3);
    assert!(!o.types.contains(&RuleType::Width));
    assert_eq!(o.types.len(), all.types.len() - 1);
    let r = run(&b, &o);
    let s = r.summary.iter().find(|s| s.ty == RuleType::Width).unwrap();
    assert_eq!(s.state, TypeState::NotTicked);
    assert!(
        r.violations.len() <= 3 && r.total > 3,
        "{} of {}",
        r.violations.len(),
        r.total
    );
    assert!(
        r.warnings.iter().any(|w| w.contains("Width")),
        "{:?}",
        r.warnings
    );
}

#[test]
fn listing_limit_never_hides_a_type_or_the_short() {
    // KB-0029: many clearance violations + one short, limit 5 → the short is listed first, every type counted
    let mut b = empty_board();
    zoo_rules(&mut b);
    let top = Layer::Copper(0);
    for i in 0..40i64 {
        let (n1, n2) = (b.net(&format!("A{i}")), b.net(&format!("B{i}")));
        let y = 2_000 + i * 900;
        b.add_track(top, p(5_000, y), p(10_000, y), 200 * UM, Some(n1));
        b.add_track(
            top,
            p(5_000, y + 300),
            p(10_000, y + 300),
            200 * UM,
            Some(n2),
        );
    }
    let (s1, s2) = (b.net("SH1"), b.net("SH2"));
    b.add_track(top, p(30_000, 5_000), p(40_000, 5_000), 200 * UM, Some(s1));
    b.add_track(top, p(35_000, 3_000), p(35_000, 7_000), 200 * UM, Some(s2));
    let b = b.build();
    let o = BatchOptions {
        stop_after: 5,
        ..BatchOptions::default()
    };
    let r = run(&b, &o);
    assert_eq!(r.violations.len(), 5);
    assert_eq!(r.violations[0].detail, ViolationKind::Short);
    // 41 clearance pairs + 1 short, and every one of the 82 loose tracks is a net antenna
    assert_eq!(r.total, 124);
    assert_eq!(r.listed_text(), "124 violations, listed 5 of them");
    assert_eq!(r.count(ViolationKind::NetAntenna), 82);
    let count = |t: RuleType| r.summary.iter().find(|s| s.ty == t).unwrap().count;
    assert_eq!(count(RuleType::Clearance), 41);
    assert_eq!(r.count(ViolationKind::Clearance), 41);
    assert_eq!(count(RuleType::ShortCircuit), 1);
}

#[test]
fn allowed_short_circuit_rule_drops_the_short() {
    let mut b = empty_board();
    let top = Layer::Copper(0);
    let (s1, s2) = (b.net("AGND"), b.net("DGND"));
    b.add_rule(
        "NoShorts",
        2,
        Scope::All,
        Scope::All,
        RuleKind::ShortCircuit { allowed: false },
    );
    b.add_rule(
        "GroundsMayTouch",
        1,
        Scope::Net("AGND".into()),
        Scope::Net("DGND".into()),
        RuleKind::ShortCircuit { allowed: true },
    );
    b.add_track(top, p(30_000, 5_000), p(40_000, 5_000), 200 * UM, Some(s1));
    b.add_track(top, p(35_000, 3_000), p(35_000, 7_000), 200 * UM, Some(s2));
    let other = b.net("SIG");
    b.add_track(
        top,
        p(38_000, 3_000),
        p(38_000, 7_000),
        200 * UM,
        Some(other),
    );
    let r = run(b.board(), &BatchOptions::default());
    let shorts: Vec<_> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Short)
        .collect();
    assert_eq!(
        shorts.len(),
        1,
        "{:?}",
        shorts.iter().map(|v| &v.message).collect::<Vec<_>>()
    );
    assert_eq!(shorts[0].nets, ["AGND", "SIG"]);
    assert_eq!(shorts[0].rule_name, "NoShorts");
    // the pair that may touch is no Clearance row either, the pair that may not still is one
    let clearance = |b: &tr_model::Board| -> Vec<Vec<String>> {
        let r = run(b, &BatchOptions::default());
        let rows = r.violations.into_iter();
        rows.filter(|v| v.detail == ViolationKind::Clearance)
            .map(|v| v.nets)
            .collect()
    };
    let sig = [["AGND".to_string(), "SIG".to_string()].to_vec()];
    assert_eq!(clearance(b.board()), sig);
    // copper of the two nets that comes close without touching stays a row
    b.add_track(top, p(30_000, 5_250), p(33_000, 5_250), 200 * UM, Some(s2));
    let rows = clearance(b.board());
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.contains(&vec!["AGND".to_string(), "DGND".to_string()]));
}

#[test]
fn scope_errors_of_checked_rules_are_warnings_that_name_the_rule() {
    // KB-0179 / KB-0293 / KB-0295: the message names the rule, the scope and the column
    let mut b = empty_board();
    b.add_rule(
        "W_typo",
        1,
        Scope::Query("InNetClas('PWR')".into()),
        Scope::All,
        RuleKind::Width {
            width: tr_model::Range3::fixed(200 * UM),
        },
    );
    b.add_rule(
        "W_paren",
        2,
        Scope::Query("(InNet('A')".into()),
        Scope::All,
        RuleKind::Width {
            width: tr_model::Range3::fixed(200 * UM),
        },
    );
    let n = b.net("A");
    b.add_track(
        Layer::Copper(0),
        p(5_000, 5_000),
        p(9_000, 5_000),
        100 * UM,
        Some(n),
    );
    let r = run(&b.build(), &BatchOptions::default());
    println!("{:#?}", r.warnings);
    assert!(r.warnings.iter().any(|w| w
        == "Rule \"W_typo\", scope 1, column 1: unknown name \"InNetClas\" – did you mean \"innetclass\"?"));
    assert!(r
        .warnings
        .iter()
        .any(|w| w.starts_with("Rule \"W_paren\", scope 1, column ")
            && w.ends_with("\")\" expected")));
    assert!(r
        .warnings
        .iter()
        .any(|w| w.starts_with("Rule \"W_typo\", scope 1: not evaluated for 1 of 1 objects")));
}

#[test]
fn cancel_before_the_start_returns_a_cancelled_empty_result() {
    let mut steps = Vec::new();
    let r = run_batch(
        &zoo_board(),
        &BatchOptions::default(),
        &AtomicBool::new(true),
        &mut |p| steps.push(p.what.to_string()),
    );
    assert!(r.cancelled);
    assert!(r.violations.is_empty());
    assert_eq!(steps, ["Design rules"]);
}

#[test]
fn progress_names_the_six_steps() {
    let mut steps = Vec::new();
    run_batch(
        &clean_board(),
        &BatchOptions::default(),
        &AtomicBool::new(false),
        &mut |p| steps.push((p.step, p.steps, p.what.to_string())),
    );
    assert_eq!(steps.len(), 6);
    assert_eq!(steps[0], (1, 6, "Design rules".to_string()));
    assert_eq!(steps[4].2, "Manufacturing, placement and SMT checks");
    assert_eq!(steps[5].2, "Summary");
}

#[test]
fn stored_pour_copper_gets_the_pour_arc_tolerance_against_keep_outs() {
    // corpus finding (R20261112T1210): fills stored by the reference sit a few µm inside the rule next to keep-out
    // tracks – polygonised arcs; the reference passes them (KB-0190 for copper, same reasoning for keep-outs)
    use tr_model::{Contour, PourSettings, Rect, Shape};
    let board = |arc_tol_um: i64| {
        let mut b = empty_board();
        b.add_rule(
            "Clearance",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: 200 * UM },
        );
        let gnd = b.net("GND");
        let top = Layer::Copper(0);
        // keep-out track along x = 20 mm (width 0.2 mm → edge at 19.9 mm); fill ends at 19.705 mm: gap 195 µm
        b.add_track(
            Layer::KeepOut,
            p(20_000, 5_000),
            p(20_000, 15_000),
            200 * UM,
            None,
        );
        let zone = Contour::rect(Rect::new(p(10_000, 5_000), p(19_705, 15_000)));
        let settings = PourSettings {
            arc_tolerance: arc_tol_um * UM,
            ..PourSettings::default()
        };
        let poly = b.add_polygon("GND", top, zone.clone(), Some(gnd), settings);
        b.polygon_mut(poly).unwrap().fill = Some(vec![Shape::new(zone)]);
        b.build()
    };
    let keepouts =
        |b: &tr_model::Board| run(b, &BatchOptions::default()).count(ViolationKind::Keepout);
    assert_eq!(
        keepouts(&board(10)),
        0,
        "5 µm short of the rule, 10 µm arc tolerance"
    );
    assert_eq!(
        keepouts(&board(1)),
        1,
        "5 µm short of the rule, 1 µm arc tolerance"
    );
}

/// The violations board of the sample folder (`Violations.PcbDoc`, tr-io-refeda `sample`), read from its file: the
/// batch check with the board's own options lists every tr-geom finding kind and every scan of this crate.
#[test]
fn the_sample_violations_board_lists_every_finding_kind() {
    let dir = std::env::temp_dir().join(format!("tr_check_violations_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Violations.PcbDoc");
    tr_io_refeda::sample::write_violations_pcbdoc(&path).unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    // the file's options: every checked type ticked for Batch, starved thermals below 50 %
    let o = BatchOptions::for_board(&b);
    assert_eq!(o.starved_thermals, Some(50));
    assert!(o.polygon_necks);
    let r = run(&b, &o);
    for v in &r.violations {
        println!(
            "{:?} | {} | rule {:?} | at {:?}",
            v.detail, v.message, v.rule_name, v.at
        );
    }
    for w in &r.warnings {
        println!("warning: {w}");
    }
    let k = by_kind(&r);
    use ViolationKind::*;
    let want = [
        (Short, 1),
        (Clearance, 2),
        (Keepout, 2),
        (BoardEdge, 1),
        (UnroutedNet, 2),
        (UnconnectedPin, 1),
        (UnpouredPolygon, 1),
        (Width, 1),
        (RoutingLayer, 1),
        (ViaStyle, 1),
        (HoleSize, 1),
        (HoleToHole, 1),
        (AnnularRing, 2),
        (Height, 1),
        (Neck, 1),
        (StarvedThermal, 1),
    ];
    for (kind, n) in want {
        assert_eq!(k.get(&kind).copied().unwrap_or(0), n, "{kind:?}");
    }
    assert_eq!(r.total, r.violations.len());
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let t = r
        .violations
        .iter()
        .find(|v| v.detail == StarvedThermal)
        .unwrap();
    assert_eq!(
        t.message,
        "Starved thermal: 1 of 4 spokes connect Pad T1 (GND) to Polygon GND_THERMAL (GND) when it is poured on Top Layer"
    );
    // without the report option the board's stored copper says nothing about spokes: no such row
    let off = run(
        &b,
        &BatchOptions {
            starved_thermals: None,
            ..o.clone()
        },
    );
    assert_eq!(by_kind(&off).get(&StarvedThermal), None);
    assert_eq!(off.total + 1, r.total);
    // one spoke of four = 25 %: listed below a limit above 25 %, not at 25 %
    assert_eq!(tr_check::starved_thermal_findings(&b, 100, false).len(), 1);
    assert_eq!(tr_check::starved_thermal_findings(&b, 25, false).len(), 0);
    assert_eq!(tr_check::starved_thermal_findings(&b, 26, false).len(), 1);
}

/// A pad fenced off from its pour keeps a piece of the pour's copper around it, but no way to the rest of its net:
/// Un-Routed Net lists it.
#[test]
fn a_pad_cut_off_from_its_pour_is_an_un_routed_net() {
    use tr_geom::model::{from_model, pour_all, ModelClearance};
    use tr_model::{Contour, PadShape, PourSettings, Rect};
    for fenced in [true, false] {
        let mut b = empty_board();
        zoo_rules(&mut b);
        let (gnd, sig) = (b.net("GND"), b.net("SIG"));
        let top = Layer::Copper(0);
        let mut pads = Vec::new();
        for (n, at) in [("1", p(10_000, 10_000)), ("2", p(20_000, 10_000))] {
            let s = PadShape::rect(1_000 * UM, 1_000 * UM);
            pads.push(b.add_smd_pad(None, n, at, top, s, Some(gnd)).0);
        }
        let c = [
            (7_000, 7_000),
            (13_000, 7_000),
            (13_000, 13_000),
            (7_000, 13_000),
        ];
        for i in 0..if fenced { 4 } else { 3 } {
            let (a, z) = (c[i], c[(i + 1) % 4]);
            b.add_track(top, p(a.0, a.1), p(z.0, z.1), 250 * UM, Some(sig));
        }
        let zone = Contour::rect(Rect::new(p(4_000, 4_000), p(24_000, 16_000)));
        b.add_polygon("G", top, zone, Some(gnd), PourSettings::default());
        let mut g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        pour_all(&mut g, &mut b, &rule);
        let r = run(b.board(), &BatchOptions::default());
        let open: Vec<_> = r
            .violations
            .iter()
            .filter(|v| v.detail == ViolationKind::UnroutedNet)
            .collect();
        assert_eq!(open.len(), usize::from(fenced), "{:?}", open);
        if let [v] = open[..] {
            let ids: Vec<u64> = v.objects.iter().map(|o| o.0).collect();
            assert_eq!(ids, pads);
            assert_eq!(v.nets, ["GND"]);
        }
    }
}

/// Four tracks of another net take all four spokes of a pad: no clearance is broken, and the pad is reported as not
/// connected. With the tracks a little farther off the spokes stay.
#[test]
fn a_pad_without_a_spoke_is_an_un_routed_net() {
    use tr_geom::model::{from_model, pour_all, ModelClearance};
    use tr_model::units::mil;
    use tr_model::{Board, Contour, PadShape, Point, PourSettings, Rect};
    for (off, th, want) in [
        (17.0, false, 1),
        (17.0, true, 1),
        (19.0, false, 0),
        (19.0, true, 0),
    ] {
        let mut b = Board::builder(2, 1600 * UM);
        b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
        let gap = RuleKind::Clearance { gap: mil(10.0) };
        b.add_rule("c", 1, Scope::All, Scope::All, gap);
        zoo_rules(&mut b);
        let rec = "RULEKIND=PolygonConnect|NAME=pc|PRIORITY=1|CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH=10mil|\
                   RELIEFENTRIES=4|POLYGONRELIEFANGLE=90 Angle|AIRGAPWIDTH=10mil";
        let pairs = rec.split('|').map(|e| {
            let (k, v) = e.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        });
        b.add_rule_record(None, pairs.collect());
        let (gnd, sig) = (b.net("GND"), b.net("SIG"));
        let c = p(30_000, 20_000);
        for (n, at) in [("1", c), ("2", p(10_000, 10_000))] {
            let s = PadShape::rect(mil(40.0), mil(40.0));
            if th {
                let hole = tr_model::Hole::round(mil(20.0), true);
                b.add_th_pad(None, n, at, s, hole, Some(gnd));
            } else {
                b.add_smd_pad(None, n, at, Layer::Copper(0), s, Some(gnd));
            }
        }
        let m = |x: f64, y: f64| Point::new(c.x + mil(x), c.y + mil(y));
        for (ux, uy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let at = |along: f64| m(along * ux - off * uy, along * uy + off * ux);
            b.add_track(Layer::Copper(0), at(34.0), at(60.0), mil(6.0), Some(sig));
        }
        let zone = Contour::rect(Rect::new(p(1_000, 1_000), p(50_000, 39_000)));
        let settings = PourSettings {
            min_neck: mil(5.0),
            ..PourSettings::default()
        };
        b.add_polygon("G", Layer::Copper(0), zone, Some(gnd), settings);
        let mut g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        pour_all(&mut g, &mut b, &rule);
        let r = run(b.board(), &BatchOptions::default());
        let of = |k: ViolationKind, net: &str| {
            let hits = r.violations.iter().filter(|v| v.detail == k);
            hits.filter(|v| v.nets.iter().any(|n| n == net)).count()
        };
        let what = format!("tracks at {off} mil, through hole {th}");
        assert_eq!(of(ViolationKind::UnroutedNet, "GND"), want, "{what}");
        assert_eq!(of(ViolationKind::Clearance, "GND"), 0, "{what}");
    }
}
