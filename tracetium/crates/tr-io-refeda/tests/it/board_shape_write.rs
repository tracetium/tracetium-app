//! QUEUE Q-043 phase 7 (spec §2.3 / §11a, acceptance 5): an edited board shape is saved – the vertex series of the
//! board record is replaced in place (every other key and the key order stay) and the ring of the one `BoardRegions`
//! record holds the same outline flattened. Synthetic sample.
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

#[test]
fn sample_board_shape_with_an_arc_is_saved_twice() {
    let dir = std::env::temp_dir().join(format!("tr-board-shape-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    let template = std::fs::read(&path).unwrap();
    let (orig, st) = read_pcbdoc_bytes("Demo", &template).unwrap();
    assert_eq!(
        st.board_regions, 1,
        "the sample has the board region record"
    );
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
