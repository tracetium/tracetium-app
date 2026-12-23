//! Round-trip set for the PcbDoc writer's PASTED components (UX baseline gap 7b): every PcbDoc under a folder tree that
//! has components gets a copy of its component with the most pads, pasted 10 mm right / 10 mm up with the next free
//! designator (exactly what the editor's Ctrl+C / Ctrl+V does: every pad / track / arc / fill / region / text / 3D body
//! copied, nets kept, designator text following, no SmartUnion membership) and is written by `pcbwrite::write_pcbdoc`
//! like File › Save. Writes `<out>/<file>` + `<out>/expected.tsv` and prints one line per board. Local only when run on
//! private files – the output is private data.
//!
//! Usage: `cargo run -p tr-io-refeda --example compclip_set -- <root> <out dir>`
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use tr_model::{mm, BoardBuilder, Point, TextRole};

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

fn next_free(d: &str, taken: &std::collections::HashSet<String>) -> String {
    let digits = d.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    let (stem, num) = d.split_at(d.len() - digits);
    let mut n: u64 = num.parse().unwrap_or(0);
    loop {
        n += 1;
        let c = format!("{stem}{n}");
        if !taken.contains(&c) {
            return c;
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
    let mut tsv = String::from(
        "doc\ttemplate\tcopy\tx_mil\ty_mil\trotation\tside\tpads\tbodies\tparts\tcomponents_after\n",
    );
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let Ok((board, _)) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &bytes) else {
            println!("{name}: not readable – skipped");
            continue;
        };
        let Some(src) = board
            .components()
            .iter()
            .max_by_key(|c| {
                let p = board.component_parts(c.id);
                (p.pads.len(), p.bodies.len(), p.len())
            })
            .cloned()
        else {
            println!("{name}: no component – skipped");
            continue;
        };
        let taken: std::collections::HashSet<String> = board
            .components()
            .iter()
            .map(|c| c.designator.clone())
            .collect();
        let des = next_free(&src.designator, &taken);
        let mut parts = board.component_parts(src.id);
        for t in &mut parts.texts {
            if t.role == TextRole::Designator && t.text == src.designator {
                t.text = des.clone();
            }
        }
        for t in &mut parts.tracks {
            t.union_index = 0;
        }
        for x in &mut parts.arcs {
            x.union_index = 0;
        }
        let mut nc = src.clone();
        nc.designator = des.clone();
        let q = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
        let mut b = BoardBuilder::from_board(board.clone());
        let id = b.add_component_copy(&nc, &parts);
        b.translate(id, Point::new(q(mm(10.0)), q(mm(10.0))));
        let edited = b.build();
        let dst = out.join(&name);
        match tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &bytes, &dst) {
            Ok(_) => {
                let c = edited.component(id).unwrap();
                let _ = writeln!(
                    tsv,
                    "{name}\t{}\t{des}\t{:.4}\t{:.4}\t{}\t{:?}\t{}\t{}\t{}\t{}",
                    src.designator,
                    tr_model::units::to_mil(c.position.x),
                    tr_model::units::to_mil(c.position.y),
                    c.rotation,
                    c.side,
                    parts.pads.len(),
                    parts.bodies.len(),
                    parts.len(),
                    edited.components().len()
                );
                println!(
                    "{name}: {} copied as {des} ({} pads, {} bodies, {} parts) – written",
                    src.designator,
                    parts.pads.len(),
                    parts.bodies.len(),
                    parts.len()
                );
            }
            Err(e) => println!("{name}: refused – {e}"),
        }
    }
    std::fs::write(out.join("expected.tsv"), tsv).unwrap();
}
