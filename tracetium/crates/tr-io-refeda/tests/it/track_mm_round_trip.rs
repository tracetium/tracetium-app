//! Q-281: tracks with millimetre coordinates are saved on the file's 1e-4 mil grid. The expected file integers are
//! worked out by hand (1e-4 mil = 2.54 nm), not with the conversion under test.
use std::io::Read;
use std::path::PathBuf;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::sample::write_sample_pcbdoc;
use tr_model::units::mm;
use tr_model::{
    Board, BoardBuilder, Coord, Layer, NetScope, Point, RuleKind, RuleType, Scope, TrackId,
};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The sample board: its directory, bytes and content.
fn sample(tag: &str) -> (Dir, Vec<u8>, Board) {
    let dir = Dir(std::env::temp_dir().join(format!("tr_track_mm_{}_{tag}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let f = dir.0.join("Board.PcbDoc");
    write_sample_pcbdoc(&f).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    let board = read(&bytes);
    (dir, bytes, board)
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("Board", bytes).unwrap().0
}

fn save(dir: &Dir, edited: &Board, template: &[u8]) -> Result<Vec<u8>, String> {
    let f = dir.0.join("out.PcbDoc");
    std::fs::write(&f, b"before").unwrap();
    match write_pcbdoc(edited, template, &f) {
        Ok(_) => Ok(std::fs::read(&f).unwrap()),
        Err(e) => {
            assert_eq!(
                std::fs::read(&f).unwrap(),
                b"before",
                "a refused save changed the file"
            );
            Err(e.to_string())
        }
    }
}

fn stream(file: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
    d
}

/// x1, y1, x2, y2, width of every `Tracks6` record, as the integers of the file.
fn file_tracks(file: &[u8]) -> Vec<[i32; 5]> {
    let d = stream(file, "/Tracks6/Data");
    let mut out = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let int = |at: usize| i32::from_le_bytes(d[at..at + 4].try_into().unwrap());
        let body = i + 5;
        out.push([13, 17, 21, 25, 29].map(|o| int(body + o)));
        i = body + usize::try_from(int(i + 1)).unwrap();
    }
    out
}

fn with_track(b: &Board, start: (Coord, Coord), end: (Coord, Coord), width: Coord) -> Board {
    let mut b = BoardBuilder::from_board(b.clone());
    let p = |(x, y)| Point::new(x, y);
    b.add_track(Layer::Copper(0), p(start), p(end), width, None);
    b.build()
}

#[test]
fn a_new_millimetre_track_is_saved_on_the_file_grid() {
    let (dir, template, board) = sample("new");
    let cases = [
        // 0.15 mm = 59055.118, 40.1 mm = 15787401.57, 0.33 mm = 129921.26 steps
        (
            ((mm(0.15), mm(40.1)), (mm(-0.15), mm(-40.1)), mm(0.33)),
            [59055, 15_787_402, -59055, -15_787_402, 129_921],
        ),
        // half a step (127 units) goes away from zero, less than half to the nearer step
        (
            ((127, -127), (126, -126), 254 * 1000 + 127),
            [1, -1, 0, 0, 1001],
        ),
        // on the grid already
        (((254, 508), (2540, 0), 25_400), [1, 2, 10, 0, 100]),
    ];
    for ((start, end, width), want) in cases {
        let edited = with_track(&board, start, end, width);
        let out = save(&dir, &edited, &template).unwrap();
        let (old, new) = (file_tracks(&template), file_tracks(&out));
        assert_eq!(new.len(), old.len() + 1);
        assert_eq!(new[..old.len()], old[..], "the tracks of the file stay");
        assert_eq!(new.last(), Some(&want));
        let back = read(&out);
        assert_eq!(back.nets().len(), board.nets().len());
        let got = back.tracks().iter().last().unwrap();
        for (got, value) in [
            (got.start.x, start.0),
            (got.start.y, start.1),
            (got.end.x, end.0),
            (got.end.y, end.1),
            (got.width, width),
        ] {
            assert!((got - value).abs() <= 127, "{got} for {value}");
        }
    }
}

#[test]
fn a_coordinate_outside_the_range_of_the_file_is_refused() {
    let (dir, template, board) = sample("range");
    let last = i64::from(i32::MAX) * 254;
    let far = with_track(&board, (0, 0), (last, 0), 25_400);
    let out = save(&dir, &far, &template).unwrap();
    assert_eq!(file_tracks(&out).last().unwrap()[2], i32::MAX);
    for x in [last + 127, i64::MAX, i64::MIN] {
        let too_far = with_track(&board, (0, 0), (x, 0), 25_400);
        let e = save(&dir, &too_far, &template).unwrap_err();
        assert!(e.contains("out of the file's range"), "{e}");
    }
}

/// The sample board with one free track from x1 to x2 (on the grid), saved and read again.
fn with_saved_track(
    dir: &Dir,
    template: &[u8],
    board: &Board,
    x1: Coord,
    x2: Coord,
) -> (Vec<u8>, Board, TrackId) {
    let bytes = save(dir, &with_track(board, (x1, 0), (x2, 0), 25_400), template).unwrap();
    let board = read(&bytes);
    let id = board.tracks().iter().last().unwrap().id;
    (bytes, board, id)
}

fn moved(board: &Board, id: TrackId, dx: Coord) -> Board {
    let mut b = BoardBuilder::from_board(board.clone());
    let t = b.track_mut(id).unwrap();
    t.start.x += dx;
    t.end.x += dx;
    b.build()
}

#[test]
fn a_track_moved_by_millimetres_is_saved_when_both_ends_move_alike() {
    let (dir, template, board) = sample("move");
    let (bytes, board, id) = with_saved_track(&dir, &template, &board, -2540, 2540);
    // 0.1 mm = 39370.08 steps
    let out = save(&dir, &moved(&board, id, mm(0.1)), &bytes).unwrap();
    assert_eq!(file_tracks(&out).last().unwrap()[..4], [39360, 0, 39380, 0]);
    // half a step: -9.5 goes to -10 and 10.5 to 11, so the track would grow
    let e = save(&dir, &moved(&board, id, 127), &bytes).unwrap_err();
    assert!(e.contains("track"), "{e}");
}

#[test]
fn a_component_off_the_grid_is_still_refused() {
    let (dir, template, board) = sample("comp");
    let c = board.components().iter().next().unwrap().id;
    let moved = |dx: Coord| {
        let mut b = BoardBuilder::from_board(board.clone());
        b.translate(c, Point::new(dx, 0));
        b.build()
    };
    save(&dir, &moved(2540), &template).unwrap();
    assert!(save(&dir, &moved(100), &template).is_err());
}

fn with_rule(board: &Board, change: impl Fn(&mut BoardBuilder)) -> Board {
    let mut b = BoardBuilder::from_board(board.clone());
    change(&mut b);
    b.build()
}

fn clearance(gap: Coord) -> RuleKind {
    RuleKind::Clearance { gap }
}

#[test]
fn a_clearance_rule_without_a_record_gets_the_measured_one() {
    let (dir, template, board) = sample("rule");
    // 0.15 mm = 5.9055 mil
    let edited = with_rule(&board, |b| {
        b.add_rule("Mm", 3, Scope::All, Scope::All, clearance(mm(0.15)));
    });
    let out = save(&dir, &edited, &template).unwrap();
    let (old, new) = (
        stream(&template, "/Rules6/Data"),
        stream(&out, "/Rules6/Data"),
    );
    assert_eq!(new[..old.len()], old[..], "the rules of the file stay");
    let back = read(&out);
    let r = back.rules().iter().find(|r| r.name == "Mm").unwrap();
    assert_eq!(r.kind, clearance(59055 * 254));
    assert_eq!((r.priority, r.enabled), (3, true));
    assert_eq!(r.net_scope, NetScope::DifferentNets);
    assert_eq!(r.unique_id.len(), 8);
    let want = format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=Clearance|NETSCOPE=DifferentNets|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME=Mm|ENABLED=TRUE|PRIORITY=3|COMMENT=|UNIQUEID={}|DEFINEDBYLOGICALDOCUMENT=FALSE|GAP=5.9055mil|GENERICCLEARANCE=5.9055mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES=\0",
        r.unique_id
    );
    assert_eq!(new[old.len() + 6..], *want.as_bytes());
    assert_eq!(new[old.len()..old.len() + 2], [0, 0]);
}

#[test]
fn a_board_outline_clearance_rule_without_a_record_gets_the_measured_one() {
    let (dir, template, board) = sample("edge");
    let edited = with_rule(&board, |b| {
        let kind = RuleKind::BoardOutlineClearance { gap: mm(0.5) };
        b.add_rule("Edge", 1, Scope::All, Scope::All, kind);
    });
    let out = save(&dir, &edited, &template).unwrap();
    let old = stream(&template, "/Rules6/Data");
    let new = stream(&out, "/Rules6/Data");
    assert_eq!(new[..old.len()], old[..], "the rules of the file stay");
    assert_eq!(new[old.len()..old.len() + 2], [63, 0], "the rule type");
    let back = read(&out);
    let r = back.rules().iter().find(|r| r.name == "Edge").unwrap();
    // 0.5 mm = 19.6850 mil
    let gap = 196_850 * 254;
    assert_eq!(r.kind, RuleKind::BoardOutlineClearance { gap });
    assert_eq!((r.priority, r.enabled, r.unique_id.len()), (1, true, 8));
    let text = String::from_utf8_lossy(&new[old.len()..]);
    assert!(text.contains("|RULEKIND=BoardOutlineClearance|NETSCOPE=DifferentNets|"));
    assert!(text.contains("|GAP=19.685mil|GENERICCLEARANCE=19.685mil|"));
    let again = save(&dir, &edited, &out).unwrap();
    assert!(stream(&again, "/Rules6/Data") == new, "the same rule again");
}

#[test]
fn a_rule_that_cannot_get_a_record_is_not_lost_silently() {
    let (dir, template, board) = sample("refuse");
    let width = tr_model::Range3 {
        min: mm(0.1),
        preferred: mm(0.2),
        max: mm(0.3),
    };
    let refused = |s1: Scope, kind: RuleKind| {
        let edited = with_rule(&board, |b| {
            b.add_rule("NoRecord", 1, s1.clone(), Scope::All, kind.clone());
        });
        let e = save(&dir, &edited, &template).unwrap_err();
        assert!(
            e.contains("NoRecord") && e.contains("no file record"),
            "{e}"
        );
    };
    refused(Scope::All, RuleKind::Width { width });
    refused(Scope::Net("GND".into()), clearance(mm(0.2)));
    refused(Scope::All, clearance(-1000));
    refused(Scope::All, clearance(i64::MAX));
}

#[test]
fn saving_the_same_board_again_changes_nothing() {
    let (dir, template, board) = sample("again");
    let edited = with_track(&board, (mm(0.15), 0), (mm(1.33), 0), mm(0.33));
    let edited = with_rule(&edited, |b| {
        b.add_rule("Mm", 3, Scope::All, Scope::All, clearance(mm(0.15)));
    });
    let copy = edited.clone();
    let first = save(&dir, &edited, &template).unwrap();
    let again = save(&dir, &edited, &template).unwrap();
    assert_eq!(edited, copy, "the board of the caller stays");
    // the board as read back from the first save, with its tracks at their old values in memory
    let reread = read(&first);
    let id = reread.tracks().iter().last().unwrap().id;
    let mut b = BoardBuilder::from_board(reread);
    let t = b.track_mut(id).unwrap();
    (t.start.x, t.end.x, t.width) = (mm(0.15), mm(1.33), mm(0.33));
    let second = save(&dir, &b.build(), &first).unwrap();
    // (a new rule gets a random unique id, so the rule streams of `first` and `again` differ there)
    assert!(stream(&first, "/Tracks6/Data") == stream(&again, "/Tracks6/Data"));
    for name in ["/Tracks6/Data", "/Rules6/Data"] {
        assert!(stream(&first, name) == stream(&second, name), "{name}");
    }
    let rules = |b: &Board| b.rules_of_type(&RuleType::Clearance).len();
    assert_eq!(rules(&read(&second)), rules(&board) + 1);
}

#[test]
fn a_clearance_rule_keeps_its_unique_id_over_two_saves() {
    let (dir, template, board) = sample("uid");
    let edited = with_rule(&board, |b| {
        b.add_rule("Mm", 3, Scope::All, Scope::All, clearance(mm(0.15)));
    });
    let first = save(&dir, &edited, &template).unwrap();
    let second = save(&dir, &edited, &first).unwrap();
    assert!(stream(&first, "/Rules6/Data") == stream(&second, "/Rules6/Data"));
}
