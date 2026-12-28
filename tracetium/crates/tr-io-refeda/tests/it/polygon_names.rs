//! Names of polygon pours in the board file. RefEDA leaves the name of a new pour empty and stores every other name as
//! comma-separated character codes (measured), so a board with such pours has to stay editable, and a name of digits
//! or of letters outside the ASCII range has to come back as it was typed.
use crate::pad_via_mask_records::{streams, with_stream};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Contour, Layer, Point, Polygon, PourSettings};

const POLYGONS: &str = "/Polygons6/Data";

fn find(d: &[u8], pat: &[u8]) -> Option<usize> {
    d.windows(pat.len()).position(|w| w == pat)
}

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("tr_pour_name_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// The sample board (one pour, one record) whose pour has the name bytes `value`.
fn board_named(dir: &Dir, value: &[u8]) -> Vec<u8> {
    let path = dir.0.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    with_stream(&std::fs::read(path).unwrap(), POLYGONS, |d| {
        let mut body = d[4..d.len() - 1].to_vec();
        if let Some(at) = find(&body, b"|NAME=") {
            let end = find(&body[at + 1..], b"|").map_or(body.len(), |n| at + 1 + n);
            body.drain(at..end);
        }
        body.extend(b"|NAME=");
        body.extend(value);
        body.push(0);
        *d = (body.len() as u32).to_le_bytes().to_vec();
        d.extend(body);
    })
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("t", bytes).unwrap().0
}

fn pour(b: &Board) -> &Polygon {
    b.polygons().iter().next().unwrap()
}

fn save(dir: &Dir, edited: &Board, source: &[u8]) -> Vec<u8> {
    let path = dir.0.join("saved.PcbDoc");
    write_pcbdoc(edited, source, &path).unwrap();
    std::fs::read(path).unwrap()
}

fn renamed(b: &Board, name: &str) -> Board {
    let id = pour(b).id;
    let mut b = BoardBuilder::from_board(b.clone());
    b.polygon_mut(id).unwrap().name = name.to_string();
    b.build()
}

/// The values of `NAME` in the pour records of the file.
fn stored_names(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(&streams(bytes)[POLYGONS])
        .split(['|', '\0'])
        .filter_map(|kv| kv.strip_prefix("NAME=").map(str::to_string))
        .collect()
}

#[test]
fn a_pour_without_a_name_can_be_edited_and_saved() {
    let t = dir("empty");
    let source = board_named(&t, b"");
    let board = read(&source);
    assert_eq!(pour(&board).name, "");
    let id = pour(&board).id;
    let mut b = BoardBuilder::from_board(board);
    let p = b.polygon_mut(id).unwrap();
    p.ignore_violations = true;
    let saved = save(&t, &b.build(), &source);
    assert_eq!(stored_names(&saved), [""]);
    assert!(pour(&read(&saved)).ignore_violations);
}

#[test]
fn a_pour_named_and_unnamed_again_is_saved() {
    let t = dir("undo");
    let source = board_named(&t, b"");
    let named = save(&t, &renamed(&read(&source), "Shield"), &source);
    assert_eq!(pour(&read(&named)).name, "Shield");
    let undone = save(&t, &renamed(&read(&named), ""), &named);
    assert_eq!(pour(&read(&undone)).name, "");
}

#[test]
fn a_typed_name_comes_back_from_the_file() {
    let t = dir("typed");
    let source = board_named(&t, b"71,78,68");
    let board = read(&source);
    assert_eq!(pour(&board).name, "GND");
    for (name, stored) in [
        ("Shield 2", "Shield 2"),
        ("12", "12"),
        ("50", "53,48"),
        ("Zemní", "90,101,109,110,237"),
        ("měď", "109,283,271"),
    ] {
        let saved = save(&t, &renamed(&board, name), &source);
        assert_eq!(stored_names(&saved), [stored]);
        assert_eq!(pour(&read(&saved)).name, name);
    }
}

#[test]
fn a_new_name_replaces_the_unicode_copy_of_the_old_one() {
    let t = dir("copy");
    for copy in ["%UTF8%NAME=Ž", "UNICODE__NAME=381"] {
        let source = board_named(&t, format!("?|{copy}").as_bytes());
        let board = read(&source);
        assert_eq!(pour(&board).name, "Ž");
        let saved = save(&t, &renamed(&board, "Shield"), &source);
        assert_eq!(pour(&read(&saved)).name, "Shield", "{copy}");
    }
}

#[test]
fn an_added_pour_keeps_its_name() {
    let t = dir("added");
    let source = board_named(&t, b"");
    for name in ["", "50", "měď", "Shield"] {
        let mut b = BoardBuilder::from_board(read(&source));
        let corners = [(200.0, 600.0), (600.0, 600.0), (600.0, 900.0)];
        b.add_polygon(
            name,
            Layer::Copper(0),
            Contour::from_points(corners.map(|(x, y)| Point::new(mil(x), mil(y)))),
            None,
            PourSettings::default(),
        );
        let back = read(&save(&t, &b.build(), &source));
        let names: Vec<&str> = back.polygons().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["", name]);
    }
}

#[test]
fn a_name_with_a_field_separator_is_refused() {
    let t = dir("bar");
    let source = board_named(&t, b"GND");
    let edited = renamed(&read(&source), "a|b");
    let error = write_pcbdoc(&edited, &source, &t.0.join("x.PcbDoc")).unwrap_err();
    assert!(error.to_string().contains("polygon name"), "{error}");
}
