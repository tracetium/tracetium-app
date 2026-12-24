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
    let flat = shape.flatten(mil(0.5));
    assert_eq!(ring.len(), flat.len());
    assert!(ring.len() > 5, "the arc became chords: {}", ring.len());
    for ((x, y), q) in ring.iter().zip(&flat) {
        assert_eq!(
            (*x as i64, *y as i64),
            (
                tr_model::units::to_refeda(q.x),
                tr_model::units::to_refeda(q.y)
            )
        );
    }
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
