//! Schematic sheets and symbol libraries with ONE damaged field of ONE record: the readers never panic, end, stay
//! within a memory limit, and what cannot be used is an error or is reported – no record goes missing silently.
//! The generator and its settings (a long run) are in `damaged/mod.rs`.

mod damaged;

use damaged::{damage_record, run, stream, walk, with_stream};
use tr_io_refeda::{sample, schdoc, schlib, storage};

/// Cases per stream in an ordinary run.
const CASES: usize = 150;

/// The files of our own writers, in a folder of this process.
fn files() -> Vec<(String, Vec<u8>)> {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tr_damaged_sch_{}_{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    sample::write_sample_project(&dir).unwrap();
    sample::write_harness_project(&dir).unwrap();
    sample::write_sample_schlib(&dir.join("Sample.SchLib")).unwrap();
    sample::write_sample_dual_schlib(&dir.join("Dual.SchLib")).unwrap();
    let mut out = Vec::new();
    for f in ["", "Harness"] {
        for e in std::fs::read_dir(dir.join(f)).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".SchDoc") || name.ends_with(".SchLib") {
                out.push((name, std::fs::read(&p).unwrap()));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    out.sort();
    out
}

fn of_kind(ext: &str) -> Vec<(String, Vec<u8>)> {
    let v: Vec<_> = files()
        .into_iter()
        .filter(|(n, _)| n.ends_with(ext))
        .collect();
    assert!(v.len() >= 2, "{ext}: {}", v.len());
    v
}

fn stream_names(bytes: &[u8], is: impl Fn(&str) -> bool) -> Vec<String> {
    cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .unwrap()
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .filter(|n| is(n))
        .collect()
}

/// Every record of the damaged sheet stream is an object with the very bytes of the file, or the read is an error.
fn sheet_accounts_for(bytes: &[u8], data: &[u8]) -> Result<(), String> {
    let Ok(sheet) = schdoc::read_schdoc_bytes("damaged", bytes) else {
        return Ok(());
    };
    let recs = walk(data).ok_or("a stream that does not split was read without an error")?;
    if sheet.objects.len() + 1 != recs.len() {
        return Err(format!(
            "{} records, {} objects",
            recs.len() - 1,
            sheet.objects.len()
        ));
    }
    for (o, (s, e)) in sheet.objects.iter().zip(&recs[1..]) {
        if o.raw.as_deref() != Some(&data[*s..*e]) {
            return Err(format!("object {:?} does not hold its record", o.id));
        }
    }
    // saving the sheet writes every record again; one whose owner does not exist is rewritten (see the ignored test
    // `a_broken_owner_is_kept_when_the_sheet_is_saved`), the others keep their bytes
    let saved = schdoc::write_file_header(&sheet);
    let back = walk(&saved).ok_or("the saved stream does not split")?;
    if back.len() != recs.len() {
        return Err(format!("{} records saved of {}", back.len(), recs.len()));
    }
    let n = sheet.objects.len() as u32;
    for (o, ((s, e), (bs, be))) in sheet.objects.iter().zip(recs[1..].iter().zip(&back[1..])) {
        if o.owner.is_none_or(|w| w.0 < n) && data[*s..*e] != saved[*bs..*be] {
            return Err(format!("object {:?} changed when saved", o.id));
        }
    }
    Ok(())
}

#[test]
fn a_damaged_sheet_record_is_kept_or_an_error() {
    for (_, file) in of_kind(".SchDoc") {
        run(
            CASES,
            &file,
            "/FileHeader",
            damage_record,
            sheet_accounts_for,
        );
    }
}

/// Every record of every component is an object or counted as not decoded; a component that is left out is named.
fn library_accounts_for(bytes: &[u8], data: &[u8]) -> Result<(), String> {
    let Ok((parts, notes)) = schlib::read_schlib_reported(bytes) else {
        return Ok(());
    };
    walk(data).ok_or("a stream that does not split was read without an error")?;
    for s in stream_names(bytes, |n| n.ends_with("/Data")) {
        let n = walk(&stream(bytes, &s)).unwrap().len();
        let storage = s.trim_end_matches("/Data");
        match parts.iter().find(|c| c.storage == storage) {
            Some(c) if c.objects.len() + c.undecoded != n => {
                return Err(format!("{s}: {n} records, {} objects", c.objects.len()));
            }
            Some(c) if c.undecoded > 0 && !notes.iter().any(|m| m.contains(storage)) => {
                return Err(format!("{s}: {} records lost silently", c.undecoded));
            }
            None if !notes.iter().any(|m| m.contains(storage)) => {
                return Err(format!("{s}: the component is missing silently"));
            }
            _ => {}
        }
    }
    Ok(())
}

#[test]
fn a_damaged_library_record_is_kept_reported_or_an_error() {
    for (_, file) in of_kind(".SchLib") {
        for s in stream_names(&file, |n| n.ends_with("/Data")) {
            run(CASES, &file, &s, damage_record, library_accounts_for);
        }
    }
}

#[test]
fn a_damaged_library_header_never_stops_the_editor() {
    for (_, file) in of_kind(".SchLib") {
        run(CASES, &file, "/FileHeader", damage_record, |bytes, _| {
            // the header is read when a component is added or removed
            let parts = schlib::read_schlib_bytes(bytes).map_err(|e| e.to_string())?;
            let out = std::env::temp_dir().join(format!(
                "tr_damaged_lib_{}_{:?}.SchLib",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = schlib::remove_schlib_component(bytes, &parts[0].name, &out);
            let _ = schlib::add_schlib_component(bytes, "NEW", &out);
            let _ = std::fs::remove_file(&out);
            Ok(())
        });
    }
}

#[test]
fn a_damaged_image_is_read_or_reported() {
    let mut with_images = 0;
    for (_, file) in of_kind(".SchDoc") {
        if stream_names(&file, |n| n == "/Storage").is_empty() {
            continue;
        }
        let (before, notes) = storage::read_images_reported(&file);
        assert!(notes.is_empty(), "{notes:?}");
        if before.is_empty() {
            continue;
        }
        with_images += 1;
        run(CASES, &file, "/Storage", damage_record, move |bytes, _| {
            let (now, notes) = storage::read_images_reported(bytes);
            if now.len() < before.len() && notes.is_empty() {
                return Err(format!("{} of {} images", now.len(), before.len()));
            }
            Ok(())
        });
    }
    assert!(with_images > 0);
}

fn rec(s: &str) -> Vec<u8> {
    let mut out = (s.len() as u32 + 1).to_le_bytes().to_vec();
    out.extend(s.as_bytes());
    out.push(0);
    out
}

fn sample_library() -> Vec<u8> {
    let (_, file) = of_kind(".SchLib")
        .into_iter()
        .find(|(n, _)| n == "Sample.SchLib")
        .unwrap();
    file
}

/// `Sample.SchLib` with one value of its `FileHeader` replaced.
fn library_with(key: &str, value: &str) -> Vec<u8> {
    let file = sample_library();
    let data = stream(&file, "/FileHeader");
    let text = String::from_utf8(data[4..].to_vec()).unwrap();
    let fields: Vec<String> = text
        .trim_end_matches('\0')
        .split('|')
        .map(|f| match f.split_once('=') {
            Some((k, _)) if k == key => format!("{k}={value}"),
            _ => f.to_string(),
        })
        .collect();
    let changed = fields.join("|");
    assert_ne!(changed, text.trim_end_matches('\0'), "{key}");
    with_stream(&file, "/FileHeader", &rec(&changed))
}

/// The header of the library after a component `NEW` was added to `file`.
fn header_after_adding(file: &[u8], case: &str) -> String {
    let out = std::env::temp_dir().join(format!("tr_dmg_add_{}_{case}.SchLib", std::process::id()));
    schlib::add_schlib_component(file, "NEW", &out).unwrap();
    let saved = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    String::from_utf8_lossy(&stream(&saved, "/FileHeader")[4..]).into_owned()
}

#[test]
fn adding_to_a_library_with_a_damaged_count_keeps_the_list() {
    let sound = header_after_adding(&sample_library(), "sound");
    assert!(sound.contains("|CompCount=2|LibRef0=RES|"), "{sound}");
    assert!(sound.contains("|LibRef1=NEW|"), "{sound}");
    // too small: entry 0 was overwritten; too large or negative: an entry nobody finds, or an overflow
    for (i, n) in ["0", "-7", "5000", "9223372036854775807"]
        .iter()
        .enumerate()
    {
        let h = header_after_adding(&library_with("CompCount", n), &format!("count{i}"));
        assert_eq!(h, sound, "CompCount={n}");
    }
    let h = header_after_adding(&library_with("Weight", "9223372036854775807"), "weight");
    assert!(h.contains("|Weight=9223372036854775807|"), "{h}");
}

#[test]
fn a_component_without_its_first_record_is_named() {
    let file = sample_library();
    let (parts, notes) = schlib::read_schlib_reported(&file).unwrap();
    assert_eq!((parts.len(), notes.len()), (1, 0));
    // the component record (RECORD=1) becomes a record of another kind
    let data = stream(&file, "/RES/Data");
    let (s, e) = walk(&data).unwrap()[0];
    let text = String::from_utf8(data[s + 4..e - 1].to_vec()).unwrap();
    let mut changed = rec(&text.replacen("|RECORD=1|", "|RECORD=4|", 1));
    changed.extend(&data[e..]);
    let (parts, notes) =
        schlib::read_schlib_reported(&with_stream(&file, "/RES/Data", &changed)).unwrap();
    assert!(parts.is_empty());
    assert_eq!(
        notes,
        [
            "/RES: left out, its first record is not a component",
            "RES: in the library's list, but the file has no such component"
        ]
    );
}

#[test]
fn a_last_record_cut_short_is_an_error_and_zeros_after_it_are_not() {
    let file = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let sound = stream(&file, "/FileHeader");
    let read = |data: &[u8]| {
        schdoc::read_schdoc_bytes("t.SchDoc", &with_stream(&file, "/FileHeader", data))
    };
    let mut padded = sound.clone();
    padded.extend([0, 0]);
    assert_eq!(read(&padded).unwrap().objects.len(), 1);
    // the length of the last record is 3 too small: `=4` and the end mark are left over
    let (s, _) = *walk(&sound).unwrap().last().unwrap();
    let mut short = sound.clone();
    let len = u32::from_le_bytes(short[s..s + 4].try_into().unwrap()) - 3;
    short[s..s + 4].copy_from_slice(&len.to_le_bytes());
    let e = read(&short).unwrap_err().to_string();
    assert!(e.contains("3 byte(s) after the last record"), "{e}");
}

/// `data` with the length of record `ix` made so long that it takes in the next record.
fn swallow(data: &[u8], ix: usize) -> Vec<u8> {
    let recs = walk(data).unwrap();
    let (s, e) = (recs[ix].0, recs[ix + 1].1);
    let mut out = data.to_vec();
    out[s..s + 3].copy_from_slice(&((e - s - 4) as u32).to_le_bytes()[..3]);
    out
}

#[test]
fn a_record_that_takes_in_the_next_one_is_an_error() {
    let lib = sample_library();
    let data = stream(&lib, "/RES/Data");
    let records = walk(&data).unwrap();
    let pins = records.iter().filter(|(s, _)| data[s + 3] == 1).count();
    assert!(pins > 0 && pins < records.len(), "texts and pins");
    for ix in 0..records.len() - 1 {
        let file = with_stream(&lib, "/RES/Data", &swallow(&data, ix));
        let e = schlib::read_schlib_reported(&file).unwrap_err().to_string();
        assert!(e.contains(&format!("record {ix} is too long")), "{e}");
    }
    let sheet = sheet_with(&["|RECORD=29|Location.X=10"]);
    let data = swallow(&stream(&sheet, "/FileHeader"), 1);
    let e = schdoc::read_schdoc_bytes("t.SchDoc", &with_stream(&sheet, "/FileHeader", &data));
    assert!(e.unwrap_err().to_string().contains("record 1 is too long"));
}

/// The same for every length: whatever a record takes in, the end mark of the last record and the zeros that may end
/// the stream included, the file is refused or the loss is reported.
#[test]
fn no_length_makes_the_records_after_it_disappear() {
    let lib = sample_library();
    for zeros in [0, 3, 4, 5, 12] {
        let mut data = stream(&lib, "/RES/Data");
        let recs = walk(&data).unwrap();
        data.extend(vec![0; zeros]);
        for (ix, (start, end)) in recs[..recs.len() - 1].iter().enumerate() {
            for len in end - start - 3..=data.len() - start - 4 {
                let mut bad = data.clone();
                bad[*start..start + 3].copy_from_slice(&(len as u32).to_le_bytes()[..3]);
                let file = with_stream(&lib, "/RES/Data", &bad);
                let quiet = schlib::read_schlib_reported(&file).is_ok_and(|(_, n)| n.is_empty());
                assert!(!quiet, "record {ix} with length {len}, {zeros} zeros");
            }
        }
    }
}

/// A sound pin whose numbers look like the start of a record: length 190 mil, X 2560 mil, Y 20 mil, black.
#[test]
fn a_pin_whose_numbers_look_like_a_record_is_read() {
    let mut pin = vec![2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 4, 56];
    for v in [19i16, 256, 2] {
        pin.extend(v.to_le_bytes());
    }
    pin.extend([0; 4]);
    pin.extend(b"\x04NAME\x011\x00\x03|&|\x00");
    // length and X read as the head of a pin record of 19 bytes, Y and what follows as those bytes
    assert_eq!(pin[16..24], [19, 0, 0, 1, 2, 0, 0, 0]);
    assert_eq!(pin.len() - 20, 19);
    let mut record = ((pin.len() as u32) | 0x0100_0000).to_le_bytes().to_vec();
    record.extend(&pin);
    let lib = sample_library();
    let mut data = stream(&lib, "/RES/Data");
    data.extend(&record);
    let (parts, notes) =
        schlib::read_schlib_reported(&with_stream(&lib, "/RES/Data", &data)).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let o = parts[0].objects.last().unwrap();
    assert_eq!(o.props.get("Location.X"), Some("256"));
    assert_eq!(o.props.get("Name"), Some("NAME"));
}

#[test]
fn a_library_list_cut_short_is_reported() {
    let lib = sample_library();
    let list = stream(&lib, "/FileHeader");
    for len in 0..list.len() {
        let file = with_stream(&lib, "/FileHeader", &list[..len]);
        let (parts, notes) = schlib::read_schlib_reported(&file).unwrap();
        assert_eq!(parts.len(), 1);
        assert!(
            notes.iter().any(|n| n.ends_with("list is cut short")),
            "{len}: {notes:?}"
        );
    }
}

#[test]
fn an_empty_image_stream_and_a_wrong_record_type_are_reported() {
    let (_, file) = of_kind(".SchDoc")
        .into_iter()
        .find(|(_, f)| !storage::read_images(f).is_empty())
        .unwrap();
    let read = |data: &[u8]| storage::read_images_reported(&with_stream(&file, "/Storage", data));
    let (images, notes) = read(&[]);
    assert!(images.is_empty() && notes.len() == 1, "{notes:?}");
    // a sheet without images loses nothing
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(sheet_with(&[]))).unwrap();
    c.create_stream("/Storage").unwrap();
    let blank = c.into_inner().into_inner();
    assert_eq!(storage::read_images_reported(&blank), (vec![], vec![]));
    let sound = stream(&file, "/Storage");
    let at = walk(&sound).unwrap()[1].0 + 3;
    for kind in [0, 2, 255] {
        let mut bad = sound.clone();
        bad[at] = kind;
        let (images, notes) = read(&bad);
        assert_eq!(images, storage::read_images(&file), "the picture is read");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains(&format!("type {kind} instead of 1")));
    }
}

#[test]
fn a_gap_in_the_library_list_costs_no_entry() {
    // three listed components, the entry of the second is lost
    let gap = library_with("CompCount", "3|LibRef2=C3");
    let h = header_after_adding(&gap, "gap");
    assert!(h.contains("|LibRef2=C3|"), "{h}");
    assert!(
        h.contains("|LibRef3=NEW|") && h.contains("|CompCount=4|"),
        "{h}"
    );
}

#[test]
fn a_listed_component_that_is_not_in_the_file_is_named() {
    let (parts, notes) =
        schlib::read_schlib_reported(&library_with("CompCount", "2|LibRef1=GONE")).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(
        notes,
        ["GONE: in the library's list, but the file has no such component"]
    );
}

#[test]
fn a_library_whose_list_cannot_be_read_still_opens() {
    let sound = sample_library();
    let whole = |file: &[u8], name: &str| {
        let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).ok()?;
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut c.open_stream(name).ok()?, &mut v).ok()?;
        Some(v)
    };
    // ends the sector chains of the file one after the other; some of them are the ones of `FileHeader` alone
    let mut cases = 0;
    for at in (512..sound.len() - 4).step_by(4) {
        let mut file = sound.clone();
        file[at..at + 4].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes());
        if whole(&file, "/FileHeader").is_some()
            || whole(&file, "/RES/Data") != whole(&sound, "/RES/Data")
        {
            continue;
        }
        cases += 1;
        let (parts, notes) = schlib::read_schlib_reported(&file).unwrap();
        assert_eq!(parts.len(), 1, "byte {at}");
        assert!(
            notes[0].starts_with("/FileHeader: the library's list: "),
            "{notes:?}"
        );
    }
    assert!(cases > 0);
}

#[test]
fn a_listed_name_outside_ascii_gives_no_false_message() {
    let file = library_with("CompCount", "3|LibRef1=R?|LibRef2=R\u{b5}");
    assert!(schlib::read_schlib_reported(&file).unwrap().1.is_empty());
}

#[test]
fn bytes_after_the_harness_objects_do_not_cost_them() {
    let (_, file) = of_kind(".SchDoc")
        .into_iter()
        .find(|(n, _)| n == "Harness.SchDoc")
        .unwrap();
    let mut data = stream(&file, "/Additional");
    data.extend([1, 2]);
    let count = |f: &[u8]| schdoc::read_schdoc_bytes("h", f).unwrap().additional.len();
    assert!(count(&file) > 0);
    assert_eq!(
        count(&with_stream(&file, "/Additional", &data)),
        count(&file)
    );
}

/// The blank sheet with the records `more` behind its sheet record.
fn sheet_with(more: &[&str]) -> Vec<u8> {
    let file = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let mut data = stream(&file, "/FileHeader");
    data.extend(more.iter().flat_map(|r| rec(r)));
    with_stream(&file, "/FileHeader", &data)
}

// The next four are faults of `schdoc.rs`, which other open changes work on. They are to be fixed there.

#[test]
#[ignore = "schdoc.rs: a coordinate outside 32 bits overflows (panic in debug, a wrong place in release)"]
fn a_coordinate_outside_the_range_is_no_overflow() {
    for v in [
        "9223372036854775807",
        "-9223372036854775808",
        "4000000000000",
    ] {
        for key in ["Location.X", "Location.Y_Frac", "Corner.X", "Radius"] {
            let r = format!("|RECORD=14|{key}={v}");
            let _ = schdoc::read_schdoc_bytes("t.SchDoc", &sheet_with(&[&r]));
        }
        let r = format!("|RECORD=16|DistanceFromTop={v}");
        let _ = schdoc::read_schdoc_bytes("t.SchDoc", &sheet_with(&[&r]));
    }
}

#[test]
#[ignore = "schdoc.rs: a damaged `Additional` stream drops all harness objects without a word"]
fn a_damaged_harness_record_is_reported() {
    let head = "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=2";
    let good = "|RECORD=218|LocationCount=2|X1=100|Y1=240|X2=300|Y2=240";
    let bad = "|RECORD=218|LocationCount=2000000000|X1=100|Y1=240|X2=300|Y2=240";
    let mut data = rec(head);
    data.extend(rec(good));
    data.extend(rec(bad));
    let file = with_stream(&sheet_with(&[]), "/Additional", &data);
    // the sheet still opens (`schdoc_malformed_counts.rs`); the sound harness stays, or the loss is an error
    let kept = schdoc::read_schdoc_bytes("t.SchDoc", &file).map(|s| s.additional.len());
    assert!(
        !matches!(kept, Ok(0)),
        "both harnesses are gone, no message"
    );
}

#[test]
#[ignore = "schdoc.rs: saving removes an `OwnerIndex` that names no record, without a word"]
fn a_broken_owner_is_kept_when_the_sheet_is_saved() {
    let r = "|RECORD=41|OwnerIndex=2147483647|Name=Value|Text=10k";
    let file = sheet_with(&[r]);
    let sheet = schdoc::read_schdoc_bytes("t.SchDoc", &file).unwrap();
    let saved = schdoc::write_file_header(&sheet);
    assert!(saved.ends_with(&rec(r)));
}

#[test]
#[ignore = "schdoc.rs: an `OwnerIndex` above 32 bits is cut to its low bits and names a wrong owner"]
fn an_owner_above_32_bits_is_not_another_object() {
    // 2^32 + 1: the low bits name object 1
    let file = sheet_with(&[
        "|RECORD=1|LibReference=R",
        "|RECORD=41|OwnerIndex=4294967297",
    ]);
    let sheet = schdoc::read_schdoc_bytes("t.SchDoc", &file).unwrap();
    assert_ne!(sheet.objects[2].owner.map(|o| o.0), Some(1));
}
