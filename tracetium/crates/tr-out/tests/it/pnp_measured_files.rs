//! The rows of the pick-and-place report against files the reference tool wrote for a purpose-made board: units, decimal
//! separator, rotation, Y-Flip, and the two formats, to the character. The names of the parts are ours, as long as those
//! of the measured board.

use tr_model::units::mil;
use tr_model::{Board, Layer, PadShape, Point, Side};
use tr_out::assembly::Variant;
use tr_out::pnp_report::{pick_and_place_report_csv as csv, pick_and_place_report_text as text};
use tr_out::pnp_report::{PnpHeader, PnpReportColumn, PnpReportFormat, Writer};

/// Designator, comment, footprint, side, reference point in mil, rotation.
type Part = (
    &'static str,
    &'static str,
    &'static str,
    Side,
    [f64; 2],
    f64,
);

const LONG: &str = "PART_WITH_A_LONG_NAME_0123456789012";

fn parts(angles: [f64; 8]) -> [Part; 8] {
    let (top, bottom) = (Side::Top, Side::Bottom);
    let a = angles;
    [
        ("r7", "C", "PKG_5", top, [1000.0, 200.0], a[0]),
        ("R6", "C", "", top, [500.0, 200.0], a[1]),
        (LONG, "C", "PKG_5", top, [0.0, 200.0], a[2]),
        ("R4", "", "PKG_5", top, [-500.0, 200.0], a[3]),
        ("R3", "C", "PKG \"5\"; ab", bottom, [1140.0, -300.0], a[4]),
        (
            "R2",
            "10 k,  1 % x25",
            "PKG_5",
            bottom,
            [640.0, -300.0],
            a[5],
        ),
        ("R 1", "C", "PKG_5", top, [0.0, -300.0], a[6]),
        ("R0", "C", "PKG_5", top, [-500.0, -300.0], a[7]),
    ]
}

/// Every part has pad 1 at 20 / 10 mil and pad 2 at 120 / 40 mil; on the bottom y is turned round.
fn board(angles: [f64; 8]) -> Board {
    let mut b = Board::builder(2, mil(62.0));
    let origin = Point::mil(3000.0, 2000.0);
    b.origin(origin);
    for (name, comment, footprint, side, [x, y], angle) in parts(angles) {
        let at = origin + Point::mil(x, y);
        let c = b.add_component(name, footprint, at, angle, side);
        b.component_mut(c).unwrap().comment = comment.into();
        let (layer, down) = match side {
            Side::Top => (Layer::Copper(0), 1.0),
            Side::Bottom => (Layer::Copper(1), -1.0),
        };
        for (pin, x, y) in [("2", 120.0, 40.0), ("1", 20.0, 10.0)] {
            let pad = (at + Point::mil(x, y * down)).rotated(at, angle);
            let land = PadShape::round(mil(10.0));
            b.add_smd_pad(Some(c), pin, pad, layer, land, None);
        }
    }
    b.build()
}

const QUARTERS: [f64; 8] = [22.5, 30.4, 33.333, 45.05, 22.5, 180.0, 0.0, 0.0];
const FINE: [f64; 8] = [
    12.345678,
    0.04,
    359.9996,
    100.0 / 3.0,
    0.1004,
    179.9994,
    0.0,
    270.0005,
];

fn format(metric: bool, separator: &str) -> PnpReportFormat {
    let column = |(name, metric): (&str, bool)| PnpReportColumn {
        name: name.into(),
        fixed: true,
        metric,
    };
    let names = [
        ("Designator", false),
        ("Comment", false),
        ("Layer", false),
        ("Footprint", false),
        ("Center-X", true),
        ("Center-Y", true),
        ("Rotation", false),
        ("Description", false),
        ("Ref-X", true),
        ("Ref-Y", true),
        ("Pad-X", true),
        ("Pad-Y", true),
    ];
    PnpReportFormat {
        metric,
        show_units: false,
        separator: separator.into(),
        columns: names.map(column).to_vec(),
        ..Default::default()
    }
}

/// The table of the report is `want`, which ends its lines with LF here and with CR LF in the file.
fn assert_table(write: Writer, angles: [f64; 8], f: &PnpReportFormat, want: &str) {
    let header = PnpHeader {
        title: "Title".into(),
        path: "/out/file".into(),
        date: "24.12.26".into(),
        time: "19:21".into(),
        ..Default::default()
    };
    let got = write(&board(angles), &Variant::default(), f, &header);
    let got = String::from_utf8(got).unwrap();
    let unit = if f.metric { "mm" } else { "mil" };
    let head = format!(
        "Title\n/out/file\n\n{}\nFile Design Information:\n\nDate:       24.12.26\nTime:       19:21\nRevision:   Not in VersionControl\nVariant:    No variations\nUnits used: {unit}\n\n",
        "=".repeat(120)
    );
    let want = (head + want).replace('\n', "\r\n");
    for (got, want) in got.lines().zip(want.lines()) {
        assert_eq!(got, want);
    }
    assert!(got == want, "{got}");
}

#[test]
fn text_in_mm_and_mil() {
    assert_table(
        text,
        QUARTERS,
        &format(true, "."),
        r#"Designator                          Comment          Layer       Footprint   Center-X(mm) Center-Y(mm) Rotation Description Ref-X(mm) Ref-Y(mm) Pad-X(mm) Pad-Y(mm) 
r7                                  C                TopLayer    PKG_5       26.7997      6.3471       22.5     ""          25.4000   5.0800    25.7721   5.5091    
R6                                  C                TopLayer    ""          13.9122      6.5274       30.4     ""          12.7000   5.0800    13.0096   5.5561    
PART_WITH_A_LONG_NAME_0123456789012 C                TopLayer    PKG_5       1.1366       6.5876       33.333   ""          0.0000    5.0800    0.2849    5.5714    
R4                                  ""               TopLayer    PKG_5       -11.8933     6.7870       45.05    ""          -12.7000  5.0800    -12.5209  5.6190    
R3                                  C                BottomLayer PKG_"5";_ab 30.8417      -7.5263      22.5     ""          28.9560   -7.6200   29.5225   -7.6603   
R2                                  "10 k,  1 % x25" BottomLayer PKG_5       14.4780      -6.9850      180      ""          16.2560   -7.6200   15.7480   -7.3660   
"R 1"                               C                TopLayer    PKG_5       1.7780       -6.9850      0        ""          0.0000    -7.6200   0.5080    -7.3660   
R0                                  C                TopLayer    PKG_5       -10.9220     -6.9850      0        ""          -12.7000  -7.6200   -12.1920  -7.3660   
"#,
    );
    assert_table(
        text,
        FINE,
        &format(false, "."),
        r#"Designator                          Comment          Layer       Footprint   Center-X(mil) Center-Y(mil) Rotation      Description Ref-X(mil) Ref-Y(mil) Pad-X(mil) Pad-Y(mil) 
r7                                  C                TopLayer    PKG_5       1063.036      239.388       12.345678     ""          1000.000   200.000    1017.399   214.045    
R6                                  C                TopLayer    ""          569.982       225.049       0.04          ""          500.000    200.000    519.993    210.014    
PART_WITH_A_LONG_NAME_0123456789012 C                TopLayer    PKG_5       70.000        225.000       359.9996      ""          0.000      200.000    20.000     210.000    
R4                                  ""               TopLayer    PKG_5       -455.254      259.353       33.3333333333 ""          -500.000   200.000    -488.785   219.345    
R3                                  C                BottomLayer PKG_"5";_ab 1210.044      -324.877      0.1004        ""          1140.000   -300.000   1160.017   -309.965   
R2                                  "10 k,  1 % x25" BottomLayer PKG_5       570.000       -274.999      179.9994      ""          640.000    -300.000   620.000    -290.000   
"R 1"                               C                TopLayer    PKG_5       70.000        -275.000      0             ""          0.000      -300.000   20.000     -290.000   
R0                                  C                TopLayer    PKG_5       -474.999      -370.000      270.0005      ""          -500.000   -300.000   -490.000   -320.000   
"#,
    );
}

/// A quote inside a value is doubled here; the reference tool leaves it single, which breaks its file.
#[test]
fn csv_with_a_decimal_comma_and_with_units() {
    let mut f = format(true, ",");
    assert_table(
        csv,
        QUARTERS,
        &f,
        r#""Designator","Comment","Layer","Footprint","Center-X(mm)","Center-Y(mm)","Rotation","Description","Ref-X(mm)","Ref-Y(mm)","Pad-X(mm)","Pad-Y(mm)"
"r7","C","TopLayer","PKG_5","26,7997","6,3471","22,5","","25,4000","5,0800","25,7721","5,5091"
"R6","C","TopLayer","","13,9122","6,5274","30,4","","12,7000","5,0800","13,0096","5,5561"
"PART_WITH_A_LONG_NAME_0123456789012","C","TopLayer","PKG_5","1,1366","6,5876","33,333","","0,0000","5,0800","0,2849","5,5714"
"R4","","TopLayer","PKG_5","-11,8933","6,7870","45,05","","-12,7000","5,0800","-12,5209","5,6190"
"R3","C","BottomLayer","PKG_""5"";_ab","30,8417","-7,5263","22,5","","28,9560","-7,6200","29,5225","-7,6603"
"R2","10 k,  1 % x25","BottomLayer","PKG_5","14,4780","-6,9850","180","","16,2560","-7,6200","15,7480","-7,3660"
"R 1","C","TopLayer","PKG_5","1,7780","-6,9850","0","","0,0000","-7,6200","0,5080","-7,3660"
"R0","C","TopLayer","PKG_5","-10,9220","-6,9850","0","","-12,7000","-7,6200","-12,1920","-7,3660"
"#,
    );
    f.show_units = true;
    assert_table(
        text,
        QUARTERS,
        &f,
        r#"Designator                          Comment          Layer       Footprint   Center-X(mm) Center-Y(mm) Rotation Description Ref-X(mm)  Ref-Y(mm) Pad-X(mm)  Pad-Y(mm) 
r7                                  C                TopLayer    PKG_5       26,7997mm    6,3471mm     22,5     ""          25,4000mm  5,0800mm  25,7721mm  5,5091mm  
R6                                  C                TopLayer    ""          13,9122mm    6,5274mm     30,4     ""          12,7000mm  5,0800mm  13,0096mm  5,5561mm  
PART_WITH_A_LONG_NAME_0123456789012 C                TopLayer    PKG_5       1,1366mm     6,5876mm     33,333   ""          0,0000mm   5,0800mm  0,2849mm   5,5714mm  
R4                                  ""               TopLayer    PKG_5       -11,8933mm   6,7870mm     45,05    ""          -12,7000mm 5,0800mm  -12,5209mm 5,6190mm  
R3                                  C                BottomLayer PKG_"5";_ab 30,8417mm    -7,5263mm    22,5     ""          28,9560mm  -7,6200mm 29,5225mm  -7,6603mm 
R2                                  "10 k,  1 % x25" BottomLayer PKG_5       14,4780mm    -6,9850mm    180      ""          16,2560mm  -7,6200mm 15,7480mm  -7,3660mm 
"R 1"                               C                TopLayer    PKG_5       1,7780mm     -6,9850mm    0        ""          0,0000mm   -7,6200mm 0,5080mm   -7,3660mm 
R0                                  C                TopLayer    PKG_5       -10,9220mm   -6,9850mm    0        ""          -12,7000mm -7,6200mm -12,1920mm -7,3660mm 
"#,
    );
}

#[test]
fn y_flip_turns_the_sign_of_the_bottom_side() {
    let mut f = format(true, ",");
    f.y_flip = true;
    assert_table(
        text,
        QUARTERS,
        &f,
        r#"Designator                          Comment          Layer       Footprint   Center-X(mm) Center-Y(mm) Rotation Description Ref-X(mm) Ref-Y(mm) Pad-X(mm) Pad-Y(mm) 
r7                                  C                TopLayer    PKG_5       26,7997      6,3471       22,5     ""          25,4000   5,0800    25,7721   5,5091    
R6                                  C                TopLayer    ""          13,9122      6,5274       30,4     ""          12,7000   5,0800    13,0096   5,5561    
PART_WITH_A_LONG_NAME_0123456789012 C                TopLayer    PKG_5       1,1366       6,5876       33,333   ""          0,0000    5,0800    0,2849    5,5714    
R4                                  ""               TopLayer    PKG_5       -11,8933     6,7870       45,05    ""          -12,7000  5,0800    -12,5209  5,6190    
R3                                  C                BottomLayer PKG_"5";_ab 30,8417      -7,5263      22,5     ""          28,9560   7,6200    29,5225   7,6603    
R2                                  "10 k,  1 % x25" BottomLayer PKG_5       14,4780      -6,9850      180      ""          16,2560   7,6200    15,7480   7,3660    
"R 1"                               C                TopLayer    PKG_5       1,7780       -6,9850      0        ""          0,0000    -7,6200   0,5080    -7,3660   
R0                                  C                TopLayer    PKG_5       -10,9220     -6,9850      0        ""          -12,7000  -7,6200   -12,1920  -7,3660   
"#,
    );
}
