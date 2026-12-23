//! Token census: `kicad_census <depth> <file or folder>…` prints how often each list name occurs at each path
//! (root/child/…) down to `depth`, per root kind and format version – the raw material for the mapping tables.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tr_io_kicad::sexpr::{Doc, Node};

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for c in v {
            walk(&c, out);
        }
    } else if p
        .extension()
        .is_some_and(|e| e.to_string_lossy().starts_with("kicad_"))
    {
        out.push(p.to_path_buf());
    }
}

fn rec(n: &Node, src: &str, path: &mut String, depth: usize, m: &mut BTreeMap<String, usize>) {
    for c in n.args() {
        match c.head(src) {
            Some(h) => {
                let l = path.len();
                path.push('/');
                path.push_str(h);
                *m.entry(path.clone()).or_default() += 1;
                if depth > 1 {
                    rec(c, src, path, depth - 1, m);
                }
                path.truncate(l);
            }
            None if !c.is_list() => {
                // bare flags (not numbers / strings) are part of the vocabulary too
                let v = c.raw(src).unwrap_or("");
                if v.starts_with(|ch: char| ch.is_ascii_alphabetic()) && !v.starts_with('"') {
                    *m.entry(format!("{path} ~{v}")).or_default() += 1;
                }
            }
            None => {}
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let depth: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let mut files = Vec::new();
    for a in args {
        walk(Path::new(&a), &mut files);
    }
    let mut m = BTreeMap::new();
    for f in files {
        let Ok(b) = std::fs::read(&f) else { continue };
        let Ok(d) = Doc::parse_bytes(b) else { continue };
        let Some(r) = d.root() else { continue };
        let s = d.src();
        let mut path = format!(
            "{}@{}",
            r.head(s).unwrap_or("?"),
            r.prop(s, "version").unwrap_or_default()
        );
        *m.entry(path.clone()).or_default() += 1;
        rec(r, s, &mut path, depth, &mut m);
    }
    for (k, v) in m {
        println!("{v:8} {k}");
    }
}
