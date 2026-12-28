//! Q-496 review PR 229: board snippet files read from disk. A component placed absurdly far away is refused with a
//! reason instead of a panic (r1-1); insertion takes every object of the file – pours, and objects the View
//! Configuration hides – not only what the canvas picker finds (r1-2); what the reader skipped stays with the snippet
//! (r1-3). Generated sample board, files changed record by record.
use std::io::{Cursor, Read, Write};
use tr_edit::BoardEditor;
use tr_io_refeda::{board_footprint, pcbdoc, sample};
use tr_render::viewcfg::{self, ObjClass, ObjLook, ViewStyle};
use tr_ui::snippets::file::{self, Snippet};

fn dir(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("tr-ui-snippet-files-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// `file` with the stream `name` changed by `action`.
fn changed(file: &[u8], name: &str, action: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(file.to_vec())).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    action(&mut d);
    c.create_stream(name).unwrap().write_all(&d).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

fn board_of(s: Snippet) -> (tr_model::Board, Vec<u8>, Vec<String>) {
    match s {
        Snippet::Board(b, bytes, notes) => (*b, bytes, notes),
        Snippet::Sheet(..) => panic!("a sheet"),
    }
}

#[test]
fn a_component_too_far_away_is_refused_not_a_panic() {
    let d = dir("far");
    let src = d.join("far.PcbDoc");
    sample::write_sample_pcbdoc(&src).unwrap();
    let bytes = std::fs::read(&src).unwrap();
    // the first component record says X=-1e30mil: the reader saturates it
    let bytes = changed(&bytes, "/Components6/Data", |d| {
        let n = u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
        let mut p = tr_io_refeda::records::parse_props(&d[4..4 + n]);
        p.0.retain(|(k, _)| !k.eq_ignore_ascii_case("X"));
        p.0.push(("X".into(), "-1e30mil".into()));
        let mut raw = Vec::new();
        for (k, v) in p.0 {
            raw.extend_from_slice(format!("|{k}={v}").as_bytes());
        }
        raw.push(0);
        let mut out = (raw.len() as u32).to_le_bytes().to_vec();
        out.extend(raw);
        out.extend_from_slice(&d[4 + n..]);
        *d = out;
    });
    std::fs::write(&src, &bytes).unwrap();
    let (b, _) = pcbdoc::read_pcbdoc_bytes("far", &bytes).unwrap();
    let c = b.components().iter().next().unwrap().clone();
    assert!(c.position.x < -(1 << 60), "{:?}", c.position);
    let e = board_footprint::take_components(&b, &bytes, &[c.id]).unwrap_err();
    assert!(e.to_string().contains("too far from the origin"), "{e}");
    assert!(e.to_string().contains(&c.designator), "{e}");
    // inserting the file says why instead of taking the application down
    let (b, bytes, _) = board_of(file::read(&src).unwrap());
    let to = b.stackup().clone();
    let e = file::board_clip(b, &bytes, &to).unwrap_err();
    assert!(e.contains("too far from the origin"), "{e}");
}

#[test]
fn a_snippet_of_one_pour_can_be_inserted() {
    let d = dir("pour");
    sample::write_sample_project(&d).unwrap();
    let source = std::fs::read(d.join("Demo.PcbDoc")).unwrap();
    let (b, _) = pcbdoc::read_pcbdoc_bytes("source", &source).unwrap();
    let ed = BoardEditor::new(b);
    let polygon = ed.board.polygons().iter().next().unwrap().id;
    let out = d.join("pour.PcbDoc");
    let notes = file::write_board(&ed, || Ok(source.clone()), &[polygon.into()], &[], &out);
    assert_eq!(notes, Ok(vec![]));
    let (b, bytes, read) = board_of(file::read(&out).unwrap());
    assert_eq!(read, Vec::<String>::new());
    assert_eq!(b.polygons().len(), 1);
    let to = b.stackup().clone();
    let (clip, notes) = file::board_clip(b, &bytes, &to).unwrap();
    assert_eq!(clip.polygons.len(), 1);
    assert_eq!(clip.len(), 1, "only the pour, not its poured copper");
    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn hidden_objects_are_inserted_too() {
    let d = dir("hidden");
    sample::write_sample_project(&d).unwrap();
    let source = std::fs::read(d.join("Demo.PcbDoc")).unwrap();
    let (b, _) = pcbdoc::read_pcbdoc_bytes("source", &source).unwrap();
    let to = b.stackup().clone();
    let free = |k: Option<tr_model::ComponentId>| k.is_none();
    let tracks = (b.tracks().iter())
        .filter(|t| free(t.component) && !t.flags.polygon_fill && !t.flags.keepout)
        .count();
    assert!(tracks > 0, "the sample has free tracks");
    viewcfg::set_current(&ViewStyle::default());
    let (normal, notes) = file::board_clip(b.clone(), &source, &to).unwrap();
    let mut hidden = ViewStyle::default();
    // every kind hidden, or shown fully transparent
    for (n, k) in ObjClass::ALL.into_iter().enumerate() {
        let look = ObjLook {
            hidden: n % 2 == 0,
            transparency: 100,
            ..Default::default()
        };
        hidden.set_look(k, look);
    }
    viewcfg::set_current(&hidden);
    let seen = file::board_clip(b.clone(), &source, &to);
    viewcfg::set_current(&ViewStyle::default());
    let (seen, seen_notes) = seen.unwrap();
    assert_eq!(normal.tracks.len(), tracks);
    assert_eq!(
        seen.tracks.len(),
        tracks,
        "the view does not change the snippet"
    );
    assert_eq!(seen.polygons.len(), b.polygons().len());
    assert_eq!(seen.components.len(), b.components().len());
    assert_eq!(seen.len(), normal.len());
    assert_eq!(seen_notes, notes);
}

#[test]
fn what_the_reader_skipped_stays_with_the_snippet() {
    let d = dir("skipped");
    let p = d.join("damaged.PcbDoc");
    sample::write_sample_pcbdoc(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    // no components (the region writer check would refuse them) and one region record with a malformed outline
    let bytes = changed(&bytes, "/Components6/Data", Vec::clear);
    let bytes = changed(&bytes, "/Components6/Header", |d| d.fill(0));
    let bytes = changed(&bytes, "/Regions6/Data", |d| {
        let mut body = vec![0u8; 22];
        body[5..11].fill(255);
        body.extend_from_slice(&123456789u32.to_le_bytes());
        d.push(11);
        d.extend_from_slice(&(body.len() as u32).to_le_bytes());
        d.extend(body);
    });
    std::fs::write(&p, &bytes).unwrap();
    let (b, bytes, read) = board_of(file::read(&p).unwrap());
    assert!(
        read.iter()
            .any(|n| n.contains("region with a malformed outline")),
        "{read:?}"
    );
    // the valid objects still come along; the panel row and Messages get `read` (snippets.rs, library.rs)
    let to = b.stackup().clone();
    let (clip, _) = file::board_clip(b, &bytes, &to).unwrap();
    assert!(!clip.is_empty());
}
