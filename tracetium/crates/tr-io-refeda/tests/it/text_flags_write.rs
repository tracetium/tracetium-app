//! Show / hide designator and comment: the switch of the right component is written, and nothing else.
use std::io::Read;
use std::path::Path;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, ComponentId, Point, TextId, TextRole};

/// The text of the component records, with every other stream of the file in one list.
fn split(bytes: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<_> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .collect();
    let mut components = String::new();
    let mut others = Vec::new();
    for n in names {
        let mut d = Vec::new();
        c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
        let name = n.to_string_lossy().replace('\\', "/");
        if name.ends_with("Components6/Data") {
            components = String::from_utf8_lossy(&d).into_owned();
        } else {
            others.push((name, d));
        }
    }
    (components, others)
}

/// The values of `key` in the order of the component records.
fn switches(components: &str, key: &str) -> Vec<bool> {
    components
        .split(&format!("|{key}="))
        .skip(1)
        .map(|v| v.starts_with("TRUE"))
        .collect()
}

fn hidden(b: &Board) -> Vec<(TextId, bool)> {
    b.texts().iter().map(|t| (t.id, t.hidden)).collect()
}

/// The sample board with two more copies of its resistor: three components with a designator and a comment text.
fn three_parts(path: &Path) -> Vec<u8> {
    tr_io_refeda::sample::write_sample_pcbdoc(path).unwrap();
    let sample = std::fs::read(path).unwrap();
    let (board, _) = read_pcbdoc_bytes("T", &sample).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let mut b = BoardBuilder::from_board(board.clone());
    for i in 2..4i32 {
        let mut copy = r1.clone();
        copy.designator = format!("R{i}");
        let mut parts = board.component_parts(r1.id);
        for t in &mut parts.texts {
            if t.role == TextRole::Designator {
                t.text = copy.designator.clone();
            }
        }
        let id = b.add_component_copy(&copy, &parts);
        b.translate(id, Point::new(mil(150.0 * f64::from(i)), 0));
    }
    write_pcbdoc(&b.build(), &sample, path).unwrap();
    std::fs::read(path).unwrap()
}

#[test]
fn hiding_a_text_switches_only_its_own_component() {
    let dir = std::env::temp_dir().join(format!("tr-text-flags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("T.PcbDoc");
    let template = three_parts(&path);
    let (board, _) = read_pcbdoc_bytes("T", &template).unwrap();
    let (records, others) = split(&template);
    let components: Vec<ComponentId> = board.components().iter().map(|c| c.id).collect();
    let mut switched = 0;
    for t in board.texts().iter() {
        let (Some(c), false) = (t.component, t.text.starts_with('.')) else {
            continue;
        };
        let key = match t.role {
            TextRole::Designator => "NAMEON",
            TextRole::Comment => "COMMENTON",
            TextRole::Free => continue,
        };
        let mut b = BoardBuilder::from_board(board.clone());
        b.text_mut(t.id).unwrap().hidden = !t.hidden;
        let edited = b.build();
        write_pcbdoc(&edited, &template, &path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let (new_records, new_others) = split(&saved);
        assert_eq!(new_others, others, "only the component records change");
        for k in ["NAMEON", "COMMENTON"] {
            let mut want = switches(&records, k);
            assert_eq!(want.len(), components.len(), "{k} of every component");
            if k == key {
                want[components.iter().position(|x| *x == c).unwrap()] = t.hidden;
            }
            assert_eq!(switches(&new_records, k), want, "{k} after {:?}", t.text);
        }
        let (back, _) = read_pcbdoc_bytes("T", &saved).unwrap();
        assert_eq!(hidden(&back), hidden(&edited));
        switched += 1;
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(switched, 6, "designator and comment of three components");
}
