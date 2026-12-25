//! IPC-D-356A against a file RefEDA 26.10 wrote for a board made for this measurement (three copper layers, places in
//! absolute mil). `RECORDS` holds every pad and via record of its file in 0.0001 inch as it was written; `METRIC` holds
//! records of the same board in 0.001 mm.
//!
//! What differs on purpose: a record names a long net by its alias `NNAME<k>` (RefEDA writes the bare number, which a
//! reader that looks the alias up does not find), a via has the mid-net `M`, an undrilled land has no plating letter, a
//! hole without plating is a record 367 and the mask column is filled.

use std::collections::BTreeMap;

use tr_model::units::UNITS_PER_MIL;
use tr_model::{
    mm, Board, Coord, Hole, HoleKind, Layer, NetId, PadShape, PadShapeKind, Point, Side,
};

const RECORDS: &str = "\
327N/C              U5    -2         PA01X 017078Y 026200X0500          S0
099N/C               P                T01X 017078Y 026200
327N/C              U5    -1         PA01X 015346Y 025200X0500          S0
099N/C               P                T01X 015346Y 025200
327N/C              LONGNA-2         PA01X 038345Y 016513X0600Y0500R012 S0
099N/C               P                T01X 038345Y 016513
327N/C              LONGNA-1         PA01X 036391Y 016086X0600Y0500R012 S0
099N/C               P                T01X 036391Y 016086
327N/C              U3    -2         PA01X 031400Y 016000X0600Y0500R000 S0
099N/C               P                T01X 031400Y 016000
327N/C              U3    -1         PA01X 029400Y 016000X0600Y0500R000 S0
099N/C               P                T01X 029400Y 016000
327N/C              U2    -2         PA01X 022000Y 018400X0600Y0500R090 S0
099N/C               P                T01X 022000Y 018400
327N/C              U2    -1         PA01X 022000Y 016400X0600Y0500R090 S0
099N/C               P                T01X 022000Y 016400
327N/C              U1    -2         PA01X 017400Y 016000X0600Y0500R000 S0
099N/C               P                T01X 017400Y 016000
327N/C              U1    -1         PA01X 015400Y 016000X0600Y0500R000 S0
099N/C               P                T01X 015400Y 016000
327N/C              U7    -2         PA03X 032697Y 026697X0600Y0500R045 S0
099N/C               P                T03X 032697Y 026697
327N/C              U7    -1         PA03X 031283Y 025283X0600Y0500R045 S0
099N/C               P                T03X 031283Y 025283
327N/C              U8    -2         PA03X 035600Y 025000X0600Y0500R180 S0
099N/C               P                T03X 035600Y 025000
327N/C              U8    -1         PA03X 037600Y 025000X0800Y0500R180 S0
099N/C               P                T03X 037600Y 025000
327N/C              U6    -2         PA03X 026078Y 026200X0600Y0500R030 S0
099N/C               P                T03X 026078Y 026200
327N/C              U6    -1         PA03X 024346Y 025200X0600Y0500R030 S0
099N/C               P                T03X 024346Y 025200
317N/C                    -F5   D0200UA00X 030000Y 034000X0000          S0
099N/C               P                T00X 030000Y 034000
317N/C                    -F4   D0200PA00X 027000Y 034000X0000          S0
099N/C               P                T00X 027000Y 034000
317N/C              U8    -3    D0300PA00X 035600Y 026500X0000          S0
099N/C               P                T00X 035600Y 026500
317N/C              U7    -3    D0300PA00X 033758Y 025636X0000          S0
099N/C               P                T00X 033758Y 025636
317N/C              U6    -A123 D0300PA00X 026828Y 024901X0000          S0
099N/C               P                T00X 026828Y 024901
317N/C              U5    -3    D0300UA00X 016328Y 027499X0000          S0
099N/C               P                T00X 016328Y 027499
317N/C              LONGNA-3    D0300PA00X 038024Y 017978X0000          S0
099N/C               P                T00X 038024Y 017978
317N/C              U3    -3    D0300PA00X 031400Y 017500X0000          S0
099N/C               P                T00X 031400Y 017500
317N/C              U2    -3    D0300PA00X 020500Y 018400X0000          S0
099N/C               P                T00X 020500Y 018400
317N/C              U1    -3    D0300PA00X 017400Y 017500X0000          S0
099N/C               P                T00X 017400Y 017500
327GND                    -F2        PA01X 021000Y 034000X0400          S0
099GND               P                T01X 021000Y 034000
327GND                    -F3        PA03X 024000Y 034000X0400          S0
099GND               P                T03X 024000Y 034000
317GND              VIA   -     D0120PA00X 015000Y 034000X0000          S0
099GND               P                T00X 015000Y 034000
3271                      -H01       PA01X 015000Y 031500X0400Y0400R000 S0
0991                 P                T01X 015000Y 031500
3271                      -H00       PA01X 015000Y 030000X0400Y0400R000 S0
0991                 P                T01X 015000Y 030000
3272                      -H21       PA01X 016200Y 031500X0400Y0400R000 S0
0992                 P                T01X 016200Y 031500
3272                      -H20       PA01X 016200Y 030000X0400Y0400R000 S0
0992                 P                T01X 016200Y 030000
3272                      -G1        PA01X 035500Y 034000X0400Y0400R000 S0
0992                 P                T01X 035500Y 034000
327NAME_OF_14_CHR         -H31       PA01X 016800Y 031500X0400Y0400R000 S0
099NAME_OF_14_CHR    P                T01X 016800Y 031500
327NAME_OF_14_CHR         -H30       PA01X 016800Y 030000X0400Y0400R000 S0
099NAME_OF_14_CHR    P                T01X 016800Y 030000
327NAME_OF_14_CHR         -G0        PA01X 035000Y 034000X0400Y0400R000 S0
099NAME_OF_14_CHR    P                T01X 035000Y 034000
327SIG                    -H61       PA01X 018600Y 031500X0400Y0400R000 S0
099SIG               P                T01X 018600Y 031500
327SIG                    -H60       PA01X 018600Y 030000X0400Y0400R000 S0
099SIG               P                T01X 018600Y 030000
3273                      -H51       PA01X 018000Y 031500X0400Y0400R000 S0
0993                 P                T01X 018000Y 031500
3273                      -H50       PA01X 018000Y 030000X0400Y0400R000 S0
0993                 P                T01X 018000Y 030000
3073                VIA   -     D0120PA01X 018000Y 034000               S0L01L02
027                 VIA   -           A01X 018000Y 034000X0240          
0993                 P                T01X 018000Y 034000
3274                      -H11       PA01X 015600Y 031500X0400Y0400R000 S0
0994                 P                T01X 015600Y 031500
3274                      -H10       PA01X 015600Y 030000X0400Y0400R000 S0
0994                 P                T01X 015600Y 030000
3274                      -G2        PA01X 036400Y 034000X0400Y0400R000 S0
0994                 P                T01X 036400Y 034000";

const METRIC: &str = "\
327N/C              U5    -2         PA01X 043379Y 066548X1270          S0
327N/C              LONGNA-2         PA01X 097395Y 041943X1524Y1270R012 S0
317N/C                    -F5   D0508UA00X 076200Y 086360X0000          S0
317N/C              U7    -3    D0762PA00X 085745Y 065116X0000          S0
327GND                    -F2        PA01X 053340Y 086360X1016          S0
317GND              VIA   -     D0305PA00X 038100Y 086360X0000          S0
3272                      -G1        PA01X 090170Y 086360X1016Y1016R000 S0
0992                 P                T01X 090170Y 086360
3273                      -H51       PA01X 045720Y 080010X1016Y1016R000 S0
0993                 P                T01X 045720Y 080010
3073                VIA   -     D0305PA01X 045720Y 086360               S0L01L02
027                 VIA   -           A01X 045720Y 086360X0610          
0993                 P                T01X 045720Y 086360";

fn mil(v: f64) -> Coord {
    (v * UNITS_PER_MIL as f64).round() as Coord
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn land(kind: PadShapeKind, x: f64, y: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mil(x),
        size_y: mil(y),
        offset: Point::ORIGIN,
    }
}

/// The board of the measurement. Every pad and via is a test point from each side it lies on.
pub(crate) fn board() -> Board {
    use PadShapeKind::{Octagon, Rect, Round};
    let mut b = Board::builder(3, mm(1.6));
    let names = [
        "GND",
        "low a,b",
        "NAME_15_CHARS_X",
        "NAME_OF_14_CHR",
        "SIG",
        "VERY_LONG_NET_NAME_123456",
        "VERY_LONG_NET_NAME_ABC",
    ];
    let nets: BTreeMap<&str, NetId> = names.into_iter().map(|n| (n, b.net(n))).collect();
    // part, pad, x, y, shape, width, height, layer, rotation, net
    let lands = [
        ("U5", "2", 1707.8461, 2620.0, Round, 60.0, 50.0, 0, 30.0, ""),
        (
            "U5", "1", 1534.6410, 2520.0, Octagon, 60.0, 50.0, 0, 30.0, "",
        ),
        (
            "LONGNAME123",
            "2",
            3834.4507,
            1651.3114,
            Rect,
            60.0,
            50.0,
            0,
            12.345,
            "",
        ),
        (
            "LONGNAME123",
            "1",
            3639.0751,
            1608.5519,
            Rect,
            60.0,
            50.0,
            0,
            12.345,
            "",
        ),
        ("U3", "2", 3140.0, 1600.0, Rect, 60.0, 50.0, 0, 0.0, ""),
        ("U3", "1", 2940.0, 1600.0, Rect, 60.0, 50.0, 0, 0.0, ""),
        ("U2", "2", 2200.0, 1840.0, Rect, 60.0, 50.0, 0, 90.0, ""),
        ("U2", "1", 2200.0, 1640.0, Rect, 60.0, 50.0, 0, 90.0, ""),
        ("U1", "2", 1740.0, 1600.0, Rect, 60.0, 50.0, 0, 0.0, ""),
        ("U1", "1", 1540.0, 1600.0, Rect, 60.0, 50.0, 0, 0.0, ""),
        (
            "U7", "2", 3269.7056, 2669.7056, Rect, 60.0, 50.0, 2, 45.0, "",
        ),
        (
            "U7", "1", 3128.2843, 2528.2843, Rect, 60.0, 50.0, 2, 45.0, "",
        ),
        ("U8", "2", 3560.0, 2500.0, Rect, 60.0, 50.0, 2, 180.0, ""),
        ("U8", "1", 3760.0, 2500.0, Rect, 80.0, 50.0, 2, 180.0, ""),
        ("U6", "2", 2607.8461, 2620.0, Rect, 60.0, 50.0, 2, 30.0, ""),
        ("U6", "1", 2434.6410, 2520.0, Rect, 60.0, 50.0, 2, 30.0, ""),
        ("", "F2", 2100.0, 3400.0, Round, 80.0, 40.0, 0, 0.0, "GND"),
        ("", "F3", 2400.0, 3400.0, Round, 80.0, 40.0, 2, 0.0, "GND"),
        (
            "", "H01", 1500.0, 3150.0, Rect, 40.0, 40.0, 0, 0.0, "low a,b",
        ),
        (
            "", "H00", 1500.0, 3000.0, Rect, 40.0, 40.0, 0, 0.0, "low a,b",
        ),
        (
            "",
            "H21",
            1620.0,
            3150.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_15_CHARS_X",
        ),
        (
            "",
            "H20",
            1620.0,
            3000.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_15_CHARS_X",
        ),
        (
            "",
            "G1",
            3550.0,
            3400.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_15_CHARS_X",
        ),
        (
            "",
            "H31",
            1680.0,
            3150.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_OF_14_CHR",
        ),
        (
            "",
            "H30",
            1680.0,
            3000.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_OF_14_CHR",
        ),
        (
            "",
            "G0",
            3500.0,
            3400.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "NAME_OF_14_CHR",
        ),
        ("", "H61", 1860.0, 3150.0, Rect, 40.0, 40.0, 0, 0.0, "SIG"),
        ("", "H60", 1860.0, 3000.0, Rect, 40.0, 40.0, 0, 0.0, "SIG"),
        (
            "",
            "H51",
            1800.0,
            3150.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "VERY_LONG_NET_NAME_123456",
        ),
        (
            "",
            "H50",
            1800.0,
            3000.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "VERY_LONG_NET_NAME_123456",
        ),
        (
            "",
            "H11",
            1560.0,
            3150.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "VERY_LONG_NET_NAME_ABC",
        ),
        (
            "",
            "H10",
            1560.0,
            3000.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "VERY_LONG_NET_NAME_ABC",
        ),
        (
            "",
            "G2",
            3640.0,
            3400.0,
            Rect,
            40.0,
            40.0,
            0,
            0.0,
            "VERY_LONG_NET_NAME_ABC",
        ),
    ];
    let mut parts = BTreeMap::new();
    for (part, pad, x, y, kind, w, h, layer, turn, net) in lands {
        let owner = (!part.is_empty()).then(|| {
            *parts
                .entry(part)
                .or_insert_with(|| b.add_component(part, "FP", at(x, y), 0.0, Side::Top))
        });
        let shape = land(kind, w, h);
        let net = nets.get(net).copied();
        let id = b.add_smd_pad(owner, pad, at(x, y), Layer::Copper(layer), shape, net);
        let pad = b.pad_mut(id).unwrap();
        pad.rotation = turn;
        (pad.flags.test.top, pad.flags.test.bottom) = (layer == 0, layer == 2);
    }
    // part, pad, x, y, width, height, hole, plated, rotation; all round
    let drilled = [
        ("", "F5", 3000.0, 3400.0, 80.0, 40.0, 20.0, false, 0.0),
        ("", "F4", 2700.0, 3400.0, 80.0, 40.0, 20.0, true, 30.0),
        ("U8", "3", 3560.0, 2650.0, 60.0, 50.0, 30.0, true, 180.0),
        (
            "U7", "3", 3375.7716, 2563.6396, 60.0, 50.0, 30.0, true, 45.0,
        ),
        (
            "U6", "A12345", 2682.8461, 2490.0962, 60.0, 50.0, 30.0, true, 30.0,
        ),
        (
            "U5", "3", 1632.8461, 2749.9038, 60.0, 50.0, 30.0, false, 30.0,
        ),
        (
            "LONGNAME123",
            "3",
            3802.3811,
            1797.8431,
            60.0,
            50.0,
            30.0,
            true,
            12.345,
        ),
        ("U3", "3", 3140.0, 1750.0, 60.0, 50.0, 30.0, true, 0.0),
        ("U2", "3", 2050.0, 1840.0, 90.0, 50.0, 30.0, true, 90.0),
        ("U1", "3", 1740.0, 1750.0, 60.0, 50.0, 30.0, true, 0.0),
    ];
    for (part, pad, x, y, w, h, hole, plated, turn) in drilled {
        let mut hole = Hole::round(mil(hole), plated);
        if (part, pad) == ("U2", "3") {
            hole.kind = HoleKind::Slot {
                length: mil(50.0),
                rotation: 0.0,
            };
        }
        let owner = parts.get(part).copied();
        let id = b.add_th_pad(owner, pad, at(x, y), land(Round, w, h), hole, None);
        let pad = b.pad_mut(id).unwrap();
        pad.rotation = turn;
        (pad.flags.test.top, pad.flags.test.bottom) = (true, true);
    }
    let (gnd, long) = (nets["GND"], nets["VERY_LONG_NET_NAME_123456"]);
    let through = b.add_via(at(1500.0, 3400.0), mil(24.0), mil(12.0), Some(gnd));
    let blind = b.add_via_span(at(1800.0, 3400.0), mil(24.0), mil(12.0), 0, 1, Some(long));
    for (via, bottom) in [(through, true), (blind, false)] {
        let test = &mut b.via_mut(via).unwrap().flags.test;
        (test.top, test.bottom) = (true, bottom);
    }
    b.build()
}

/// Pad and via records of a file, a line 027 behind its record.
fn records(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        match l.get(..3) {
            Some("307" | "317" | "327" | "367") => out.push(format!("{l:<80}")),
            Some("027") => out.last_mut().unwrap().push_str(l.trim_end()),
            _ => {}
        }
    }
    out
}

/// A record without what differs on purpose (see the head of this file).
fn common(l: &str) -> String {
    let mut c: Vec<char> = l.chars().collect();
    if l.starts_with("367") {
        c[1] = '1';
    }
    if let Some(k) = l[3..17].trim_end().strip_prefix("NNAME") {
        c.splice(3..17, format!("{k:<14}").chars());
    }
    c[31] = ' ';
    if c[32] == ' ' {
        c[37] = ' ';
    }
    c[73] = '0';
    // a plus is told by a blank
    let text: String = c.into_iter().collect();
    text.replace('+', " ")
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn written() -> String {
    let r = tr_out::netlist::ipc356(&board());
    assert_eq!(r.records, 45);
    String::from_utf8(r.bytes).unwrap()
}

#[test]
fn metric_records_equal_the_reference_file_to_the_character() {
    let own: Vec<String> = records(&written()).iter().map(|l| common(l)).collect();
    let reference = records(METRIC);
    assert_eq!(reference.len(), 9);
    for l in reference {
        let l = common(&l);
        assert!(own.contains(&l), "{l}\nnot in\n{}", own.join("\n"));
    }
}

#[test]
fn every_record_of_the_board_agrees_with_the_reference_file() {
    // the reference counts in 0.0001 inch: lengths differ by the rounding of both
    let split = |l: &str, unit: f64| {
        let l = common(l);
        let mut lengths = Vec::new();
        for range in [33..37, 42..49, 50..57, 58..62, 63..67, 138..142] {
            let digits = l.get(range).unwrap_or("").replace(' ', "");
            lengths.push(digits.parse::<f64>().ok().map(|v| v * unit));
        }
        // the columns that hold no length
        let rest = [0..33, 37..42, 49..50, 57..58, 62..63, 67..80, 80..118];
        let rest = rest.map(|r| l.get(r).unwrap_or("").to_string());
        (rest.concat(), lengths)
    };
    let own = sorted(records(&written()));
    let mut own: Vec<_> = own.iter().map(|l| split(l, 1.0)).collect();
    let reference = records(RECORDS);
    assert_eq!((own.len(), reference.len()), (45, 45));
    for l in &reference {
        let (text, lengths) = split(l, 2.54);
        let same = |o: &(String, Vec<Option<f64>>)| {
            o.0 == text
                && o.1.iter().zip(&lengths).all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1.8,
                    (a, b) => a.is_none() && b.is_none(),
                })
        };
        let k = own.iter().position(same);
        own.remove(k.unwrap_or_else(|| panic!("{l}\nnot in {own:#?}")));
    }
}

/// Lines 099 of a file with the alias as the reference file writes it.
fn test_lines(text: &str) -> Vec<String> {
    let lines = text.lines().filter(|l| l.starts_with("099"));
    lines
        .map(|l| l.replace("NNAME", "").replace('+', " "))
        .map(|l| {
            let (net, rest) = l[3..].split_once(' ').unwrap();
            format!("{net:<14}{}", rest.trim())
        })
        .collect()
}

#[test]
fn every_test_point_has_the_line_of_the_reference_file() {
    let own = test_lines(&written());
    assert_eq!(own.len(), 45);
    for l in test_lines(METRIC) {
        assert!(own.contains(&l), "{l} not in {own:#?}");
    }
    // 0.0001 inch: the lines differ by the rounding of both
    let split = |l: &String, unit: f64| {
        let at = |r: std::ops::Range<usize>| l[r].replace(' ', "").parse::<f64>().unwrap() * unit;
        let k = l.find('X').unwrap();
        (l[..k].to_string(), at(k + 1..k + 8), at(k + 9..k + 16))
    };
    let mut own: Vec<_> = own.iter().map(|l| split(l, 1.0)).collect();
    for l in test_lines(RECORDS) {
        let (text, x, y) = split(&l, 2.54);
        let same = |o: &(String, f64, f64)| {
            o.0 == text && (o.1 - x).abs() <= 1.8 && (o.2 - y).abs() <= 1.8
        };
        let k = own.iter().position(same);
        own.remove(k.unwrap_or_else(|| panic!("{l} not in {own:#?}")));
    }
    assert!(own.is_empty());
}

/// The line stands behind the record of its pad or via, also behind the size line of a blind via.
#[test]
fn a_test_line_follows_the_record_of_its_point() {
    let text = written();
    let lines: Vec<&str> = text.lines().collect();
    for (k, l) in lines.iter().enumerate() {
        assert_eq!(l.len() == 80, l.starts_with(['3', '0']), "{l}");
        if l.starts_with("099") {
            let record = lines[k - 1];
            assert_eq!(l[41..57], record[41..57], "{record}\n{l}");
            assert!(!record.starts_with("099"), "{record}\n{l}");
        }
    }
}

#[test]
fn a_side_that_is_not_told_has_no_test_line() {
    use tr_out::test_points::TestSides;
    let count = |sides: TestSides| {
        let r = tr_out::netlist::ipc356_with(&board(), (0, 0), sides);
        let lines = test_lines(std::str::from_utf8(&r.bytes).unwrap());
        let of = |t: &str| lines.iter().filter(|l| l.contains(t)).count();
        (of("T00"), of("T01"), of("T03"))
    };
    let bottom = TestSides {
        top: false,
        ..TestSides::BOTH
    };
    let top = TestSides {
        bottom: false,
        ..TestSides::BOTH
    };
    assert_eq!(count(TestSides::BOTH), (11, 27, 7));
    assert_eq!(count(top), (0, 38, 0));
    assert_eq!(count(bottom), (0, 0, 18));
    let assembly = TestSides {
        assembly: true,
        ..TestSides::BOTH
    };
    assert_eq!(count(assembly), (0, 0, 0));
}

#[test]
fn long_names_and_names_with_a_space_or_comma_have_the_aliases_of_the_reference_file() {
    let text = written();
    let aliases: Vec<&str> = text.lines().filter(|l| l.starts_with("P  NNAME")).collect();
    let want = [
        "P  NNAME1     low a,b",
        "P  NNAME2     NAME_15_CHARS_X",
        "P  NNAME3     VERY_LONG_NET_NAME_123456",
        "P  NNAME4     VERY_LONG_NET_NAME_ABC",
    ];
    assert_eq!(aliases, want);
    let mut b = Board::builder(2, mm(1.6));
    let net = b.net("a,b");
    for x in [1.0, 2.0] {
        let shape = PadShape::round(mm(0.5));
        b.add_smd_pad(
            None,
            "1",
            Point::mm(x, 1.0),
            Layer::Copper(0),
            shape,
            Some(net),
        );
    }
    let text = String::from_utf8(tr_out::netlist::ipc356(&b.build()).bytes).unwrap();
    assert!(text.contains("P  NNAME1     a,b\n"), "{text}");
}

/// Measured: exactly one pad or via makes a net N/C, two of either kind keep its name.
#[test]
fn a_net_of_exactly_one_point_is_not_connected() {
    for (pads, vias, want) in [
        (1, 0, "N/C"),
        (0, 1, "N/C"),
        (1, 1, "SIG"),
        (0, 2, "SIG"),
        (2, 0, "SIG"),
    ] {
        let mut b = Board::builder(2, mm(1.6));
        let net = Some(b.net("SIG"));
        for k in 0..pads {
            let (p, shape) = (Point::mm(f64::from(k), 1.0), PadShape::round(mm(0.5)));
            b.add_smd_pad(None, "1", p, Layer::Copper(0), shape, net);
        }
        for k in 0..vias {
            b.add_via(Point::mm(f64::from(k), 3.0), mm(0.6), mm(0.3), net);
        }
        let end = Point::mm(9.0, 9.0);
        b.add_track(Layer::Copper(0), Point::mm(0.0, 1.0), end, mm(0.2), net);
        let text = String::from_utf8(tr_out::netlist::ipc356(&b.build()).bytes).unwrap();
        let records = records(&text);
        assert_eq!(records.len(), (pads + vias) as usize);
        for l in records {
            assert_eq!(l[3..17].trim_end(), want, "{pads} pads, {vias} vias");
        }
    }
}

/// A buried via (no reference file has one): its layers, no size line and no layer a tester reaches.
#[test]
fn a_buried_via_tells_its_layers_and_no_size() {
    let mut b = Board::builder(6, mm(1.6));
    b.add_via_span(Point::mm(1.0, 2.0), mm(0.5), mm(0.2), 2, 3, None);
    b.add_via_span(Point::mm(3.0, 2.0), mm(0.5), mm(0.2), 5, 4, None);
    let text = String::from_utf8(tr_out::netlist::ipc356(&b.build()).bytes).unwrap();
    let lines: Vec<&str> = text.lines().skip(3).collect();
    let want = [
        "307N/C              VIA   -    MD0200PA03X+001000Y+002000               S0L03L04",
        "307N/C              VIA   -    MD0200PA06X+003000Y+002000               S2L05L06",
        "027                 VIA   -           A06X+003000Y+002000X0500                  ",
        "999",
    ];
    assert_eq!(lines, want);
}
