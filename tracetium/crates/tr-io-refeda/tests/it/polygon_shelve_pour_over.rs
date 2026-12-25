//! Q-121 part 1 – a shelved polygon pour and the third Pour Over state are saved by the PcbDoc writer in the form
//! measured in RefEDA (N-051, tests-local/refeda-session/N051_Polygons6.txt): SHELVED=TRUE + RESTORELAYER=<layer>
//! (LAYER unchanged, the poured region stays in the file, the reader gives the pour no copper); not shelved =
//! SHELVED=FALSE + RESTORELAYER=UNKNOWN; Pour Over = POUROVERSTYLE 0 / 1 / 2 with POUROVER=TRUE only for 1.
//! Q-440 (measured): a shelved pour with a net has RESTORENET = the NAME of the net, `NET` stays. Synthetic sample.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Contour, Layer, Point, PourOver, PourSettings, Shape};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

/// The `Polygons6` text records as strings (NUL dropped).
fn poly_records(bytes: &[u8]) -> Vec<String> {
    let d = stream(bytes, "/Polygons6/Data").unwrap_or_default();
    let (mut i, mut v) = (0, Vec::new());
    while i + 4 <= d.len() {
        let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        let body = &d[i + 4..(i + 4 + n).min(d.len())];
        v.push(
            String::from_utf8_lossy(body)
                .trim_end_matches('\0')
                .to_string(),
        );
        i += 4 + n;
    }
    v
}

fn key<'a>(rec: &'a str, k: &str) -> Option<&'a str> {
    rec.split('|')
        .find_map(|kv| kv.strip_prefix(k).and_then(|r| r.strip_prefix('=')))
}

/// Head polygon indices of the records of a binary region stream.
fn poly_refs(d: &[u8]) -> Vec<u16> {
    let (mut i, mut v) = (0, Vec::new());
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        if len >= 7 && i + 12 <= d.len() {
            let pi = u16::from_le_bytes([d[i + 10], d[i + 11]]);
            if pi != 0xffff {
                v.push(pi);
            }
        }
        i += 5 + len;
    }
    v
}

fn refs_of(bytes: &[u8], pi: u16) -> (usize, usize) {
    let c = |s: &str| {
        poly_refs(&stream(bytes, s).unwrap_or_default())
            .into_iter()
            .filter(|&x| x == pi)
            .count()
    };
    (c("/Regions6/Data"), c("/ShapeBasedRegions6/Data"))
}

struct Tmp(std::path::PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(tag: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("tr_q121_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn save(t: &Tmp, name: &str, edited: &Board, src: &[u8]) -> Result<Vec<u8>, String> {
    let p = t.0.join(name);
    write_pcbdoc(edited, src, &p).map_err(|e| e.to_string())?;
    Ok(std::fs::read(&p).unwrap())
}

fn sample(t: &Tmp) -> Vec<u8> {
    let p = t.0.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    std::fs::read(p).unwrap()
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// The sample plus one saved pour without a net (polygon index 1) with a one-ring solid fill.
fn with_free_pour(t: &Tmp) -> (Vec<u8>, Vec<Shape>) {
    let bytes0 = sample(t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let outline = Contour::from_points([
        pt(200.0, 600.0),
        pt(600.0, 600.0),
        pt(600.0, 900.0),
        pt(200.0, 900.0),
    ]);
    // pour fill rings are clockwise (as the pour engine makes them)
    let fill = vec![Shape::new(Contour::from_points([
        pt(210.0, 890.0),
        pt(590.0, 890.0),
        pt(590.0, 610.0),
        pt(210.0, 610.0),
    ]))];
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_polygon(
        "FREE_POUR",
        Layer::Copper(0),
        outline,
        None,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().fill = Some(fill.clone());
    let bytes1 = save(t, "one.PcbDoc", &b.build(), &bytes0).unwrap();
    (bytes1, fill)
}

#[test]
fn pour_over_three_states_are_saved_as_measured() {
    let t = tmp("po");
    let bytes0 = sample(&t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let gnd = board.polygons().iter().next().expect("sample pour").id;
    let mut src = bytes0;
    for (state, style, flag) in [
        (PourOver::Nothing, "0", "FALSE"),
        (PourOver::SameNetPolygonsOnly, "2", "FALSE"),
        (PourOver::AllSameNetObjects, "1", "TRUE"),
        (PourOver::Nothing, "0", "FALSE"),
    ] {
        let (cur, _) = read_pcbdoc_bytes("t", &src).unwrap();
        let mut b = BoardBuilder::from_board(cur);
        b.polygon_mut(gnd).unwrap().settings.set_pour_over(state);
        let out =
            save(&t, "po.PcbDoc", &b.build(), &src).unwrap_or_else(|e| panic!("{state:?}: {e}"));
        let rec = &poly_records(&out)[0];
        assert_eq!(key(rec, "POUROVERSTYLE"), Some(style), "{state:?}: {rec}");
        assert_eq!(key(rec, "POUROVER"), Some(flag), "{state:?}: {rec}");
        let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
        assert_eq!(
            back.polygons().iter().next().unwrap().settings.pour_over(),
            state
        );
        src = out;
    }
}

#[test]
fn added_pour_with_the_third_pour_over_state_is_saved() {
    let t = tmp("po_new");
    let bytes0 = sample(&t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let mut s = PourSettings::default();
    s.set_pour_over(PourOver::Nothing);
    b.add_polygon(
        "NEW_POUR",
        Layer::Copper(0),
        Contour::from_points([pt(200.0, 600.0), pt(600.0, 600.0), pt(600.0, 900.0)]),
        None,
        s,
    );
    let out = save(&t, "new.PcbDoc", &b.build(), &bytes0).unwrap();
    let rec = &poly_records(&out)[1];
    assert_eq!(key(rec, "POUROVERSTYLE"), Some("0"), "{rec}");
    assert_eq!(key(rec, "POUROVER"), Some("FALSE"), "{rec}");
    assert_eq!(
        (key(rec, "SHELVED"), key(rec, "RESTORELAYER")),
        (Some("FALSE"), Some("UNKNOWN"))
    );
    let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
    assert_eq!(
        back.polygons().iter().nth(1).unwrap().settings.pour_over(),
        PourOver::Nothing
    );
}

#[test]
fn shelve_keeps_the_region_and_restore_rewrites_it() {
    let t = tmp("shelve");
    let (bytes1, fill) = with_free_pour(&t);
    assert_eq!(refs_of(&bytes1, 1), (1, 1), "fill of the saved pour");
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let id = b1.polygons().iter().nth(1).unwrap().id;
    let layer0 = key(&poly_records(&bytes1)[1], "LAYER").unwrap().to_string();

    // shelve: SHELVED=TRUE, RESTORELAYER = its layer, LAYER kept, poured region kept in both region streams
    let mut b = BoardBuilder::from_board(b1.clone());
    {
        let p = b.polygon_mut(id).unwrap();
        p.shelved = true;
        p.fill = None;
    }
    let bytes2 = save(&t, "shelved.PcbDoc", &b.build(), &bytes1).unwrap();
    let rec = &poly_records(&bytes2)[1];
    assert_eq!(key(rec, "SHELVED"), Some("TRUE"), "{rec}");
    assert_eq!(key(rec, "RESTORELAYER"), Some(layer0.as_str()), "{rec}");
    assert_eq!(key(rec, "LAYER"), Some(layer0.as_str()), "{rec}");
    assert_eq!(
        refs_of(&bytes2, 1),
        (1, 1),
        "RefEDA keeps the region of a shelved pour"
    );
    let (b2, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
    let q = b2.polygons().iter().nth(1).unwrap().clone();
    assert!(
        q.shelved && q.fill.is_none(),
        "a shelved pour reads back without copper"
    );
    // the other pour is untouched
    assert_eq!(
        b2.polygons().iter().next().unwrap(),
        b1.polygons().iter().next().unwrap()
    );

    // restore with the copper poured again: not shelved, the kept region replaced (not doubled)
    let mut b = BoardBuilder::from_board(b2.clone());
    {
        let p = b.polygon_mut(q.id).unwrap();
        p.shelved = false;
        p.fill = Some(fill.clone());
    }
    let bytes3 = save(&t, "restored.PcbDoc", &b.build(), &bytes2).unwrap();
    let rec = &poly_records(&bytes3)[1];
    assert_eq!(
        (key(rec, "SHELVED"), key(rec, "RESTORELAYER")),
        (Some("FALSE"), Some("UNKNOWN")),
        "{rec}"
    );
    assert_eq!(key(rec, "RESTORENET"), Some(""), "{rec}");
    assert_eq!(refs_of(&bytes3, 1), (1, 1));
    let (b3, _) = read_pcbdoc_bytes("t", &bytes3).unwrap();
    assert!(!b3.polygons().iter().nth(1).unwrap().shelved);
    assert_eq!(b3.polygons().iter().nth(1).unwrap().fill, Some(fill));

    // restore without pouring: the kept region leaves the file, so it does not come back as copper
    let mut b = BoardBuilder::from_board(b2);
    b.polygon_mut(q.id).unwrap().shelved = false;
    let bytes4 = save(&t, "restored_unpoured.PcbDoc", &b.build(), &bytes2).unwrap();
    assert_eq!(refs_of(&bytes4, 1), (0, 0));
    let (b4, _) = read_pcbdoc_bytes("t", &bytes4).unwrap();
    assert!(
        !b4.polygons().iter().nth(1).unwrap().shelved
            && b4.polygons().iter().nth(1).unwrap().fill.is_none()
    );
}

#[test]
fn added_shelved_pour_is_saved() {
    let t = tmp("shelve_new");
    let bytes0 = sample(&t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_polygon(
        "SHELVED_POUR",
        Layer::Copper(0),
        Contour::from_points([pt(200.0, 600.0), pt(600.0, 600.0), pt(600.0, 900.0)]),
        None,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().shelved = true;
    let out = save(&t, "new.PcbDoc", &b.build(), &bytes0).unwrap();
    let rec = &poly_records(&out)[1];
    assert_eq!(key(rec, "SHELVED"), Some("TRUE"), "{rec}");
    assert_eq!(key(rec, "RESTORELAYER"), key(rec, "LAYER"), "{rec}");
    let (back, _) = read_pcbdoc_bytes("t", &out).unwrap();
    assert!(
        back.polygons().iter().nth(1).unwrap().shelved
            && back.polygons().iter().nth(1).unwrap().fill.is_none()
    );
}

/// The keys of a shelve in record order.
fn shelve_keys(rec: &str) -> String {
    rec.split('|')
        .filter(|kv| kv.starts_with("SHELVED=") || kv.starts_with("RESTORE"))
        .collect::<Vec<_>>()
        .join("|")
}

/// The sample with its GND pour shelved and saved.
fn shelved_gnd(t: &Tmp) -> (Vec<u8>, Vec<u8>, tr_model::PolygonId) {
    let bytes0 = sample(t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let id = board.polygons().iter().next().unwrap().id;
    assert!(
        board.polygon(id).unwrap().net.is_some(),
        "the pour has a net"
    );
    let mut b = BoardBuilder::from_board(board);
    let p = b.polygon_mut(id).unwrap();
    p.shelved = true;
    p.fill = None;
    let bytes1 = save(t, "shelved.PcbDoc", &b.build(), &bytes0).unwrap();
    (bytes0, bytes1, id)
}

#[test]
fn shelved_pour_with_a_net_keeps_the_name_of_its_net() {
    let t = tmp("shelve_net");
    let (bytes0, bytes1, id) = shelved_gnd(&t);
    let (r0, r1) = (&poly_records(&bytes0)[0], &poly_records(&bytes1)[0]);
    let layer = key(r0, "LAYER").unwrap();
    assert_eq!(
        shelve_keys(r1),
        format!("SHELVED=TRUE|RESTORELAYER={layer}|RESTORENET=GND"),
        "{r1}"
    );
    assert_eq!(key(r1, "NET"), key(r0, "NET"), "the index stays");
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let q = b1.polygon(id).unwrap();
    assert!(q.shelved && q.fill.is_none() && q.net.is_some());

    // another edit of the board leaves the record alone
    let mut b = BoardBuilder::from_board(b1.clone());
    let other = b1.nets().iter().find(|n| Some(n.id) != q.net).unwrap().id;
    b.net_mut(other).unwrap().name = "OTHER".into();
    let bytes2 = save(&t, "other.PcbDoc", &b.build(), &bytes1).unwrap();
    assert_eq!(&poly_records(&bytes2)[0], r1);

    // restored: not shelved, no net name to restore
    let mut b = BoardBuilder::from_board(b1.clone());
    b.polygon_mut(id).unwrap().shelved = false;
    let bytes3 = save(&t, "restored.PcbDoc", &b.build(), &bytes1).unwrap();
    let r3 = &poly_records(&bytes3)[0];
    assert_eq!(
        shelve_keys(r3),
        "SHELVED=FALSE|RESTORELAYER=UNKNOWN|RESTORENET="
    );
    assert_eq!(key(r3, "NET"), key(r0, "NET"));
}

#[test]
fn a_shelved_pour_follows_its_renamed_or_changed_net_and_layer() {
    let t = tmp("shelve_rename");
    let (_, bytes1, id) = shelved_gnd(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let net = b1.polygon(id).unwrap().net.unwrap();
    // the net renamed, the pour untouched; é is one byte of the file's code page
    let mut b = BoardBuilder::from_board(b1.clone());
    b.net_mut(net).unwrap().name = "MASSÉ".into();
    let bytes2 = save(&t, "renamed.PcbDoc", &b.build(), &bytes1).unwrap();
    let d = stream(&bytes2, "/Polygons6/Data").unwrap();
    let want = b"|RESTORENET=MASS\xC9";
    let at = d.windows(want.len()).position(|w| w == want);
    let end = at.expect("the new name") + want.len();
    assert!(matches!(d[end], b'|' | 0), "the whole name");

    // another net given to the shelved pour: index and name; no net: neither
    let other = b1.nets().iter().find(|n| n.id != net).unwrap().clone();
    for n in [Some(other.id), None] {
        let mut b = BoardBuilder::from_board(b1.clone());
        b.polygon_mut(id).unwrap().net = n;
        let out = save(&t, "net.PcbDoc", &b.build(), &bytes1).unwrap();
        let rec = &poly_records(&out)[0];
        let name = n.map_or("", |_| other.name.as_str());
        assert_eq!(key(rec, "RESTORENET"), Some(name), "{rec}");
        assert_eq!(key(rec, "NET").is_some(), n.is_some(), "{rec}");
    }

    // moved to the top layer while shelved: both layer keys follow
    let mut b = BoardBuilder::from_board(b1.clone());
    b.polygon_mut(id).unwrap().layer = Layer::Copper(0);
    let out = save(&t, "layer.PcbDoc", &b.build(), &bytes1).unwrap();
    let rec = &poly_records(&out)[0];
    assert_eq!(key(rec, "RESTORELAYER"), Some("TOP"), "{rec}");
    assert_eq!(key(rec, "LAYER"), Some("TOP"), "{rec}");
}

#[test]
fn added_shelved_pour_with_a_net_beside_a_deleted_one_is_saved() {
    let t = tmp("shelve_add");
    let (bytes1, _) = with_free_pour(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let gnd = b1.polygons().iter().next().unwrap().clone();
    let free = b1.polygons().iter().nth(1).unwrap().id;
    let mut b = BoardBuilder::from_board(b1);
    b.remove(free);
    let id = b.add_polygon(
        "SHELVED_POUR",
        Layer::Copper(0),
        Contour::from_points([pt(200.0, 600.0), pt(600.0, 600.0), pt(600.0, 900.0)]),
        gnd.net,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().shelved = true;
    let out = save(&t, "new.PcbDoc", &b.build(), &bytes1).unwrap();
    let recs = poly_records(&out);
    assert_eq!(recs.len(), 2);
    assert_eq!(
        shelve_keys(&recs[1]),
        "SHELVED=TRUE|RESTORELAYER=TOP|RESTORENET=GND"
    );
    assert_ne!(key(&recs[0], "SHELVED"), Some("TRUE"), "{}", recs[0]);
}

/// Shelved together with a new layer, a new net or both in one save: the record is the one of the same change saved
/// in two steps, the old copper leaves both region streams, and nothing else of the board changes.
#[test]
fn a_pour_shelved_together_with_a_new_layer_or_net_is_saved() {
    let t = tmp("shelve_moved");
    let (bytes1, fill) = with_free_pour(&t);
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let id = b1.polygons().iter().nth(1).unwrap().id;
    let gnd = b1.nets().iter().find(|n| n.name == "GND").unwrap().id;
    let other = b1.nets().iter().find(|n| n.id != gnd).unwrap().id;
    let bottom = b1.polygons().iter().next().unwrap().layer;
    let top = Layer::Copper(0);
    assert_ne!(bottom, top);
    let edit = |b: &Board, f: &dyn Fn(&mut tr_model::Polygon)| {
        let mut b = BoardBuilder::from_board(b.clone());
        f(b.polygon_mut(id).unwrap());
        b.build()
    };
    let shelve = |p: &mut tr_model::Polygon| {
        p.shelved = true;
        p.fill = None;
    };
    for (layer, net) in [
        (bottom, None),
        (top, Some(gnd)),
        (bottom, Some(gnd)),
        (top, Some(other)),
    ] {
        let what = format!("{layer:?} {net:?}");
        let change = |p: &mut tr_model::Polygon| {
            p.layer = layer;
            p.net = net;
            p.fill = None;
        };
        let at_once = edit(&edit(&b1, &change), &shelve);
        let bytes2 = save(&t, "once.PcbDoc", &at_once, &bytes1).unwrap();
        let step = save(&t, "step.PcbDoc", &edit(&b1, &change), &bytes1).unwrap();
        let (b, _) = read_pcbdoc_bytes("t", &step).unwrap();
        let two_steps = save(&t, "steps.PcbDoc", &edit(&b, &shelve), &step).unwrap();
        assert_eq!(poly_records(&bytes2), poly_records(&two_steps), "{what}");
        let rec = &poly_records(&bytes2)[1];
        let want = if layer == top { "TOP" } else { "BOTTOM" };
        assert_eq!(key(rec, "LAYER"), Some(want), "{rec}");
        assert_eq!(key(rec, "RESTORELAYER"), Some(want), "{rec}");
        let name = net.map_or("", |n| b1.nets().get(n).unwrap().name.as_str());
        assert_eq!(key(rec, "RESTORENET"), Some(name), "{rec}");
        assert_eq!(refs_of(&bytes2, 1), (0, 0), "{what}: the old copper");
        for s in ["Regions6", "ShapeBasedRegions6"] {
            let s = format!("/{s}/Data");
            assert_eq!(stream(&bytes2, &s), stream(&two_steps, &s), "{what} {s}");
        }
        assert_eq!(refs_of(&bytes2, 0), refs_of(&bytes1, 0), "{what}");
        let (b2, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
        assert!(b2.polygons().iter().eq(at_once.polygons().iter()), "{what}");

        // saved again without a change, then restored with new copper
        let bytes3 = save(&t, "again.PcbDoc", &b2, &bytes2).unwrap();
        assert_eq!(poly_records(&bytes3), poly_records(&bytes2), "{what}");
        let restored = edit(&b2, &|p| {
            p.shelved = false;
            p.fill = Some(fill.clone());
        });
        let bytes4 = save(&t, "restored.PcbDoc", &restored, &bytes3).unwrap();
        assert_eq!(refs_of(&bytes4, 1), (1, 1), "{what}");
        let (b4, _) = read_pcbdoc_bytes("t", &bytes4).unwrap();
        assert!(b4.polygons().iter().eq(restored.polygons().iter()));
    }
}

/// The only pour of a layer moved to a layer where the file has no pour copper: there is no record to copy the form
/// from, so its copper is written like that of a new pour. With a deleted and an added pour in the same save too.
#[test]
fn a_pour_moved_to_a_layer_without_poured_copper_is_saved() {
    let t = tmp("fill_no_tpl");
    let bytes0 = sample(&t);
    let (b0, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let old = b0.polygons().iter().next().unwrap().clone();
    assert!(old.fill.is_some() && old.layer != Layer::Copper(0));
    let (_, fill) = with_free_pour(&t);
    let mut b = BoardBuilder::from_board(b0.clone());
    let q = b.polygon_mut(old.id).unwrap();
    (q.layer, q.fill) = (Layer::Copper(0), Some(fill.clone()));
    let moved = b.build();
    let bytes1 = save(&t, "moved.PcbDoc", &moved, &bytes0).unwrap();
    assert_eq!(refs_of(&bytes1, 0), (1, 1));
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    assert!(b1.polygons().iter().eq(moved.polygons().iter()));
    assert!(b1.regions().iter().eq(b0.regions().iter()));

    // the pour of the bottom layer goes to the top while the one there is deleted and a third is added
    let (bytes2, fill) = with_free_pour(&t);
    let (b2, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
    let ids: Vec<_> = b2.polygons().iter().map(|p| p.id).collect();
    let mut b = BoardBuilder::from_board(b2.clone());
    let q = b.polygon_mut(ids[0]).unwrap();
    (q.layer, q.fill) = (Layer::Copper(0), Some(fill.clone()));
    b.remove(ids[1]).unwrap();
    let c = Contour::from_points([pt(100., 100.), pt(200., 100.), pt(200., 200.)]);
    let s = PourSettings::default();
    let new = b.add_polygon("NEW", Layer::Copper(0), c, None, s);
    b.polygon_mut(new).unwrap().fill = Some(fill.clone());
    let want = b.build();
    let bytes3 = save(&t, "mixed.PcbDoc", &want, &bytes2).unwrap();
    let (b3, _) = read_pcbdoc_bytes("t", &bytes3).unwrap();
    let key = |b: &Board| -> Vec<_> {
        let p = b.polygons().iter();
        p.map(|p| (p.name.clone(), p.layer, p.net, p.fill.clone()))
            .collect()
    };
    assert_eq!(key(&b3), key(&want));
    let bytes4 = save(&t, "again.PcbDoc", &b3, &bytes3).unwrap();
    assert_eq!(poly_records(&bytes4), poly_records(&bytes3));
}
