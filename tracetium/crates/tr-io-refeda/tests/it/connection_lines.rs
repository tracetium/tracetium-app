//! The connection lines a board file keeps, `Connections6` (Q-438). The reference tool shows the lines of the file and
//! computes none on opening, so after an edit old lines would end in empty places and missing ones would hide an open
//! connection: a save computes the lines of every net whose copper changed and leaves the others alone. A file with
//! lines used to refuse the removal of a component.
use crate::pad_via_mask_records::{i32_at, pad_id, read, streams, Tmp};
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Expansion, Layer, NetId, PadId, PadStack, Point, Side};

const DATA: &str = "/Connections6/Data";
const HEADER: &str = "/Connections6/Header";
/// Net, both points in mil.
type Line = (u16, [i32; 2], [i32; 2]);

const TOP: (u8, [u8; 4]) = (1, [1, 0, 0, 1]);
const BOTTOM: (u8, [u8; 4]) = (32, [0xff, 0xff, 0, 1]);

/// As the reference tool writes it, both ends on top.
fn record(line: Line) -> Vec<u8> {
    with_layers(line, TOP, TOP)
}

fn with_layers((net, a, b): Line, from: (u8, [u8; 4]), to: (u8, [u8; 4])) -> Vec<u8> {
    let mut r = vec![43, 0, 0, 0, 75, 12, 0];
    r.extend(net.to_le_bytes());
    r.extend([0xff; 8]);
    for v in [a[0], a[1], b[0], b[1]] {
        r.extend((v * 10_000).to_le_bytes());
    }
    r.extend([from.0, to.0, 0x10, 0, 3, 1]);
    r.extend(from.1);
    r.extend(to.1);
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

fn without_r1(t: &Tmp, file: &[u8]) -> Result<Vec<u8>, String> {
    let mut b = BoardBuilder::from_board(read(file));
    let r1 = b.board().pad(pad_id(b.board(), 0)).unwrap().component;
    b.remove(r1.unwrap());
    t.save(b.board(), file)
}

/// The stream as a list of lines without a direction.
fn assert_records(file: &[u8], want: &[Vec<u8>]) {
    let s = streams(file);
    let turned = |r: &[u8]| {
        let mut t = r.to_vec();
        t.copy_within(25..33, 17);
        t[25..33].copy_from_slice(&r[17..25]);
        t.swap(33, 34);
        t[39..43].copy_from_slice(&r[43..47]);
        t[43..47].copy_from_slice(&r[39..43]);
        t
    };
    let list = |d: &[u8]| {
        let mut v: Vec<Vec<u8>> = d.chunks(47).map(|r| turned(r).min(r.to_vec())).collect();
        v.sort();
        v
    };
    assert_eq!(list(&s[DATA]), list(&want.concat()));
    assert_eq!(i32_at(&s[HEADER], 0) as usize, want.len());
}

fn assert_lines(file: &[u8], want: &[Line]) {
    assert_records(file, &want.iter().map(|l| record(*l)).collect::<Vec<_>>());
}

// The sample: R1 has a pad of GND at 570, 600 and one of SIG at 630, 600, which a track joins to the via at 1000, 600.
// Free pads: GND through the board at 300, 900; DP_P on top, which `sample` puts at 250, 400 and
// 1300, 400 (they are not on whole mils).
const GND: u16 = 0;
const SIG: u16 = 1;
const DP_P: u16 = 2;
const DP_N: u16 = 3;
/// Old lines of nets nobody touches: their ends are not even lands.
const OLD: [Line; 2] = [
    (DP_N, [5000, 0], [6000, 0]),
    (0xffff, [5000, 0], [6000, 10]),
];

fn at(p: [i32; 2]) -> Point {
    Point::new(mil(f64::from(p[0])), mil(f64::from(p[1])))
}

fn net(b: &Board, number: u16) -> Option<NetId> {
    b.nets().iter().nth(usize::from(number)).map(|n| n.id)
}

/// A pad on one layer.
fn land(b: &mut BoardBuilder, net: Option<NetId>, p: [i32; 2], layer: Layer) -> PadId {
    let mut like = b.board().pad(pad_id(b.board(), 3)).unwrap().clone();
    like.net = net;
    if let PadStack::Smd { layer: l, .. } = &mut like.stack {
        *l = layer;
    }
    b.add_pad_like(&like, at(p), "9")
}

/// The sample with the lands of DP_P in round places, with `lines`.
fn sample(t: &Tmp, lines: &[Line]) -> Vec<u8> {
    let file = saved(t, &t.sample(), |b| {
        for (k, to) in [(3, [250, 400]), (5, [1300, 400])] {
            let id = pad_id(b.board(), k);
            b.pad_mut(id).unwrap().position = at(to);
        }
    });
    with_lines(&file, lines)
}

/// The sample with two more lands of GND, with `lines`.
fn two_more(t: &Tmp, lines: &[Line]) -> Vec<u8> {
    let file = t.sample();
    let mut b = BoardBuilder::from_board(read(&file));
    let gnd = net(b.board(), GND);
    land(&mut b, gnd, [570, 200], Layer::Copper(0));
    land(&mut b, gnd, [900, 200], Layer::Copper(0));
    with_lines(&t.save(b.board(), &file).unwrap(), lines)
}

fn saved(t: &Tmp, file: &[u8], edit: impl FnOnce(&mut BoardBuilder)) -> Vec<u8> {
    let mut b = BoardBuilder::from_board(read(file));
    edit(&mut b);
    t.save(b.board(), file).unwrap()
}

#[test]
fn a_removed_component_takes_its_lines_and_its_nets_stay_joined() {
    let t = Tmp::new("lines_removed");
    let old = [
        OLD[0],
        (GND, [570, 600], [300, 900]),
        (GND, [570, 600], [570, 200]),
        OLD[1],
        (GND, [570, 200], [900, 200]),
    ];
    let out = without_r1(&t, &two_more(&t, &old)).unwrap();
    let across = (GND, [570, 200], [300, 900]);
    assert_lines(&out, &[OLD[0], OLD[1], across, old[4]]);
}

#[test]
fn a_moved_pad_and_a_new_track_change_the_lines_of_their_nets_only() {
    let t = Tmp::new("lines_moved");
    let file = sample(&t, &[OLD[0], (DP_P, [250, 400], [1300, 400]), OLD[1]]);
    let first = |b: &Board| pad_id(b, 3);
    let out = saved(&t, &file, |b| {
        let id = first(b.board());
        b.pad_mut(id).unwrap().position = at([200, 500]);
    });
    assert_records(
        &out,
        &[
            record(OLD[0]),
            record(OLD[1]),
            record((DP_P, [200, 500], [1300, 400])),
        ],
    );

    let track = |b: &mut BoardBuilder, number: u16, to: [i32; 2]| {
        let n = net(b.board(), number);
        b.add_track(Layer::Copper(0), at([250, 400]), at(to), mil(5.0), n);
    };
    // up to the other pad: joined, no line
    let out = saved(&t, &file, |b| track(b, DP_P, [1300, 400]));
    assert_lines(&out, &OLD);
    // not quite: the line starts at the end of the track
    let out = saved(&t, &file, |b| track(b, DP_P, [1100, 400]));
    assert_records(
        &out,
        &[
            record(OLD[0]),
            record(OLD[1]),
            record((DP_P, [1100, 400], [1300, 400])),
        ],
    );
    // the track of another net joins nothing
    let out = saved(&t, &file, |b| {
        track(b, SIG, [1300, 400]);
        let id = first(b.board());
        b.pad_mut(id).unwrap().position = at([250, 401]);
    });
    let lines = streams(&out)[DATA]
        .chunks(47)
        .filter(|r| r[7..9] == DP_P.to_le_bytes())
        .count();
    assert_eq!(lines, 1);
}

#[test]
fn a_file_without_lines_gets_those_of_the_changed_net() {
    let t = Tmp::new("lines_empty");
    let file = sample(&t, &[]);
    let out = saved(&t, &file, |b| {
        let id = pad_id(b.board(), 3);
        b.pad_mut(id).unwrap().position = at([200, 500]);
    });
    assert_records(&out, &[record((DP_P, [200, 500], [1300, 400]))]);
    // a file without the stream stays without it
    let out = saved(&t, &t.sample(), |b| {
        let id = pad_id(b.board(), 3);
        b.pad_mut(id).unwrap().position = at([200, 500]);
    });
    assert!(!streams(&out).contains_key(DATA));
}

#[test]
fn an_edit_that_leaves_the_copper_alone_leaves_the_lines_alone() {
    let t = Tmp::new("lines_same");
    let odd = [OLD[0], (DP_P, [1, 1], [2, 2]), (GND, [3, 3], [4, 4])];
    let file = with_lines(&t.sample(), &odd);
    let out = saved(&t, &file, |b| {
        let id = pad_id(b.board(), 3);
        b.pad_mut(id).unwrap().solder_mask = Expansion::Manual(mil(7.0));
        b.add_text(Layer::Overlay(Side::Top), at([0, 0]), mil(50.0), "X");
    });
    assert_eq!(streams(&out)[DATA], streams(&file)[DATA]);
}

#[test]
fn the_ends_of_a_line_have_the_layers_of_their_lands() {
    let t = Tmp::new("lines_layers");
    let file = with_lines(&t.sample(), &[]);
    let line = |edit: &dyn Fn(&mut BoardBuilder, Option<NetId>)| {
        saved(&t, &file, |b| {
            let id = b.net("NEW");
            edit(b, Some(id));
        })
    };
    let bottom = Layer::Copper(read(&file).copper_count() - 1);
    // the net is new too: it gets the next number
    let new = DP_N + 1;
    let (p, q) = ([2000, 100], [2400, 100]);
    let out = line(&|b, n| {
        land(b, n, p, Layer::Copper(0));
        land(b, n, q, bottom);
    });
    assert_records(&out, &[with_layers((new, p, q), TOP, BOTTOM)]);
    // a via is on every layer: it takes the layer of the other end, two vias take the top one
    let out = line(&|b, n| {
        b.add_via(at(p), mil(24.0), mil(12.0), n);
        land(b, n, q, bottom);
    });
    assert_records(&out, &[with_layers((new, p, q), BOTTOM, BOTTOM)]);
    let out = line(&|b, n| {
        b.add_via(at(p), mil(24.0), mil(12.0), n);
        b.add_via(at(q), mil(24.0), mil(12.0), n);
    });
    assert_records(&out, &[record((new, p, q))]);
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
    let file = t.sample();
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
    b.pad_mut(id).unwrap().position.x += mil(5.0);
    assert_eq!(streams(&t.save(b.board(), &odd).unwrap())[DATA], [1, 2]);
}
