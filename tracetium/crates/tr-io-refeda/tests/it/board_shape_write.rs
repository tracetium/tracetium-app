//! QUEUE Q-043 phase 7 (spec §2.3 / §11a, acceptance 5): an edited board shape is saved – the vertex series of the
//! board record is replaced in place (every other key and the key order stay) and the ring of the one `BoardRegions`
//! record holds the same outline flattened. Synthetic sample, which has no such record itself (Q-224).
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, ArcEdge, BoardBuilder, Contour, Point, Vertex};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

/// Keys of the board record in file order, the vertex series left out.
fn other_keys(board6: &[u8]) -> Vec<String> {
    let n = u32::from_le_bytes([board6[0], board6[1], board6[2], board6[3]]) as usize;
    String::from_utf8_lossy(&board6[4..4 + n])
        .trim_end_matches('\0')
        .split('|')
        .filter(|kv| !kv.is_empty())
        .filter(|kv| {
            let k = kv.split('=').next().unwrap_or("");
            !["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"]
                .iter()
                .any(|p| {
                    k.strip_prefix(p)
                        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
                })
        })
        .map(str::to_string)
        .collect()
}

/// The ring of the single board region record: its points in file units.
fn region_ring(data: &[u8]) -> Vec<(f64, f64)> {
    let len = u32::from_le_bytes([data[1], data[2], data[3], data[4]]) as usize;
    assert_eq!(data.len(), 5 + len, "one record");
    let body = &data[5..];
    let pl = u32::from_le_bytes([body[18], body[19], body[20], body[21]]) as usize;
    let at = 22 + pl;
    let n = u32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]) as usize;
    assert_eq!(body.len(), at + 4 + 16 * n, "the ring ends the record");
    (0..n)
        .map(|i| {
            let o = at + 4 + 16 * i;
            (
                f64::from_le_bytes(body[o..o + 8].try_into().unwrap()),
                f64::from_le_bytes(body[o + 8..o + 16].try_into().unwrap()),
            )
        })
        .collect()
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// The sample board with one board region record on its outline, as RefEDA writes it.
fn with_region(path: &std::path::Path) -> Vec<u8> {
    let props = b"V7_LAYER=MULTILAYER|NAME=Board Region|KIND=0|ARCRESOLUTION=0.5mil|OBJECTKIND=BoardRegion\0";
    let mut body = vec![0u8; 18];
    body[0] = 74;
    body.extend((props.len() as u32).to_le_bytes());
    body.extend(props);
    let corners = [(0.0, 0.0), (1574.8, 0.0), (1574.8, 1181.1), (0.0, 1181.1)];
    body.extend((corners.len() as u32).to_le_bytes());
    for (x, y) in corners {
        for v in [x, y] {
            body.extend(f64::to_le_bytes(v * 1e4));
        }
    }
    let mut record = vec![11u8];
    record.extend((body.len() as u32).to_le_bytes());
    record.extend(body);
    let mut c = cfb::open_rw(path).unwrap();
    let mut s = c.create_stream("/BoardRegions/Data").unwrap();
    std::io::Write::write_all(&mut s, &record).unwrap();
    drop(s);
    c.flush().unwrap();
    drop(c);
    std::fs::read(path).unwrap()
}

/// RefEDA makes the board region itself when it opens the board; a record without its layer stack gave false
/// violations and no board in 3D there (measured, Q-224). Neither the sample nor a new board has one, also not after
/// the shape was changed and saved.
#[test]
fn boards_made_here_have_no_board_region_record() {
    let dir = std::env::temp_dir().join(format!("tr-board-no-region-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let sample = std::fs::read(&path).unwrap();
    assert_eq!(
        stream(&sample, "/BoardRegions/Header").unwrap(),
        [0, 0, 0, 0]
    );
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    for template in [sample, blank] {
        let (b, st) = read_pcbdoc_bytes("Demo", &template).unwrap();
        assert_eq!(st.board_regions, 0);
        let mut e = BoardBuilder::from_board(b);
        let shape = Contour::from_points([p(0.0, 0.0), p(2000.0, 0.0), p(1000.0, 1500.0)]);
        e.outline(shape.clone());
        write_pcbdoc(&e.build(), &template, &path).unwrap();
        let (back, st) = read_pcbdoc_bytes("Demo", &std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(back.outline(), &shape);
        assert_eq!(st.board_regions, 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sample_board_shape_with_an_arc_is_saved_twice() {
    let dir = std::env::temp_dir().join(format!("tr-board-shape-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    let template = with_region(&path);
    let (orig, st) = read_pcbdoc_bytes("Demo", &template).unwrap();
    assert_eq!(st.board_regions, 1);
    assert_eq!(orig.outline().len(), 4);
    // 2000 × 1500 mil with the top right corner rounded (r = 100 mil)
    let shape = Contour {
        vertices: vec![
            Vertex {
                p: p(0.0, 0.0),
                arc: None,
            },
            Vertex {
                p: p(2000.0, 0.0),
                arc: None,
            },
            Vertex {
                p: p(2000.0, 1400.0),
                arc: Some(ArcEdge {
                    center: p(1900.0, 1400.0),
                    ccw: true,
                }),
            },
            Vertex {
                p: p(1900.0, 1500.0),
                arc: None,
            },
            Vertex {
                p: p(0.0, 1500.0),
                arc: None,
            },
        ],
    };
    let mut b = BoardBuilder::from_board(orig.clone());
    b.outline(shape.clone());
    let edited = b.build();
    let stats = write_pcbdoc(&edited, &template, &path).unwrap();
    assert!(stats.streams.iter().any(|s| s == "Board6/Data"));
    assert!(stats.streams.iter().any(|s| s == "BoardRegions/Data"));
    let saved = std::fs::read(&path).unwrap();
    let (back, st) = read_pcbdoc_bytes("Demo", &saved).unwrap();
    assert_eq!(
        back.outline(),
        &shape,
        "the board record reads back equal, arc included"
    );
    assert_eq!(st.board_regions, 1);
    // every other key of the board record is where it was
    assert_eq!(
        other_keys(&stream(&template, "/Board6/Data").unwrap()),
        other_keys(&stream(&saved, "/Board6/Data").unwrap())
    );
    // the board region: the same outline flattened within its ARCRESOLUTION (0.5 mil), head and properties kept
    let (r0, r1) = (
        stream(&template, "/BoardRegions/Data").unwrap(),
        stream(&saved, "/BoardRegions/Data").unwrap(),
    );
    assert_eq!(region_ring(&r0).len(), 4);
    let ring = region_ring(&r1);
    // the straight corners are kept, the arc (r = 100 mil around 1900, 1400) became a line around it: no point and no
    // edge inside the arc, no point farther out than the resolution (1 file unit for the rounding)
    let units = |x: f64, y: f64| (x * 1e4, y * 1e4);
    let (n, radius) = (ring.len(), 1e6);
    assert_eq!(
        ring[..3],
        [(0.0, 0.0), (2000.0, 0.0), (2000.0, 1400.0)].map(|(x, y)| units(x, y))
    );
    assert_eq!(
        ring[n - 2..],
        [(1900.0, 1500.0), (0.0, 1500.0)].map(|(x, y)| units(x, y))
    );
    assert!(n > 7, "the arc became a line: {n}");
    let from_centre: Vec<(f64, f64)> = ring[2..n - 1]
        .iter()
        .map(|(x, y)| (x - 1.9e7, y - 1.4e7))
        .collect();
    for (x, y) in &from_centre {
        let d = x.hypot(*y);
        assert!((radius - 1.0..=radius + 5001.0).contains(&d), "{d}");
    }
    for e in from_centre.windows(2) {
        let ((x0, y0), (x1, y1)) = (e[0], e[1]);
        let d = (x0 * y1 - x1 * y0).abs() / (x1 - x0).hypot(y1 - y0);
        assert!(d >= radius - 1.0, "an edge inside the arc: {d}");
    }
    let points = ring.iter().map(|(x, y)| (*x as i64, *y as i64));
    let regions = &back.shape().regions;
    assert_eq!(regions.len(), 1, "the reader hands out the region");
    let read = (regions[0].vertices.iter()).map(|v| {
        (
            tr_model::units::to_refeda(v.p.x),
            tr_model::units::to_refeda(v.p.y),
        )
    });
    assert!(points.eq(read));
    let props_end = |d: &[u8]| 5 + 22 + u32::from_le_bytes([d[23], d[24], d[25], d[26]]) as usize;
    assert_eq!(
        r0[5..props_end(&r0)],
        r1[5..props_end(&r1)],
        "head + properties"
    );
    // everything else of the file is untouched: the other objects read back equal
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference(&back, &edited),
        None
    );
    // an unchanged board does not touch either stream
    let stats = write_pcbdoc(&back, &saved, &path).unwrap();
    assert!(!stats
        .streams
        .iter()
        .any(|s| s == "Board6/Data" || s == "BoardRegions/Data"));
}

/// The sample board with its `BoardRegions` stream replaced.
fn sample_with_regions(tag: &str, regions: &[u8]) -> Vec<u8> {
    let name = format!("tr-board-regions-{tag}-{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let mut c = cfb::open_rw(&path).unwrap();
    let mut s = c.create_stream("/BoardRegions/Data").unwrap();
    std::io::Write::write_all(&mut s, regions).unwrap();
    drop(s);
    c.flush().unwrap();
    drop(c);
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}

fn region_record(ring: &[(f64, f64)]) -> Vec<u8> {
    let props = b"V7_LAYER=MULTILAYER|OBJECTKIND=BoardRegion|ARCRESOLUTION=0.5mil\0";
    let mut body = vec![0u8; 18];
    body.extend((props.len() as u32).to_le_bytes());
    body.extend(props);
    body.extend((ring.len() as u32).to_le_bytes());
    for (x, y) in ring {
        body.extend((x * 1e4).to_le_bytes());
        body.extend((y * 1e4).to_le_bytes());
    }
    let mut r = vec![11u8];
    r.extend((body.len() as u32).to_le_bytes());
    r.extend(body);
    r
}

#[test]
fn every_board_region_is_read_and_a_damaged_one_is_reported() {
    let one = region_record(&[(0.0, 0.0), (700.0, 0.0), (700.0, 1100.0)]);
    let two = region_record(&[
        (700.0, 0.0),
        (1500.0, 0.0),
        (1500.0, 1100.0),
        (700.0, 1100.0),
    ]);
    let bytes = sample_with_regions("two", &[one.clone(), two].concat());
    let (b, st) = read_pcbdoc_bytes("Demo", &bytes).unwrap();
    assert_eq!(st.board_regions, 2);
    let corners: Vec<usize> = b.shape().regions.iter().map(Contour::len).collect();
    assert_eq!(corners, [3, 4]);
    assert_eq!(b.shape().regions[1].vertices[1].p, p(1500.0, 0.0));
    assert!(st.skipped.is_empty(), "{:?}", st.skipped);

    // a hole of a region is not read and named; the region itself is used
    let mut holed = one.clone();
    holed[5 + 14] = 1;
    let hole = [(100.0f64, 50.0f64), (200.0, 100.0), (200.0, 50.0)];
    holed.extend((hole.len() as u32).to_le_bytes());
    for (x, y) in hole {
        holed.extend((x * 1e4).to_le_bytes());
        holed.extend((y * 1e4).to_le_bytes());
    }
    let n = (holed.len() - 5) as u32;
    holed[1..5].copy_from_slice(&n.to_le_bytes());
    let (b, st) = read_pcbdoc_bytes("Demo", &sample_with_regions("hole", &holed)).unwrap();
    assert_eq!(b.shape().regions.len(), 1);
    assert_eq!(b.shape().regions[0].len(), 3);
    assert_eq!(st.skipped, ["hole in a board region (not read)"]);

    let count_at = one.len() - 3 * 16 - 4;
    let with = |at: usize, bytes: &[u8]| {
        let mut r = one.clone();
        r[at..at + bytes.len()].copy_from_slice(bytes);
        r
    };
    for (what, record) in [
        ("a count larger than the record", with(count_at, &[0xff; 4])),
        (
            "no area",
            region_record(&[(0.0, 0.0), (700.0, 0.0), (300.0, 0.0)]),
        ),
        ("too few corners", with(count_at, &2u32.to_le_bytes())),
        ("no number", with(count_at + 4, &f64::NAN.to_le_bytes())),
        (
            "beyond the range",
            with(count_at + 4, &1e300f64.to_le_bytes()),
        ),
        (
            "a length of the properties beyond the record",
            with(5 + 18, &[0xff; 4]),
        ),
        ("cut off", one[..one.len() - 9].to_vec()),
    ] {
        let bytes = sample_with_regions("bad", &[one.clone(), record].concat());
        let (b, st) = read_pcbdoc_bytes("Demo", &bytes).unwrap();
        assert!(b.shape().regions.is_empty(), "{what}: none is used");
        assert_eq!(b.outline().len(), 4, "{what}");
        let said = st.skipped.iter().any(|s| s.contains("board regions"));
        assert!(said, "{what}: {:?}", st.skipped);
    }
    // a second record that is cut off, down to one byte of its head, and one that says it is longer than it is
    let mut long = one.clone();
    long[1] += 1;
    let mut cut: Vec<Vec<u8>> = [1, 4, 5, 20, one.len() - 1]
        .map(|n| [&one[..], &one[..n]].concat())
        .to_vec();
    cut.push([one.clone(), long].concat());
    for data in cut {
        let bytes = sample_with_regions("cut", &data);
        let (b, st) = read_pcbdoc_bytes("Demo", &bytes).unwrap();
        assert!(b.shape().regions.is_empty(), "{} bytes", data.len());
        assert_eq!(
            st.skipped,
            ["board regions (malformed; the board outline is used)"],
            "{} bytes",
            data.len()
        );
    }
    // two regions that together are wider than the rule check can join (over a metre)
    let apart = region_record(&[(50_000.0, 0.0), (50_700.0, 0.0), (50_700.0, 1100.0)]);
    let bytes = sample_with_regions("wide", &[one, apart].concat());
    let (b, st) = read_pcbdoc_bytes("Demo", &bytes).unwrap();
    assert!(b.shape().regions.is_empty());
    assert!(st.skipped[0].contains("over 1 m wide"), "{:?}", st.skipped);
}

/// A changed outline is not saved into a file whose only board region record is cut off, and the message says why.
#[test]
fn a_damaged_board_region_refuses_a_changed_outline_by_name() {
    let one = region_record(&[(0.0, 0.0), (700.0, 0.0), (700.0, 1100.0)]);
    for n in [1, 4, 20, one.len() - 1] {
        let template = sample_with_regions("damaged", &one[..n]);
        let (orig, _) = read_pcbdoc_bytes("Demo", &template).unwrap();
        let outline = orig.outline().translated(p(10.0, 0.0));
        let mut b = BoardBuilder::from_board(orig);
        b.outline(outline);
        let name = format!("tr-board-damaged-{n}-{}.PcbDoc", std::process::id());
        let path = std::env::temp_dir().join(name);
        let e = write_pcbdoc(&b.build(), &template, &path).unwrap_err();
        let said = e
            .to_string()
            .contains("board region record of the file is damaged");
        assert!(said, "{n} bytes: {e}");
        assert!(!path.exists());
    }
}

/// With more than one board region a changed outline cannot be saved – also one that was drawn back to what it was:
/// the regions of the file are not the shape any more and would come back after opening.
#[test]
fn an_outline_drawn_back_is_refused_with_more_than_one_region() {
    let part = |x: f64| region_record(&[(x, 0.0), (x + 700.0, 0.0), (x + 700.0, 1100.0)]);
    for n in [2, 3] {
        let data: Vec<u8> = (0..n).flat_map(|k| part(700.0 * f64::from(k))).collect();
        let template = sample_with_regions("many", &data);
        let (orig, _) = read_pcbdoc_bytes("Demo", &template).unwrap();
        let name = format!("tr-board-many-{n}-{}.PcbDoc", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, &template).unwrap();
        // nothing drawn: saved, the regions stay
        write_pcbdoc(&orig, &template, &path).unwrap();
        let kept = read_pcbdoc_bytes("Demo", &std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept.0.shape().regions, orig.shape().regions);
        std::fs::write(&path, &template).unwrap();
        let outline = orig.outline().clone();
        let mut b = BoardBuilder::from_board(orig);
        b.outline(outline.translated(p(10.0, 0.0)));
        b.outline(outline);
        let e = write_pcbdoc(&b.build(), &template, &path).unwrap_err();
        assert!(e.to_string().contains(&format!("{n} board regions")), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), template, "not replaced");
        let _ = std::fs::remove_file(&path);
    }
}

/// The outline is changed and drawn back to what it was: the region of the file, which was another shape, is written
/// anew, so the check after opening measures to the same edge as before saving.
#[test]
fn an_outline_drawn_back_replaces_the_region_that_differed_from_it() {
    let small = region_record(&[(0.0, 0.0), (700.0, 0.0), (700.0, 1100.0)]);
    let template = sample_with_regions("back", &small);
    let (orig, _) = read_pcbdoc_bytes("Demo", &template).unwrap();
    let outline = orig.outline().clone();
    let name = format!("tr-board-redrawn-{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    let saved = |b: &tr_model::Board| {
        let stats = write_pcbdoc(b, &template, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        (stats, read_pcbdoc_bytes("Demo", &bytes).unwrap().0)
    };
    // nothing drawn: the region stays
    let (stats, back) = saved(&orig);
    assert!(!stats.streams.iter().any(|s| s == "BoardRegions/Data"));
    assert_eq!(back.shape().regions, orig.shape().regions);
    let mut b = BoardBuilder::from_board(orig.clone());
    b.outline(outline.translated(p(10.0, 0.0)));
    b.outline(outline.clone());
    let (_, back) = saved(&b.build());
    let _ = std::fs::remove_file(&path);
    assert_eq!(back.outline(), &outline);
    assert_eq!(back.shape().regions, [outline]);
}
