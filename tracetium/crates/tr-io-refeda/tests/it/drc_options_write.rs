//! Design Rule Checker options through the PcbDoc reader and writer (Q-041 phase 5): the one record of
//! `Design Rule Checker Options6` is kept as read, an unchanged board writes the stream byte for byte, a ticked /
//! unticked rule type or a changed report option is saved by moving only its own value, unknown list numbers and
//! keys stay. Synthetic sample board.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{Board, BoardBuilder, DrcFlag, DrcList, RuleType};

const DATA: &str = "/Design Rule Checker Options6/Data";
const HEADER: &str = "/Design Rule Checker Options6/Header";

fn sample(tag: &str) -> (PathBuf, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr_drcopt_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    (dir, bytes)
}

fn stream(file: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).ok()?.read_to_end(&mut d).unwrap();
    Some(d)
}

/// Every stream of the file by path.
fn streams(file: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect()
}

fn edit(
    dir: &Path,
    bytes: &[u8],
    f: impl FnOnce(&mut tr_model::DrcOptions),
) -> tr_io_refeda::Result<(tr_io_refeda::pcbwrite::PcbWriteStats, Vec<u8>, Board)> {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let mut o = board.drc_options().clone();
    f(&mut o);
    let mut b = BoardBuilder::from_board(board);
    b.set_drc_options(o);
    let out = dir.join("out.PcbDoc");
    let st = write_pcbdoc(&b.build(), bytes, &out)?;
    let written = std::fs::read(&out).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    Ok((st, written, back))
}

/// The contract on one file: unchanged → identical stream; a toggle of each list, a flag and the limit → only this
/// stream differs, the other values and the unknown numbers stay, the re-read board has the edit; toggling back gives
/// the original bytes.
fn round_trip(dir: &Path, bytes: &[u8]) {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let o = board.drc_options().clone();
    assert!(o.in_file());
    assert_eq!(o.raw[0].0, "RECORD");
    let (st, written, back) = edit(dir, bytes, |_| {}).unwrap();
    assert!(st.streams.is_empty(), "{:?}", st.streams);
    assert_eq!(stream(&written, DATA), stream(bytes, DATA));
    assert_eq!(back.drc_options(), &o);
    // toggles: Width in Batch, Board Outline Clearance in Online (whatever they are now), one flag, the limit
    let was_b = o.ticked(DrcList::Batch, &RuleType::Width).unwrap();
    let was_o = o
        .ticked(DrcList::Online, &RuleType::BoardOutlineClearance)
        .unwrap();
    let was_f = o.flag(DrcFlag::SubNetDetails);
    let limit = o.stop_after();
    let unknown = (o.unknown(DrcList::Batch), o.unknown(DrcList::Online));
    let (st, written, back) = edit(dir, bytes, |o| {
        assert!(o.set_ticked(DrcList::Batch, &RuleType::Width, !was_b));
        assert!(o.set_ticked(DrcList::Online, &RuleType::BoardOutlineClearance, !was_o));
        assert!(o.set_flag(DrcFlag::SubNetDetails, !was_f));
        assert!(o.set_stop_after(limit + 7));
    })
    .unwrap();
    assert_eq!(st.streams, ["Design Rule Checker Options6/Data"]);
    assert_eq!((st.added, st.deleted), (0, 0));
    let n = back.drc_options();
    assert_eq!(n.ticked(DrcList::Batch, &RuleType::Width), Some(!was_b));
    assert_eq!(
        n.ticked(DrcList::Online, &RuleType::BoardOutlineClearance),
        Some(!was_o)
    );
    assert_eq!(n.flag(DrcFlag::SubNetDetails), !was_f);
    assert_eq!(n.stop_after(), limit + 7);
    assert_eq!(
        (n.unknown(DrcList::Batch), n.unknown(DrcList::Online)),
        unknown
    );
    // same keys in the same order; only the four touched values differ
    assert_eq!(n.raw.len(), o.raw.len());
    let changed: Vec<&str> = n
        .raw
        .iter()
        .zip(&o.raw)
        .inspect(|(a, b)| assert_eq!(a.0, b.0))
        .filter(|(a, b)| a.1 != b.1)
        .map(|(a, _)| a.0.as_str())
        .collect();
    assert_eq!(
        changed,
        [
            "DOSUBNETDETAILS",
            "MAXVIOLATIONCOUNT",
            "RULESETTOCHECK",
            "ONLINERULESETTOCHECK"
        ]
    );
    // every other stream of the file is untouched (the section's Header too)
    let (a, b) = (streams(bytes), streams(&written));
    assert_eq!(a.len(), b.len());
    for ((na, da), (nb, db)) in a.iter().zip(&b) {
        assert_eq!(na, nb);
        if na != DATA {
            assert!(da == db, "stream {na} changed");
        }
    }
    // the lists stay ascending without repeats
    for l in [DrcList::Batch, DrcList::Online] {
        let v = n.ordinals(l);
        assert!(v.windows(2).all(|w| w[0] < w[1]), "{v:?}");
    }
    // editing back restores the original stream byte for byte
    let (_, again, _) = edit(dir, &written, |o| {
        o.set_ticked(DrcList::Batch, &RuleType::Width, was_b);
        o.set_ticked(DrcList::Online, &RuleType::BoardOutlineClearance, was_o);
        o.set_flag(DrcFlag::SubNetDetails, was_f);
        o.set_stop_after(limit);
    })
    .unwrap();
    assert_eq!(stream(&again, DATA), stream(bytes, DATA));
}

#[test]
fn sample_board_options_read_and_round_trip() {
    let (dir, bytes) = sample("rt");
    let (b, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let o = b.drc_options();
    assert!(o.flag(DrcFlag::CreateReportFile));
    assert_eq!(o.stop_after(), 500);
    assert_eq!(o.unknown(DrcList::Batch), [64, 67]);
    // every type this version checks is ticked for Batch in the sample
    for t in tr_model::RULE_TYPES
        .iter()
        .filter(|t| t.usage == tr_model::RuleUse::Checked)
    {
        assert_eq!(o.ticked(DrcList::Batch, &t.ty), Some(true), "{:?}", t.ty);
    }
    assert_eq!(
        o.ticked(DrcList::Online, &RuleType::UnRoutedNet),
        Some(false)
    );
    round_trip(&dir, &bytes);
}

/// Q-114: a board file without the options record (a board of Add New before Q-114, a probe file) gets the default
/// record from the reader, so the window works; nothing is written while the options are untouched, and the first
/// change adds the section (`Header` 1 + `Data`) – read back equal, every other stream as it was.
#[test]
fn a_board_without_the_record_gets_the_default_one_and_stores_a_change() {
    let dir = std::env::temp_dir().join(format!("tr_drcopt_{}_none", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("p1.PcbDoc");
    tr_io_refeda::sample::write_probe_p1(&f, false, true).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    assert!(stream(&bytes, DATA).is_none());
    let (b, st) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert!(st.drc_options_default);
    assert!(b.drc_options().in_file());
    let default = tr_io_refeda::sample::drc_options_record();
    assert_eq!(
        b.drc_options()
            .raw
            .iter()
            .map(|(k, v)| format!("|{k}={v}"))
            .collect::<String>(),
        default
    );
    assert_eq!(
        b.drc_options().ticked(DrcList::Batch, &RuleType::Width),
        Some(true)
    );
    // untouched: a plain copy, still no section
    let (st, written, back) = edit(&dir, &bytes, |_| {}).unwrap();
    assert!(st.streams.is_empty());
    assert!(stream(&written, DATA).is_none());
    assert_eq!(back.drc_options(), b.drc_options());
    // one tick changed: the section is added with the changed record
    let (st, written, back) = edit(&dir, &bytes, |o| {
        assert!(o.set_ticked(DrcList::Batch, &RuleType::UnRoutedNet, false));
    })
    .unwrap();
    assert_eq!(st.streams, ["Design Rule Checker Options6/Data"]);
    assert_eq!((st.added, st.deleted), (0, 0));
    assert_eq!(stream(&written, HEADER).unwrap(), 1u32.to_le_bytes());
    let mut want = default.replace(",15,16,18,", ",15,18,").into_bytes();
    want.push(0);
    let data = stream(&written, DATA).unwrap();
    assert_eq!(&data[..4], (want.len() as u32).to_le_bytes());
    assert_eq!(&data[4..], want);
    assert_eq!(
        back.drc_options()
            .ticked(DrcList::Batch, &RuleType::UnRoutedNet),
        Some(false)
    );
    let (_, st2) = read_pcbdoc_bytes("t", &written).unwrap();
    assert!(!st2.drc_options_default);
    let (a, w) = (streams(&bytes), streams(&written));
    assert_eq!(a.len() + 2, w.len());
    for (n, d) in &a {
        assert!(
            w.iter().any(|(wn, wd)| wn == n && wd == d),
            "stream {n} changed"
        );
    }
    // from now on it is an ordinary record: the full contract holds
    round_trip(&dir, &written);
    // a removed record is refused with a sentence, the file is not replaced
    let e = edit(&dir, &bytes, |o| o.raw.clear()).unwrap_err();
    assert!(e.to_string().contains("the record was removed"), "{e}");
}

#[test]
fn a_record_this_version_cannot_reproduce_is_never_rewritten() {
    let (dir, _) = sample("utf8");
    let f = dir.join("Demo.PcbDoc");
    // a %UTF8% twin key (the reference writes one beside a text with characters outside the code page): the reader
    // folds it into the plain key, so the record cannot be rebuilt byte for byte
    let rec = tr_io_refeda::sample::drc_options_record().replace(
        "|REPORTFILENAME=|",
        "|REPORTFILENAME=r?.html|%UTF8%REPORTFILENAME=rř.html|",
    );
    let mut body = rec.into_bytes();
    body.push(0);
    let mut data = (body.len() as u32).to_le_bytes().to_vec();
    data.extend(body);
    {
        let mut c = cfb::open_rw(&f).unwrap();
        c.create_stream(DATA).unwrap().write_all(&data).unwrap();
        c.flush().unwrap();
    }
    let bytes = std::fs::read(&f).unwrap();
    // unchanged: copied
    let (st, written, _) = edit(&dir, &bytes, |_| {}).unwrap();
    assert!(st.streams.is_empty());
    assert_eq!(stream(&written, DATA).unwrap(), data);
    // changed: refused with the reason
    let e = edit(&dir, &bytes, |o| {
        assert!(o.set_stop_after(1));
    })
    .unwrap_err();
    assert!(e.to_string().contains("cannot rewrite"), "{e}");
    let _ = stream(&bytes, HEADER).unwrap();
}
