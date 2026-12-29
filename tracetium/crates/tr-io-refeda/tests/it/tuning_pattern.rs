//! Length tuning patterns of a board file (union types 4 and 8): read, reported where not understood, never changed.
use crate::smartunion::{file_with, save, stream, streams};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::tuning::{TunedObject, TuningTarget};
use tr_model::{mil, BoardBuilder, Point};

const PAIR: &str = "|SELECTION=FALSE|LAYER=TOP|UNIONINDEX=5|TUNEDOBJECTDIFFPAIR=USB|OTHERNETNAME=USB_N|MODE=0\
|STYLE=2|TARGETLENGTHMODE=0|TARGETLENGTH=60000000|AMPLITUDE=80mil|GAP=7.874mil|FUTUREKEY=as it was\
|LINE0.X1=100mil|LINE0.Y1=105mil|LINE0.X2=900mil|LINE0.Y2=105mil\
|LINEOTHER0.X1=100mil|LINEOTHER0.Y1=695mil|LINEOTHER0.X2=900mil|LINEOTHER0.Y2=695mil\
|ACCLIST0.X1=100mil|ACCLIST0.Y1=105mil|ACCLIST0.X2=900mil|ACCLIST0.Y2=105mil|ACCLIST0.WIDTH=10mil\
|ACCLISTOTHER0.X1=100mil|ACCLISTOTHER0.Y1=695mil|ACCLISTOTHER0.X2=900mil|ACCLISTOTHER0.Y2=695mil|UNIONTYPE=8";

#[test]
fn a_pair_pattern_is_read_from_a_board_file() {
    let (b, stats) = read_pcbdoc_bytes("su", &file_with(PAIR)).unwrap();
    let p = b.smart_unions().iter().find_map(|u| u.tuning()).unwrap();
    assert_eq!(p.union, 5);
    assert!(matches!(&p.tuned, Some(TunedObject::Pair { pair, .. }) if pair == "USB"));
    assert_eq!(p.target, Some(TuningTarget::Manual(mil(6000.0))));
    assert_eq!((p.copper.len(), p.copper_other.len()), (1, 1));
    assert!(p.other.contains(&("FUTUREKEY".into(), "as it was".into())));
    assert!(!stats.skipped.iter().any(|s| s.contains("tuning")));
}

/// The board is saved with a track added beside the pattern: the record and its members stay as they were.
#[test]
fn a_save_keeps_the_record_of_a_pattern_byte_for_byte() {
    for record in [
        PAIR.to_string(),
        PAIR.replace("|MODE=0", "|MODE=7"),
        PAIR.replace("UNIONTYPE=8", "UNIONTYPE=4"),
    ] {
        let file = file_with(&record);
        let (b, _) = read_pcbdoc_bytes("su", &file).unwrap();
        let mut e = BoardBuilder::from_board(b.clone());
        let t = b.tracks().iter().next().unwrap();
        let up = Point::new(0, mil(2000.0));
        e.add_track(t.layer, t.start + up, t.end + up, t.width, t.net);
        for edited in [b.clone(), e.build()] {
            let (back, w) = save(&edited, &file);
            for name in ["SmartUnions/Data", "SmartUnions/Header", "UnionNames/Data"] {
                assert_eq!(stream(&streams(&w), name), stream(&streams(&file), name));
            }
            assert_eq!(back.smart_unions(), b.smart_unions());
            let members =
                |b: &tr_model::Board| b.tracks().iter().filter(|t| t.union_index == 5).count();
            assert_eq!(members(&back), 4);
        }
    }
}

#[test]
fn an_unknown_mode_is_said_once_for_the_board() {
    let file = file_with(&PAIR.replace("|MODE=0|STYLE=2", "|MODE=7|STYLE=9"));
    let (_, stats) = read_pcbdoc_bytes("su", &file).unwrap();
    let said: Vec<&String> = stats
        .skipped
        .iter()
        .filter(|s| s.contains("tuning"))
        .collect();
    assert_eq!(
        said,
        ["length tuning pattern read in part (unknown pattern mode \"7\" and 1 more)"]
    );
}

#[test]
fn an_empty_value_and_an_incomplete_axis_are_said_for_the_board() {
    for (record, why) in [
        (PAIR.replace("|MODE=0", "|MODE="), "MODE has no value"),
        (
            PAIR.replace("|MODE=0", "|MODE=0|SX=1mil|SY=2mil|EX=3mil"),
            "its axis is incomplete",
        ),
    ] {
        let (_, stats) = read_pcbdoc_bytes("su", &file_with(&record)).unwrap();
        let line = format!("length tuning pattern read in part ({why})");
        assert!(stats.skipped.contains(&line), "{:?}", stats.skipped);
    }
}
