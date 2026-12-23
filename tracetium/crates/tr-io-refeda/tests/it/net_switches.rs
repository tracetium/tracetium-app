//! QUEUE Q-093: the connection-line switches of a net are saved with the board – `Nets6` `VISIBLE` (Hide
//! Connections) and `COLOR` (the colour of the lines) are read, changed in one record and read back; a net added
//! in the editor carries its switch; a save without such a change patches no record.
use tr_model::BoardBuilder;

fn sample(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr_net_switches_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    path
}

fn save(path: &std::path::Path, b: &tr_model::Board) -> tr_io_refeda::pcbwrite::PcbWriteStats {
    let template = std::fs::read(path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(b, &template, path).unwrap()
}

#[test]
fn hidden_connection_lines_and_the_line_colour_are_written_and_read_back() {
    let path = sample("hide");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the sample's net records carry neither key: every net shows its lines in the system colour
    assert!(board
        .nets()
        .iter()
        .all(|n| !n.hide_connections && n.color.is_none()));
    let mut b = BoardBuilder::from_board(board.clone());
    let gnd = b.board().net_by_name("GND").unwrap().id;
    let dp = b.board().net_by_name("DP_P").unwrap().id;
    b.net_mut(gnd).unwrap().hide_connections = true;
    b.net_mut(dp).unwrap().color = Some(0x0000ff);
    let stats = save(&path, &b.build());
    assert_eq!(stats.added + stats.deleted, 0, "{stats:?}");
    assert!(stats.streams.iter().any(|s| s == "Nets6/Data"), "{stats:?}");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let g = back.net_by_name("GND").unwrap();
    assert!(g.hide_connections);
    assert_eq!(back.net_by_name("DP_P").unwrap().color, Some(0x0000ff));
    assert!(!back.net_by_name("SIG").unwrap().hide_connections);
    // shown again: VISIBLE=TRUE, the other nets untouched
    let mut b = BoardBuilder::from_board(back.clone());
    b.net_mut(g.id).unwrap().hide_connections = false;
    save(&path, &b.build());
    let (back2, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(back2.nets().iter().all(|n| !n.hide_connections));
    assert_eq!(back2.net_by_name("DP_P").unwrap().color, Some(0x0000ff));
    // same copper as the start (the switches are no geometry)
    assert_eq!(back2.tracks().len(), board.tracks().len());
    assert_eq!(back2.pads().len(), board.pads().len());
}

#[test]
fn a_net_added_in_the_editor_keeps_its_hidden_switch() {
    let path = sample("new");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let n = b.net("NEW_NET");
    b.net_mut(n).unwrap().hide_connections = true;
    save(&path, &b.build());
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(back.net_by_name("NEW_NET").unwrap().hide_connections);
    assert!(!back.net_by_name("GND").unwrap().hide_connections);
}

#[test]
fn a_board_without_switch_changes_patches_no_record() {
    let path = sample("same");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let st = save(&path, &board);
    assert_eq!((st.patched, st.added, st.deleted), (0, 0, 0), "{st:?}");
    assert!(!st.streams.iter().any(|s| s == "Nets6/Data"), "{st:?}");
}

/// QUEUE Q-102: Edit Net › Remove Loops off is `LOOPREMOVAL=FALSE` in the net's record – written, read back, switched
/// on again (`TRUE`); a new net carries it too.
#[test]
fn the_remove_loops_switch_is_written_and_read_back() {
    let path = sample("loops");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(board.nets().iter().all(|n| !n.keep_loops));
    let mut b = BoardBuilder::from_board(board.clone());
    let sig = b.board().net_by_name("SIG").unwrap().id;
    b.net_mut(sig).unwrap().keep_loops = true;
    let n = b.net("LOOPY");
    b.net_mut(n).unwrap().keep_loops = true;
    let stats = save(&path, &b.build());
    assert!(stats.streams.iter().any(|s| s == "Nets6/Data"), "{stats:?}");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(back.net_by_name("SIG").unwrap().keep_loops);
    assert!(back.net_by_name("LOOPY").unwrap().keep_loops);
    assert!(!back.net_by_name("GND").unwrap().keep_loops);
    let mut b = BoardBuilder::from_board(back.clone());
    let s = back.net_by_name("SIG").unwrap().id;
    b.net_mut(s).unwrap().keep_loops = false;
    save(&path, &b.build());
    let (back2, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert!(!back2.net_by_name("SIG").unwrap().keep_loops);
    assert!(back2.net_by_name("LOOPY").unwrap().keep_loops);
    assert_eq!(back2.tracks().len(), board.tracks().len());
}

/// R-Q-123 (review S1-1): a net colour saved once and then set back to Default (`None`) is saved too – the record
/// loses its COLOR key and the file reads back without a net colour; the other nets keep theirs.
#[test]
fn a_saved_net_colour_set_back_to_default_is_written() {
    let path = sample("colour_default");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let gnd = b.board().net_by_name("GND").unwrap().id;
    let dp = b.board().net_by_name("DP_P").unwrap().id;
    b.net_mut(gnd).unwrap().color = Some(0x123456);
    b.net_mut(dp).unwrap().color = Some(0x0000ff);
    save(&path, &b.build());
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(back.net_by_name("GND").unwrap().color, Some(0x123456));
    // Edit Net › Connection Color › Default on GND, saved
    let mut b = BoardBuilder::from_board(back);
    b.net_mut(gnd).unwrap().color = None;
    let stats = save(&path, &b.build());
    assert!(stats.streams.iter().any(|s| s == "Nets6/Data"), "{stats:?}");
    let (back2, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        back2.net_by_name("GND").unwrap().color,
        None,
        "Default saved"
    );
    assert_eq!(back2.net_by_name("DP_P").unwrap().color, Some(0x0000ff));
    // a second save without a change keeps it so (nothing restores the old colour)
    save(&path, &back2);
    let (back3, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(back3.net_by_name("GND").unwrap().color, None);
}
