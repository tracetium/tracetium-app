//! The report of the test points against the files RefEDA 26.10 wrote in mil for the board of `ipc356_measured.rs`: the
//! whole CSV and one line of the text for every kind of row.

use std::collections::BTreeMap;

use tr_model::{mm, Board, Hole, Layer, PadShape, Point};
use tr_out::test_points::{TestPointReport, TestSides};

const CSV: &str = r#""Net","Name","X Coord","Y Coord","Side","Hole Size","Type"
"SIG","Free-H61","1860mil","3150mil","Top","0mil","Surface mount"
"SIG","Free-H60","1860mil","3000mil","Top","0mil","Surface mount"
"VERY_LONG_NET_NAME_123456","Free-H51","1800mil","3150mil","Top","0mil","Surface mount"
"VERY_LONG_NET_NAME_123456","Free-H50","1800mil","3000mil","Top","0mil","Surface mount"
"NAME_OF_14_CHR","Free-H31","1680mil","3150mil","Top","0mil","Surface mount"
"NAME_OF_14_CHR","Free-H30","1680mil","3000mil","Top","0mil","Surface mount"
"NAME_15_CHARS_X","Free-H21","1620mil","3150mil","Top","0mil","Surface mount"
"NAME_15_CHARS_X","Free-H20","1620mil","3000mil","Top","0mil","Surface mount"
"VERY_LONG_NET_NAME_ABC","Free-H11","1560mil","3150mil","Top","0mil","Surface mount"
"VERY_LONG_NET_NAME_ABC","Free-H10","1560mil","3000mil","Top","0mil","Surface mount"
"low a,b","Free-H01","1500mil","3150mil","Top","0mil","Surface mount"
"low a,b","Free-H00","1500mil","3000mil","Top","0mil","Surface mount"
"VERY_LONG_NET_NAME_ABC","Free-G2","3640mil","3400mil","Top","0mil","Surface mount"
"NAME_15_CHARS_X","Free-G1","3550mil","3400mil","Top","0mil","Surface mount"
"NAME_OF_14_CHR","Free-G0","3500mil","3400mil","Top","0mil","Surface mount"
"GND","Free-F2","2100mil","3400mil","Top","0mil","Surface mount"
"","U5-2","1707.846mil","2620mil","Top","0mil","Surface mount"
"","U5-1","1534.641mil","2520mil","Top","0mil","Surface mount"
"","LONGNAME123-2","3834.451mil","1651.311mil","Top","0mil","Surface mount"
"","LONGNAME123-1","3639.075mil","1608.552mil","Top","0mil","Surface mount"
"","U3-2","3140mil","1600mil","Top","0mil","Surface mount"
"","U3-1","2940mil","1600mil","Top","0mil","Surface mount"
"","U2-2","2200mil","1840mil","Top","0mil","Surface mount"
"","U2-1","2200mil","1640mil","Top","0mil","Surface mount"
"","U1-2","1740mil","1600mil","Top","0mil","Surface mount"
"","U1-1","1540mil","1600mil","Top","0mil","Surface mount"
"","Free-F5","3000mil","3400mil","Top","20mil","Through hole"
"","Free-F4","2700mil","3400mil","Top","20mil","Through hole"
"","U8-3","3560mil","2650mil","Top","30mil","Through hole"
"","U7-3","3375.772mil","2563.64mil","Top","30mil","Through hole"
"","U6-A12345","2682.846mil","2490.096mil","Top","30mil","Through hole"
"","U5-3","1632.846mil","2749.904mil","Top","30mil","Through hole"
"","LONGNAME123-3","3802.381mil","1797.843mil","Top","30mil","Through hole"
"","U3-3","3140mil","1750mil","Top","30mil","Through hole"
"","U2-3","2050mil","1840mil","Top","30mil","Through hole"
"","U1-3","1740mil","1750mil","Top","30mil","Through hole"
"VERY_LONG_NET_NAME_123456","Via","1800mil","3400mil","Top","12mil","Blind/buried"
"GND","Via","1500mil","3400mil","Top","12mil","Through hole"
"","U7-2","3269.706mil","2669.706mil","Bottom","0mil","Surface mount"
"","U7-1","3128.284mil","2528.284mil","Bottom","0mil","Surface mount"
"","U8-2","3560mil","2500mil","Bottom","0mil","Surface mount"
"","U8-1","3760mil","2500mil","Bottom","0mil","Surface mount"
"","U6-2","2607.846mil","2620mil","Bottom","0mil","Surface mount"
"","U6-1","2434.641mil","2520mil","Bottom","0mil","Surface mount"
"GND","Free-F3","2400mil","3400mil","Bottom","0mil","Surface mount"
"","Free-F5","3000mil","3400mil","Bottom","20mil","Through hole"
"","Free-F4","2700mil","3400mil","Bottom","20mil","Through hole"
"","U8-3","3560mil","2650mil","Bottom","30mil","Through hole"
"","U7-3","3375.772mil","2563.64mil","Bottom","30mil","Through hole"
"","U6-A12345","2682.846mil","2490.096mil","Bottom","30mil","Through hole"
"","U5-3","1632.846mil","2749.904mil","Bottom","30mil","Through hole"
"","LONGNAME123-3","3802.381mil","1797.843mil","Bottom","30mil","Through hole"
"","U3-3","3140mil","1750mil","Bottom","30mil","Through hole"
"","U2-3","2050mil","1840mil","Bottom","30mil","Through hole"
"","U1-3","1740mil","1750mil","Bottom","30mil","Through hole"
"GND","Via","1500mil","3400mil","Bottom","12mil","Through hole""#;

const TEXT: &str = "\
Net         Name        X Coord     Y Coord     Side        Hole Size   Type        
SIG         Free-H61       1860mil     3150mil  Top               0mil  Surface mount
VERY_LONG_NET_NAME_123456Free-H51       1800mil     3150mil  Top               0mil  Surface mount
NAME_OF_14_CHRFree-H31       1680mil     3150mil  Top               0mil  Surface mount
low a,b     Free-H01       1500mil     3150mil  Top               0mil  Surface mount
GND         Free-F2        2100mil     3400mil  Top               0mil  Surface mount
            U5-2        1707.846mil     2620mil  Top               0mil  Surface mount
            LONGNAME123-23834.451mil  1651.311mil  Top               0mil  Surface mount
            U3-2           3140mil     1600mil  Top               0mil  Surface mount
            Free-F5        3000mil     3400mil  Top              20mil  Through hole
            U6-A12345   2682.846mil  2490.096mil  Top              30mil  Through hole
            LONGNAME123-33802.381mil  1797.843mil  Top              30mil  Through hole
VERY_LONG_NET_NAME_123456Via            1800mil     3400mil  Top              12mil  Blind/buried
            U7-2        3269.706mil  2669.706mil  Bottom            0mil  Surface mount
GND         Via            1500mil     3400mil  Bottom           12mil  Through hole";

fn mil_report() -> TestPointReport {
    let board = super::ipc356_measured::board();
    TestPointReport::new(&board, Point::ORIGIN, false, TestSides::BOTH)
}

/// The rows of each group (side and kind) in one order: RefEDA's order inside a group is not known.
fn grouped(csv: &str) -> Vec<Vec<String>> {
    let kind = |l: &str| {
        let cells: Vec<&str> = l[1..l.len() - 1].split("\",\"").collect();
        (cells[4].to_string(), cells[1] == "Via", cells[5] == "0mil")
    };
    let mut groups: Vec<Vec<String>> = Vec::new();
    for l in csv.lines().skip(1) {
        match groups.last_mut() {
            Some(g) if kind(&g[0]) == kind(l) => g.push(l.to_string()),
            _ => groups.push(vec![l.to_string()]),
        }
    }
    groups.iter_mut().for_each(|g| g.sort());
    groups
}

#[test]
fn the_csv_has_the_rows_and_groups_of_the_reference_file() {
    let csv = String::from_utf8(mil_report().csv()).unwrap();
    assert_eq!(mil_report().len(), 56);
    assert_eq!(csv.matches("\r\n").count(), 57);
    assert_eq!(csv.lines().next(), CSV.lines().next());
    assert_eq!(grouped(&csv), grouped(CSV));
}

#[test]
fn the_text_has_the_columns_of_the_reference_file() {
    let text = String::from_utf8(mil_report().text()).unwrap();
    let own: Vec<&str> = text.lines().collect();
    assert_eq!(own.len(), 57);
    assert_eq!(own[0], TEXT.lines().next().unwrap());
    for l in TEXT.lines() {
        assert!(own.contains(&l), "{l:?} not in\n{text}");
    }
}

/// Rows of the same board in mm, as measured. One measured value is not ours: LONGNAME123-2 stands at 3834.4507 mil =
/// 97.39505 mm, RefEDA wrote 97.3951mm (as if it had rounded in mil first), we round the position once to 97.395mm.
#[test]
fn metric_rows_have_up_to_four_decimals() {
    let board = super::ipc356_measured::board();
    let report = TestPointReport::new(&board, Point::ORIGIN, true, TestSides::BOTH);
    let csv = String::from_utf8(report.csv()).unwrap();
    let text = String::from_utf8(report.text()).unwrap();
    for row in [
        r#""SIG","Free-H61","47.244mm","80.01mm","Top","0mm","Surface mount""#,
        r#""","U5-2","43.3793mm","66.548mm","Top","0mm","Surface mount""#,
        r#""","Free-F4","68.58mm","86.36mm","Bottom","0.508mm","Through hole""#,
        r#""GND","Via","38.1mm","86.36mm","Bottom","0.3048mm","Through hole""#,
    ] {
        assert!(csv.lines().any(|l| l == row), "{row} not in\n{csv}");
    }
    for row in [
        "            U5-2         43.3793mm    66.548mm  Top                0mm  Surface mount",
        "GND         Via             38.1mm     86.36mm  Bottom        0.3048mm  Through hole",
        "NAME_OF_14_CHRFree-H31      42.672mm     80.01mm  Top                0mm  Surface mount",
    ] {
        assert!(text.lines().any(|l| l == row), "{row} not in\n{text}");
    }
}

/// The report for assembly lists the pads with those flags and no others.
#[test]
fn the_assembly_report_has_its_own_points() {
    let mut b = Board::builder(2, mm(1.6));
    let land = PadShape::round(mm(1.0));
    for (k, name) in ["bare", "fitted"].into_iter().enumerate() {
        let at = Point::mm(k as f64, 0.0);
        let pad = b.add_th_pad(
            None,
            name,
            at,
            land.clone(),
            Hole::round(mm(0.4), true),
            None,
        );
        let test = &mut b.pad_mut(pad).unwrap().flags.test;
        (test.top, test.assembly_bottom) = (name == "bare", name == "fitted");
    }
    let board = b.build();
    let assembly = TestSides {
        assembly: true,
        ..TestSides::BOTH
    };
    let report = TestPointReport::new(&board, Point::ORIGIN, true, assembly);
    let csv = String::from_utf8(report.csv()).unwrap();
    let rows: Vec<&str> = csv.lines().skip(1).collect();
    let want = r#""","Free-fitted","1mm","0mm","Bottom","0.4mm","Through hole""#;
    assert_eq!(rows, [want]);
    let netlist = tr_out::netlist::ipc356_with(&board, (0, 0), assembly);
    let netlist = String::from_utf8(netlist.bytes).unwrap();
    let tests: Vec<&str> = netlist.lines().filter(|l| l.starts_with("099")).collect();
    assert_eq!(tests.len(), 1);
    assert!(tests[0].contains("T02X+001000"), "{}", tests[0]);
}

fn two_pads() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    let net = b.net("A \"B\"");
    let land = PadShape::round(mm(1.0));
    let smd = b.add_smd_pad(
        None,
        "1",
        Point::mm(3.0, 4.5),
        Layer::Copper(0),
        land.clone(),
        Some(net),
    );
    b.pad_mut(smd).unwrap().flags.test.top = true;
    let hole = Hole::round(mm(0.4), true);
    b.add_th_pad(None, "2", Point::mm(5.0, 5.0), land, hole, None);
    b.build()
}

/// Positions count from the origin, a pad without the flag is no test point, and a quote inside a name is doubled.
#[test]
fn only_flagged_pads_are_listed_from_the_origin() {
    let board = two_pads();
    let at = Point::mm(1.0, 5.0);
    let report = |sides| TestPointReport::new(&board, at, true, sides);
    let csv = String::from_utf8(report(TestSides::BOTH).csv()).unwrap();
    let rows: Vec<&str> = csv.lines().skip(1).collect();
    let want = r#""A ""B""","Free-1","2mm","-0.5mm","Top","0mm","Surface mount""#;
    assert_eq!(rows, [want]);
    let bottom = TestSides {
        top: false,
        ..TestSides::BOTH
    };
    assert!(report(bottom).is_empty());
}

/// Rows of one side stay together: lands without a hole, pads with one, then vias.
#[test]
fn the_top_side_comes_first() {
    let csv = String::from_utf8(mil_report().csv()).unwrap();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for l in csv.lines().skip(1) {
        let side = if l.contains("\"Top\"") {
            "Top"
        } else {
            "Bottom"
        };
        assert!(side == "Bottom" || !seen.contains_key("Bottom"), "{l}");
        *seen.entry(side).or_default() += 1;
    }
    assert_eq!((seen["Top"], seen["Bottom"]), (38, 18));
}
