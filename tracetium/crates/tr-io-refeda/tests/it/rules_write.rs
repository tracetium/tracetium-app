//! Design rules through the PcbDoc reader and writer (Q-041 phase 2): every record is kept on its rule, an unchanged
//! board writes `Rules6` byte for byte, an edited / added / deleted / re-prioritised rule is saved and reads back.
//! Synthetic board (probe P1) with synthetic rule records in the reference's own key order.
use std::io::Read;
use std::path::PathBuf;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::sample::{clearance_rule, polygon_connect_rule, write_probe_p1_rules};
use tr_model::rule_record::length_text;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, RuleKind, RuleType};

fn width_rule(name: &str, prio: u32, scope: &str, pref_mil: f64) -> String {
    format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=Width|NETSCOPE=DifferentNets|LAYERKIND=SameLayer|SCOPE1EXPRESSION={scope}|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={prio}|COMMENT=|UNIQUEID=W{prio}PROBEX|DEFINEDBYLOGICALDOCUMENT=FALSE|MAXLIMIT=100mil|MINLIMIT=5mil|PREFEREDWIDTH={pref_mil}mil"
    )
}

/// The probe board with five rules; returns (directory, file bytes).
fn sample(tag: &str) -> (PathBuf, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr_rules_write_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("rules.PcbDoc");
    write_probe_p1_rules(
        &f,
        false,
        true,
        &[
            (0, clearance_rule(8.0)),
            (2, width_rule("Width_GND", 1, "InNet('GND')", 20.0)),
            (20, polygon_connect_rule("Relief", 10.0, 4, 90, 10.0)),
            (2, width_rule("Width", 2, "All", 10.0)),
            (99, "|RULEKIND=FutureKind|NAME=Future|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|UNIQUEID=FUTUREXX|SOMEKEY=some value".to_string()),
        ],
    )
    .unwrap();
    let bytes = std::fs::read(&f).unwrap();
    (dir, bytes)
}

fn stream(file: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    d
}

/// `Rules6/Data` split into records (ordinal, body).
fn records(file: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let d = stream(file, "/Rules6/Data");
    let (mut i, mut out) = (0, Vec::new());
    while i + 6 <= d.len() {
        let n = u32::from_le_bytes([d[i + 2], d[i + 3], d[i + 4], d[i + 5]]) as usize;
        out.push((
            u16::from_le_bytes([d[i], d[i + 1]]),
            d[i + 6..i + 6 + n].to_vec(),
        ));
        i += 6 + n;
    }
    assert_eq!(i, d.len());
    out
}

fn header_count(file: &[u8]) -> u32 {
    let h = stream(file, "/Rules6/Header");
    u32::from_le_bytes([h[0], h[1], h[2], h[3]])
}

fn rule<'a>(b: &'a Board, name: &str) -> &'a tr_model::Rule {
    b.rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == name)
        .unwrap_or_else(|| panic!("no rule {name}"))
}

/// Edit the board read from `bytes`, write it, return (stats, written bytes, re-read board).
fn edit(
    tag: &str,
    f: impl FnOnce(&mut BoardBuilder),
) -> (
    tr_io_refeda::pcbwrite::PcbWriteStats,
    Vec<u8>,
    Vec<u8>,
    Board,
) {
    let (dir, bytes) = sample(tag);
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let mut b = BoardBuilder::from_board(board);
    f(&mut b);
    let out = dir.join("out.PcbDoc");
    let st = write_pcbdoc(&b.build(), &bytes, &out).unwrap();
    let written = std::fs::read(&out).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    (st, bytes, written, back)
}

#[test]
fn reader_keeps_every_record_and_types_it() {
    let (_, bytes) = sample("read");
    let (b, st) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let file: Vec<&tr_model::Rule> = b.rules().iter().filter(|r| !r.is_derived()).collect();
    assert_eq!(file.len(), 5);
    // + the polygon-connect per-kind view; the clearance rule has no object table
    assert_eq!(st.rules, 6);
    let recs = records(&bytes);
    for (r, (ord, body)) in file.iter().zip(&recs) {
        assert_eq!(r.ordinal, Some(*ord));
        // the record rebuilds from the rule byte for byte
        let mut t = Vec::new();
        for (k, v) in &r.raw {
            t.extend(format!("|{k}={v}").bytes());
        }
        t.push(0);
        assert_eq!(&t, body, "{}", r.name);
    }
    let w = rule(&b, "Width_GND");
    assert_eq!(
        (w.rule_type(), w.priority, w.unique_id.as_str()),
        (RuleType::Width, 1, "W1PROBEX")
    );
    assert_eq!(w.scope_text(1), Some("InNet('GND')"));
    assert_eq!(
        rule(&b, "Clearance").kind,
        RuleKind::Clearance { gap: mil(8.0) }
    );
    assert_eq!(
        rule(&b, "Future").rule_type(),
        RuleType::Unknown("FutureKind".into())
    );
    assert_eq!(
        b.rules_of_type(&RuleType::Width)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Width_GND", "Width"]
    );
}

#[test]
fn unchanged_rules_are_not_rewritten() {
    let (st, bytes, written, _) = edit("same", |_| {});
    assert!(st.streams.is_empty(), "{:?}", st.streams);
    assert_eq!(
        stream(&written, "/Rules6/Data"),
        stream(&bytes, "/Rules6/Data")
    );
}

#[test]
fn edited_value_changes_only_its_record() {
    let (st, bytes, written, back) = edit("edit", |b| {
        let id = rule(b.board(), "Width_GND").id;
        assert!(b.set_rule_param(id, "PREFEREDWIDTH", &length_text(mil(25.0))));
        assert!(b.set_rule_param(id, "SCOPE1EXPRESSION", "InNetClass('Power')"));
    });
    assert_eq!(st.streams, ["Rules6/Data"]);
    assert_eq!((st.patched, st.added, st.deleted), (1, 0, 0));
    assert!(!st.structural());
    let (old, new) = (records(&bytes), records(&written));
    assert_eq!(old.len(), new.len());
    for (i, (o, n)) in old.iter().zip(&new).enumerate() {
        assert_eq!(o == n, i != 1, "record {i}");
    }
    let text = String::from_utf8(new[1].1.clone()).unwrap();
    assert_eq!(
        text,
        String::from_utf8(old[1].1.clone())
            .unwrap()
            .replace("PREFEREDWIDTH=20mil", "PREFEREDWIDTH=25mil")
            .replace(
                "SCOPE1EXPRESSION=InNet('GND')",
                "SCOPE1EXPRESSION=InNetClass('Power')"
            )
    );
    let w = rule(&back, "Width_GND");
    assert!(matches!(w.kind, RuleKind::Width { width } if width.preferred == mil(25.0)));
    assert_eq!(w.scope1, tr_model::Scope::NetClass("Power".into()));
    assert_eq!(header_count(&written), 5);
}

#[test]
fn new_rule_is_appended_with_a_fresh_unique_id() {
    let (st, bytes, written, back) = edit("add", |b| {
        let id = b.new_rule(&RuleType::Width).unwrap();
        assert!(b.set_rule_param(id, "MINLIMIT", "7mil"));
    });
    assert_eq!((st.added, st.deleted), (1, 0));
    assert!(
        st.structural(),
        "the editor reloads: the new rule got its unique id in the file"
    );
    assert_eq!(header_count(&bytes), 5);
    assert_eq!(header_count(&written), 6);
    let new = records(&written);
    assert_eq!(new.len(), 6);
    assert_eq!(new[5].0, 2, "kind ordinal of the copied rule");
    // the clearance, polygon-connect and unknown-kind records are untouched; both old width rules moved one down
    let old = records(&bytes);
    assert!(old[0] == new[0] && old[2] == new[2] && old[4] == new[4]);
    let ws = back.rules_of_type(&RuleType::Width);
    assert_eq!(
        ws.iter()
            .map(|r| (r.name.as_str(), r.priority))
            .collect::<Vec<_>>(),
        [("Width_1", 1), ("Width_GND", 2), ("Width", 3)]
    );
    let n = ws[0];
    assert_eq!(n.scope_text(1), Some("All"));
    assert!(
        matches!(n.kind, RuleKind::Width { width } if width.min == mil(7.0) && width.preferred == mil(10.0))
    );
    assert_eq!(n.unique_id.len(), 8);
    assert!(n.unique_id.chars().all(|c| c.is_ascii_uppercase()));
    let mut ids: Vec<&str> = back
        .rules()
        .iter()
        .filter(|r| !r.is_derived())
        .map(|r| r.unique_id.as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 6, "unique ids stay unique");
}

/// Add a rule record as Update PCB does: priority 1 of its kind, the others one down.
fn add_first(b: &mut BoardBuilder, ordinal: u16, text: &str) -> tr_model::RuleId {
    let raw: Vec<(String, String)> = text
        .split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let id = b.add_rule_record(Some(ordinal), raw);
    let ty = b.board().rules().get(id).unwrap().rule_type();
    let mut order = vec![id];
    order.extend(
        b.board()
            .rules_of_type(&ty)
            .iter()
            .map(|r| r.id)
            .filter(|x| *x != id),
    );
    b.set_rule_priorities(&order);
    id
}

fn room(name: &str, uid: &str) -> String {
    format!("RULEKIND=RoomDefinition|NAME={name}|SCOPE1EXPRESSION=InComponentClass('{name}')|SCOPE2EXPRESSION=All|ENABLED=TRUE|PRIORITY=1|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE")
}

/// `<name> <priority>` of every record, in file order.
fn list(file: &[u8]) -> Vec<String> {
    let (b, _) = read_pcbdoc_bytes("t", file).unwrap();
    b.rules()
        .iter()
        .filter(|r| !r.is_derived())
        .map(|r| format!("{} {}", r.name, r.param("PRIORITY").unwrap_or("")))
        .collect()
}

/// Measured in the reference tool (QUEUE Q-303): what Update PCB adds goes to the start of `Rules6`, rules and rooms
/// alike, the last added first; the records of the file keep their places and only their `PRIORITY` grows. The same
/// again on the saved board.
#[test]
fn rules_and_rooms_of_the_schematic_are_written_in_front_the_last_added_first() {
    let width = |name: &str, uid: &str| {
        width_rule(name, 1, "InNet('GND')", 15.0)
            .replace("W1PROBEX", uid)
            .replace("DOCUMENT=FALSE", "DOCUMENT=TRUE")
    };
    let room_ordinal = RuleType::RoomDefinition.info().unwrap().ordinal as u16;
    let (st, bytes, written, _) = edit("front", |b| {
        add_first(b, room_ordinal, &room("Sheet1", "ROOMAAAA"));
        add_first(b, 2, &width("Bus", "BUSAAAAA"));
        add_first(b, 2, &width("Twin", "TWINAAAA"));
        add_first(b, 2, &width("Twin_1", "TWINBBBB"));
    });
    assert_eq!((st.added, st.deleted), (4, 0));
    assert_eq!(header_count(&written), 9);
    assert_eq!(
        list(&written),
        [
            "Twin_1 1",
            "Twin 2",
            "Bus 3",
            "Sheet1 1",
            "Clearance 1",
            "Width_GND 4",
            "PolygonConnect 1",
            "Width 5",
            "Future 1"
        ]
    );
    // records no priority changed are the file's own bytes
    let (old, new) = (records(&bytes), records(&written));
    assert!(old[0] == new[4] && old[2] == new[6] && old[4] == new[8]);

    // the next change order on the saved board: a second room and one more rule, in front of the first ones
    let (board, _) = read_pcbdoc_bytes("t", &written).unwrap();
    let mut b = BoardBuilder::from_board(board);
    add_first(&mut b, room_ordinal, &room("Sheet2", "ROOMBBBB"));
    add_first(&mut b, 2, &width("Late", "LATEAAAA"));
    let out = std::env::temp_dir().join(format!("tr_rules_front_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&b.build(), &written, &out).unwrap();
    let again = list(&std::fs::read(&out).unwrap());
    std::fs::remove_file(&out).unwrap();
    assert_eq!(
        again[..6],
        ["Late 1", "Sheet2 1", "Twin_1 2", "Twin 3", "Bus 4", "Sheet1 2"]
    );
}

/// Two rooms Update PCB added, their priorities swapped before saving: the records of a kind stand in the order of
/// their priority, not of their making. The rule added between them keeps its place.
#[test]
fn new_records_of_one_kind_follow_their_priority() {
    let ordinal = RuleType::RoomDefinition.info().unwrap().ordinal as u16;
    let width = width_rule("Bus", 1, "InNet('GND')", 15.0)
        .replace("W1PROBEX", "BUSAAAAA")
        .replace("DOCUMENT=FALSE", "DOCUMENT=TRUE");
    for (swap, rooms) in [
        (false, ["Sheet2 1", "Sheet1 2"]),
        (true, ["Sheet1 1", "Sheet2 2"]),
    ] {
        let (st, _, written, _) = edit(if swap { "swap" } else { "asmade" }, |b| {
            let first = add_first(b, ordinal, &room("Sheet1", "ROOMAAAA"));
            add_first(b, 2, &width);
            let second = add_first(b, ordinal, &room("Sheet2", "ROOMBBBB"));
            if swap {
                b.set_rule_priorities(&[first, second]);
            }
        });
        assert_eq!((st.added, st.deleted), (3, 0));
        assert_eq!(
            list(&written)[..4],
            [rooms[0], "Bus 1", rooms[1], "Clearance 1"]
        );
    }
}

/// The same for rules appended behind the file's records (made in the rules editor).
#[test]
fn appended_rules_of_one_kind_follow_their_priority() {
    let (_, _, written, _) = edit("behind", |b| {
        let first = b.new_rule(&RuleType::Width).unwrap();
        let second = b.new_rule(&RuleType::Width).unwrap();
        assert!(b.set_rule_param(first, "NAME", "First"));
        assert!(b.set_rule_param(second, "NAME", "Second"));
        let rest: Vec<_> = b
            .board()
            .rules_of_type(&RuleType::Width)
            .iter()
            .map(|r| r.id)
            .filter(|x| ![first, second].contains(x))
            .collect();
        b.set_rule_priorities(&[&[second, first][..], &rest].concat());
    });
    assert_eq!(list(&written)[5..], ["Second 1", "First 2"]);
}

#[test]
fn deleted_rule_is_dropped_and_priorities_close_up() {
    let (st, _, written, back) = edit("del", |b| {
        let id = rule(b.board(), "Width_GND").id;
        assert!(b.remove_rule(id));
        let pc = rule(b.board(), "PolygonConnect").id;
        assert!(b.remove_rule(pc));
    });
    assert_eq!((st.added, st.deleted, st.patched), (0, 2, 1));
    assert_eq!(header_count(&written), 3);
    assert_eq!(records(&written).len(), 3);
    assert_eq!(
        back.rules_of_type(&RuleType::Width)
            .iter()
            .map(|r| (r.name.as_str(), r.priority))
            .collect::<Vec<_>>(),
        [("Width", 1)]
    );
    assert!(back.rules_of_type(&RuleType::PolygonConnect).is_empty());
    assert!(!back
        .rules()
        .iter()
        .any(|r| matches!(r.kind, RuleKind::PolygonConnectFull { .. })));
}

#[test]
fn priority_swap_round_trips() {
    let (st, bytes, written, back) = edit("prio", |b| {
        let order: Vec<_> = b
            .board()
            .rules_of_type(&RuleType::Width)
            .iter()
            .rev()
            .map(|r| r.id)
            .collect();
        b.set_rule_priorities(&order);
    });
    assert_eq!((st.patched, st.added, st.deleted), (2, 0, 0));
    assert_eq!(
        back.rules_of_type(&RuleType::Width)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Width", "Width_GND"]
    );
    // record order in the file is unchanged – only the PRIORITY values moved
    let names = |f: &[u8]| -> Vec<String> {
        records(f)
            .iter()
            .map(|(_, b)| {
                let t = String::from_utf8_lossy(b).into_owned();
                t.split('|')
                    .find_map(|kv| kv.strip_prefix("NAME="))
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(names(&bytes), names(&written));
}

#[test]
fn a_value_the_format_cannot_hold_is_refused() {
    let (dir, bytes) = sample("refuse");
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    for bad in ["a|b", "a\0b"] {
        let mut b = BoardBuilder::from_board(board.clone());
        let id = rule(b.board(), "Width").id;
        b.set_rule_param(id, "COMMENT", bad);
        let out = dir.join("refused.PcbDoc");
        let e = write_pcbdoc(&b.build(), &bytes, &out)
            .unwrap_err()
            .to_string();
        assert!(e.contains("COMMENT"), "{e}");
        assert!(!out.exists(), "nothing is written");
    }
}

/// Q-041 phase 6: a new SolderMaskExpansion rule that tents everything changes what the reader bakes into the
/// primitives (via tenting, the opening of "from rule" pads). After `refresh_rule_tenting` the edited board saves and
/// re-reads as it is; without it the writer refuses (the board would not be what the file says).
#[test]
fn mask_rule_edit_keeps_via_tenting_and_pad_openings_in_step_with_the_file() {
    let dir = std::env::temp_dir().join(format!("tr_rules_write_{}_tent", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert!(board
        .vias()
        .iter()
        .all(|v| !v.tented_top && !v.tented_bottom));
    assert!(board.rule_tented_pads().is_empty());
    let rule: Vec<(String, String)> = "SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME=SolderMaskExpansion|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=|DEFINEDBYLOGICALDOCUMENT=FALSE|EXPANSION=4mil|ISTENTINGTOP=TRUE"
        .split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    // without the refresh the board no longer is what the file would say: refused
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_rule_record(Some(13), rule.clone());
    let out = dir.join("out.PcbDoc");
    assert!(write_pcbdoc(&b.build(), &bytes, &out).is_err());
    // with it: saved, and the file re-reads as the edited board
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_rule_record(Some(13), rule);
    let changed = b.refresh_rule_tenting();
    let edited = b.build();
    let smd = edited.pads().iter().filter(|p| p.is_smd()).count();
    assert_eq!(changed, edited.vias().len() + edited.pads().len());
    assert!(smd > 0);
    write_pcbdoc(&edited, &bytes, &out).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &std::fs::read(&out).unwrap()).unwrap();
    assert!(back.vias().iter().all(|v| v.tented_top && v.tented_bottom));
    assert!(back
        .pads()
        .iter()
        .all(|p| p.solder_mask == tr_model::Expansion::None));
    assert_eq!(back.rule_tented_pads().len(), back.pads().len());
    assert_eq!(back.rules().iter().filter(|r| !r.is_derived()).count(), 8);
}

/// Q-250: a rule length that cannot be used reads as 0, is named once in the notes of the file, and stays as it is
/// stored when the board is saved.
#[test]
fn a_rule_length_that_cannot_be_used_is_named_and_kept() {
    let (_, sound) = sample("sound_lengths");
    assert!(read_pcbdoc_bytes("t", &sound).unwrap().1.notes.is_empty());
    let dir = std::env::temp_dir().join(format!("tr_rules_lengths_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("rules.PcbDoc");
    let damaged = width_rule("Width", 1, "All", 10.0).replace("=5mil", "=5e99mil");
    write_probe_p1_rules(&f, false, true, &[(0, clearance_rule(8.0)), (2, damaged)]).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    let (board, st) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert_eq!(
        st.notes,
        ["rule Width: not a usable length, read as 0: MINLIMIT \"5e99mil\""]
    );
    assert!(st.skipped.is_empty(), "{:?}", st.skipped);
    let RuleKind::Width { width } = &rule(&board, "Width").kind else {
        panic!("no width rule");
    };
    assert_eq!(
        (width.min, width.preferred, width.max),
        (0, mil(10.0), mil(100.0))
    );
    let out = dir.join("out.PcbDoc");
    write_pcbdoc(&board, &bytes, &out).unwrap();
    assert_eq!(records(&std::fs::read(&out).unwrap()), records(&bytes));
    let _ = std::fs::remove_dir_all(&dir);
}
