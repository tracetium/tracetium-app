//! Q-121 part 1 – a shelved polygon pour and the third Pour Over state are saved by the PcbDoc writer in the form
//! measured in RefEDA (N-051, tests-local/refeda-session/N051_Polygons6.txt): SHELVED=TRUE + RESTORELAYER=<layer>
//! (LAYER unchanged, the poured region stays in the file, the reader gives the pour no copper); not shelved =
//! SHELVED=FALSE + RESTORELAYER=UNKNOWN; Pour Over = POUROVERSTYLE 0 / 1 / 2 with POUROVER=TRUE only for 1.
//! A shelved pour with a net is refused (RESTORENET of a net pour not measured). Synthetic sample.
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

#[test]
fn shelved_pour_with_a_net_is_refused_with_a_sentence() {
    let t = tmp("shelve_net");
    let bytes0 = sample(&t);
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let gnd = board.polygons().iter().next().unwrap();
    assert!(gnd.net.is_some(), "the sample pour has a net");
    let mut b = BoardBuilder::from_board(board.clone());
    {
        let p = b.polygon_mut(gnd.id).unwrap();
        p.shelved = true;
        p.fill = None;
    }
    let e = save(&t, "x.PcbDoc", &b.build(), &bytes0).expect_err("not measured");
    assert!(e.contains("shelved polygon pour with a net"), "{e}");
}
