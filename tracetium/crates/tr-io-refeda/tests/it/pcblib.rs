//! PcbLib / IntLib footprint reader and writer (R5) on the synthetic sample library.
use tr_io_refeda::pcblib::{read_intlib_footprints, read_pcblib};
use tr_model::units::mil;
use tr_model::{Layer, Point, Side};

#[test]
fn sample_pcblib_reads_its_footprint() {
    let dir = std::env::temp_dir().join(format!("tr_pcblib_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    let fps = read_pcblib(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fps.len(), 1);
    let f = &fps[0];
    assert_eq!(f.name, "R0603");
    assert_eq!(f.description, "Resistor 0603");
    assert_eq!(f.height, mil(20.0));
    let mut xs: Vec<i64> = f.board.pads().iter().map(|p| p.position.x).collect();
    xs.sort();
    assert_eq!(xs, [mil(-30.0), mil(30.0)]);
    assert_eq!(f.board.tracks().len(), 1);
    assert_eq!(
        f.board.tracks().iter().next().unwrap().layer,
        Layer::Overlay(Side::Top)
    );
    assert!(f.skipped.is_empty());
}

#[test]
fn sample_intlib_has_both_sides() {
    let dir = std::env::temp_dir().join(format!("tr_intlib_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.IntLib");
    tr_io_refeda::sample::write_sample_intlib(&p).unwrap();
    let comps = tr_io_refeda::schlib::read_intlib_components(&p).unwrap();
    let fps = read_intlib_footprints(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(comps.len(), 1);
    assert_eq!(comps[0].name, "RES");
    assert_eq!(fps.len(), 1);
    assert_eq!(fps[0].name, "R0603");
}

/// LOUT 23: storages that are not footprints (`FileVersionInfo`, anything without `Parameters`) are not returned.
#[test]
fn non_footprint_storages_are_skipped() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("tr_pcblib_fvi_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    {
        let mut c = cfb::open_rw(&p).unwrap();
        c.create_storage("/FileVersionInfo").unwrap();
        let rec = b"|COUNT=5|VER0=x\0";
        let mut d = (rec.len() as u32).to_le_bytes().to_vec();
        d.extend_from_slice(rec);
        c.create_stream("/FileVersionInfo/Data")
            .unwrap()
            .write_all(&d)
            .unwrap();
        c.create_stream("/FileVersionInfo/Header")
            .unwrap()
            .write_all(&1u32.to_le_bytes())
            .unwrap();
        // a storage with Data but no Parameters is not a footprint either
        c.create_storage("/NotAFootprint").unwrap();
        c.create_stream("/NotAFootprint/Data")
            .unwrap()
            .write_all(&d)
            .unwrap();
        c.flush().unwrap();
    }
    let fps = read_pcblib(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let names: Vec<&str> = fps.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["R0603"]);
}

/// LOUT 24: the component's library reference (SOURCELIBREFERENCE) is kept as parameter `LibReference`.
#[test]
fn component_library_reference_is_kept() {
    let dir = std::env::temp_dir().join(format!("tr_pcblib_libref_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.with_file_name("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let r1 = board
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap();
    assert_eq!(
        r1.parameters.get("LibReference").map(String::as_str),
        Some("RES")
    );
    assert_eq!(
        r1.parameters.get("Description").map(String::as_str),
        Some("Resistor")
    );
}

fn streams_of(b: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(b)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut v: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect();
    v.sort();
    v
}

/// PcbLib writer v0 on every footprint: unchanged → stream-identical file; first pad moved 10 mil right (and the
/// first track, if any) → reads back so, only that footprint's Data stream changes.
fn pcblib_writer_checks(lib: &[u8], dir: &std::path::Path) -> usize {
    use tr_io_refeda::pcblib::{read_pcblib_bytes, write_pcblib_footprint};
    let fps = read_pcblib_bytes(lib).unwrap();
    let path = dir.join("w.PcbLib");
    let orig = streams_of(lib);
    let mut n = 0;
    for f in &fps {
        write_pcblib_footprint(lib, f, &f.board, &path)
            .unwrap_or_else(|e| panic!("{}: {e}", f.name));
        assert!(
            streams_of(&std::fs::read(&path).unwrap()) == orig,
            "{} untouched",
            f.name
        );
        let Some(pad) = f.board.pads().iter().next().map(|p| p.id) else {
            continue;
        };
        let mut b = tr_model::BoardBuilder::from_board(f.board.clone());
        b.translate(pad, Point::new(mil(10.0), 0));
        if let Some(t) = f.board.tracks().iter().next().map(|t| t.id) {
            b.translate(t, Point::new(0, mil(-20.0)));
        }
        let edited = b.build();
        write_pcblib_footprint(lib, f, &edited, &path)
            .unwrap_or_else(|e| panic!("{}: {e}", f.name));
        let written = std::fs::read(&path).unwrap();
        let back = read_pcblib_bytes(&written).unwrap();
        let g = back.iter().find(|x| x.storage == f.storage).unwrap();
        assert_eq!(
            tr_io_refeda::pcbwrite::board_difference(&g.board, &edited),
            None,
            "{}",
            f.name
        );
        let key = format!("{}/Data", f.storage);
        for ((a, x), (b2, y)) in orig.iter().zip(&streams_of(&written)) {
            assert_eq!(a, b2);
            if a != &key {
                assert!(x == y, "{}: stream {a} changed", f.name);
            }
        }
        // structural: a copy of the first pad 2 mm up with designator "99", and the last pad deleted
        let (first, last) = {
            let mut v: Vec<_> = f
                .board
                .pads()
                .iter()
                .filter(|p| p.component.is_none())
                .collect();
            v.sort_by_key(|p| tr_model::ObjectId::from(p.id).0);
            (v.first().map(|p| (*p).clone()), v.last().map(|p| p.id))
        };
        if let (Some(first), Some(last)) = (first, last) {
            let mut b = tr_model::BoardBuilder::from_board(f.board.clone());
            let np = b.add_pad_like(
                &first,
                Point::new(first.position.x, first.position.y + mil(80.0)),
                "99",
            );
            // and the first pad renamed (Properties › Designator)
            if let Some(p) = b.pad_mut(first.id) {
                p.name = "Z1".into();
            }
            if f.board.pads().len() > 1 {
                b.remove(last);
            }
            let edited = b.build();
            write_pcblib_footprint(lib, f, &edited, &path)
                .unwrap_or_else(|e| panic!("{} add/delete: {e}", f.name));
            let back = read_pcblib_bytes(&std::fs::read(&path).unwrap()).unwrap();
            let g = back.iter().find(|x| x.storage == f.storage).unwrap();
            assert_eq!(g.board.pads().len(), edited.pads().len(), "{}", f.name);
            assert!(
                g.board.pads().iter().any(|p| p.name == "99"),
                "{}: new pad {np:?}",
                f.name
            );
            assert!(
                g.board.pads().iter().any(|p| p.name == "Z1") || f.board.pads().len() == 1,
                "{}: renamed pad",
                f.name
            );
            assert_eq!(
                tr_io_refeda::pcbwrite::board_difference_by_value(&g.board, &edited),
                None,
                "{}",
                f.name
            );
        }
        n += 1;
    }
    n
}

#[test]
fn pcblib_writer_sample() {
    let dir = std::env::temp_dir().join(format!("tr_pcblib_w_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    let n = pcblib_writer_checks(&std::fs::read(&p).unwrap(), &dir);
    assert_eq!(n, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-300: the empty library template (in memory) + one footprint = a library with only that footprint, and every
/// stream equals the sample library (layout confirmed by the RefEDA oracle) given the same footprint: the footprint's
/// own streams byte for byte, `Library/Header` equal, `Library/Data` = the same library record with its own list,
/// `FileHeader` equal except the 8-letter id.
#[test]
fn empty_template_plus_one_footprint_equals_the_sample_layout() {
    use tr_io_refeda::pcblib::{add_pcblib_footprint_from, empty_pcblib_bytes, read_pcblib_bytes};
    let dir = std::env::temp_dir().join(format!("tr_pcblib_empty_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    let sample = std::fs::read(&p).unwrap();
    let r0603 = read_pcblib_bytes(&sample).unwrap().remove(0);
    let empty = empty_pcblib_bytes().unwrap();
    assert!(read_pcblib_bytes(&empty).unwrap().is_empty());
    let (new_path, ref_path) = (dir.join("New.PcbLib"), dir.join("Ref.PcbLib"));
    let add = |template: &[u8], path: &std::path::Path| {
        add_pcblib_footprint_from(template, "R0603COPY", "Copy", mil(20.0), &r0603.board, path)
            .unwrap()
    };
    add(&empty, &new_path);
    add(&sample, &ref_path);
    let new = std::fs::read(&new_path).unwrap();
    let reference = std::fs::read(&ref_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let back = read_pcblib_bytes(&new).unwrap();
    let refs = read_pcblib_bytes(&reference).unwrap();
    assert_eq!(back.len(), 1);
    let a = &back[0];
    let b = refs.iter().find(|f| f.name == "R0603COPY").unwrap();
    assert_eq!(a.name, "R0603COPY");
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&a.board, &b.board),
        None
    );
    let pads = |f: &tr_io_refeda::pcblib::LibFootprint| {
        let mut v: Vec<_> = f
            .board
            .pads()
            .iter()
            .map(|p| (p.name.clone(), p.position, p.stack.clone()))
            .collect();
        v.sort_by(|x, y| x.0.cmp(&y.0));
        format!("{v:?}")
    };
    assert_eq!(pads(a), pads(b));
    assert_eq!(pads(a), pads(&r0603));
    let (sn, sr, refb) = (
        streams_of(&new),
        streams_of(&sample),
        streams_of(&reference),
    );
    let get = |s: &[(String, Vec<u8>)], n: &str| s.iter().find(|x| x.0 == n).map(|x| x.1.clone());
    for s in ["Header", "Parameters", "WideStrings"] {
        let n = format!("/R0603COPY/{s}");
        assert_eq!(get(&sn, &n), get(&refb, &n), "{n}");
        assert!(get(&sn, &n).is_some(), "{n}");
    }
    // Data: byte-equal except each new pad's fresh 16-byte unique id
    let (dn, dr) = (
        get(&sn, "/R0603COPY/Data").unwrap(),
        get(&refb, "/R0603COPY/Data").unwrap(),
    );
    assert_eq!(dn.len(), dr.len());
    let diff: Vec<usize> = (0..dn.len()).filter(|&i| dn[i] != dr[i]).collect();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in diff {
        match runs.last_mut() {
            Some((start, end)) if i < *start + 16 => *end = i,
            _ => runs.push((i, i)),
        }
    }
    assert!(runs.len() <= 2, "{runs:?}");
    assert_eq!(get(&sn, "/Library/Header"), get(&sr, "/Library/Header"));
    let (fh_new, fh_ref) = (
        get(&sn, "/FileHeader").unwrap(),
        get(&sr, "/FileHeader").unwrap(),
    );
    assert_eq!(fh_new.len(), fh_ref.len());
    assert_eq!(fh_new[..fh_new.len() - 8], fh_ref[..fh_ref.len() - 8]);
    // Library/Data: same library record, then this file's own footprint list (1 entry)
    let (ld_new, ld_ref) = (
        get(&sn, "/Library/Data").unwrap(),
        get(&sr, "/Library/Data").unwrap(),
    );
    let rec = 4 + u32::from_le_bytes(ld_ref[..4].try_into().unwrap()) as usize;
    assert_eq!(ld_new[..rec], ld_ref[..rec]);
    let mut list = 1u32.to_le_bytes().to_vec();
    list.extend(10u32.to_le_bytes());
    list.push(9);
    list.extend(b"R0603COPY");
    assert_eq!(ld_new[rec..], list[..]);
    let names: Vec<&str> = sn.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "/FileHeader",
            "/Library/Data",
            "/Library/Header",
            "/R0603COPY/Data",
            "/R0603COPY/Header",
            "/R0603COPY/Parameters",
            "/R0603COPY/WideStrings"
        ]
    );
}

#[test]
fn pcblib_add_and_remove_footprints() {
    let dir = std::env::temp_dir().join(format!("tr_pcblib_ar_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    let sample = std::fs::read(&p).unwrap();
    let path = dir.join("s.PcbLib");
    tr_io_refeda::pcblib::add_pcblib_footprint(&sample, "NEW_FP", &path).unwrap();
    assert_eq!(read_pcblib(&path).unwrap().len(), 2);
    tr_io_refeda::pcblib::remove_pcblib_footprint(&std::fs::read(&path).unwrap(), "NEW_FP", &path)
        .unwrap();
    assert_eq!(read_pcblib(&path).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-301 step 2: a new library footprint takes a through-hole pad with a round plated hole, a bottom-side SMD pad and
/// an octagonal top SMD pad (the PcbDoc writer's fresh pad form, no net) next to a wizard-form SMD pad; save ->
/// `read_pcblib` gives every pad back with its side, shapes and hole within one file unit.
#[test]
fn a_new_library_footprint_keeps_through_hole_and_bottom_pads() {
    use tr_io_refeda::pcblib::{add_pcblib_footprint_from, empty_pcblib_bytes, read_pcblib_bytes};
    use tr_model::pcb::{Hole, HoleKind, PadShape, PadShapeKind, PadStack};
    let shape = |kind, x: f64, y: f64| PadShape::Simple {
        kind,
        size_x: mil(x),
        size_y: mil(y),
        offset: Point::ORIGIN,
    };
    let mut b = tr_model::BoardBuilder::new(2, 0);
    b.add_smd_pad(
        None,
        "1",
        Point::new(mil(-50.0), 0),
        Layer::Copper(0),
        shape(PadShapeKind::Rect, 40.0, 30.0),
        None,
    );
    let smd = b.build().pads().iter().next().unwrap().clone();
    let mut th = smd.clone();
    th.stack = PadStack::Through {
        top: shape(PadShapeKind::Rect, 60.0, 60.0),
        mid: shape(PadShapeKind::Round, 60.0, 60.0),
        bottom: shape(PadShapeKind::Round, 70.0, 50.0),
        per_layer: Default::default(),
        remove_unused_inner: false,
    };
    th.hole = Some(Hole {
        diameter: mil(32.0),
        kind: HoleKind::Round,
        plated: true,
        offset: Point::ORIGIN,
        tol_plus: 0,
        tol_minus: 0,
    });
    let mut bottom = smd.clone();
    bottom.stack = PadStack::Smd {
        layer: Layer::Copper(1),
        shape: shape(PadShapeKind::Rect, 25.0, 45.0),
    };
    let mut oct = smd.clone();
    oct.stack = PadStack::Smd {
        layer: Layer::Copper(0),
        shape: shape(PadShapeKind::Octagon, 50.0, 50.0),
    };
    let mut b = tr_model::BoardBuilder::new(2, 0);
    b.add_pad_like(&smd, Point::new(mil(-50.0), 0), "1");
    b.add_pad_like(&th, Point::new(mil(100.0), mil(-25.0)), "2");
    b.add_pad_like(&bottom, Point::new(mil(0.0), mil(75.5)), "3");
    b.add_pad_like(&oct, Point::new(mil(-100.0), mil(-60.0)), "4");
    let fp = b.build();
    let dir = std::env::temp_dir().join(format!("tr_pcblib_th_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Imp.PcbLib");
    add_pcblib_footprint_from(&empty_pcblib_bytes().unwrap(), "MIXED", "", 0, &fp, &path).unwrap();
    let back = read_pcblib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let f = back.iter().find(|f| f.name == "MIXED").unwrap();
    assert_eq!(f.board.pads().iter().count(), 4);
    for p in fp.pads().iter() {
        let q = f
            .board
            .pads()
            .iter()
            .find(|q| q.name == p.name)
            .unwrap_or_else(|| panic!("pad {} missing", p.name));
        assert!(
            (q.position.x - p.position.x).abs() <= 254,
            "pad {} x",
            p.name
        );
        assert!(
            (q.position.y - p.position.y).abs() <= 254,
            "pad {} y",
            p.name
        );
        assert_eq!(q.stack, p.stack, "pad {} stack", p.name);
        match (&q.hole, &p.hole) {
            (None, None) => {}
            (Some(h), Some(g)) => {
                assert_eq!((h.kind, h.plated), (g.kind, g.plated), "pad {}", p.name);
                assert!(
                    (h.diameter - g.diameter).abs() <= 254,
                    "pad {} hole",
                    p.name
                );
            }
            other => panic!("pad {} hole {other:?}", p.name),
        }
        assert_eq!(q.net, None);
    }
}

/// Slots whose length is no whole number of file units (metric sizes, as a KiCad footprint has them) go into a new
/// library footprint; the read-back check takes the rounding of the length as it takes that of the width.
#[test]
fn a_new_library_footprint_keeps_slots_with_metric_lengths() {
    use tr_io_refeda::pcblib::{add_pcblib_footprint_from, empty_pcblib_bytes, read_pcblib_bytes};
    use tr_model::pcb::{Hole, HoleKind, PadShape, PadShapeKind};
    let slots = [(1.6, 90.0), (1.7, 0.0), (1.4, 33.3), (2.05, 270.0)];
    let mut b = tr_model::BoardBuilder::new(2, 0);
    for (i, (length, rotation)) in slots.into_iter().enumerate() {
        let mut hole = Hole::round(tr_model::mm(0.65), true);
        hole.kind = HoleKind::Slot {
            length: tr_model::mm(length),
            rotation,
        };
        let shape = PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x: tr_model::mm(2.4),
            size_y: tr_model::mm(2.4),
            offset: Point::ORIGIN,
        };
        let at = Point::new(tr_model::mm(3.0 * i as f64), 0);
        b.add_th_pad(None, &(i + 1).to_string(), at, shape, hole, None);
    }
    let dir = std::env::temp_dir().join(format!("tr_pcblib_slots_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Imp.PcbLib");
    let empty = empty_pcblib_bytes().unwrap();
    add_pcblib_footprint_from(&empty, "SLOTS", "", 0, &b.build(), &path).unwrap();
    let back = read_pcblib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let f = back.iter().find(|f| f.name == "SLOTS").unwrap();
    for (i, (length, rotation)) in slots.into_iter().enumerate() {
        let name = (i + 1).to_string();
        let pad = f.board.pads().iter().find(|p| p.name == name).unwrap();
        let HoleKind::Slot {
            length: l,
            rotation: r,
        } = pad.hole.unwrap().kind
        else {
            panic!("pad {name} has no slot");
        };
        assert!((l - tr_model::mm(length)).abs() <= 254, "pad {name}: {l}");
        assert!((r - rotation).rem_euclid(180.0) < 1e-6, "pad {name}: {r}");
    }
}

/// Q-301 step 2: what the fresh pad form cannot hold (a hole beside the middle, cut corners, a turned pad)
/// and a region (library record form not measured, D-106) are a typed `NotWritable` error, and the library file is not
/// touched.
#[test]
fn a_library_footprint_with_an_unwritable_object_is_refused_as_not_writable() {
    use tr_io_refeda::pcblib::{add_pcblib_footprint_from, empty_pcblib_bytes};
    use tr_model::pcb::{Hole, PadShape, PadShapeKind, PadStack};
    let shape = PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: mil(60.0),
        size_y: mil(60.0),
        offset: Point::ORIGIN,
    };
    let mut b = tr_model::BoardBuilder::new(2, 0);
    b.add_smd_pad(
        None,
        "1",
        Point::ORIGIN,
        Layer::Copper(0),
        shape.clone(),
        None,
    );
    let smd = b.build().pads().iter().next().unwrap().clone();
    let mut beside = smd.clone();
    beside.stack = PadStack::Through {
        top: shape.clone(),
        mid: shape.clone(),
        bottom: shape.clone(),
        per_layer: Default::default(),
        remove_unused_inner: false,
    };
    beside.hole = Some(Hole {
        offset: Point::new(mil(5.0), 0),
        ..Hole::round(mil(30.0), true)
    });
    let mut cut = smd.clone();
    cut.stack = PadStack::Smd {
        layer: Layer::Copper(1),
        shape: PadShape::Simple {
            kind: PadShapeKind::Chamfered {
                chamfer_pct: 20,
                corners: 1,
            },
            size_x: mil(60.0),
            size_y: mil(60.0),
            offset: Point::ORIGIN,
        },
    };
    let mut turned = smd.clone();
    turned.stack = PadStack::Smd {
        layer: Layer::Copper(1),
        shape: shape.clone(),
    };
    turned.rotation = 45.0;
    let dir = std::env::temp_dir().join(format!("tr_pcblib_nw_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Imp.PcbLib");
    let empty = empty_pcblib_bytes().unwrap();
    for (label, pad) in [("hole", &beside), ("corners", &cut), ("turned", &turned)] {
        let mut b = tr_model::BoardBuilder::new(2, 0);
        b.add_pad_like(pad, Point::ORIGIN, "7");
        let e = add_pcblib_footprint_from(&empty, "BAD", "", 0, &b.build(), &path).unwrap_err();
        assert!(
            matches!(&e, tr_io_refeda::Error::NotWritable(m) if m.starts_with("pad 7")),
            "{label}: {e}"
        );
    }
    let mut b = tr_model::BoardBuilder::new(2, 0);
    b.add_pad_like(&smd, Point::ORIGIN, "1");
    b.add_region(
        Layer::Copper(0),
        tr_model::Shape::new(tr_model::Contour::rect(tr_model::units::Rect {
            min: Point::ORIGIN,
            max: Point::new(mil(20.0), mil(20.0)),
        })),
        tr_model::RegionKind::Copper,
        None,
    );
    let e = add_pcblib_footprint_from(&empty, "BAD", "", 0, &b.build(), &path).unwrap_err();
    assert!(matches!(e, tr_io_refeda::Error::NotWritable(_)), "{e}");
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
