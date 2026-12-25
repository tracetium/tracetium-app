//! The boards of the power analysis: `Power/Power.PrjPcb` and `PowerPlanes/PowerPlanes.PrjPcb` of the sample folder.
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{
    bin_rec, legacy_layer_table_2layer, mil4, pcbdoc_file_headers, pour_fill, prim_head,
    sample_pad, text_rec, write_schdoc_records,
};

const TOP: u8 = 1;
const BOTTOM: u8 = 32;
const MULTI: u8 = 74;
const NONE: u16 = 0xffff;
const SUPPLY: u16 = 0;
const GROUND: u16 = 1;
const J1: u16 = 0;
const U1: u16 = 1;

/// mm in mil, the unit of the file.
fn m(mm: f64) -> f64 {
    mm / 0.0254
}

/// `Power/Power.PrjPcb` + `Power.PcbDoc` under `dir`: a project of its own in a subfolder of the sample folder with
/// the board of [`write_power_pcbdoc`]. Returns the project path.
pub fn write_power_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Power");
    std::fs::create_dir_all(dir)?;
    write_power_pcbdoc(&dir.join("Power.PcbDoc"))?;
    let prj = dir.join("Power.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Power.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// `PowerSheets/PowerSheets.PrjPcb` with `Supply.SchDoc`, `Load.SchDoc` and `PowerSheets.PcbDoc` under `dir`: the
/// board of [`write_power_pcbdoc`] with its schematic. J1 stands on one sheet, U1 on the other; the power ports P3V3
/// and GND join them, and the supply pins of U1 have the electrical type Power. Returns the project path.
pub fn write_power_sheets_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("PowerSheets");
    std::fs::create_dir_all(dir)?;
    write_schdoc_records(&dir.join("Supply.SchDoc"), &SUPPLY_SHEET)?;
    write_schdoc_records(&dir.join("Load.SchDoc"), &LOAD_SHEET)?;
    write_power_pcbdoc(&dir.join("PowerSheets.PcbDoc"))?;
    let prj = dir.join("PowerSheets.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n\
         [Document1]\r\nDocumentPath=Supply.SchDoc\r\n\
         [Document2]\r\nDocumentPath=Load.SchDoc\r\n\
         [Document3]\r\nDocumentPath=PowerSheets.PcbDoc\r\n\
         [Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

const SUPPLY_SHEET: [&str; 9] = [
    "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=POWER_2|UniqueID=PWRSUPJA",
    "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=280|Location.Y=270|Corner.X=320|Corner.Y=330|Color=128|AreaColor=11599871|IsSolid=T",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=320|Location.Y=310|PinLength=20|PinConglomerate=32|Electrical=4|Designator=1|Name=1",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=320|Location.Y=290|PinLength=20|PinConglomerate=32|Electrical=4|Designator=2|Name=2",
    "|RECORD=34|OwnerIndex=1|Location.X=280|Location.Y=335|Text=J1|Name=Designator|Color=8388608",
    "|RECORD=27|LocationCount=2|X1=340|Y1=310|X2=340|Y2=400|Color=8388608",
    "|RECORD=17|Location.X=340|Location.Y=400|Orientation=1|Text=P3V3|Style=2|Color=128",
    "|RECORD=27|LocationCount=2|X1=340|Y1=290|X2=340|Y2=200|Color=8388608",
    "|RECORD=17|Location.X=340|Location.Y=200|Orientation=3|Text=GND|Style=4|Color=128",
];

const LOAD_SHEET: [&str; 12] = [
    "|RECORD=1|Location.X=600|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=LOAD_3|UniqueID=PWRLOADU",
    "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=600|Location.Y=270|Corner.X=660|Corner.Y=330|Color=128|AreaColor=11599871|IsSolid=T",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=600|Location.Y=320|PinLength=20|PinConglomerate=34|Electrical=7|Designator=1|Name=VDD",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=600|Location.Y=310|PinLength=20|PinConglomerate=34|Electrical=7|Designator=2|Name=VDD",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=600|Location.Y=280|PinLength=20|PinConglomerate=34|Electrical=7|Designator=3|Name=GND",
    "|RECORD=34|OwnerIndex=1|Location.X=600|Location.Y=335|Text=U1|Name=Designator|Color=8388608",
    "|RECORD=27|LocationCount=3|X1=580|Y1=320|X2=560|Y2=320|X3=560|Y3=400|Color=8388608",
    "|RECORD=17|Location.X=560|Location.Y=400|Orientation=1|Text=P3V3|Style=2|Color=128",
    "|RECORD=27|LocationCount=3|X1=580|Y1=310|X2=500|Y2=310|X3=500|Y3=400|Color=8388608",
    "|RECORD=17|Location.X=500|Location.Y=400|Orientation=1|Text=P3V3|Style=2|Color=128",
    "|RECORD=27|LocationCount=3|X1=580|Y1=280|X2=560|Y2=280|X3=560|Y3=200|Color=8388608",
    "|RECORD=17|Location.X=560|Location.Y=200|Orientation=3|Text=GND|Style=4|Color=128",
];

/// Synthetic 2-layer board (70 × 32 mm, 35 µm copper) with a supplied load; the same copper as `sample_board` of the
/// crate `tr-pdn-cases`, whose case `dc-sample-board` has the voltage drops worked out by hand (2 A through U1:
/// 5.96 mV in P3V3, 4.93 mV in GND). A test of the application compares the two boards.
///
/// J1 brings P3V3 (pin 1) and GND (pin 2). U1 takes the supply at pin 1 (a 2 mm × 50 mm track on the top layer) and at
/// pin 2 (8 mm wide fills on both layers, joined by four vias) and gives the current back at pin 3 through the poured
/// area GND_BOTTOM, whose copper is stored.
/// Self-consistent with this crate's reader – not a proof of RefEDA compatibility.
pub fn write_power_pcbdoc(path: &Path) -> std::io::Result<()> {
    let parts = [
        part("J1", "POWER_2", (4.0, 16.0), ""),
        part("U1", "LOAD_3", (56.0, 16.0), ""),
    ]
    .concat();
    let flat = |kind, layer, coords: &[f64], tail: &[u8]| flat(kind, layer, SUPPLY, coords, tail);
    let track = flat(4, TOP, &[5.0, 18.0, 55.0, 18.0, 2.0], &[0; 16]);
    // corners, then the rotation (f64) and what follows it
    let fills = [
        flat(6, BOTTOM, &[5.0, 21.0, 45.0, 29.0], &[0; 21]),
        flat(6, TOP, &[25.0, 21.0, 65.0, 29.0], &[0; 21]),
    ]
    .concat();
    let vias: Vec<u8> = [22.0, 24.0, 26.0, 28.0]
        .iter()
        .flat_map(|y| via(SUPPLY, (35.0, *y), 0.8, 0.4))
        .collect();
    // each pad is as wide as the copper it feeds
    let pads = [
        pad("1", MULTI, (4.0, 23.0), (2.0, 12.0), 1.0, SUPPLY, J1),
        pad("2", MULTI, (4.0, 8.0), (2.0, 10.0), 1.0, GROUND, J1),
        pad("1", TOP, (56.0, 18.0), (2.0, 2.0), 0.0, SUPPLY, U1),
        pad("2", TOP, (66.0, 25.0), (2.0, 8.0), 0.0, SUPPLY, U1),
        pad("3", MULTI, (56.0, 8.0), (2.0, 10.0), 1.0, GROUND, U1),
    ]
    .concat();
    let polygon = text_rec(&format!(
        "|LAYER=BOTTOM|NET={GROUND}|NAME=GND_BOTTOM|POLYGONTYPE=Polygon|HATCHSTYLE=Solid|POURINDEX=0|POUROVER=FALSE|REMOVEDEAD=FALSE|ARCRESOLUTION=0.5mil|REMOVENECKS=FALSE|NECKWIDTHTHRESHOLD=5mil{}",
        outline(3.0, 3.0, 57.0, 13.0)
    ));
    let area = [(3.0, 3.0), (57.0, 3.0), (57.0, 13.0), (3.0, 13.0)].map(|(x, y)| (m(x), m(y)));
    let copper = |shape_based| pour_fill((BOTTOM, "BOTTOM"), GROUND, 0, &area, shape_based);

    write_board(
        path,
        (70.0, 32.0),
        vec![
            ("/Polygons6", polygon, 1),
            ("/Regions6", copper(false), 1),
            ("/ShapeBasedRegions6", copper(true), 1),
            ("/Components6", parts, 2),
            ("/Tracks6", track, 1),
            ("/Vias6", vias, 4),
            ("/Fills6", fills, 2),
            ("/Pads6", pads, 5),
        ],
    )
}

/// `PowerPlanes/PowerPlanes.PrjPcb` + `PowerPlanes.PcbDoc` under `dir`: a project of its own with the board of
/// [`write_planes_pcbdoc`]. Returns the project path.
pub fn write_power_planes_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("PowerPlanes");
    std::fs::create_dir_all(dir)?;
    write_planes_pcbdoc(&dir.join("PowerPlanes.PcbDoc"))?;
    let prj = dir.join("PowerPlanes.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=PowerPlanes.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// Synthetic 2-layer board (60 × 40 mm, 35 µm copper, 1.465 mm of FR-4) whose supply and ground face each other: P3V3
/// is an area of 40 × 20 mm on the top layer, GND one of 54 × 34 mm on the bottom layer. The parts stand along the
/// lower edge of the supply area, one pad on it and one beside it with a track of 0.5 mm to a ground via:
///
/// * regulator U2 at one end, load U1 with two ground pins at the other;
/// * C1 of 10 µF, C2 to C4 of 100 nF, and C5, a place for 100 nF that is not fitted.
///
/// The file states the permittivity, but no loss tangent, ESR or ESL.
/// Self-consistent with this crate's reader – not a proof of RefEDA compatibility.
pub fn write_planes_pcbdoc(path: &Path) -> std::io::Result<()> {
    const EDGE: f64 = 10.0;
    let places = [
        ("U2", "REG_2", 14.0, ""),
        ("C1", "CAP_2", 20.0, "10uF"),
        ("C2", "CAP_2", 26.0, "100nF"),
        ("C3", "CAP_2", 32.0, "100nF"),
        ("C4", "CAP_2", 38.0, "100nF"),
        ("C5", "CAP_2", 42.0, "100nF DNP"),
        ("U1", "LOAD_3", 46.0, ""),
    ];
    let (mut parts, mut pads, mut tracks, mut vias) = (vec![], vec![], vec![], vec![]);
    let mut grounds = 0;
    for (i, (name, pattern, x, comment)) in (0u16..).zip(places) {
        parts.extend(part(name, pattern, (x, EDGE), comment));
        let size = (0.5, 0.5);
        pads.extend(pad("1", TOP, (x, EDGE + 0.5), size, 0.0, SUPPLY, i));
        let more = if name == "U1" { 2.0 } else { 0.0 };
        for (pin, x) in [("2", x), ("3", x + more)] {
            if pin == "3" && more == 0.0 {
                continue;
            }
            pads.extend(pad(pin, TOP, (x, EDGE - 0.5), size, 0.0, GROUND, i));
            let ends = [x, EDGE - 0.5, x, EDGE - 1.0, 0.5];
            tracks.extend(flat(4, TOP, GROUND, &ends, &[0; 16]));
            vias.extend(via(GROUND, (x, EDGE - 1.0), 0.6, 0.3));
            grounds += 1;
        }
    }
    let count = places.len() as u32;
    let fills = [
        flat(6, TOP, SUPPLY, &[10.0, EDGE, 50.0, 30.0], &[0; 21]),
        flat(6, BOTTOM, GROUND, &[3.0, 3.0, 57.0, 37.0], &[0; 21]),
    ]
    .concat();
    write_board(
        path,
        (60.0, 40.0),
        vec![
            ("/Components6", parts, count),
            ("/Tracks6", tracks, grounds),
            ("/Vias6", vias, grounds),
            ("/Fills6", fills, 2),
            ("/Pads6", pads, count + grounds),
        ],
    )
}

fn outline(x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
        .iter()
        .enumerate()
        .map(|(i, (x, y))| format!("|KIND{i}=0|VX{i}={:.4}mil|VY{i}={:.4}mil", m(*x), m(*y)))
        .collect()
}

fn part(name: &str, pattern: &str, at: (f64, f64), comment: &str) -> Vec<u8> {
    let comment = match comment {
        "" => String::new(),
        text => format!("|SOURCEDESCRIPTION={text}"),
    };
    text_rec(&format!(
        "|LAYER=TOP|X={:.4}mil|Y={:.4}mil|PATTERN={pattern}|ROTATION= 0.0|SOURCEDESIGNATOR={name}|NAMEON=TRUE|COMMENTON=FALSE|SOURCELIBREFERENCE={pattern}{comment}",
        m(at.0),
        m(at.1)
    ))
}

/// A primitive whose record is its head, some coordinates in mm and a tail of zeros.
fn flat(kind: u8, layer: u8, net: u16, coords: &[f64], tail: &[u8]) -> Vec<u8> {
    let mut r = prim_head(layer, net, NONE);
    for v in coords {
        r.extend(mil4(m(*v)));
    }
    r.extend(tail);
    bin_rec(kind, &r)
}

fn via(net: u16, at: (f64, f64), diameter: f64, hole: f64) -> Vec<u8> {
    let mut tail = vec![TOP, BOTTOM];
    tail.extend([0u8; 30]);
    flat(3, MULTI, net, &[at.0, at.1, diameter, hole], &tail)
}

fn pad(
    name: &str,
    layer: u8,
    at: (f64, f64),
    size: (f64, f64),
    hole: f64,
    net: u16,
    part: u16,
) -> Vec<u8> {
    let (x, y, sx, sy) = (m(at.0), m(at.1), m(size.0), m(size.1));
    sample_pad(name, layer, x, y, sx, sy, m(hole), net, part)
}

/// The file of a 2-layer board of this size with the nets P3V3 and GND. `streams`: storage, records and their number.
fn write_board(
    path: &Path,
    size: (f64, f64),
    streams: Vec<(&str, Vec<u8>, u32)>,
) -> std::io::Result<()> {
    // 35 µm of copper on both sides of 1.465 mm
    let layers = legacy_layer_table_2layer()
        .replace("COPTHICK=1.4mil", "COPTHICK=1.37795mil")
        .replace("DIELHEIGHT=59mil", "DIELHEIGHT=57.6772mil");
    let board = format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{layers}|ORIGINX=0mil|ORIGINY=0mil{}",
        outline(0.0, 0.0, size.0, size.1)
    );
    let nets = [text_rec("|NAME=P3V3"), text_rec("|NAME=GND")].concat();
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    let first = [("/Board6", text_rec(&board), 1), ("/Nets6", nets, 2)];
    for (storage, data, count) in first.into_iter().chain(streams) {
        c.create_storage(storage)?;
        c.create_stream(format!("{storage}/Header"))?
            .write_all(&count.to_le_bytes())?;
        c.create_stream(format!("{storage}/Data"))?
            .write_all(&data)?;
    }
    c.flush()
}
