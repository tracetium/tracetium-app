//! Q-395: the relative origin of a board is saved in its board record; nothing else in the file changes.
use std::collections::BTreeMap;
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::sample::write_sample_pcbdoc;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Point};

struct Case {
    dir: std::path::PathBuf,
    bytes: Vec<u8>,
}

impl Case {
    fn new(tag: &str) -> Case {
        let dir = std::env::temp_dir().join(format!("tr_origin_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("Board.PcbDoc");
        write_sample_pcbdoc(&f).unwrap();
        let bytes = std::fs::read(&f).unwrap();
        Case { dir, bytes }
    }
    fn save(&self, template: &[u8], origin: Point) -> Result<Vec<u8>, String> {
        let mut b = BoardBuilder::from_board(read(template));
        b.origin(origin);
        let f = self.dir.join("out.PcbDoc");
        std::fs::write(&f, b"before").unwrap();
        let saved = write_pcbdoc(&b.build(), template, &f);
        let out = std::fs::read(&f).unwrap();
        match saved {
            Ok(_) => Ok(out),
            Err(e) => {
                assert_eq!(out, b"before");
                Err(e.to_string())
            }
        }
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("Board", bytes).unwrap().0
}

fn streams(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect()
}

/// The board record without its length: the text before, and everything after it.
fn board_record(file: &[u8]) -> (String, Vec<u8>) {
    let d = streams(file).remove("/Board6/Data").unwrap();
    let n = u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
    let text = d[4..4 + n].iter().map(|&b| char::from(b)).collect();
    (text, d[4 + n..].to_vec())
}

#[test]
fn a_moved_origin_changes_two_values_of_the_board_record_and_nothing_else() {
    let case = Case::new("set");
    let old = board_record(&case.bytes);
    assert_eq!(old.0.matches("|ORIGINX=0mil|ORIGINY=0mil|").count(), 1);
    // 25.4 mm and a value with four decimals, one of them negative
    let at = Point::new(mil(1000.0), mil(-12.3456));
    let out = case.save(&case.bytes, at).unwrap();
    let want = old.0.replace(
        "|ORIGINX=0mil|ORIGINY=0mil|",
        "|ORIGINX=1000mil|ORIGINY=-12.3456mil|",
    );
    assert_eq!(board_record(&out), (want, old.1));
    let (mut a, mut b) = (streams(&case.bytes), streams(&out));
    a.remove("/Board6/Data");
    b.remove("/Board6/Data");
    assert!(a == b, "another stream changed");
    let (was, now) = (read(&case.bytes), read(&out));
    assert_eq!(now.origin(), at);
    let places = |b: &Board| -> Vec<Point> { b.components().iter().map(|c| c.position).collect() };
    assert_eq!(places(&was), places(&now));

    // and back again: the file of before, stream by stream
    let reset = case.save(&out, Point::ORIGIN).unwrap();
    assert!(streams(&reset) == streams(&case.bytes));
}

#[test]
fn an_origin_the_file_cannot_hold_is_refused() {
    let case = Case::new("refuse");
    let e = case.save(&case.bytes, Point::new(100, 0)).unwrap_err();
    assert!(e.contains("0.0001 mil grid"), "{e}");
    for v in [i64::MAX, i64::MIN, (i64::from(i32::MAX) + 1) * 254] {
        let e = case.save(&case.bytes, Point::new(0, v)).unwrap_err();
        assert!(e.contains("out of the range"), "{e}");
    }
}
