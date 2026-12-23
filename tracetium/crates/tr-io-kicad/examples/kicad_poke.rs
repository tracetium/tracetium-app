//! Black-box probe for the writer: `kicad_poke <in.kicad_sch> <out.kicad_sch> <title>` sets the title-block title
//! through the tree and writes the file; everything else must stay byte-identical. Used with the command-line tool of
//! the other program to prove that a string we spell is read back as the same value.

use tr_io_kicad::sexpr::Doc;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!("usage: kicad_poke <in> <out> <title>");
        std::process::exit(2);
    }
    let mut d = Doc::parse_bytes(std::fs::read(&a[1]).expect("read")).expect("parse");
    let src = d.src().to_string();
    let ok = d
        .root_mut()
        .and_then(|r| r.child_mut(&src, "title_block"))
        .and_then(|t| t.child_mut(&src, "title"))
        .is_some_and(|t| t.set_arg(0, &a[3]));
    if !ok {
        eprintln!("no (title_block (title …)) in {}", a[1]);
        std::process::exit(1);
    }
    std::fs::write(&a[2], d.write()).expect("write");
}
