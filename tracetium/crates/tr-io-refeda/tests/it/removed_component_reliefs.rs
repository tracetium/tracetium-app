//! A component goes from a board that has thermal relief conductors moved by hand (Q-438). The stream that keeps them,
//! `CustomReliefs`, was not known to the removal, so every such file – with an empty stream too – refused it.
use crate::pad_via_mask_records::{pad_id, read, streams, Tmp};
use tr_model::BoardBuilder;

const DATA: &str = "/CustomReliefs/Data";
const HEADER: &str = "/CustomReliefs/Header";

fn record(kind: &str, index: &str) -> String {
    format!("|PRIMITIVEINDEX={index}|OBJECTID={kind}|LAYERTORELIEF0LAYER=TOP|LAYERTORELIEF0CR0_PARAM=0.750000|LAYERTORELIEF0CR0_INDEX=2")
}

fn stream_of(records: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records {
        out.extend(u32::try_from(r.len() + 1).unwrap().to_le_bytes());
        out.extend(r.as_bytes());
        out.push(0);
    }
    out
}

fn with_reliefs(file: &[u8], count: usize, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    c.create_storage("/CustomReliefs").unwrap();
    let header = u32::try_from(count).unwrap().to_le_bytes();
    for (name, bytes) in [(HEADER, &header[..]), (DATA, data)] {
        std::io::Write::write_all(&mut c.create_stream(name).unwrap(), bytes).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// Records by kind and number.
type Lands = [(&'static str, &'static str)];

/// `file` saved without its component R1, which has the pads 0 and 1.
fn without_r1(t: &Tmp, file: &[u8]) -> Result<Vec<u8>, String> {
    let mut b = BoardBuilder::from_board(read(file));
    let r1 = b.board().pad(pad_id(b.board(), 0)).unwrap().component;
    b.remove(r1.unwrap());
    t.save(b.board(), file)
}

#[test]
fn a_component_goes_and_the_other_lands_keep_their_moved_conductors() {
    let t = Tmp::new("removed_reliefs");
    let sample = t.sample();
    let cases: [(&Lands, &Lands); 3] = [
        (&[], &[]),
        (&[("Pad", "0")], &[]),
        (
            &[("Pad", "3"), ("Pad", "1"), ("Via", "0"), ("Pad", "2")],
            &[("Pad", "1"), ("Via", "0"), ("Pad", "0")],
        ),
    ];
    let list = |of: &Lands| of.iter().map(|(k, i)| record(k, i)).collect::<Vec<_>>();
    for (before, after) in cases {
        let file = with_reliefs(&sample, before.len(), &stream_of(&list(before)));
        let s = streams(&without_r1(&t, &file).unwrap());
        assert_eq!(s[DATA], stream_of(&list(after)));
        assert_eq!(s[HEADER], u32::try_from(after.len()).unwrap().to_le_bytes());
    }
}

#[test]
fn moved_conductors_that_cannot_be_read_refuse_the_removal() {
    let t = Tmp::new("removed_reliefs_bad");
    let sample = t.sample();
    let good = stream_of(&[record("Pad", "3")]);
    let bad = [
        stream_of(&[record("Fill", "3")]),
        stream_of(&[record("Pad", "x")]),
        stream_of(&[record("Pad", "3").replace("|OBJECTID=Pad", "")]),
        good[..good.len() - 5].to_vec(),
        vec![1, 2],
    ];
    for data in bad {
        let e = without_r1(&t, &with_reliefs(&sample, 1, &data)).unwrap_err();
        assert!(e.contains("CustomReliefs cannot be read"), "{e}");
    }
}
