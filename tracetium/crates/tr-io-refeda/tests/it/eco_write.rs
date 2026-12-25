//! PcbDoc writer v6 (QUEUE Q-044): the saves an Engineering Change Order needs on an existing board – the net of a
//! component's pad, the schematic link of a component, the name of a net – each written into the sample board and
//! read back; a board with no such change stays byte-identical.
use tr_conn::sync::{ChangeKind, FootprintSource};
use tr_model::{BoardBuilder, SourceLink};

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr_eco_write_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    (dir, path)
}

fn save(path: &std::path::Path, b: &tr_model::Board) -> tr_io_refeda::Result<()> {
    let template = std::fs::read(path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(b, &template, path)?;
    Ok(())
}

#[test]
fn a_pads_net_a_components_link_and_a_nets_name_are_written_and_read_back() {
    let (dir, path) = sample("all");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut b = BoardBuilder::from_board(board.clone());
    // the board has net SIG with a track and GND without one (see the sample)
    let sig = b.board().net_by_name("SIG").unwrap().id;
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    let pad = b.board().pads_of(r1).next().unwrap().id;
    let had = b.board().pad(pad).unwrap().net;
    assert_ne!(had, Some(sig));
    b.pad_mut(pad).unwrap().net = Some(sig);
    b.component_mut(r1).unwrap().source = Some(SourceLink {
        unique_id: "\\SYMAAAAA\\RRRRRRRR".into(),
        lib_reference: "RES".into(),
        description: "Resistor".into(),
        ..Default::default()
    });
    b.net_mut(sig).unwrap().name = "SIGNAL_A".into();
    let edited = b.build();
    let stats = {
        let template = before.clone();
        tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap()
    };
    assert!(stats.patched >= 3, "{stats:?}");
    assert_eq!(
        stats.added + stats.deleted,
        0,
        "no record is added or dropped"
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let r1b = back.component_by_designator("R1").unwrap();
    assert_eq!(
        r1b.source.as_ref().unwrap().unique_id,
        "\\SYMAAAAA\\RRRRRRRR"
    );
    let net = back.net_by_name("SIGNAL_A").unwrap();
    assert!(back.net_by_name("SIG").is_none());
    assert_eq!(
        back.pads_of(r1b.id).next().unwrap().net,
        Some(net.id),
        "the pad is on the renamed net"
    );
    // the track of the net kept it (a rename moves no net index)
    assert!(back.tracks().iter().any(|t| t.net == Some(net.id)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_without_changes_patches_nothing() {
    let (dir, path) = sample("same");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&board, &template, &path).unwrap();
    assert_eq!(
        (stats.patched, stats.added, stats.deleted),
        (0, 0, 0),
        "{stats:?}"
    );
    assert!(
        !stats.streams.iter().any(|s| s.starts_with("Nets6")),
        "{stats:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_the_writer_cannot_save_is_refused_by_name() {
    let (dir, path) = sample("refuse");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the library reference of the link is read into the component's parameters as well: not saved alone
    let mut b = BoardBuilder::from_board(board.clone());
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    let mut s = b.board().component(r1).unwrap().source.clone().unwrap();
    s.lib_reference = "OTHER".into();
    b.component_mut(r1).unwrap().source = Some(s);
    let e = save(&path, &b.build()).unwrap_err().to_string();
    assert!(e.contains("schematic link of a component"), "{e}");
    // two nets with one name
    let mut b = BoardBuilder::from_board(board.clone());
    let sig = b.board().net_by_name("SIG").unwrap().id;
    let other = b.board().nets().iter().find(|n| n.id != sig).unwrap().id;
    let name = b.board().net(other).unwrap().name.clone();
    b.net_mut(sig).unwrap().name = name.clone();
    let e = save(&path, &b.build()).unwrap_err().to_string();
    assert!(e.contains("two nets would be named"), "{e}");
    // (a removed component is saved since writer v9 – QUEUE Q-096, tests/eco_remove.rs)
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ECO's `FootprintSource::can_save` of a board file: what writer v6 cannot store must fail Validate, not the
/// save. This is the rule the tr-ui implementation follows (QUEUE Q-044 spec §6).
struct V6;
impl FootprintSource for V6 {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        Err(format!("no library in this test ({name})"))
    }
    fn can_save(&self, kind: &ChangeKind) -> Result<(), String> {
        match kind {
            ChangeKind::AddPinToNet { .. }
            | ChangeKind::RemovePinFromNet { .. }
            | ChangeKind::UpdateLink { .. }
            | ChangeKind::ChangeNetName { .. }
            | ChangeKind::AddNet { .. }
            | ChangeKind::ChangeDesignator { .. }
            | ChangeKind::AddClass { .. }
            | ChangeKind::AddClassMember { .. }
            | ChangeKind::RemoveClassMember { .. }
            | ChangeKind::AddDiffPair { .. }
            | ChangeKind::ChangeDiffPair { .. }
            | ChangeKind::RemoveDiffPair { .. }
            | ChangeKind::AddRoom { .. }
            | ChangeKind::AddRule { .. }
            | ChangeKind::ChangeParameters { .. }
            | ChangeKind::ChangeComment { .. } => Ok(()),
            ChangeKind::AddComponent { .. } => Err("adding a component".into()),
            ChangeKind::RemoveComponent { .. } => Err("removing a component".into()),
            ChangeKind::ChangeFootprint { .. } => Err("changing a footprint".into()),
            ChangeKind::RemoveNet { .. } => Err("removing a net".into()),
        }
    }
}

#[test]
fn rows_writer_v6_cannot_store_fail_validation_with_their_reason() {
    let (dir, path) = sample("gate");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // a design that knows nothing: every row is a removal
    let design = tr_conn::Netlist::default();
    let mut l = tr_conn::sync::diff(&design, &board, &tr_conn::sync::SyncOptions::default());
    for c in &mut l.changes {
        c.enabled = true;
    }
    tr_conn::sync::validate(
        &mut l,
        &design,
        &board,
        &V6,
        &tr_conn::sync::Placement::default(),
    );
    let removals: Vec<&tr_conn::sync::Change> = l
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::RemoveComponent { .. }))
        .collect();
    assert!(!removals.is_empty());
    for c in removals {
        assert_eq!(
            c.check,
            Some(Err(
                "cannot be saved in this version: removing a component".into()
            )),
            "{:?}",
            c.kind
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------------------------
// Writer v7 (QUEUE Q-044 phase 5): components placed from a footprint – a library footprint (its own records are
// transplanted) or a component of the same file – with their own designator / comment strings
// ---------------------------------------------------------------------------------------------------------------

/// Footprints of the sample PcbLib, then a component of the board with that footprint (the search order of the
/// application); what the board file can take is not restricted.
struct Libs {
    lib: Vec<tr_io_refeda::pcblib::LibFootprint>,
    board: tr_model::Board,
    use_lib: bool,
}

impl FootprintSource for Libs {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        if self.use_lib {
            if let Some(f) = self.lib.iter().find(|f| f.name == name) {
                let p = f.placed("Sample.PcbLib");
                return Ok(tr_conn::sync::Footprint {
                    component: p.component,
                    parts: p.parts,
                    records: Some(p.records),
                    own_texts: false,
                });
            }
        }
        self.board
            .components()
            .iter()
            .find(|c| c.footprint == name)
            .and_then(|c| tr_conn::sync::Footprint::from_board(&self.board, c.id))
            .ok_or_else(|| format!("footprint {name} not found"))
    }
}

fn part(
    des: &str,
    uid: &str,
    comment: &str,
    pins: &[(&str, Option<&str>)],
) -> tr_conn::CompiledComponent {
    tr_conn::CompiledComponent {
        designator: des.into(),
        source_designator: des.into(),
        uid_path: uid.into(),
        uid_paths: vec![uid.into()],
        hierarchy: vec![],
        comment: comment.into(),
        footprint: "R0603".into(),
        footprint_library: "Sample.PcbLib".into(),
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

fn sample_lib(dir: &std::path::Path) -> Vec<tr_io_refeda::pcblib::LibFootprint> {
    let p = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&p).unwrap();
    tr_io_refeda::pcblib::read_pcblib(&p).unwrap()
}

/// Run the Engineering Change Order of `design` on the board at `path`, save, read back; returns (board read back,
/// rows done, rows of a second comparison).
fn eco_round_trip(
    path: &std::path::Path,
    design: &tr_conn::Netlist,
    libs: &dyn Fn(&tr_model::Board) -> Libs,
    edit: &dyn Fn(&mut BoardBuilder),
) -> (tr_model::Board, usize, Vec<String>) {
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let opts = tr_conn::sync::SyncOptions::default();
    let mut list = tr_conn::sync::diff(design, &board, &opts);
    let src = libs(&board);
    let mut b = BoardBuilder::from_board(board.clone());
    let done = tr_conn::sync::execute(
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
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let again = tr_conn::sync::diff(design, &back, &opts);
    let rows = again
        .changes
        .iter()
        .map(|c| format!("{} {}", c.kind.group().title(), c.kind.object()))
        .collect();
    (back, done, rows)
}

/// The sample design (R1 linked, GND / SIG) plus `extra` parts.
fn sample_design(extra: Vec<tr_conn::CompiledComponent>) -> tr_conn::Netlist {
    let mut c = vec![part(
        "R1",
        "\\CHILDSHT\\ABCDEFGH",
        "10k",
        &[("1", Some("GND")), ("2", Some("SIG"))],
    )];
    c.extend(extra);
    tr_conn::Netlist {
        components: c,
        ..Default::default()
    }
}

#[test]
fn a_library_footprint_is_placed_on_the_sample_board_saved_and_in_sync_afterwards() {
    let (dir, path) = sample("libadd");
    let lib = sample_lib(&dir);
    let design = sample_design(vec![
        part(
            "R2",
            "\\CHILDSHT\\RRRRTWOO",
            "22k",
            &[("1", Some("SIG")), ("2", Some("NEWNET"))],
        ),
        // no comment, a pin that touches nothing
        part(
            "R3",
            "\\CHILDSHT\\RRRTHREE",
            "",
            &[("1", Some("NEWNET")), ("2", None)],
        ),
    ]);
    let (back, done, rows) = eco_round_trip(
        &path,
        &design,
        &|b| Libs {
            lib: lib.clone(),
            board: b.clone(),
            use_lib: true,
        },
        &|_| {},
    );
    // 2 components, 1 net, 3 pins
    assert_eq!(done, 6);
    assert_eq!(
        rows,
        Vec::<String>::new(),
        "a second comparison finds nothing"
    );
    let r2 = back.component_by_designator("R2").unwrap();
    assert_eq!(r2.footprint, "R0603");
    assert_eq!(r2.library, "Sample.PcbLib");
    assert_eq!(r2.comment, "22k");
    assert_eq!(
        r2.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\RRRRTWOO"
    );
    assert_eq!(
        r2.parameters.get("LibReference").map(String::as_str),
        Some("RES")
    );
    let net = |n: &str| back.net_by_name(n).unwrap().id;
    let pads: Vec<(String, Option<tr_model::NetId>)> = back
        .pads_of(r2.id)
        .map(|p| (p.name.clone(), p.net))
        .collect();
    assert_eq!(
        pads,
        vec![
            ("1".to_string(), Some(net("SIG"))),
            ("2".to_string(), Some(net("NEWNET")))
        ]
    );
    // right of the board outline (40 mm wide), the footprint's own silk line came along, one designator and one
    // hidden comment string
    let outline = back.outline().bbox();
    assert!(back.pads_of(r2.id).all(|p| p.position.x > outline.max.x));
    let parts = back.component_parts(r2.id);
    assert_eq!(
        (parts.pads.len(), parts.tracks.len(), parts.texts.len()),
        (2, 1, 2)
    );
    let des = parts
        .texts
        .iter()
        .find(|t| t.role == tr_model::TextRole::Designator)
        .unwrap();
    assert_eq!((des.text.as_str(), des.hidden), ("R2", false));
    let com = parts
        .texts
        .iter()
        .find(|t| t.role == tr_model::TextRole::Comment)
        .unwrap();
    assert_eq!((com.text.as_str(), com.hidden), ("22k", true));
    // the part without a comment
    let r3 = back.component_by_designator("R3").unwrap();
    assert_eq!(r3.comment.trim(), "");
    assert!(back
        .pads_of(r3.id)
        .any(|p| p.name == "2" && p.net.is_none()));
    // R1 and its track are what they were
    assert!(back.component_by_designator("R1").is_some());
    assert_eq!(
        back.tracks()
            .iter()
            .filter(|t| t.component.is_none())
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_placed_footprint_is_saved_turned_and_on_the_bottom_side() {
    let (dir, path) = sample("libflip");
    let lib = sample_lib(&dir);
    let design = sample_design(vec![part(
        "R2",
        "\\CHILDSHT\\RRRRTWOO",
        "22k",
        &[("1", Some("SIG")), ("2", Some("GND"))],
    )]);
    let (back, _, rows) = eco_round_trip(
        &path,
        &design,
        &|b| Libs {
            lib: lib.clone(),
            board: b.clone(),
            use_lib: true,
        },
        // the user moves the new part onto the board, turns it and flips it before the first save
        &|b| {
            let id = b.board().component_by_designator("R2").unwrap().id;
            let at = b.board().component(id).unwrap().position;
            // (the editor moves in whole file units)
            let d = tr_model::Point::new(tr_model::mil(-800.0), tr_model::mil(-120.0));
            b.translate(id, d);
            let at = tr_model::Point::new(at.x + d.x, at.y + d.y);
            b.rotate_component(id, at, 90.0);
            tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, id);
            b.flip_component(id, at.x);
        },
    );
    assert_eq!(rows, Vec::<String>::new());
    let r2 = back.component_by_designator("R2").unwrap();
    assert_eq!(r2.side, tr_model::Side::Bottom);
    // both pads are on the bottom copper layer only, the silk line on the bottom overlay
    assert!(back
        .pads_of(r2.id)
        .all(|p| p.shape_on(1, 2).is_some() && p.shape_on(0, 2).is_none()));
    assert!(back
        .component_parts(r2.id)
        .tracks
        .iter()
        .all(|t| t.layer == tr_model::Layer::Overlay(tr_model::Side::Bottom)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_part_of_a_footprint_the_board_holds_is_placed_without_a_library() {
    let (dir, path) = sample("boardfp");
    let design = sample_design(vec![part(
        "R2",
        "\\CHILDSHT\\RRRRTWOO",
        "22k",
        &[("1", Some("SIG")), ("2", Some("GND"))],
    )]);
    let (back, done, rows) = eco_round_trip(
        &path,
        &design,
        &|b| Libs {
            lib: Vec::new(),
            board: b.clone(),
            use_lib: false,
        },
        &|_| {},
    );
    assert_eq!(done, 3);
    assert_eq!(rows, Vec::<String>::new());
    let r2 = back.component_by_designator("R2").unwrap();
    assert_eq!(
        r2.source.as_ref().unwrap().unique_id,
        "\\CHILDSHT\\RRRRTWOO"
    );
    assert_eq!(back.pads_of(r2.id).count(), 2);
    assert_eq!(r2.comment, "22k");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn twenty_parts_are_transferred_to_a_blank_board() {
    let dir = std::env::temp_dir().join(format!("tr_eco_write_{}_blank", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("PCB1.PcbDoc");
    std::fs::write(&path, tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap()).unwrap();
    let lib = sample_lib(&dir);
    // a chain R1 … R20: N0 – R1 – N1 – R2 – … – R20 – N20
    let parts: Vec<tr_conn::CompiledComponent> = (1..=20)
        .map(|i| {
            let (a, b) = (format!("N{}", i - 1), format!("N{i}"));
            let mut p = part(
                &format!("R{i}"),
                &format!("\\UID{i:05}"),
                "1k",
                &[("1", Some(a.as_str())), ("2", Some(b.as_str()))],
            );
            p.doc = "Sheet1.SchDoc".into();
            p
        })
        .collect();
    let design = tr_conn::Netlist {
        components: parts,
        ..Default::default()
    };
    let (back, done, rows) = eco_round_trip(
        &path,
        &design,
        &|b| Libs {
            lib: lib.clone(),
            board: b.clone(),
            use_lib: true,
        },
        &|_| {},
    );
    // 20 components + 21 nets + 40 pins
    assert_eq!(done, 81);
    assert_eq!(rows, Vec::<String>::new());
    assert_eq!(back.components().len(), 20);
    assert_eq!(back.nets().len(), 21);
    assert_eq!(back.pads().len(), 40);
    // no two parts on top of each other
    let mut at: Vec<(i64, i64)> = back
        .components()
        .iter()
        .map(|c| (c.position.x, c.position.y))
        .collect();
    at.sort();
    at.dedup();
    assert_eq!(at.len(), 20);
    // saved once more without a change: nothing is patched
    let template = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&back, &template, &path).unwrap();
    assert_eq!((stats.patched, stats.added, stats.deleted), (0, 0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------------------------
// Net classes, differential pairs and their classes (QUEUE Q-054)
// ---------------------------------------------------------------------------------------------------------------

fn pair_names(b: &tr_model::Board) -> Vec<(String, String, String)> {
    let n = |id| b.net(id).unwrap().name.clone();
    b.diff_pairs()
        .iter()
        .map(|p| (p.name.clone(), n(p.positive), n(p.negative)))
        .collect()
}

fn net_class(b: &tr_model::Board, name: &str) -> Option<Vec<String>> {
    b.net_classes().iter().find(|c| c.name == name).map(|c| {
        c.nets
            .iter()
            .map(|n| b.net(*n).unwrap().name.clone())
            .collect()
    })
}

#[test]
fn net_classes_pairs_and_pair_classes_are_written_and_read_back() {
    let (dir, path) = sample("classes");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        pair_names(&board),
        [("DP".to_string(), "DP_P".to_string(), "DP_N".to_string())]
    );
    let mut b = BoardBuilder::from_board(board.clone());
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let cl = b.add_net_class("Power", vec![gnd]);
    b.add_net_class("Empty", Vec::new());
    b.add_to_diff_pair_class("Fast", "DP");
    b.add_diff_pair("SG", sig, gnd);
    b.add_to_diff_pair_class("Fast", "SG");
    let edited = b.build();
    let template = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
    assert!(
        stats.structural(),
        "new records renumber what is read after them: {stats:?}"
    );
    assert!(stats.streams.iter().any(|s| s == "Classes6/Data"));
    assert!(stats.streams.iter().any(|s| s == "DifferentialPairs6/Data"));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(net_class(&back, "Power").unwrap(), ["GND"]);
    assert_eq!(net_class(&back, "Empty").unwrap(), Vec::<String>::new());
    assert_eq!(
        pair_names(&back),
        [
            ("DP".to_string(), "DP_P".to_string(), "DP_N".to_string()),
            ("SG".to_string(), "SIG".to_string(), "GND".to_string())
        ]
    );
    let fast = back
        .diff_pair_classes()
        .iter()
        .find(|c| c.name == "Fast")
        .unwrap();
    assert_eq!(fast.members, ["DP", "SG"]);
    assert!(!fast.auto);
    // what was there stays: components, the user component class, the pads' nets
    assert_eq!(back.components().len(), board.components().len());
    assert_eq!(back.component_classes(), board.component_classes());
    let _ = cl;

    // second save: a member more and one less, a pair on other nets, a pair removed, a renamed net
    let mut b = BoardBuilder::from_board(back.clone());
    let power = b
        .board()
        .net_classes()
        .iter()
        .find(|c| c.name == "Power")
        .unwrap()
        .id;
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    b.net_class_mut(power).unwrap().nets = vec![sig];
    let dp = b
        .board()
        .diff_pairs()
        .iter()
        .find(|p| p.name == "DP")
        .unwrap()
        .id;
    let sg = b
        .board()
        .diff_pairs()
        .iter()
        .find(|p| p.name == "SG")
        .unwrap()
        .id;
    b.remove(sg);
    b.remove_from_diff_pair_class("Fast", "SG");
    let (p, n) = {
        let x = b.board().diff_pairs().get(dp).unwrap();
        (x.positive, x.negative)
    };
    {
        let x = b.diff_pair_mut(dp).unwrap();
        x.positive = n;
        x.negative = p;
    }
    b.net_mut(sig).unwrap().name = "SIGNAL".into();
    let _ = gnd;
    let edited = b.build();
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        net_class(&back, "Power").unwrap(),
        ["SIGNAL"],
        "the class lists the net under its new name"
    );
    assert_eq!(
        pair_names(&back),
        [("DP".to_string(), "DP_N".to_string(), "DP_P".to_string())]
    );
    assert_eq!(
        back.diff_pair_classes()
            .iter()
            .find(|c| c.name == "Fast")
            .unwrap()
            .members,
        ["DP"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_renamed_net_keeps_its_pair_and_its_class_in_the_file_kb_0373() {
    // before Q-054 only the net record was renamed: the pair record still named the old net and the pair was
    // silently gone after the next open
    let (dir, path) = sample("pair_rename");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let p = b.net("DP_P");
    b.net_mut(p).unwrap().name = "USB_P".into();
    let edited = b.build();
    let template = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
    assert_eq!(stats.added + stats.deleted, 0, "{stats:?}");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        pair_names(&back),
        [("DP".to_string(), "USB_P".to_string(), "DP_N".to_string())]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-487: a class can list nets the board does not have. They stay in the file by their names, in front of and
/// behind the others, and a net that gets such a name is a member at once.
#[test]
fn a_net_class_keeps_the_members_the_board_has_no_net_for() {
    let (dir, path) = sample("absent_members");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let sig = b.net("SIG");
    let class = b.add_net_class("S[0..3]", vec![sig]);
    b.net_class_mut(class).unwrap().absent = vec!["S2".into(), "S3".into()];
    save(&path, b.board()).unwrap();
    let record = |path: &std::path::Path| {
        String::from_utf8_lossy(&stream_of(path, "Classes6/Data")).into_owned()
    };
    assert!(record(&path).contains("|M0=SIG|M1=S2|M2=S3|"));
    let read = |path: &std::path::Path| tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap().0;
    let back = read(&path);
    let class = |b: &tr_model::Board| {
        let found = b.net_classes().iter().find(|c| c.name == "S[0..3]");
        found.unwrap().clone()
    };
    assert_eq!(net_class(&back, "S[0..3]").unwrap(), ["SIG"]);
    assert_eq!(class(&back).absent, ["S2", "S3"]);

    // a new net S3 and a net renamed to S2
    let mut b = BoardBuilder::from_board(back);
    b.net("S3");
    assert_eq!(net_class(b.board(), "S[0..3]").unwrap(), ["SIG", "S3"]);
    assert_eq!(class(b.board()).absent, ["S2"]);
    let gnd = b.board().net_by_name("GND").unwrap().id;
    b.net_mut(gnd).unwrap().name = "S2".into();
    save(&path, b.board()).unwrap();
    let back = read(&path);
    assert_eq!(net_class(&back, "S[0..3]").unwrap(), ["SIG", "S3", "S2"]);
    assert!(class(&back).absent.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removed_net_class_is_gone_and_a_removed_component_class_is_refused() {
    let (dir, path) = sample("class_refuse");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let gnd = b.net("GND");
    b.add_net_class("Power", vec![gnd]);
    let edited = b.build();
    save(&path, &edited).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(back);
    let id = b
        .board()
        .net_classes()
        .iter()
        .find(|c| c.name == "Power")
        .unwrap()
        .id;
    b.remove(id);
    save(&path, &b.build()).unwrap();
    let (without, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(without.net_classes().iter().all(|c| c.name != "Power"));
    let mut b = BoardBuilder::from_board(without.clone());
    b.add_component_class("Parts", vec!["R1".into()], false);
    save(&path, &b.build()).unwrap();
    // the file has the component class, the board to be saved does not
    let e = save(&path, &without).unwrap_err().to_string();
    assert!(
        e.contains("removing or renaming component classes is not saved yet"),
        "{e}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- component parameters (QUEUE Q-054 phase 6) ----

fn plist(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn stream_of(path: &std::path::Path, name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut c = cfb::open(path).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    d
}

#[test]
fn changed_parameters_of_a_component_are_written_into_its_group_and_read_back() {
    let (dir, path) = sample("params");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the sample keeps an (empty) list for R1 and none for MH1
    let r1 = board.component_by_designator("R1").unwrap();
    assert_eq!(r1.user_parameters, Some(Vec::new()));
    assert_eq!(
        board
            .component_by_designator("MH1")
            .unwrap()
            .user_parameters,
        None
    );
    let mut design = sample_design(vec![]);
    design.components[0].parameters = plist(&[
        ("Comment", "10k"),
        ("Value", "10k"),
        ("Rating", "0,1 W ±5 Ω"),
        ("Note", "*"),
    ]);
    let no_lib = |b: &tr_model::Board| Libs {
        lib: Vec::new(),
        board: b.clone(),
        use_lib: false,
    };
    let (back, done, rows) = eco_round_trip(&path, &design, &no_lib, &|_| {});
    assert_eq!(done, 1);
    assert_eq!(rows, Vec::<String>::new(), "in sync after save and reopen");
    let want = plist(&[("Value", "10k"), ("Rating", "0,1 W ±5 Ω")]);
    assert_eq!(
        back.component_by_designator("R1").unwrap().user_parameters,
        Some(want)
    );
    let data = stream_of(&path, "/PrimitiveParameters/Data");
    let text = String::from_utf8_lossy(&data).to_string();
    assert!(
        text.contains("|ID=Component#0|VARIANTGUID=|COUNT=2"),
        "{text}"
    );
    assert!(
        text.contains("|NAME=Value|VALUE=10k|ISIMPORTED=TRUE"),
        "{text}"
    );
    assert!(text.contains("|UNICODE__VALUE=48,44,49,32,87,32,177,53,32,937|UNICODE=EXISTS"));
    assert_eq!(
        stream_of(&path, "/PrimitiveParameters/Header"),
        1u32.to_le_bytes()
    );
    // a changed text, a removed name; the kept record keeps its bytes
    design.components[0].parameters = plist(&[("Value", "4k7")]);
    let (back, done, rows) = eco_round_trip(&path, &design, &no_lib, &|_| {});
    assert_eq!((done, rows.len()), (1, 0), "{rows:?}");
    assert_eq!(
        back.component_by_designator("R1").unwrap().user_parameters,
        Some(plist(&[("Value", "4k7")]))
    );
    // nothing changed: nothing is written
    let before = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&back, &before, &path).unwrap();
    assert_eq!(
        (stats.patched, stats.added, stats.deleted),
        (0, 0, 0),
        "{stats:?}"
    );
    // a text a board file cannot hold is refused by name, and a list cannot appear where the file keeps none
    let mut b = BoardBuilder::from_board(back.clone());
    let r1 = b.board().component_by_designator("R1").unwrap().id;
    b.component_mut(r1).unwrap().user_parameters = Some(plist(&[("Note", "a|b")]));
    let e = save(&path, &b.build()).unwrap_err().to_string();
    assert!(e.contains("R1") && e.contains("Note"), "{e}");
    let mut b = BoardBuilder::from_board(back.clone());
    let mh = b.board().component_by_designator("MH1").unwrap().id;
    b.component_mut(mh).unwrap().user_parameters = Some(plist(&[("Value", "x")]));
    let e = save(&path, &b.build()).unwrap_err().to_string();
    assert!(e.contains("MH1") && e.contains("no parameter list"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-224 T05: a number in a parameter is text all the way from the sheet file to the board file – no digit, zero, sign
/// or decimal comma is lost, so a transferred value gives no row on the next compare. Another spelling of the same
/// number is a change (text compare, measured in RefEDA, N-094), and it is written as the sheet spells it.
#[test]
fn numbers_in_parameters_keep_their_spelling_through_both_files_and_give_no_new_row() {
    use tr_io_refeda::schdoc::{new, read_schdoc_bytes, write_schdoc};
    let (dir, path) = sample("numbers");
    let texts = [
        "0.1",
        "0.30",
        "2.675",
        "1,5",
        "1.50",
        "-0",
        "+1.5",
        ".5",
        "0603",
        "1e-9",
        "0.254mm",
        "10.0000mil",
        "123456789012345678.9",
        "0,10 %",
    ];
    // the sheet: saved with the program's writer and read back
    let blank = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let mut sheet = read_schdoc_bytes("Sheet1.SchDoc", &blank).unwrap();
    let kept = sheet.objects.len();
    for (i, t) in texts.iter().enumerate() {
        let name = format!("P{i}");
        sheet.objects.push(new::sheet_parameter(&name, t));
    }
    let sheet_path = dir.join("Sheet1.SchDoc");
    write_schdoc(&sheet, Some(&blank), &sheet_path).unwrap();
    let back = read_schdoc_bytes("Sheet1.SchDoc", &std::fs::read(&sheet_path).unwrap()).unwrap();
    let read: Vec<(String, String)> = back.objects[kept..]
        .iter()
        .map(|o| (o.name.clone(), o.text.clone()))
        .collect();
    assert_eq!(read.iter().map(|(_, t)| t).collect::<Vec<_>>(), texts);
    // the board: the same texts transferred, saved and compared again
    let no_lib = |b: &tr_model::Board| Libs {
        lib: Vec::new(),
        board: b.clone(),
        use_lib: false,
    };
    let mut design = sample_design(vec![]);
    design.components[0].parameters = read.clone();
    let (board, done, rows) = eco_round_trip(&path, &design, &no_lib, &|_| {});
    assert_eq!((done, rows), (1, Vec::new()));
    let r1 = board.component_by_designator("R1").unwrap();
    assert_eq!(r1.user_parameters, Some(read.clone()));
    // one value spelled in another way: one change, and the board follows the sheet
    design.components[0].parameters[4].1 = "1.5".into();
    let (board, done, rows) = eco_round_trip(&path, &design, &no_lib, &|_| {});
    assert_eq!((done, rows), (1, Vec::new()));
    let r1 = board.component_by_designator("R1").unwrap();
    assert_eq!(r1.user_parameters.as_ref().unwrap()[4].1, "1.5");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_added_component_is_saved_with_the_parameters_of_its_sheet_component() {
    // from a library footprint (no group to copy) and as a copy of a board component (its group is copied, then
    // rewritten)
    for use_lib in [true, false] {
        let (dir, path) = sample(if use_lib { "paramlib" } else { "paramcopy" });
        let lib = sample_lib(&dir);
        // R1 gets a list first, so that a copy of it would carry R1's parameters
        let mut design = sample_design(vec![]);
        design.components[0].parameters = plist(&[("Value", "10k"), ("Tolerance", "1%")]);
        let libs = |b: &tr_model::Board| Libs {
            lib: lib.clone(),
            board: b.clone(),
            use_lib,
        };
        let (_, done, rows) = eco_round_trip(&path, &design, &libs, &|_| {});
        assert_eq!((done, rows.len()), (1, 0), "{rows:?}");
        let mut r2 = part(
            "R2",
            "\\CHILDSHT\\RRRRTWOO",
            "22k",
            &[("1", Some("SIG")), ("2", Some("GND"))],
        );
        r2.parameters = plist(&[("Comment", "22k"), ("Value", "22k"), ("Power", "¼ W")]);
        design.components.push(r2);
        let (back, done, rows) = eco_round_trip(&path, &design, &libs, &|_| {});
        assert_eq!(done, 3, "use_lib={use_lib}");
        assert_eq!(rows, Vec::<String>::new(), "use_lib={use_lib}");
        assert_eq!(
            back.component_by_designator("R2").unwrap().user_parameters,
            Some(plist(&[("Value", "22k"), ("Power", "¼ W")])),
            "use_lib={use_lib}"
        );
        assert_eq!(
            back.component_by_designator("R1").unwrap().user_parameters,
            Some(plist(&[("Value", "10k"), ("Tolerance", "1%")]))
        );
        let data = stream_of(&path, "/PrimitiveParameters/Data");
        let text = String::from_utf8_lossy(&data).to_string();
        // R2 is the third component record (R1, MH1, R2)
        assert!(
            text.contains("|ID=Component#2|VARIANTGUID=|COUNT=2"),
            "{text}"
        );
        assert_eq!(
            stream_of(&path, "/PrimitiveParameters/Header"),
            2u32.to_le_bytes()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_first_transfer_to_a_blank_board_begins_its_parameter_lists() {
    let dir = std::env::temp_dir().join(format!("tr_eco_write_{}_blankparams", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("PCB1.PcbDoc");
    std::fs::write(&path, tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap()).unwrap();
    let lib = sample_lib(&dir);
    let mut parts = Vec::new();
    for i in 1..=3 {
        let mut p = part(
            &format!("R{i}"),
            &format!("\\UID{i:05}"),
            "1k",
            &[("1", Some("A")), ("2", Some("B"))],
        );
        p.doc = "Sheet1.SchDoc".into();
        p.parameters = plist(&[
            ("Comment", "1k"),
            ("Value", "1k"),
            ("Index", &i.to_string()),
        ]);
        parts.push(p);
    }
    let mut design = tr_conn::Netlist {
        components: parts,
        ..Default::default()
    };
    // what the application passes for a board file of this format
    let pl = tr_conn::sync::Placement {
        parameter_lists: true,
        ..Default::default()
    };
    let opts = tr_conn::sync::SyncOptions::default();
    let round = |design: &tr_conn::Netlist| -> (tr_model::Board, Vec<String>) {
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        let mut list = tr_conn::sync::diff(design, &board, &opts);
        let src = Libs {
            lib: lib.clone(),
            board: board.clone(),
            use_lib: true,
        };
        let mut b = BoardBuilder::from_board(board.clone());
        tr_conn::sync::execute(&mut list, design, &mut b, &src, &pl);
        for c in &list.changes {
            assert_eq!(c.done, Some(Ok(())), "{:?} {:?}", c.kind, c.check);
        }
        let rows = list
            .changes
            .iter()
            .map(|c| format!("{} {}", c.kind.group().title(), c.kind.object()))
            .collect();
        let template = std::fs::read(&path).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
        let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        (back, rows)
    };
    let (back, _) = round(&design);
    for i in 1..=3 {
        assert_eq!(
            back.component_by_designator(&format!("R{i}"))
                .unwrap()
                .user_parameters,
            Some(plist(&[("Value", "1k"), ("Index", &i.to_string())]))
        );
    }
    assert_eq!(
        stream_of(&path, "/PrimitiveParameters/Header"),
        3u32.to_le_bytes()
    );
    // in sync; a later change of a parameter is one row, saved into the group the first save made
    assert!(tr_conn::sync::diff(&design, &back, &opts).is_empty());
    design.components[1].parameters = plist(&[("Value", "2k2"), ("Index", "2")]);
    let (back, rows) = round(&design);
    assert_eq!(rows, ["Change Component Parameters R2: 1 changed (Value)"]);
    assert_eq!(
        back.component_by_designator("R2").unwrap().user_parameters,
        Some(plist(&[("Value", "2k2"), ("Index", "2")]))
    );
    assert!(tr_conn::sync::diff(&design, &back, &opts).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
