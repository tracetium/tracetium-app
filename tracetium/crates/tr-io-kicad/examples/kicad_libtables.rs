//! Read the library tables of every project folder below the given folders and print one line of numbers.
//!
//! `cargo run -p tr-io-kicad --example kicad_libtables -- <folder>…` – prints
//! `folders=N tables=N rows=N found=N missing=N unset=N failed=N`; the exit code is 1 when a table failed to read.
use std::path::{Path, PathBuf};
use tr_io_kicad::libtable::{read_project_tables, Place};

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut has = false;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out, depth + 1);
        } else if matches!(
            e.file_name().to_string_lossy().as_ref(),
            "sym-lib-table" | "fp-lib-table"
        ) {
            has = true;
        }
    }
    if has {
        out.push(dir.to_path_buf());
    }
}

fn main() {
    let mut dirs = Vec::new();
    for a in std::env::args().skip(1) {
        walk(Path::new(&a), &mut dirs, 0);
    }
    dirs.sort();
    let (mut tables, mut rows, mut found, mut missing, mut unset, mut failed) = (0, 0, 0, 0, 0, 0);
    for d in &dirs {
        tables += ["sym-lib-table", "fp-lib-table"]
            .iter()
            .filter(|n| d.join(n).is_file())
            .count();
        let t = read_project_tables(d);
        for (name, e) in &t.errors {
            failed += 1;
            println!("FAILED {}/{name}: {e}", d.display());
        }
        for r in &t.rows {
            rows += 1;
            match &r.place {
                Place::Path { exists: true, .. } => found += 1,
                Place::Path { exists: false, .. } => {
                    missing += 1;
                    println!(
                        "missing {}: {} → {}",
                        d.display(),
                        r.caption(),
                        r.place_text()
                    );
                }
                Place::Unset(_) => unset += 1,
            }
        }
    }
    println!(
        "folders={} tables={tables} rows={rows} found={found} missing={missing} unset={unset} failed={failed}",
        dirs.len()
    );
    if failed > 0 {
        std::process::exit(1);
    }
}
