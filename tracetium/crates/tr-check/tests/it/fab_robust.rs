//! Robustness: reading a fabrication set (Gerber, Excellon, Gerber job) never panics when its files are
//! truncated, mutated or random – an error ("no copper layer") or a partial board is a valid outcome.

use tr_check::dfm::bundled_profiles;
use tr_check::fab::{build_fab_board, read_fab, run_fab};
use tr_check::fab_view_data::{read_fab_set, FabObject};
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

/// Everything a viewer asks a set, at the places its objects are.
fn use_set(files: &[(String, Vec<u8>)]) {
    let set = read_fab_set(files);
    if let Ok(fab) = build_fab_board(&set, mm(1.6)) {
        let never = std::sync::atomic::AtomicBool::new(false);
        let _ = run_fab(&fab, &bundled_profiles()[0], &never, &mut |_| {});
    }
    for i in 0..set.files.len() {
        let _ = (set.what(i), set.aperture_table(i), set.drill_table(i));
        if let Some(img) = set.files[i].image() {
            let _ = tr_check::fab::image_shapes(img, mm(0.01));
        }
    }
    for at in [Point::mm(5.0, 5.0), Point::mm(9.0, 1.0), Point::ORIGIN] {
        let hits = set.query_at(at, mm(0.1), &|_| true);
        let _ = set.snap_centre(at, mm(1.0), &|_| true);
        for h in hits.iter().take(4) {
            for index in 0..4 {
                let _ = set.edge_clearance(h.object, FabObject { file: 0, index });
            }
        }
    }
}

/// Numbers of the files replaced by ones that do not fit a board, a coordinate or an integer: no overflow, no panic.
#[test]
fn fab_reader_handles_impossible_numbers() {
    let full = files();
    let values = [
        "9".repeat(18),
        "9".repeat(19),
        "9".repeat(39),
        // the last numbers whose product with the unit (mm, inch) fits the widest integer
        (i128::MAX / i128::from(mm(1.0))).to_string(),
        (i128::MAX / i128::from(mm(25.4))).to_string(),
        "9999999999".to_string(),
        "1073000000".to_string(),
        "-9999999999".to_string(),
        "1000000000".to_string(),
        "0.0000001".to_string(),
        "-1".to_string(),
        "255".to_string(),
        "0".to_string(),
        String::new(),
    ];
    let mut rng = Rng(0x1357_acef);
    for round in 0..600 {
        let mut set = full.clone();
        let mut what = String::new();
        for _ in 0..1 + rng.next() % 3 {
            let i = rng.next() as usize % set.len();
            let text = String::from_utf8(set[i].1.clone()).unwrap();
            let starts: Vec<usize> = text
                .char_indices()
                .zip(std::iter::once(' ').chain(text.chars()))
                .filter(|((_, c), before)| c.is_ascii_digit() && !before.is_ascii_digit())
                .map(|((k, _), _)| k)
                .collect();
            if starts.is_empty() {
                continue;
            }
            let k = starts[rng.next() as usize % starts.len()];
            let end = text[k..]
                .find(|c: char| !c.is_ascii_digit())
                .map_or(text.len(), |e| k + e);
            let v = &values[rng.next() as usize % values.len()];
            what.push_str(&format!("{} at {k}: {v}; ", set[i].0));
            set[i].1 = format!("{}{v}{}", &text[..k], &text[end..]).into_bytes();
        }
        if let Err(panic) = std::panic::catch_unwind(|| use_set(&set)) {
            eprintln!("round {round}: {what}");
            std::panic::resume_unwind(panic);
        }
    }
}
