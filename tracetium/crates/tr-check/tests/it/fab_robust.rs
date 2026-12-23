//! Robustness: reading a fabrication set (Gerber, Excellon, Gerber job) never panics when its files are
//! truncated, mutated or random – an error ("no copper layer") or a partial board is a valid outcome.

use tr_check::fab::read_fab;
use tr_model::{mm, Layer, PadShape, Point, Side};

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

fn files() -> Vec<(String, Vec<u8>)> {
    let mut b = tr_model::Board::builder(2, mm(1.6));
    let n = b.net("N");
    b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 1.0),
        Point::mm(9.0, 1.0),
        mm(0.25),
        Some(n),
    );
    b.add_via(Point::mm(9.0, 1.0), mm(0.6), mm(0.3), Some(n));
    let c = b.add_component("U1", "X", Point::mm(5.0, 5.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(5.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(n),
    );
    let bd = b.build();
    let opts = tr_out::gerber::GerberOptions::default();
    let mut files = tr_out::fabrication_set(&bd, &opts);
    let job = tr_out::gbrjob::gerber_job(&bd, &files, &opts);
    files.push(job);
    files.into_iter().map(|f| (f.name, f.bytes)).collect()
}

fn read(files: &[(String, Vec<u8>)], what: &str) {
    if let Err(panic) = std::panic::catch_unwind(|| read_fab(files, mm(1.6))) {
        eprintln!("fab set: {what}");
        std::panic::resume_unwind(panic);
    }
}

#[test]
fn fab_reader_handles_each_file_truncated() {
    let full = files();
    assert!(read_fab(&full, mm(1.6)).is_ok());
    for i in 0..full.len() {
        let len = full[i].1.len();
        for n in (0..len).step_by((len / 60).max(1)) {
            let mut set = full.clone();
            set[i].1.truncate(n);
            read(&set, &format!("{} cut at {n} of {len}", full[i].0));
        }
    }
}

#[test]
fn fab_reader_handles_random_files_under_fabrication_names() {
    let full = files();
    let mut rng = Rng(0x5a17_c0de);
    for round in 0..200 {
        let mut set = full.clone();
        let i = rng.next() as usize % set.len();
        let len = rng.next() as usize % 2048;
        set[i].1 = (0..len).map(|_| rng.next().to_le_bytes()[0]).collect();
        read(
            &set,
            &format!("round {round}: {} replaced by {len} random bytes", set[i].0),
        );
        // one file only, random content
        read(&set[i..=i], &format!("round {round}: {} alone", set[i].0));
    }
}
