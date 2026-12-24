//! Pour connection set on a pad or via itself (Q-438): the record layout measured in the reference tool 26.10.1.
use crate::pad_via_mask_records::{
    edit_pad, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::units::mil;
use tr_model::{BoardBuilder, ConnectDetail, ConnectStyle, Point};

const VIAS: &str = "/Vias6/Data";

/// The 30 bytes of a setting: style, gap and width (1/10000 mil), 90° or 45°, conductors, Auto, Min Distance.
#[derive(Clone, Copy)]
struct Setting {
    style: u8,
    gap: i32,
    width: i32,
    right_angle: bool,
    conductors: u8,
    auto: bool,
    min_distance: Option<i32>,
    moved: bool,
}

const RELIEF: Setting = Setting {
    style: 0,
    gap: 120_000,
    width: 80_000,
    right_angle: true,
    conductors: 4,
    auto: false,
    min_distance: None,
    moved: false,
};

impl Setting {
    fn bytes(self) -> [u8; 30] {
        let mut b = [0; 30];
        (b[4], b[5]) = (1, self.style);
        b[6..10].copy_from_slice(&self.gap.to_le_bytes());
        b[10..14].copy_from_slice(&self.width.to_le_bytes());
        (b[14], b[15]) = (u8::from(self.right_angle), self.conductors);
        b[23] = u8::from(self.auto);
        b[24..28].copy_from_slice(&self.min_distance.unwrap_or(150_000).to_le_bytes());
        (b[28], b[29]) = (u8::from(self.min_distance.is_some()), u8::from(self.moved));
        b
    }
}

/// The sample with the setting on pad `k`, its geometry block made as long as the reference tool's (236 bytes).
fn on_pad(file: &[u8], k: usize, s: Setting) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        d.splice(g + 103..g + 103, [0; 236 - 103]);
        d[g - 4..g].copy_from_slice(&236u32.to_le_bytes());
        d[g + 1] |= 1;
        d[g + 176] = 1;
        d[g + 202] = 30;
        d[g + 206..g + 236].copy_from_slice(&s.bytes());
    })
}

/// The sample with the setting on its via (351-byte record).
fn on_via(file: &[u8], s: Setting) -> Vec<u8> {
    with_stream(file, VIAS, |d| {
        assert_eq!(d.len(), 5 + 321, "one via in the sample");
        d.truncate(5 + 308);
        d.extend(s.bytes());
        d.extend([0; 351 - 338]);
        d[1..5].copy_from_slice(&351u32.to_le_bytes());
        d[5 + 1] |= 1;
        d[5 + 300] = 1;
        d[5 + 304] = 30;
    })
}

type Own = (Option<ConnectStyle>, ConnectDetail);

fn of_pad(file: &[u8], k: usize) -> Own {
    let b = read(file);
    let p = b.pad(pad_id(&b, k)).unwrap();
    (p.connect, p.connect_detail)
}

fn of_via(file: &[u8]) -> Own {
    let b = read(file);
    let v = b.vias().iter().next().unwrap();
    (v.connect, v.connect_detail)
}

fn reports(file: &[u8]) -> Vec<String> {
    let skipped = read_pcbdoc_bytes("t", file).unwrap().1.skipped;
    let own = |s: &String| s.contains("polygon connection") || s.contains("conductors");
    skipped.into_iter().filter(own).collect()
}

fn relief(entries: u8) -> Option<ConnectStyle> {
    Some(ConnectStyle::Relief {
        conductor_width: mil(8.0),
        entries,
        air_gap: mil(12.0),
    })
}

fn detail(angle: f64, auto: Option<f64>) -> ConnectDetail {
    ConnectDetail {
        angle: Some(angle),
        auto: auto.map(mil),
        closed_gap: None,
    }
}

#[test]
fn pads_and_vias_read_their_own_connection() {
    let t = Tmp::new("own_connect_read");
    let sample = t.sample();
    let none = (None, ConnectDetail::default());
    assert_eq!((of_pad(&sample, HOLE_PAD), of_via(&sample)), (none, none));
    let closed = ConnectDetail {
        closed_gap: Some(mil(12.0)),
        ..ConnectDetail::default()
    };
    let of = |f: fn(&mut Setting)| {
        let mut s = RELIEF;
        f(&mut s);
        s
    };
    for (s, want) in [
        (RELIEF, (relief(4), detail(90.0, None))),
        (
            of(|s| (s.right_angle, s.conductors) = (false, 2)),
            (relief(2), detail(45.0, None)),
        ),
        // the stored Min Distance counts only when it is switched on
        (of(|s| s.auto = true), (relief(4), detail(90.0, Some(0.0)))),
        (
            of(|s| (s.auto, s.min_distance) = (true, Some(250_000))),
            (relief(4), detail(90.0, Some(25.0))),
        ),
        (
            of(|s| s.style = 1),
            (Some(ConnectStyle::Direct), ConnectDetail::default()),
        ),
        (of(|s| s.style = 2), (Some(ConnectStyle::NoConnect), closed)),
    ] {
        for k in [HOLE_PAD, SMD_PAD] {
            let file = on_pad(&sample, k, s);
            assert_eq!(of_pad(&file, k), want);
            assert_eq!(of_pad(&file, 0), none, "another pad");
            assert_eq!(reports(&file), [""; 0]);
        }
        let file = on_via(&sample, s);
        assert_eq!(of_via(&file), want);
        assert_eq!(reports(&file), [""; 0]);
    }
}

#[test]
fn the_flags_switch_the_setting() {
    let t = Tmp::new("own_connect_flags");
    let file = on_pad(&t.sample(), HOLE_PAD, RELIEF);
    for (at, off) in [(1, 0x0c), (176, 0)] {
        let file = with_stream(&file, PADS, |d| {
            let g = pad_at(d, HOLE_PAD);
            d[g + at] = off;
        });
        assert_eq!(of_pad(&file, HOLE_PAD), Own::default(), "byte {at}");
        assert_eq!(reports(&file), [""; 0]);
    }
}

#[test]
fn moved_conductors_and_unreadable_values_are_reported() {
    let t = Tmp::new("own_connect_reports");
    let sample = t.sample();
    let moved = Setting {
        moved: true,
        ..RELIEF
    };
    for file in [on_pad(&sample, SMD_PAD, moved), on_via(&sample, moved)] {
        assert_eq!(reports(&file).len(), 1);
        assert!(reports(&file)[0].contains("moved thermal relief conductors"));
    }
    assert_eq!(
        of_pad(&on_pad(&sample, SMD_PAD, moved), SMD_PAD).0,
        relief(4)
    );
    let bad = [
        Setting { style: 3, ..RELIEF },
        Setting { gap: -1, ..RELIEF },
        Setting {
            width: i32::MIN,
            ..RELIEF
        },
        Setting {
            conductors: 0,
            ..RELIEF
        },
    ];
    for s in bad {
        let file = on_pad(&sample, SMD_PAD, s);
        assert_eq!(of_pad(&file, SMD_PAD), Own::default());
        assert!(reports(&file)[0].contains("cannot be read"));
        let file = on_via(&sample, s);
        assert_eq!(of_via(&file), Own::default());
        assert!(reports(&file)[0].contains("cannot be read"));
    }
    // a record that ends inside the setting
    let cut = with_stream(&on_via(&sample, RELIEF), VIAS, |d| {
        d.truncate(5 + 330);
        d[1..5].copy_from_slice(&330u32.to_le_bytes());
    });
    assert_eq!(of_via(&cut), Own::default());
    assert!(reports(&cut)[0].contains("cannot be read"));
}

#[test]
fn saving_keeps_the_records_and_copies_keep_the_connection() {
    let t = Tmp::new("own_connect_save");
    let file = on_via(&on_pad(&t.sample(), HOLE_PAD, RELIEF), RELIEF);
    let before = streams(&file);
    let saved = t.save(&read(&file), &file).unwrap();
    let after = streams(&saved);
    assert_eq!((&after[PADS], &after[VIAS]), (&before[PADS], &before[VIAS]));

    // a new via without a connection does not inherit the one of the file's only via, a copy of that via has it
    let mut b = BoardBuilder::from_board(read(&file));
    let own = b.board().vias().iter().next().unwrap().clone();
    let at = |x: f64| Point::new(mil(x), mil(300.0));
    let plain = b.add_via_span(at(300.0), own.diameter, own.hole, own.from, own.to, None);
    b.via_mut(plain).unwrap().flags = own.flags;
    let copy = b.add_via_span(at(500.0), own.diameter, own.hole, own.from, own.to, None);
    {
        let c = b.via_mut(copy).unwrap();
        (c.connect, c.connect_detail) = (own.connect, own.connect_detail);
    }
    let saved = read(&t.save(b.board(), &file).unwrap());
    let got = |x: f64| {
        saved
            .vias()
            .iter()
            .find(|v| (v.position.x - at(x).x).abs() < 100)
    };
    assert_eq!(got(300.0).unwrap().connect, None);
    let c = got(500.0).unwrap();
    assert_eq!(
        (c.connect, c.connect_detail),
        (relief(4), detail(90.0, None))
    );

    // a connection no via of the file has, and one changed on a pad: nothing is written
    b.via_mut(copy).unwrap().connect = Some(ConnectStyle::Direct);
    assert!(t.save(b.board(), &file).is_err());
    let b = edit_pad(&file, HOLE_PAD, |p| p.connect = None);
    assert!(t.save(&b, &file).is_err());
}
