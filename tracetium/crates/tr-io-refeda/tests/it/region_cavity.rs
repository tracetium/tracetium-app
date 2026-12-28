//! Q-143 – region storage measured in RefEDA 26 (refeda-session Item 6h): a Cavity region is `KIND=4` with its depth in
//! `CAVITYHEIGHT=<v>mil` (on a signal or a mechanical layer); a region with a straight outline is not
//! shape-based (`ISSHAPEBASED=FALSE` in both streams), with or without holes, the head's u16 at 14..16 holds the hole
//! count and every hole is a plain point list. An arc outline is shape-based with holes too (measured, Q-520). Save → reopen on the synthetic sample.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, ArcEdge, BoardBuilder, Contour, Layer, Point, RegionKind, Shape, Vertex};

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut s = c.open_stream(name).unwrap();
    let mut v = Vec::new();
    s.read_to_end(&mut v).unwrap();
    v
}

/// The last record of a binary region stream: (head u16 hole count, props text).
fn last_region(d: &[u8]) -> (u16, String) {
    let (mut o, mut last) = (0usize, None);
    while o + 5 <= d.len() {
        let n = u32::from_le_bytes(d[o + 1..o + 5].try_into().unwrap()) as usize;
        last = Some(o);
        o += 5 + n;
    }
    let r = &d[last.unwrap() + 5..];
    let holes = u16::from_le_bytes([r[14], r[15]]);
    let pl = u32::from_le_bytes(r[18..22].try_into().unwrap()) as usize;
    (holes, String::from_utf8_lossy(&r[22..22 + pl]).into_owned())
}

fn square(x0: f64, y0: f64, s: f64) -> Contour {
    let p = |x: f64, y: f64| Point::new(mil(x0 + x), mil(y0 + y));
    Contour::from_points([p(0.0, 0.0), p(0.0, s), p(s, s), p(s, 0.0)])
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr_q143_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn cavity_region_is_kind_4_with_its_height_and_round_trips() {
    let dir = tmp("cav");
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let top = b.add_region(
        Layer::Copper(0),
        Shape::new(square(100.0, 100.0, 300.0)),
        RegionKind::Cavity,
        None,
    );
    b.region_mut(top).unwrap().cavity_height = mil(12.5);
    let mech = b.add_region(
        Layer::Mechanical(1),
        Shape::new(square(600.0, 100.0, 200.0)),
        RegionKind::Cavity,
        None,
    );
    b.region_mut(mech).unwrap().cavity_height = mil(20.0);
    let edited = b.build();
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&edited, &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    for st in ["/Regions6/Data", "/ShapeBasedRegions6/Data"] {
        let t = String::from_utf8_lossy(&stream(&bytes1, st)).into_owned();
        assert_eq!(t.matches("|KIND=4|").count(), 2, "{st}");
        assert_eq!(t.matches("|CAVITYHEIGHT=12.5mil").count(), 1, "{st}");
        assert_eq!(t.matches("|CAVITYHEIGHT=20mil").count(), 1, "{st}");
        assert!(t.contains("V7_LAYER=MECHANICAL1|"), "{st}");
    }
    let (back, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let cav = |b: &tr_model::Board| -> Vec<(Layer, tr_model::Coord)> {
        let mut v: Vec<_> = b
            .regions()
            .iter()
            .filter(|r| r.kind == RegionKind::Cavity)
            .map(|r| (r.layer, r.cavity_height))
            .collect();
        v.sort_by_key(|x| x.1);
        v
    };
    assert_eq!(
        cav(&back),
        vec![
            (Layer::Copper(0), mil(12.5)),
            (Layer::Mechanical(1), mil(20.0))
        ]
    );
    // a changed Cavity Height replaces the record; the new depth reads back (the last region: a replaced record is
    // written at the end of the streams)
    let mut b2 = BoardBuilder::from_board(back.clone());
    let rid = back.regions().iter().last().unwrap().id;
    assert_eq!(back.region(rid).unwrap().layer, Layer::Mechanical(1));
    b2.region_mut(rid).unwrap().cavity_height = mil(7.25);
    let p2 = dir.join("two.PcbDoc");
    write_pcbdoc(&b2.build(), &bytes1, &p2).unwrap();
    let (back2, _) = read_pcbdoc_bytes("t", &std::fs::read(&p2).unwrap()).unwrap();
    assert_eq!(
        cav(&back2),
        vec![
            (Layer::Mechanical(1), mil(7.25)),
            (Layer::Copper(0), mil(12.5))
        ]
    );
    // re-kinded to copper: KIND=0 and the reader gives it no depth
    let mut b3 = BoardBuilder::from_board(back2.clone());
    let rid = back2.regions().iter().last().unwrap().id;
    // (the editor's Kind change clears the depth too – `tr_ui::pour_edit::set_region_kind`)
    let x = b3.region_mut(rid).unwrap();
    (x.kind, x.cavity_height) = (RegionKind::Copper, 0);
    let p3 = dir.join("three.PcbDoc");
    write_pcbdoc(&b3.build(), &std::fs::read(&p2).unwrap(), &p3).unwrap();
    let (back3, _) = read_pcbdoc_bytes("t", &std::fs::read(&p3).unwrap()).unwrap();
    assert_eq!(cav(&back3), vec![(Layer::Copper(0), mil(12.5))]);
    assert_eq!(back3.regions().iter().last().unwrap().cavity_height, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn holes_are_counted_in_the_head_of_a_straight_and_of_a_round_region() {
    let dir = tmp("hole");
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    // a straight 600 mil square with two 100 mil square holes: head count 2, not shape-based, holes read back
    let mut sh = Shape::new(square(100.0, 100.0, 600.0));
    sh.holes.push(square(200.0, 200.0, 100.0).ccw());
    sh.holes.push(square(450.0, 450.0, 100.0).ccw());
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_region(Layer::Copper(0), sh.clone(), RegionKind::Copper, None);
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&b.build(), &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    for st in ["/Regions6/Data", "/ShapeBasedRegions6/Data"] {
        let (holes, props) = last_region(&stream(&bytes1, st));
        assert_eq!(holes, 2, "{st}: head hole count");
        assert!(props.contains("|ISSHAPEBASED=FALSE"), "{st}: {props}");
    }
    let (back, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let r = back.regions().iter().last().unwrap();
    assert_eq!(r.shape.holes.len(), 2);
    let area = |c: &Contour| c.signed_area().abs();
    assert_eq!(area(&r.shape.holes[0]), area(&square(0.0, 0.0, 100.0)));
    // the same with a half-circle right end: shape-based, the holes counted in both streams
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let outer = Contour {
        vertices: vec![
            Vertex::line(p(100.0, 700.0)),
            Vertex::line(p(700.0, 700.0)),
            Vertex {
                p: p(700.0, 100.0),
                arc: Some(ArcEdge {
                    center: p(700.0, 400.0),
                    ccw: true,
                }),
            },
            Vertex::line(p(100.0, 100.0)),
        ],
    }
    .cw();
    assert!(outer.has_arcs());
    let mut sh2 = Shape::new(outer);
    sh2.holes = sh.holes.clone();
    let mut b2 = BoardBuilder::from_board(board);
    b2.add_region(Layer::Copper(0), sh2.clone(), RegionKind::Copper, None);
    let p2 = dir.join("two.PcbDoc");
    write_pcbdoc(&b2.build(), &bytes0, &p2).unwrap();
    let bytes2 = std::fs::read(&p2).unwrap();
    for st in ["/Regions6/Data", "/ShapeBasedRegions6/Data"] {
        let (holes, props) = last_region(&stream(&bytes2, st));
        assert_eq!(holes, 2, "{st}: head hole count");
        assert!(props.contains("|ISSHAPEBASED=TRUE"), "{st}: {props}");
    }
    let (back, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
    assert_eq!(back.regions().iter().last().unwrap().shape, sh2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-318: a replaced free region that is not the last one (Kind / Cavity Height / reshape) is written at the end of
/// both region streams; the save's self-check expects it there and the save succeeds – also together with a new
/// region added in the same save.
#[test]
fn replacing_a_region_that_is_not_the_last_one_saves() {
    let dir = tmp("q318");
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let first = b.add_region(
        Layer::Copper(0),
        Shape::new(square(100.0, 100.0, 300.0)),
        RegionKind::Cavity,
        None,
    );
    b.region_mut(first).unwrap().cavity_height = mil(12.5);
    b.add_region(
        Layer::Copper(0),
        Shape::new(square(600.0, 100.0, 200.0)),
        RegionKind::Copper,
        None,
    );
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&b.build(), &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    let kinds = |b: &tr_model::Board| -> Vec<(RegionKind, tr_model::Coord)> {
        b.regions()
            .iter()
            .map(|r| (r.kind, r.cavity_height))
            .collect()
    };
    assert_eq!(
        kinds(&back),
        vec![(RegionKind::Cavity, mil(12.5)), (RegionKind::Copper, 0)]
    );
    // re-kind the FIRST of the two: the replaced record goes to the end of the streams
    let mut b2 = BoardBuilder::from_board(back.clone());
    let rid = back.regions().iter().next().unwrap().id;
    let x = b2.region_mut(rid).unwrap();
    (x.kind, x.cavity_height) = (RegionKind::Copper, 0);
    let p2 = dir.join("two.PcbDoc");
    write_pcbdoc(&b2.build(), &bytes1, &p2).unwrap();
    let bytes2 = std::fs::read(&p2).unwrap();
    let (back2, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
    assert_eq!(
        kinds(&back2),
        vec![(RegionKind::Copper, 0), (RegionKind::Copper, 0)]
    );
    // the re-kinded region now reads back last, with its outline
    assert_eq!(
        back2.regions().iter().last().unwrap().shape,
        Shape::new(square(100.0, 100.0, 300.0))
    );
    // a changed Cavity Height of the first + a reshape of the second + a new region, all in one save
    let mut b3 = BoardBuilder::from_board(back2.clone());
    let mut ids = back2.regions().iter().map(|r| r.id);
    let (r0, r1) = (ids.next().unwrap(), ids.next().unwrap());
    let x = b3.region_mut(r1).unwrap();
    (x.kind, x.cavity_height) = (RegionKind::Cavity, mil(3.0));
    b3.region_mut(r0).unwrap().shape = Shape::new(square(600.0, 100.0, 250.0));
    b3.add_region(
        Layer::Copper(0),
        Shape::new(square(1000.0, 100.0, 100.0)),
        RegionKind::Copper,
        None,
    );
    let p3 = dir.join("three.PcbDoc");
    write_pcbdoc(&b3.build(), &bytes2, &p3).unwrap();
    let (back3, _) = read_pcbdoc_bytes("t", &std::fs::read(&p3).unwrap()).unwrap();
    let mut got: Vec<_> = back3
        .regions()
        .iter()
        .map(|r| (r.shape.clone(), r.kind, r.cavity_height))
        .collect();
    got.sort_by_key(|x| x.0.outer.vertices[0].p.x);
    let mut want = vec![
        (
            Shape::new(square(100.0, 100.0, 300.0)),
            RegionKind::Cavity,
            mil(3.0),
        ),
        (
            Shape::new(square(600.0, 100.0, 250.0)),
            RegionKind::Copper,
            0,
        ),
        (
            Shape::new(square(1000.0, 100.0, 100.0)),
            RegionKind::Copper,
            0,
        ),
    ];
    want.sort_by_key(|x| x.0.outer.vertices[0].p.x);
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&dir);
}
