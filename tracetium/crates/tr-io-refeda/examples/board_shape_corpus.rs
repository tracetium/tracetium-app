//! Corpus check of the board shape writer (QUEUE Q-043 phase 7) for the PC, where the corpus lives: every `*.PcbDoc`
//! one folder below the given folder gets its first outline corner moved 40 mil outwards on a TEMP copy, is saved and
//! read back. Prints counts only – no names, no coordinates. Usage: `board_shape_corpus <folder of project folders>`.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Point};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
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

fn main() {
    let root = std::env::args().nth(1).expect("folder of project folders");
    let mut boards = Vec::new();
    for d in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let p = f.path();
            if p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("PcbDoc"))
            {
                boards.push(p);
            }
        }
    }
    boards.sort();
    let (mut ok, mut skipped, mut failed) = (0, 0, 0);
    for (k, src) in boards.iter().enumerate() {
        let template = std::fs::read(src).unwrap();
        let (orig, st) = match read_pcbdoc_bytes("board", &template) {
            Ok(x) => x,
            Err(_) => {
                println!("board {k}: not read");
                failed += 1;
                continue;
            }
        };
        if st.board_regions != 1 || orig.outline().len() < 3 {
            println!(
                "board {k}: skipped (board regions {}, corners {})",
                st.board_regions,
                orig.outline().len()
            );
            skipped += 1;
            continue;
        }
        let mut c = orig.outline().clone();
        let v0 = c.vertices[0].p;
        let centre = orig.bbox().center();
        let d = |a: i64, b: i64| if a >= b { mil(40.0) } else { -mil(40.0) };
        if !c.move_vertex(
            0,
            Point::new(v0.x + d(v0.x, centre.x), v0.y + d(v0.y, centre.y)),
        ) {
            println!("board {k}: skipped (corner cannot move)");
            skipped += 1;
            continue;
        }
        let mut b = BoardBuilder::from_board(orig.clone());
        b.outline(c.clone());
        let edited = b.build();
        let tmp = std::env::temp_dir().join(format!(
            "tr-board-shape-corpus-{}-{k}.PcbDoc",
            std::process::id()
        ));
        std::fs::write(&tmp, &template).unwrap();
        let res = write_pcbdoc(&edited, &template, &tmp);
        let saved = std::fs::read(&tmp).unwrap_or_default();
        let _ = std::fs::remove_file(&tmp);
        match res {
            Err(_) => {
                println!("board {k}: SAVE REFUSED");
                failed += 1;
            }
            Ok(_) => {
                let back = read_pcbdoc_bytes("board", &saved).map(|x| x.0);
                let same = back.as_ref().is_ok_and(|x| x.outline() == &c);
                let before = region_ring(&stream(&template, "/BoardRegions/Data").unwrap()).len();
                let after = region_ring(&stream(&saved, "/BoardRegions/Data").unwrap()).len();
                println!(
                    "board {k}: corners {} arcs {} region points {before} -> {after} read back {}",
                    c.len(),
                    c.vertices.iter().filter(|v| v.arc.is_some()).count(),
                    if same { "equal" } else { "DIFFERENT" }
                );
                if same {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
        }
    }
    println!(
        "boards {} ok {ok} skipped {skipped} failed {failed}",
        boards.len()
    );
}
