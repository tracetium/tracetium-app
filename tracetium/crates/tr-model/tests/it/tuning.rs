//! The length tuning pattern read from a union record: the measured key forms of one net and of a pair.
use tr_model::tuning::{TunedObject, TuningCopper, TuningCorners, TuningShape, TuningTarget};
use tr_model::{mil, BoardBuilder, Layer, Point, SmartUnion};

fn union(kind: u32, text: &str) -> SmartUnion {
    SmartUnion {
        index: 3,
        kind,
        name: "Interactive Length Tunings 1".into(),
        params: text
            .split('|')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// Two parallel tracks 20 mil apart with their first bend (radii w and w + pitch, as measured on a pair).
const PAIR: &str = "|SELECTION=FALSE|UNIONINDEX=3|TUNEDOBJECTDIFFPAIR=USB|OTHERNETNAME=USB_N|MODE=0|STYLE=2\
|TARGETLENGTHMODE=0|TARGETLENGTH=60000000|CLIPTOTARGETLENGTH=TRUE|AMPLITUDE=80mil|GAP=7.874mil\
|SX=1000mil|SY=4510mil|EX=2000mil|EY=4510mil\
|VX0=1000mil|VY0=4415mil|VX1=2000mil|VY1=4415mil|VX2=2000mil|VY2=4605mil|VX3=1000mil|VY3=4605mil\
|LINE0.X1=1000mil|LINE0.Y1=4520mil|LINE0.X2=2000mil|LINE0.Y2=4520mil|LINE0.WIDTH=10mil\
|LINEOTHER0.X1=1000mil|LINEOTHER0.Y1=4500mil|LINEOTHER0.X2=2000mil|LINEOTHER0.Y2=4500mil|LINEOTHER0.WIDTH=10mil\
|ACCLIST0.X1=1000mil|ACCLIST0.Y1=4520mil|ACCLIST0.X2=1050mil|ACCLIST0.Y2=4520mil|ACCLIST0.WIDTH=10mil\
|ACCLIST1.X=1050mil|ACCLIST1.Y=4530mil|ACCLIST1.R=10mil|ACCLIST1.A1= 2.70000000000000E+0002|ACCLIST1.A2=360\
|ACCLIST1.WIDTH=10mil|ACCLIST1.UNIONINDEX=3\
|ACCLISTOTHER0.X=1050mil|ACCLISTOTHER0.Y=4530mil|ACCLISTOTHER0.R=30mil|ACCLISTOTHER0.A1=270|ACCLISTOTHER0.A2=360\
|UNIONTYPE=8";

#[test]
fn a_pair_pattern_gives_both_nets_their_copper() {
    let p = union(8, PAIR).tuning().unwrap();
    assert_eq!(p.problems, Vec::<String>::new());
    assert_eq!(
        p.tuned,
        Some(TunedObject::Pair {
            pair: "USB".into(),
            other_net: Some("USB_N".into())
        })
    );
    assert_eq!(p.shape, Some(TuningShape::Accordion));
    assert_eq!(p.corners, Some(TuningCorners::Rounded));
    // a bare number is in 1/10000 mil
    assert_eq!(p.target, Some(TuningTarget::Manual(mil(6000.0))));
    assert_eq!(p.clip_to_target, Some(true));
    assert_eq!((p.amplitude, p.gap), (Some(mil(80.0)), Some(mil(7.874))));
    assert_eq!(p.axis, Some((at(1000.0, 4510.0), at(2000.0, 4510.0))));
    assert_eq!(p.outline.len(), 4);
    assert_eq!(p.outline[2], at(2000.0, 4605.0));
    let track = |y, x2| TuningCopper::Track {
        start: at(1000.0, y),
        end: at(x2, y),
        width: Some(mil(10.0)),
    };
    let arc = |r, width| TuningCopper::Arc {
        center: at(1050.0, 4530.0),
        radius: mil(r),
        start_angle: 270.0,
        end_angle: 360.0,
        width,
    };
    assert_eq!(p.replaced, [track(4520.0, 2000.0)]);
    assert_eq!(p.replaced_other, [track(4500.0, 2000.0)]);
    assert_eq!(
        p.copper,
        [track(4520.0, 1050.0), arc(10.0, Some(mil(10.0)))]
    );
    assert_eq!(p.copper_other, [arc(30.0, None)]);
    // nothing of the record is lost in the view
    let other: Vec<&str> = p.other.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(other, ["SELECTION", "ACCLIST1.UNIONINDEX"]);
}

#[test]
fn a_pattern_of_one_net_has_copper_keys_without_a_dot() {
    let text = "|UNIONINDEX=3|UNIONTYPE=4|TUNEDOBJECT=CLK|MODE=2|STYLE=0|TARGETLENGTHMODE=2|TARGETLENGTH=999990000\
|SAWTOOTHANGLE=45|LINE0.X1=1mil|LINE0.Y1=2mil|LINE0.X2=3mil|LINE0.Y2=2mil\
|ACCLIST10X1=9mil|ACCLIST10Y1=2mil|ACCLIST10X2=10mil|ACCLIST10Y2=2mil\
|ACCLIST2X1=1mil|ACCLIST2Y1=2mil|ACCLIST2X2=2mil|ACCLIST2Y2=2mil";
    let p = union(4, text).tuning().unwrap();
    assert_eq!(p.problems, Vec::<String>::new());
    assert_eq!(p.tuned, Some(TunedObject::Net("CLK".into())));
    assert_eq!(p.shape, Some(TuningShape::Sawtooth));
    assert_eq!(p.corners, Some(TuningCorners::MiteredLines));
    assert_eq!(p.target, Some(TuningTarget::FromRules));
    assert_eq!((p.replaced.len(), p.copper_other.len()), (1, 0));
    // by number, not by text
    let starts: Vec<Point> = p
        .copper
        .iter()
        .map(|c| match c {
            TuningCopper::Track { start, .. } => *start,
            TuningCopper::Arc { center, .. } => *center,
        })
        .collect();
    assert_eq!(starts, [at(1.0, 2.0), at(9.0, 2.0)]);
    assert_eq!(p.other, [("SAWTOOTHANGLE".to_string(), "45".to_string())]);
}

#[test]
fn what_cannot_be_read_is_named_and_the_rest_is_kept() {
    let base = "|TUNEDOBJECTDIFFPAIR=USB|GAP=5mil";
    for (add, why) in [
        ("|MODE=7", "unknown pattern mode \"7\""),
        ("|STYLE=1", "unknown corner style \"1\""),
        (
            "|TARGETLENGTHMODE=1",
            "unknown source of the target length \"1\"",
        ),
        (
            "|TARGETLENGTHMODE=0",
            "a typed target length without its value",
        ),
        (
            "|TARGETLENGTHMODE=0|TARGETLENGTH=long",
            "TARGETLENGTH \"long\" is not a length",
        ),
        (
            "|AMPLITUDE=1e300mil",
            "AMPLITUDE \"1e300mil\" is not a length",
        ),
        ("|AMPLITUDE=NaNmil", "AMPLITUDE \"NaNmil\" is not a length"),
        (
            "|CLIPTOTARGETLENGTH=5",
            "CLIPTOTARGETLENGTH \"5\" is not TRUE or FALSE",
        ),
        ("|VX0=1mil", "corner 0 of its box is incomplete"),
        ("|ACCLISTOTHER4.X1=1mil", "ACCLISTOTHER4 is incomplete"),
    ] {
        let p = union(8, &format!("{base}{add}")).tuning().unwrap();
        assert_eq!(p.problems, [why], "{add}");
        assert_eq!(p.gap, Some(mil(5.0)), "{add}");
    }
    // a number no list can have is an unknown key, not a loop or a panic
    let p = union(
        8,
        &format!("{base}|ACCLIST99999999999.X1=1mil|ACCLIST=x|VX=1mil"),
    );
    let p = p.tuning().unwrap();
    assert_eq!((p.problems.len(), p.other.len()), (0, 3));
    let p = union(4, "|MODE=0").tuning().unwrap();
    assert_eq!(p.problems, ["the net or pair it tunes is not named"]);
    assert!(union(9, "|X1=1mil").tuning().is_none());
}

/// A key that is there without a value is said, a key that is not there is not.
#[test]
fn a_key_without_a_value_is_named() {
    let keys = [
        "OTHERNETNAME",
        "MODE",
        "STYLE",
        "TARGETLENGTHMODE",
        "TARGETLENGTH",
        "CLIPTOTARGETLENGTH",
        "AMPLITUDE",
        "GAP",
        "GAPINCREMENT",
    ];
    for key in keys {
        for value in ["", "  "] {
            let text = format!("|TUNEDOBJECTDIFFPAIR=USB|{key}={value}");
            let p = union(8, &text).tuning().unwrap();
            assert_eq!(p.problems, [format!("{key} has no value")], "{text}");
        }
    }
    for (kind, key) in [(4, "TUNEDOBJECT"), (8, "TUNEDOBJECTDIFFPAIR")] {
        let p = union(kind, &format!("|{key}= ")).tuning().unwrap();
        assert_eq!(p.problems, [format!("{key} has no value")]);
        assert_eq!(p.tuned, None);
    }
    let text = "|TUNEDOBJECT=CLK|TARGETLENGTHMODE=0|TARGETLENGTH=";
    let p = union(4, text).tuning().unwrap();
    assert_eq!(p.problems, ["TARGETLENGTH has no value"]);
    let p = union(4, "|TUNEDOBJECT=CLK").tuning().unwrap();
    assert_eq!(p.problems, Vec::<String>::new());
}

#[test]
fn an_axis_with_some_of_its_four_numbers_is_named() {
    let keys = ["SX", "SY", "EX", "EY"];
    for present in 0..16 {
        let mut text = "|TUNEDOBJECT=CLK".to_string();
        for (k, key) in keys.iter().enumerate() {
            if present >> k & 1 == 1 {
                text += &format!("|{key}={}mil", k + 1);
            }
        }
        let p = union(4, &text).tuning().unwrap();
        let why: &[&str] = match present {
            0 | 15 => &[],
            _ => &["its axis is incomplete"],
        };
        assert_eq!(p.problems, why, "{text}");
        let axis = (present == 15).then(|| (at(1.0, 2.0), at(3.0, 4.0)));
        assert_eq!(p.axis, axis, "{text}");
    }
    // all four are there, one without a value
    let p = union(4, "|TUNEDOBJECT=CLK|SX=1mil|SY=2mil|EX=3mil|EY=");
    let p = p.tuning().unwrap();
    assert_eq!((p.problems, p.axis), (vec!["EY has no value".into()], None));
}

#[test]
fn an_unknown_key_of_a_list_makes_no_piece_of_copper() {
    let text = "|TUNEDOBJECT=CLK|ACCLIST99.FUTUREKEY=1|LINE0.FUTUREKEY=abc|ACCLISTOTHER4=";
    let p = union(4, text).tuning().unwrap();
    assert_eq!(p.problems, Vec::<String>::new());
    let other: Vec<&str> = p.other.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        other,
        ["ACCLIST99.FUTUREKEY", "LINE0.FUTUREKEY", "ACCLISTOTHER4"]
    );
}

#[test]
fn the_nets_of_a_pair_pattern_are_both_nets_positive_first() {
    let mut b = BoardBuilder::new(2, mil(62.0));
    let (n, p, x) = (b.net("USB_N"), b.net("USB_P"), b.net("CLK"));
    b.add_diff_pair("USB", p, n);
    let pattern = union(8, PAIR).tuning().unwrap();
    let board = b.build();
    // nothing drawn yet: by the names of the record
    assert_eq!(pattern.nets(&board), [p, n]);
    let mut b = BoardBuilder::from_board(board);
    // drawn: by the copper, whatever the nets are called now
    for (net, y) in [(n, 0.0), (p, 20.0), (x, 40.0)] {
        let (start, end) = (at(0.0, y), at(100.0, y));
        let t = b.add_track(Layer::Copper(0), start, end, mil(10.0), Some(net));
        if net != x {
            b.track_mut(t).unwrap().union_index = 3;
        }
    }
    let mut renamed = pattern.clone();
    renamed.tuned = Some(TunedObject::Pair {
        pair: "OLD".into(),
        other_net: Some("CLK".into()),
    });
    assert_eq!(renamed.nets(&b.build()), [p, n]);
}
