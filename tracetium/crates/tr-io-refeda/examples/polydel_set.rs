//! Round-trip set for the PcbDoc writer's DELETED polygon pours (UX baseline gap 8d slice 1): every PcbDoc under a
//! folder tree that has a polygon gets its FIRST polygon (file index 0 – every later polygon is renumbered) deleted and
//! is written by `pcbwrite::write_pcbdoc` exactly like File › Save after Delete. Boards whose first pour is hatched /
//! outline-only (fill records in Tracks6 / Arcs6) are refused by the writer and listed as skipped.
//!
//! Writes `<out>/<file>` + `<out>/expected.tsv` (doc, polygons before, polygons after, deleted polygon name, names of
//! the remaining polygons in file order) and prints one summary line per board. Local only when run on private files
//! – the output is private data.
//!
//! Usage: `cargo run -p tr-io-refeda --example polydel_set -- <root> <out dir>`
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("PcbDoc"))
        {
            out.push(p);
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (root, out) = (PathBuf::from(&a[1]), PathBuf::from(&a[2]));
    std::fs::create_dir_all(&out).unwrap();
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut tsv = String::from("doc\tpolygons_before\tpolygons_after\tdeleted\tremaining\n");
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let Ok((board, _)) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &bytes) else {
            println!("{name}: not readable – skipped");
            continue;
        };
        let Some(first) = board.polygons().iter().next().cloned() else {
            println!("{name}: no polygon – skipped");
            continue;
        };
        let mut b = tr_model::BoardBuilder::from_board(board.clone());
        b.remove(first.id);
        let edited = b.build();
        let dst = out.join(&name);
        match tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &bytes, &dst) {
            Ok(_) => {
                let rest: Vec<&str> = edited.polygons().iter().map(|p| p.name.as_str()).collect();
                let _ = writeln!(
                    tsv,
                    "{name}\t{}\t{}\t{}\t{}",
                    board.polygons().len(),
                    edited.polygons().len(),
                    first.name,
                    rest.join(",")
                );
                println!(
                    "{name}: polygon {} deleted, {} left – written",
                    first.name,
                    rest.len()
                );
            }
            Err(e) => println!("{name}: {e} – skipped"),
        }
    }
    std::fs::write(out.join("expected.tsv"), tsv).unwrap();
}
