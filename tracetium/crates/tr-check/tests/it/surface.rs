//! The Q-052 surface checks on small synthetic boards: Silk To Solder Mask Clearance, Silk To Silk Clearance,
//! Minimum Solder Mask Sliver and Component Clearance (spec Q-052 §8).
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, BatchResult, ViolationKind};
use tr_model::{
    Board, BoardBuilder, BodyModel, Contour, Expansion, Layer, PadShape, Rect, RuleKind, RuleType,
    Scope, Side,
};

const TOP: Layer = Layer::Copper(0);
const SILK: Layer = Layer::Overlay(Side::Top);

fn check(b: &Board, ty: RuleType, kind: ViolationKind) -> BatchResult {
    let o = BatchOptions {
        types: [ty].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &o, &AtomicBool::new(false), &mut |_| {});
    for v in &r.violations {
        println!("{:?} | {}", v.detail, v.message);
    }
    assert!(r.violations.iter().all(|v| v.detail == kind));
    r
}

fn rule(b: &mut BoardBuilder, kind: RuleKind) -> tr_model::RuleId {
    b.add_rule("R", 1, Scope::All, Scope::All, kind)
}

/// Is `a` within 1 µm of `want`?
fn about(a: Option<i64>, want: i64) -> bool {
    a.is_some_and(|a| (a - want).abs() <= UM)
}

// ---------------------------------------------------------------- Silk To Solder Mask Clearance

/// A 1 mm pad at (10, 10) mm with a 50 µm mask expansion and a 0.1 mm silk line whose edge is 0.1 mm above the
/// opening (0.15 mm above the copper).
fn silk_mask_board(gap: i64, exposed: bool, tented: bool) -> Board {
    let mut b = empty_board();
    rule(&mut b, RuleKind::SolderMaskExpansion { expansion: 50 * UM });
    let id = rule(&mut b, RuleKind::SilkToSolderMask { gap });
    if exposed {
        b.rule_mut(id)
            .unwrap()
            .raw
            .push(("CLEARANCETOEXPOSEDCOPPER".into(), "TRUE".into()));
    }
    let a = b.net("A");
    let pad = b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(a),
    );
    if tented {
        b.pad_mut(pad).unwrap().solder_mask = Expansion::None;
    }
    b.add_track(SILK, p(8_000, 10_700), p(12_000, 10_700), 100 * UM, None);
    // silk far away and silk on the other side do not matter
    b.add_track(SILK, p(8_000, 15_000), p(12_000, 15_000), 100 * UM, None);
    b.add_track(
        Layer::Overlay(Side::Bottom),
        p(8_000, 10_000),
        p(12_000, 10_000),
        100 * UM,
        None,
    );
    b.build()
}

#[test]
fn silk_to_mask_measures_to_the_opening_or_to_the_exposed_copper() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::SilkToSolderMaskClearance,
            ViolationKind::SilkToMask,
        )
        .violations
    };
    let v = c(&silk_mask_board(150 * UM, false, false));
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 100 * UM), "{:?}", v[0].actual);
    assert_eq!(v[0].required, Some(150 * UM));
    assert_eq!(v[0].layer, Some(SILK));
    assert_eq!(v[0].objects.len(), 2);
    assert_eq!(v[0].rule_name, "R");
    assert!(
        v[0].message
            .starts_with("Silk To Solder Mask Clearance: Track to Pad 1 (A) 0.100 mm < 0.150 mm"),
        "{}",
        v[0].message
    );
    // at the limit / 2 µm over it
    assert!(c(&silk_mask_board(100 * UM, false, false)).is_empty());
    assert_eq!(c(&silk_mask_board(102 * UM, false, false)).len(), 1);
    // to the exposed copper the line is 0.15 mm away
    assert!(c(&silk_mask_board(150 * UM, true, false)).is_empty());
    let v = c(&silk_mask_board(200 * UM, true, false));
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 150 * UM), "{:?}", v[0].actual);
    // a tented pad has no opening
    assert!(c(&silk_mask_board(150 * UM, false, true)).is_empty());
    assert!(c(&silk_mask_board(200 * UM, true, true)).is_empty());
}

#[test]
fn a_text_on_a_pad_is_one_row_and_a_via_opening_counts_unless_tented() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::SilkToSolderMaskClearance,
            ViolationKind::SilkToMask,
        )
        .violations
    };
    let mut b = empty_board();
    rule(&mut b, RuleKind::SolderMaskExpansion { expansion: 50 * UM });
    rule(&mut b, RuleKind::SilkToSolderMask { gap: 100 * UM });
    let a = b.net("A");
    b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(a),
    );
    b.add_text(SILK, p(9_800, 9_800), MM, "R1");
    let via = b.add_via(p(30_000, 10_000), 600 * UM, 300 * UM, Some(a));
    b.add_track(SILK, p(29_000, 10_000), p(31_000, 10_000), 100 * UM, None);
    let v = c(&b.board().clone());
    assert_eq!(v.len(), 2);
    let text = v
        .iter()
        .find(|v| v.message.contains("Text \"R1\""))
        .unwrap();
    assert_eq!(text.actual, Some(0));
    assert!(v.iter().any(|v| v.message.contains("Via")));
    b.via_mut(via).unwrap().tented_top = true;
    assert_eq!(c(&b.build()).len(), 1);
}

// ---------------------------------------------------------------- Silk To Silk Clearance

/// The text "R1" (1 mm high, ink from its anchor line up) and a 0.1 mm silk line whose edge is `below` under the
/// anchor line.
fn silk_silk_board(gap: i64, below: i64) -> BoardBuilder {
    let mut b = empty_board();
    rule(&mut b, RuleKind::SilkToSilk { gap });
    b.add_text(SILK, p(20_000, 10_000), MM, "R1");
    let y = 10_000 - below / UM - 50;
    b.add_track(SILK, p(19_000, y), p(23_000, y), 100 * UM, None);
    b
}

#[test]
fn silk_to_silk_measures_text_ink_to_other_silk() {
    let c =
        |b: &Board| check(b, RuleType::SilkToSilkClearance, ViolationKind::SilkToSilk).violations;
    let v = c(&silk_silk_board(200 * UM, 150 * UM).build());
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 150 * UM), "{:?}", v[0].actual);
    assert!(
        v[0].message
            .starts_with("Silk To Silk Clearance: Text \"R1\" to Track 0.150 mm < 0.200 mm"),
        "{}",
        v[0].message
    );
    assert!(c(&silk_silk_board(150 * UM, 150 * UM).build()).is_empty());
    assert_eq!(c(&silk_silk_board(153 * UM, 150 * UM).build()).len(), 1);
    // two silk lines close to each other are not checked (text to any silk object only)
    let mut b = silk_silk_board(200 * UM, 500 * UM);
    b.add_track(SILK, p(19_000, 9_300), p(23_000, 9_300), 100 * UM, None);
    assert!(c(&b.board().clone()).is_empty());
    // a second text on top of the first: one row for the pair, gap 0; a hidden text is not there
    let t = b.add_text(SILK, p(20_200, 10_100), MM, "C7");
    let v = c(&b.board().clone());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(0));
    assert!(
        v[0].message.contains("Text \"R1\" to Text \"C7\""),
        "{}",
        v[0].message
    );
    b.text_mut(t).unwrap().hidden = true;
    assert!(c(&b.build()).is_empty());
}

// ---------------------------------------------------------------- Minimum Solder Mask Sliver

/// Two 1 mm pads with 0.25 mm between their copper.
fn sliver_board(width: i64, expansion: i64) -> Board {
    let mut b = empty_board();
    rule(&mut b, RuleKind::SolderMaskExpansion { expansion });
    rule(&mut b, RuleKind::MinSolderMaskSliver { width });
    let (a, n) = (b.net("A"), b.net("B"));
    b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(a),
    );
    b.add_smd_pad(
        None,
        "2",
        p(11_250, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(n),
    );
    b.build()
}

#[test]
fn a_mask_sliver_is_the_strip_between_two_openings() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::MinimumSolderMaskSliver,
            ViolationKind::MaskSliver,
        )
        .violations
    };
    let v = c(&sliver_board(200 * UM, 50 * UM));
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 150 * UM), "{:?}", v[0].actual);
    assert_eq!(v[0].layer, Some(Layer::SolderMask(Side::Top)));
    assert!(
        v[0].message
            .contains("Pad 1 (A) to Pad 2 (B) 0.150 mm < 0.200 mm"),
        "{}",
        v[0].message
    );
    assert!(c(&sliver_board(150 * UM, 50 * UM)).is_empty());
    assert_eq!(c(&sliver_board(153 * UM, 50 * UM)).len(), 1);
    // the openings touch (or overlap): one opening, no sliver
    assert!(c(&sliver_board(200 * UM, 125 * UM)).is_empty());
    assert!(c(&sliver_board(200 * UM, 200 * UM)).is_empty());
}

/// Measured in RefEDA: the strip between two openings is a row although other openings join them round the back,
/// and a U of tracks on the mask layer has one between its legs.
#[test]
fn a_mask_sliver_inside_joined_openings_is_reported() {
    let rows = |b: &Board| {
        let ty = RuleType::MinimumSolderMaskSliver;
        let v = check(b, ty, ViolationKind::MaskSliver).violations;
        v.iter()
            .map(|v| v.objects.iter().map(|o| o.0).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let mask = Layer::SolderMask(Side::Top);
    let mut b = BoardBuilder::from_board(sliver_board(200 * UM, 50 * UM));
    let pads: Vec<u64> = b.board().pads().iter().map(|p| p.id.0).collect();
    let way = [
        p(10_000, 10_000),
        p(10_000, 12_000),
        p(11_250, 12_000),
        p(11_250, 10_000),
    ];
    for w in way.windows(2) {
        b.add_track(mask, w[0], w[1], 400 * UM, None);
    }
    assert_eq!(rows(&b.build()), [pads]);
    let mut b = empty_board();
    let rule_kind = RuleKind::MinSolderMaskSliver { width: 200 * UM };
    rule(&mut b, rule_kind);
    let u = [
        p(10_000, 12_000),
        p(10_000, 10_000),
        p(10_350, 10_000),
        p(10_350, 12_000),
    ];
    let t: Vec<u64> = u
        .windows(2)
        .map(|w| b.add_track(mask, w[0], w[1], 200 * UM, None).0)
        .collect();
    assert_eq!(rows(&b.build()), [[t[0], t[2]]]);
}

/// Measured in RefEDA, mil, rule 10, openings 8 apart: a third opening between the two.
#[test]
fn a_fill_or_track_on_the_mask_that_bridges_a_pad_leaves_no_sliver() {
    const MIL: i64 = tr_model::units::UNITS_PER_MIL;
    let m = |x: i64, y: i64| tr_model::Point::new(x * MIL, y * MIL);
    let mask = Layer::SolderMask(Side::Top);
    let board = || {
        let mut b = empty_board();
        rule(&mut b, RuleKind::SolderMaskExpansion { expansion: 0 });
        rule(&mut b, RuleKind::MinSolderMaskSliver { width: 10 * MIL });
        let n = b.net("A");
        (b, n)
    };
    let gaps = |b: BoardBuilder| {
        let ty = RuleType::MinimumSolderMaskSliver;
        let v = check(&b.build(), ty, ViolationKind::MaskSliver).violations;
        let mils = |v: &tr_check::Violation| (v.actual.unwrap() as f64 / MIL as f64).round();
        v.iter().map(mils).collect::<Vec<_>>()
    };
    // two pads of 40 with their edges at x = 220 and 228
    let pads = || {
        let (mut b, n) = board();
        for (name, x) in [("1", 200), ("2", 248)] {
            let shape = PadShape::rect(40 * MIL, 40 * MIL);
            b.add_smd_pad(None, name, m(x, 200), TOP, shape, Some(n));
        }
        (b, n)
    };
    assert_eq!(gaps(pads().0), [8.0]);
    // a fill of any height that touches both, a track across, and one that only touches their upper ends
    for y in [181, 190, 219] {
        let (mut b, _) = pads();
        b.add_fill(mask, m(220, 180), m(228, y), 0.0, None);
        assert_eq!(gaps(b), [0.0; 0], "fill up to {y}");
    }
    let (mut b, _) = pads();
    b.add_track(mask, m(200, 223), m(248, 223), 10 * MIL, None);
    assert_eq!(gaps(b), [0.0; 0]);
    // the fill ends 1 before the right pad: that strip is the row
    let (mut b, _) = pads();
    b.add_fill(mask, m(215, 190), m(227, 210), 0.0, None);
    assert_eq!(gaps(b), [1.0]);
    // a via between them is no bridge
    let (mut b, n) = pads();
    b.add_via(m(224, 200), 16 * MIL, 8 * MIL, Some(n));
    assert_eq!(gaps(b), [8.0]);
    // nor is anything between two fills
    let (mut b, _) = board();
    b.add_fill(mask, m(180, 180), m(220, 220), 0.0, None);
    b.add_fill(mask, m(228, 180), m(268, 220), 0.0, None);
    b.add_fill(mask, m(210, 190), m(240, 195), 0.0, None);
    assert_eq!(gaps(b), [8.0]);
    // one pad and one fill are bridged like two pads
    let (mut b, n) = board();
    let shape = PadShape::rect(40 * MIL, 40 * MIL);
    b.add_smd_pad(None, "1", m(200, 200), TOP, shape, Some(n));
    b.add_fill(mask, m(228, 180), m(268, 220), 0.0, None);
    b.add_fill(mask, m(210, 190), m(240, 195), 0.0, None);
    assert_eq!(gaps(b), [0.0; 0]);
}

// ---------------------------------------------------------------- Component Clearance

/// A two-pad component: 0.8 mm pads at x ± 0.6 mm. Its box is 2 mm wide and 0.8 mm high.
fn part(b: &mut BoardBuilder, name: &str, x: i64, y: i64, side: Side) -> tr_model::ComponentId {
    let c = b.add_component(name, "0603", p(x, y), 0.0, side);
    let layer = match side {
        Side::Top => TOP,
        Side::Bottom => Layer::Copper(1),
    };
    for (n, dx) in [("1", -600), ("2", 600)] {
        b.add_smd_pad(
            Some(c),
            n,
            p(x + dx, y),
            layer,
            PadShape::rect(800 * UM, 800 * UM),
            None,
        );
    }
    c
}

/// R1 at (10, 10) mm and R2 `apart` to the right of R1's box (µm).
fn parts_board(gap: i64, apart: i64) -> BoardBuilder {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::ComponentClearance {
            gap,
            vertical_gap: 200 * UM,
            mode: 0,
            show_distances: false,
        },
    );
    part(&mut b, "R1", 10_000, 10_000, Side::Top);
    part(&mut b, "R2", 12_000 + apart, 10_000, Side::Top);
    b
}

#[test]
fn component_clearance_is_the_gap_between_the_component_boxes_of_one_side() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::ComponentClearance,
            ViolationKind::ComponentClearance,
        )
    };
    let r = c(&parts_board(500 * UM, 300).build());
    let v = &r.violations;
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 300 * UM), "{:?}", v[0].actual);
    assert_eq!(v[0].required, Some(500 * UM));
    assert!(
        v[0].message
            .starts_with("Component Clearance: Component R1 to Component R2 0.300 mm < 0.500 mm"),
        "{}",
        v[0].message
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(c(&parts_board(300 * UM, 300).build()).violations.is_empty());
    assert_eq!(c(&parts_board(303 * UM, 300).build()).violations.len(), 1);
    // boxes that touch pass at gap 0; a negative gap switches the check off
    assert!(c(&parts_board(0, 0).build()).violations.is_empty());
    assert!(c(&parts_board(-1, 0).build()).violations.is_empty());
    // a component on the other side is never a neighbour; the component's own silk widens its box
    let mut b = parts_board(500 * UM, 800);
    part(&mut b, "R3", 10_000, 10_000, Side::Bottom);
    assert!(c(&b.board().clone()).violations.is_empty());
    let r1 = b.board().components().iter().next().unwrap().id;
    let t = b.add_track(SILK, p(11_000, 9_500), p(11_400, 9_500), 100 * UM, None);
    b.track_mut(t).unwrap().component = Some(r1);
    let v = c(&b.build()).violations;
    assert_eq!(v.len(), 1);
    assert!(about(v[0].actual, 350 * UM), "{:?}", v[0].actual);
}

#[test]
fn a_3d_body_outline_replaces_the_box_and_heights_apart_are_said() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::ComponentClearance,
            ViolationKind::ComponentClearance,
        )
    };
    // R1 gets a body that overhangs its pads by 1 mm to the right, 2 … 3 mm above the board; R2 is 1 mm high
    let mut b = parts_board(500 * UM, 800);
    let ids: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    let body = b.add_body(
        Some(ids[0]),
        Layer::Mechanical(13),
        Side::Top,
        BodyModel::Extruded,
        p(10_000, 10_000),
        [0.0; 3],
        0,
    );
    {
        let x = b.body_mut(body).unwrap();
        x.outline = Contour::rect(Rect::new(p(9_000, 9_600), p(12_000, 10_400)));
        (x.standoff, x.overall) = (2 * MM, 3 * MM);
    }
    b.component_mut(ids[1]).unwrap().height = MM;
    let r = c(&b.build());
    assert_eq!(r.violations.len(), 1);
    assert!(
        about(r.violations[0].actual, 0),
        "{:?}",
        r.violations[0].actual
    );
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    assert!(r.warnings[0]
        .starts_with("Component Clearance: 1 pair(s) are listed by the horizontal gap"));
}

#[test]
fn a_truetype_text_is_measured_with_its_glyph_outlines() {
    // the face must be installed (CI images have DejaVu); skipped without it
    if tr_out::ttfont::find_face("DejaVu Sans", false, false).is_none() {
        eprintln!("DejaVu Sans not installed – skipped");
        return;
    }
    let c =
        |b: &Board| check(b, RuleType::SilkToSilkClearance, ViolationKind::SilkToSilk).violations;
    // "R1" 1 mm high at (20, 10) mm; a silk line whose upper edge is 0.15 mm under the baseline
    let mut b = silk_silk_board(400 * UM, 150 * UM);
    let t = b.board().texts().iter().next().unwrap().id;
    let stroke = c(&b.board().clone());
    b.text_mut(t).unwrap().font = tr_model::Font::TrueType {
        name: "DejaVu Sans".into(),
        bold: false,
        italic: false,
    };
    let tt = c(&b.board().clone());
    assert_eq!(tt.len(), 1, "{tt:?}");
    // the glyphs of R and 1 stand on the baseline: the gap is the 0.15 mm to it (within the outline flattening)
    let d = tt[0].actual.unwrap();
    assert!((d - 150 * UM).abs() <= 10 * UM, "{d}");
    assert_eq!(stroke.len(), 1);
    // the glyph outlines are not the stroke glyphs: the ink reaches other places (the row's witness moves)
    assert_ne!(tt[0].at, stroke[0].at);
    // a line far to the right of the outline passes, although it is inside the text's frame height
    let mut b = empty_board();
    rule(&mut b, RuleKind::SilkToSilk { gap: 100 * UM });
    let t = b.add_text(SILK, p(20_000, 10_000), MM, "R1");
    b.text_mut(t).unwrap().font = tr_model::Font::TrueType {
        name: "DejaVu Sans".into(),
        bold: false,
        italic: false,
    };
    b.add_track(SILK, p(22_000, 9_000), p(22_000, 11_000), 100 * UM, None);
    assert!(c(&b.build()).is_empty());
}

#[test]
fn component_clearance_draws_the_distance_line_when_the_rule_asks() {
    let run = |show: bool| {
        let mut b = empty_board();
        rule(
            &mut b,
            RuleKind::ComponentClearance {
                gap: 500 * UM,
                vertical_gap: 200 * UM,
                mode: 0,
                show_distances: show,
            },
        );
        part(&mut b, "R1", 10_000, 10_000, Side::Top);
        part(&mut b, "R2", 12_300, 10_000, Side::Top);
        check(
            &b.build(),
            RuleType::ComponentClearance,
            ViolationKind::ComponentClearance,
        )
        .violations
    };
    assert_eq!(run(false)[0].line, None);
    let v = run(true);
    assert_eq!(v.len(), 1);
    let (a, b) = v[0].line.expect("a distance line");
    // from the right edge of R1's box (x 11 mm) to the left edge of R2's box (x 11.3 mm), level
    assert_eq!((a.x, b.x), (11_000 * UM, 11_300 * UM), "{a:?} {b:?}");
    assert_eq!(a.y, b.y);
    assert!(a.y >= 9_600 * UM && a.y <= 10_400 * UM, "{a:?}");
}

/// Q-122: a closed rectangle of tracks (0.05 mm wide) on mechanical layer `m` around `(x, y)` (µm), half sizes
/// `hx`, `hy`, owned by component `c`.
fn courtyard(
    b: &mut BoardBuilder,
    c: tr_model::ComponentId,
    m: u16,
    x: i64,
    y: i64,
    hx: i64,
    hy: i64,
) {
    let pts = [
        p(x - hx, y - hy),
        p(x + hx, y - hy),
        p(x + hx, y + hy),
        p(x - hx, y + hy),
    ];
    for i in 0..4 {
        let t = b.add_track(
            Layer::Mechanical(m),
            pts[i],
            pts[(i + 1) % 4],
            50 * UM,
            None,
        );
        b.track_mut(t).unwrap().component = Some(c);
    }
}

fn courtyard_kinds(b: &mut BoardBuilder, kinds: &[(u16, &str)], pairs: &[(u16, u16)]) {
    let mut st = b.board().stackup().clone();
    st.mechanical_kinds = kinds.iter().map(|(n, k)| (*n, k.to_string())).collect();
    st.mechanical_pairs = pairs.to_vec();
    b.stackup(st);
}

#[test]
fn a_courtyard_outline_is_the_body_of_a_component_without_3d_body() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::ComponentClearance,
            ViolationKind::ComponentClearance,
        )
        .violations
    };
    // R1 / R2 pad boxes 1.4 mm apart (R1 box right edge 11.0 mm, R2 box left edge 12.4 mm); gap 0.5 mm passes
    let mut b = parts_board(500 * UM, 1_400);
    assert!(c(&b.board().clone()).is_empty());
    let ids: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    // courtyards reaching 0.5 mm beyond the boxes on both sides: centre lines 0.4 mm apart → violation
    courtyard(&mut b, ids[0], 15, 10_000, 10_000, 1_500, 900);
    courtyard(&mut b, ids[1], 15, 13_400, 10_000, 1_500, 900);
    // without a courtyard-type layer the tracks are ordinary mechanical lines: still the pad boxes
    assert!(c(&b.board().clone()).is_empty());
    courtyard_kinds(
        &mut b,
        &[(15, "CourtyardTop"), (16, "CourtyardBottom")],
        &[(15, 16)],
    );
    let v = c(&b.board().clone());
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(about(v[0].actual, 400 * UM), "{:?}", v[0].actual);
    // courtyards that touch (centre lines on one line) pass at gap 0
    let mut t = parts_board(0, 1_400);
    let ids: Vec<_> = t.board().components().iter().map(|c| c.id).collect();
    courtyard(&mut t, ids[0], 15, 10_000, 10_000, 1_700, 900);
    courtyard(&mut t, ids[1], 15, 13_400, 10_000, 1_700, 900);
    courtyard_kinds(&mut t, &[(15, "CourtyardTop")], &[]);
    assert!(c(&t.build()).is_empty());
}

#[test]
fn courtyards_of_arcs_open_outlines_and_the_bottom_side() {
    let c = |b: &Board| {
        check(
            b,
            RuleType::ComponentClearance,
            ViolationKind::ComponentClearance,
        )
        .violations
    };
    // R1: a round courtyard (two half arcs, radius 1.6 mm) – its edge reaches x 11.6 mm; R2's pad box starts at
    // 11.9 mm (apart 900 µm from the 11.0 mm box edge) → 0.3 mm < 0.5 mm
    let mut b = parts_board(500 * UM, 900);
    let ids: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    for (s, e) in [(0.0, 180.0), (180.0, 360.0)] {
        let a = b.add_arc(
            Layer::Mechanical(15),
            p(10_000, 10_000),
            1_600 * UM,
            s,
            e,
            50 * UM,
            None,
        );
        b.arc_mut(a).unwrap().component = Some(ids[0]);
    }
    courtyard_kinds(&mut b, &[(15, "CourtyardTop")], &[]);
    let v = c(&b.board().clone());
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(
        (v[0].actual.unwrap() - 300 * UM).abs() <= 5 * UM,
        "{:?}",
        v[0].actual
    );
    // an open courtyard (three sides only) is the box around its lines: right edge 11.5 mm, R2's box at 11.9 mm
    let mut o = parts_board(500 * UM, 900);
    let ids: Vec<_> = o.board().components().iter().map(|c| c.id).collect();
    for (a, z) in [
        (p(8_500, 9_100), p(11_500, 9_100)),
        (p(11_500, 9_100), p(11_500, 10_900)),
        (p(11_500, 10_900), p(8_500, 10_900)),
    ] {
        let t = o.add_track(Layer::Mechanical(15), a, z, 50 * UM, None);
        o.track_mut(t).unwrap().component = Some(ids[0]);
    }
    courtyard_kinds(&mut o, &[(15, "CourtyardTop")], &[]);
    let v = c(&o.board().clone());
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(about(v[0].actual, 400 * UM), "{:?}", v[0].actual);
    // bottom components: their courtyard sits on the pair partner of the top courtyard layer
    let mut d = empty_board();
    rule(
        &mut d,
        RuleKind::ComponentClearance {
            gap: 500 * UM,
            vertical_gap: 200 * UM,
            mode: 0,
            show_distances: false,
        },
    );
    let b1 = part(&mut d, "R1", 10_000, 10_000, Side::Bottom);
    let b2 = part(&mut d, "R2", 13_400, 10_000, Side::Bottom);
    courtyard(&mut d, b1, 16, 10_000, 10_000, 1_500, 900);
    courtyard(&mut d, b2, 16, 13_400, 10_000, 1_500, 900);
    // a top-side courtyard line of R1 on layer 15 is not its courtyard
    courtyard(&mut d, b1, 15, 10_000, 10_000, 1_700, 900);
    courtyard_kinds(&mut d, &[(15, "CourtyardTop")], &[(15, 16)]);
    let v = c(&d.build());
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(about(v[0].actual, 400 * UM), "{:?}", v[0].actual);
}
