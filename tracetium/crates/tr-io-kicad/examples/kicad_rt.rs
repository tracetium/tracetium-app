//! Round-trip check over files: `cargo run --release -p tr-io-kicad --example kicad_rt -- <file or folder>…`
//! Every file with a KiCad S-expression name is parsed and written back; the bytes must be identical.
//! Every quoted string is also unquoted and quoted again: our spelling of a string must be the file's own
//! (`requote_diff` counts the strings where it is not; the first few are printed).
//! Prints one summary line `files=N identical=N failed=N bytes=N strings=N requote_diff=N`; exit code 1 when any file
//! fails.

use std::path::{Path, PathBuf};

fn is_kicad(p: &Path) -> bool {
    let n = p
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    [
        ".kicad_sch",
        ".kicad_pcb",
        ".kicad_sym",
        ".kicad_mod",
        ".kicad_wks",
        ".kicad_dru",
    ]
    .iter()
    .any(|e| n.ends_with(e))
        || n == "sym-lib-table"
        || n == "fp-lib-table"
}

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for c in v {
            walk(&c, out);
        }
    } else if is_kicad(p) {
        out.push(p.to_path_buf());
    }
}

fn strings(n: &tr_io_kicad::sexpr::Node, src: &str, total: &mut u64, diff: &mut u64) {
    use tr_io_kicad::sexpr::{quote, unquote, Kind};
    match &n.kind {
        Kind::Str(t) => {
            *total += 1;
            let raw = t.get(src);
            if quote(&unquote(raw)) != raw {
                *diff += 1;
                if *diff <= 5 {
                    println!("REQUOTE {raw:.120}");
                }
            }
        }
        Kind::List { items, .. } => {
            for c in items {
                strings(c, src, total, diff);
            }
        }
        Kind::Atom(_) => {}
    }
}

fn main() {
    let mut files = Vec::new();
    for a in std::env::args().skip(1) {
        walk(Path::new(&a), &mut files);
    }
    let (mut same, mut failed, mut bytes) = (0usize, 0usize, 0u64);
    let (mut nstr, mut ndiff) = (0u64, 0u64);
    for f in &files {
        let Ok(b) = std::fs::read(f) else {
            println!("UNREADABLE {}", f.display());
            failed += 1;
            continue;
        };
        bytes += b.len() as u64;
        let rules = f.extension().is_some_and(|e| e == "kicad_dru");
        let parsed = if rules {
            String::from_utf8(b.clone())
                .map_err(|e| tr_io_kicad::sexpr::ParseError::NotUtf8 {
                    at: e.utf8_error().valid_up_to(),
                })
                .and_then(tr_io_kicad::sexpr::Doc::parse_rules)
        } else {
            tr_io_kicad::sexpr::Doc::parse_bytes(b.clone())
        };
        match parsed {
            Ok(d) => {
                for n in &d.nodes {
                    strings(n, d.src(), &mut nstr, &mut ndiff);
                }
                if d.write().as_bytes() == b.as_slice() {
                    same += 1;
                } else {
                    println!("DIFFERENT {}", f.display());
                    failed += 1;
                }
            }
            Err(e) => {
                println!("PARSE {}: {e}", f.display());
                failed += 1;
            }
        }
    }
    println!(
        "files={} identical={same} failed={failed} bytes={bytes} strings={nstr} requote_diff={ndiff}",
        files.len()
    );
    if failed > 0 {
        std::process::exit(1);
    }
}
