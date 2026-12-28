//! Pour connection set on a pad or via itself (Q-438): the record layout measured in the reference tool 26.10.1.
use crate::pad_via_mask_records::{
    edit_pad, pad_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, PADS, SMD_PAD,
};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::units::mil;
use tr_model::{BoardBuilder, ConnectDetail, ConnectStyle, LayerConnect, LayerConnects, Point};

const VIAS: &str = "/Vias6/Data";

/// The 30 bytes of a setting: style, gap and width (1/10000 mil), 90° or 45°, conductors, Auto, Min Distance.
#[derive(Clone, Copy)]
pub(crate) struct Setting {
    pub(crate) style: u8,
    pub(crate) gap: i32,
    pub(crate) width: i32,
    pub(crate) right_angle: bool,
    pub(crate) conductors: u8,
    pub(crate) auto: bool,
    pub(crate) min_distance: Option<i32>,
    pub(crate) moved: bool,
}

pub(crate) const RELIEF: Setting = Setting {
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
pub(crate) fn on_pad(file: &[u8], k: usize, s: Setting) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        d.splice(g + 103..g + 103, [0; 236 - 103]);
        d[g - 4..g].copy_from_slice(&236u32.to_le_bytes());
        d[g + 176] = 1;
        d[g + 202] = 30;
        d[g + 206..g + 236].copy_from_slice(&s.bytes());
    })
}

/// The sample with the setting on its via (351-byte record).
pub(crate) fn on_via(file: &[u8], s: Setting) -> Vec<u8> {
    with_stream(file, VIAS, |d| {
        assert_eq!(d.len(), 5 + 321, "one via in the sample");
        d.truncate(5 + 308);
        d.extend(s.bytes());
        d.extend([0; 351 - 338]);
        d[1..5].copy_from_slice(&351u32.to_le_bytes());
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

pub(crate) fn reports(file: &[u8]) -> Vec<String> {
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
fn the_number_of_items_switches_the_setting() {
    let t = Tmp::new("own_connect_count");
    let file = on_pad(&t.sample(), HOLE_PAD, RELIEF);
    let with = |at: usize, v: u8| {
        with_stream(&file, PADS, |d| {
            let g = pad_at(d, HOLE_PAD);
            d[g + at] = v;
        })
    };
    let none = with(176, 0);
    assert_eq!(of_pad(&none, HOLE_PAD), Own::default());
    assert_eq!(reports(&none), [""; 0]);
    // bit 0 of the head flags has no say: the reference tool clears it on saving and the setting stays
    for flags in [0x0c, 0x0d] {
        assert_eq!(of_pad(&with(1, flags), HOLE_PAD).0, relief(4));
    }
    // more items than the record holds, items of another length
    for (at, v) in [(176, 2), (202, 29)] {
        let file = with(at, v);
        assert_eq!(of_pad(&file, HOLE_PAD), Own::default());
        assert!(reports(&file)[0].contains("cannot be read"), "byte {at}");
    }
}

/// The sample with items for single layers on pad `k` and its stack mode set.
pub(crate) fn per_layer(file: &[u8], k: usize, mode: u8, items: &[(u32, Setting)]) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        let mut tail = vec![0; 202 - 103];
        tail[176 - 103] = u8::try_from(items.len()).unwrap();
        tail.extend(30u32.to_le_bytes());
        for (layer, s) in items {
            let mut b = s.bytes();
            b[..4].copy_from_slice(&layer.to_le_bytes());
            tail.extend(b);
        }
        let len = u32::try_from(103 + tail.len()).unwrap();
        d.splice(g + 103..g + 103, tail);
        d[g - 4..g].copy_from_slice(&len.to_le_bytes());
        d[g + 62] = mode;
    })
}

#[test]
fn a_pad_can_have_a_connection_per_layer() {
    let t = Tmp::new("own_connect_layers");
    let sample = t.sample();
    let two = Setting {
        conductors: 2,
        ..RELIEF
    };
    let direct = Setting { style: 1, ..RELIEF };
    let list = [(32, direct), (0, two), (1, RELIEF), (39, two)];
    let on = |mode| {
        let file = per_layer(&sample, HOLE_PAD, mode, &list);
        assert_eq!(reports(&file), [""; 0]);
        let b = read(&file);
        let p = b.pad(pad_id(&b, HOLE_PAD)).unwrap().clone();
        // as on a board of four layers
        [0, 1, 2, 3].map(|l| p.connect_on(l, 4).map(|c| c.style))
    };
    let (d, two) = (Some(ConnectStyle::Direct), relief(2));
    assert_eq!(on(0), [two; 4], "simple: item 0 for every layer");
    assert_eq!(on(1), [relief(4), two, two, d], "Top-Middle-Bottom");
    assert_eq!(on(2), [relief(4), None, None, d], "Full Stack: no item 0");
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
        // longer than the pour can compute with
        Setting {
            gap: 100_000_001,
            ..RELIEF
        },
        Setting {
            auto: true,
            min_distance: Some(i32::MAX),
            ..RELIEF
        },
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

/// The file with a free pad and a via copied without their connection or with it, or why it is not saved.
fn with_copies(t: &Tmp, file: &[u8], keep: bool) -> Result<Vec<u8>, String> {
    let mut b = BoardBuilder::from_board(read(file));
    let at = |y: f64| Point::new(mil(300.0), mil(y));
    let v = b.board().vias().iter().next().unwrap().clone();
    let via = b.add_via_span(at(300.0), v.diameter, v.hole, v.from, v.to, None);
    let like = b.board().pad(pad_id(b.board(), SMD_PAD)).unwrap().clone();
    let pad = b.add_pad_like(&like, at(500.0), "99");
    if keep {
        let x = b.via_mut(via).unwrap();
        (x.connect, x.connect_detail) = (v.connect, v.connect_detail);
    } else {
        let x = b.pad_mut(pad).unwrap();
        (x.connect, x.connect_detail) = Own::default();
    }
    t.save(b.board(), file)
}

#[test]
fn a_copy_takes_over_neither_unreadable_values_nor_moved_conductors() {
    let t = Tmp::new("own_connect_copies");
    let on_both = |s| on_via(&on_pad(&t.sample(), SMD_PAD, s), s);
    let unreadable = on_both(Setting { style: 3, ..RELIEF });
    assert_eq!(reports(&unreadable).len(), 2);
    match with_copies(&t, &unreadable, false) {
        Ok(out) => assert_eq!(reports(&out).len(), 2, "the originals only"),
        Err(e) => panic!("{e}"),
    }
    // the copy keeps the setting; the points of the moved conductors belong to the original
    let moved = on_both(Setting {
        moved: true,
        ..RELIEF
    });
    let out = with_copies(&t, &moved, true).unwrap();
    assert_eq!(reports(&out).len(), 2, "the originals only");
    let b = read(&out);
    let with = |own: Own| own == (relief(4), detail(90.0, None));
    assert_eq!(
        b.vias()
            .iter()
            .filter(|v| with((v.connect, v.connect_detail)))
            .count(),
        2
    );
    assert_eq!(
        b.pads()
            .iter()
            .filter(|p| with((p.connect, p.connect_detail)))
            .count(),
        2
    );
}

#[test]
fn a_flipped_component_takes_its_layer_connections_along() {
    let t = Tmp::new("own_connect_flip");
    let direct = Setting { style: 1, ..RELIEF };
    let file = per_layer(&t.sample(), 0, 1, &[(1, RELIEF), (0, RELIEF), (32, direct)]);
    let mut b = BoardBuilder::from_board(read(&file));
    let id = b
        .board()
        .pad(pad_id(b.board(), 0))
        .unwrap()
        .component
        .unwrap();
    let x = b.board().component(id).unwrap().position.x;
    b.flip_component(id, x);
    let saved = read(&t.save(b.board(), &file).unwrap());
    let own = &saved.pad(pad_id(&saved, 0)).unwrap().layer_connects;
    let style = |c: Option<tr_model::LayerConnect>| c.map(|c| c.style);
    assert_eq!(style(own.top), Some(ConnectStyle::Direct));
    assert_eq!((style(own.mid), style(own.bottom)), (relief(4), relief(4)));
}

#[test]
fn a_short_record_that_announces_items_is_reported() {
    let t = Tmp::new("own_connect_short");
    let sample = t.sample();
    // a pad geometry block of the length without items (202 bytes) that says it has one
    let pad = with_stream(&sample, PADS, |d| {
        let g = pad_at(d, SMD_PAD);
        d.splice(g + 103..g + 103, [0; 202 - 103]);
        d[g - 4..g].copy_from_slice(&202u32.to_le_bytes());
        d[g + 176] = 1;
    });
    assert_eq!(of_pad(&pad, SMD_PAD), Own::default());
    assert!(reports(&pad)[0].contains("cannot be read"));
    // a via record without items (321 bytes) that says it has one
    let via = with_stream(&sample, VIAS, |d| d[5 + 300] = 1);
    assert_eq!(of_via(&via), Own::default());
    assert!(reports(&via)[0].contains("cannot be read"));
    // the same records saying no item stay silent
    let plain = with_stream(&pad, PADS, |d| {
        let g = pad_at(d, SMD_PAD);
        d[g + 176] = 0;
    });
    assert!(reports(&plain).is_empty());
}

#[test]
fn a_new_pad_with_connections_per_layer_needs_such_a_pad_in_the_file() {
    let t = Tmp::new("own_connect_new_layers");
    let file = t.sample();
    let mut b = BoardBuilder::from_board(read(&file));
    let like = b.board().pad(pad_id(b.board(), HOLE_PAD)).unwrap().clone();
    let pad = b.add_pad_like(&like, Point::new(mil(300.0), mil(300.0)), "98");
    b.pad_mut(pad).unwrap().layer_connects = LayerConnects {
        top: Some(LayerConnect {
            style: ConnectStyle::Direct,
            detail: ConnectDetail::default(),
        }),
        ..LayerConnects::default()
    };
    let e = t.save(b.board(), &file).unwrap_err();
    assert!(e.contains("a new pad with overrides"), "{e}");
}

#[test]
fn a_copied_component_with_an_unreadable_connection_is_refused() {
    let t = Tmp::new("own_connect_copy_component");
    let file = on_pad(&t.sample(), 0, Setting { style: 3, ..RELIEF });
    assert_eq!(reports(&file).len(), 1);
    let orig = read(&file);
    let id = orig.pad(pad_id(&orig, 0)).unwrap().component.unwrap();
    let mut c = orig.component(id).unwrap().clone();
    if let Some(s) = &mut c.source {
        s.unique_id.clear();
        s.hierarchical_path.clear();
    }
    let parts = orig.component_parts(c.id);
    let mut b = BoardBuilder::from_board(orig);
    let copy = b.add_component_copy(&c, &parts);
    let name = format!("{}9", c.designator);
    b.component_mut(copy).unwrap().designator = name.clone();
    let texts: Vec<_> = b
        .board()
        .texts()
        .iter()
        .filter(|x| x.component == Some(copy) && x.text == c.designator)
        .map(|x| x.id)
        .collect();
    for x in texts {
        b.text_mut(x).unwrap().text = name.clone();
    }
    b.translate(copy, Point::new(mil(200.0), 0));
    let e = t.save(b.board(), &file).unwrap_err();
    assert!(e.contains("cannot be read"), "{e}");
}
