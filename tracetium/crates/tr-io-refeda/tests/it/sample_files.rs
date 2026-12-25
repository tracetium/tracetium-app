//! `tracetium --write-sample <dir>` (installed-app tests on every platform): the sample project is written with one
//! file per document and no temporary folder (the IntLib is packed from memory – a temporary folder that has to be
//! removed again can fail on Windows while a just-written file is still held).

use std::collections::BTreeSet;

#[test]
fn sample_project_writes_exactly_its_documents_and_reads_back() {
    let dir = std::env::temp_dir().join(format!("tr-sample-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).expect("sample written");
    assert_eq!(prj, dir.join("Demo.PrjPcb"));
    let names: BTreeSet<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let want: BTreeSet<String> = [
        "Top.SchDoc",
        "Child.SchDoc",
        "Demo.PcbDoc",
        "Sample.SchLib",
        "Dual.SchLib",
        "Sample.PcbLib",
        // a second footprint library in the folder, not a project document (Q-096)
        "Sample0805.PcbLib",
        // a third one (Q-096 phase 5): footprints with a via, 3D bodies and an embedded STEP model
        "SampleBody.PcbLib",
        // a board as an earlier version saved it, no project document: 3D bodies of the bottom side on the top (Q-493)
        "OldSides.PcbDoc",
        "Sample.IntLib",
        "Demo.OutJob",
        "Demo.PrjPcb",
        // subfolder with the third project (Q-052): one violation of each of the nine checks of Q-052
        "MoreViolations",
        // subfolder with the second project (Q-041): a board that breaks every checked rule
        "Violations",
        // subfolder with one dimension of every other kind (Q-137)
        "DimensionKinds",
        // subfolder with the fourth project (Q-076): associative dimensions on two pads and a track
        "Dimensions",
        // subfolder with the fifth project (Q-122): courtyards on a CourtyardTop layer, free SMD pads to route
        "Courtyard",
        // subfolder with the sixth project (Q-230): harness objects in the sheet's second record list
        "Harness",
        // subfolder with the seventh project (Q-518): a board that lists its pads by record number
        "PadLists",
        // subfolder with the seventh project (Q-510): three channels, only the first one arranged
        "Channels",
        // subfolder with the seventh project: a supplied load whose voltage drop is known (power analysis)
        "Power",
        // a supply area over a ground area with capacitors (impedance)
        "PowerPlanes",
        // the board of `Power` with its schematic
        "PowerSheets",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        names, want,
        "no temporary folder or extra file is left behind"
    );
    // the IntLib holds the same libraries as the stand-alone files (marker byte 2 + zlib)
    let mut cf = cfb::open(dir.join("Sample.IntLib")).unwrap();
    for (stream, file) in [
        ("/SchLib/0.schlib", "Sample.SchLib"),
        ("/PCBLib/0.pcblib", "Sample.PcbLib"),
    ] {
        let mut packed = Vec::new();
        std::io::Read::read_to_end(&mut cf.open_stream(stream).unwrap(), &mut packed).unwrap();
        assert_eq!(packed[0], 2);
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&packed[1..]).unwrap();
        // same streams with the same bytes (directory entries carry creation times, so the files differ there)
        assert_eq!(
            streams(raw),
            streams(std::fs::read(dir.join(file)).unwrap()),
            "{stream} = {file}"
        );
    }
    // the violations project is one of its own: Demo.PrjPcb does not list its board, and the board reads back
    let demo = std::fs::read_to_string(dir.join("Demo.PrjPcb")).unwrap();
    assert!(!demo.contains("Violations"));
    let sub = dir.join("Violations");
    let in_sub: BTreeSet<String> = std::fs::read_dir(&sub)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        in_sub.iter().map(String::as_str).collect::<Vec<_>>(),
        ["Violations.PcbDoc", "Violations.PrjPcb"]
    );
    let viol = std::fs::read_to_string(sub.join("Violations.PrjPcb")).unwrap();
    assert!(viol.contains("DocumentPath=Violations.PcbDoc"));
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&sub.join("Violations.PcbDoc")).unwrap();
    assert_eq!(
        (
            b.tracks().len(),
            b.vias().len(),
            b.pads().len(),
            b.polygons().len()
        ),
        (11, 4, 6, 3)
    );
    assert_eq!(
        b.tracks().iter().filter(|t| t.flags.keepout).count(),
        1,
        "the keep-out track"
    );
    assert_eq!(
        b.drc_options().raw.len(),
        tr_io_refeda::sample::drc_options_record()
            .matches('|')
            .count()
    );
    // the third project (Q-052) is one of its own too; its board has the plane layer of net PLN between the two
    // signal layers, the pair D and the eleven rules
    assert!(!demo.contains("MoreViolations"));
    let sub = dir.join("MoreViolations");
    let in_sub: BTreeSet<String> = std::fs::read_dir(&sub)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        in_sub.iter().map(String::as_str).collect::<Vec<_>>(),
        ["MoreViolations.PcbDoc", "MoreViolations.PrjPcb"]
    );
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&sub.join("MoreViolations.PcbDoc")).unwrap();
    assert_eq!(b.copper_count(), 3);
    assert_eq!(
        (
            b.tracks().len(),
            b.vias().len(),
            b.pads().len(),
            b.texts().len(),
            b.components().len(),
            b.diff_pairs().len()
        ),
        (9, 1, 17, 1, 2, 1)
    );
    assert_eq!(
        b.rules().iter().filter(|r| !r.is_derived()).count(),
        tr_io_refeda::sample::MORE_VIOLATIONS_RULES
    );
    // a second write into the same folder (the install test writes several sample folders) works too
    tr_io_refeda::sample::write_sample_project(&dir).expect("second write");
    let _ = std::fs::remove_dir_all(&dir);
}

fn streams(bytes: Vec<u8>) -> Vec<(String, Vec<u8>)> {
    let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let paths: Vec<_> = cf
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .collect();
    let mut out = Vec::new();
    for p in paths {
        let mut d = Vec::new();
        std::io::Read::read_to_end(&mut cf.open_stream(&p).unwrap(), &mut d).unwrap();
        out.push((p.to_string_lossy().into_owned(), d));
    }
    assert!(!out.is_empty());
    out
}

/// RefEDA oracle R20261102T2207 (bisect on the synthetic sample board): a native PcbDoc needs FileHeader /
/// FileHeaderSix (else the import wizard), a Header stream with the record count per section, and a Board6 record
/// with the FULL legacy layer table 1 ..= 82 (only the used layers = "Catastrophic failure" while loading).
#[test]
fn sample_pcbdoc_has_the_native_headers_and_the_full_layer_table() {
    let dir = std::env::temp_dir().join(format!("tr-sample-pcb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let mut cf = cfb::open(&path).unwrap();
    let read = |cf: &mut cfb::CompoundFile<std::fs::File>, p: &str| -> Vec<u8> {
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut cf.open_stream(p).unwrap(), &mut v).unwrap();
        v
    };
    let fh = read(&mut cf, "/FileHeader");
    assert_eq!(fh.len(), 24);
    assert_eq!(&fh[..4], &19u32.to_le_bytes());
    let six = read(&mut cf, "/FileHeaderSix");
    assert_eq!(&six[5..24], b"PCB 6.0 Binary File");
    assert_eq!(six.len(), 75);
    let storages: Vec<String> = cf
        .walk()
        .filter(|e| e.is_storage() && e.path() != std::path::Path::new("/"))
        .map(|e| e.path().to_string_lossy().into_owned())
        .collect();
    assert!(storages.len() >= 11, "{storages:?}");
    for st in &storages {
        let data = read(&mut cf, &format!("{st}/Data"));
        let head = read(&mut cf, &format!("{st}/Header"));
        let n = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
        assert_eq!(n, count_records(st, &data), "{st}/Header = record count");
    }
    let board = String::from_utf8_lossy(&read(&mut cf, "/Board6/Data")).into_owned();
    for n in 1..=82 {
        assert!(board.contains(&format!("|LAYER{n}NAME=")), "layer {n}");
    }
    assert!(board.contains("|KIND=Protel_Advanced_PCB|VERSION=5.01"));
    // still reads back through our own reader
    let (pcb, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(pcb.pads().iter().count(), 7);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The via of the sample board is a record of the common form, which has a mask-expansion mode byte (Q-284).
#[test]
fn sample_board_via_has_the_common_record_form_and_keeps_its_model() {
    use tr_model::{units::mil, Expansion, Point};
    let dir = std::env::temp_dir().join(format!("tr-sample-via-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let file = std::fs::read(&f).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let mut r = Vec::new();
    let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(&file[..])).unwrap();
    std::io::Read::read_to_end(&mut cf.open_stream("/Vias6/Data").unwrap(), &mut r).unwrap();
    let i32_at = |b: &[u8], at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    assert_eq!(r.len(), 5 + 321, "one framed record");
    assert_eq!(r[0], 3, "via record");
    assert_eq!(i32_at(&r, 1), 321);
    let g = &r[5..];
    // head: multi-layer, unlocked, net 1, no polygon, no component
    assert_eq!(
        g[..13],
        [74, 0x0c, 0, 1, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
    );
    // mask from the rules, with the values such a via has
    assert_eq!(g[66], 1);
    assert_eq!((i32_at(g, 54), i32_at(g, 242)), (-170_684, -170_684));
    // one diameter and one hole size everywhere the record names them
    assert!((0..33).all(|k| i32_at(g, 71 + 4 * k) == 240_000));
    assert_eq!(
        (i32_at(g, 21), i32_at(g, 25), i32_at(g, 32)),
        (240_000, 120_000, 120_000)
    );

    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &file).unwrap();
    assert_eq!(b.vias().len(), 1);
    let v = b.vias().iter().next().unwrap();
    assert_eq!(v.position, Point::new(mil(1000.0), mil(600.0)));
    assert_eq!(
        (v.diameter, v.hole, v.from, v.to),
        (mil(24.0), mil(12.0), 0, 1)
    );
    assert_eq!(v.net, b.nets().iter().nth(1).map(|n| n.id));
    assert_eq!(
        (v.component, v.flags.locked, v.flags.keepout),
        (None, false, false)
    );
    assert_eq!(
        (v.solder_mask, v.tented_top, v.tented_bottom),
        (Expansion::FromRules, false, false)
    );
}

/// Records in one section stream: text sections = u32 length + "|…\0"; binary sections = kind byte + u32 length
/// blocks (pads: 6 blocks, texts: 2 blocks).
fn count_records(storage: &str, d: &[u8]) -> usize {
    let blocks = match storage {
        "/Pads6" => 6,
        "/Texts6" => 2,
        "/Tracks6" | "/Vias6" | "/Regions6" | "/ShapeBasedRegions6" => 1,
        _ => 0,
    };
    let mut i = 0;
    let mut n = 0;
    while i < d.len() {
        if storage == "/Rules6" {
            // u16 rule-kind ordinal, u32 length, text
            let len = u32::from_le_bytes(d[i + 2..i + 6].try_into().unwrap()) as usize;
            i += 6 + len;
        } else if blocks == 0 {
            let len = u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
            i += 4 + len;
        } else {
            i += 1;
            for _ in 0..blocks {
                let len = u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
                i += 4 + len;
            }
        }
        n += 1;
    }
    n
}

/// RefEDA oracle R20261102T2207: the synthetic SchLib loads only when its component Data stream does not END with a
/// binary pin record and the header carries the font table (the designator uses FontId 1).
#[test]
fn sample_schlib_does_not_end_with_a_pin() {
    let dir = std::env::temp_dir().join(format!("tr-sample-schlib-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&path).unwrap();
    let mut cf = cfb::open(&path).unwrap();
    let mut d = Vec::new();
    std::io::Read::read_to_end(&mut cf.open_stream("/RES/Data").unwrap(), &mut d).unwrap();
    let recs = tr_io_refeda::records::split_raw(&d).unwrap();
    assert_eq!(recs.last().unwrap().0, 0, "last record is a text record");
    assert_eq!(recs.iter().filter(|r| r.0 != 0).count(), 2, "two pins");
    let mut h = Vec::new();
    std::io::Read::read_to_end(&mut cf.open_stream("/FileHeader").unwrap(), &mut h).unwrap();
    let p = tr_io_refeda::records::parse_props(&h[4..]);
    assert_eq!(p.get("FontIdCount"), Some("1"));
    assert_eq!(p.get_i64("Weight"), Some(recs.len() as i64));
    assert!(cf.exists("/Storage"));
    let lib = tr_io_refeda::schlib::read_schlib(&path).unwrap();
    assert_eq!(lib.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trailing_pins_move_behind_the_last_pin_run() {
    use tr_io_refeda::schlib::{pins_not_last, LibEdit};
    let e = |r: &str, id: &str| {
        let mut props =
            tr_io_refeda::records::parse_props(format!("|RECORD={r}|ID={id}").as_bytes());
        props.set("RECORD", r);
        LibEdit {
            props,
            record: None,
            untouched: false,
        }
    };
    let ids = |v: &[LibEdit]| {
        v.iter()
            .map(|o| o.props.get("ID").unwrap().to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    // comp, pin a, rect, text, new pin z → comp, a, z, rect, text
    let v = vec![
        e("1", "c"),
        e("2", "a"),
        e("14", "r"),
        e("34", "t"),
        e("2", "z"),
    ];
    assert_eq!(ids(&pins_not_last(&v)), "c,a,z,r,t");
    // no pin before: right after the component
    let v = vec![e("1", "c"), e("14", "r"), e("2", "z")];
    assert_eq!(ids(&pins_not_last(&v)), "c,z,r");
    // already fine / only pins: unchanged
    let v = vec![e("1", "c"), e("2", "a"), e("14", "r")];
    assert_eq!(ids(&pins_not_last(&v)), "c,a,r");
}

/// The reference tool opens a board empty when a pad or via names a template that the file does not hold; the sample
/// board with lists holds no templates, so it has no library links either.
#[test]
fn the_sample_board_with_lists_names_no_missing_template() {
    let dir = std::env::temp_dir().join(format!("tr_sample_no_links_{}", std::process::id()));
    let prj = tr_io_refeda::sample_pads::write_pad_lists_project(&dir).unwrap();
    let file = cfb::open(prj.with_extension("PcbDoc")).unwrap();
    assert!(file.exists("/PrimitiveGuids/Data"));
    assert!(!file.exists("/PadViaCacheLibraryLinksSection"));
    drop(file);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-493: the region of the board belongs to the board's layer stack. The reference tool draws neither the board nor
/// its 3D models when a region names no stack, or one the board record does not have (measured).
#[test]
fn the_board_region_belongs_to_the_layer_stack_of_the_board() {
    let dir = std::env::temp_dir().join(format!("tr-sample-region-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&file).unwrap();
    let mut cf = cfb::open(&file).unwrap();
    let mut text = |stream: &str| {
        let mut d = Vec::new();
        std::io::Read::read_to_end(&mut cf.open_stream(stream).unwrap(), &mut d).unwrap();
        String::from_utf8_lossy(&d).into_owned()
    };
    let (region, board) = (text("/BoardRegions/Data"), text("/Board6/Data"));
    let (_, id) = region.split_once("|LAYERSTACKID=").unwrap();
    let id = id.split(['|', '\0']).next().unwrap();
    assert!(id.starts_with('{') && id.ends_with('}'), "{id}");
    assert!(board.contains(&format!("|LAYERSUBSTACK_V8_0ID={id}|")));
    // from paste to paste, every layer in the stack
    let layers: Vec<_> = (0..9)
        .map(|k| {
            assert!(
                board.contains(&format!("|LAYER_V8_{k}_{id}CONTEXT=0|")),
                "{k}"
            );
            let (_, rest) = board.split_once(&format!("|LAYER_V8_{k}NAME=")).unwrap();
            rest.split('|').next().unwrap()
        })
        .collect();
    assert_eq!(
        layers,
        [
            "Top Paste",
            "Top Overlay",
            "Top Solder",
            "Top Layer",
            "Dielectric 1",
            "Bottom Layer",
            "Bottom Solder",
            "Bottom Overlay",
            "Bottom Paste"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
