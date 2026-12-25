//! Strings with an automatic place (`NAMEAUTOPOSITION` / `COMMENTAUTOPOSITION`, Q-137) are read, and saved where the
//! editor put them: with their own position and angle, not turned with their component.
use std::io::{Cursor, Read, Write};
use tr_io_refeda::{pcbdoc::read_pcbdoc_bytes, pcbwrite::write_pcbdoc, sample};
use tr_model::auto_text::AutoPlace;
use tr_model::{mil, Board, BoardBuilder, ComponentId, Point, Text, TextId, TextRole};

const COMPONENTS: &str = "/Components6/Data";
const TEXTS: &str = "/Texts6/Data";

fn file(write: impl FnOnce(&std::path::Path)) -> Vec<u8> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("tr_auto_{}_{n}.PcbDoc", std::process::id()));
    write(&p);
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

fn save(b: &Board, template: &[u8]) -> Vec<u8> {
    file(|p| drop(write_pcbdoc(b, template, p).unwrap()))
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("T", bytes).unwrap().0
}

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    d
}

fn with_stream(bytes: &[u8], name: &str, d: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).unwrap();
    c.create_stream(name).unwrap().write_all(d).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The sample board whose first component (R1) has `keys` in its record.
fn sample_with(keys: &str) -> Vec<u8> {
    let bytes = file(|p| sample::write_sample_pcbdoc(p).unwrap());
    let d = stream(&bytes, COMPONENTS);
    let n = u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
    let mut text = d[4..4 + n].to_vec();
    let end = text.iter().rposition(|b| *b != 0).unwrap() + 1;
    text.splice(end..end, keys.bytes());
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend(text);
    out.extend(&d[4 + n..]);
    with_stream(&bytes, COMPONENTS, &out)
}

fn r1(b: &Board) -> ComponentId {
    b.component_by_designator("R1").unwrap().id
}

fn string(b: &Board, role: TextRole) -> &Text {
    let of = |t: &&Text| t.component == Some(r1(b)) && t.role == role;
    b.texts().iter().find(of).unwrap()
}

/// Every text of the saved board is where the editor had it.
fn same_texts(back: &Board, edited: &Board) {
    assert_eq!(back.texts().len(), edited.texts().len());
    for (a, b) in back.texts().iter().zip(edited.texts().iter()) {
        assert_eq!(a, b);
    }
}

#[test]
fn the_numbers_of_the_component_record_are_read() {
    for (keys, name, comment) in [
        ("", None, None),
        ("|NAMEAUTOPOSITION=0|COMMENTAUTOPOSITION=0", None, None),
        (
            "|NAMEAUTOPOSITION=1|COMMENTAUTOPOSITION=9",
            Some(1),
            Some(9),
        ),
        ("|NAMEAUTOPOSITION=10|COMMENTAUTOPOSITION=x", None, None),
        ("|COMMENTAUTOPOSITION=5", None, Some(5)),
    ] {
        let b = read(&sample_with(keys));
        let code = |role| string(&b, role).auto_place.map(AutoPlace::code);
        assert_eq!(code(TextRole::Designator), name, "{keys}");
        assert_eq!(code(TextRole::Comment), comment, "{keys}");
    }
}

/// A board nobody turned anything on: saved with a change elsewhere, its components and texts stay byte for byte.
#[test]
fn what_is_not_turned_stays_byte_for_byte() {
    let bytes = sample_with("|NAMEAUTOPOSITION=4|COMMENTAUTOPOSITION=2");
    let mut e = BoardBuilder::from_board(read(&bytes));
    let top = tr_model::Layer::Copper(0);
    e.add_track(
        top,
        Point::mil(100.0, 100.0),
        Point::mil(200.0, 100.0),
        mil(10.0),
        None,
    );
    let out = save(e.board(), &bytes);
    for s in [COMPONENTS, TEXTS] {
        assert_eq!(stream(&out, s), stream(&bytes, s), "{s}");
    }
    // another component moves: the texts of R1 stay
    let mut e = BoardBuilder::from_board(read(&bytes));
    let mh = e.board().component_by_designator("MH1").unwrap().id;
    e.translate(mh, Point::mil(5.0, 0.0));
    let edited = e.build();
    let back = read(&save(&edited, &bytes));
    for role in [TextRole::Designator, TextRole::Comment] {
        assert_eq!(string(&back, role), string(&edited, role));
    }
}

#[test]
fn turned_flipped_moved_and_renamed_components_are_saved_with_their_strings_in_place() {
    let bytes = sample_with("|NAMEAUTOPOSITION=1|COMMENTAUTOPOSITION=6");
    let orig = read(&bytes);
    let c = r1(&orig);
    let at = orig.component(c).unwrap().position;
    type Step = fn(&mut BoardBuilder, ComponentId, Point);
    let turn: Step = |b, c, at| assert!(b.turn_component(c, at, 90.0));
    let flip: Step = |b, c, at| assert!(b.turn_over_component(c, at.x));
    let shift: Step = |b, c, _| assert!(b.translate(c, Point::mil(33.0, -7.0)));
    let rename: Step = |b, c, _| {
        let t = string(b.board(), TextRole::Designator).id;
        b.text_mut(t).unwrap().text = "R1000".into();
        b.component_mut(c).unwrap().designator = "R1000".into();
        b.component_mut(c)
            .unwrap()
            .parameters
            .insert("SourceDesignator".into(), "R1".into());
    };
    let steps: [&[Step]; 8] = [
        &[turn],
        &[flip],
        &[turn, turn, shift],
        &[flip, turn, shift],
        &[turn, turn, turn, turn],
        &[rename],
        &[turn, flip, shift, rename],
        &[rename, turn],
    ];
    for (k, steps) in steps.iter().enumerate() {
        let mut e = BoardBuilder::from_board(orig.clone());
        for s in *steps {
            s(&mut e, c, at);
        }
        let edited = e.build();
        let out = save(&edited, &bytes);
        let back = read(&out);
        same_texts(&back, &edited);
        assert_eq!(back.component(c), edited.component(c), "case {k}");
        // once more over its own file: nothing left to change
        assert_eq!(stream(&save(&back, &out), TEXTS), stream(&out, TEXTS));
    }
}

/// A text that stands by an alignment point (byte 240) keeps it at the same spot of the string: bytes 244 / 248 go with
/// the new place, and the angle that did not turn.
#[test]
fn the_alignment_point_goes_to_the_new_place_too() {
    let bytes = sample_with("|NAMEAUTOPOSITION=8");
    let mut d = stream(&bytes, TEXTS);
    let i32_at = |d: &[u8], o: usize| i32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    // the first record is R1's designator: its middle 20 mil right of and 15 mil above its position
    let g = 5;
    let point = |d: &[u8]| {
        (
            i32_at(d, g + 244) - i32_at(d, g + 13),
            i32_at(d, g + 248) - i32_at(d, g + 17),
        )
    };
    let (x, y) = (i32_at(&d, g + 13) + 200_000, i32_at(&d, g + 17) + 150_000);
    (d[g + 132], d[g + 240]) = (5, 1);
    d[g + 244..g + 248].copy_from_slice(&x.to_le_bytes());
    d[g + 248..g + 252].copy_from_slice(&y.to_le_bytes());
    let bytes = with_stream(&bytes, TEXTS, &d);
    let orig = read(&bytes);
    let c = r1(&orig);
    let at = orig.component(c).unwrap().position;
    let t: TextId = string(&orig, TextRole::Designator).id;
    for flip in [false, true] {
        let mut e = BoardBuilder::from_board(orig.clone());
        if flip {
            e.turn_over_component(c, at.x);
        } else {
            e.turn_component(c, at, 90.0);
        }
        let edited = e.build();
        assert_ne!(
            edited.texts().get(t).unwrap().position,
            orig.texts().get(t).unwrap().position
        );
        let out = stream(&save(&edited, &bytes), TEXTS);
        assert_eq!((out[g + 132], out[g + 240]), (5, 1));
        let along = if flip { -200_000 } else { 200_000 };
        assert_eq!(point(&out), (along, 150_000), "flip {flip}");
    }
}

/// A copy of the component keeps its places in the file.
#[test]
fn a_copied_component_is_saved_with_its_numbers() {
    let bytes = sample_with("|NAMEAUTOPOSITION=7|COMMENTAUTOPOSITION=3");
    let b = read(&bytes);
    for (name, turned) in [("R7", false), ("R8", true)] {
        let mut comp = b.component(r1(&b)).unwrap().clone();
        comp.designator = name.into();
        let mut parts = b.component_parts(r1(&b));
        for t in &mut parts.texts {
            if t.role == TextRole::Designator {
                t.text = name.into();
            }
        }
        let mut e = BoardBuilder::from_board(b.clone());
        let c = e.add_component_copy(&comp, &parts);
        e.translate(c, Point::mil(300.0, 0.0));
        if turned {
            let at = e.board().component(c).unwrap().position;
            e.turn_component(c, at, 90.0);
        }
        let edited = e.build();
        let back = read(&save(&edited, &bytes));
        let of = |b: &Board| {
            let c = b.component_by_designator(name).unwrap().id;
            let own = b.texts().iter().filter(|t| t.component == Some(c));
            let mut v: Vec<_> = own
                .map(|t| (t.text.clone(), t.position, t.rotation as i32, t.auto_place))
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        assert_eq!(of(&back), of(&edited), "{name}");
        assert!(of(&back).iter().all(|t| t.3.is_some()));
    }
}
