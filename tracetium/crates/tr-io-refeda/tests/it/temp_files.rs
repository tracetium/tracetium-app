//! Q-442 review, for the document writers: a file that already has the name of the temporary file is not overwritten
//! and not deleted, the written document is the same as without it, and a failed write leaves nothing behind.
use std::path::{Path, PathBuf};
use tr_io_refeda::{pcblib, pcbwrite, sample, schdoc, schlib};
use tr_model::BoardBuilder;

type Write = Box<dyn Fn(&Path) -> tr_io_refeda::Result<()>>;

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr_temp_files_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Every stream of a compound file (the file itself also holds the time its storages were made).
fn streams(file: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut c = cfb::open(file).unwrap();
    let paths: Vec<PathBuf> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .collect();
    paths
        .into_iter()
        .map(|p| {
            let mut d = Vec::new();
            std::io::Read::read_to_end(&mut c.open_stream(&p).unwrap(), &mut d).unwrap();
            (p, d)
        })
        .collect()
}

fn lib_edits(c: &schlib::LibComponent) -> Vec<schlib::LibEdit> {
    c.objects
        .iter()
        .enumerate()
        .map(|(k, o)| schlib::LibEdit {
            props: o.props.clone(),
            record: Some(k),
            untouched: true,
        })
        .collect()
}

/// (writer, extension, names the writer once used for its temporary files, the write).
fn writers(src: &Path) -> Vec<(&'static str, &'static str, Vec<&'static str>, Write)> {
    sample::write_sample_project(src).unwrap();
    let read = |n: &str| std::fs::read(src.join(n)).unwrap();
    let (sch, pcb) = (read("Child.SchDoc"), read("Demo.PcbDoc"));
    let (slib, plib) = (read("Sample.SchLib"), read("Sample.PcbLib"));
    let sheet = schdoc::read_schdoc_bytes("Child.SchDoc", &sch).unwrap();
    let board = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &pcb)
        .unwrap()
        .0;
    // one net fewer: the writer takes records out of the file first
    let less = {
        let mut b = BoardBuilder::from_board(board.clone());
        b.remove(board.net_by_name("GND").unwrap().id);
        b.build()
    };
    let fp = pcblib::read_pcblib_bytes(&plib).unwrap().remove(0);
    let comp = schlib::read_schlib_bytes(&slib).unwrap().remove(0);
    let edits = lib_edits(&comp);
    let new_part = vec![schlib::LibEdit {
        props: tr_io_refeda::records::parse_props(schlib::NEW_COMPONENT_RECORD.as_bytes()),
        record: None,
        untouched: false,
    }];
    let slib_file = src.join("Sample.SchLib");
    let (pcb2, plib2, plib3, slib2) = (pcb.clone(), plib.clone(), plib.clone(), slib.clone());
    let fp2 = fp.board.clone();
    vec![
        (
            "sheet",
            "SchDoc",
            vec!["SchDoc.tmp"],
            Box::new(move |p| schdoc::write_schdoc(&sheet, Some(&sch), p)),
        ),
        (
            "board",
            "PcbDoc",
            vec!["PcbDoc.tmp"],
            Box::new(move |p| pcbwrite::write_pcbdoc(&board, &pcb, p).map(|_| ())),
        ),
        (
            "board, a net removed",
            "PcbDoc",
            vec!["PcbDoc.rm.tmp", "PcbDoc.tmp"],
            Box::new(move |p| pcbwrite::write_pcbdoc(&less, &pcb2, p).map(|_| ())),
        ),
        (
            "footprint",
            "PcbLib",
            vec!["PcbLib.tmp", "fp.PcbDoc.tmp", "fp.PcbDoc.PcbDoc.tmp"],
            Box::new(move |p| pcblib::write_pcblib_footprint(&plib, &fp, &fp.board, p)),
        ),
        (
            "blank footprint",
            "PcbLib",
            vec!["PcbLib.tmp"],
            Box::new(move |p| pcblib::add_pcblib_footprint(&plib2, "NEW1", p)),
        ),
        (
            "footprint of the wizard",
            "PcbLib",
            vec!["PcbLib.new.tmp"],
            Box::new(move |p| pcblib::add_pcblib_footprint_from(&plib3, "NEW2", "", 0, &fp2, p)),
        ),
        (
            "symbol",
            "SchLib",
            vec!["SchLib.tmp"],
            Box::new(move |p| schlib::write_schlib_component(&slib, &comp, &edits, p)),
        ),
        (
            "blank symbol",
            "SchLib",
            vec!["SchLib.tmp"],
            Box::new(move |p| schlib::add_schlib_component(&slib2, "NEW3", p)),
        ),
        (
            "new symbol",
            "SchLib",
            vec!["SchLib.tmp"],
            Box::new(move |p| {
                schlib::add_schlib_component_with_objects(
                    Some(&slib_file),
                    p,
                    "NEW4",
                    "",
                    &new_part,
                )
            }),
        ),
    ]
}

#[test]
fn no_writer_touches_a_file_with_the_name_of_its_temporary_file() {
    let src = folder("src");
    for (i, (what, ext, temps, write)) in writers(&src).into_iter().enumerate() {
        let d = folder(&format!("free{i}"));
        let doc = d.join(format!("Doc.{ext}"));
        write(&doc).unwrap_or_else(|e| panic!("{what}: {e}"));
        let free = streams(&doc);
        assert_eq!(names(&d), [format!("Doc.{ext}")], "{what}");
        let _ = std::fs::remove_dir_all(&d);

        let d = folder(&format!("taken{i}"));
        let doc = d.join(format!("Doc.{ext}"));
        std::fs::write(&doc, "old").unwrap();
        let mut want = vec![format!("Doc.{ext}")];
        for t in &temps {
            std::fs::write(d.join(format!("Doc.{t}")), format!("not ours: {t}")).unwrap();
            want.push(format!("Doc.{t}"));
        }
        want.sort();
        write(&doc).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(names(&d), want, "{what}");
        for t in &temps {
            assert_eq!(
                std::fs::read_to_string(d.join(format!("Doc.{t}"))).unwrap(),
                format!("not ours: {t}"),
                "{what}"
            );
        }
        let mut taken = streams(&doc);
        let mut free = free;
        if what == "footprint of the wizard" {
            // new pads get a fresh random id in every file: only the size of the streams is the same
            for (_, d) in taken.iter_mut().chain(free.iter_mut()) {
                d.fill(0);
            }
        }
        assert!(taken == free, "{what}: other content");
        let _ = std::fs::remove_dir_all(&d);

        // the document cannot be replaced (a folder with a file in it): an error, nothing left behind
        let d = folder(&format!("fail{i}"));
        let doc = d.join(format!("Doc.{ext}"));
        std::fs::create_dir(&doc).unwrap();
        std::fs::write(doc.join("x"), "x").unwrap();
        assert!(write(&doc).is_err(), "{what}");
        assert_eq!(names(&d), [format!("Doc.{ext}")], "{what}");
        assert_eq!(names(&doc), ["x"], "{what}");
        let _ = std::fs::remove_dir_all(&d);
    }
    let _ = std::fs::remove_dir_all(&src);
}
