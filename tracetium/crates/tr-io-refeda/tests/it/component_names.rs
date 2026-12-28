//! Every component of a written board has its designator and comment strings (Q-137): RefEDA names a component without
//! them "Designator1" and its own name is lost with the next save there.
use std::io::{Read, Write};
use tr_io_refeda::{pcbdoc::read_pcbdoc_bytes, pcbwrite::write_pcbdoc, sample};
use tr_model::{Board, BoardBuilder, ComponentId, Point, Side, TextRole};

fn file(tag: &str, write: impl FnOnce(&std::path::Path)) -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("tr_names_{}_{tag}.PcbDoc", std::process::id()));
    write(&p);
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("T", bytes).unwrap().0
}

/// (designator strings, comment strings, all hidden) of a component, the footprint's special strings left out.
fn strings(b: &Board, c: ComponentId) -> (Vec<String>, Vec<String>, bool) {
    let of = |role| {
        let own = b.texts().iter().filter(|t| t.component == Some(c));
        own.filter(|t| t.role == role && !t.text.starts_with('.'))
            .collect::<Vec<_>>()
    };
    let (d, m) = (of(TextRole::Designator), of(TextRole::Comment));
    let hidden = d.iter().chain(&m).all(|t| t.hidden);
    let texts = |v: Vec<&tr_model::Text>| v.iter().map(|t| t.text.clone()).collect();
    (texts(d), texts(m), hidden)
}

/// The sample board with the strings of MH1 taken away in the model (a part as another tool may leave it).
fn nameless(b: &Board, designator: &str) -> (BoardBuilder, ComponentId) {
    let c = b.component_by_designator(designator).unwrap().id;
    let own: Vec<_> = b
        .texts()
        .iter()
        .filter(|t| t.component == Some(c))
        .collect();
    let ids: Vec<_> = own.iter().map(|t| t.id).collect();
    let mut e = BoardBuilder::from_board(b.clone());
    for t in ids {
        e.remove(t);
    }
    (e, c)
}

#[test]
fn every_component_of_the_sample_board_has_its_name_in_the_file() {
    let b = read(&file("sample", |p| sample::write_sample_pcbdoc(p).unwrap()));
    for c in b.components().iter() {
        let (d, m, _) = strings(&b, c.id);
        assert_eq!(d.join(","), c.designator);
        assert_eq!(m.len(), 1, "{}", c.designator);
    }
    let mh = b.component_by_designator("MH1").unwrap();
    assert!(strings(&b, mh.id).2, "MH1 shows no strings");
}

/// A copy of a component without strings gets both, hidden, and they are in the saved file.
#[test]
fn a_component_added_without_strings_is_saved_with_them() {
    let bytes = file("add", |p| sample::write_sample_pcbdoc(p).unwrap());
    let b = read(&bytes);
    for (side, name, comment) in [(Side::Top, "R7", "4k7"), (Side::Bottom, "R8", "")] {
        let (bare, r1) = nameless(&b, "R1");
        let bare = bare.build();
        let mut comp = bare.component(r1).unwrap().clone();
        (comp.designator, comp.comment) = (name.into(), comment.into());
        let mut e = BoardBuilder::from_board(b.clone());
        let id = e.add_component_copy(&comp, &bare.component_parts(r1));
        e.translate(id, Point::new(tr_model::mil(200.0), 0));
        if side == Side::Bottom {
            let x = e.board().component(id).unwrap().position.x;
            e.flip_component(id, x);
        }
        e.complete_component_texts(id);
        e.complete_component_texts(id); // a second call adds nothing
        let edited = e.build();
        let out = file(name, |p| drop(write_pcbdoc(&edited, &bytes, p).unwrap()));
        let back = read(&out);
        let c = back.component_by_designator(name).expect(name);
        let comment = if comment.is_empty() { " " } else { comment };
        let want = (vec![name.to_string()], vec![comment.to_string()], true);
        assert_eq!(strings(&back, c.id), want);
        assert_eq!((c.side, c.comment.as_str()), (side, comment));
    }
}

/// Whatever command adds a component: the writer gives it the strings it does not have. Several at once, with and
/// without strings, each get their own, and what the file held before stays byte for byte.
#[test]
fn the_writer_names_every_added_component() {
    let bytes = file("writer", |p| sample::write_sample_pcbdoc(p).unwrap());
    let b = read(&bytes);
    let (bare, r1) = nameless(&b, "R1");
    let bare = bare.build();
    let mut e = BoardBuilder::from_board(b.clone());
    let mut add = |name: &str, from: &Board, at: f64, side: Side| {
        let mut comp = from.component(r1).unwrap().clone();
        (comp.designator, comp.comment) = (name.into(), format!("{name} value"));
        let mut parts = from.component_parts(r1);
        for t in &mut parts.texts {
            match t.role {
                TextRole::Designator => t.text = comp.designator.clone(),
                TextRole::Comment => t.text = comp.comment.clone(),
                TextRole::Free => {}
            }
        }
        let id = e.add_component_copy(&comp, &parts);
        e.translate(id, Point::new(tr_model::mil(at), 0));
        if side == Side::Bottom {
            let x = e.board().component(id).unwrap().position.x;
            e.flip_component(id, x);
        }
    };
    add("R7", &bare, 200.0, Side::Top);
    add("R8", &b, 300.0, Side::Top);
    add("R9", &bare, 400.0, Side::Bottom);
    let edited = e.build();
    let out = file("named", |p| drop(write_pcbdoc(&edited, &bytes, p).unwrap()));
    let back = read(&out);
    for (name, hidden) in [("R7", true), ("R8", false), ("R9", true)] {
        let c = back.component_by_designator(name).expect(name);
        let (d, m, all_hidden) = strings(&back, c.id);
        assert_eq!((d, m), (vec![name.into()], vec![format!("{name} value")]));
        assert_eq!(all_hidden, hidden, "{name}");
        if hidden {
            let own = back.texts().iter().filter(|t| t.component == Some(c.id));
            assert!(own.clone().all(|t| t.position == c.position));
            assert!(own.clone().all(|t| t.mirrored == (c.side == Side::Bottom)));
        }
    }
    assert_eq!(back.texts().len(), b.texts().len() + 6);
    let (old, new) = (texts(&bytes), texts(&out));
    assert!(new.starts_with(&old), "the texts of the file stay");
}

/// A component of the file that has no strings and is not touched keeps none.
#[test]
fn a_component_of_the_file_is_left_alone() {
    let bytes = file("old", |p| sample::write_sample_pcbdoc(p).unwrap());
    // the four texts of the sample: those of MH1 are the last two
    let all = texts(&bytes);
    let length = |o: usize| u32::from_le_bytes(all[o..o + 4].try_into().unwrap()) as usize;
    let mut end = 0;
    for _ in 0..2 {
        end += 5 + length(end + 1);
        end += 4 + length(end);
    }
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut stream = c.create_stream("/Texts6/Data").unwrap();
    stream.write_all(&all[..end]).unwrap();
    drop(stream);
    c.flush().unwrap();
    let bare = c.into_inner().into_inner();
    let b = read(&bare);
    let mh = b.component_by_designator("MH1").unwrap().id;
    assert_eq!(strings(&b, mh).0.len(), 0);
    let mut e = BoardBuilder::from_board(b.clone());
    let track = b.tracks().iter().next().unwrap().id;
    e.track_mut(track).unwrap().width += tr_model::mil(1.0);
    let edited = e.build();
    let out = file("left", |p| drop(write_pcbdoc(&edited, &bare, p).unwrap()));
    assert_eq!(texts(&out), all[..end]);
}

/// The `Texts6` stream of a board file.
fn texts(bytes: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut d = Vec::new();
    let mut stream = c.open_stream("/Texts6/Data").unwrap();
    stream.read_to_end(&mut d).unwrap();
    d
}
