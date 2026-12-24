//! A component goes from a board whose file keeps connection lines, `Connections6` (Q-438). The reference tool shows
//! the lines of the file and computes none on opening, so lines to the removed pads would end in an empty place and
//! missing ones would hide an open connection. Such a file used to refuse the removal.
use crate::pad_via_mask_records::{i32_at, pad_id, read, streams, Tmp};
use tr_model::units::to_refeda;
use tr_model::BoardBuilder;

const DATA: &str = "/Connections6/Data";
const HEADER: &str = "/Connections6/Header";
/// Net, both points in mil.
type Line = (u16, [i32; 2], [i32; 2]);

const TOP: (u8, [u8; 4]) = (1, [1, 0, 0, 1]);
const BOTTOM: (u8, [u8; 4]) = (32, [0xff, 0xff, 0, 1]);

/// As the reference tool writes it. Points with an odd x are on the bottom layer.
fn record((net, a, b): Line) -> Vec<u8> {
    let layer = |p: [i32; 2]| if p[0] % 2 == 0 { TOP } else { BOTTOM };
    let mut r = vec![43, 0, 0, 0, 75, 12, 0];
    r.extend(net.to_le_bytes());
    r.extend([0xff; 8]);
    for v in [a[0], a[1], b[0], b[1]] {
        r.extend((v * 10_000).to_le_bytes());
    }
    r.extend([layer(a).0, layer(b).0, 0x10, 0, 3, 1]);
    r.extend(layer(a).1);
    r.extend(layer(b).1);
    r
}

fn with_lines(file: &[u8], lines: &[Line]) -> Vec<u8> {
    let data: Vec<u8> = lines.iter().flat_map(|l| record(*l)).collect();
    with_data(file, lines.len(), &data)
}

fn with_data(file: &[u8], count: usize, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    if !c.exists("/Connections6") {
        c.create_storage("/Connections6").unwrap();
    }
    let header = u32::try_from(count).unwrap().to_le_bytes();
    for (name, bytes) in [(HEADER, &header[..]), (DATA, data)] {
        std::io::Write::write_all(&mut c.create_stream(name).unwrap(), bytes).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The sample, and per pad of its component R1 the number of its net and its place.
fn sample(t: &Tmp) -> (Vec<u8>, [(u16, [i32; 2]); 2]) {
    let file = t.sample();
    let b = read(&file);
    let net_no = |net| b.nets().iter().position(|n| Some(n.id) == net).unwrap();
    let pads = [0, 1].map(|k| {
        let p = b.pad(pad_id(&b, k)).unwrap();
        let mil = |v| i32::try_from(to_refeda(v) / 10_000).unwrap();
        let at = [mil(p.position.x), mil(p.position.y)];
        (u16::try_from(net_no(p.net)).unwrap(), at)
    });
    (file, pads)
}

fn without_r1(t: &Tmp, file: &[u8]) -> Result<Vec<u8>, String> {
    let mut b = BoardBuilder::from_board(read(file));
    let r1 = b.board().pad(pad_id(b.board(), 0)).unwrap().component;
    b.remove(r1.unwrap());
    t.save(b.board(), file)
}

fn assert_lines(file: &[u8], want: &[Line]) {
    let s = streams(file);
    let sorted = |d: &[u8]| {
        let mut v: Vec<Vec<u8>> = d.chunks(47).map(<[u8]>::to_vec).collect();
        v.sort();
        v
    };
    let want: Vec<u8> = want.iter().flat_map(|l| record(*l)).collect();
    assert_eq!(sorted(&s[DATA]), sorted(&want));
    assert_eq!(i32_at(&s[HEADER], 0) as usize, want.len() / 47);
}

#[test]
fn lines_to_the_removed_pads_go_and_what_they_joined_stays_joined() {
    let t = Tmp::new("removed_lines");
    let (file, [(net, pad), (other, second)]) = sample(&t);
    assert_ne!(net, other);
    let elsewhere = (other, [3000, 3000], [3100, 3000]);
    let removed = |lines: &[Line], want: &[Line]| {
        let out = without_r1(&t, &with_lines(&file, lines)).unwrap();
        assert_lines(&out, want);
    };
    removed(&[], &[]);
    removed(&[elsewhere], &[elsewhere]);
    // the pad was the end of its net
    removed(&[elsewhere, (net, [2000, 0], pad)], &[elsewhere]);
    // it joined two lands, on two layers: one line between them
    removed(
        &[(net, pad, [2000, 0]), elsewhere, (net, [2001, 900], pad)],
        &[elsewhere, (net, [2001, 900], [2000, 0])],
    );
    // it joined three: the two shortest lines
    removed(
        &[
            (net, pad, [2000, 0]),
            (net, pad, [2000, 1000]),
            (net, pad, [2000, 400]),
        ],
        &[
            (net, [2000, 400], [2000, 0]),
            (net, [2000, 400], [2000, 1000]),
        ],
    );
    // the same place in another net is not this pad, and each pad only counts for its net
    let not_theirs = [(other, pad, [2000, 0]), (net, second, [2000, 0])];
    removed(&not_theirs, &not_theirs);
}

#[test]
fn a_line_between_the_removed_pads_joins_what_both_led_to() {
    let t = Tmp::new("removed_lines_both");
    let (file, [(net, a), _]) = sample(&t);
    // both pads in one net
    let mut b = BoardBuilder::from_board(read(&file));
    let (p, q) = (pad_id(b.board(), 0), pad_id(b.board(), 1));
    let one = b.board().pad(p).unwrap().net;
    let at = b.board().pad(q).unwrap().position;
    b.pad_mut(q).unwrap().net = one;
    let file = t.save(b.board(), &file).unwrap();
    let mil = |v| i32::try_from(to_refeda(v) / 10_000).unwrap();
    let b = [mil(at.x), mil(at.y)];
    let lines = [
        (net, [2000, 0], a),
        (net, b, [2000, 700]),
        (net, a, b),
        (net, [2000, 700], [2000, 900]),
    ];
    let out = without_r1(&t, &with_lines(&file, &lines)).unwrap();
    assert_lines(&out, &[(net, [2000, 700], [2000, 0]), lines[3]]);
}

#[test]
fn the_lines_follow_the_numbers_of_the_nets() {
    let t = Tmp::new("removed_lines_nets");
    let file = t.sample();
    let n = u16::try_from(read(&file).nets().len()).unwrap();
    let line = |net| (net, [2000, 0], [3000, 0]);
    let all: Vec<Line> = (0..n).chain([0xffff]).map(line).collect();
    let file = with_lines(&file, &all);
    let mut b = BoardBuilder::from_board(read(&file));
    let first = b.board().nets().iter().next().unwrap().id;
    b.remove(first);
    let out = t.save(b.board(), &file).unwrap();
    // the last number is gone, "no net" stays
    let want: Vec<Line> = (0..n - 1).chain([0xffff]).map(line).collect();
    assert_lines(&out, &want);
}

#[test]
fn lines_that_cannot_be_read_refuse_the_removal() {
    let t = Tmp::new("removed_lines_bad");
    let (file, _) = sample(&t);
    let good = record((0, [0, 0], [100, 0]));
    let mut short = good[..46].to_vec();
    short[0] = 42;
    for data in [good[..40].to_vec(), short, vec![1, 2]] {
        let e = without_r1(&t, &with_data(&file, 1, &data)).unwrap_err();
        assert!(e.contains("Connections6 cannot be read"), "{e}");
    }
    // without a removal the stream stays as it is
    let odd = with_data(&file, 1, &[1, 2]);
    let mut b = BoardBuilder::from_board(read(&odd));
    let id = pad_id(b.board(), 3);
    b.pad_mut(id).unwrap().position.x += tr_model::units::mil(5.0);
    assert_eq!(streams(&t.save(b.board(), &odd).unwrap())[DATA], [1, 2]);
}
