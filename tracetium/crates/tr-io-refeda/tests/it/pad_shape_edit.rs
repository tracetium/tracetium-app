//! Changed size, shape, hole, layer and rotation of a free pad in the file, field by field. The expected bytes are
//! written down here on their own: those of a rounded rectangle as the reference tool's footprint wizard writes them,
//! those of the other shapes in a per-layer block, the layer codes and the paste switch as measured in files the tool
//! saved.
use crate::pad_via_mask_records::{
    edit_pad, i32_at, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use crate::paste_switch::{with_paste, FULL};
use tr_io_refeda::pcblib::{new_pcblib_bytes, read_pcblib_bytes, write_pcblib_footprint};
use tr_model::units::{mil, Point};
use tr_model::{
    Board, BoardBuilder, Expansion, Hole, HoleKind, Layer, Pad, PadShape, PadShapeKind, PadStack,
};

const ROUNDED: PadShapeKind = PadShapeKind::RoundedRect { radius_pct: 40 };

fn shape(kind: PadShapeKind, x: f64, y: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mil(x),
        size_y: mil(y),
        offset: Point::ORIGIN,
    }
}

fn set_shape(p: &mut Pad, s: &PadShape) {
    match &mut p.stack {
        PadStack::Smd { shape, .. } => *shape = s.clone(),
        PadStack::Through {
            top, mid, bottom, ..
        } => [top, mid, bottom].into_iter().for_each(|x| *x = s.clone()),
    }
}

fn through(p: &mut Pad, hole: f64) {
    let PadStack::Smd { shape, .. } = &p.stack else {
        panic!("a surface pad")
    };
    p.stack = PadStack::Through {
        top: shape.clone(),
        mid: shape.clone(),
        bottom: shape.clone(),
        per_layer: Default::default(),
        remove_unused_inner: false,
    };
    p.hole = Some(Hole::round(mil(hole), true));
    p.paste_mask = Expansion::FromRules;
}

fn surface(p: &mut Pad, layer: u8) {
    let PadStack::Through { top, .. } = &p.stack else {
        panic!("a pad with a hole")
    };
    p.stack = PadStack::Smd {
        layer: Layer::Copper(layer),
        shape: top.clone(),
    };
    p.hole = None;
    p.paste_mask = Expansion::FromRules;
}

/// Geometry and per-layer block of pad `k`.
fn blocks(file: &[u8], k: usize) -> (Vec<u8>, Vec<u8>) {
    let d = &streams(file)[PADS];
    let g = pad_at(d, k);
    let n = usize::try_from(i32_at(d, g - 4)).unwrap();
    let m = usize::try_from(i32_at(d, g + n)).unwrap();
    (d[g..g + n].to_vec(), d[g + n + 4..g + n + 4 + m].to_vec())
}

fn pad(b: &Board, k: usize) -> Pad {
    b.pad(pad_id(b, k)).unwrap().clone()
}

/// The per-layer block of a pad with one shape: `code` 1 to 3, `radius` of a rounded rectangle.
fn expected_block(code: u8, radius: Option<u8>, (x, y): (i32, i32)) -> Vec<u8> {
    let mut b = Vec::new();
    (0..29).for_each(|_| b.extend(x.to_le_bytes()));
    (0..29).for_each(|_| b.extend(y.to_le_bytes()));
    b.extend([code; 29]);
    b.extend([0; 270]);
    b.push(u8::from(radius.is_some()));
    b.extend([if radius.is_some() { 9 } else { 1 }; 32]);
    b.extend([radius.unwrap_or(0); 32]);
    b.extend([0; 32]);
    b.extend([1, 0, 0, 0, 15, 0, 0, 0, 4, 0, 0x80, 1]);
    b.push(if radius.is_some() { 9 } else { code });
    b.extend(x.to_le_bytes());
    b.extend(y.to_le_bytes());
    b.extend([radius.unwrap_or(50), 0]);
    b
}

#[test]
fn a_new_size_and_shape_reach_every_place_of_the_record() {
    let t = Tmp::new("pad-shape");
    let sample = t.sample();
    let kinds = [
        (PadShapeKind::Round, 1, None),
        (PadShapeKind::Rect, 2, None),
        (PadShapeKind::Octagon, 3, None),
        (ROUNDED, 1, Some(40)),
    ];
    for k in [HOLE_PAD, SMD_PAD] {
        // the second round starts from a record with a per-layer block
        let with_block = {
            let b = edit_pad(&sample, k, |p| set_shape(p, &shape(ROUNDED, 70.0, 50.0)));
            t.save(&b, &sample).unwrap()
        };
        for file in [&sample, &with_block] {
            let had_block = !blocks(file, k).1.is_empty();
            for (kind, code, radius) in kinds {
                let new = shape(kind, 87.5, 44.25);
                let b = edit_pad(file, k, |p| set_shape(p, &new));
                let out = t.save(&b, file).unwrap();
                assert_eq!(pad(&read(&out), k), pad(&b, k), "{kind:?}");
                let (g, per) = blocks(&out, k);
                let size = (875_000, 442_500);
                for at in [21, 29, 37] {
                    assert_eq!((i32_at(&g, at), i32_at(&g, at + 4)), size);
                }
                assert_eq!(g[49..52], [code; 3]);
                if had_block || radius.is_some() {
                    assert_eq!(per, expected_block(code, radius, size), "{kind:?}");
                    assert_eq!(g.len(), FULL);
                } else {
                    assert_eq!((per.len(), g.len()), (0, 103));
                }
                // everything else of the file stays
                let (a, z) = (streams(file), streams(&out));
                assert!(a.iter().all(|(n, d)| n == PADS || *d == z[n]));
                for other in (0..read(file).pads().iter().count()).filter(|o| *o != k) {
                    assert_eq!(blocks(file, other), blocks(&out, other));
                }
            }
        }
    }
}

#[test]
fn a_new_hole_and_its_plating_change_two_fields_only() {
    let t = Tmp::new("pad-hole");
    let file = t.sample();
    let b = edit_pad(&file, HOLE_PAD, |p| {
        let h = p.hole.as_mut().unwrap();
        (h.diameter, h.plated) = (mil(41.5), false);
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(pad(&read(&out), HOLE_PAD), pad(&b, HOLE_PAD));
    let (was, now) = (blocks(&file, HOLE_PAD).0, blocks(&out, HOLE_PAD).0);
    assert_eq!((i32_at(&now, 45), now[60]), (415_000, 0));
    let changed = |i: &usize| was[*i] != now[*i];
    assert!((0..was.len())
        .filter(changed)
        .all(|i| (45..49).contains(&i) || i == 60));
}

#[test]
fn a_slot_keeps_its_length_and_goes_with_the_hole() {
    let t = Tmp::new("pad-slot");
    let sample = t.sample();
    let b = edit_pad(&sample, HOLE_PAD, |p| {
        set_shape(p, &shape(ROUNDED, 120.0, 80.0))
    });
    let file = t.save(&b, &sample).unwrap();
    // hole type 2 = slot of 60 mil at 90 degrees
    let file = with_stream(&file, PADS, |d| {
        let g = pad_at(d, HOLE_PAD);
        let per = g + FULL + 4;
        d[per + 262] = 2;
        d[per + 263..per + 267].copy_from_slice(&600_000i32.to_le_bytes());
        d[per + 267..per + 275].copy_from_slice(&90f64.to_le_bytes());
    });
    let slot = HoleKind::Slot {
        length: mil(60.0),
        rotation: 90.0,
    };
    assert_eq!(pad(&read(&file), HOLE_PAD).hole.unwrap().kind, slot);
    let wider = |d: f64| {
        let b = edit_pad(&file, HOLE_PAD, |p| {
            p.hole.as_mut().unwrap().diameter = mil(d);
            set_shape(p, &shape(PadShapeKind::Rect, 130.0, 90.0));
        });
        t.save(&b, &file)
    };
    let hole = pad(&read(&wider(35.0).unwrap()), HOLE_PAD).hole.unwrap();
    assert_eq!((hole.kind, hole.diameter), (slot, mil(35.0)));
    assert!(wider(61.0).unwrap_err().contains("slot"));
    let b = edit_pad(&file, HOLE_PAD, |p| surface(p, 0));
    let out = t.save(&b, &file).unwrap();
    assert_eq!(pad(&read(&out), HOLE_PAD), pad(&b, HOLE_PAD));
    let (g, per) = blocks(&out, HOLE_PAD);
    assert_eq!((g[0], i32_at(&g, 45)), (1, 0));
    assert_eq!(per[262..275], [0; 13]);
}

fn slot(length: f64, rotation: f64) -> HoleKind {
    HoleKind::Slot {
        length: mil(length),
        rotation,
    }
}

/// Type, slot length and angle at 262 to 275 of the per-layer block, from a pad without that block, and round again.
#[test]
fn a_hole_becomes_a_slot_and_round_again() {
    let t = Tmp::new("pad-hole-kind");
    let sample = t.sample();
    let mut file = sample.clone();
    for (kind, code, length, angle) in [
        (slot(60.0, 45.0), 2u8, 600_000i32, 45f64),
        (slot(55.5, 0.0), 2, 555_000, 0.0),
        (HoleKind::Round, 0, 0, 0.0),
    ] {
        let was = blocks(&file, HOLE_PAD);
        let b = edit_pad(&file, HOLE_PAD, |p| p.hole.as_mut().unwrap().kind = kind);
        file = t.save(&b, &file).unwrap();
        assert_eq!(pad(&read(&file), HOLE_PAD), pad(&b, HOLE_PAD), "{kind:?}");
        let (g, per) = blocks(&file, HOLE_PAD);
        assert_eq!((g.len(), per.len()), (FULL, 651));
        let mut want = vec![code];
        want.extend(length.to_le_bytes());
        want.extend(angle.to_le_bytes());
        assert_eq!(per[262..275], want);
        // the rest of the record says what it said before
        assert_eq!(g[..86], was.0[..86]);
        if !was.1.is_empty() {
            assert_eq!((&g, &per[..262]), (&was.0, &was.1[..262]));
            assert_eq!(per[275..], was.1[275..]);
        }
    }
    // a pad that was round all along gets no block
    let b = edit_pad(&sample, HOLE_PAD, |p| {
        p.hole.as_mut().unwrap().diameter = mil(20.0)
    });
    let out = t.save(&b, &sample).unwrap();
    assert!(blocks(&out, HOLE_PAD).1.is_empty());
}

/// A square hole of the file, turned by an angle the model does not show, keeps both when its size changes, and can
/// become a slot.
#[test]
fn a_square_hole_of_the_file_changes_its_size() {
    let t = Tmp::new("pad-square");
    let sample = t.sample();
    let b = edit_pad(&sample, HOLE_PAD, |p| {
        p.hole.as_mut().unwrap().kind = slot(60.0, 0.0)
    });
    let file = with_stream(&t.save(&b, &sample).unwrap(), PADS, |d| {
        let per = pad_at(d, HOLE_PAD) + FULL + 4;
        d[per + 262] = 1;
        d[per + 263..per + 267].fill(0);
        d[per + 267..per + 275].copy_from_slice(&30f64.to_le_bytes());
    });
    assert_eq!(
        pad(&read(&file), HOLE_PAD).hole.unwrap().kind,
        HoleKind::Square
    );
    let b = edit_pad(&file, HOLE_PAD, |p| {
        let h = p.hole.as_mut().unwrap();
        (h.diameter, h.plated) = (mil(33.0), !h.plated);
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(pad(&read(&out), HOLE_PAD), pad(&b, HOLE_PAD));
    assert_eq!(blocks(&out, HOLE_PAD).1, blocks(&file, HOLE_PAD).1);
    let b = edit_pad(&file, HOLE_PAD, |p| {
        p.hole.as_mut().unwrap().kind = slot(70.0, 90.0)
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(pad(&read(&out), HOLE_PAD), pad(&b, HOLE_PAD));
}

#[test]
fn a_slot_shorter_than_wide_and_a_square_hole_are_refused() {
    let t = Tmp::new("pad-slot-short");
    let file = t.sample();
    let b = edit_pad(&file, HOLE_PAD, |p| {
        let h = p.hole.as_mut().unwrap();
        (h.diameter, h.kind) = (mil(30.0), slot(29.0, 0.0));
    });
    assert!(t.save(&b, &file).unwrap_err().contains("slot"));
    let b = edit_pad(&file, HOLE_PAD, |p| {
        p.hole.as_mut().unwrap().kind = HoleKind::Square;
    });
    assert!(t.save(&b, &file).unwrap_err().contains("square hole"));
}

#[test]
fn new_pads_with_a_slot_or_turned_are_saved() {
    let t = Tmp::new("pad-new-kinds");
    let file = t.sample();
    let mut b = BoardBuilder::from_board(read(&file));
    let first = b.board().pads().iter().count();
    for (k, (kind, deg)) in [
        (slot(70.0, 90.0), 0.0),
        (slot(60.0, 45.0), 30.0),
        (slot(70.0, 0.0), 12.5),
        (HoleKind::Round, 90.0),
    ]
    .into_iter()
    .enumerate()
    {
        let at = Point::new(mil(200.0 * k as f64), mil(1500.0));
        let hole = Hole {
            kind,
            ..Hole::round(mil(30.0), k != 1)
        };
        let s = shape(ROUNDED, 100.0, 90.0);
        let id = b.add_th_pad(None, &format!("H{k}"), at, s, hole, None);
        b.pad_mut(id).unwrap().rotation = deg;
    }
    let id = b.add_smd_pad(
        None,
        "T",
        Point::new(0, mil(1700.0)),
        Layer::Copper(0),
        shape(PadShapeKind::Rect, 50.0, 20.0),
        None,
    );
    b.pad_mut(id).unwrap().rotation = 33.0;
    let b = b.build();
    let out = read(&t.save(&b, &file).unwrap());
    for k in first..first + 5 {
        let (x, y) = (pad(&out, k), pad(&b, k));
        assert_eq!(
            (&x.name, &x.stack, x.hole, x.rotation),
            (&y.name, &y.stack, y.hole, y.rotation)
        );
    }
}

/// Layer byte, layer code @114 and paste switch @185 for each layer, in the tool's own block of 202 bytes and in one of
/// 103 bytes, which has neither.
#[test]
fn a_pad_goes_to_another_layer_with_its_codes() {
    let t = Tmp::new("pad-layer");
    let sample = t.sample();
    let code = |file: Vec<u8>, k: usize, layer: [u8; 4]| {
        with_stream(&file, PADS, |d| {
            let g = pad_at(d, k);
            d[g + 114..g + 118].copy_from_slice(&layer);
        })
    };
    const TOP: [u8; 4] = [1, 0, 0, 1];
    const BOTTOM: [u8; 4] = [0xff, 0xff, 0, 1];
    const MULTI: [u8; 4] = [0x0f, 0, 3, 1];
    let long_smd = code(with_paste(&sample, SMD_PAD, (0, 1, 3)), SMD_PAD, TOP);
    let long_hole = code(with_paste(&sample, HOLE_PAD, (0, 1, 1)), HOLE_PAD, MULTI);
    let copper = read(&sample).copper_count();
    type Go = fn(&mut Pad, u8);
    let to_bottom: Go = |p, n| {
        if let PadStack::Smd { layer, .. } = &mut p.stack {
            *layer = Layer::Copper(n - 1);
        }
    };
    let to_hole: Go = |p, _| through(p, 20.0);
    let hole_to_top: Go = |p, _| surface(p, 0);
    let hole_to_bottom: Go = |p, n| surface(p, n - 1);
    for (k, short, long, go, byte, want, switch) in [
        (SMD_PAD, &sample, &long_smd, to_bottom, 32u8, BOTTOM, 3u8),
        (SMD_PAD, &sample, &long_smd, to_hole, 74, MULTI, 1),
        (HOLE_PAD, &sample, &long_hole, hole_to_top, 1, TOP, 3),
        (HOLE_PAD, &sample, &long_hole, hole_to_bottom, 32, BOTTOM, 3),
    ] {
        for file in [short, long] {
            let b = edit_pad(file, k, |p| go(p, copper));
            let out = t.save(&b, file).unwrap();
            assert_eq!(pad(&read(&out), k), pad(&b, k), "layer {byte}");
            let g = blocks(&out, k).0;
            assert_eq!(g.len(), blocks(file, k).0.len());
            assert_eq!((g[0], i32_at(&g, 45) > 0), (byte, byte == 74));
            if k == HOLE_PAD || byte == 74 {
                assert_eq!(g[60], 1, "plated, as every surface pad the tool saved");
            }
            if g.len() == FULL {
                assert_eq!((&g[114..118], g[185]), (&want[..], switch));
            }
            // saved again without a change it stays the same
            let again = t.save(&read(&out), &out).unwrap();
            assert_eq!(streams(&again)[PADS], streams(&out)[PADS]);
        }
    }
}

#[test]
fn a_manual_or_closed_solder_mask_goes_with_the_pad_to_its_new_layer() {
    let t = Tmp::new("pad-layer-mask");
    let sample = t.sample();
    let bottom = read(&sample).copper_count() - 1;
    for mask in [Expansion::None, Expansion::Manual(mil(3.0))] {
        for k in [HOLE_PAD, SMD_PAD] {
            let b = edit_pad(&sample, k, |p| p.solder_mask = mask);
            let mut file = t.save(&b, &sample).unwrap();
            if mask == Expansion::None {
                // closed by the tenting bits instead of the value
                file = with_stream(&file, PADS, |d| {
                    let g = pad_at(d, k);
                    d[g + 1] |= if k == HOLE_PAD { 0x60 } else { 0x20 };
                    d[g + 90..g + 94].copy_from_slice(&40_000i32.to_le_bytes());
                });
                assert_eq!(pad(&read(&file), k).solder_mask, mask);
            }
            let b = edit_pad(&file, k, |p| match p.stack {
                PadStack::Smd { .. } => through(p, 20.0),
                PadStack::Through { .. } => surface(p, bottom),
            });
            let out = t.save(&b, &file).unwrap();
            assert_eq!(pad(&read(&out), k), pad(&b, k), "{mask:?}");
        }
    }
}

/// A pad whose mask follows the rules goes to a layer where the rule closes the opening, and back.
#[test]
fn a_pad_moved_under_a_tenting_rule_and_back_is_saved() {
    let t = Tmp::new("pad-tented");
    let mut b = BoardBuilder::from_board(read(&t.sample()));
    let raw =
        "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
        SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP=FALSE|\
        USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGBOTTOM=TRUE";
    let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
    let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
    b.add_rule_record(Some(13), kv);
    b.refresh_rule_tenting();
    let mut file = t.save(&b.build(), &t.sample()).unwrap();
    let bottom = read(&file).copper_count() - 1;
    let mask = |b: &Board| pad(b, SMD_PAD).solder_mask;
    assert_eq!(mask(&read(&file)), Expansion::FromRules);
    for (layer, want) in [
        (Some(bottom), Expansion::None),
        (Some(0), Expansion::FromRules),
        (Some(bottom), Expansion::None),
        (None, Expansion::FromRules), // a pad with a hole is closed only when both sides are
        (Some(bottom), Expansion::None),
    ] {
        let mut b = BoardBuilder::from_board(read(&file));
        let id = pad_id(b.board(), SMD_PAD);
        let p = b.pad_mut(id).unwrap();
        match (layer, &mut p.stack) {
            (Some(l), PadStack::Smd { layer, .. }) => *layer = Layer::Copper(l),
            (Some(l), _) => surface(p, l),
            (None, _) => through(p, 20.0),
        }
        b.retent_by_rule(id);
        let b = b.build();
        assert_eq!(mask(&b), want, "{layer:?}");
        file = t.save(&b, &file).unwrap();
        assert_eq!(pad(&read(&file), SMD_PAD), pad(&b, SMD_PAD));
        let (g, _) = blocks(&file, SMD_PAD);
        assert_ne!(
            g[102], 2,
            "the rule's setting is not written as the pad's own"
        );
    }
    // new pads there, also beside one that is closed by hand: the rule's setting stays the rule's
    let own = edit_pad(&file, SMD_PAD, |p| p.solder_mask = Expansion::Manual(0));
    let own = t.save(&own, &file).unwrap();
    let closed = edit_pad(&own, SMD_PAD, |p| p.solder_mask = Expansion::None);
    let closed = t.save(&closed, &own).unwrap();
    assert_eq!(blocks(&closed, SMD_PAD).0[102], 2);
    for file in [&file, &closed] {
        let mut b = BoardBuilder::from_board(read(file));
        let PadStack::Smd { shape: like, .. } = pad(b.board(), SMD_PAD).stack else {
            panic!("a surface pad")
        };
        let layer = Layer::Copper(bottom);
        for (n, s) in [(1.0, like), (2.0, shape(PadShapeKind::Octagon, 33.0, 22.0))] {
            let at = Point::new(mil(300.0 * n), mil(200.0));
            let id = b.add_smd_pad(None, "N", at, layer, s, None);
            b.retent_by_rule(id);
        }
        let b = b.build();
        let out = t.save(&b, file).unwrap();
        let count = b.pads().iter().count();
        for k in [count - 2, count - 1] {
            assert_eq!(pad(&read(&out), k).solder_mask, Expansion::None);
            assert_ne!(blocks(&out, k).0[102], 2);
        }
    }
}

/// The pad of the file is closed by the rule; new pads closed by hand must not become pads that follow the rule. Same
/// and another size, with and without a pad closed by hand to copy, surface and with a hole; then the rule goes.
#[test]
fn a_new_pad_closed_by_hand_stays_closed_without_the_rule() {
    let t = Tmp::new("pad-closed");
    let mut b = BoardBuilder::from_board(read(&t.sample()));
    let raw =
        "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
        SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP=TRUE";
    let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
    let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
    b.add_rule_record(Some(13), kv);
    b.refresh_rule_tenting();
    let ruled = t.save(&b.build(), &t.sample()).unwrap();
    assert!((read(&ruled).pads().iter()).all(|p| read(&ruled).rule_tented_pads().contains(&p.id)));
    for k in [SMD_PAD, HOLE_PAD] {
        // the pad itself, closed by hand
        let open = edit_pad(&ruled, k, |p| p.solder_mask = Expansion::Manual(0));
        let open = t.save(&open, &ruled).unwrap();
        let by_hand = edit_pad(&open, k, |p| p.solder_mask = Expansion::None);
        let by_hand = t.save(&by_hand, &open).unwrap();
        for file in [&ruled, &by_hand] {
            let mut b = BoardBuilder::from_board(read(file));
            let like = pad(b.board(), k);
            let first = b.board().pads().iter().count();
            for (n, kind) in [None, Some(PadShapeKind::Octagon), Some(ROUNDED)]
                .iter()
                .enumerate()
            {
                let mut p = like.clone();
                if let Some(kind) = kind {
                    set_shape(&mut p, &shape(*kind, 63.0, 52.0));
                }
                p.solder_mask = Expansion::None;
                let at = Point::new(mil(300.0 * (n + 1) as f64), mil(200.0));
                b.add_pad_like(&p, at, "N");
            }
            // and one that follows the rule, next to them
            let id = b.add_pad_like(&like, Point::new(mil(1300.0), mil(200.0)), "R");
            b.pad_mut(id).unwrap().solder_mask = Expansion::FromRules;
            b.retent_by_rule(id);
            let out = t.save(&b.build(), file).unwrap();
            let modes: Vec<_> = (first..first + 4).map(|k| blocks(&out, k).0[102]).collect();
            assert_eq!(modes[..3], [2, 2, 2], "pad {k}");
            assert_ne!(modes[3], 2, "pad {k}");
            // without the rule only the last one opens
            let mut b = BoardBuilder::from_board(read(&out));
            assert!(b.remove_rule(
                b.board()
                    .rules()
                    .iter()
                    .find(|r| r.name == "Tent")
                    .unwrap()
                    .id
            ));
            b.refresh_rule_tenting();
            let back = read(&t.save(&b.build(), &out).unwrap());
            let masks: Vec<_> = (first..first + 4)
                .map(|k| pad(&back, k).solder_mask)
                .collect();
            assert_eq!(masks[..3], [Expansion::None; 3], "pad {k}");
            assert_eq!(masks[3], Expansion::FromRules, "pad {k}");
        }
    }
}

#[test]
fn several_changes_at_once_are_all_saved() {
    let t = Tmp::new("pad-many");
    let file = t.sample();
    let b = edit_pad(&file, HOLE_PAD, |p| {
        surface(p, 0);
        set_shape(p, &shape(ROUNDED, 33.0, 21.0));
        p.name = "A7".into();
        p.net = None;
        p.position = p.position + Point::new(mil(50.0), mil(-25.0));
        p.rotation = 90.0;
        p.solder_mask = Expansion::Manual(mil(2.0));
        p.paste_mask = Expansion::Manual(mil(-1.0));
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(pad(&read(&out), HOLE_PAD), pad(&b, HOLE_PAD));
}

/// The editor shows the top, one inner and the bottom shape: a difference on another inner layer is not written over.
#[test]
fn a_pad_with_other_shapes_inside_is_refused_not_flattened() {
    let t = Tmp::new("pad-stack");
    let sample = t.sample();
    let b = edit_pad(&sample, HOLE_PAD, |p| {
        set_shape(p, &shape(ROUNDED, 70.0, 50.0))
    });
    let plain = t.save(&b, &sample).unwrap();
    let full_stack = |inner: i32| {
        with_stream(&plain, PADS, |d| {
            let g = pad_at(d, HOLE_PAD);
            d[g + 62] = 2;
            let third = g + FULL + 4 + 4 * 3;
            d[third..third + 4].copy_from_slice(&inner.to_le_bytes());
        })
    };
    let resize = |file: &[u8]| {
        let b = edit_pad(file, HOLE_PAD, |p| {
            set_shape(p, &shape(ROUNDED, 90.0, 50.0))
        });
        t.save(&b, file)
    };
    assert!(resize(&full_stack(700_000)).is_ok());
    let e = resize(&full_stack(500_000)).unwrap_err();
    assert!(e.contains("inner layers"), "{e}");
    // a table or an entry that agrees with itself but not with the shape shown: per-layer block offset, bytes, value
    for (at, n, v) in [
        (232, 29, 2),  // the inner shapes
        (640, 1, 1),   // shape,
        (641, 1, 7),   // size and
        (649, 1, 60),  // radius of the entry
        (564, 32, 60), // the radii: shown, but the entry has another one
    ] {
        let file = with_stream(&full_stack(700_000), PADS, |d| {
            let per = pad_at(d, HOLE_PAD) + FULL + 4;
            assert!(d[per + at..per + at + n].iter().all(|b| *b != v));
            d[per + at..per + at + n].fill(v);
        });
        let e = resize(&file).unwrap_err();
        assert!(e.contains("inner layers"), "{at}: {e}");
    }
    // its hole can be changed
    let file = full_stack(500_000);
    let b = edit_pad(&file, HOLE_PAD, |p| {
        p.hole.as_mut().unwrap().diameter = mil(22.0)
    });
    assert!(t.save(&b, &file).is_ok());
}

#[test]
fn a_block_cut_short_is_refused_not_a_panic() {
    let t = Tmp::new("pad-short");
    let sample = t.sample();
    let b = edit_pad(&sample, SMD_PAD, |p| {
        set_shape(p, &shape(ROUNDED, 70.0, 50.0))
    });
    let file = t.save(&b, &sample).unwrap();
    for len in [1usize, 100, 262, 300, 531, 595, 596, 627, 632, 640, 650] {
        let cut = with_stream(&file, PADS, |d| {
            let per = pad_at(d, SMD_PAD) + FULL + 4;
            d.drain(per + len..per + 651);
            d[per - 4..per].copy_from_slice(&(len as u32).to_le_bytes());
        });
        let b = edit_pad(&cut, SMD_PAD, |p| {
            set_shape(p, &shape(PadShapeKind::Rect, 80.0, 40.0))
        });
        // whatever cannot be written whole is refused; what is written reads back (checked by the save)
        let saved = t.save(&b, &cut);
        assert_eq!(
            saved.is_ok(),
            (596..636).contains(&len),
            "{len}: {:?}",
            saved.err()
        );
    }
    let count = with_stream(&file, PADS, |d| {
        let per = pad_at(d, SMD_PAD) + FULL + 4;
        d[per + 628..per + 632].fill(0xff);
    });
    let b = edit_pad(&count, SMD_PAD, |p| {
        set_shape(p, &shape(PadShapeKind::Rect, 80.0, 40.0))
    });
    assert!(t.save(&b, &count).is_err());
}

#[test]
fn a_size_the_file_cannot_hold_is_refused() {
    let t = Tmp::new("pad-range");
    let file = t.sample();
    for (x, y) in [(0.0, 40.0), (40.0, -1.0), (300_000.0, 40.0)] {
        let b = edit_pad(&file, SMD_PAD, |p| {
            set_shape(p, &shape(PadShapeKind::Rect, x, y))
        });
        assert!(t.save(&b, &file).is_err(), "{x} {y}");
    }
}

/// A turned pad edited in Properties and then copied: the file has no pad like the copy.
#[test]
fn a_copy_of_a_changed_turned_pad_is_saved() {
    let t = Tmp::new("pad-copy");
    let sample = t.sample();
    let b = edit_pad(&sample, SMD_PAD, |p| p.rotation = 90.0);
    let file = t.save(&b, &sample).unwrap();
    let b = edit_pad(&file, SMD_PAD, |p| {
        set_shape(p, &shape(ROUNDED, 66.0, 22.0))
    });
    let like = pad(&b, SMD_PAD);
    let mut b = BoardBuilder::from_board(b);
    b.add_pad_like(&like, like.position + Point::new(mil(100.0), 0), "77");
    let out = read(&t.save(&b.build(), &file).unwrap());
    let new = out.pads().iter().find(|p| p.name == "77").unwrap();
    assert_eq!((&new.stack, new.rotation), (&like.stack, 90.0));
}

#[test]
fn a_new_rounded_surface_pad_is_saved_on_a_board_without_one() {
    let t = Tmp::new("pad-new");
    let file = t.sample();
    let mut b = BoardBuilder::from_board(read(&file));
    for (n, layer) in [(1.0, 0), (2.0, b.board().copper_count() - 1)] {
        let at = Point::new(mil(300.0 * n), mil(200.0));
        let s = shape(ROUNDED, 61.0, 23.0);
        b.add_smd_pad(None, &format!("S{n}"), at, Layer::Copper(layer), s, None);
    }
    let b = b.build();
    let out = t.save(&b, &file).unwrap();
    let count = b.pads().iter().count();
    let mut ids = Vec::new();
    for (k, byte) in [(count - 2, 1), (count - 1, 32)] {
        assert_eq!(pad(&read(&out), k).stack, pad(&b, k).stack);
        let (g, per) = blocks(&out, k);
        assert_eq!((g[0], g.len(), g[185]), (byte, FULL, 3));
        assert_eq!(per, expected_block(1, Some(40), (610_000, 230_000)));
        ids.push(g[126..142].to_vec());
    }
    assert_ne!(ids[0], ids[1], "each pad has an id of its own");
}

/// The way a footprint is drawn: a first pad with a hole in an empty footprint, saved, then made a surface pad.
#[test]
fn a_pad_of_a_library_footprint_is_changed_and_saved() {
    let dir = std::env::temp_dir().join(format!("tr_pad_lib_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("L.PcbLib");
    let mut lib = new_pcblib_bytes("P").unwrap();
    let mut save = |f: &dyn Fn(&mut BoardBuilder)| {
        let fp = read_pcblib_bytes(&lib).unwrap().remove(0);
        let mut b = BoardBuilder::from_board(fp.board.clone());
        f(&mut b);
        let b = b.build();
        write_pcblib_footprint(&lib, &fp, &b, &path).unwrap();
        lib = std::fs::read(&path).unwrap();
        let back = read_pcblib_bytes(&lib).unwrap().remove(0).board;
        let all = |b: &Board| -> Vec<Pad> { b.pads().iter().cloned().collect() };
        assert_eq!(all(&back), all(&b));
    };
    save(&|b| {
        let hole = Hole::round(mil(30.0), true);
        b.add_th_pad(
            None,
            "1",
            Point::ORIGIN,
            PadShape::round(mil(60.0)),
            hole,
            None,
        );
    });
    save(&|b| {
        let id = pad_id(b.board(), 0);
        let p = b.pad_mut(id).unwrap();
        surface(p, 0);
        set_shape(p, &shape(ROUNDED, 35.0, 28.0));
    });
    save(&|b| {
        let like = pad(b.board(), 0);
        b.add_pad_like(&like, Point::new(mil(70.0), 0), "2");
    });
    save(&|b| {
        for k in 0..2 {
            let id = pad_id(b.board(), k);
            set_shape(
                b.pad_mut(id).unwrap(),
                &shape(PadShapeKind::Rect, 40.0, 30.0),
            );
        }
    });
    save(&|b| {
        let hole = Hole {
            kind: slot(50.0, 0.0),
            ..Hole::round(mil(20.0), false)
        };
        let s = shape(PadShapeKind::Rect, 80.0, 40.0);
        let at = Point::new(0, mil(200.0));
        let id = b.add_th_pad(None, "3", at, s, hole, None);
        b.pad_mut(id).unwrap().rotation = 45.0;
    });
    save(&|b| {
        let id = pad_id(b.board(), 2);
        b.pad_mut(id).unwrap().hole.as_mut().unwrap().kind = slot(45.0, 90.0);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
