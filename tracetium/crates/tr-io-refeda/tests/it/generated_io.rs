//! Generated round trips and bounded malformed-input checks for the binary file readers.

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use tr_io_refeda::{
    blank, outjob, pcbdoc, pcblib, pcbwrite, project, records, sample, schdoc, schlib, smartunion,
    storage,
};
use tr_model::sch::SchKind;
use tr_model::{mil, BoardBuilder, Layer, Point};

fn output(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tr_generated_io_{}_{name}", std::process::id()))
}

#[test]
fn generated_wires_read_back_after_schematic_save() {
    let name = "generated.SchDoc";
    let input = blank::blank_schdoc_bytes().unwrap();
    let mut edited = schdoc::read_schdoc_bytes(name, &input).unwrap();
    let wires: Vec<_> = (0..32)
        .map(|i| {
            let x = 100.0 + f64::from(i) * 10.0;
            vec![
                Point::mil(x, 100.0),
                Point::mil(x, 200.0),
                Point::mil(x + 10.0, 200.0 + f64::from(i)),
            ]
        })
        .collect();
    edited
        .objects
        .extend(wires.iter().map(|points| schdoc::new::wire(points)));
    let path = output(name);
    schdoc::write_schdoc(&edited, Some(&input), &path).unwrap();
    let back = schdoc::read_schdoc_bytes(name, &std::fs::read(path).unwrap()).unwrap();
    let points: Vec<_> = back
        .of_kind(SchKind::Wire)
        .map(|wire| wire.points.clone())
        .collect();
    assert_eq!(points, wires);
}

#[test]
fn generated_tracks_and_vias_read_back_after_board_save() {
    let input = blank::blank_pcbdoc_bytes().unwrap();
    let (before, _) = pcbdoc::read_pcbdoc_bytes("generated", &input).unwrap();
    let mut builder = BoardBuilder::from_board(before);
    for i in 0..32 {
        let i = f64::from(i);
        let start = Point::mil(1000.0 + i * 10.5, 1200.0);
        let end = Point::mil(1000.0 + i * 10.5, 1500.0 + i);
        builder.add_track(Layer::Copper(0), start, end, mil(10.0 + i / 2.0), None);
        builder.add_via(end, mil(30.0 + i), mil(15.0 + i / 2.0), None);
    }
    let edited = builder.build();
    let path = output("generated.PcbDoc");
    let saved = pcbwrite::write_pcbdoc(&edited, &input, &path).unwrap();
    assert_eq!(saved.added, 64);
    let (back, _) = pcbdoc::read_pcbdoc_bytes("generated", &std::fs::read(path).unwrap()).unwrap();
    let tracks = |board: &tr_model::Board| {
        board
            .tracks()
            .iter()
            .map(|t| (t.start, t.end, t.width, t.layer, t.net))
            .collect::<Vec<_>>()
    };
    let vias = |board: &tr_model::Board| {
        board
            .vias()
            .iter()
            .map(|v| (v.position, v.diameter, v.hole, v.from, v.to, v.net))
            .collect::<Vec<_>>()
    };
    assert_eq!(tracks(&back), tracks(&edited));
    assert_eq!(vias(&back), vias(&edited));
}

fn check_prefixes(bytes: &[u8], read: impl Fn(&[u8])) {
    // Cover short headers and cuts through both the directory and data sectors.
    for n in (0..128.min(bytes.len())).chain((128..bytes.len()).step_by(127)) {
        read(&bytes[..n]);
    }
    read(&bytes[..bytes.len() - 1]);
}

#[test]
fn compound_readers_handle_truncated_files() {
    let sch = blank::blank_schdoc_bytes().unwrap();
    assert!(schdoc::read_schdoc_bytes("complete", &sch).is_ok());
    check_prefixes(&sch, |bytes| {
        let _ = schdoc::read_schdoc_bytes("truncated", bytes);
    });
    let pcb = blank::blank_pcbdoc_bytes().unwrap();
    assert!(pcbdoc::read_pcbdoc_bytes("complete", &pcb).is_ok());
    check_prefixes(&pcb, |bytes| {
        let _ = pcbdoc::read_pcbdoc_bytes("truncated", bytes);
    });

    let path = output("input.SchLib");
    sample::write_sample_schlib(&path).unwrap();
    let schlib = std::fs::read(path).unwrap();
    assert!(!schlib::read_schlib_bytes(&schlib).unwrap().is_empty());
    check_prefixes(&schlib, |bytes| {
        let _ = schlib::read_schlib_bytes(bytes);
    });
    let path = output("input.PcbLib");
    sample::write_sample_pcblib(&path).unwrap();
    let pcblib = std::fs::read(path).unwrap();
    assert!(!pcblib::read_pcblib_bytes(&pcblib).unwrap().is_empty());
    check_prefixes(&pcblib, |bytes| {
        let _ = pcblib::read_pcblib_bytes(bytes);
    });
}

#[test]
fn readers_handle_seeded_random_bytes() {
    // Reader errors and partial reads are valid, but a panic fails the test.
    let mut state = 0x6161_9d7b_u32;
    for len in (0..=256).chain([511, 512, 513, 1024, 4096]) {
        let bytes: Vec<_> = (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect();
        let _ = schdoc::read_schdoc_bytes("random", &bytes);
        let _ = pcbdoc::read_pcbdoc_bytes("random", &bytes);
        let _ = schlib::read_schlib_bytes(&bytes);
        let _ = pcblib::read_pcblib_bytes(&bytes);
        check_stream_readers(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        let _ = project::parse_prjpcb("random", &text);
        let _ = outjob::parse_outjob(&text);
    }
}
#[test]
fn generated_pin_edits_read_back_after_library_save() {
    let source = output("pins.SchLib");
    sample::write_sample_schlib(&source).unwrap();
    let input = std::fs::read(source).unwrap();
    let library = schlib::read_schlib_bytes(&input).unwrap();
    let component = &library[0];
    let pin = component
        .objects
        .iter()
        .position(|o| o.kind == SchKind::Pin)
        .unwrap();
    let path = output("edited.SchLib");
    for delta in [-20, -1, 1, 12, 32, 100] {
        // Location.X is stored in 10 mil steps in the pin record.
        let mut edits: Vec<_> = component
            .objects
            .iter()
            .enumerate()
            .map(|(i, object)| schlib::LibEdit {
                props: object.props.clone(),
                record: Some(i),
                untouched: i != pin,
            })
            .collect();
        let x = edits[pin].props.get_i64("Location.X").unwrap() + delta;
        edits[pin].props.set("Location.X", x.to_string());
        schlib::write_schlib_component(&input, component, &edits, &path).unwrap();
        let back = schlib::read_schlib(&path).unwrap();
        let actual = &back[0];
        assert_eq!(actual.name, component.name);
        assert_eq!(actual.objects.len(), component.objects.len());
        for (i, (before, after)) in component.objects.iter().zip(&actual.objects).enumerate() {
            if i == pin {
                assert_eq!(
                    after.location,
                    before.location + Point::mil(delta as f64 * 10.0, 0.0)
                );
            } else {
                assert_eq!(before, after, "record {i}, delta {delta}");
            }
        }
    }
}

#[test]
fn generated_pad_edits_read_back_after_library_save() {
    let source = output("pads.PcbLib");
    sample::write_sample_pcblib(&source).unwrap();
    let input = std::fs::read(source).unwrap();
    let library = pcblib::read_pcblib_bytes(&input).unwrap();
    let footprint = &library[0];
    let pad = footprint.board.pads().iter().next().unwrap().id;
    let path = output("edited.PcbLib");
    for offset in [-100.0, -10.5, 0.5, 20.0, 75.5, 125.0] {
        let mut builder = BoardBuilder::from_board(footprint.board.clone());
        builder.translate(pad, Point::mil(offset, -offset));
        let edited = builder.build();
        pcblib::write_pcblib_footprint(&input, footprint, &edited, &path).unwrap();
        let back = pcblib::read_pcblib(&path).unwrap();
        assert_eq!(back[0].name, footprint.name);
        assert_eq!(
            pcbwrite::board_difference(&back[0].board, &edited),
            None,
            "offset {offset}"
        );
    }
}

fn check_stream_readers(bytes: &[u8]) {
    let _ = schdoc::parse_file_header("malformed", bytes);
    let _ = records::split(bytes);
    let _ = records::split_raw(bytes);
    let _ = records::parse_props(bytes);
    let _ = storage::parse_storage(bytes);
    let names = smartunion::union_names(bytes);
    let _ = smartunion::parse_unions(bytes, &names);
}

fn check_compound_readers(bytes: &[u8]) {
    let _ = schdoc::read_schdoc_bytes("mutated", bytes);
    let _ = pcbdoc::read_pcbdoc_bytes("mutated", bytes);
    let _ = schlib::read_schlib_bytes(bytes);
    let _ = pcblib::read_pcblib_bytes(bytes);
}

#[test]
fn readers_handle_mutated_streams_in_valid_compound_files() {
    let schlib = output("mutations.SchLib");
    let pcblib = output("mutations.PcbLib");
    sample::write_sample_schlib(&schlib).unwrap();
    sample::write_sample_pcblib(&pcblib).unwrap();
    let mut state = 0x8347_615a_u32;
    for template in [
        blank::blank_schdoc_bytes().unwrap(),
        blank::blank_pcbdoc_bytes().unwrap(),
        std::fs::read(schlib).unwrap(),
        std::fs::read(pcblib).unwrap(),
    ] {
        let mut original = cfb::CompoundFile::open(Cursor::new(template.as_slice())).unwrap();
        let paths: Vec<_> = original
            .walk()
            .filter(|e| e.is_stream())
            .map(|e| e.path().to_owned())
            .collect();
        let mut tested = 0;
        for path in paths {
            let mut payload = Vec::new();
            original
                .open_stream(&path)
                .unwrap()
                .read_to_end(&mut payload)
                .unwrap();
            // Keep the compound directory, allocation tables and all sibling streams intact.
            for len in [
                0,
                payload.len() / 2,
                payload.len().saturating_sub(1),
                513,
                1024,
            ] {
                let replacement = if len <= payload.len() {
                    payload[..len].to_vec()
                } else {
                    (0..len)
                        .map(|_| {
                            state ^= state << 13;
                            state ^= state >> 17;
                            state ^= state << 5;
                            state.to_le_bytes()[0]
                        })
                        .collect()
                };
                check_stream_readers(&replacement);
                let mut compound = cfb::CompoundFile::open(Cursor::new(template.clone())).unwrap();
                compound
                    .create_stream(&path)
                    .unwrap()
                    .write_all(&replacement)
                    .unwrap();
                compound.flush().unwrap();
                let bytes = compound.into_inner().into_inner();
                let mut reopened = cfb::CompoundFile::open(Cursor::new(bytes.as_slice())).unwrap();
                let mut actual = Vec::new();
                reopened
                    .open_stream(&path)
                    .unwrap()
                    .read_to_end(&mut actual)
                    .unwrap();
                assert_eq!(actual, replacement);
                if let Err(panic) = std::panic::catch_unwind(|| check_compound_readers(&bytes)) {
                    eprintln!("compound mutation: stream {}, original {} bytes, replacement {len} bytes, state {state:08x}", path.display(), payload.len());
                    std::panic::resume_unwind(panic);
                }
                tested += 1;
            }
        }
        assert!(tested > 0);
    }
}

#[test]
fn text_readers_handle_truncated_projects_and_output_jobs() {
    for text in [
        "[Design]\nName=generated\n[Document1]\nDocumentPath=generated.SchDoc\n",
        "[OutputJob]\nVersion=1.0\n[OutputGroup1]\nName=generated\n",
    ] {
        for n in 0..=text.len() {
            let _ = project::parse_prjpcb("truncated", &text[..n]);
            let _ = outjob::parse_outjob(&text[..n]);
        }
    }
}
