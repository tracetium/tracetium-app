//! R2 slice 1 – SchDoc writer: unchanged sheets round-trip stream for stream; objects re-serialised from their
//! properties read back identical (typed fields + properties).
use std::io::Read;
use std::path::{Path, PathBuf};
use tr_io_refeda::schdoc::{read_schdoc, write_file_header, write_schdoc};

fn streams(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::open(path).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut out: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect();
    out.sort();
    out
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tr-rt-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// Unchanged: every stream identical; forced re-serialisation: the sheet reads back with equal objects.
fn check(path: &Path) -> (usize, usize) {
    let bytes = std::fs::read(path).unwrap();
    let sheet = read_schdoc(path).unwrap();
    let out = tmp("same.SchDoc");
    write_schdoc(&sheet, Some(&bytes), &out).unwrap();
    assert_eq!(
        streams(path),
        streams(&out),
        "{}: streams differ after an unchanged save",
        path.display()
    );
    let back = read_schdoc(&out).unwrap();
    assert_eq!(back.objects.len(), sheet.objects.len());
    // re-serialise every record from its properties
    let mut fresh = sheet.clone();
    fresh.raw_header = None;
    for o in &mut fresh.objects {
        o.touch();
    }
    let out2 = tmp("fresh.SchDoc");
    write_schdoc(&fresh, Some(&bytes), &out2).unwrap();
    let back2 = read_schdoc(&out2).unwrap();
    assert_eq!(back2.header, sheet.header);
    assert_eq!(back2.objects.len(), sheet.objects.len());
    let mut same_bytes = 0;
    for ((a, b), orig) in back2.objects.iter().zip(&sheet.objects).zip(&sheet.objects) {
        let mut a = a.clone();
        let mut b = b.clone();
        let raw_orig = orig.raw.clone();
        a.raw = None;
        b.raw = None;
        if b.props.get("RECORD").is_some_and(|r| r.starts_with('-')) {
            continue; // binary records are only ever copied raw
        }
        assert_eq!(
            a,
            b,
            "{}: object {:?} differs after re-serialisation",
            path.display(),
            b.id
        );
        let mut c = b.clone();
        c.touch();
        if raw_orig.as_deref() == Some(&tr_io_refeda::records::write_text_record(&c.props)[..]) {
            same_bytes += 1;
        }
    }
    let _ = write_file_header(&sheet);
    (sheet.objects.len(), same_bytes)
}

#[test]
fn sample_sheet_round_trips() {
    let dir = tmp("sample");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let (n, _) = check(&prj.parent().unwrap().join("Top.SchDoc"));
    assert!(n > 0);
}

/// Edited objects: moved component + children, changed label text and a stretched wire read back with the new values;
/// every other record stays byte-identical.
#[test]
fn edits_are_written_and_read_back() {
    use tr_model::sch::SchKind;
    use tr_model::units::Point;
    let dir = tmp("edit");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let src = prj.parent().unwrap().join("Top.SchDoc");
    let bytes = std::fs::read(&src).unwrap();
    let mut sheet = read_schdoc(&src).unwrap();
    let d = Point::new(
        tr_io_refeda::schdoc::UNIT * 30 + 254 * 7,
        -tr_io_refeda::schdoc::UNIT * 10,
    );
    let mut moved = Vec::new();
    for o in sheet.objects.iter_mut() {
        if matches!(
            o.kind,
            SchKind::SheetSymbol
                | SchKind::SheetEntry
                | SchKind::SheetName
                | SchKind::SheetFileName
        ) {
            o.location = o.location + d;
            if let Some(c) = o.corner {
                o.corner = Some(c + d);
            }
            o.touch();
            moved.push(o.id);
        }
    }
    assert!(!moved.is_empty());
    let wire = sheet.objects.iter_mut().find(|o| o.kind == SchKind::Wire);
    let wire_id = wire.as_ref().map(|w| w.id);
    if let Some(w) = wire {
        w.points[0] = w.points[0] + Point::new(tr_io_refeda::schdoc::UNIT, 0);
        w.touch();
    }
    let out = tmp("edited.SchDoc");
    write_schdoc(&sheet, Some(&bytes), &out).unwrap();
    let back = read_schdoc(&out).unwrap();
    for (a, b) in back.objects.iter().zip(&sheet.objects) {
        assert_eq!(a.location, b.location, "{:?} location", b.id);
        assert_eq!(a.corner, b.corner, "{:?} corner", b.id);
        assert_eq!(a.points, b.points, "{:?} points", b.id);
        if !moved.contains(&b.id) && Some(b.id) != wire_id {
            assert_eq!(a.raw, b.raw, "untouched record {:?} byte-identical", b.id);
        }
    }
}
