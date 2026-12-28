//! Q-250 (review tracetium#1-r3-1): a count key of a schematic text record (`LocationCount` of a wire / polyline /
//! harness, `FontIdCount` of the sheet record) larger than the record itself is a damaged record – the SchDoc / SchLib
//! reader reports it as an error instead of reserving memory for the count (allocation abort) or looping over it.
//! A damaged `Additional` stream only drops the harness objects; `CompCount` of a SchLib header is capped by its
//! `LibRef<i>` entries.
use std::io::{Cursor, Read, Write};
use tr_io_refeda::schdoc::{read_schdoc_bytes, read_schdoc_bytes_reported};
use tr_io_refeda::schlib::{read_schlib_bytes, remove_schlib_component};

fn rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let mut v = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut v).unwrap();
    v
}

/// A copy of the compound file `bytes` with stream `name` replaced by `data`.
fn with_stream(bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).unwrap();
    c.create_stream(name).unwrap().write_all(data).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The text bodies (without the NUL) of a stream of text records.
fn text_records(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        let len = u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
        let body = &data[i + 4..i + 4 + len];
        out.push(String::from_utf8(body.strip_suffix(&[0]).unwrap_or(body).to_vec()).unwrap());
        i += 4 + len;
    }
    out
}

fn blank() -> Vec<u8> {
    tr_io_refeda::blank::blank_schdoc_bytes().unwrap()
}

/// The blank sheet with its sheet record's `FontIdCount` set to `fonts` and one wire with `LocationCount=count`.
fn sheet_with(count: &str, fonts: &str) -> Vec<u8> {
    let b = blank();
    let recs = text_records(&stream(&b, "/FileHeader"));
    assert_eq!(recs.len(), 2);
    let header = recs[0].replace("Weight=1", "Weight=2");
    let sheet = recs[1].replace("FontIdCount=1", &format!("FontIdCount={fonts}"));
    let mut data = rec(&header);
    data.extend(rec(&sheet));
    data.extend(rec(&format!(
        "|RECORD=27|LocationCount={count}|X1=300|Y1=450|X2=500|Y2=450|Color=8388608"
    )));
    with_stream(&b, "/FileHeader", &data)
}

/// The blank sheet plus an `Additional` stream with one signal harness of `LocationCount=count`.
fn sheet_with_additional(count: &str) -> Vec<u8> {
    let mut data =
        rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=1");
    data.extend(rec(&format!(
        "|RECORD=218|OwnerPartId=-1|LineWidth=1|Color=15187117|LocationCount={count}|X1=100|Y1=240|X2=300|Y2=240"
    )));
    with_stream(&sheet_with("2", "1"), "/Additional", &data)
}

fn sample_schlib() -> Vec<u8> {
    // one directory per call: the tests run in parallel
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tr_q250_lib_{}_{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&p).unwrap();
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

/// The sample SchLib with one polyline of `LOCATIONCOUNT=count` appended to the component `RES`.
fn schlib_with(count: &str) -> Vec<u8> {
    let b = sample_schlib();
    let mut data = stream(&b, "/RES/Data");
    data.extend(rec(&format!(
        "|RECORD=6|OWNERPARTID=1|LOCATIONCOUNT={count}|X1=-10|Y1=0|X2=10|Y2=0|COLOR=128"
    )));
    with_stream(&b, "/RES/Data", &data)
}

fn format_error(e: tr_io_refeda::Error, key: &str) {
    let msg = e.to_string();
    assert!(
        msg.contains(key) && msg.contains("exceeds the record"),
        "unexpected error: {msg}"
    );
}

#[test]
fn valid_files_read_back_unchanged() {
    let s = read_schdoc_bytes("Sheet1.SchDoc", &blank()).unwrap();
    assert_eq!(s.objects.len(), 1);
    assert_eq!(s.fonts.len(), 1);
    let s = read_schdoc_bytes("t.SchDoc", &sheet_with("2", "1")).unwrap();
    assert_eq!(s.objects.len(), 2);
    assert_eq!(s.objects[1].points.len(), 2);
    let s = read_schdoc_bytes("t.SchDoc", &sheet_with_additional("2")).unwrap();
    assert_eq!(s.additional.len(), 1);
    assert_eq!(s.additional[0].points.len(), 2);
    let lib = read_schlib_bytes(&sample_schlib()).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].name, "RES");
    let lib = read_schlib_bytes(&schlib_with("2")).unwrap();
    assert_eq!(lib[0].objects.last().unwrap().points.len(), 2);
}

#[test]
fn location_count_larger_than_the_record_is_an_error() {
    for n in ["2000000000", &i64::MAX.to_string(), "4294967295"] {
        let e = read_schdoc_bytes("t.SchDoc", &sheet_with(n, "1")).unwrap_err();
        format_error(e, "LocationCount");
        let e = read_schlib_bytes(&schlib_with(n)).unwrap_err();
        format_error(e, "LocationCount");
    }
    // a negative count stays 0 points, as before
    let s = read_schdoc_bytes("t.SchDoc", &sheet_with("-5", "1")).unwrap();
    assert!(s.objects[1].points.is_empty());
    let lib = read_schlib_bytes(&schlib_with("-5")).unwrap();
    assert!(lib[0].objects.last().unwrap().points.is_empty());
}

#[test]
fn font_id_count_larger_than_the_sheet_record_is_an_error() {
    for n in ["2000000000", &i64::MAX.to_string()] {
        let e = read_schdoc_bytes("t.SchDoc", &sheet_with("2", n)).unwrap_err();
        format_error(e, "FontIdCount");
    }
    let s = read_schdoc_bytes("t.SchDoc", &sheet_with("2", "-5")).unwrap();
    assert!(s.fonts.is_empty());
}

#[test]
fn damaged_additional_stream_drops_only_the_harness_objects() {
    let good = sheet_with_additional("2");
    let data = stream(&good, "/Additional");
    let cut = |n: usize| with_stream(&good, "/Additional", &data[..data.len() - n]);
    let header = data.len() - rec(&text_records(&data)[1]).len();
    let no_header = with_stream(&good, "/Additional", &data[header..]);
    for (bytes, why) in [
        (sheet_with_additional("2000000000"), "exceeds the record"),
        (cut(5), "runs past the end"),
        (cut(data.len() - 3), "harness objects not loaded"),
        (no_header, "missing header record"),
    ] {
        let (mut s, notes) = read_schdoc_bytes_reported("t.SchDoc", &bytes).unwrap();
        assert!(s.additional.is_empty());
        assert_eq!(s.objects.len(), 2);
        assert_eq!(s.objects[1].points.len(), 2);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with("harness objects not loaded: "));
        assert!(notes[0].contains(why), "{notes:?}");

        // a save keeps the stream as it is
        s.objects[1].deleted = true;
        assert_eq!(
            stream(&saved(&s, &bytes), "/Additional"),
            stream(&bytes, "/Additional")
        );
    }
    // left over at the end: what was read stays, and it is said
    let more = with_stream(&good, "/Additional", &[&data[..], &[1, 2]].concat());
    let (s, notes) = read_schdoc_bytes_reported("t.SchDoc", &more).unwrap();
    assert_eq!((s.additional.len(), notes.len()), (1, 1), "{notes:?}");
    // nothing to say: a sound stream, one with its header alone, an empty one, none
    let alone = with_stream(&good, "/Additional", &data[..header]);
    let empty = with_stream(&good, "/Additional", &[]);
    for bytes in [good.clone(), alone, empty, sheet_with("2", "1")] {
        let (_, notes) = read_schdoc_bytes_reported("t.SchDoc", &bytes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
    }
}

/// The compound file of `s` saved over `template`.
fn saved(s: &tr_model::sch::Sheet, template: &[u8]) -> Vec<u8> {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tr_harness_{}_{k}.SchDoc", std::process::id()));
    tr_io_refeda::schdoc::write_schdoc(s, Some(template), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}

#[test]
fn comp_count_larger_than_the_header_list_is_capped() {
    let b = sample_schlib();
    let recs = text_records(&stream(&b, "/FileHeader"));
    assert_eq!(recs.len(), 1);
    let header = recs[0].replace("CompCount=1", "CompCount=2000000000");
    assert_ne!(header, recs[0]);
    let b = with_stream(&b, "/FileHeader", &rec(&header));
    let dir = std::env::temp_dir().join(format!("tr_q250_rm_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Removed.SchLib");
    remove_schlib_component(&b, "RES", &p).unwrap();
    let back = std::fs::read(&p).unwrap();
    assert!(read_schlib_bytes(&back).unwrap().is_empty());
    let h = text_records(&stream(&back, "/FileHeader"));
    assert!(h[0].split('|').any(|kv| kv == "CompCount=0"), "{}", h[0]);
    assert!(!h[0].contains("LibRef0"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `bytes` with `from` in the stream `name` replaced by `to`; the length of its record follows.
fn replaced(bytes: &[u8], name: &str, from: &str, to: &str) -> Vec<u8> {
    let records = text_records(&stream(bytes, name));
    assert!(records.iter().any(|r| r.contains(from)), "{from}");
    let data: Vec<u8> = (records.iter())
        .flat_map(|r| rec(&r.replace(from, to)))
        .collect();
    with_stream(bytes, name, &data)
}

/// A position or size that no coordinate holds is damage: the file is refused with the record and the key, also where the
/// number itself is too long to be read.
#[test]
fn a_position_beyond_the_coordinate_range_is_an_error() {
    let refused = |e: tr_io_refeda::Error, what: &str| {
        let msg = e.to_string();
        assert!(msg.contains(what) && msg.contains("out of range"), "{msg}");
    };
    let sheet = sheet_with("2", "1");
    let long = "9".repeat(40);
    for n in ["FIRST", "-FIRST", "9223372036854775807", &long] {
        let n = &n.replace("FIRST", &(i64::MAX / 25_400_000 + 1).to_string());
        for (from, key) in [("|X1=300", "X1"), ("|Y2=450", "Y2")] {
            let bad = replaced(&sheet, "/FileHeader", from, &format!("|{key}={n}"));
            let e = read_schdoc_bytes("t.SchDoc", &bad).unwrap_err();
            refused(e, &format!("record 1: {key} {}", &n[..n.len().min(24)]));
        }
        for key in ["Location.X", "Corner.Y", "Radius", "XSize", "Width"] {
            let bad = replaced(&sheet, "/FileHeader", "|X1=300", &format!("|{key}={n}"));
            refused(read_schdoc_bytes("t.SchDoc", &bad).unwrap_err(), key);
        }
        let data = [
            stream(&sample_schlib(), "/RES/Data"),
            rec(&format!("|RECORD=6|LOCATIONCOUNT=1|X1={n}|Y1=0")),
        ];
        let bad = with_stream(&sample_schlib(), "/RES/Data", &data.concat());
        refused(read_schlib_bytes(&bad).unwrap_err(), "X1");
    }
    // only the sum is beyond: the fraction, and the corner of a sheet symbol
    let last = i64::MAX / 25_400_000;
    for (more, key) in [
        (format!("|X1={last}|X1_Frac=99999"), "X1"),
        ("|X1_Frac=9223372036854775807".to_string(), "X1"),
        (format!("|Location.X={last}|XSize=1"), "XSize"),
        (format!("|Location.Y=-{last}|YSize=1"), "YSize"),
    ] {
        let bad = replaced(&sheet, "/FileHeader", "|X1=300", &more);
        refused(read_schdoc_bytes("t.SchDoc", &bad).unwrap_err(), key);
    }
    // the last number in the range, also as a larger one less a fraction, and a key that is no length
    let more = format!("|X1={}|X1_Frac=-100000", last + 1);
    let good = replaced(&sheet, "/FileHeader", "|X1=300", &more);
    let s = read_schdoc_bytes("t.SchDoc", &good).unwrap();
    assert_eq!(s.objects[1].points[0].x, last * 25_400_000);
    let more = format!("|X1={last}|UniqueID=99999999999999999999");
    let good = replaced(&sheet, "/FileHeader", "|X1=300", &more);
    let s = read_schdoc_bytes("t.SchDoc", &good).unwrap();
    assert_eq!(s.objects[1].points[0].x, last * 25_400_000);
}

/// Of the harness objects only the damaged ones are left out, with those they own; the rest stays at its index. It is
/// said, and a save of the sheet keeps the whole stream.
#[test]
fn a_harness_object_beyond_the_coordinate_range_is_left_out_alone_and_said() {
    let records = [
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=5",
        "|RECORD=218|LocationCount=2|X1=100|Y1=240|X2=99999999999999|Y2=240",
        "|RECORD=215|Location.X=100|Location.Y=99999999999999999999|XSize=60|YSize=50",
        "|RECORD=216|OwnerIndex=1|OwnerIndexAdditionalList=T|Name=SCL",
        "|RECORD=218|LocationCount=2|X1=100|Y1=300|X2=300|Y2=300",
        "|RECORD=215|Location.X=100|Location.Y=500|XSize=60|YSize=50",
    ];
    let data: Vec<u8> = records.iter().flat_map(|r| rec(r)).collect();
    let bytes = with_stream(&sheet_with("2", "1"), "/Additional", &data);
    let mut s = read_schdoc_bytes("t.SchDoc", &bytes).unwrap();
    assert_eq!(s.objects.len(), 2);
    let gone: Vec<bool> = s.additional.iter().map(|o| o.deleted).collect();
    assert_eq!(gone, [true, true, true, false, false]);
    assert_eq!(s.additional[3].points[1].x, 300 * 25_400_000);
    let said = tr_io_refeda::sheet_range::left_out(&s);
    assert_eq!(said.len(), 3);
    assert!(said[0].contains("record 0: X2 99999999999999 is out of range"));
    assert!(said[1].contains("record 1: Location.Y 99999999999999999999"));
    assert!(said[2].contains("record 2 belongs to one"));
    let whole = read_schdoc_bytes("t.SchDoc", &sheet_with_additional("2")).unwrap();
    assert!(tr_io_refeda::sheet_range::left_out(&whole).is_empty());

    s.objects[1].deleted = true;
    let saved = saved(&s, &bytes);
    assert_eq!(
        read_schdoc_bytes("t.SchDoc", &saved).unwrap().objects.len(),
        1
    );
    assert_eq!(stream(&saved, "/Additional"), data);
}

/// Fixed-seed fuzz case: 64 random counts in 0..=u32::MAX (half of them folded below 64 so the accepting path is
/// exercised too) for each of the three keys. Counts within the record read with at most that many items; larger
/// ones are errors (resp. no harness objects) – never an abort.
#[test]
fn random_counts_never_abort() {
    let mut x: u64 = 0x5DEE_CE66_D1CE_4E5B;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let r = (x >> 16) as u32;
        if x & 1 == 0 {
            r % 64
        } else {
            r
        }
    };
    let lib_body =
        rec("|RECORD=6|OWNERPARTID=1|LOCATIONCOUNT=0|X1=-10|Y1=0|X2=10|Y2=0|COLOR=128").len() - 4;
    for _ in 0..64 {
        // LocationCount of a wire
        let n = next();
        let body =
            format!("|RECORD=27|LocationCount={n}|X1=300|Y1=450|X2=500|Y2=450|Color=8388608").len()
                + 1;
        match read_schdoc_bytes("t.SchDoc", &sheet_with(&n.to_string(), "1")) {
            Ok(s) => {
                assert!(n as usize <= body, "count {n} accepted");
                assert!(s.objects[1].points.len() <= n as usize);
            }
            Err(e) => {
                assert!(n as usize > body, "count {n} rejected");
                format_error(e, "LocationCount");
            }
        }
        // FontIdCount of the sheet record
        let n = next();
        match read_schdoc_bytes("t.SchDoc", &sheet_with("2", &n.to_string())) {
            Ok(s) => assert_eq!(s.fonts.len(), n as usize),
            Err(e) => format_error(e, "FontIdCount"),
        }
        // LocationCount of a SchLib polyline
        let n = next();
        let body = lib_body + n.to_string().len() - 1;
        match read_schlib_bytes(&schlib_with(&n.to_string())) {
            Ok(lib) => {
                assert!(n as usize <= body, "count {n} accepted");
                assert!(lib[0].objects.last().unwrap().points.len() <= n as usize);
            }
            Err(e) => {
                assert!(n as usize > body, "count {n} rejected");
                format_error(e, "LocationCount");
            }
        }
    }
}
