use tr_model::rules::{Range3, RuleKind, Scope};
use tr_model::units::{self, from_refeda, mil, mm, to_refeda, Point, Rect};
use tr_model::*;

fn sample() -> (Board, NetId, NetId, ComponentId) {
    let mut b = Board::builder(4, mm(1.6));
    b.name("sample")
        .outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(50.0, 30.0)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let p = b.net("USB_P");
    let n = b.net("USB_N");
    b.add_net_class("Power", vec![gnd]);
    b.add_diff_pair("USB", p, n);
    let u1 = b.add_component("U1", "SOIC8", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(u1),
        "1",
        Point::mm(8.0, 10.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.5), mm(0.6)),
        Some(sig),
    );
    b.add_th_pad(
        Some(u1),
        "2",
        Point::mm(12.0, 10.0),
        PadShape::round(mm(1.6)),
        Hole::round(mm(0.9), true),
        Some(gnd),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(8.0, 10.0),
        Point::mm(20.0, 10.0),
        mm(0.25),
        Some(sig),
    );
    b.add_arc(
        Layer::Copper(3),
        Point::mm(25.0, 15.0),
        mm(2.0),
        0.0,
        90.0,
        mm(0.2),
        Some(gnd),
    );
    b.add_via(Point::mm(20.0, 10.0), mm(0.6), mm(0.3), Some(sig));
    b.add_via_span(Point::mm(22.0, 10.0), mm(0.45), mm(0.2), 0, 1, Some(gnd));
    b.add_polygon(
        "GND pour",
        Layer::Copper(1),
        Contour::rect(Rect::new(Point::mm(1.0, 1.0), Point::mm(49.0, 29.0))),
        Some(gnd),
        PourSettings::default(),
    );
    b.add_rule(
        "Clearance",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.15) },
    );
    b.add_rule(
        "PowerClr",
        1,
        Scope::NetClass("Power".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(0.3) },
    );
    b.add_rule(
        "PowerW",
        1,
        Scope::NetClass("Power".into()),
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: mm(0.3),
                preferred: mm(0.5),
                max: mm(2.0),
            },
        },
    );
    b.add_rule(
        "Odd",
        0,
        Scope::Query("InNamedPolygon('x')".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(9.0) },
    );
    b.add_rule(
        "DP",
        1,
        Scope::DiffPair("USB".into()),
        Scope::All,
        RuleKind::DiffPair {
            width: Range3::fixed(mm(0.2)),
            gap: Range3::fixed(mm(0.15)),
            max_uncoupled: mm(5.0),
        },
    );
    (b.build(), gnd, sig, u1)
}

#[test]
fn units_are_exact_for_mm_mil_and_refeda() {
    assert_eq!(mm(1.0), 100_000_000);
    assert_eq!(mil(1.0), 2_540_000);
    assert_eq!(mm(25.4), units::inch(1.0));
    assert_eq!(from_refeda(10_000), mil(1.0));
    assert_eq!(to_refeda(mil(12.3456)), 123_456);
    assert_eq!(to_refeda(mm(0.1)), 39_370); // 3.937007… mil → nearest 1e-4 mil
    assert_eq!(units::to_mm(mm(0.15)), 0.15);
    assert_eq!(
        Point::mm(1.0, 0.0).rotated(Point::ORIGIN, 90.0),
        Point::mm(0.0, 1.0)
    );
    assert_eq!(
        Point::mm(1.0, 2.0).rotated(Point::ORIGIN, -90.0),
        Point::mm(2.0, -1.0)
    );
    assert_eq!(units::norm_deg(-90.0), 270.0);
    assert_eq!(
        units::dist2(Point::new(0, 0), Point::new(mm(1000.0), 0)),
        (mm(1000.0) as i128).pow(2)
    );
}

#[test]
fn ids_are_unique_stable_and_never_reused() {
    let (board, gnd, sig, u1) = sample();
    let next = board.next_id();
    let mut all: Vec<u64> = vec![gnd.0, sig.0, u1.0];
    all.extend(board.pads().iter().map(|p| p.id.0));
    all.extend(board.tracks().iter().map(|p| p.id.0));
    all.extend(board.vias().iter().map(|p| p.id.0));
    let n = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), n);
    let mut e = BoardBuilder::from_board(board);
    let t = e.board().tracks().iter().next().unwrap().id;
    assert_eq!(e.remove(t), Some(ObjKind::Track));
    assert_eq!(e.remove(t), None);
    let t2 = e.add_track(
        Layer::Copper(0),
        Point::ORIGIN,
        Point::mm(1.0, 0.0),
        mm(0.2),
        None,
    );
    assert!(t2.0 >= next, "removed IDs are never reused");
    assert!(e.board().track(t).is_none());
    assert_eq!(e.board().kind_of(t2), Some(ObjKind::Track));
}

#[test]
fn removing_a_component_removes_its_pads_and_a_net_clears_references() {
    let (board, gnd, _sig, u1) = sample();
    let mut e = BoardBuilder::from_board(board);
    assert_eq!(e.board().pads_of(u1).count(), 2);
    e.remove(u1);
    assert_eq!(e.board().pads().len(), 0);
    e.remove(gnd);
    let b = e.build();
    assert!(b.net_by_name("GND").is_none());
    assert!(b.polygons().iter().all(|p| p.net.is_none()));
    assert!(b.net_classes().iter().all(|c| c.nets.is_empty()));
}

#[test]
fn layers_vias_and_pads_per_copper_layer() {
    let (b, ..) = sample();
    assert_eq!(b.copper_count(), 4);
    assert_eq!(b.stackup().layer_name(Layer::Copper(3)), "Bottom Layer");
    assert_eq!(b.stackup().layer_name(Layer::Copper(1)), "Mid-Layer 1");
    assert_eq!(Layer::Copper(0).flipped(4), Layer::Copper(3));
    assert_eq!(
        Layer::Overlay(Side::Top).flipped(4),
        Layer::Overlay(Side::Bottom)
    );
    // top: smd pad + th pad + track + 2 vias ; layer 2: th pad + through via (blind 0..1 does not reach)
    assert_eq!(b.copper_on(0).len(), 5);
    let l2 = b.copper_on(2);
    assert_eq!(
        l2.len(),
        2,
        "{:?}",
        l2.iter().map(|c| c.id()).collect::<Vec<_>>()
    );
    let blind = b.vias().iter().find(|v| !v.is_through(4)).unwrap();
    assert!(blind.spans(1) && !blind.spans(2));
    assert!((b.stackup().thickness() - mm(1.6)).abs() <= 3);
}

#[test]
fn rule_resolution_by_priority_and_scope() {
    let (b, gnd, sig, _) = sample();
    let l = Layer::Copper(0);
    assert_eq!(b.clearance(Some(sig), Some(sig), l), mm(0.15));
    assert_eq!(
        b.clearance(Some(sig), Some(gnd), l),
        mm(0.3),
        "binary rule matches either order"
    );
    assert_eq!(b.clearance(None, None, l), mm(0.15));
    assert_eq!(b.width_rule(Some(gnd), l).preferred, mm(0.5));
    assert_eq!(b.width_rule(Some(sig), l), b.defaults().width);
    let dp = b.diff_pairs().iter().next().unwrap();
    assert!(matches!(
        b.diff_pair_rule(dp).unwrap().kind,
        RuleKind::DiffPair { .. }
    ));
    assert_eq!(b.via_style(None).0.preferred, mil(50.0));
}

#[test]
fn contours_flatten_and_bbox() {
    let c = Contour::circle(Point::ORIGIN, mm(1.0));
    let pts = c.flatten(units::um(1.0));
    assert!(pts.len() > 40);
    for p in &pts {
        assert!((p.len() - mm(1.0) as f64).abs() < 2.0);
    }
    let a = c.signed_area2() as f64 / 2.0;
    let exact = std::f64::consts::PI * (mm(1.0) as f64).powi(2);
    assert!((a - exact).abs() / exact < 1e-3);
    let r = Contour::rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(2.0, 1.0)));
    assert!(r.signed_area2() > 0);
    assert!(r.mirrored_x(0).signed_area2() < 0);
    assert_eq!(
        r.bbox(),
        Rect::new(Point::mm(0.0, 0.0), Point::mm(2.0, 1.0))
    );
    let f = Fill {
        id: FillId(1),
        layer: Layer::Copper(0),
        corner1: Point::mm(-1.0, -0.5),
        corner2: Point::mm(1.0, 0.5),
        rotation: 90.0,
        net: None,
        component: None,
        flags: PrimFlags::default(),
    };
    assert_eq!(
        f.contour().bbox(),
        Rect::new(Point::mm(-0.5, -1.0), Point::mm(0.5, 1.0))
    );
}

#[test]
fn pad_shapes_and_bbox() {
    let (b, ..) = sample();
    let th = b.pads().iter().find(|p| !p.is_smd()).unwrap();
    assert!(th.shape_on(2, 4).is_some());
    assert!(th.hole.unwrap().plated);
    let smd = b.pads().iter().find(|p| p.is_smd()).unwrap();
    assert!(smd.shape_on(0, 4).is_some() && smd.shape_on(3, 4).is_none());
    let bb = smd.bbox();
    assert_eq!(bb.width(), mm(1.5));
    assert_eq!(bb.height(), mm(0.6));
    let mut p = smd.clone();
    p.rotation = 90.0;
    assert_eq!(p.bbox().width(), mm(0.6));
}

#[test]
fn serde_json_round_trip() {
    let (b, ..) = sample();
    let s = serde_json::to_string(&b).unwrap();
    let back: Board = serde_json::from_str(&s).unwrap();
    assert_eq!(b, back);
    assert_eq!(back.next_id(), b.next_id());
}

#[test]
fn queries_by_name_and_net() {
    let (b, gnd, ..) = sample();
    assert_eq!(b.component_by_designator("U1").unwrap().footprint, "SOIC8");
    assert_eq!(b.net_by_name("GND").unwrap().id, gnd);
    assert_eq!(b.classes_of(gnd).next().unwrap().name, "Power");
    // th pad, arc, blind via, polygon
    assert_eq!(b.copper_of_net(gnd).len(), 4);
    assert_eq!(
        b.bbox(),
        Rect::new(Point::mm(0.0, 0.0), Point::mm(50.0, 30.0))
    );
    assert_eq!(MODEL_VERSION, env!("CARGO_PKG_VERSION"));
}

#[test]
fn bodies_models_and_the_edit_journal() {
    let (board, _gnd, _sig, u1) = sample();
    let mut e = BoardBuilder::from_board(board);
    assert!(
        e.take_changes().is_empty(),
        "from_board starts with an empty journal"
    );
    let body = e.add_body(
        Some(u1),
        Layer::Mechanical(13),
        Side::Top,
        BodyModel::Step {
            model_id: "{M1}".into(),
        },
        Point::mm(10.0, 10.0),
        [0.0, 0.0, 90.0],
        mm(0.1),
    );
    e.add_embedded_model(EmbeddedModel {
        id: "{M1}".into(),
        name: "part.step".into(),
        checksum: "123".into(),
        rotation: [0.0; 3],
        dz: 0,
        stream: Some(0),
    });
    let t = e.add_track(
        Layer::Copper(0),
        Point::ORIGIN,
        Point::mm(1.0, 0.0),
        mm(0.2),
        None,
    );
    e.track_mut(t).unwrap().width = mm(0.3);
    e.remove(u1);
    let ch = e.take_changes();
    assert_eq!(ch[0], Change::Added(body.into(), ObjKind::Body));
    assert_eq!(ch[1], Change::Added(t.into(), ObjKind::Track));
    assert_eq!(ch[2], Change::Modified(t.into(), ObjKind::Track));
    assert!(ch.contains(&Change::Removed(u1.into(), ObjKind::Component)));
    assert!(
        ch.contains(&Change::Removed(body.into(), ObjKind::Body)),
        "owned bodies go with the component"
    );
    assert!(e.take_changes().is_empty());
    let b = e.build();
    assert_eq!(b.bodies().len(), 0);
    assert_eq!(b.embedded_model("{M1}").unwrap().name, "part.step");
    let json = serde_json::to_string(&b).unwrap();
    let back: Board = serde_json::from_str(&json).unwrap();
    assert_eq!(back, b);
}

#[test]
fn v040_resolvers_and_replace_tracks() {
    let mut b = Board::builder(2, mm(1.6));
    let a = b.net("A");
    let c = b.net("B");
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.2) },
    );
    b.add_rule(
        "len",
        1,
        Scope::Net("A".into()),
        Scope::All,
        RuleKind::Length {
            min: mm(10.0),
            max: mm(20.0),
        },
    );
    b.add_rule(
        "mask",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: mm(0.05),
        },
    );
    let p = b.add_smd_pad(
        None,
        "1",
        Point::mm(0.0, 0.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(1.0)),
        Some(a),
    );
    b.pad_mut(p).unwrap().clearance = Some(mm(0.5));
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(2.0, 0.0),
        Point::mm(5.0, 0.0),
        mm(0.2),
        Some(c),
    );
    let t2 = b.add_track(
        Layer::Copper(0),
        Point::mm(2.0, 1.0),
        Point::mm(5.0, 1.0),
        mm(0.2),
        Some(c),
    );
    let _ = b.take_changes();
    let board = b.board().clone();
    assert_eq!(
        board.clearance_between(t.into(), t2.into(), Layer::Copper(0)),
        mm(0.2)
    );
    assert_eq!(
        board.clearance_between(p.into(), t.into(), Layer::Copper(0)),
        mm(0.5),
        "pad override wins"
    );
    let pad = board.pad(p).unwrap();
    assert_eq!(board.mask_expansion(pad), Some(mm(0.05)));
    assert_eq!(board.paste_expansion(pad), Some(0));
    assert_eq!(board.length_rule(a), Some((mm(10.0), mm(20.0))));
    assert_eq!(board.length_rule(c), None);
    let new = b.replace_tracks(
        &[t, t2],
        &[(
            Layer::Copper(0),
            Point::mm(2.0, 0.0),
            Point::mm(6.0, 0.0),
            mm(0.2),
            Some(c),
        )],
    );
    assert_eq!(new.len(), 1);
    let ch = b.take_changes();
    assert_eq!(ch.len(), 3, "2 removed + 1 added in the journal");
    assert!(b.board().track(t).is_none());
}

#[test]
fn queries_are_evaluated() {
    use tr_model::rules::{eval_query, ObjCtx};
    let classes = ["PRI", "PWR"];
    let o = ObjCtx {
        net: Some("VCC"),
        classes: &classes,
        layer: None,
        component: Some("U12"),
        diff_pair: None,
    };
    assert_eq!(
        eval_query("InComponent('U11') or InComponent('U12')", &o, None),
        Some(true)
    );
    assert_eq!(eval_query("not InNetClass('PRI')", &o, None), Some(false));
    assert_eq!(
        eval_query("InNetClass('PRI') and InNet('GND')", &o, None),
        Some(false)
    );
    assert_eq!(
        eval_query("(InNet('VCC') or InNet('X')) and InAnyNet", &o, None),
        Some(true)
    );
    assert_eq!(eval_query("IsPad", &o, None), None, "kind unknown");
    assert_eq!(eval_query("IsPad", &o, Some("SMDPad")), Some(true));
    assert_eq!(
        eval_query("IsVia or InNet('VCC')", &o, None),
        Some(true),
        "true wins over unknown"
    );
    assert_eq!(
        eval_query("(CompPinCount < 5)", &o, None),
        None,
        "operators not evaluated"
    );
    assert_eq!(eval_query("HasFootprint('X')", &o, None), None);
}

#[test]
fn v060_clearance_for_descriptions_and_side_aware_mask() {
    let mut b = Board::builder(4, mm(1.6));
    let a = b.net("A");
    let c = b.net("B");
    b.add_rule(
        "all",
        3,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.2) },
    );
    b.add_rule(
        "pad_track",
        1,
        Scope::Query("IsPad".into()),
        Scope::Query("IsTrack".into()),
        RuleKind::Clearance { gap: mm(0.3) },
    );
    b.add_rule(
        "mask_bottom",
        1,
        Scope::Layer(Layer::SolderMask(Side::Bottom)),
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: mm(0.1) },
    );
    b.add_rule(
        "mask_all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: mm(0.05),
        },
    );
    b.add_rule(
        "paste_top_copper",
        1,
        Scope::Layer(Layer::Copper(0)),
        Scope::All,
        RuleKind::PasteMaskExpansion {
            expansion: mm(-0.02),
        },
    );
    let p = b.add_smd_pad(
        None,
        "1",
        Point::mm(0.0, 0.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(1.0)),
        Some(a),
    );
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(2.0, 0.0),
        Point::mm(5.0, 0.0),
        mm(0.2),
        Some(c),
    );
    let v = b.add_via(Point::mm(8.0, 0.0), mm(0.6), mm(0.3), Some(c));
    let board = b.board().clone();
    // existing objects: unchanged behaviour, now through ObjDesc::of
    assert_eq!(
        board.clearance_between(p.into(), t.into(), Layer::Copper(0)),
        mm(0.3)
    );
    // a track that does not exist yet vs the pad
    let new_track = ObjDesc::new(ObjKind::Track, Some(c));
    let pad = ObjDesc::of(&board, p.into());
    assert!(pad.smd);
    assert_eq!(pad.query_kind(), "SMDPad");
    assert_eq!(
        board.clearance_for(&pad, &new_track, Layer::Copper(0)),
        mm(0.3)
    );
    assert_eq!(
        board.clearance_for(&new_track, &pad, Layer::Copper(0)),
        mm(0.3),
        "symmetric"
    );
    let new_via = ObjDesc::new(ObjKind::Via, Some(a));
    assert_eq!(
        board.clearance_for(&new_track, &new_via, Layer::Copper(0)),
        mm(0.2)
    );
    let mut ov = new_via;
    ov.clearance_override = Some(mm(0.5));
    assert_eq!(
        board.clearance_for(&new_track, &ov, Layer::Copper(0)),
        mm(0.5)
    );
    // side-aware mask / paste (LOUT 19)
    let padr = board.pad(p).unwrap();
    assert_eq!(board.mask_expansion_on(padr, Side::Top), Some(mm(0.05)));
    assert_eq!(board.mask_expansion_on(padr, Side::Bottom), Some(mm(0.1)));
    assert_eq!(
        board.mask_expansion(padr),
        Some(mm(0.05)),
        "side-free resolver unchanged"
    );
    assert_eq!(board.paste_expansion_on(padr, Side::Top), Some(mm(-0.02)));
    assert_eq!(board.paste_expansion_on(padr, Side::Bottom), Some(0));
    let via = board.via(v).unwrap();
    assert_eq!(
        board.via_mask_expansion_on(via, Side::Bottom),
        Some(mm(0.1))
    );
    assert_eq!(board.via_mask_expansion_on(via, Side::Top), Some(mm(0.05)));
    let mut tented = via.clone();
    tented.tented_top = true;
    assert_eq!(board.via_mask_expansion_on(&tented, Side::Top), None);
    assert_eq!(
        board.via_mask_expansion_on(&tented, Side::Bottom),
        Some(mm(0.1))
    );
}

#[test]
fn v070_outline_journal_and_net_mut() {
    let mut b = Board::builder(2, mm(1.6));
    let n = b.net("A");
    let _ = b.take_changes();
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(10.0, 10.0)));
    assert_eq!(
        b.take_changes(),
        vec![Change::Modified(Board::OUTLINE_ID, ObjKind::Outline)]
    );
    b.net_mut(n).unwrap().name = "B".into();
    assert_eq!(
        b.take_changes(),
        vec![Change::Modified(n.into(), ObjKind::Net)]
    );
    assert_eq!(b.board().net(n).unwrap().name, "B");
    assert!(
        b.board().kind_of(Board::OUTLINE_ID).is_none(),
        "marker id is never allocated"
    );
}

/// LGEO request 20 (0.8.1): kind-aware resolution evaluates `IsElectrical or IsPoly` instead of skipping it.
#[test]
fn resolve_kind_evaluates_kind_scoped_rules() {
    use tr_model::rules::{resolve, resolve_kind, ObjCtx};
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(10.0, 10.0)));
    b.add_rule(
        "edge",
        1,
        Scope::Query("IsElectrical or IsPoly".into()),
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: mm(0.5) },
    );
    let board = b.build();
    let ctx = ObjCtx::default();
    let is_edge = |k: &RuleKind| matches!(k, RuleKind::BoardOutlineClearance { .. });
    // without the kind: the rule cannot be evaluated → skipped (old behaviour, unchanged)
    let (r, skipped) = resolve(board.rules().iter(), is_edge, &ctx, None);
    assert!(r.is_none());
    assert_eq!(skipped, 1);
    // with the kind: a polygon matches, a text does not
    let (r, skipped) = resolve_kind(board.rules().iter(), is_edge, (&ctx, Some("Polygon")), None);
    assert_eq!(r.map(|r| r.name.as_str()), Some("edge"));
    assert_eq!(skipped, 0);
    let (r, _) = resolve_kind(board.rules().iter(), is_edge, (&ctx, Some("Text")), None);
    assert!(r.is_none());
    assert_eq!(
        board
            .rule_for_kind(is_edge, (&ctx, Some("Via")), Some((&ctx, None)))
            .map(|r| r.name.as_str()),
        Some("edge")
    );
}

/// Flip (RefEDA `L`): a top part goes to the bottom mirrored about its reference point; flipping twice restores it.
#[test]
fn flip_component_mirrors_to_the_other_side_and_back() {
    let (b0, _, _, u1) = sample();
    let mut b = BoardBuilder::from_board(b0.clone());
    let axis = b.board().component(u1).unwrap().position.x;
    // a silk text and an arc owned by the part
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(9.0, 12.0),
        mm(1.0),
        "U1",
    );
    b.text_mut(t).unwrap().component = Some(u1);
    b.text_mut(t).unwrap().rotation = 30.0;
    assert!(b.flip_component(u1, axis));
    let f = b.board();
    let c = f.component(u1).unwrap();
    assert_eq!(c.side, Side::Bottom);
    let pads: Vec<_> = f
        .pads()
        .iter()
        .filter(|p| p.component == Some(u1))
        .collect();
    let smd = pads.iter().find(|p| p.name == "1").unwrap();
    assert_eq!(
        smd.position,
        Point::mm(12.0, 10.0),
        "mirrored about x = 10 mm"
    );
    assert!(
        matches!(
            smd.stack,
            PadStack::Smd {
                layer: Layer::Copper(3),
                ..
            }
        ),
        "top → bottom copper of 4"
    );
    let tt = f.texts().get(t).unwrap();
    assert_eq!(tt.layer, Layer::Overlay(Side::Bottom));
    assert!(tt.mirrored);
    assert_eq!(tt.rotation, 330.0);
    assert_eq!(tt.position, Point::mm(11.0, 12.0));
    assert!(b.flip_component(u1, axis));
    let back = b.build();
    assert_eq!(back.component(u1), b0.component(u1));
    let pads0: Vec<_> = b0
        .pads()
        .iter()
        .filter(|p| p.component == Some(u1))
        .cloned()
        .collect();
    let pads1: Vec<_> = back
        .pads()
        .iter()
        .filter(|p| p.component == Some(u1))
        .cloned()
        .collect();
    assert_eq!(pads0, pads1);
    let tb = back.texts().get(t).unwrap();
    assert!(!tb.mirrored);
    assert_eq!(tb.rotation, 30.0);
    assert_eq!(tb.layer, Layer::Overlay(Side::Top));
}

/// Q-289: a custom copper shape that names a pad of the part but carries no component index goes over with the part
/// (twice = identical); a shape naming a free pad and a shape owned by another part are left alone.
#[test]
fn flip_component_takes_a_region_that_names_only_its_pad() {
    use tr_model::shape::{Contour, Shape};
    let (b0, _, _, u1) = sample();
    let mut b = BoardBuilder::from_board(b0);
    let axis = b.board().component(u1).unwrap().position.x;
    let pad = b
        .board()
        .pads()
        .iter()
        .find(|p| p.component == Some(u1) && p.name == "1")
        .unwrap()
        .id;
    let tri = |dx: f64| {
        Shape::new(Contour::from_points([
            Point::mm(7.0 + dx, 9.0),
            Point::mm(8.0 + dx, 9.0),
            Point::mm(7.0 + dx, 11.0),
        ]))
    };
    let u2 = b.add_component("U2", "SOIC8", Point::mm(30.0, 10.0), 0.0, Side::Top);
    let free = b.add_smd_pad(
        None,
        "F",
        Point::mm(40.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.5)),
        None,
    );
    let by_pad = b.add_region(Layer::Copper(0), tri(0.0), RegionKind::Copper, None);
    let by_free = b.add_region(Layer::Copper(0), tri(32.0), RegionKind::Copper, None);
    let other = b.add_region(Layer::Copper(0), tri(22.0), RegionKind::Copper, None);
    b.region_mut(by_pad).unwrap().pad = Some(pad);
    b.region_mut(by_free).unwrap().pad = Some(free);
    {
        let r = b.region_mut(other).unwrap();
        r.component = Some(u2);
        r.pad = Some(pad);
    }
    let before: Vec<Region> = [by_pad, by_free, other]
        .iter()
        .map(|&i| b.board().region(i).unwrap().clone())
        .collect();
    assert!(b.flip_component(u1, axis));
    let f = b.board().region(by_pad).unwrap();
    assert_eq!(f.layer, Layer::Copper(3), "top → bottom copper of 4");
    assert_eq!(f.shape.outer, before[0].shape.outer.mirrored_x(axis));
    assert_eq!(f.component, None, "the link stays as the file stored it");
    assert_eq!(b.board().region(by_free).unwrap(), &before[1]);
    assert_eq!(b.board().region(other).unwrap(), &before[2]);
    assert!(b.flip_component(u1, axis));
    for (i, r0) in [by_pad, by_free, other].iter().zip(&before) {
        assert_eq!(b.board().region(*i).unwrap(), r0, "flip twice = identical");
    }
}

/// A flip moves what the part owns on a PAIRED mechanical layer to the partner layer (courtyard / fabrication of
/// the two sides) and leaves a mechanical layer without a partner alone; twice = where it was.
#[test]
fn flip_moves_paired_mechanical_layers_to_their_partner() {
    let (b0, _, _, u1) = sample();
    let mut b = BoardBuilder::from_board(b0.clone());
    let mut st = b.board().stackup().clone();
    st.mechanical_pairs = vec![(13, 14), (15, 16)];
    b.stackup(st);
    let axis = b.board().component(u1).unwrap().position.x;
    let mut ids = Vec::new();
    for layer in [13u16, 16, 2] {
        let t = b.add_track(
            Layer::Mechanical(layer),
            Point::mm(9.0, 9.0),
            Point::mm(11.0, 9.0),
            mm(0.1),
            None,
        );
        b.track_mut(t).unwrap().component = Some(u1);
        let x = b.add_text(Layer::Mechanical(layer), Point::mm(9.0, 12.0), mm(1.0), "F");
        b.text_mut(x).unwrap().component = Some(u1);
        ids.push((t, x, layer));
    }
    assert!(b.flip_component(u1, axis));
    for (&(t, x, _), to) in ids.iter().zip([14u16, 15, 2]) {
        assert_eq!(
            b.board().tracks().get(t).unwrap().layer,
            Layer::Mechanical(to)
        );
        assert_eq!(
            b.board().texts().get(x).unwrap().layer,
            Layer::Mechanical(to)
        );
    }
    assert!(b.flip_component(u1, axis));
    for &(t, x, layer) in &ids {
        assert_eq!(
            b.board().tracks().get(t).unwrap().layer,
            Layer::Mechanical(layer)
        );
        assert_eq!(
            b.board().texts().get(x).unwrap().layer,
            Layer::Mechanical(layer)
        );
    }
}

/// LGEO #21: a flip mirrors the pad-LOCAL frame too – offset land, chamfered corners, custom shape, hole offset and slot
/// angle – so an asymmetric pad becomes its mirror image (world = T·R(θ)·local → T'·R(−θ)·Mx·local); twice = identity.
#[test]
fn flip_mirrors_the_pad_local_frame() {
    use tr_model::shape::{Contour, Shape};
    let (b0, _, _, u1) = sample();
    let mut b = BoardBuilder::from_board(b0);
    let pid = b
        .board()
        .pads()
        .iter()
        .find(|p| p.component == Some(u1))
        .unwrap()
        .id;
    let tri = Shape::new(Contour::from_points([
        Point::mm(0.0, 0.0),
        Point::mm(1.0, 0.0),
        Point::mm(0.0, 2.0),
    ]));
    {
        let p = b.pad_mut(pid).unwrap();
        p.rotation = 30.0;
        p.hole = Some(Hole {
            diameter: mm(0.5),
            kind: HoleKind::Slot {
                length: mm(1.5),
                rotation: 20.0,
            },
            plated: true,
            offset: Point::mm(0.3, 0.1),
            tol_plus: 0,
            tol_minus: 0,
        });
        p.stack = PadStack::Through {
            top: PadShape::Simple {
                kind: PadShapeKind::Chamfered {
                    chamfer_pct: 25,
                    corners: 0b0101,
                },
                size_x: mm(2.0),
                size_y: mm(1.0),
                offset: Point::mm(0.4, -0.2),
            },
            mid: PadShape::round(mm(1.0)),
            bottom: PadShape::Custom { shape: tri.clone() },
            per_layer: Default::default(),
            remove_unused_inner: false,
        };
    }
    let before = b.board().pad(pid).unwrap().clone();
    let axis = b.board().component(u1).unwrap().position.x;
    assert!(b.flip_component(u1, axis));
    let f = b.board().pad(pid).unwrap().clone();
    let h = f.hole.as_ref().unwrap();
    // 0.13.1: pad rotation 180° − θ (RefEDA's form) and the local frame mirrored in Y – same world geometry
    assert_eq!(f.rotation, 150.0);
    assert_eq!(h.offset, Point::mm(0.3, -0.1));
    let world = |p: &Pad, o: Point| p.position + o.rotated(Point::ORIGIN, p.rotation);
    let wb = world(&before, before.hole.as_ref().unwrap().offset).mirrored_x(axis);
    let wa = world(&f, h.offset);
    assert!(
        (wb.x - wa.x).abs() <= 2 && (wb.y - wa.y).abs() <= 2,
        "hole centre is the mirror image: {wb:?} vs {wa:?}"
    );
    assert!(matches!(h.kind, HoleKind::Slot { rotation, .. } if rotation == 340.0));
    let PadStack::Through { top, bottom, .. } = &f.stack else {
        panic!("through")
    };
    // top and bottom swap sides: the old bottom (custom) is the new top, mirrored about local y = 0
    let PadShape::Custom { shape } = top else {
        panic!("custom on top")
    };
    let ys: Vec<i64> = shape.outer.vertices.iter().map(|v| v.p.y).collect();
    assert!(ys.iter().all(|y| *y <= 1) && ys.iter().any(|y| (*y + mm(2.0)).abs() <= 1));
    let PadShape::Simple { kind, offset, .. } = bottom else {
        panic!("simple on bottom")
    };
    assert_eq!(*offset, Point::mm(0.4, 0.2));
    assert_eq!(
        *kind,
        PadShapeKind::Chamfered {
            chamfer_pct: 25,
            corners: 0b0101 // TL + BL stay TL + BL under a Y mirror
        }
    );
    assert!(b.flip_component(u1, axis));
    assert_eq!(
        b.board().pad(pid).unwrap(),
        &before,
        "double flip = identity"
    );
}

/// L3D 8 (0.13.1): a flipped STEP body is the half turn of the unflipped one about the line x = axis in the board
/// mid-plane, under the documented `ComponentBody` placement (bottom: S = Rx(180°), z_side = −thickness) – checked on a
/// tilted body for a local point, and flipping twice restores the rotation.
#[test]
fn flipped_body_is_turned_over_about_the_flip_axis() {
    fn rx(a: f64, p: [f64; 3]) -> [f64; 3] {
        let (s, c) = a.to_radians().sin_cos();
        [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]]
    }
    fn ry(a: f64, p: [f64; 3]) -> [f64; 3] {
        let (s, c) = a.to_radians().sin_cos();
        [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
    }
    fn rz(a: f64, p: [f64; 3]) -> [f64; 3] {
        let (s, c) = a.to_radians().sin_cos();
        [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
    }
    // world = T(pos, z_side) · S · Rz(r2) · Ry(r1) · Rx(r0) · local   (dz = 0)
    fn world(b: &ComponentBody, t: f64, l: [f64; 3]) -> [f64; 3] {
        let q = rz(b.rotation[2], ry(b.rotation[1], rx(b.rotation[0], l)));
        let (q, zs) = match b.side {
            Side::Top => (q, 0.0),
            Side::Bottom => (rx(180.0, q), -t),
        };
        let mm = |c: Coord| c as f64 / mm(1.0) as f64;
        [mm(b.position.x) + q[0], mm(b.position.y) + q[1], zs + q[2]]
    }
    let (b0, _, _, u1) = sample();
    let mut b = BoardBuilder::from_board(b0);
    let axis = mm(20.0);
    let body = b.add_body(
        Some(u1),
        Layer::Overlay(Side::Top),
        Side::Top,
        // a STEP model turns over; an extruded body keeps its rotation (Q-319, test below)
        BodyModel::Step {
            model_id: "m".into(),
        },
        Point::mm(12.0, 15.0),
        [10.0, 20.0, 30.0],
        0,
    );
    let before = b.board().bodies().get(body).unwrap().clone();
    assert!(b.flip_component(u1, axis));
    let after = b.board().bodies().get(body).unwrap().clone();
    assert_eq!(after.side, Side::Bottom);
    assert_eq!(after.rotation, [10.0, 20.0, 210.0]);
    let t = 1.6;
    let a = 20.0;
    for l in [[1.0, 0.5, 0.0], [0.3, -2.0, 1.2], [-1.5, 0.7, 3.0]] {
        let p = world(&before, t, l);
        let want = [2.0 * a - p[0], p[1], -t - p[2]];
        let got = world(&after, t, l);
        for k in 0..3 {
            assert!(
                (got[k] - want[k]).abs() < 1e-9,
                "local {l:?}: got {got:?}, want {want:?}"
            );
        }
    }
    assert!(b.flip_component(u1, axis));
    let back = b.board().bodies().get(body).unwrap();
    assert_eq!(back.rotation, before.rotation);
    assert_eq!(back.position, before.position);
    assert_eq!(back.side, Side::Top);
}

/// Q-493, measured in the reference tool: with `r` = the angle of the model on a part at 0° on the top side and `c` =
/// the angle of the part, ROTZ is r + c on the top side and r - c on the bottom side, however the part got there.
#[test]
fn a_model_on_the_bottom_side_turns_against_its_part() {
    let measured = [
        // c, top r = 0, bottom r = 0, top r = 30, bottom r = 30
        (0.0, 0.0, 0.0, 30.0, 30.0),
        (90.0, 90.0, 270.0, 120.0, 300.0),
        (180.0, 180.0, 180.0, 210.0, 210.0),
        (270.0, 270.0, 90.0, 300.0, 120.0),
        (37.0, 37.0, 323.0, 67.0, 353.0),
    ];
    for (c, top0, bottom0, top30, bottom30) in measured {
        for (r, top, bottom) in [(0.0, top0, bottom0), (30.0, top30, bottom30)] {
            let mut b = BoardBuilder::new(2, mm(1.6));
            let at = Point::mm(12.0, 15.0);
            let part = b.add_component("C1", "C0603", at, 0.0, Side::Top);
            let model = BodyModel::Step {
                model_id: "m".into(),
            };
            let layer = Layer::Mechanical(1);
            let body = b.add_body(Some(part), layer, Side::Top, model, at, [90.0, 0.0, r], 0);
            let angle = |b: &BoardBuilder| b.board().bodies().get(body).unwrap().rotation;
            b.rotate_component(part, at, c);
            assert_eq!(angle(&b), [90.0, 0.0, top]);
            b.rotate_component(part, at, -c);
            b.flip_component(part, at.x);
            let now = b.board().component(part).unwrap().rotation;
            b.rotate_component(part, at, c - now);
            assert_eq!(b.board().component(part).unwrap().rotation, c);
            assert_eq!(angle(&b), [90.0, 0.0, bottom], "{c} {r}");
        }
    }
}

#[test]
fn props_flag_reads_every_true_spelling() {
    // schematic records write `T`, PcbDoc records `TRUE` (R20261103T1313: upper-case TRUE read as false before)
    let mut p = tr_model::sch::Props::default();
    for (v, want) in [
        ("T", true),
        ("t", true),
        ("TRUE", true),
        ("True", true),
        ("true", true),
        ("1", true),
        ("F", false),
        ("FALSE", false),
        ("0", false),
        ("", false),
        ("TRUEX", false),
    ] {
        p.set("K", v);
        assert_eq!(p.flag("K"), want, "value {v:?}");
    }
    assert!(!p.flag("MISSING"));
}

/// QUEUE Q-099: the pour settings added for the hatch line modes, the third Pour Over state and Obey Rules load from
/// JSON written before them with the old meaning; the helpers map the stored fields to the form's names and back.
#[test]
fn pour_settings_q099_fields_default_and_helpers() {
    use tr_model::{HatchLines, HatchMode, PourFill, PourOver, PourSettings};
    let mut v = serde_json::to_value(PourSettings {
        fill: PourFill::Hatched {
            track_width: 10,
            grid: 40,
            hatch_45: true,
            lines: HatchLines::Both,
        },
        pour_over_same_net: false,
        ..PourSettings::default()
    })
    .unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("clear_same_net_pours").expect("field written");
    o.remove("neck_from_rule").expect("field written");
    o["fill"]["Hatched"]
        .as_object_mut()
        .unwrap()
        .remove("lines")
        .expect("field written");
    let old: PourSettings = serde_json::from_value(v).unwrap();
    assert!(!old.neck_from_rule);
    assert_eq!(old.pour_over(), PourOver::SameNetPolygonsOnly);
    assert_eq!(old.fill.hatch_mode(), Some(HatchMode::Deg45));
    for over in PourOver::ALL {
        let mut s = PourSettings::default();
        s.set_pour_over(over);
        assert_eq!(s.pour_over(), over);
    }
    for mode in HatchMode::ALL {
        let mut f = old.fill;
        f.set_hatch_mode(mode);
        assert_eq!(f.hatch_mode(), Some(mode));
    }
    let mut solid = PourFill::Solid;
    solid.set_hatch_mode(HatchMode::Vertical);
    assert_eq!((solid, solid.hatch_mode()), (PourFill::Solid, None));
}

/// Q-438: the corner cuts RefEDA writes for octagonal pads, in mil, and those of a chamfered pad.
#[test]
fn cut_corners_of_octagonal_and_chamfered_pads() {
    for (x, y, cut) in [
        (80.0, 80.0, 20.0),
        (40.0, 40.0, 10.0),
        (100.0, 60.0, 15.0),
        (60.0, 100.0, 15.0),
        (200.0, 40.0, 10.0),
    ] {
        let (hx, hy) = (x / 2.0, y / 2.0);
        assert_eq!(
            PadShapeKind::Octagon.cut_rect(x, y),
            [
                (-hx, -hy + cut),
                (-hx + cut, -hy),
                (hx - cut, -hy),
                (hx, -hy + cut),
                (hx, hy - cut),
                (hx - cut, hy),
                (-hx + cut, hy),
                (-hx, hy - cut),
            ]
        );
    }
    let top_right = PadShapeKind::Chamfered {
        chamfer_pct: 50,
        corners: 0b0010,
    };
    assert_eq!(
        top_right.cut_rect(4.0, 2.0),
        [
            (-2.0, -1.0),
            (2.0, -1.0),
            (2.0, 0.5),
            (1.5, 1.0),
            (-2.0, 1.0)
        ]
    );
    let sharp = [(-2.0, -1.0), (2.0, -1.0), (2.0, 1.0), (-2.0, 1.0)];
    assert_eq!(PadShapeKind::Rect.cut_rect(4.0, 2.0), sharp);
    assert_eq!(PadShapeKind::Octagon.corner_cut(0.0), None);
}
