//! The board of the power analysis: `Power/Power.PrjPcb` of the sample folder.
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
    let outline = |x0: f64, y0: f64, x1: f64, y1: f64| -> String {
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
            .iter()
            .enumerate()
            .map(|(i, (x, y))| format!("|KIND{i}=0|VX{i}={:.4}mil|VY{i}={:.4}mil", m(*x), m(*y)))
            .collect()
    };
    // 35 µm of copper on both sides of 1.465 mm
    let layers = legacy_layer_table_2layer()
        .replace("COPTHICK=1.4mil", "COPTHICK=1.37795mil")
        .replace("DIELHEIGHT=59mil", "DIELHEIGHT=57.6772mil");
    let board = format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{layers}|ORIGINX=0mil|ORIGINY=0mil{}",
        outline(0.0, 0.0, 70.0, 32.0)
    );
    let nets = [text_rec("|NAME=P3V3"), text_rec("|NAME=GND")].concat();
    let part = |name: &str, pattern: &str, x: f64| {
        text_rec(&format!(
            "|LAYER=TOP|X={:.4}mil|Y={:.4}mil|PATTERN={pattern}|ROTATION= 0.0|SOURCEDESIGNATOR={name}|NAMEON=TRUE|COMMENTON=FALSE|SOURCELIBREFERENCE={pattern}",
            m(x),
            m(16.0)
        ))
    };
    let parts = [part("J1", "POWER_2", 4.0), part("U1", "LOAD_3", 56.0)].concat();
    // a primitive whose record is its head, some coordinates in mm and a tail of zeros
    let flat = |kind: u8, layer: u8, coords: &[f64], tail: &[u8]| {
        let mut r = prim_head(layer, SUPPLY, NONE);
        for v in coords {
            r.extend(mil4(m(*v)));
        }
        r.extend(tail);
        bin_rec(kind, &r)
    };
    let track = flat(4, TOP, &[5.0, 18.0, 55.0, 18.0, 2.0], &[0; 16]);
    // corners, then the rotation (f64) and what follows it
    let fills = [
        flat(6, BOTTOM, &[5.0, 21.0, 45.0, 29.0], &[0; 21]),
        flat(6, TOP, &[25.0, 21.0, 65.0, 29.0], &[0; 21]),
    ]
    .concat();
    let vias: Vec<u8> = [22.0, 24.0, 26.0, 28.0]
        .iter()
        .flat_map(|y| {
            let mut tail = vec![TOP, BOTTOM];
            tail.extend([0u8; 30]);
            flat(3, MULTI, &[35.0, *y, 0.8, 0.4], &tail)
        })
        .collect();
    // each pad is as wide as the copper it feeds
    let pad = |name: &str, layer: u8, at: (f64, f64), size: (f64, f64), hole: f64, net, part| {
        let (x, y, sx, sy) = (m(at.0), m(at.1), m(size.0), m(size.1));
        sample_pad(name, layer, x, y, sx, sy, m(hole), net, part)
    };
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

    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (storage, data, count) in [
        ("/Board6", text_rec(&board), 1u32),
        ("/Polygons6", polygon, 1),
        ("/Regions6", copper(false), 1),
        ("/ShapeBasedRegions6", copper(true), 1),
        ("/Nets6", nets, 2),
        ("/Components6", parts, 2),
        ("/Tracks6", track, 1),
        ("/Vias6", vias, 4),
        ("/Fills6", fills, 2),
        ("/Pads6", pads, 5),
    ] {
        c.create_storage(storage)?;
        c.create_stream(format!("{storage}/Header"))?
            .write_all(&count.to_le_bytes())?;
        c.create_stream(format!("{storage}/Data"))?
            .write_all(&data)?;
    }
    c.flush()
}
