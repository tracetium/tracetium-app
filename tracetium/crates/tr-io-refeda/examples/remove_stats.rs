//! QUEUE Q-096 acceptance 9 – local run over board files (counts and stream names only; nothing of a board is
//! printed): every board is written unchanged (differing streams are counted), then its first / middle / last
//! component and net are removed, one per save, into `<out-dir>/<board #>_<comp|net>_<record index>.PcbDoc` for an
//! independent check of the written files. A reason that is not a refusal by stream name goes to
//! `<out-dir>/errors.txt`, not to the terminal.
//! Usage: remove_stats <out-dir> <board.PcbDoc>…
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{removal_refusal, write_pcbdoc};
use tr_model::BoardBuilder;

fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Ok(mut c) = cfb::CompoundFile::open(std::io::Cursor::new(bytes)) else {
        return Vec::new();
    };
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut v = Vec::new();
            if let Ok(mut s) = c.open_stream(&n) {
                let _ = s.read_to_end(&mut v);
            }
            (n, v)
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out, boards)) = args.split_first() else {
        eprintln!("usage: remove_stats <out-dir> <board.PcbDoc>…");
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("out dir");
    let mut errors = String::new();
    for (bi, path) in boards.iter().enumerate() {
        let Ok(bytes) = std::fs::read(path) else {
            println!("board {bi}: cannot be read");
            continue;
        };
        let board = match read_pcbdoc_bytes("b", &bytes) {
            Ok((b, _)) => b,
            Err(_) => {
                println!("board {bi}: not a board file");
                continue;
            }
        };
        let (nc, nn) = (board.components().len(), board.nets().len());
        let same = out.join(format!("{bi}_same.PcbDoc"));
        let differing = match write_pcbdoc(&board, &bytes, &same) {
            Ok(_) => {
                let a = streams(&bytes);
                let b = streams(&std::fs::read(&same).unwrap_or_default());
                Some(a.iter().filter(|x| !b.contains(x)).count() + b.len().abs_diff(a.len()))
            }
            Err(_) => None,
        };
        let _ = std::fs::remove_file(&same);
        let refusal = removal_refusal(&bytes).map(|r| {
            r.split(" – ")
                .next()
                .unwrap_or_default()
                .chars()
                .take(120)
                .collect::<String>()
        });
        println!(
            "board {bi}: {nc} components, {nn} nets; unchanged save: {differing:?} differing streams; refusal: {refusal:?}"
        );
        let picks = |n: usize| -> Vec<usize> {
            let mut v = vec![0, n / 2, n.saturating_sub(1)];
            v.dedup();
            if n == 0 {
                v.clear();
            }
            v
        };
        for (kind, n) in [("comp", nc), ("net", nn)] {
            for ix in picks(n) {
                let mut b = BoardBuilder::from_board(board.clone());
                if kind == "comp" {
                    let id = board.components().iter().nth(ix).expect("index").id;
                    b.remove(id);
                } else {
                    let id = board.nets().iter().nth(ix).expect("index").id;
                    // a pair on the net goes first (the change list does that)
                    let pairs: Vec<_> = board
                        .diff_pairs()
                        .iter()
                        .filter(|p| p.positive == id || p.negative == id)
                        .map(|p| p.id)
                        .collect();
                    for p in pairs {
                        b.remove(p);
                    }
                    b.remove(id);
                }
                let target = out.join(format!("{bi}_{kind}_{ix}.PcbDoc"));
                match write_pcbdoc(&b.build(), &bytes, &target) {
                    Ok(st) => println!(
                        "  {kind} #{ix}: saved, {} records dropped, {} added",
                        st.deleted, st.added
                    ),
                    Err(e) => {
                        let e = e.to_string();
                        if e.contains("nothing can be removed from this file yet") {
                            println!(
                                "  {kind} #{ix}: refused – {}",
                                e.split(" – ").next().unwrap_or_default()
                            );
                        } else {
                            println!("  {kind} #{ix}: NOT saved (reason in errors.txt)");
                            errors.push_str(&format!("board {bi} {kind} #{ix}: {e}\n"));
                        }
                    }
                }
            }
        }
    }
    if !errors.is_empty() {
        let _ = std::fs::write(out.join("errors.txt"), errors);
    }
}
