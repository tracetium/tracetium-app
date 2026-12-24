//! A pasted pad that was turned or taken to the other side on the way (Q-479, Space and L on a floating paste) is saved
//! with its board and reads back as it was placed. The record of its original goes with it, moved the same way.
use crate::pad_via_mask_records::{
    edit_pad, pad_at, pad_id, read, streams, with_stream, Tmp, PADS, SMD_PAD,
};
use crate::paste_switch::{with_paste, FULL};
use tr_model::units::{mil, norm_deg};
use tr_model::{Board, BoardBuilder, ComponentParts, Expansion, Layer, Pad, PadStack, Point, Side};

/// `p` as a free pad at `at`, turned by `turn` degrees and, first, taken to the other side.
fn moved(p: &Pad, flip: bool, turn: f64, copper: u8, at: Point) -> Pad {
    let mut b = BoardBuilder::new(copper, 0);
    let id = b.add_component("", "", p.position, 0.0, Side::Top);
    let holder = b.board().component(id).unwrap().clone();
    let parts = ComponentParts {
        pads: vec![p.clone()],
        ..ComponentParts::default()
    };
    let id = b.add_component_copy(&holder, &parts);
    if flip {
        b.flip_component(id, p.position.x);
    }
    b.rotate_component(id, p.position, turn);
    let mut p = b.board().component_parts(id).pads.remove(0);
    p.component = None;
    p.position = at;
    p
}

fn pad_named<'a>(b: &'a Board, name: &str) -> &'a Pad {
    b.pads().iter().find(|p| p.name == name).unwrap()
}

#[test]
fn a_turned_or_flipped_copy_of_every_pad_is_saved() {
    let t = Tmp::new("pasted_turns");
    let file = t.sample();
    let board = read(&file);
    let mut b = BoardBuilder::from_board(board.clone());
    let mut added = Vec::new();
    for p in board.pads().iter() {
        for (flip, turn) in [(false, 90.0), (false, 33.0), (true, 0.0), (true, 90.0)] {
            let k = added.len();
            let at = Point::mil(3000.0 + 100.0 * k as f64, 3000.0);
            let mut n = moved(p, flip, turn, board.copper_count(), at);
            n.name = format!("NEW{k}");
            n.net = p.net;
            b.add_pad_like(&n, n.position, &n.name);
            added.push(n);
        }
    }
    assert!(added.len() >= 20);
    let back = read(&t.save(&b.build(), &file).unwrap());
    for n in &added {
        let p = pad_named(&back, &n.name);
        assert_eq!(
            (p.position, p.rotation, &p.stack, p.hole, p.net),
            (n.position, n.rotation, &n.stack, n.hole, n.net),
            "{}",
            n.name
        );
        assert_eq!(p.component, None);
    }
}

#[test]
fn the_settings_of_a_pad_go_to_the_other_side_with_it() {
    let t = Tmp::new("pasted_masks");
    let file = with_paste(&t.sample(), SMD_PAD, (10_000, 2, 3));
    // the tool's own block names the side a second time
    let file = with_stream(&file, PADS, |d| {
        let g = pad_at(d, SMD_PAD);
        d[g + 114..g + 118].copy_from_slice(&0x0100_0001u32.to_le_bytes());
    });
    // a manual solder mask as well: a new record made from the model alone could not hold it
    let b = edit_pad(&file, SMD_PAD, |p| {
        p.solder_mask = Expansion::Manual(mil(3.0))
    });
    let file = t.save(&b, &file).unwrap();
    let board = read(&file);
    let old = board.pad(pad_id(&board, SMD_PAD)).unwrap().clone();
    let copper = board.copper_count();
    let mut n = moved(&old, true, 45.0, copper, Point::mil(3000.0, 3000.0));
    n.name = "NEW".into();
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_pad_like(&n, n.position, &n.name);
    let out = t.save(&b.build(), &file).unwrap();
    let back = read(&out);
    let p = pad_named(&back, "NEW");
    assert_eq!(p.solder_mask, Expansion::Manual(mil(3.0)));
    assert_eq!(p.paste_mask, old.paste_mask);
    assert_eq!(p.rotation, norm_deg(180.0 - old.rotation + 45.0));
    let layer = |p: &Pad| match p.stack {
        PadStack::Smd { layer, .. } => layer,
        _ => panic!("not a surface pad"),
    };
    assert_eq!(layer(&p.clone()), layer(&old).flipped(copper));
    assert_ne!(layer(&p.clone()), Layer::MultiLayer);
    // the new record is the last one: as long as its original's, on the other side in both places that say so
    let d = &streams(&out)[PADS];
    let last = back.pads().iter().count() - 1;
    let (g, from) = (pad_at(d, last), pad_at(d, SMD_PAD));
    let len = u32::from_le_bytes(d[g - 4..g].try_into().unwrap());
    assert_eq!(len as usize, FULL);
    assert_eq!((d[from], d[g]), (1, 32));
    assert_eq!(&d[g + 114..g + 118], &0x0100_FFFFu32.to_le_bytes());
}
