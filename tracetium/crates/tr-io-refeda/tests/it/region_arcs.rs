//! Q-109 phase A – true arcs in free regions. A region whose outer ring has arc edges is stored with
//! `ISSHAPEBASED=TRUE`: the shape vertices (arc centre, radius, start / end angle) in `ShapeBasedRegions6`, the outline
//! flattened in `Regions6` (the corpus form); the reader takes the arcs back from the shape-based copy. Add, move and
//! re-kind on the synthetic sample; save → reopen equal.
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

/// A 400 × 300 mil slot with two half-circle ends, clockwise (the orientation region records store).
fn slot(x0: f64, y0: f64) -> Contour {
    let pt = |x: f64, y: f64| Point::new(mil(x0 + x), mil(y0 + y));
    Contour {
        vertices: vec![
            Vertex::line(pt(150.0, 300.0)),
            Vertex::line(pt(450.0, 300.0)),
            Vertex {
                p: pt(450.0, 0.0),
                arc: Some(ArcEdge {
                    center: pt(450.0, 150.0),
                    ccw: true,
                }),
            },
            Vertex::line(pt(150.0, 0.0)),
        ],
    }
    .cw()
}

#[test]
fn region_with_arcs_round_trips_as_shape_based() {
    let dir = std::env::temp_dir().join(format!("tr_regarc_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let n0 = board.regions().len();
    let mut outer = slot(100.0, 100.0);
    // a second arc, clockwise traversal of a ccw-stored arc and vice versa are both covered: make the left end round
    let k = outer
        .vertices
        .iter()
        .position(|v| {
            v.p == Point::new(mil(250.0), mil(400.0)) || v.p == Point::new(mil(250.0), mil(100.0))
        })
        .unwrap();
    let c = Point::new(mil(250.0), mil(250.0));
    outer.vertices[k].arc = Some(ArcEdge {
        center: c,
        ccw: false,
    });
    let mut b = BoardBuilder::from_board(board.clone());
    let id = b.add_region(
        Layer::Copper(0),
        Shape::new(outer.clone()),
        RegionKind::Copper,
        None,
    );
    let edited = b.build();
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&edited, &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    assert_eq!(back.regions().len(), n0 + 1);
    let r = back.regions().iter().last().unwrap();
    assert_eq!(
        r.shape.outer, outer,
        "arcs read back from the shape-based copy"
    );
    assert!(r.shape.outer.has_arcs());
    // both streams say TRUE; Regions6 holds the flattened outline (more points than the 4 shape vertices)
    for st in ["/Regions6/Data", "/ShapeBasedRegions6/Data"] {
        let d = stream(&bytes1, st);
        let t = String::from_utf8_lossy(&d);
        assert_eq!(t.matches("ISSHAPEBASED=TRUE").count(), 1, "{st}");
    }
    let d = stream(&bytes1, "/Regions6/Data");
    let at = String::from_utf8_lossy(&d)
        .rfind("ISSHAPEBASED=TRUE")
        .unwrap();
    let ring = d[at..].iter().position(|&c| c == 0).unwrap() + at + 1;
    let n = u32::from_le_bytes(d[ring..ring + 4].try_into().unwrap());
    assert!(n > 20, "flattened outline: {n} points");
    // a plain move shifts the arc centres too
    let mut b2 = BoardBuilder::from_board(back.clone());
    b2.translate(r.id, Point::new(mil(50.0), mil(-25.0)));
    let moved = b2.build();
    let p2 = dir.join("two.PcbDoc");
    write_pcbdoc(&moved, &bytes1, &p2).unwrap();
    let (back2, _) = read_pcbdoc_bytes("t", &std::fs::read(&p2).unwrap()).unwrap();
    assert_eq!(
        back2.regions().iter().last().unwrap().shape.outer,
        moved.regions().iter().last().unwrap().shape.outer
    );
    // re-kinded to a polygon cutout: the record is replaced and keeps its arcs
    let mut b3 = BoardBuilder::from_board(back2.clone());
    let rid = back2.regions().iter().last().unwrap().id;
    b3.region_mut(rid).unwrap().kind = RegionKind::PolygonCutout;
    let rek = b3.build();
    let p3 = dir.join("three.PcbDoc");
    write_pcbdoc(&rek, &std::fs::read(&p2).unwrap(), &p3).unwrap();
    let (back3, _) = read_pcbdoc_bytes("t", &std::fs::read(&p3).unwrap()).unwrap();
    let r3 = back3.regions().iter().last().unwrap();
    assert_eq!(r3.kind, RegionKind::PolygonCutout);
    assert_eq!(r3.shape.outer, rek.regions().get(rid).unwrap().shape.outer);
    let _ = id;
    // a hole with an arc edge is refused by name
    let mut b4 = BoardBuilder::from_board(board.clone());
    let mut sh = Shape::new(Contour::from_points([
        Point::new(mil(0.0), mil(0.0)),
        Point::new(mil(0.0), mil(900.0)),
        Point::new(mil(900.0), mil(900.0)),
        Point::new(mil(900.0), mil(0.0)),
    ]));
    sh.holes.push(slot(200.0, 200.0).ccw());
    b4.add_region(Layer::Copper(0), sh, RegionKind::Copper, None);
    let e = write_pcbdoc(&b4.build(), &bytes0, &dir.join("four.PcbDoc")).unwrap_err();
    assert!(e.to_string().contains("hole with arc edges"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The rings of the last region record in `stream`, taken apart by hand: hole count of the head, points of the outer
/// ring (of the shape-based form the arc flags), the hole rings.
type Rings = (u16, usize, Vec<bool>, Vec<Vec<(f64, f64)>>);

fn last_record(data: &[u8], shape_based: bool) -> Rings {
    let long = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let (mut at, mut last) = (0, 0);
    while at < data.len() {
        last = at + 5;
        at += 5 + long(at + 1);
    }
    let r = &data[last..];
    let long = |at: usize| u32::from_le_bytes(r[at..at + 4].try_into().unwrap()) as usize;
    let real = |at: usize| f64::from_le_bytes(r[at..at + 8].try_into().unwrap());
    let holes = u16::from_le_bytes([r[14], r[15]]);
    let mut o = 22 + long(18);
    let n = long(o);
    o += 4;
    let arcs = if shape_based {
        let flags = (0..n).map(|k| r[o + k * 37] != 0).collect();
        o += (n + 1) * 37;
        flags
    } else {
        o += n * 16;
        Vec::new()
    };
    let mut rings = Vec::new();
    while o < r.len() {
        let m = long(o);
        o += 4;
        rings.push(
            (0..m)
                .map(|k| (real(o + k * 16), real(o + k * 16 + 8)))
                .collect(),
        );
        o += m * 16;
    }
    assert_eq!(o, r.len());
    (holes, n, arcs, rings)
}

/// Q-520 (RefEDA 26 measured): a region may have arcs in its outline and holes at once. The arcs stand in
/// `ShapeBasedRegions6`, the hole in both streams – RefEDA loses one that only `Regions6` holds.
#[test]
fn a_region_with_arcs_and_a_hole_keeps_both() {
    let dir = std::env::temp_dir().join(format!("tr_regarchole_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let pt = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let hole = [
        (350.0, 200.0),
        (450.0, 200.0),
        (450.0, 300.0),
        (350.0, 300.0),
    ];
    let mut shape = Shape::new(slot(100.0, 100.0));
    shape
        .holes
        .push(Contour::from_points(hole.map(|(x, y)| pt(x, y))).ccw());
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_region(Layer::Copper(0), shape.clone(), RegionKind::Copper, None);
    let mut edited = b.build();
    let mut save = |edited: &tr_model::Board, d: f64| {
        write_pcbdoc(edited, &bytes, &path).unwrap();
        bytes = std::fs::read(&path).unwrap();
        for (name, shape_based) in [("Regions6", false), ("ShapeBasedRegions6", true)] {
            let data = stream(&bytes, &format!("/{name}/Data"));
            let (count, corners, arcs, rings) = last_record(&data, shape_based);
            assert_eq!((count, rings.len()), (1, 1), "{name}");
            let want = hole.map(|(x, y)| ((x + d) * 1e4, y * 1e4));
            assert!(
                want.iter().all(|q| rings[0].contains(q)),
                "{name}: {rings:?}"
            );
            assert_eq!(rings[0].len(), 4);
            if shape_based {
                assert_eq!(arcs.iter().filter(|a| **a).count(), 1);
            } else {
                assert!(corners > 20, "the outline flattened: {corners}");
            }
        }
        read_pcbdoc_bytes("t", &bytes).unwrap().0
    };
    let back = save(&edited, 0.0);
    let r = back.regions().iter().last().unwrap().clone();
    assert_eq!(r.shape, shape);
    assert!(edited.regions().get(id).is_some());
    // moved in place, then written anew on another layer
    let mut b = BoardBuilder::from_board(back);
    b.translate(r.id, pt(50.0, 0.0));
    edited = b.build();
    let back = save(&edited, 50.0);
    let moved = back.regions().iter().last().unwrap().clone();
    assert_eq!(moved.shape, edited.regions().get(r.id).unwrap().shape);
    let mut b = BoardBuilder::from_board(back);
    b.region_mut(moved.id).unwrap().layer = Layer::Copper(1);
    let back = save(&b.build(), 50.0);
    let last = back.regions().iter().last().unwrap();
    assert_eq!((last.layer, &last.shape), (Layer::Copper(1), &moved.shape));
    let _ = std::fs::remove_dir_all(&dir);
}
