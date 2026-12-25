//! Damaged files: an error or a note, never a panic, never a long wait.
use super::*;
use std::time::Instant;

const FILE: &[u8] = include_bytes!("../data/ezdxf_r2018.dxf");

struct Random(u64);

impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn try_file(data: &[u8]) -> bool {
    let Ok(d) = read(data) else {
        return false;
    };
    for target in [
        Target::Layer(Layer::Overlay(tr_model::Side::Top)),
        Target::BoardShape,
    ] {
        for place in [Place::DrawingZero, Place::LowerLeft] {
            let mut o = options(&d, target);
            o.place = place;
            let p = plan(&d, &o, &measure);
            // whatever is planned lies on a board
            let far = tr_model::units::MAX_REFEDA;
            assert!(p.tracks.iter().all(|t| [t.start, t.end]
                .iter()
                .all(|p| p.x.abs() <= far && p.y.abs() <= far)));
        }
    }
    true
}

fn read_randomly_damaged_files() -> std::time::Duration {
    let odd: [&[u8]; 14] = [
        b"1e308",
        b"-1e308",
        b"NaN",
        b"inf",
        b"1e12",
        b"-0",
        b"0",
        b"",
        b"-1",
        b"9999999999999999999",
        b"\xff\xfe",
        b"%%",
        b"\\",
        b"1e-320",
    ];
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    // the sections with the objects: the rest of the file is skipped anyway
    let at = |s: &[u8]| FILE.windows(s.len()).position(|w| w == s).unwrap();
    let entities = &FILE[at(b"ENTITIES") - 14..];
    let mut read_anyway = 0;
    let start = Instant::now();
    for round in 0..4000 {
        let mut lines: Vec<Vec<u8>> = entities
            .split(|b| *b == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        for _ in 0..1 + r.next(6) {
            let n = lines.len();
            let i = r.next(n);
            match r.next(6) {
                // a value, a group code
                0 | 1 => lines[(i | 1).min(n - 1)] = odd[r.next(odd.len())].to_vec(),
                2 => lines[i & !1] = r.next(1100).to_string().into_bytes(),
                3 => {
                    let j = r.next(lines.len());
                    lines.swap(i, j);
                }
                4 => {
                    lines.remove(i);
                }
                _ => {
                    let n = lines[i].len();
                    if n > 0 {
                        lines[i][r.next(n)] = r.next(256) as u8;
                    }
                }
            }
            if lines.len() < 4 {
                break;
            }
        }
        let mut data = lines.join(&b'\n');
        if round % 3 == 0 {
            data.truncate(r.next(data.len()));
        }
        read_anyway += usize::from(try_file(&data));
    }
    assert!(
        read_anyway > 1000,
        "the damage must reach the objects: {read_anyway}"
    );
    start.elapsed()
}

#[test]
fn randomly_damaged_files_never_panic() {
    read_randomly_damaged_files();
}

#[test]
fn timing_randomly_damaged_files_never_panic() {
    let took = read_randomly_damaged_files();
    assert!(took.as_secs() < 120, "{took:?}");
}

#[test]
fn a_file_cut_off_anywhere_says_so() {
    let whole = drawing_text();
    let n = read(whole.as_bytes()).unwrap().entities.len();
    for end in 0..whole.len() - 6 {
        match read(&whole.as_bytes()[..end]) {
            Ok(d) => assert!(!d.notes.is_empty() && d.entities.len() <= n, "at {end}"),
            Err(tr_io_dxf::DxfError::NotDxf(_)) => assert!(end < 30, "at {end}"),
            Err(e) => panic!("{e}"),
        }
    }
}

fn drawing_text() -> String {
    dxf(
        "9 $INSUNITS|70 4",
        &[
            "0 LINE|8 A|10 1|20 2|11 3|21 4",
            "0 POLYLINE|8 A|66 1|70 0",
            "0 VERTEX|8 A|10 0|20 0",
            "0 VERTEX|8 A|10 1|20 0",
            "0 SEQEND|8 A",
            "0 MTEXT|8 A|10 0|20 0|40 1|1 abc",
        ],
    )
}

#[test]
fn the_objects_before_a_damaged_line_are_read() {
    let text = drawing_text().replacen("POLYLINE\n8", "POLYLINE\nx8", 1);
    let d = read(text.as_bytes()).unwrap();
    assert_eq!(d.entities.len(), 1);
    assert!(d.notes[0].contains("damaged at line"), "{:?}", d.notes);
    assert_eq!(d.left_out.get("damaged objects"), Some(&1));
}

fn read_hostile_texts_and_long_objects() -> std::time::Duration {
    let start = Instant::now();
    // switches whose end is searched for, a text of megabytes, a polyline with half a million corners
    let mut s = String::from("0\nSECTION\n2\nENTITIES\n0\nMTEXT\n8\nA\n10\n0\n20\n0\n40\n1\n1\n");
    s += &"\\H".repeat(2_000_000);
    s += "\n0\nMTEXT\n8\nA\n10\n0\n20\n0\n40\n1\n";
    s += &format!("3\n{}\n", "\\P".repeat(125)).repeat(20_000);
    s += "1\nx\n0\nLWPOLYLINE\n8\nA\n70\n1\n";
    s += &"10\n1\n20\n2\n42\n-1\n".repeat(500_000);
    s += "0\nENDSEC\n0\nEOF\n";
    let d = read(s.as_bytes()).unwrap();
    assert_eq!(d.entities.len(), 1, "{:?}", d.left_out);
    assert!(try_file(s.as_bytes()));
    start.elapsed()
}

#[test]
fn hostile_texts_and_long_objects_take_no_long_time() {
    read_hostile_texts_and_long_objects();
}

#[test]
fn timing_hostile_texts_and_long_objects_take_no_long_time() {
    let took = read_hostile_texts_and_long_objects();
    assert!(took.as_secs() < 30, "{took:?}");
}

#[test]
fn a_file_with_thousands_of_layers_is_refused() {
    let lines: Vec<String> = (0..5000)
        .map(|i| format!("0 LINE|8 L{i}|10 0|20 0|11 1|21 1"))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(
        read(dxf("", &lines).as_bytes()),
        Err(tr_io_dxf::DxfError::TooManyLayers)
    );
}
