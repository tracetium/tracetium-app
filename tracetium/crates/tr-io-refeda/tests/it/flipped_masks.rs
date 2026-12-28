//! A free pad whose solder mask is closed on one side goes to the other side of the board (Edit › Move › Flip
//! Selection): the closed side goes with it, also where nothing else about the pad changes.
use crate::pad_via_mask_records::{
    pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_model::units::mil;
use tr_model::{BoardBuilder, Expansion, Side};

const VIAS: &str = "/Vias6/Data";

/// Tenting bits of a pad record: top, bottom.
const CLOSED: [(u8, Side); 2] = [(0x20, Side::Top), (0x40, Side::Bottom)];

#[test]
fn a_mask_closed_on_one_side_is_closed_on_the_other_after_a_flip() {
    let t = Tmp::new("flip_closed");
    // turned by 90 or 270 degrees, a pad looks the same from both sides; by 0 it does not
    for angle in [0.0f64, 90.0, 270.0] {
        for (bit, side) in CLOSED {
            let file = with_stream(&t.sample(), PADS, |d| {
                let g = pad_at(d, HOLE_PAD);
                d[g + 1] = (d[g + 1] & !0x60) | bit;
                d[g + 52..g + 60].copy_from_slice(&angle.to_le_bytes());
                d[g + 90..g + 94].copy_from_slice(&(-30_000i32).to_le_bytes());
                d[g + 102] = 2;
            });
            let board = read(&file);
            let id = pad_id(&board, HOLE_PAD);
            let pad = board.pad(id).unwrap();
            assert_eq!((pad.rotation, pad.mask_sides().tented), (angle, Some(side)));
            let mut b = BoardBuilder::from_board(board.clone());
            b.flip_object(id.into(), pad.position.x);
            let flipped = b.build();
            let back = read(&t.save(&flipped, &file).unwrap());
            let now = back.pads().iter().nth(HOLE_PAD).unwrap();
            assert_eq!(
                now.mask_sides().tented,
                Some(side.flip()),
                "{angle} {side:?}"
            );
            assert_eq!(now.rotation, flipped.pad(id).unwrap().rotation);
            // the second flip gives the file back
            let mut b = BoardBuilder::from_board(back);
            b.flip_object(id.into(), pad.position.x);
            let saved = t.save(&flipped, &file).unwrap();
            assert_eq!(
                read(&t.save(&b.build(), &saved).unwrap()).pads(),
                board.pads()
            );
        }
    }
}

/// SolderMaskExpansion rule that closes the mask of the top side only.
fn top_tenting_rule(b: &mut BoardBuilder) {
    let raw =
        "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
        SCOPE2EXPRESSION=All|NAME=TentTop|ENABLED=TRUE|PRIORITY=0|EXPANSION=4mil|\
        ISTENTINGTOP=TRUE|USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGBOTTOM=FALSE";
    let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
    b.add_rule_record(
        Some(13),
        kv.map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    );
    b.refresh_rule_tenting();
}

#[test]
fn a_pad_closed_by_a_one_sided_rule_takes_the_rule_of_its_new_side_after_a_flip() {
    let t = Tmp::new("flip_rule");
    let mut b = BoardBuilder::from_board(read(&t.sample()));
    top_tenting_rule(&mut b);
    let file = t.save(&b.build(), &t.sample()).unwrap();
    let board = read(&file);
    let id = pad_id(&board, SMD_PAD);
    assert!(board.rule_tented_pads().contains(&id));
    // a free pad, the part with its pads; there and back
    let r1 = board.components().iter().next().unwrap().clone();
    let of_r1: Vec<_> = board
        .pads()
        .iter()
        .filter(|p| p.component == Some(r1.id))
        .map(|p| p.id)
        .collect();
    assert!(!of_r1.is_empty() && of_r1.iter().all(|p| board.rule_tented_pads().contains(p)));
    let at = board.pad(id).unwrap().position.x;
    let flip = |b: &mut BoardBuilder, part: bool| {
        if part {
            b.flip_component(r1.id, r1.position.x);
        } else {
            b.flip_object(id.into(), at);
        }
    };
    for part in [false, true] {
        let pads = if part { of_r1.clone() } else { vec![id] };
        let mut b = BoardBuilder::from_board(board.clone());
        flip(&mut b, part);
        let flipped = b.build();
        for p in &pads {
            assert_eq!(
                flipped.pad(*p).unwrap().solder_mask,
                Expansion::FromRules,
                "part {part}"
            );
            assert!(!flipped.rule_tented_pads().contains(p));
        }
        let saved = t.save(&flipped, &file).unwrap();
        let back = read(&saved);
        assert_eq!(back.pads(), flipped.pads(), "part {part}");
        assert!(pads.iter().all(|p| !back.rule_tented_pads().contains(p)));
        // the second flip closes the mask again
        let mut b = BoardBuilder::from_board(back);
        flip(&mut b, part);
        let again = read(&t.save(&b.build(), &saved).unwrap());
        assert_eq!(again.pads(), board.pads(), "part {part}");
        assert!(pads.iter().all(|p| again.rule_tented_pads().contains(p)));
    }
    // a bottom pad that the rule leaves open is closed on the top
    let bot_file = with_stream(&file, PADS, |d| {
        let g = pad_at(d, SMD_PAD);
        d[g] = 32;
        d[g + 114..g + 118].copy_from_slice(&0x0100_FFFFu32.to_le_bytes());
    });
    let board = read(&bot_file);
    assert_eq!(board.pad(id).unwrap().solder_mask, Expansion::FromRules);
    let mut b = BoardBuilder::from_board(board.clone());
    b.flip_object(id.into(), board.pad(id).unwrap().position.x);
    let flipped = b.build();
    assert_eq!(flipped.pad(id).unwrap().solder_mask, Expansion::None);
    let back = read(&t.save(&flipped, &bot_file).unwrap());
    assert_eq!(back.pads(), flipped.pads());
    assert!(back.rule_tented_pads().contains(&id));
}

#[test]
fn a_blind_via_flipped_and_given_another_mask_saves() {
    let t = Tmp::new("flip_via_mask");
    // via 0: on the top copper only, own mask 3 mil, closed on the top
    let file = with_stream(&t.sample(), VIAS, |d| {
        d[6] = (d[6] & !0x60) | 0x20;
        d[5 + 66] = 2;
        d[5 + 54..5 + 58].copy_from_slice(&30_000i32.to_le_bytes());
        d[5 + 29] = 1;
        d[5 + 30] = 1;
    });
    let board = read(&file);
    let v = board.vias().iter().next().unwrap().clone();
    assert_eq!(
        (v.from, v.to, v.tented_top, v.tented_bottom),
        (0, 0, true, false)
    );
    for mask in [
        Expansion::FromRules,
        Expansion::None,
        Expansion::Manual(mil(1.0)),
    ] {
        for tented in [(false, false), (true, true), (true, false)] {
            if mask == Expansion::FromRules && tented != (false, false) {
                continue; // the rules give it its tenting (no tenting rule in the sample)
            }
            let mut b = BoardBuilder::from_board(board.clone());
            b.flip_object(v.id.into(), v.position.x);
            let x = b.via_mut(v.id).unwrap();
            x.solder_mask = mask;
            (x.tented_top, x.tented_bottom) = tented;
            let edited = b.build();
            let saved = t
                .save(&edited, &file)
                .unwrap_or_else(|e| panic!("{mask:?} {tented:?}: {e}"));
            let back = read(&saved);
            let now = back.via(v.id).unwrap();
            assert_eq!(
                (now.from, now.to, now.position),
                (1, 1, v.position),
                "{mask:?} {tented:?}"
            );
            assert_eq!(now.solder_mask, mask, "{tented:?}");
            if mask != Expansion::FromRules {
                assert_eq!((now.tented_top, now.tented_bottom), tented, "{mask:?}");
            }
            assert_eq!(streams(&t.save(&back, &saved).unwrap()), streams(&saved));
        }
    }
}
