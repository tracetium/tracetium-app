//! Q-493: the side the file names for a 3D body (`BODYPROJECTION`) – read, put right and written. A board of an earlier
//! version has 0 for every body; the reference tool shows the bodies of the bottom side above the board (measured).
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{BoardBuilder, ComponentId, Side};

fn old_board(tag: &str) -> (std::path::PathBuf, Vec<u8>) {
    let name = format!("tr-old-sides-{tag}-{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    tr_io_refeda::sample::write_sample_old_sides_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    (path, bytes)
}

/// Every stream of the file, by name.
fn streams(file: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<_> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n.to_string_lossy().replace('\\', "/"), d)
        })
        .collect()
}

/// The values in both body streams, in file order.
fn sides(file: &[u8]) -> [Vec<char>; 2] {
    let s = streams(file);
    ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"].map(|n| {
        let text = String::from_utf8_lossy(&s[n]).to_string();
        let values = text.split("|BODYPROJECTION=").skip(1);
        values.map(|v| v.chars().next().unwrap()).collect()
    })
}

fn part(b: &BoardBuilder, name: &str) -> ComponentId {
    let mut all = b.board().components().iter();
    all.find(|c| c.designator == name).unwrap().id
}

fn put_right(b: &mut BoardBuilder, id: ComponentId) {
    let ids: Vec<_> = b.board().bodies_of(id).map(|x| x.id).collect();
    for x in ids {
        let x = b.body_mut(x).unwrap();
        x.projection = Some(x.side);
    }
}

#[test]
fn a_side_put_right_changes_one_digit_of_the_file() {
    let (path, old) = old_board("one");
    let (board, _) = read_pcbdoc_bytes("Old", &old).unwrap();
    let said: Vec<_> = (board.bodies().iter())
        .map(|x| (x.side, x.projection, x.on_other_side()))
        .collect();
    let top = Some(Side::Top);
    assert_eq!(
        said,
        [
            (Side::Top, top, false),
            (Side::Bottom, top, true),
            (Side::Bottom, top, true)
        ]
    );
    let mut b = BoardBuilder::from_board(board.clone());
    let b1 = part(&b, "B1");
    put_right(&mut b, b1);
    let edited = b.build();
    let stats = write_pcbdoc(&edited, &old, &path).unwrap();
    let new = std::fs::read(&path).unwrap();
    assert_eq!(sides(&new), [vec!['0', '1', '0'], vec!['0', '1', '0']]);
    assert_eq!(
        stats.streams,
        ["ComponentBodies6/Data", "ShapeBasedComponentBodies6/Data"]
    );
    // nothing else of the file: one byte in each body stream
    let (a, b) = (streams(&old), streams(&new));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, x) in &a {
        let y = &b[name];
        assert_eq!(x.len(), y.len(), "{name}");
        let other = x.iter().zip(y).filter(|(p, q)| p != q).count();
        assert_eq!(
            other,
            usize::from(name.contains("ComponentBodies6/Data")),
            "{name}"
        );
    }
    // a board that is saved without a change keeps the wrong sides: nothing is repaired unasked
    write_pcbdoc(&board, &old, &path).unwrap();
    assert_eq!(sides(&std::fs::read(&path).unwrap())[0], ['0', '0', '0']);
    let _ = std::fs::remove_file(&path);
}

/// A copy takes its records from a component of the file: its side is the one of the copy, not the one of the file.
#[test]
fn copies_moves_and_flips_keep_the_side_of_the_editor() {
    let (path, old) = old_board("copy");
    let (board, _) = read_pcbdoc_bytes("Old", &old).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let (t1, b1, b2) = (part(&b, "T1"), part(&b, "B1"), part(&b, "B2"));
    put_right(&mut b, b1);
    let (c, mut parts) = {
        let brd = b.board();
        (brd.component(b1).unwrap().clone(), brd.component_parts(b1))
    };
    let mut c2 = c.clone();
    c2.designator = "B3".into();
    for t in &mut parts.texts {
        if t.role == tr_model::TextRole::Designator {
            t.text = "B3".into();
        }
    }
    let b3 = b.add_component_copy(&c2, &parts);
    b.translate(b3, tr_model::Point::new(tr_model::units::mil(2000.0), 0));
    b.rotate_component(b1, c.position, 90.0);
    let at = b.board().component(t1).unwrap().position;
    b.flip_component(t1, at.x);
    // B2 was wrong on the bottom side and stays wrong when it goes to the top side
    let at = b.board().component(b2).unwrap().position;
    b.flip_component(b2, at.x);
    let want = [
        ("T1", Side::Bottom, Some(Side::Bottom)),
        ("B1", Side::Bottom, Some(Side::Bottom)),
        ("B2", Side::Top, Some(Side::Bottom)),
        ("B3", Side::Bottom, Some(Side::Bottom)),
    ];
    write_pcbdoc(&b.build(), &old, &path).unwrap();
    let new = std::fs::read(&path).unwrap();
    let (back, _) = read_pcbdoc_bytes("Old", &new).unwrap();
    for (name, side, says) in want {
        let id = (back.components().iter())
            .find(|c| c.designator == name)
            .unwrap()
            .id;
        let x = back.bodies_of(id).next().unwrap();
        assert_eq!((x.side, x.projection), (side, says), "{name}");
    }
    let [plain, shaped] = sides(&new);
    assert_eq!(plain, ['1'; 4]);
    assert_eq!(shaped, plain);
    let _ = std::fs::remove_file(&path);
}
