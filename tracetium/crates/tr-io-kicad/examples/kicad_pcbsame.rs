//! `kicad_pcbsame <ours.kicad_pcb> <theirs.kicad_pcb>`: both files through this crate's reader; does `theirs` show
//! the board of `ours`? Black-box bench (tools/kicad/blackbox.sh): `theirs` is the other program's own re-save
//! (`pcb upgrade`) of a board this crate saved – what it understood of every list must be what was meant.
//! Last line: `problems=<n>`.

use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::pcb_write::shows;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: kicad_pcbsame <ours.kicad_pcb> <theirs.kicad_pcb>");
        std::process::exit(2);
    }
    let ours = match std::fs::read(&a[1]).map(|b| read_pcb_bytes("board", b)) {
        Ok(Ok(f)) => f,
        other => {
            println!("cannot read {}: {:?}", a[1], other.err());
            println!("problems=1");
            return;
        }
    };
    let theirs = match std::fs::read_to_string(&a[2]) {
        Ok(t) => t,
        Err(e) => {
            println!("cannot read {}: {e}", a[2]);
            println!("problems=1");
            return;
        }
    };
    match shows(&theirs, &ours.board) {
        Ok(()) => println!("problems=0"),
        Err(why) => {
            for w in &why {
                println!("{w}");
            }
            println!("problems={}", why.len());
        }
    }
}
