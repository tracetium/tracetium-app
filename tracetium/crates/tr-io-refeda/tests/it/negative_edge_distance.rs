//! A board file with a negative Board Outline Clearance: the reader keeps the value and says it (Q-438).

use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, RuleKind};

#[test]
fn a_negative_edge_rule_of_a_file_is_kept_and_said_by_the_reader() {
    let dir = std::env::temp_dir().join(format!("tr_negative_edge_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let (board, sound) = read_pcbdoc_bytes("Demo", &bytes).unwrap();
    assert!(!sound.notes.iter().any(|n| n.contains("negative")));
    let mut b = BoardBuilder::from_board(board);
    let raw = [
        ("RULEKIND", "BoardOutlineClearance"),
        ("NETSCOPE", "DifferentNets"),
        ("LAYERKIND", "SameLayer"),
        ("SCOPE1EXPRESSION", "All"),
        ("SCOPE2EXPRESSION", "All"),
        ("NAME", "NegativeEdge"),
        ("ENABLED", "TRUE"),
        ("PRIORITY", "1"),
        ("GAP", "-10mil"),
    ];
    b.add_rule_record(None, raw.map(|(k, v)| (k.into(), v.into())).to_vec());
    write_pcbdoc(&b.build(), &bytes, &p).unwrap();
    let (back, stats) = read_pcbdoc_bytes("Demo", &std::fs::read(&p).unwrap()).unwrap();
    let kept = back.rules().iter().any(|r| {
        r.name == "NegativeEdge" && r.kind == RuleKind::BoardOutlineClearance { gap: mil(-10.0) }
    });
    assert!(kept, "the rule of the file is read as it is");
    let said = "rule NegativeEdge: the distance from the board edge -10mil is negative, pours and planes take it as 0";
    assert_eq!(
        stats.notes.iter().filter(|n| n.as_str() == said).count(),
        1,
        "{:?}",
        stats.notes
    );
}
