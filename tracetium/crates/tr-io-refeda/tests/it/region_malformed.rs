//! Q-183: a damaged `/Regions6/Data` record (a coordinate that is not a finite 32-bit length, a ring count larger
//! than the record) is rejected by the reader – no panic, no allocation beyond the record – and the rest of the
//! board still opens. Found by the generated stream test of Q-172 (overflow in the region reader).
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Contour, Layer, Point, RegionKind, Shape};

const DATA: &str = "/Regions6/Data";

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut s = c.open_stream(name).unwrap();
    let mut v = Vec::new();
    s.read_to_end(&mut v).unwrap();
    v
}

fn square(x0: f64, y0: f64, s: f64) -> Contour {
    Contour::from_points([
        Point::new(mil(x0), mil(y0)),
        Point::new(mil(x0), mil(y0 + s)),
        Point::new(mil(x0 + s), mil(y0 + s)),
        Point::new(mil(x0 + s), mil(y0)),
    ])
}

/// The sample board plus one free copper region with one hole, saved; its record is the last one of Regions6.
/// Returns (directory, file bytes, region count of the plain sample, offset of that record's body in the stream).
fn board_with_region(tag: &str) -> (std::path::PathBuf, Vec<u8>, usize, usize) {
    let dir = std::env::temp_dir().join(format!("tr_regbad_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    let n0 = board.regions().len();
    let mut b = BoardBuilder::from_board(board);
    // the orientations the record stores: outer clockwise, holes counter-clockwise
    let mut sh = Shape::new(square(100.0, 100.0, 400.0).cw());
    sh.holes.push(square(200.0, 200.0, 100.0).ccw());
    b.add_region(Layer::Copper(0), sh, RegionKind::Copper, None);
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&b.build(), &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    assert_eq!(back.regions().len(), n0 + 1);
    assert_eq!(back.regions().iter().last().unwrap().shape.holes.len(), 1);
    // walk the records: u8 type, u32 length, body
    let d = stream(&bytes1, DATA);
    let mut i = 0;
    let mut last = 0;
    while i + 5 <= d.len() {
        last = i + 5;
        i = last + u32::from_le_bytes(d[i + 1..i + 5].try_into().unwrap()) as usize;
    }
    assert_eq!(i, d.len());
    (dir, bytes1, n0, last)
}

/// Offset (in the stream) of the outer ring's count of the record whose body starts at `body`.
fn outer_ring(d: &[u8], body: usize) -> usize {
    let pl = u32::from_le_bytes(d[body + 18..body + 22].try_into().unwrap()) as usize;
    body + 22 + pl
}

/// Writes `data` as the Regions6 stream of a copy of the file and reads it back.
fn read_patched(dir: &std::path::Path, bytes: &[u8], data: &[u8], name: &str) -> tr_model::Board {
    let f = dir.join(name);
    std::fs::write(&f, bytes).unwrap();
    {
        let mut c = cfb::open_rw(&f).unwrap();
        c.create_stream(DATA).unwrap().write_all(data).unwrap();
        c.flush().unwrap();
    }
    read_pcbdoc_bytes("t", &std::fs::read(&f).unwrap())
        .unwrap()
        .0
}

#[test]
fn region_with_a_coordinate_out_of_range_is_dropped_without_panic() {
    let (dir, bytes, n0, body) = board_with_region("coord");
    let d = stream(&bytes, DATA);
    let ring = outer_ring(&d, body);
    for (k, bad) in [1e300, f64::NAN, f64::INFINITY, -1e12, i32::MAX as f64 + 1.0]
        .into_iter()
        .enumerate()
    {
        // x of the outer ring's second point, then y of its first point
        for at in [ring + 4 + 16, ring + 4 + 8] {
            let mut p = d.clone();
            p[at..at + 8].copy_from_slice(&bad.to_le_bytes());
            let back = read_patched(&dir, &bytes, &p, &format!("c{k}_{at}.PcbDoc"));
            assert_eq!(
                back.regions().len(),
                n0,
                "value {bad} at {at}: region rejected"
            );
        }
    }
    // the largest value that is still a 32-bit length is kept
    let mut p = d.clone();
    p[ring + 4 + 16..ring + 4 + 24].copy_from_slice(&(i32::MAX as f64).to_le_bytes());
    let back = read_patched(&dir, &bytes, &p, "edge.PcbDoc");
    assert_eq!(back.regions().len(), n0 + 1);
}

#[test]
fn ring_counts_larger_than_the_record_allocate_nothing() {
    let (dir, bytes, n0, body) = board_with_region("count");
    let d = stream(&bytes, DATA);
    let ring = outer_ring(&d, body);
    let n_outer = u32::from_le_bytes(d[ring..ring + 4].try_into().unwrap()) as usize;
    // outer count: i32::MAX (would ask for 32 GiB before the fix), negative, one more than the record holds
    let room = (d.len() - ring - 4) / 16;
    for (k, n) in [i32::MAX as u32, u32::MAX, 0x8000_0000, room as u32 + 1]
        .into_iter()
        .enumerate()
    {
        let mut p = d.clone();
        p[ring..ring + 4].copy_from_slice(&n.to_le_bytes());
        let back = read_patched(&dir, &bytes, &p, &format!("n{k}.PcbDoc"));
        assert_eq!(
            back.regions().len(),
            n0,
            "outer count {n:#x}: region rejected"
        );
    }
    let plain = read_patched(&dir, &bytes, &d, "plain.PcbDoc");
    let outer0 = plain.regions().iter().last().unwrap().shape.outer.clone();
    // the hole ring's count damaged: the region stays, without that hole
    let hole = ring + 4 + 16 * n_outer;
    for (k, n) in [i32::MAX as u32, u32::MAX].into_iter().enumerate() {
        let mut p = d.clone();
        p[hole..hole + 4].copy_from_slice(&n.to_le_bytes());
        let back = read_patched(&dir, &bytes, &p, &format!("h{k}.PcbDoc"));
        assert_eq!(back.regions().len(), n0 + 1);
        let r = back.regions().iter().last().unwrap();
        assert_eq!(r.shape.outer, outer0);
        assert!(r.shape.holes.is_empty(), "hole count {n:#x}: hole dropped");
    }
    // trailing bytes that announce one more ring than the record holds: ignored, the real hole is kept
    let mut p = d.clone();
    p.extend_from_slice(&(i32::MAX as u32).to_le_bytes());
    let len = (p.len() - body) as u32;
    p[body - 4..body].copy_from_slice(&len.to_le_bytes());
    let back = read_patched(&dir, &bytes, &p, "tail.PcbDoc");
    assert_eq!(back.regions().len(), n0 + 1);
    assert_eq!(back.regions().iter().last().unwrap().shape.holes.len(), 1);
}
