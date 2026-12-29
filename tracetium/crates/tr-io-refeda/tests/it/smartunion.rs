//! SmartUnions (docs/smartunion.md): reader + writer rule for parametric rectangles (union type 9) on a SYNTHETIC board –
//! the sample PcbDoc with its tracks replaced by a 4-track rectangle that is a member of union 5.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, SmartUnion};

pub(crate) fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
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

pub(crate) fn stream<'a>(s: &'a [(String, Vec<u8>)], key: &str) -> &'a [u8] {
    &s.iter()
        .find(|(n, _)| n.trim_start_matches('/') == key)
        .unwrap()
        .1
}

fn text_rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut r = (b.len() as u32).to_le_bytes().to_vec();
    r.extend(b);
    r
}

const UNION: &str = "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|UNIONINDEX=5|X1=100mil|Y1=100mil|X2=900mil|Y2=700mil|ROTATION= 0.00000000000000E+0000|UNIONTYPE=9|FUNIONINDEX=5|X1=100mil|Y1=100mil|PLACEHOLDERX=0mil|PLACEHOLDERY=0mil|PRIMITIVESLOCKED=TRUE|CORNERMODE=0|LINEWIDTH=100000|CHAMFERFILLETSIZE=0";

/// Synthetic file: one free union (index 1, type 2) and the rectangle union 5 whose 4 member tracks (width 10 mil,
/// corners 100,100 – 900,700 mil inset by half the width) replace the sample's tracks.
fn union_file() -> Vec<u8> {
    file_with(UNION)
}

/// The same file with another record for union 5.
pub(crate) fn file_with(record: &str) -> Vec<u8> {
    let dir = tmpdir("in");
    let p = dir.join("su.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let mut s = streams(&bytes);
    let tpl = stream(&s, "Tracks6/Data").to_vec();
    let body0 = tpl[5..].to_vec();
    let mut data = Vec::new();
    let h = 5.0;
    for (a, b) in [
        ((100.0, 100.0 + h), (900.0, 100.0 + h)),
        ((100.0, 700.0 - h), (900.0, 700.0 - h)),
        ((900.0 - h, 100.0), (900.0 - h, 700.0)),
        ((100.0 + h, 100.0), (100.0 + h, 700.0)),
    ] {
        let mut body = body0.clone();
        for (o, v) in [(13, a.0), (17, a.1), (21, b.0), (25, b.1), (29, 10.0)] {
            body[o..o + 4].copy_from_slice(&((v * 10000.0f64).round() as i32).to_le_bytes());
        }
        body[3..5].copy_from_slice(&0xffffu16.to_le_bytes()); // no net
        body[36..40].copy_from_slice(&5u32.to_le_bytes());
        data.push(tpl[0]);
        data.extend((body.len() as u32).to_le_bytes());
        data.extend(body);
    }
    let mut names = 1u32.to_le_bytes().to_vec();
    names.extend(5u32.to_le_bytes());
    let w: Vec<u8> = "Rectangles\0"
        .encode_utf16()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    names.extend((w.len() as u32).to_le_bytes());
    names.extend(w);
    let mut unions = text_rec("|UNIONINDEX=1|UNIONTYPE=2");
    unions.extend(text_rec(record));
    for (n, d) in s.iter_mut() {
        match n.trim_start_matches('/') {
            "Tracks6/Data" => *d = data.clone(),
            "Tracks6/Header" => *d = 4u32.to_le_bytes().to_vec(),
            _ => {}
        }
    }
    s.push(("/SmartUnions/Header".into(), 2u32.to_le_bytes().to_vec()));
    s.push(("/SmartUnions/Data".into(), unions));
    s.push(("/UnionNames/Header".into(), 1u32.to_le_bytes().to_vec()));
    s.push(("/UnionNames/Data".into(), names));
    let q = dir.join("su2.PcbDoc");
    tr_io_refeda::records::write_compound_like(&q, Some(&bytes), &s).unwrap();
    let out = std::fs::read(&q).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn tmpdir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "tr_su_{tag}_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rect(b: &Board) -> &SmartUnion {
    b.smart_unions().iter().find(|u| u.index == 5).unwrap()
}

#[test]
fn reader_lists_unions_and_member_indices() {
    let (b, _) = read_pcbdoc_bytes("su", &union_file()).unwrap();
    assert_eq!(b.smart_unions().len(), 2);
    let u = rect(&b);
    assert_eq!((u.kind, u.name.as_str()), (9, "Rectangles"));
    assert_eq!(u.param("X2"), Some("900mil"));
    assert_eq!(
        u.params.iter().filter(|(k, _)| k == "X1").count(),
        2,
        "repeated keys kept"
    );
    assert!(b.tracks().iter().all(|t| t.union_index == 5));
}

pub(crate) fn save(edited: &Board, file: &[u8]) -> (Board, Vec<u8>) {
    let dir = tmpdir("out");
    let out = dir.join("out.PcbDoc");
    write_pcbdoc(edited, file, &out).unwrap();
    let w = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (read_pcbdoc_bytes("su", &w).unwrap().0, w)
}

#[test]
fn moving_one_member_detaches_the_whole_rectangle() {
    let file = union_file();
    let (b, _) = read_pcbdoc_bytes("su", &file).unwrap();
    let first = b.tracks().iter().next().unwrap().id;
    let mut e = BoardBuilder::from_board(b.clone());
    let t = e.track_mut(first).unwrap();
    t.start.x += mil(5.0);
    t.end.x += mil(5.0);
    let (back, w) = save(&e.build(), &file);
    // every member left the union (RefEDA would otherwise regenerate the old rectangle – oracle RT1c V1) …
    assert!(back.tracks().iter().all(|t| t.union_index == 0));
    // … and the union record is gone, the other union stays
    assert_eq!(back.smart_unions().len(), 1);
    assert_eq!(back.smart_unions()[0].index, 1);
    assert_eq!(
        stream(&streams(&w), "SmartUnions/Header"),
        1u32.to_le_bytes()
    );
    let moved = back.tracks().iter().next().unwrap();
    assert_eq!(moved.start.x, mil(105.0));
    assert_eq!(moved.end.x, mil(905.0));
}

#[test]
fn moving_all_members_translates_the_union() {
    let file = union_file();
    let (b, _) = read_pcbdoc_bytes("su", &file).unwrap();
    let mut e = BoardBuilder::from_board(b.clone());
    let ids: Vec<_> = b.tracks().iter().map(|t| t.id).collect();
    for id in ids {
        let t = e.track_mut(id).unwrap();
        t.start.x += mil(5.0);
        t.end.x += mil(5.0);
        t.start.y -= mil(2.5);
        t.end.y -= mil(2.5);
    }
    let (back, _) = save(&e.build(), &file);
    assert!(back.tracks().iter().all(|t| t.union_index == 5));
    let u = rect(&back);
    let x: Vec<_> = u
        .params
        .iter()
        .filter(|(k, _)| k.len() == 2 && (k.starts_with('X') || k.starts_with('Y')))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    assert_eq!(
        x.join("|"),
        "X1=105mil|Y1=97.5mil|X2=905mil|Y2=697.5mil|X1=105mil|Y1=97.5mil"
    );
    assert_eq!(u.param("LINEWIDTH"), Some("100000"));
}

#[test]
fn untouched_board_keeps_the_union_stream() {
    let file = union_file();
    let (b, _) = read_pcbdoc_bytes("su", &file).unwrap();
    let (back, w) = save(&b, &file);
    assert_eq!(back.smart_unions(), b.smart_unions());
    assert_eq!(
        stream(&streams(&w), "SmartUnions/Data"),
        stream(&streams(&file), "SmartUnions/Data")
    );
}
