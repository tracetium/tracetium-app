//! Thermal relief conductors moved by hand name their pad or via by its number in the file (Q-438). Deleting a via or a
//! pad used to leave the numbers as they were, so the moved conductors went to another one.
use crate::own_connect::{on_pad, on_via, per_layer, reports, Setting, RELIEF};
use crate::pad_via_mask_records::{
    edit_pad, i32_at, pad_id, read, streams, with_stream, Tmp, HOLE_PAD, SMD_PAD,
};
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, ConductorPoint, ConnectStyle, LayerConnect, Point, ViaId};

const DATA: &str = "/CustomReliefs/Data";
const HEADER: &str = "/CustomReliefs/Header";

fn record(kind: &str, index: usize) -> String {
    format!("|PRIMITIVEINDEX={index}|OBJECTID={kind}|LAYERTORELIEF0LAYER=TOP|LAYERTORELIEF0CR0_PARAM=0.750000|LAYERTORELIEF0CR0_INDEX=2")
}

fn stream_of(records: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records {
        out.extend(u32::try_from(r.len() + 1).unwrap().to_le_bytes());
        out.extend(r.as_bytes());
        out.push(0);
    }
    out
}

fn with_reliefs(file: &[u8], count: usize, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    c.create_storage("/CustomReliefs").unwrap();
    let header = u32::try_from(count).unwrap().to_le_bytes();
    for (name, bytes) in [(HEADER, &header[..]), (DATA, data)] {
        std::io::Write::write_all(&mut c.create_stream(name).unwrap(), bytes).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The sample with three vias (numbers 0 to 2) and moved conductors on the lands given.
fn board_file(t: &Tmp, lands: &[(&str, usize)]) -> Vec<u8> {
    let sample = t.sample();
    let mut b = BoardBuilder::from_board(read(&sample));
    for x in [300.0, 500.0] {
        b.add_via(Point::new(mil(x), mil(300.0)), mil(24.0), mil(12.0), None);
    }
    let file = t.save(b.board(), &sample).unwrap();
    let records: Vec<String> = lands.iter().map(|(k, i)| record(k, *i)).collect();
    with_reliefs(&file, records.len(), &stream_of(&records))
}

fn via(b: &Board, k: usize) -> ViaId {
    b.vias().iter().nth(k).unwrap().id
}

fn assert_reliefs(file: &[u8], lands: &[(&str, usize)]) {
    let s = streams(file);
    let want: Vec<String> = lands.iter().map(|(k, i)| record(k, *i)).collect();
    assert_eq!(
        String::from_utf8_lossy(&s[DATA]),
        String::from_utf8_lossy(&stream_of(&want))
    );
    assert_eq!(s[HEADER], u32::try_from(want.len()).unwrap().to_le_bytes());
}

#[test]
fn deleting_a_via_or_pad_keeps_the_others_moved_conductors() {
    let t = Tmp::new("moved_reliefs");
    let lands = [("Pad", 2), ("Via", 0), ("Pad", 3), ("Via", 1), ("Via", 2)];
    let file = board_file(&t, &lands);
    let delete = |edit: &dyn Fn(&mut BoardBuilder)| {
        let mut b = BoardBuilder::from_board(read(&file));
        edit(&mut b);
        t.save(b.board(), &file).unwrap()
    };
    // the first via: its own record goes, the later vias move up, the pads stay
    let out = delete(&|b| {
        let id = via(b.board(), 0);
        b.remove(id);
    });
    assert_reliefs(&out, &[("Pad", 2), ("Pad", 3), ("Via", 0), ("Via", 1)]);
    let out = delete(&|b| {
        let (first, last) = (via(b.board(), 0), via(b.board(), 2));
        b.remove(first);
        b.remove(last);
    });
    assert_reliefs(&out, &[("Pad", 2), ("Pad", 3), ("Via", 0)]);
    let out = delete(&|b| {
        let id = pad_id(b.board(), HOLE_PAD);
        b.remove(id);
    });
    assert_reliefs(&out, &[("Via", 0), ("Pad", 2), ("Via", 1), ("Via", 2)]);
    // nothing in front of a moved one is deleted, or nothing at all: the stream stays
    let out = delete(&|b| {
        b.add_via(
            Point::new(mil(700.0), mil(300.0)),
            mil(24.0),
            mil(12.0),
            None,
        );
    });
    assert_reliefs(&out, &lands);
}

#[test]
fn the_last_moved_conductors_leave_an_empty_stream() {
    let t = Tmp::new("moved_reliefs_last");
    let file = board_file(&t, &[("Pad", SMD_PAD)]);
    let mut b = BoardBuilder::from_board(read(&file));
    let id = pad_id(b.board(), SMD_PAD);
    b.remove(id);
    assert_reliefs(&t.save(b.board(), &file).unwrap(), &[]);
}

#[test]
fn unreadable_moved_conductors_stop_the_deletion() {
    let t = Tmp::new("moved_reliefs_bad");
    let plain = board_file(&t, &[]);
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(plain)).unwrap();
    c.remove_storage_all("/CustomReliefs").unwrap();
    let plain = c.into_inner().into_inner();
    let good = stream_of(&[record("Via", 1)]);
    let cases = [
        good[..good.len() - 3].to_vec(),
        stream_of(&[record("Fill", 1)]),
        stream_of(&["|OBJECTID=Via|LAYERTORELIEF0LAYER=TOP".into()]),
        stream_of(&["|PRIMITIVEINDEX=-1|OBJECTID=Via".into()]),
    ];
    for data in cases {
        let file = with_reliefs(&plain, 1, &data);
        let mut b = BoardBuilder::from_board(read(&file));
        let id = via(b.board(), 0);
        b.remove(id);
        let e = t.save(b.board(), &file).map(|f| f.len()).unwrap_err();
        assert!(e.contains("moved thermal relief conductors"), "{e}");
        // other edits of such a file are saved and leave the stream alone
        let out = t.save(&read(&file), &file).unwrap();
        assert_eq!(streams(&out)[DATA], data);
    }
}

const MOVED: Setting = Setting {
    moved: true,
    ..RELIEF
};

/// Conductors at (side, place) on land `index`, in the group of `layer`.
fn at(kind: &str, index: usize, layer: &str, points: &[(u8, f64)]) -> String {
    let mut r = format!("|PRIMITIVEINDEX={index}|OBJECTID={kind}|LAYERTORELIEF0LAYER={layer}");
    for (k, (edge, at)) in points.iter().enumerate() {
        r += &format!("|LAYERTORELIEF0CR{k}_PARAM={at:.6}|LAYERTORELIEF0CR{k}_INDEX={edge}");
    }
    r
}

fn points(p: &[(u8, f64)]) -> Vec<ConductorPoint> {
    let point = |&(edge, at): &(u8, f64)| ConductorPoint { edge, at };
    p.iter().map(point).collect()
}

fn of_pad(file: &[u8], k: usize) -> Vec<ConductorPoint> {
    let b = read(file);
    let id = pad_id(&b, k);
    b.pad(id).unwrap().conductor_points.clone()
}

fn of_via(file: &[u8]) -> Vec<ConductorPoint> {
    let b = read(file);
    let v = b.vias().iter().next().unwrap();
    v.conductor_points.clone()
}

#[test]
fn moved_conductors_are_read_for_simple_pads_and_vias() {
    let t = Tmp::new("moved_read");
    let sample = t.sample();
    let both = on_via(&on_pad(&sample, SMD_PAD, MOVED), MOVED);
    let four = [(2, 0.75), (3, 0.125), (0, 0.625), (1, 0.5)];
    let two = [(1, 0.0), (1, 1.0)];
    let list = [at("Pad", SMD_PAD, "TOP", &four), at("Via", 0, "TOP", &two)];
    let file = with_reliefs(&both, 2, &stream_of(&list));
    assert_eq!(of_pad(&file, SMD_PAD), points(&four));
    assert_eq!(of_via(&file), points(&two));
    assert_eq!(of_pad(&file, HOLE_PAD), []);
    assert_eq!(reports(&file), [""; 0]);
    // an unchanged save keeps every byte
    let saved = t.save(&read(&file), &file).unwrap();
    assert!(streams(&saved) == streams(&file));
    // the setting says that nothing was moved: the points left in the stream do not count
    let off = with_reliefs(&on_pad(&sample, SMD_PAD, RELIEF), 2, &stream_of(&list));
    assert_eq!((of_pad(&off, SMD_PAD), of_via(&off)), (vec![], vec![]));
    assert_eq!(reports(&off), [""; 0]);
}

#[test]
fn what_cannot_be_read_is_reported_and_drawn_unmoved() {
    let t = Tmp::new("moved_unreadable");
    let pad = on_pad(&t.sample(), SMD_PAD, MOVED);
    let good = at("Pad", SMD_PAD, "TOP", &[(1, 0.5), (2, 0.5), (3, 0.5)]);
    let without = |key: &str| {
        let keep = |part: &&str| !part.starts_with(&format!("LAYERTORELIEF0{key}"));
        let parts: Vec<&str> = good.split('|').filter(keep).collect();
        assert!(parts.len() < good.split('|').count());
        parts.join("|")
    };
    let bad = [
        // a list with something missing is not cut short: half a conductor, a gap in the numbers, too many
        without("CR2_PARAM"),
        without("CR2_INDEX"),
        without("CR1_PARAM"),
        without("CR1_"),
        without("CR0_"),
        at("Pad", SMD_PAD, "TOP", &[(1, 0.5); 257]),
        // a rectangle has the sides 0 to 3
        at("Pad", SMD_PAD, "TOP", &[(4, 0.5)]),
        at("Pad", SMD_PAD, "TOP", &[(1, 1.5)]),
        at("Pad", SMD_PAD, "TOP", &[(1, f64::NAN)]),
        at("Pad", SMD_PAD, "TOP", &[]),
        at("Pad", SMD_PAD, "BOTTOM", &[(1, 0.5)]),
        at("Pad", SMD_PAD, "TOP", &[(1, 0.5)]) + "|LAYERTORELIEF1LAYER=MID1",
        at("Pad", HOLE_PAD, "TOP", &[(1, 0.5)]),
        at("Fill", SMD_PAD, "TOP", &[(1, 0.5)]),
    ];
    for r in bad {
        let file = with_reliefs(&pad, 1, &stream_of(std::slice::from_ref(&r)));
        assert_eq!(of_pad(&file, SMD_PAD), [], "{r}");
        assert_eq!(reports(&file).len(), 1, "{r}");
    }
    for r in [good.clone(), at("Pad", SMD_PAD, "TOP", &[(1, 0.5); 256])] {
        let file = with_reliefs(&pad, 1, &stream_of(std::slice::from_ref(&r)));
        assert_eq!(of_pad(&file, SMD_PAD).len(), r.matches("_PARAM").count());
        assert_eq!(reports(&file), [""; 0]);
    }
    let odd = |file: &[u8]| (of_pad(file, SMD_PAD).len(), reports(file).len());
    // keys count in any case: the first conductor in capitals, the others not
    let mixed = |r: &str| {
        let part = |p: &str| match p.contains("CR") && !p.contains("CR0_") {
            true => p.to_ascii_lowercase(),
            false => p.into(),
        };
        r.split('|').map(part).collect::<Vec<String>>().join("|")
    };
    let all = good.replace("LAYERTORELIEF0CR", "layertorelief0cr");
    for r in [mixed(&good), all] {
        assert!(r.contains("layertorelief0cr1_"));
        let file = with_reliefs(&pad, 1, &stream_of(&[r]));
        assert_eq!(odd(&file), (3, 0));
    }
    let bad = [
        without("CR2_PARAM"),
        without("CR2_INDEX"),
        without("CR1_"),
        at("Pad", SMD_PAD, "TOP", &[(1, 0.5); 257]),
    ];
    for r in bad.map(|r| mixed(&r)) {
        assert!(r.contains("layertorelief0cr"));
        let file = with_reliefs(&pad, 1, &stream_of(&[r]));
        assert_eq!(odd(&file), (0, 1));
    }
    // of several, only the point on a side the land does not have is left out
    let r = at("Pad", SMD_PAD, "TOP", &[(4, 0.5), (1, 0.5)]);
    let file = with_reliefs(&pad, 1, &stream_of(&[r]));
    assert_eq!(of_pad(&file, SMD_PAD), points(&[(1, 0.5)]));
    assert_eq!(reports(&file), [""; 0]);
    // a setting of single layers: which group belongs to which is not measured
    let layers = per_layer(&t.sample(), HOLE_PAD, 2, &[(1, MOVED)]);
    let r = at("Pad", HOLE_PAD, "TOP", &[(1, 0.5)]);
    let file = with_reliefs(&layers, 1, &stream_of(&[r]));
    assert_eq!(
        (of_pad(&file, HOLE_PAD).len(), reports(&file).len()),
        (0, 1)
    );
}

#[test]
fn a_copy_and_a_flipped_component_have_unmoved_conductors() {
    let t = Tmp::new("moved_copy_flip");
    let two = [(1, 0.25), (3, 0.5)];
    let own = on_pad(&on_pad(&t.sample(), 0, MOVED), SMD_PAD, MOVED);
    let list = [at("Pad", 0, "TOP", &two), at("Pad", SMD_PAD, "TOP", &two)];
    let file = with_reliefs(&own, 2, &stream_of(&list));
    assert_eq!(
        (of_pad(&file, 0).len(), of_pad(&file, SMD_PAD).len()),
        (2, 2)
    );

    let mut b = BoardBuilder::from_board(read(&file));
    let like = b.board().pad(pad_id(b.board(), SMD_PAD)).unwrap().clone();
    b.add_pad_like(&like, Point::new(mil(300.0), mil(500.0)), "99");
    let out = t.save(b.board(), &file).unwrap();
    assert_eq!(streams(&out)[DATA], streams(&file)[DATA]);
    assert_eq!(
        (of_pad(&out, SMD_PAD), of_pad(&out, 4)),
        (points(&two), vec![])
    );
    assert_eq!(reports(&out), [""; 0]);

    let mut b = BoardBuilder::from_board(read(&file));
    let r1 = b.board().pad(pad_id(b.board(), 0)).unwrap().component;
    let x = b.board().component(r1.unwrap()).unwrap().position.x;
    b.flip_component(r1.unwrap(), x);
    let out = t.save(b.board(), &file).unwrap();
    // its record is gone from the stream, the other pad keeps its conductors
    let s = streams(&out);
    assert_eq!(s[DATA], stream_of(&list[1..]));
    assert_eq!(i32_at(&s[HEADER], 0), 1);
    assert_eq!(
        (of_pad(&out, 0), of_pad(&out, SMD_PAD)),
        (vec![], points(&two))
    );
    assert_eq!(reports(&out), [""; 0]);
    // the pad keeps its own connection
    let b = read(&out);
    assert!(b.pad(pad_id(&b, 0)).unwrap().connect.is_some());
}

#[test]
fn a_component_flipped_there_and_back_is_saved_with_unmoved_conductors() {
    let t = Tmp::new("moved_flip_back");
    let two = [(1, 0.25), (3, 0.5)];
    let own = on_pad(&on_pad(&t.sample(), 0, MOVED), SMD_PAD, MOVED);
    let own = on_via(&own, MOVED);
    let list = [
        at("Pad", 0, "TOP", &two),
        at("Via", 0, "TOP", &two),
        at("Pad", SMD_PAD, "TOP", &two),
    ];
    let file = with_reliefs(&own, 3, &stream_of(&list));
    let mut b = BoardBuilder::from_board(read(&file));
    let c = b
        .board()
        .pad(pad_id(b.board(), 0))
        .unwrap()
        .component
        .unwrap();
    let x = b.board().component(c).unwrap().position.x;
    b.flip_component(c, x);
    b.flip_component(c, x);
    let before = read(&file);
    let out = t.save(b.board(), &file).unwrap();
    // the others keep theirs
    assert_eq!(streams(&out)[DATA], stream_of(&list[1..]));
    assert_eq!(
        (of_pad(&out, 0), of_pad(&out, SMD_PAD)),
        (vec![], points(&two))
    );
    assert_eq!(reports(&out), [""; 0]);
    let after = read(&out);
    let (was, is) = (before.pad(pad_id(&before, 0)), after.pad(pad_id(&after, 0)));
    assert_eq!(was.unwrap().connect, is.unwrap().connect);

    // a via that only lost its places
    let mut b = BoardBuilder::from_board(read(&file));
    let id = via(b.board(), 0);
    b.via_mut(id).unwrap().conductor_points.clear();
    let out = t.save(b.board(), &file).unwrap();
    assert_eq!(of_via(&out), []);
    assert_eq!(
        streams(&out)[DATA],
        stream_of(&[list[0].clone(), list[2].clone()])
    );
    assert_eq!(reports(&out), [""; 0]);
}

/// The deleted pad leaves the file before the records of the flipped component are looked for, so their numbers differ.
#[test]
fn a_pad_deleted_in_front_of_a_flipped_component_in_one_save() {
    let t = Tmp::new("moved_delete_flip");
    let two = [(1, 0.25), (3, 0.5)];
    let own = on_pad(&on_pad(&t.sample(), 1, MOVED), SMD_PAD, MOVED);
    let own = on_via(&own, MOVED);
    let list = [
        at("Pad", 1, "TOP", &two),
        at("Pad", SMD_PAD, "TOP", &two),
        at("Via", 0, "TOP", &two),
    ];
    let file = with_reliefs(&own, 3, &stream_of(&list));
    let mut b = BoardBuilder::from_board(read(&file));
    let (first, flipped) = (pad_id(b.board(), 0), pad_id(b.board(), 1));
    let c = b.board().pad(flipped).unwrap().component.unwrap();
    let x = b.board().component(c).unwrap().position.x;
    b.remove(first);
    b.flip_component(c, x);
    let out = t.save(b.board(), &file).unwrap();
    let left = [at("Pad", SMD_PAD - 1, "TOP", &two), list[2].clone()];
    assert_eq!(streams(&out)[DATA], stream_of(&left));
    assert_eq!(
        (of_pad(&out, 0), of_pad(&out, SMD_PAD - 1), of_via(&out)),
        (vec![], points(&two), points(&two))
    );
    assert_eq!(reports(&out), [""; 0]);
}

/// No command changes the places; were there one, the file would have to follow.
#[test]
fn changed_places_are_not_dropped_silently() {
    let t = Tmp::new("moved_changed");
    let own = on_pad(&t.sample(), SMD_PAD, MOVED);
    let list = [at("Pad", SMD_PAD, "TOP", &[(1, 0.25)])];
    let file = with_reliefs(&own, 1, &stream_of(&list));
    let b = edit_pad(&file, SMD_PAD, |p| p.conductor_points[0].at = 0.5);
    assert!(t.save(&b, &file).is_err());
}

/// The sample with four copper layers: top, a plane, an inner signal layer, bottom.
fn with_a_plane(file: &[u8]) -> Vec<u8> {
    with_stream(file, "/Board6/Data", |d| {
        let n = usize::try_from(i32_at(d, 0)).unwrap();
        let mut text = String::from_utf8_lossy(&d[4..4 + n]).into_owned();
        for (layer, prev, next) in [(1, 0, 39), (39, 1, 2), (2, 39, 32), (32, 2, 0)] {
            for (key, v) in [("PREV", prev), ("NEXT", next)] {
                let key = format!("|LAYER{layer}{key}=");
                let from = text.find(&key).unwrap() + key.len();
                let to = from + text[from..].find('|').unwrap();
                text.replace_range(from..to, &v.to_string());
            }
        }
        let rest = d.split_off(4 + n);
        *d = u32::try_from(text.len()).unwrap().to_le_bytes().to_vec();
        d.extend(text.bytes());
        d.extend(rest);
    })
}

#[test]
fn a_connection_that_would_flip_onto_a_plane_is_refused_with_a_reason() {
    let t = Tmp::new("flip_onto_plane");
    let four = with_a_plane(&t.sample());
    assert_eq!(read(&four).copper_count(), 4);
    let flip = |items: &[(u32, Setting)]| {
        let file = per_layer(&four, 0, 2, items);
        let mut b = BoardBuilder::from_board(read(&file));
        let id = b.board().pad(pad_id(b.board(), 0)).unwrap().component;
        let x = b.board().component(id.unwrap()).unwrap().position.x;
        b.flip_component(id.unwrap(), x);
        t.save(b.board(), &file).map(|f| read(&f))
    };
    let e = flip(&[(1, RELIEF), (2, RELIEF)]).unwrap_err();
    assert!(e.contains("polygon connection on an inner layer"), "{e}");
    // the outer layers change places
    let b = flip(&[(1, RELIEF), (39, RELIEF)]).unwrap();
    let own = &b.pad(pad_id(&b, 0)).unwrap().layer_connects;
    assert!(own.top.is_none() && own.bottom.is_some() && own.inner.is_empty());
}

#[test]
fn a_new_pad_with_a_connection_per_layer_needs_such_a_pad_in_the_file() {
    let t = Tmp::new("fresh_layers");
    let sample = t.sample();
    let mut b = BoardBuilder::from_board(read(&sample));
    let mut like = b.board().pad(pad_id(b.board(), SMD_PAD)).unwrap().clone();
    like.net = None;
    like.layer_connects.top = Some(LayerConnect {
        style: ConnectStyle::Direct,
        detail: Default::default(),
    });
    b.add_pad_like(&like, Point::new(mil(300.0), mil(300.0)), "99");
    let e = t.save(b.board(), &sample).map(|f| f.len()).unwrap_err();
    assert!(e.contains("a new pad with overrides"), "{e}");
}
