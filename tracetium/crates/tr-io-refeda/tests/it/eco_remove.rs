//! PcbDoc writer v9 (QUEUE Q-096): what an Engineering Change Order removes is saved – Remove Component, Remove Net
//! and Change Component Footprint (the old component removed, the new one placed in ONE save). Every case runs the
//! change list on the synthetic sample board, saves, reads back and compares again (no differences left).
use std::io::{Read, Write};
use tr_conn::sync::{ChangeKind, FootprintSource};
use tr_model::{Board, BoardBuilder};

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr_eco_remove_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    (dir, path)
}

/// Footprints of the two sample libraries (R0603, R0805), then a component of the board with that footprint.
struct Libs {
    lib: Vec<tr_io_refeda::pcblib::LibFootprint>,
    board: Board,
}

impl FootprintSource for Libs {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        if let Some(f) = self.lib.iter().find(|f| f.name == name) {
            let p = f.placed(if name == "R0805" {
                "Sample0805.PcbLib"
            } else {
                "Sample.PcbLib"
            });
            return Ok(tr_conn::sync::Footprint {
                component: p.component,
                parts: p.parts,
                records: Some(p.records),
                own_texts: false,
            });
        }
        self.board
            .components()
            .iter()
            .find(|c| c.footprint == name)
            .and_then(|c| tr_conn::sync::Footprint::from_board(&self.board, c.id))
            .ok_or_else(|| format!("footprint {name} not found"))
    }
}

fn libs(dir: &std::path::Path) -> Vec<tr_io_refeda::pcblib::LibFootprint> {
    let a = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&a).unwrap();
    let b = dir.join("Sample0805.PcbLib");
    tr_io_refeda::sample::write_sample_0805_pcblib(&b).unwrap();
    let mut v = tr_io_refeda::pcblib::read_pcblib(&a).unwrap();
    v.extend(tr_io_refeda::pcblib::read_pcblib(&b).unwrap());
    v
}

fn part(
    des: &str,
    footprint: &str,
    comment: &str,
    pins: &[(&str, Option<&str>)],
) -> tr_conn::CompiledComponent {
    let uid = format!("\\CHILDSHT\\UID{des:_>5}");
    tr_conn::CompiledComponent {
        designator: des.into(),
        source_designator: des.into(),
        uid_path: if des == "R1" {
            "\\CHILDSHT\\ABCDEFGH".into()
        } else {
            uid.clone()
        },
        uid_paths: vec![if des == "R1" {
            "\\CHILDSHT\\ABCDEFGH".into()
        } else {
            uid
        }],
        hierarchy: vec![],
        comment: comment.into(),
        footprint: footprint.into(),
        footprint_library: if footprint == "R0805" {
            "Sample0805.PcbLib".into()
        } else {
            "Sample.PcbLib".into()
        },
        lib_reference: "RES".into(),
        description: "Resistor".into(),
        kind: tr_model::ComponentKind::Standard,
        doc: "Child.SchDoc".into(),
        objects: vec![],
        pins: pins
            .iter()
            .map(|(p, n)| (p.to_string(), n.map(String::from)))
            .collect(),
        back: Default::default(),
        parameters: Vec::new(),
    }
}

fn r1() -> tr_conn::CompiledComponent {
    part(
        "R1",
        "R0603",
        "10k",
        &[("1", Some("GND")), ("2", Some("SIG"))],
    )
}

fn design(parts: Vec<tr_conn::CompiledComponent>) -> tr_conn::Netlist {
    tr_conn::Netlist {
        components: parts,
        ..Default::default()
    }
}

/// Run the Engineering Change Order of `design` on the board at `path` (every row must pass), `edit`, save, read
/// back; returns (board read back, the rows that ran, rows of a second comparison).
fn eco(
    path: &std::path::Path,
    design: &tr_conn::Netlist,
    lib: &[tr_io_refeda::pcblib::LibFootprint],
    edit: &dyn Fn(&mut BoardBuilder),
) -> (Board, Vec<ChangeKind>, Vec<String>) {
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let opts = tr_conn::sync::SyncOptions::default();
    let mut list = tr_conn::sync::diff(design, &board, &opts);
    let src = Libs {
        lib: lib.to_vec(),
        board: board.clone(),
    };
    let mut b = BoardBuilder::from_board(board.clone());
    tr_conn::sync::execute(
        &mut list,
        design,
        &mut b,
        &src,
        &tr_conn::sync::Placement::default(),
    );
    for c in &list.changes {
        assert_eq!(c.done, Some(Ok(())), "{:?} {:?}", c.kind, c.check);
    }
    edit(&mut b);
    let edited = b.build();
    let template = std::fs::read(path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, path).unwrap();
    assert!(stats.structural() || list.changes.is_empty(), "{stats:?}");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let again = tr_conn::sync::diff(design, &back, &opts);
    let rows = again
        .changes
        .iter()
        .map(|c| format!("{} {}", c.kind.group().title(), c.kind.object()))
        .collect();
    (
        back,
        list.changes.into_iter().map(|c| c.kind).collect(),
        rows,
    )
}

fn stream(path: &std::path::Path, name: &str) -> Vec<u8> {
    let mut c = cfb::open(path).unwrap();
    let mut v = Vec::new();
    if let Ok(mut s) = c.open_stream(name) {
        s.read_to_end(&mut v).unwrap();
    }
    v
}

fn header(path: &std::path::Path, stem: &str) -> u32 {
    let h = stream(path, &format!("/{stem}/Header"));
    u32::from_le_bytes([h[0], h[1], h[2], h[3]])
}

fn all_streams(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::open(path).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut v = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut v).unwrap();
            (n, v)
        })
        .collect()
}

/// A component as a user sees it, without ids and file indices: placement, link, pads with their nets by NAME,
/// strings, parameters.
fn look(b: &Board, des: &str) -> String {
    let c = b.component_by_designator(des).unwrap();
    let mut pads: Vec<String> = b
        .pads_of(c.id)
        .map(|p| {
            format!(
                "{}@{:?}/{:?}",
                p.name,
                p.position,
                b.net_name(p.net).unwrap_or("-")
            )
        })
        .collect();
    pads.sort();
    let parts = b.component_parts(c.id);
    let mut texts: Vec<String> = parts
        .texts
        .iter()
        .map(|t| format!("{}@{:?}/{:?}", t.text, t.position, t.layer))
        .collect();
    texts.sort();
    format!(
        "{} {} {:?} {:?} {:?} {:?} link={:?} pads={pads:?} texts={texts:?} tracks={} bodies={} params={:?}",
        c.designator,
        c.footprint,
        c.position,
        c.rotation,
        c.side,
        c.comment,
        c.source.as_ref().map(|s| s.unique_id.clone()),
        parts.tracks.len(),
        parts.bodies.len(),
        c.user_parameters
    )
}

/// The free copper of a board with its nets by NAME.
fn copper(b: &Board) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for t in b.tracks().iter().filter(|t| t.component.is_none()) {
        v.push(format!(
            "track {:?}-{:?} {:?}",
            t.start,
            t.end,
            b.net_name(t.net)
        ));
    }
    for x in b.vias().iter() {
        v.push(format!("via {:?} {:?}", x.position, b.net_name(x.net)));
    }
    for p in b.pads().iter().filter(|p| p.component.is_none()) {
        v.push(format!(
            "pad {} {:?} {:?}",
            p.name,
            p.position,
            b.net_name(p.net)
        ));
    }
    for p in b.polygons().iter() {
        v.push(format!("pour {} {:?}", p.name, b.net_name(p.net)));
    }
    v.sort();
    v
}

/// The sample board with R2, R3 and R4 placed from the library and saved: R1 (the file's own, with its links and
/// classes), MH1, then three components this application wrote. R3 lies on the bottom side, turned.
fn four_resistors(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, tr_conn::Netlist) {
    let (dir, path) = sample(tag);
    let lib = libs(&dir);
    let d = design(vec![
        r1(),
        part(
            "R2",
            "R0603",
            "22k",
            &[("1", Some("SIG")), ("2", Some("MID"))],
        ),
        part(
            "R3",
            "R0603",
            "33k",
            &[("1", Some("MID")), ("2", Some("GND"))],
        ),
        part(
            "R4",
            "R0603",
            "47k",
            &[("1", Some("MID")), ("2", Some("SIG"))],
        ),
    ]);
    let (back, _, rows) = eco(&path, &d, &lib, &|b| {
        let r3 = b.board().component_by_designator("R3").unwrap();
        let (id, at) = (r3.id, r3.position);
        b.flip_component(id, at.x);
        b.rotate_component(id, at, 90.0);
    });
    assert_eq!(rows, Vec::<String>::new());
    assert_eq!(back.components().len(), 5);
    (dir, path, d)
}

#[test]
fn the_first_a_middle_and_the_last_component_are_removed_and_the_rest_stays_what_it_was() {
    for victim in ["R1", "R3", "R4"] {
        let (dir, path, mut d) = four_resistors(&format!("comp{victim}"));
        let lib = libs(&dir);
        let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        let (pads0, texts0, tracks0) = (
            header(&path, "Pads6"),
            header(&path, "Texts6"),
            header(&path, "Tracks6"),
        );
        let own = before.component_parts(before.component_by_designator(victim).unwrap().id);
        let params0 = text_records(&stream(&path, "/PrimitiveParameters/Data"));
        let des0: Vec<String> = text_records(&stream(&path, "/Components6/Data"))
            .iter()
            .map(|r| key(r, "SOURCEDESIGNATOR").unwrap_or_default())
            .collect();
        d.components.retain(|c| c.designator != victim);
        let (back, ran, rows) = eco(&path, &d, &lib, &|_| {});
        assert!(
            ran.iter()
                .any(|k| matches!(k, ChangeKind::RemoveComponent { designator, .. } if designator == victim)),
            "{victim}: {ran:?}"
        );
        assert_eq!(
            rows,
            Vec::<String>::new(),
            "{victim}: in sync after the save"
        );
        assert!(back.component_by_designator(victim).is_none());
        assert_eq!(back.components().len(), 4);
        for other in ["R1", "R2", "R3", "R4", "MH1"] {
            if other != victim {
                assert_eq!(
                    look(&back, other),
                    look(&before, other),
                    "{victim}: {other}"
                );
            }
        }
        assert_eq!(copper(&back), copper(&before), "{victim}: free copper");
        // the file: the component's record, its pads, strings and silk are gone and the headers count what is left
        assert_eq!(header(&path, "Components6"), 4, "{victim}");
        assert_eq!(
            header(&path, "Pads6"),
            pads0 - own.pads.len() as u32,
            "{victim}"
        );
        assert_eq!(
            header(&path, "Texts6"),
            texts0 - own.texts.len() as u32,
            "{victim}"
        );
        assert_eq!(
            header(&path, "Tracks6"),
            tracks0 - own.tracks.len() as u32,
            "{victim}"
        );
        assert!(own.pads.len() == 2 && !own.texts.is_empty());
        // every parameter group still names the component it named before (by the component's place among the
        // records that stay); the groups of the removed one are gone
        let des = |p: &std::path::Path| -> Vec<String> {
            text_records(&stream(p, "/Components6/Data"))
                .iter()
                .map(|r| key(r, "SOURCEDESIGNATOR").unwrap_or_default())
                .collect()
        };
        let groups = |recs: &[String], des: &[String]| -> Vec<(String, String)> {
            recs.iter()
                .filter_map(|r| {
                    let n: usize = key(r, "ID")?.strip_prefix("Component#")?.parse().ok()?;
                    Some((key(r, "PRIMITIVEID")?, des[n].clone()))
                })
                .collect()
        };
        let old_groups: Vec<(String, String)> = groups(&params0, &des0)
            .into_iter()
            .filter(|(_, d)| d != victim)
            .collect();
        assert_eq!(
            groups(
                &text_records(&stream(&path, "/PrimitiveParameters/Data")),
                &des(&path)
            ),
            old_groups,
            "{victim}"
        );
        assert!(!old_groups.is_empty());
        assert_eq!(
            header(&path, "PrimitiveParameters") as usize,
            old_groups.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn text_records(d: &[u8]) -> Vec<String> {
    let (mut i, mut v) = (0, Vec::new());
    while i + 4 <= d.len() {
        let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        v.push(String::from_utf8_lossy(&d[i + 4..(i + 4 + n).min(d.len())]).to_string());
        i += 4 + n;
    }
    v
}

fn key(rec: &str, k: &str) -> Option<String> {
    rec.trim_end_matches('\0')
        .split('|')
        .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
        .map(String::from)
}

#[test]
fn a_net_that_lost_its_last_pin_is_removed_and_its_copper_stays_without_a_net() {
    let (dir, path) = sample("net");
    let lib = libs(&dir);
    let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let names = |b: &Board| b.nets().iter().map(|n| n.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&before), ["GND", "SIG", "DP_P", "DP_N"]);
    let sig = before.net_by_name("SIG").unwrap().id;
    assert_eq!(
        before
            .tracks()
            .iter()
            .filter(|t| t.net == Some(sig))
            .count(),
        1
    );
    assert_eq!(
        before.vias().iter().filter(|v| v.net == Some(sig)).count(),
        1
    );
    // pin 2 of R1 leaves SIG: the net has no pin any more
    let d = design(vec![part(
        "R1",
        "R0603",
        "10k",
        &[("1", Some("GND")), ("2", None)],
    )]);
    let (back, ran, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(
        ran.iter()
            .any(|k| matches!(k, ChangeKind::RemoveNet { name, .. } if name == "SIG")),
        "{ran:?}"
    );
    assert_eq!(rows, Vec::<String>::new());
    assert_eq!(names(&back), ["GND", "DP_P", "DP_N"]);
    assert_eq!(header(&path, "Nets6"), 3);
    // the routed copper of the net stays, without a net; everything else keeps its net
    let expect: Vec<String> = copper(&before)
        .into_iter()
        .map(|l| l.replace("Some(\"SIG\")", "None"))
        .collect();
    let mut expect = expect;
    expect.sort();
    assert_eq!(copper(&back), expect);
    assert!(copper(&back)
        .iter()
        .any(|l| l.starts_with("track") && l.ends_with("None")));
    assert!(copper(&back).iter().any(|l| l.contains("Some(\"DP_N\")")));
    assert!(copper(&back)
        .iter()
        .any(|l| l.starts_with("pour") && l.contains("GND")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_and_the_last_net_of_the_file_are_removed() {
    let (dir, path) = sample("netends");
    let template = std::fs::read(&path).unwrap();
    let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the first net carries a pour: the pour stays, without a net
    let mut b = BoardBuilder::from_board(before.clone());
    b.remove(before.net_by_name("GND").unwrap().id);
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let expect: Vec<String> = {
        let mut v: Vec<String> = copper(&before)
            .into_iter()
            .map(|l| l.replace("Some(\"GND\")", "None"))
            .collect();
        v.sort();
        v
    };
    assert_eq!(copper(&back), expect);
    assert_eq!(back.polygons().len(), before.polygons().len());
    assert!(back.polygons().iter().all(|p| p.net.is_none()));
    assert_eq!(look(&back, "R1"), look(&before, "R1").replace("GND", "-"));
    assert!(!String::from_utf8_lossy(&stream(&path, "/Polygons6/Data")).contains("|NET="));
    // the last net is a member of a differential pair: the pair goes first (the change list does that), then the net
    std::fs::write(&path, &template).unwrap();
    let mut b = BoardBuilder::from_board(before.clone());
    let pair = before.diff_pairs().iter().next().unwrap().id;
    b.remove(pair);
    b.remove(before.net_by_name("DP_N").unwrap().id);
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        back.nets()
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["GND", "SIG", "DP_P"]
    );
    assert!(back.diff_pairs().is_empty());
    let expect: Vec<String> = {
        let mut v: Vec<String> = copper(&before)
            .into_iter()
            .map(|l| l.replace("Some(\"DP_N\")", "None"))
            .collect();
        v.sort();
        v
    };
    assert_eq!(copper(&back), expect);
    // a net still in a pair is refused by the name of the pair, the file untouched
    std::fs::write(&path, &template).unwrap();
    let mut b = BoardBuilder::from_board(before.clone());
    b.remove(before.net_by_name("DP_N").unwrap().id);
    let e = tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path)
        .unwrap_err()
        .to_string();
    assert!(e.contains("differential pair DP"), "{e}");
    assert_eq!(std::fs::read(&path).unwrap(), template);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removal_and_an_addition_are_saved_by_one_save() {
    let (dir, path, mut d) = four_resistors("mixed");
    let lib = libs(&dir);
    let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the last component of the file goes, a part of the same footprint comes, a middle one goes too
    d.components
        .retain(|c| c.designator != "R4" && c.designator != "R2");
    d.components.push(part(
        "R7",
        "R0603",
        "68k",
        &[("1", Some("NEW")), ("2", Some("GND"))],
    ));
    let (back, ran, rows) = eco(&path, &d, &lib, &|_| {});
    assert_eq!(
        ran.iter()
            .filter(|k| matches!(k, ChangeKind::RemoveComponent { .. }))
            .count(),
        2
    );
    assert!(ran
        .iter()
        .any(|k| matches!(k, ChangeKind::AddComponent { .. })));
    assert_eq!(rows, Vec::<String>::new());
    let mut des: Vec<&str> = back
        .components()
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    des.sort();
    assert_eq!(des, ["MH1", "R1", "R3", "R7"]);
    for other in ["R1", "R3", "MH1"] {
        assert_eq!(look(&back, other), look(&before, other), "{other}");
    }
    let r7 = back.component_by_designator("R7").unwrap();
    assert_eq!(
        r7.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\UID___R7"
    );
    assert_eq!(r7.comment, "68k");
    // MID lost R2 and R4 but keeps R3; the new net exists
    assert!(back.net_by_name("MID").is_some() && back.net_by_name("NEW").is_some());
    assert_eq!(header(&path, "Components6"), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_part_is_added_without_a_library_while_the_last_component_goes() {
    // the board's own R0603 parts are the only source of the footprint; R2 was placed by an earlier update
    let (dir, path) = sample("boardfp");
    let lib = libs(&dir);
    let d1 = design(vec![
        r1(),
        part(
            "R2",
            "R0603",
            "22k",
            &[("1", Some("SIG")), ("2", Some("GND"))],
        ),
    ]);
    let (_, _, rows) = eco(&path, &d1, &lib, &|_| {});
    assert_eq!(rows, Vec::<String>::new());
    let d2 = design(vec![
        r1(),
        part(
            "R5",
            "R0603",
            "1k",
            &[("1", Some("SIG")), ("2", Some("GND"))],
        ),
    ]);
    let (back, ran, rows) = eco(&path, &d2, &[], &|_| {});
    assert!(ran.iter().any(
        |k| matches!(k, ChangeKind::RemoveComponent { designator, .. } if designator == "R2")
    ));
    assert_eq!(rows, Vec::<String>::new());
    let r5 = back.component_by_designator("R5").unwrap();
    assert_eq!(
        r5.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\UID___R5"
    );
    assert!(back.component_by_designator("R2").is_none());
    assert_eq!(header(&path, "Components6"), 3);
    // a second part next to R5, which this application placed from the same footprint: it keeps its own link
    let d2b = design(vec![
        r1(),
        part(
            "R5",
            "R0603",
            "1k",
            &[("1", Some("SIG")), ("2", Some("GND"))],
        ),
        part(
            "R9",
            "R0603",
            "9k",
            &[("1", Some("SIG")), ("2", Some("GND"))],
        ),
    ]);
    let (back, _, rows) = eco(&path, &d2b, &[], &|_| {});
    assert_eq!(rows, Vec::<String>::new());
    assert_eq!(
        back.component_by_designator("R9")
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .unique_id,
        "\\CHILDSHT\\UID___R9"
    );
    // a part whose only footprint source on the board is a component that the same list removes: it is written from
    // that component before the component goes
    let d3 = design(vec![part(
        "R6",
        "R0603",
        "6k",
        &[("1", Some("SIG")), ("2", Some("GND"))],
    )]);
    let template = std::fs::read(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let pads = |b: &Board, d: &str| b.pads_of(b.component_by_designator(d).unwrap().id).count();
    let mut list = tr_conn::sync::diff(&d3, &board, &tr_conn::sync::SyncOptions::default());
    for c in &mut list.changes {
        c.enabled = true;
    }
    let mut b = BoardBuilder::from_board(board.clone());
    tr_conn::sync::execute(
        &mut list,
        &d3,
        &mut b,
        &Libs {
            lib: Vec::new(),
            board: board.clone(),
        },
        &tr_conn::sync::Placement::default(),
    );
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let left = tr_conn::sync::diff(&d3, &back, &tr_conn::sync::SyncOptions::default());
    assert!(left.changes.is_empty(), "{:?}", left.changes);
    let r6 = back.component_by_designator("R6").unwrap();
    assert_eq!(
        (r6.footprint.as_str(), r6.comment.as_str()),
        ("R0603", "6k")
    );
    assert_eq!(
        r6.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\UID___R6"
    );
    assert_eq!(pads(&back, "R6"), pads(&board, "R9"));
    for gone in ["R1", "R5", "R9"] {
        assert!(back.component_by_designator(gone).is_none(), "{gone}");
    }
    assert_eq!(
        back.components().len(),
        header(&path, "Components6") as usize
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_footprint_keeps_designator_comment_place_side_turn_and_nets() {
    let (dir, path) = sample("fp");
    let lib = libs(&dir);
    let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let old = before.component_by_designator("R1").unwrap().clone();
    let d = design(vec![part(
        "R1",
        "R0805",
        "10k",
        &[("1", Some("GND")), ("2", Some("SIG"))],
    )]);
    let (back, ran, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(
        ran.iter().any(|k| matches!(k, ChangeKind::ChangeFootprint { from, to, .. } if from == "R0603" && to == "R0805")),
        "{ran:?}"
    );
    assert_eq!(rows, Vec::<String>::new(), "in sync after the save");
    let new = back.component_by_designator("R1").unwrap();
    assert_eq!(new.footprint, "R0805");
    assert_eq!(
        (new.position, new.rotation, new.side, &new.comment),
        (old.position, old.rotation, old.side, &old.comment)
    );
    assert_eq!(
        new.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\ABCDEFGH"
    );
    let nets = |b: &Board, c| {
        let mut v: Vec<(String, String)> = b
            .pads_of(c)
            .map(|p| (p.name.clone(), b.net_name(p.net).unwrap_or("-").to_string()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(nets(&back, new.id), nets(&before, old.id));
    // the pads are the new footprint's (wider apart than R0603's)
    let span = |b: &Board, c| {
        let xs: Vec<i64> = b.pads_of(c).map(|p| p.position.x).collect();
        xs.iter().max().unwrap() - xs.iter().min().unwrap()
    };
    assert!(span(&back, new.id) > span(&before, old.id));
    // the placed strings moved over: same text, same place
    let strings = |b: &Board, c| {
        let mut v: Vec<String> = b
            .component_parts(c)
            .texts
            .iter()
            .filter(|t| !t.text.starts_with('.'))
            .map(|t| format!("{} {:?} {:?} {:?}", t.text, t.position, t.layer, t.role))
            .collect();
        v.sort();
        v
    };
    assert_eq!(strings(&back, new.id), strings(&before, old.id));
    assert_eq!(header(&path, "Components6"), 2);
    assert_eq!(copper(&back), copper(&before));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_changes_on_the_bottom_side_turned_next_to_a_removal_and_an_addition() {
    let (dir, path, mut d) = four_resistors("fpmixed");
    let lib = libs(&dir);
    let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let old = before.component_by_designator("R3").unwrap().clone();
    assert_eq!(old.side, tr_model::Side::Bottom);
    d.components.retain(|c| c.designator != "R2");
    for c in &mut d.components {
        if c.designator == "R3" {
            c.footprint = "R0805".into();
            c.footprint_library = "Sample0805.PcbLib".into();
        }
    }
    d.components.push(part(
        "R8",
        "R0805",
        "8k",
        &[("1", Some("MID")), ("2", Some("GND"))],
    ));
    let (back, ran, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(ran
        .iter()
        .any(|k| matches!(k, ChangeKind::ChangeFootprint { .. })));
    assert!(ran
        .iter()
        .any(|k| matches!(k, ChangeKind::RemoveComponent { .. })));
    assert!(ran
        .iter()
        .any(|k| matches!(k, ChangeKind::AddComponent { .. })));
    assert_eq!(rows, Vec::<String>::new());
    let new = back.component_by_designator("R3").unwrap();
    assert_eq!(new.footprint, "R0805");
    assert_eq!(
        (new.position, new.rotation, new.side, &new.comment),
        (old.position, old.rotation, old.side, &old.comment)
    );
    assert!(back
        .pads_of(new.id)
        .all(|p| p.shape_on(1, 2).is_some() && p.shape_on(0, 2).is_none()));
    for other in ["R1", "R4", "MH1"] {
        assert_eq!(look(&back, other), look(&before, other), "{other}");
    }
    assert_eq!(back.components().len(), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_saved_after_the_removal_is_taken_back_is_stream_identical() {
    let (dir, path, _) = four_resistors("undo");
    let template = std::fs::read(&path).unwrap();
    let before = all_streams(&path);
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // remove R2 and a net in the editor, then take both back (Undo restores the board object for object)
    let mut b = BoardBuilder::from_board(board.clone());
    b.remove(board.component_by_designator("R2").unwrap().id);
    b.remove(board.net_by_name("MID").unwrap().id);
    assert_ne!(b.board().components().len(), board.components().len());
    let undone = board.clone();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&undone, &template, &path).unwrap();
    assert_eq!((stats.patched, stats.added, stats.deleted), (0, 0, 0));
    assert_eq!(all_streams(&path), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_a_stream_the_pass_does_not_know_refuses_by_its_name_and_stays_untouched() {
    let (dir, path) = sample("refuse");
    {
        let mut c = cfb::open_rw(&path).unwrap();
        c.create_storage("/Mystery6").unwrap();
        c.create_stream("/Mystery6/Data")
            .unwrap()
            .write_all(&[1, 2, 3, 4])
            .unwrap();
        c.flush().unwrap();
    }
    let template = std::fs::read(&path).unwrap();
    let why = tr_io_refeda::pcbwrite::removal_refusal(&template).unwrap();
    assert!(why.contains("Mystery6"), "{why}");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().id;
    for net in [false, true] {
        let mut b = BoardBuilder::from_board(board.clone());
        if net {
            b.remove(board.net_by_name("SIG").unwrap().id);
        } else {
            b.remove(r1);
        }
        let e = tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path)
            .unwrap_err()
            .to_string();
        assert!(e.contains("Mystery6"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), template, "file untouched");
    }
    // every other edit of such a file is saved as before
    let mut b = BoardBuilder::from_board(board.clone());
    b.translate(r1, tr_model::Point::new(tr_model::mil(100.0), 0));
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    // the plain sample has nothing in the way
    let (_d2, p2) = sample("refuse2");
    assert_eq!(
        tr_io_refeda::pcbwrite::removal_refusal(&std::fs::read(&p2).unwrap()),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}
