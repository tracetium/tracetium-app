//! Synthetic sample project (no private data): two sheets, a sheet symbol on the top sheet pointing to the child, a
//! resistor-like part with two pins, wires, a net label, a power port and a port. Used by UI tests and the installed-app
//! smoke test (`tracetium --write-sample <dir>`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

mod power;
pub use power::{
    write_planes_pcbdoc, write_power_pcbdoc, write_power_planes_project, write_power_project,
    write_power_sheets_project,
};

fn rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

/// Write a SchDoc from text records (after the file header and sheet record).
pub fn write_schdoc_records(path: &Path, records: &[&str]) -> std::io::Result<()> {
    write_schdoc_records_with_images(path, records, &[])
}

/// [`write_schdoc_records`] plus a `Storage` stream with embedded images (keyed by the Image records' FileName).
pub fn write_schdoc_records_with_images(
    path: &Path,
    records: &[&str],
    images: &[crate::storage::EmbeddedImage],
) -> std::io::Result<()> {
    // Weight = number of records after the header (sheet record + objects)
    let mut data = rec(&format!(
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight={}",
        records.len() + 1
    ));
    data.extend(rec("|RECORD=31|FontIdCount=1|Size1=10|FontName1=Arial|SheetStyle=0|BorderOn=T|AreaColor=16317695|SnapGridOn=T|SnapGridSize=10|VisibleGridOn=T|VisibleGridSize=10"));
    for r in records {
        data.extend(rec(r));
    }
    let mut c = cfb::create(path)?;
    let mut s = c.create_stream("/FileHeader")?;
    s.write_all(&data)?;
    s.flush()?;
    drop(s);
    if !images.is_empty() {
        c.create_stream("/Storage")?
            .write_all(&crate::storage::write_storage(images))?;
    }
    c.flush()
}

/// The sample's title-block logo (the 64 px brand icon, embedded like a user's logo).
pub const SAMPLE_LOGO: &[u8] = include_bytes!("../../../assets/brand/icons/tracetium-64.png");

/// A board as a version before the fix of Q-493 saved it: T1 on the top side, B1 and B2 on the bottom side, each with
/// the STEP model of `SampleBody.PcbLib`, and every `BODYPROJECTION` 0 – the reference tool shows the models of B1 and
/// B2 above the board.
pub fn write_sample_old_sides_pcbdoc(path: &Path) -> std::io::Result<()> {
    use tr_model::{units::mil, Point};
    let bad = |e: &dyn std::fmt::Display| std::io::Error::other(e.to_string());
    let lib = path.with_extension("tmp.PcbLib");
    write_sample_body_pcblib(&lib)?;
    let parts = crate::pcblib::read_pcblib(&lib);
    std::fs::remove_file(&lib)?;
    let parts = parts.map_err(|e| bad(&e))?;
    let cap = parts.iter().find(|f| f.name == "C0603M");
    let cap = cap.ok_or_else(|| bad(&"no footprint C0603M"))?;
    let blank = crate::blank::blank_pcbdoc_bytes()?;
    let (board, _) = crate::pcbdoc::read_pcbdoc_bytes("OldSides", &blank).map_err(|e| bad(&e))?;
    let mut b = tr_model::BoardBuilder::from_board(board);
    for (name, x, bottom) in [
        ("T1", 1000.0, false),
        ("B1", 2000.0, true),
        ("B2", 3000.0, true),
    ] {
        let p = cap.placed("SampleBody.PcbLib");
        let mut c = p.component;
        c.source = Some(tr_model::SourceLink {
            footprint_library: c.library.clone(),
            ..Default::default()
        });
        c.designator = name.into();
        let id = b.add_component_copy(&c, &p.parts);
        b.set_footprint_records(id, p.records);
        if bottom {
            b.flip_component(id, 0);
        }
        b.translate(id, Point::new(mil(x), mil(2000.0)));
    }
    crate::pcbwrite::write_pcbdoc(&b.build(), &blank, path).map_err(|e| bad(&e))?;
    let mut c = cfb::open_rw(path)?;
    for name in ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"] {
        let mut data = Vec::new();
        c.open_stream(name)?.read_to_end(&mut data)?;
        let key = b"|BODYPROJECTION=";
        let at: Vec<usize> = data
            .windows(key.len())
            .enumerate()
            .filter(|(_, w)| w == key)
            .map(|(k, _)| k + key.len())
            .collect();
        for k in at {
            data[k] = b'0';
        }
        c.create_stream(name)?.write_all(&data)?;
    }
    c.flush()
}

/// Create `Demo.PrjPcb`, `Top.SchDoc`, `Child.SchDoc`, `Demo.PcbDoc`, `Sample.SchLib`, `Sample.PcbLib` and `Sample.IntLib` (R5) in `dir` (+ `Dual.SchLib`, not a project document – Q-015); returns the project
/// path.
pub fn write_sample_project(dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    write_schdoc_records_with_images(
        &dir.join("Top.SchDoc"),
        &[
            // UniqueID: the first segment of the link a board component of the child sheet carries (Q-044)
            "|RECORD=15|Location.X=100|Location.Y=500|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=CHILDSHT",
            "|RECORD=32|OwnerIndex=1|Location.X=100|Location.Y=510|Text=Child",
            "|RECORD=33|OwnerIndex=1|Location.X=100|Location.Y=390|Text=Child.SchDoc",
            // sheet entries (owner click-test #3 zoom check): left IN_POS 800 mil, right LIN_TX 200 mil from the top
            "|RECORD=16|OwnerIndex=1|Side=0|DistanceFromTop=8|Name=IN_POS|IOType=1|Color=128|AreaColor=8454143|TextColor=128",
            "|RECORD=16|OwnerIndex=1|Side=1|DistanceFromTop=2|Name=LIN_TX|IOType=2|Color=128|AreaColor=8454143|TextColor=128",
            "|RECORD=27|LocationCount=2|X1=300|Y1=450|X2=500|Y2=450|Color=8388608|UniqueID=WIRESIGA",
            "|RECORD=25|Location.X=400|Location.Y=450|Text=SIG|Color=8388608",
            // title block (tester issue #4): a document parameter, a "=Title" special string and an embedded logo
            "|RECORD=41|Location.X=0|Location.Y=0|Text=Tracetium sample|Name=Title|IsHidden=T|Color=8388608",
            "|RECORD=4|Location.X=820|Location.Y=80|Text==Title|Color=8388608|FontID=1",
            "|RECORD=30|Location.X=980|Location.Y=60|Corner.X=1040|Corner.Y=120|EmbedImage=T|KeepAspect=T|FileName=tracetium-logo.png",
            // tester issue #3 (text overflowed its box): a Clip to Area note holding object mentions of the SIG wire
            // and of R1 on the child sheet (shown as the net name / designator) and more rows than the frame holds
            "|RECORD=28|Location.X=850|Location.Y=200|Corner.X=1050|Corner.Y=240|Text=@{\"Id\":\"TOPSHEET\\WIRESIGA\",\"ObjectType\":1} via @{\"Id\":\"CHILDSHT\\ABCDEFGH\",\"ObjectType\":2} keep HIGH~1row 2~1row 3~1row 4~1row 5~1row 6|ShowBorder=T|IsSolid=T|AreaColor=16777215|TextColor=0|FontID=1|WordWrap=T|ClipToRect=T|Color=128",
            // Q-231: a Part Number expression of two document parameters (drawn as "TR-7") and one naming an unknown
            // parameter (drawn as written behind the visible [?] marker, never guessed)
            "|RECORD=41|Location.X=0|Location.Y=0|Text=TR|Name=PartA|IsHidden=T|Color=8388608",
            "|RECORD=41|Location.X=0|Location.Y=0|Text=7|Name=PartB|IsHidden=T|Color=8388608",
            "|RECORD=4|Location.X=820|Location.Y=40|Text==PartA+'-'+PartB|Color=8388608|FontID=1",
            "|RECORD=4|Location.X=820|Location.Y=20|Text==PartA+'-'+NoSuchParameter|Color=8388608|FontID=1",
        ],
        &[crate::storage::EmbeddedImage {
            file_name: "tracetium-logo.png".into(),
            bytes: SAMPLE_LOGO.to_vec(),
        }],
    )?;
    write_schdoc_records(
        &dir.join("Child.SchDoc"),
        &[
            "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=ABCDEFGH",
            "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280|Corner.X=310|Corner.Y=320|Color=128|AreaColor=11599871|IsSolid=T",
            "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=320|PinLength=20|PinConglomerate=33|Electrical=4|Designator=1|Name=1",
            "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=280|PinLength=20|PinConglomerate=35|Electrical=4|Designator=2|Name=2",
            "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
            "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|Color=8388608",
            "|RECORD=27|LocationCount=2|X1=300|Y1=340|X2=300|Y2=400|Color=8388608",
            // the power port names the net of R1 pin 1: GND, as pad 1 of R1 on the sample board (Q-044 – the sample
            // project is in sync with its board)
            "|RECORD=17|Location.X=300|Location.Y=400|Orientation=1|Text=GND|Style=2|Color=128",
            "|RECORD=27|LocationCount=3|X1=300|Y1=260|X2=300|Y2=200|X3=500|Y3=200|Color=8388608",
            "|RECORD=18|Location.X=500|Location.Y=200|Width=60|Height=10|Name=SIG|IOType=3|Color=128|AreaColor=8454143",
            // a junction the user placed (Locked=T – auto-junctions carry no Locked key, Q-018)
            "|RECORD=29|Location.X=300|Location.Y=200|Color=128|Locked=T",
            // audit F-E05 (owner click-test #2 item 4 – every object kind drags): a note (text frame), a No-ERC marker
            // and a directive (parameter set, record 43) with one parameter (OwnerIndex = the directive's index 14)
            "|RECORD=28|Location.X=600|Location.Y=300|Corner.X=800|Corner.Y=380|Text=Note|ShowBorder=T|IsSolid=T|AreaColor=11599871|TextColor=0|FontID=1|WordWrap=T|Color=128",
            // (Orientation 1 + Symbol written as the reference writes them – the Q-228 noerclook patch swaps the Symbol)
            "|RECORD=22|Location.X=700|Location.Y=250|Color=255|Orientation=1|Symbol=Thin Cross",
            "|RECORD=43|Location.X=650|Location.Y=200|Orientation=0|Color=255|Name=Directive",
            "|RECORD=41|OwnerIndex=14|Location.X=660|Location.Y=220|Name=Rule|Text=Width|Color=8388608",
            // R1's footprint model (Q-044): the implementation list (index 16) of the part and its current PCB model –
            // footprint R0603 of Sample.PcbLib, what the sample board places for R1
            "|RECORD=44|OwnerIndex=1",
            "|RECORD=45|OwnerIndex=16|Description=Resistor 0603|ModelName=R0603|ModelType=PCBLIB|DatafileCount=1|ModelDatafileEntity0=Sample.PcbLib|ModelDatafileKind0=PCBLib|IsCurrent=T",
        ],
    )?;
    write_sample_pcbdoc(&dir.join("Demo.PcbDoc"))?;
    write_sample_schlib(&dir.join("Sample.SchLib"))?;
    write_sample_dual_schlib(&dir.join("Dual.SchLib"))?;
    write_sample_pcblib(&dir.join("Sample.PcbLib"))?;
    // a second footprint library in the folder, NOT a project document (Q-096: Change Component Footprint)
    write_sample_0805_pcblib(&dir.join("Sample0805.PcbLib"))?;
    // a third one, also beside the project (Q-096 phase 5: footprints with a via, 3D bodies and a STEP model)
    write_sample_body_pcblib(&dir.join("SampleBody.PcbLib"))?;
    // a board as an earlier version saved it, also beside the project (Q-493)
    write_sample_old_sides_pcbdoc(&dir.join("OldSides.PcbDoc"))?;
    write_sample_intlib(&dir.join("Sample.IntLib"))?;
    write_sample_outjob(&dir.join("Demo.OutJob"))?;
    // a second, separate project in its own subfolder (not a document of Demo.PrjPcb; the sample folder itself
    // keeps ONE project file): the board that breaks every checked rule
    write_violations_project(dir)?;
    // a third one (Q-052): one violation of each of the nine manufacturing / placement / SMT checks
    write_more_violations_project(dir)?;
    write_courtyard_project(dir)?;
    // a fourth one (Q-076): associative dimensions that measure two pads and a track
    write_dimensions_project(dir)?;
    crate::sample_pads::write_pad_lists_project(dir)?;
    // and one dimension of each other kind that a file holds as a record only (Q-137)
    crate::sample_dims::write_dimension_kinds_project(dir)?;
    crate::sample_channels::write_channels_project(dir)?;
    // a fifth one (Q-230): a sheet whose harness objects live in the second record list (stream `Additional`)
    write_harness_project(dir)?;
    // a sixth one: a supplied load whose voltage drop is known (power analysis)
    write_power_project(dir)?;
    // the same board with its schematic
    write_power_sheets_project(dir)?;
    // a supply area over a ground area with capacitors (impedance)
    write_power_planes_project(dir)?;
    let prj = dir.join("Demo.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\nNetlistSinglePinNets=0\r\nAllowPortNetNames=1\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n[Document2]\r\nDocumentPath=Child.SchDoc\r\n[Document3]\r\nDocumentPath=Demo.PcbDoc\r\n[Document4]\r\nDocumentPath=Sample.SchLib\r\n[Document5]\r\nDocumentPath=Sample.PcbLib\r\n[Document6]\r\nDocumentPath=Sample.IntLib\r\n[Document7]\r\nDocumentPath=Demo.OutJob\r\n[Parameter1]\r\nName=Revision\r\nValue=B\r\n[ProjectVariant1]\r\nDescription=Without R1\r\nVariationCount=1\r\nVariation1=Designator=R1|UniqueId=\\\\ABCDEFGH|Kind=1|AlternatePart=\r\nParamVariationCount=0\r\n[ProjectVariant2]\r\nDescription=R1 22k\r\nVariationCount=1\r\nVariation1=Designator=R1|UniqueId=\\\\ABCDEFGH|Kind=2|AlternatePart=22k\r\nParamVariation1=ParameterName=Comment|VariantValue=22k\r\nParamDesignator1=R1\r\nParamVariationCount=1\r\n",
    )?;
    Ok(prj)
}

/// The second record list of `Harness/Harness.SchDoc` (QUEUE Q-230): two harness connectors with one entry each, a
/// connector type label, a straight and a bent signal harness. Keys and values copy the reference's own scratch sheet
/// (reports/refeda-session Kind 4); synthetic, no private data.
pub const HARNESS_ADDITIONAL: [&str; 8] = [
    "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=8",
    "|RECORD=215|IndexInSheet=27|OwnerPartId=-1|Location.X=100|Location.Y=600|XSize=80|YSize=100|LineWidth=1|Color=13213327|AreaColor=16511725|PrimaryConnectionPosition=10|HarnessConnectorSide=1|UniqueID=NADOBISE",
    "|RECORD=216|OwnerIndexAdditionalList=T|OwnerPartId=-1|DistanceFromTop=2|Color=7354880|AreaColor=8454143|TextColor=7354880|TextFontID=1|TextStyle=Full|Name=D0|UniqueID=KVCELVSM",
    "|RECORD=217|OwnerIndexAdditionalList=T|IndexInSheet=-1|OwnerPartId=-1|Color=8388608|FontID=1|Text=*|NotAutoPosition=T|UniqueID=MQYSFBNH",
    "|RECORD=218|IndexInSheet=28|OwnerPartId=-1|LineWidth=1|Color=15187117|LocationCount=2|X1=100|Y1=240|X2=300|Y2=240|UniqueID=VYUTMDHE",
    "|RECORD=215|IndexInSheet=29|OwnerPartId=-1|Location.X=270|Location.Y=700|XSize=80|YSize=100|LineWidth=1|Color=13213327|AreaColor=16511725|PrimaryConnectionPosition=10|HarnessConnectorSide=2|UniqueID=DEUDEUNB",
    "|RECORD=216|OwnerIndex=4|OwnerIndexAdditionalList=T|OwnerPartId=-1|DistanceFromTop=4|Color=7354880|AreaColor=8454143|TextColor=7354880|TextFontID=1|TextStyle=Full|Name=C1E2|UniqueID=HQTCNYRI",
    "|RECORD=218|IndexInSheet=40|OwnerPartId=-1|LineWidth=1|Color=15187117|LocationCount=4|X1=230|Y1=430|X2=400|Y2=430|X3=400|Y3=350|X4=600|Y4=350|UniqueID=DLVKGCWZ",
];

/// The bytes of the `Additional` stream of `Harness/Harness.SchDoc` ([`HARNESS_ADDITIONAL`] as length-prefixed records).
pub fn harness_additional_bytes() -> Vec<u8> {
    HARNESS_ADDITIONAL.iter().flat_map(|r| rec(r)).collect()
}

/// `Harness/Harness.PrjPcb` with one sheet, `Harness.SchDoc` (QUEUE Q-230): the harness-type port PH_BUS in the sheet's
/// own list and the harness objects of [`HARNESS_ADDITIONAL`] in the second list (stream `Additional`).
pub fn write_harness_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Harness");
    std::fs::create_dir_all(dir)?;
    let sch = dir.join("Harness.SchDoc");
    write_schdoc_records(
        &sch,
        &["|RECORD=18|IOType=0|Alignment=1|Width=100|Location.X=600|Location.Y=350|Color=128|FontID=1|AreaColor=8454143|TextColor=128|Name=PH_BUS|HarnessType=BUS_T|Height=10|UniqueID=HARNPORT"],
    )?;
    let mut c = cfb::open_rw(&sch)?;
    c.create_stream("/Additional")?
        .write_all(&harness_additional_bytes())?;
    c.flush()?;
    drop(c);
    let prj = dir.join("Harness.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Harness.SchDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

pub(crate) fn text_rec(s: &str) -> Vec<u8> {
    rec(s)
}

pub(crate) fn prim_head(layer: u8, net: u16, component: u16) -> Vec<u8> {
    prim_head_flags(layer, 0x000c, net, component)
}

/// [`prim_head`] with the flag word given (0x000c = an ordinary primitive, + 0x0200 = keep-out).
fn prim_head_flags(layer: u8, flags: u16, net: u16, component: u16) -> Vec<u8> {
    let mut b = vec![layer];
    b.extend(flags.to_le_bytes());
    b.extend(net.to_le_bytes());
    b.extend(0xffffu16.to_le_bytes());
    b.extend(component.to_le_bytes());
    b.extend([0xff; 4]);
    b
}

pub(crate) fn bin_rec(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

pub(crate) fn mil4(v: f64) -> [u8; 4] {
    ((v * 10000.0).round() as i32).to_le_bytes()
}

/// One stored fill of polygon `poly` as a `Regions6` record, or with `shape_based` as a `ShapeBasedRegions6` one.
/// `layer`: number and name; `ring` in mil, the first corner not repeated.
fn pour_fill(
    layer: (u8, &str),
    net: u16,
    poly: u16,
    ring: &[(f64, f64)],
    shape_based: bool,
) -> Vec<u8> {
    let mut b = vec![layer.0];
    b.extend(0x000cu16.to_le_bytes());
    b.extend(net.to_le_bytes());
    b.extend(poly.to_le_bytes());
    b.extend([0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0]);
    let props = format!(
        "V7_LAYER={}|NAME= |KIND=0|SUBPOLYINDEX=0|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0",
        layer.1
    );
    b.extend((props.len() as u32).to_le_bytes());
    b.extend(props.as_bytes());
    b.extend((ring.len() as u32).to_le_bytes());
    if shape_based {
        for (x, y) in ring.iter().chain(ring.first()) {
            let mut v = [0u8; 37];
            v[1..5].copy_from_slice(&mil4(*x));
            v[5..9].copy_from_slice(&mil4(*y));
            b.extend(v);
        }
    } else {
        for (x, y) in ring {
            b.extend((x * 10000.0f64).to_le_bytes());
            b.extend((y * 10000.0f64).to_le_bytes());
        }
    }
    bin_rec(11, &b)
}

/// Synthetic 2-layer board (40 × 30 mm): outline, 4 nets (DP_P / DP_N = differential pair "DP" with free SMD pads at
/// both ends), one 2-pin SMD part, a track, a via, a through-hole pad and a GND polygon on the bottom layer with a stale
/// stored fill (R3 repour).
/// Self-consistent with this crate's reader (UI tests / installed smoke) – not a proof of RefEDA compatibility.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_pad(
    name: &str,
    layer: u8,
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
    hole: f64,
    net: u16,
    comp: u16,
) -> Vec<u8> {
    let mut g = prim_head(layer, net, comp);
    for v in [x, y, sx, sy, sx, sy, sx, sy, hole] {
        g.extend(mil4(v));
    }
    g.extend([2u8, 2, 2]); // rect
    g.extend(0.0f64.to_le_bytes());
    g.extend([1u8, 0, 0]); // plated, ?, simple stack
    g.extend([0u8; 40]);
    let mut out = vec![2u8];
    let mut name_b = vec![name.len() as u8];
    name_b.extend(name.as_bytes());
    for blk in [name_b, vec![0], b"|&|0".to_vec(), vec![0], g, Vec::new()] {
        out.extend((blk.len() as u32).to_le_bytes());
        out.extend(blk);
    }
    out
}

/// A framed `Vias6` record of the common 321-byte form (mil): [`crate::pcbwrite::fresh_via_record`] with this
/// position, diameter (in every per-layer place too) and hole; free, on no net, through all layers.
fn sample_via(x: f64, y: f64, diameter: f64, hole: f64) -> Vec<u8> {
    let mut via = crate::pcbwrite::fresh_via_record();
    let mut put = |at: usize, v: f64| via[5 + at..5 + at + 4].copy_from_slice(&mil4(v));
    for (at, v) in [(13, x), (17, y), (21, diameter), (25, hole), (32, hole)] {
        put(at, v);
    }
    for k in 0..33 {
        put(71 + 4 * k, diameter);
    }
    via
}

/// Default name of legacy layer number `n` (1 ..= 82) as RefEDA writes it into a new board's Board6 record
/// (observed in the corpus files; renamed layers keep their own name there).
fn legacy_layer_name(n: u32) -> String {
    const FIXED: [&str; 24] = [
        "Top Overlay",
        "Bottom Overlay",
        "Top Paste",
        "Bottom Paste",
        "Top Solder",
        "Bottom Solder",
        "Internal Plane 1",
        "Internal Plane 2",
        "Internal Plane 3",
        "Internal Plane 4",
        "Internal Plane 5",
        "Internal Plane 6",
        "Internal Plane 7",
        "Internal Plane 8",
        "Internal Plane 9",
        "Internal Plane 10",
        "Internal Plane 11",
        "Internal Plane 12",
        "Internal Plane 13",
        "Internal Plane 14",
        "Internal Plane 15",
        "Internal Plane 16",
        "Drill Guide",
        "Keep-Out Layer",
    ];
    const TAIL: [&str; 10] = [
        "Drill Drawing",
        "Multi-Layer",
        "Connections",
        "Background",
        "DRC Error Markers",
        "Selections",
        "Visible Grid 1",
        "Visible Grid 2",
        "Pad Holes",
        "Via Holes",
    ];
    match n {
        1 => "Top Layer".into(),
        2..=31 => format!("Mid-Layer {}", n - 1),
        32 => "Bottom Layer".into(),
        33..=56 => FIXED[(n - 33) as usize].into(),
        57..=72 => format!("Mechanical {}", n - 56),
        _ => TAIL[(n - 73) as usize].into(),
    }
}

/// The id of the layer stack of the sample board and of a new board; the board region of the sample names it.
const STACK_ID: &str = "{5A3D0A11-0000-4000-8000-535441434B31}";

/// The layer stack of a 2-layer board in the newer form of the board record (`…_V8` keys: the master stack, its one
/// stack and the nine layers from paste to paste, as a new board of the reference has them). RefEDA draws neither the
/// board nor its 3D models when a board region has no stack to belong to (measured, Q-493).
pub(crate) fn v8_stack_2layer() -> String {
    let id = |n: usize| format!("{{5A3D0A11-0000-4000-8000-5354414C{n:04X}}}");
    let solder = "DIELTYPE=3|DIELCONST=3.500|DIELHEIGHT=0.4mil|DIELMATERIAL=Solder Resist|COVERLAY_EXPANSION=0mil";
    let layers = [
        ("Top Paste", 0x0103_0008, ""),
        ("Top Overlay", 0x0103_0006, ""),
        ("Top Solder", 0x0103_000A, solder),
        (
            "Top Layer",
            0x0100_0001,
            "COPTHICK=1.4mil|COMPONENTPLACEMENT=1",
        ),
        (
            "Dielectric 1",
            0x0104_0001,
            "DIELTYPE=1|DIELCONST=4.800|DIELHEIGHT=59mil|DIELMATERIAL=FR-4",
        ),
        (
            "Bottom Layer",
            0x0100_FFFF,
            "COPTHICK=1.4mil|COMPONENTPLACEMENT=2",
        ),
        ("Bottom Solder", 0x0103_000B, solder),
        ("Bottom Overlay", 0x0103_0007, ""),
        ("Bottom Paste", 0x0103_0009, ""),
    ];
    let shows = "SHOWTOPDIELECTRIC=FALSE|SHOWBOTTOMDIELECTRIC=FALSE|ISFLEX=FALSE";
    let keys = |prefix: &str, list: &str| -> String {
        let one = |kv: &str| format!("|{prefix}{kv}");
        list.split('|')
            .filter(|kv| !kv.is_empty())
            .map(one)
            .collect()
    };
    let mut t = keys(
        "LAYERMASTERSTACK_V8",
        &format!("STYLE=0|ID={}|NAME=Master layer stack|{shows}", id(0xff)),
    );
    t += &keys(
        "LAYERSUBSTACK_V8_0",
        &format!(
            "ID={STACK_ID}|NAME=Board Layer Stack|{shows}|SERVICE=FALSE|USEDBYPRIMS=FALSE|TYPE=1"
        ),
    );
    for (k, (name, layer, more)) in layers.into_iter().enumerate() {
        t += &keys(
            &format!("LAYER_V8_{k}_{STACK_ID}"),
            "CONTEXT=0|USEDBYPRIMS=FALSE",
        );
        t += &keys(
            &format!("LAYER_V8_{k}"),
            &format!(
                "ID={}|NAME={name}|LAYERID={layer}|USEDBYPRIMS=FALSE|{more}",
                id(k)
            ),
        );
    }
    t
}

/// The legacy layer table of a 2-layer board (Top Layer → Bottom Layer, 59 mil core): every layer 1 ..= 82 with
/// NAME / PREV / NEXT / MECHENABLED / COPTHICK / DIELTYPE / DIELCONST / DIELHEIGHT / DIELMATERIAL.
/// RefEDA refuses a Board6 record with only the used layers ("exception whilst loading section … Catastrophic
/// failure", oracle bisect R20261102T2207) – the full table loads.
pub fn legacy_layer_table_2layer() -> String {
    legacy_layer_table(&[], &[])
}

/// [`legacy_layer_table_2layer`] with the `inner` layers between Top and Bottom Layer, in stack order, as layer ids
/// (2 ..= 31 Mid-Layer 1 ..= 30, 39 ..= 54 Internal Plane 1 ..= 16; another id is left out), and with the `mechanical`
/// layers (1 ..= 16, name) enabled. The 59 mil of the core are shared by the dielectrics, core and prepreg in turn.
pub fn legacy_layer_table(inner: &[u8], mechanical: &[(u16, String)]) -> String {
    let mut chain = vec![1u32];
    for id in inner.iter().map(|id| u32::from(*id)) {
        if matches!(id, 2..=31 | 39..=54) && !chain.contains(&id) {
            chain.push(id);
        }
    }
    chain.push(32);
    let gaps = chain.len() - 1;
    let mut s = String::new();
    for n in 1..=82u32 {
        let at = chain.iter().position(|id| *id == n);
        let prev = at.map_or(0, |i| if i == 0 { 0 } else { chain[i - 1] });
        let next = at.and_then(|i| chain.get(i + 1)).copied().unwrap_or(0);
        let (dt, dh) = match at.filter(|i| *i < gaps) {
            Some(_) if gaps == 1 => (1, "59mil".to_string()),
            Some(i) => (2 - i % 2, format!("{:.4}mil", 59.0 / gaps as f64)),
            None => (0, "12.6mil".to_string()),
        };
        let mech = n.checked_sub(56).and_then(|m| {
            mechanical
                .iter()
                .find(|(k, _)| u32::from(*k) == m && m <= 16)
        });
        // a separator or a line end inside the name would end the value
        let name = mech
            .map(|(_, name)| name.replace(|c: char| c == '|' || c.is_control(), " "))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| legacy_layer_name(n));
        let on = if mech.is_some() { "TRUE" } else { "FALSE" };
        s.push_str(&format!(
            "|LAYER{n}NAME={name}|LAYER{n}PREV={prev}|LAYER{n}NEXT={next}|LAYER{n}MECHENABLED={on}|LAYER{n}COPTHICK=1.4mil|LAYER{n}DIELTYPE={dt}|LAYER{n}DIELCONST=4.800|LAYER{n}DIELHEIGHT={dh}|LAYER{n}DIELMATERIAL=FR-4"
        ));
    }
    s
}

/// FileHeader + FileHeaderSix streams of a native PcbDoc (layout observed in the corpus files: u32 length + UTF-16
/// "PCB 5.0 Bi…" cut at 24 bytes; u32 length + Pascal "PCB 6.0 Binary File", f64 5.01, u32 38 + Pascal GUID).
/// Without them RefEDA treats the file as an old-version board and starts its import wizard.
pub fn pcbdoc_file_headers() -> [(&'static str, Vec<u8>); 2] {
    let mut fh = 19u32.to_le_bytes().to_vec();
    for u in "PCB 5.0 Bi".encode_utf16() {
        fh.extend(u.to_le_bytes());
    }
    let mut six = 19u32.to_le_bytes().to_vec();
    six.push(19);
    six.extend(b"PCB 6.0 Binary File");
    six.extend(5.01f64.to_le_bytes());
    let guid = b"{E5E1C1A0-5A3B-4C2D-9E10-0000000005A1}";
    six.extend((guid.len() as u32).to_le_bytes());
    six.push(guid.len() as u8);
    six.extend(guid);
    [("/FileHeader", fh), ("/FileHeaderSix", six)]
}

pub fn write_sample_pcbdoc(path: &Path) -> std::io::Result<()> {
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1574.8031mil|VY1=0mil|KIND2=0|VX2=1574.8031mil|VY2=1181.1024mil|KIND3=0|VX3=0mil|VY3=1181.1024mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer() + &v8_stack_2layer());
    // nets 2 / 3 = a differential pair (R3 Interactive Differential Pair Routing): free SMD pads left and right
    let nets = [
        text_rec("|NAME=GND"),
        text_rec("|NAME=SIG"),
        text_rec("|NAME=DP_P"),
        text_rec("|NAME=DP_N"),
    ]
    .concat();
    let pairs = text_rec("|NAME=DP|POSITIVENETNAME=DP_P|NEGATIVENETNAME=DP_N");
    // component classes (Q-059): the superclass "All Components" (as on every corpus board) and one user class
    // with R1 (corpus key order); no net class (the rules editor tests use a board without net classes)
    let class = |name: &str, kind: u8, sup: bool, members: &str| {
        text_rec(&format!(
            "|SELECTION=FALSE|LAYER=MULTILAYER|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|NAME={name}|KIND={kind}|SUPERCLASS={}{members}|SELECTED=FALSE|SCHAUTOGENERATEDCLUSTER=FALSE",
            if sup { "TRUE" } else { "FALSE" }
        ))
    };
    let classes = [
        class("All Components", 1, true, ""),
        class("Passives", 1, false, "|M0=R1"),
        // the component class of sheet "Child" (Q-054: one per sheet, named after the sheet symbol)
        class("Child", 1, false, "|M0=R1"),
    ]
    .concat();
    // R1 + a pad-less "Standard (No BOM)" part MH1 (component type 5 in VERSION2, like the corpus mounting holes):
    // never in the BOM, left out of the pick and place (R4, R20261102T2207)
    let comps = [
        text_rec(
            // linked to R1 of Child.SchDoc under the sheet symbol of Top.SchDoc (Q-044)
            "|LAYER=TOP|X=600mil|Y=600mil|PATTERN=R0603|ROTATION= 0.0|SOURCEDESIGNATOR=R1|SOURCEUNIQUEID=\\CHILDSHT\\ABCDEFGH|HEIGHT=20mil|NAMEON=TRUE|COMMENTON=FALSE|SOURCEDESCRIPTION=Resistor|SOURCELIBREFERENCE=RES",
        ),
        text_rec(
            "|LAYER=TOP|X=1100mil|Y=850mil|PATTERN=MH|ROTATION= 0.0|SOURCEDESIGNATOR=MH1|HEIGHT=0mil|NAMEON=FALSE|COMMENTON=FALSE|COMPONENTKIND=0|COMPONENTKINDVERSION2=5|SOURCEDESCRIPTION=Mounting hole",
        ),
    ]
    .concat();
    let mut track = prim_head(1, 1, 0xffff);
    for v in [630.0, 600.0, 1000.0, 600.0, 10.0] {
        track.extend(mil4(v));
    }
    track.extend([0u8; 16]);
    // the common 321-byte form (with a mask-expansion mode byte), on net 1
    let mut via = sample_via(1000.0, 600.0, 24.0, 12.0);
    via[5..5 + 13].copy_from_slice(&prim_head(74, 1, 0xffff));
    let pad = sample_pad;
    // R1's designator (shown, byte 41) and comment (hidden by COMMENTON=FALSE, byte 40) on the top overlay
    let text = |s: &str, comp: u16, (x, y): (f64, f64), comment: bool| -> Vec<u8> {
        let mut g = prim_head(33, 0xffff, comp);
        for v in [x, y, 40.0] {
            g.extend(mil4(v));
        }
        g.extend([0u8, 0]); // 25..27
        g.extend(0.0f64.to_le_bytes()); // rotation at 27
        g.push(0); // mirrored at 35
        g.extend(mil4(5.0)); // stroke width at 36
        g.push(comment as u8); // 40: comment text
        g.push(!comment as u8); // 41: designator text
        g.resize(252, 0);
        crate::pcbwrite::text_place::stands_at_position(&mut g);
        let mut out = vec![5u8];
        out.extend((g.len() as u32).to_le_bytes());
        out.extend(g);
        let mut sb = vec![s.len() as u8];
        sb.extend(s.as_bytes());
        out.extend((sb.len() as u32).to_le_bytes());
        out.extend(sb);
        out
    };
    // MH1's are both hidden: without them RefEDA names the part "Designator1" and its name is lost
    let texts = [
        text("R1", 0, (600.0, 640.0), false),
        text("10k", 0, (600.0, 560.0), true),
        text("MH1", 1, (1100.0, 850.0), false),
        text(" ", 1, (1100.0, 850.0), true),
    ]
    .concat();
    let pads = [
        pad("1", 1, 570.0, 600.0, 35.0, 35.0, 0.0, 0, 0),
        pad("2", 1, 630.0, 600.0, 35.0, 35.0, 0.0, 1, 0),
        pad("1", 74, 300.0, 900.0, 70.0, 70.0, 40.0, 0, 0xffff),
        // on the 0.1 mm editor grid: x 6.4 / 33.0 mm, y 8.2 (P) / 6.6 (N) mm – the pair's centre line y = 7.4 mm
        pad("P1", 1, 251.9685, 322.8346, 30.0, 30.0, 0.0, 2, 0xffff),
        pad("N1", 1, 251.9685, 259.8425, 30.0, 30.0, 0.0, 3, 0xffff),
        pad("P2", 1, 1299.2126, 322.8346, 30.0, 30.0, 0.0, 2, 0xffff),
        pad("N2", 1, 1299.2126, 259.8425, 30.0, 30.0, 0.0, 3, 0xffff),
    ]
    .concat();
    // R3 polygon pour: a GND polygon on the bottom layer, 2 mm inside the board edge, with a STALE stored fill
    // (one 600 × 400 mil rectangle in the lower left) – Tools › Polygon Pours › Repour All replaces it
    let poly = text_rec(
        "|LAYER=BOTTOM|NET=0|NAME=GND_BOTTOM|POLYGONTYPE=Polygon|HATCHSTYLE=Solid|POURINDEX=0|POUROVER=FALSE|REMOVEDEAD=FALSE|ARCRESOLUTION=0.5mil|KIND0=0|VX0=78.7402mil|VY0=78.7402mil|KIND1=0|VX1=1496.063mil|VY1=78.7402mil|KIND2=0|VX2=1496.063mil|VY2=1102.3622mil|KIND3=0|VX3=78.7402mil|VY3=1102.3622mil|KIND4=0|VX4=78.7402mil|VY4=78.7402mil",
    );
    let ring = [
        (100.0, 100.0),
        (700.0, 100.0),
        (700.0, 500.0),
        (100.0, 500.0),
    ];
    let fill_rec = |shape_based: bool| -> Vec<u8> {
        let mut b = vec![32u8];
        b.extend(0x000cu16.to_le_bytes());
        b.extend([
            0xff, 0xff, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0,
        ]);
        let props = b"V7_LAYER=BOTTOM|NAME= |KIND=0|SUBPOLYINDEX=0|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0";
        b.extend((props.len() as u32).to_le_bytes());
        b.extend(props);
        b.extend((ring.len() as u32).to_le_bytes());
        if shape_based {
            for (x, y) in ring.iter().chain(ring.first()) {
                let mut v = [0u8; 37];
                v[1..5].copy_from_slice(&mil4(*x));
                v[5..9].copy_from_slice(&mil4(*y));
                b.extend(v);
            }
        } else {
            for (x, y) in ring {
                b.extend((x * 10000.0f64).to_le_bytes());
                b.extend((y * 10000.0f64).to_le_bytes());
            }
        }
        bin_rec(11, &b)
    };
    // the board outline a second time, flattened (Q-043 spec §11a: every board file has ONE such record – a region
    // record whose ring is the board shape; the writer rewrites it together with the board record's vertex series)
    let board_region = {
        let mut b = vec![74u8];
        b.extend(0x000cu16.to_le_bytes());
        b.extend([
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0,
        ]);
        let props = "V7_LAYER=MULTILAYER|NAME=Board Region|KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil|LAYER=KEEPOUT|KEEPOUT=TRUE|ISBOARDCUTOUT=TRUE|OBJECTKIND=BoardRegion|BENDINGLINECOUNT=0";
        let props = format!("{props}|LAYERSTACKID={STACK_ID}\0");
        b.extend((props.len() as u32).to_le_bytes());
        b.extend(props.as_bytes());
        let ring = [
            (0.0, 0.0),
            (1574.8031, 0.0),
            (1574.8031, 1181.1024),
            (0.0, 1181.1024),
        ];
        b.extend((ring.len() as u32).to_le_bytes());
        for (x, y) in ring {
            b.extend((x * 10000.0f64).round().to_le_bytes());
            b.extend((y * 10000.0f64).round().to_le_bytes());
        }
        bin_rec(11, &b)
    };
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    // every section also has a Header stream = u32 record count (RefEDA reads it)
    for (name, data) in [
        ("/Board6/Data", text_rec(&board)),
        ("/BoardRegions/Data", board_region),
        ("/Polygons6/Data", poly),
        ("/Regions6/Data", fill_rec(false)),
        ("/ShapeBasedRegions6/Data", fill_rec(true)),
        ("/Nets6/Data", nets),
        ("/DifferentialPairs6/Data", pairs),
        ("/Classes6/Data", classes),
        ("/Components6/Data", comps),
        // R1's own parameter list (Q-054 phase 6): the group every corpus component has, empty like the list of
        // R1 on the sheet (its only parameter is the comment, which a board keeps as the comment string)
        (
            "/PrimitiveParameters/Data",
            text_rec("|PRIMITIVEID=SAMPLERA|ID=Component#0|VARIANTGUID=|COUNT=0"),
        ),
        ("/Tracks6/Data", bin_rec(4, &track)),
        ("/Vias6/Data", via),
        ("/Pads6/Data", pads),
        ("/Texts6/Data", texts),
        (
            "/Design Rule Checker Options6/Data",
            text_rec(&drc_options_record()),
        ),
        ("/Rules6/Data", sample_rules()),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        let count: u32 = match dir {
            "/Nets6" => 4,
            "/Classes6" => 3,
            "/Components6" => 2,
            "/Pads6" => 7,
            "/Texts6" => 4,
            "/Rules6" => SAMPLE_RULES as u32,
            _ => 1,
        };
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&count.to_le_bytes())?;
        let mut s = c.create_stream(name)?;
        s.write_all(&data)?;
    }
    c.flush()
}

fn bin_pin(part: i16, name: &str, des: &str, congl: u8, len: i16, x: i16, y: i16) -> Vec<u8> {
    let mut b = 2u32.to_le_bytes().to_vec();
    b.push(0);
    b.extend(part.to_le_bytes());
    b.extend([0u8; 5]);
    b.push(0); // description ""
    b.extend([1u8, 4, congl]); // formal, electrical passive, conglomerate
    for v in [len, x, y] {
        b.extend(v.to_le_bytes());
    }
    b.extend(0u32.to_le_bytes());
    for s in [name, des] {
        b.push(s.len() as u8);
        b.extend(s.as_bytes());
    }
    b.extend([0u8; 3]);
    let mut out = ((b.len() as u32) | (1 << 24)).to_le_bytes().to_vec();
    out.extend(b);
    out
}

/// Synthetic SchLib with one resistor `RES` (rectangle, designator "R?", pins 1 / 2 as binary records like the
/// reference tool writes them). Self-consistent with this crate's reader (UI tests) – not a compatibility proof.
pub fn write_sample_schlib(path: &Path) -> std::io::Result<()> {
    std::fs::write(path, sample_schlib_bytes()?)
}

/// A compound file built in memory (no temporary file on disk – the sample is written with one `fs::write` per file).
fn mem_cfb() -> std::io::Result<cfb::CompoundFile<std::io::Cursor<Vec<u8>>>> {
    cfb::CompoundFile::create(std::io::Cursor::new(Vec::new()))
}

pub(crate) fn sample_schlib_bytes() -> std::io::Result<Vec<u8>> {
    // header keys as the corpus libraries carry them (font table – the designator uses FontId 1 –, sheet settings),
    // and the root "Storage" stream (icon storage); without them RefEDA: "Load file error: Error Reading/Writing"
    // (oracle R20261102T1725 / R20261102T2207)
    let header = rec("|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0|Weight=7|MinorVersion=9|UniqueID=ESSAMPLE|FontIdCount=1|Size1=10|FontName1=Times New Roman|UseMBCS=T|IsBOC=T|SheetStyle=9|BorderOn=T|SheetNumberSpaceSize=12|AreaColor=16317695|SnapGridOn=T|SnapGridSize=10|VisibleGridOn=T|VisibleGridSize=10|CustomX=18000|CustomY=18000|UseCustomSheet=T|ReferenceZonesOn=T|Display_Unit=0|CompCount=1|LibRef0=RES|CompDescr0=Resistor|PartCount0=2");
    let mut data = rec("|RECORD=1|LIBREFERENCE=RES|COMPONENTDESCRIPTION=Resistor|PARTCOUNT=2|DISPLAYMODECOUNT=1|OWNERPARTID=-1|CURRENTPARTID=1|LIBRARYPATH=*|SOURCELIBRARYNAME=Sample.SchLib|AREACOLOR=11599871|COLOR=128");
    // corpus order: component, pins, graphics, texts – a Data stream that ENDS with a binary pin record does not load
    // in RefEDA (oracle R20261102T2207)
    data.extend(bin_pin(1, "A", "1", 0x3a, 10, -10, 0));
    data.extend(bin_pin(1, "B", "2", 0x38, 10, 10, 0));
    data.extend(rec("|RECORD=14|OWNERPARTID=1|LOCATION.X=-10|LOCATION.Y=-4|CORNER.X=10|CORNER.Y=4|COLOR=128|AREACOLOR=11599871|ISSOLID=T"));
    data.extend(rec("|RECORD=34|OWNERPARTID=-1|LOCATION.X=-10|LOCATION.Y=6|COLOR=8388608|FONTID=1|TEXT=R?|NAME=Designator"));
    // footprint model (Q-044): the implementation list (record index 5, no owner key = child of the component) and
    // one PCB model owned by it – R0603 of Sample.PcbLib
    data.extend(rec("|RECORD=44"));
    data.extend(rec("|RECORD=45|OWNERINDEX=5|DESCRIPTION=Resistor 0603|MODELNAME=R0603|MODELTYPE=PCBLIB|DATAFILECOUNT=1|MODELDATAFILEENTITY0=Sample.PcbLib|MODELDATAFILEKIND0=PCBLib|ISCURRENT=T"));
    let mut c = mem_cfb()?;
    for (name, d) in [
        ("/FileHeader", header),
        ("/Storage", rec("|HEADER=Icon storage|Weight=0")),
        ("/RES/Data", data),
    ] {
        if let Some((dir, _)) = name.rsplit_once('/') {
            if !dir.is_empty() && !c.exists(dir) {
                c.create_storage(dir)?;
            }
        }
        c.create_stream(name)?.write_all(&d)?;
    }
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

/// Synthetic SchLib with one two-part component `DUAL` (QUEUE Q-015: multi-part placement – U1A, U1B, U2A …): part 1
/// and part 2 each a rectangle with two pins, designator "U?" shared by both parts. Written next to the sample project
/// but not a project document. Self-consistent with this crate's reader – not a compatibility proof.
pub fn write_sample_dual_schlib(path: &Path) -> std::io::Result<()> {
    let header = rec("|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0|Weight=9|MinorVersion=9|UniqueID=ESDUALPT|FontIdCount=1|Size1=10|FontName1=Times New Roman|UseMBCS=T|IsBOC=T|SheetStyle=9|BorderOn=T|SheetNumberSpaceSize=12|AreaColor=16317695|SnapGridOn=T|SnapGridSize=10|VisibleGridOn=T|VisibleGridSize=10|CustomX=18000|CustomY=18000|UseCustomSheet=T|ReferenceZonesOn=T|Display_Unit=0|CompCount=1|LibRef0=DUAL|CompDescr0=Two-part gate|PartCount0=3");
    let mut data = rec("|RECORD=1|LIBREFERENCE=DUAL|COMPONENTDESCRIPTION=Two-part gate|PARTCOUNT=3|DISPLAYMODECOUNT=1|OWNERPARTID=-1|CURRENTPARTID=1|LIBRARYPATH=*|SOURCELIBRARYNAME=Dual.SchLib|AREACOLOR=11599871|COLOR=128");
    data.extend(bin_pin(1, "IN", "1", 0x3a, 10, -10, 0));
    data.extend(bin_pin(1, "OUT", "2", 0x38, 10, 10, 0));
    data.extend(bin_pin(2, "IN", "3", 0x3a, 10, -10, 0));
    data.extend(bin_pin(2, "OUT", "4", 0x38, 10, 10, 0));
    data.extend(rec("|RECORD=14|OWNERPARTID=1|LOCATION.X=-10|LOCATION.Y=-6|CORNER.X=10|CORNER.Y=6|COLOR=128|AREACOLOR=11599871|ISSOLID=T"));
    data.extend(rec("|RECORD=14|OWNERPARTID=2|LOCATION.X=-10|LOCATION.Y=-6|CORNER.X=10|CORNER.Y=6|COLOR=128|AREACOLOR=11599871|ISSOLID=T"));
    data.extend(rec("|RECORD=34|OWNERPARTID=-1|LOCATION.X=-10|LOCATION.Y=8|COLOR=8388608|FONTID=1|TEXT=U?|NAME=Designator"));
    data.extend(rec("|RECORD=41|INDEXINSHEET=-1|OWNERPARTID=-1|LOCATION.X=-5|LOCATION.Y=-15|COLOR=8388608|FONTID=1|TEXT=*|NAME=Comment|UNIQUEID=ESDUALCM"));
    let mut c = mem_cfb()?;
    for (name, d) in [
        ("/FileHeader", header),
        ("/Storage", rec("|HEADER=Icon storage|Weight=0")),
        ("/DUAL/Data", data),
    ] {
        if let Some((dir, _)) = name.rsplit_once('/') {
            if !dir.is_empty() && !c.exists(dir) {
                c.create_storage(dir)?;
            }
        }
        c.create_stream(name)?.write_all(&d)?;
    }
    c.flush()?;
    std::fs::write(path, c.into_inner().into_inner())
}

/// Synthetic PcbLib (R5): one footprint `R0603` (two 35 × 35 mil SMD pads at ±30 mil, a silkscreen line) with its
/// parameters, the library stack in `Library/Data` – the layout of the reference tool's PcbLib files (see `pcblib`).
pub fn write_sample_pcblib(path: &Path) -> std::io::Result<()> {
    std::fs::write(path, sample_pcblib_bytes()?)
}

/// A second synthetic library with ONE other footprint, `R0805` (QUEUE Q-096: Change Component Footprint needs a
/// footprint the sample board does not hold): pads 1 / 2 at ∓40 mil, 45 × 50 mil.
pub fn write_sample_0805_pcblib(path: &Path) -> std::io::Result<()> {
    std::fs::write(
        path,
        lib_bytes(
            "R0805",
            40.0,
            (45.0, 50.0),
            70.0,
            35.0,
            b"ESSAM805",
            "Resistor 0805",
        )?,
    )
}

/// Model id / file name of the embedded STEP model of `SampleBody.PcbLib` (footprint `C0603M`).
pub const SAMPLE_MODEL_ID: &str = "{5A3D0A11-0000-4000-8000-53414D504C45}";
const SAMPLE_MODEL_NAME: &str = "sample_box.step";
/// The model itself: a 1.6 × 0.8 × 0.45 mm box written by this project's own STEP writer (tr-3d `synth::box_part`).
pub const SAMPLE_MODEL_STEP: &str = include_str!("sample_box.step");

/// A third synthetic library (QUEUE Q-096 phase 5: 3D bodies and vias of a library footprint), three footprints in
/// the record forms of the reference tool's libraries:
/// * `R0603B` – the pads and the silkscreen line of `R0603`, ONE via (through, 24 / 12 mil, 45 mil above the
///   origin – a library via has no net and no component), an extruded body (80 × 40 mil, 0 … 18 mil) and a
///   cylinder body;
/// * `C0603M` – the same pads with a 3D body that names an embedded STEP model: `Library/Models/Data` holds its
///   record (`MODELSOURCE | ID | ROTX | ROTY | ROTZ | DZ | CHECKSUM | NAME`), `Library/Models/0` the zlib-packed
///   STEP text, `Library/ModelsNoEmbed` is empty – what the corpus libraries with models have;
/// * `R0603V` – the same pads with ONE body in the older record form (outline in `VX<n>` / `VY<n>` keys, no
///   `MODEL.*` keys): the body a board does not take over, so the note about left-out bodies has a case;
/// * `R0603A` – the same pads with an older-form body whose corners are 10 mil arcs (QUEUE Q-321).
///
/// Like `Sample0805.PcbLib` it is written beside the sample project, not into it.
pub fn write_sample_body_pcblib(path: &Path) -> std::io::Result<()> {
    use crate::pcblib::{
        new_outline_body, new_rounded_outline_body, new_simple_body, new_step_body, LibBody,
    };
    use tr_model::units::mil;
    let pads_and_silk = || {
        let mut data = Vec::new();
        data.extend(sample_pad(
            "1", 1, -30.0, 0.0, 35.0, 35.0, 0.0, 0xffff, 0xffff,
        ));
        data.extend(sample_pad(
            "2", 1, 30.0, 0.0, 35.0, 35.0, 0.0, 0xffff, 0xffff,
        ));
        // 0.15 mm wide (5.9055 mil): half of it is between two file units, as with most line widths of real
        // libraries – the strings of a part placed from this library must still land on the file grid (Q-148)
        let mut silk = prim_head(33, 0xffff, 0xffff);
        for v in [-55.0, 25.0, 55.0, 25.0, 5.9055] {
            silk.extend(mil4(v));
        }
        silk.extend([0u8; 16]);
        data.extend(bin_rec(4, &silk));
        data
    };
    // R0603B
    let mut a = pads_and_silk();
    a.extend(sample_via(0.0, 45.0, 24.0, 12.0));
    a.extend(new_simple_body(&LibBody {
        rect: (mil(-40.0), mil(-20.0), mil(40.0), mil(20.0)),
        standoff: 0,
        overall: mil(18.0),
        colour: 0x202020,
        cylinder: false,
    }));
    a.extend(new_simple_body(&LibBody {
        rect: (mil(-20.0), mil(-10.0), mil(20.0), mil(10.0)),
        standoff: mil(18.0),
        overall: mil(38.0),
        colour: 0x4040c0,
        cylinder: true,
    }));
    // C0603M
    let checksum = crate::model_checksum::model_checksum(SAMPLE_MODEL_STEP.as_bytes());
    let mut b = pads_and_silk();
    b.extend(new_step_body(
        (mil(-32.0), mil(-16.0), mil(32.0), mil(16.0)),
        SAMPLE_MODEL_ID,
        checksum,
        SAMPLE_MODEL_NAME,
    ));
    // R0603V
    let mut v = pads_and_silk();
    v.extend(new_outline_body(
        (mil(-40.0), mil(-20.0), mil(40.0), mil(20.0)),
        0,
        mil(18.0),
    ));
    // R0603A
    let mut w = pads_and_silk();
    w.extend(new_rounded_outline_body(
        (mil(-40.0), mil(-20.0), mil(40.0), mil(20.0)),
        mil(10.0),
        0,
        mil(18.0),
    ));
    let model = format!(
        "|MODELSOURCE=Undefined|ID={SAMPLE_MODEL_ID}|ROTX=0.000|ROTY=0.000|ROTZ=0.000|DZ=0|CHECKSUM={checksum}|NAME={SAMPLE_MODEL_NAME}"
    );
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(SAMPLE_MODEL_STEP.as_bytes(), 6);
    std::fs::write(
        path,
        lib_bytes_of(
            &[
                ("R0603B", a, 6, "Resistor 0603 with a via and bodies"),
                ("C0603M", b, 4, "Capacitor 0603 with a STEP model"),
                (
                    "R0603V",
                    v,
                    4,
                    "Resistor 0603 with a body in the older record form",
                ),
                (
                    "R0603A",
                    w,
                    4,
                    "Resistor 0603 with an older-form body with arcs",
                ),
            ],
            b"ESSAMBDY",
            &[(model, packed)],
        )?,
    )
}

fn sample_pcblib_bytes() -> std::io::Result<Vec<u8>> {
    lib_bytes(
        "R0603",
        30.0,
        (35.0, 35.0),
        55.0,
        25.0,
        b"ESSAMPLE",
        "Resistor 0603",
    )
}

fn lib_bytes(
    name: &str,
    pitch: f64,
    pad: (f64, f64),
    silk_x: f64,
    silk_y: f64,
    id: &[u8; 8],
    description: &str,
) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    data.extend(sample_pad(
        "1", 1, -pitch, 0.0, pad.0, pad.1, 0.0, 0xffff, 0xffff,
    ));
    data.extend(sample_pad(
        "2", 1, pitch, 0.0, pad.0, pad.1, 0.0, 0xffff, 0xffff,
    ));
    let mut silk = prim_head(33, 0xffff, 0xffff);
    for v in [-silk_x, silk_y, silk_x, silk_y, 5.0] {
        silk.extend(mil4(v));
    }
    silk.extend([0u8; 16]);
    data.extend(bin_rec(4, &silk));
    lib_bytes_of(&[(name, data, 3, description)], id, &[])
}

/// A synthetic PcbLib of `footprints` (name, primitive records, record count, description) and embedded `models`
/// (`Library/Models/Data` record text, packed data).
pub(crate) fn lib_bytes_of(
    footprints: &[(&str, Vec<u8>, u32, &str)],
    id: &[u8; 8],
    models: &[(String, Vec<u8>)],
) -> std::io::Result<Vec<u8>> {
    // RefEDA (oracle R20261102T2207): a library record with only the used layers loads with 0 footprints – the same
    // full legacy layer table as a board, the footprint list after the record, FileHeader and per-storage Header
    // streams (= primitive count) like the corpus libraries
    let lib = format!(
        "|KIND=Protel_Advanced_PCB_Library|VERSION=3.00{}|ORIGINX=0mil|ORIGINY=0mil",
        legacy_layer_table_2layer()
    );
    let mut c = mem_cfb()?;
    // u32 length + Pascal "PCB 6.0 Binary Library File", f64 5.01, u32 8 + Pascal 8-letter id (corpus layout)
    let mut fh = 27u32.to_le_bytes().to_vec();
    fh.push(27);
    fh.extend(b"PCB 6.0 Binary Library File");
    fh.extend(5.01f64.to_le_bytes());
    fh.extend(8u32.to_le_bytes());
    fh.push(8);
    fh.extend(id);
    c.create_stream("/FileHeader")?.write_all(&fh)?;
    c.create_storage("/Library")?;
    c.create_stream("/Library/Header")?
        .write_all(&1u32.to_le_bytes())?;
    let mut libdata = text_rec(&lib);
    // footprint list: count, then u32 len + Pascal name each
    libdata.extend((footprints.len() as u32).to_le_bytes());
    for (name, _, _, _) in footprints {
        libdata.extend(((name.len() + 1) as u32).to_le_bytes());
        libdata.push(name.len() as u8);
        libdata.extend(name.as_bytes());
    }
    c.create_stream("/Library/Data")?.write_all(&libdata)?;
    if !models.is_empty() {
        c.create_storage("/Library/Models")?;
        let mut d = Vec::new();
        for (k, (record, packed)) in models.iter().enumerate() {
            d.extend(text_rec(record));
            c.create_stream(format!("/Library/Models/{k}"))?
                .write_all(packed)?;
        }
        c.create_stream("/Library/Models/Data")?.write_all(&d)?;
        c.create_stream("/Library/Models/Header")?
            .write_all(&(models.len() as u32).to_le_bytes())?;
        c.create_storage("/Library/ModelsNoEmbed")?;
        c.create_stream("/Library/ModelsNoEmbed/Data")?
            .write_all(&[])?;
        c.create_stream("/Library/ModelsNoEmbed/Header")?
            .write_all(&0u32.to_le_bytes())?;
    }
    for (name, records, n, description) in footprints {
        let mut data = Vec::new();
        data.extend(((name.len() + 1) as u32).to_le_bytes());
        data.push(name.len() as u8);
        data.extend(name.as_bytes());
        data.extend_from_slice(records);
        c.create_storage(format!("/{name}"))?;
        c.create_stream(format!("/{name}/Header"))?
            .write_all(&n.to_le_bytes())?; // the footprint's primitive count
        c.create_stream(format!("/{name}/Data"))?.write_all(&data)?;
        c.create_stream(format!("/{name}/Parameters"))?
            .write_all(&text_rec(&format!(
                "|PATTERN={name}|HEIGHT=20mil|DESCRIPTION={description}|ITEMGUID=|REVISIONGUID="
            )))?;
        c.create_stream(format!("/{name}/WideStrings"))?
            .write_all(&[1, 0, 0, 0, 0])?;
    }
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

/// Synthetic IntLib (R5): the sample SchLib and PcbLib packed the way the reference tool packs them
/// (`SchLib/0.schlib`, `PCBLib/0.pcblib` = marker byte 2 + zlib stream).
pub fn write_sample_intlib(path: &Path) -> std::io::Result<()> {
    // packed from memory: the earlier version wrote both libraries into a temporary `<name>.parts` folder and removed it
    // again – on Windows a just-written file can still be held (e.g. by a virus scanner), so remove_dir_all may fail and
    // `--write-sample` would stop before Demo.PrjPcb (suspected cause of the CI install-test stop, UNPROVEN).
    let pack = |raw: Vec<u8>| -> Vec<u8> {
        let mut v = vec![2u8];
        v.extend(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        v
    };
    let (sch, pcb) = (pack(sample_schlib_bytes()?), pack(sample_pcblib_bytes()?));
    let mut c = cfb::create(path)?;
    c.create_storage("/SchLib")?;
    c.create_stream("/SchLib/0.schlib")?.write_all(&sch)?;
    c.create_storage("/PCBLib")?;
    c.create_stream("/PCBLib/0.pcblib")?.write_all(&pcb)?;
    c.create_stream("/Version.Txt")?
        .write_all(&[0, 2, 0, 0, 0])?;
    c.flush()
}

/// Synthetic OutJob (R4): Gerber X2, Pick Place, BOM, a test point report, a schematic print and a STEP export
/// (not generated by the engine yet), one output disabled. Gerber / Pick Place / BOM are assigned to a Folder Structure
/// medium whose naming puts them into `OUTING_Demo_Rev_<Revision>/Demo_<type>/Demo_<output name>.<ext>` (project
/// parameter Revision); Pick Place carries a P&P setup with the Comment and Footprint columns shown.
pub fn write_sample_outjob(path: &Path) -> std::io::Result<()> {
    let t = "[OutputJobFile]\r\nVersion=1.0\r\n\r\n[OutputGroup1]\r\nName=Demo.OutJob\r\n\
OutputType1=Gerber X2\r\nOutputName1=Gerber X2 Files\r\nOutputDocumentPath1=\r\nOutputVariantName1=\r\nOutputEnabled1=1\r\nOutputDefault1=0\r\n\
OutputType2=Pick Place\r\nOutputName2=Generates pick and place files\r\nOutputDocumentPath2=\r\nOutputVariantName2=\r\nOutputEnabled2=1\r\nOutputDefault2=0\r\n\
Configuration2_Name1=OutputConfigurationParameter1\r\nConfiguration2_Item1=Record=PickPlaceView|Units=Metric|GenerateCSVFormat=True|GenerateTextFormat=True|ShowUnits=True|Separator=.|ExcludeFilterParam=True|IncludeVariations=False|IncludeStandardNoBOM=False|Filter= |FilterActive=False|YFlip=False|DifferentFootprints=False|\
Column#1=Name:Designator,Fixed:True,Metric:False,Visible:True,Sort:None,Position:0|Column#2=Name:Comment,Fixed:True,Metric:False,Visible:True,Sort:None,Position:1|\
Column#3=Name:Layer,Fixed:True,Metric:False,Visible:True,Sort:None,Position:6|Column#4=Name:Footprint,Fixed:True,Metric:False,Visible:True,Sort:None,Position:2|\
Column#5=Name:Center-X,Fixed:True,Metric:True,Visible:True,Sort:None,Position:4|Column#6=Name:Center-Y,Fixed:True,Metric:True,Visible:True,Sort:None,Position:5|\
Column#7=Name:Rotation,Fixed:True,Metric:False,Visible:True,Sort:None,Position:7|Column#8=Name:Ref-X,Fixed:True,Metric:True,Visible:False,Sort:None,Position:11\r\n\
OutputType3=BOM_PartType\r\nOutputName3=Bill of Materials\r\nOutputDocumentPath3=\r\nOutputVariantName3=\r\nOutputEnabled3=1\r\nOutputDefault3=0\r\n\
OutputType4=Test Points For Assembly\r\nOutputName4=Test Point Report\r\nOutputDocumentPath4=\r\nOutputVariantName4=\r\nOutputEnabled4=0\r\nOutputDefault4=0\r\n\
OutputType5=Schematic Print\r\nOutputName5=Schematic Prints\r\nOutputDocumentPath5=[Project Physical Documents]\r\nOutputVariantName5=\r\nOutputEnabled5=1\r\nOutputDefault5=0\r\n\
OutputType6=ExportSTEP\r\nOutputName6=Export STEP\r\nOutputDocumentPath6=\r\nOutputVariantName6=\r\nOutputEnabled6=1\r\nOutputDefault6=0\r\n\
OutputMedium1=Folder Structure\r\nOutputMedium1_Type=GeneratedFiles\r\nOutputEnabled1_OutputMedium1=1\r\nOutputEnabled2_OutputMedium1=2\r\nOutputEnabled3_OutputMedium1=3\r\n\r\n[PublishSettings]\r\n\
OutputPathMedia1=='OUTING_'+ProjectName+'_Rev_'+Revision\r\nOutputPathOutputer1=[Output Custom]\r\nOutputPathOutputerValue1==ProjectName+'_'+OutputType\r\n\
OutputFileNameMulti1==ProjectName+'_'+OutputName\r\nUseOutputNameForMulti1=0\r\n";
    std::fs::write(path, t)
}

/// LGEO probe P1 (R20261105T0308): 70 × 70 mm board, one GND polygon on TOP over a 50 × 50 mm zone (10..60 mm), no
/// other copper, no stored fill; `neck` = Remove necks 5 mil. `closed = false` leaves out the closing vertex – RefEDA
/// then drops the LAST listed vertex (it always treats it as the closing one) and pours a triangle.
pub fn write_probe_p1(path: &Path, neck: bool, closed: bool) -> std::io::Result<()> {
    write_probe_p1_rules(path, neck, closed, &[])
}

/// A Design Rule Checker options record in the reference's key order (synthetic values): every rule type this
/// version checks is ticked for Batch (plus two numbers no version names, 64 and 67, as reference files have), the
/// Online list is the usual one. Report Dead Copper is off (Q-074): the sample board's GND_BOTTOM pour touches no
/// GND copper and would be listed as dead copper by every run – the scripts tick the option where they want it.
pub fn drc_options_record() -> String {
    "|RECORD=DesignRuleCheckerOptions|DOMAKEDRCFILE=TRUE|DOMAKEDRCERRORLIST=TRUE|DOSUBNETDETAILS=TRUE|REPORTFILENAME=|EXTERNALNETLISTFILENAME=|CHECKEXTERNALNETLIST=FALSE|MAXVIOLATIONCOUNT=500|REPORTDRILLEDSMTPADS=TRUE|REPORTINVALIDMULTILAYERPADS=TRUE|RULESETTOCHECK=0,1,2,3,4,5,7,9,11,15,16,18,19,21,22,23,24,26,42,45,46,47,50,51,52,53,54,55,56,60,62,63,64,67|ONLINERULESETTOCHECK=0,1,2,3,4,5,9,11,15,17,18,22,23,24,45,46,47,50,51,55,60,62|INTERNALPLANEWARNINGS=TRUE|VERIFYSHORTINGCOPPER=TRUE|REPORTBROKENPLANES=TRUE|REPORTDEADCOPPER=FALSE|DEADCOPPERMINAREA=10000000000.000000|REPORTSTARVEDTHERMALS=TRUE|MINSTARVEDCOPPERPERCENT=50|REPORTSTRADLINGHOLES=FALSE|REPORTHOLESINVOIDS=FALSE".to_string()
}

/// The Design Rule Checker options record of a NEW board of the reference tool, copied value for value from the
/// measured RefEDA 26 boards (Q-276, Q-213 G4: all 38 boards of `tests-local/refeda-session` carry exactly this
/// record). Unlike [`drc_options_record`] (the sample board's, Report Dead Copper off – Q-074) it is what
/// [`crate::blank::blank_pcbdoc_bytes`] writes for every new board.
pub fn blank_drc_options_record() -> String {
    "|RECORD=DesignRuleCheckerOptions|DOMAKEDRCFILE=TRUE|DOMAKEDRCERRORLIST=TRUE|DOSUBNETDETAILS=TRUE|REPORTFILENAME=|EXTERNALNETLISTFILENAME=|CHECKEXTERNALNETLIST=FALSE|MAXVIOLATIONCOUNT=500|REPORTDRILLEDSMTPADS=TRUE|REPORTINVALIDMULTILAYERPADS=TRUE|RULESETTOCHECK=0,1,2,3,4,5,7,15,16,18,19,21,22,23,26,42,45,46,47,50,52,53,54,55,56,60,62,63,64,67,68,69|ONLINERULESETTOCHECK=0,1,2,3,4,5,9,11,15,17,18,22,23,24,45,46,47,50,51,55,60,62,67,68|INTERNALPLANEWARNINGS=TRUE|VERIFYSHORTINGCOPPER=TRUE|REPORTBROKENPLANES=TRUE|REPORTDEADCOPPER=TRUE|DEADCOPPERMINAREA=10000000000.000000|REPORTSTARVEDTHERMALS=TRUE|MINSTARVEDCOPPERPERCENT=50|REPORTSTRADLINGHOLES=FALSE|REPORTHOLESINVOIDS=FALSE".to_string()
}

/// Number of records of [`sample_rules`].
pub const SAMPLE_RULES: usize = 7;

/// Number of records of [`default_rules`].
pub const DEFAULT_RULES: usize = 6;

/// The design rules of the sample board (Q-041 phase 6) as `Rules6` records in the reference's key order, synthetic
/// values: Clearance, Width_GND above Width, Routing Via Style, Hole Size, Short-Circuit, Un-Routed Net. The values
/// are the model's defaults (10 mil clearance and width, 50 / 28 mil via), so the board behaves as it did without
/// rules, and nothing on the board violates them.
pub fn sample_rules() -> Vec<u8> {
    rule_set(true)
}

/// The design rules a new board starts with (Q-114, Projects › Add New to Project › PCB): the six catch-all rules of
/// the sample board – Clearance 10 mil, Width 10 / 10 / 10 mil, Routing Via Style 50 / 28 mil, Hole Size,
/// Short-Circuit, Un-Routed Net – without the sample's own Width_GND. The values are OUR defaults; which rules and
/// values the reference gives a new board is UNVERIFIED.
pub fn default_rules() -> Vec<u8> {
    rule_set(false)
}

fn rule_set(sample: bool) -> Vec<u8> {
    let head = |kind: &str, net_scope: &str, scope1: &str, name: &str, priority: u32, uid: &str| {
        format!(
            "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE={net_scope}|LAYERKIND=SameLayer|SCOPE1EXPRESSION={scope1}|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={priority}|COMMENT=|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE"
        )
    };
    let any = "AnyNet";
    let mut recs: Vec<(u16, String)> = vec![(
        0,
        head("Clearance", "DifferentNets", "All", "Clearance", 1, "SAMPLECL")
            + "|GAP=10mil|GENERICCLEARANCE=10mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES=",
    )];
    if sample {
        recs.push((
            2,
            head("Width", any, "InNet('GND')", "Width_GND", 1, "SAMPLEWG")
                + "|MAXLIMIT=20mil|MINLIMIT=10mil|PREFEREDWIDTH=10mil",
        ));
    }
    recs.extend([
        (
            2,
            head("Width", any, "All", "Width", if sample { 2 } else { 1 }, "SAMPLEWA")
                + "|MAXLIMIT=10mil|MINLIMIT=10mil|PREFEREDWIDTH=10mil",
        ),
        (
            11,
            head("RoutingVias", any, "All", "RoutingVias", 1, "SAMPLERV")
                + "|HOLEWIDTH=28mil|WIDTH=50mil|VIASTYLE=Through Hole|MINHOLEWIDTH=10mil|MINWIDTH=20mil|MAXHOLEWIDTH=30mil|MAXWIDTH=60mil",
        ),
        (
            42,
            head("HoleSize", any, "All", "HoleSize", 1, "SAMPLEHS")
                + "|ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=1mil|MAXPERCENT=80.0|MINPERCENT=20.0",
        ),
        (
            15,
            head("ShortCircuit", any, "All", "ShortCircuit", 1, "SAMPLESC") + "|ALLOWED=FALSE",
        ),
        (
            16,
            head("UnRoutedNet", any, "All", "UnRoutedNet", 1, "SAMPLEUN")
                + "|CHECKBADCONNECTIONS=TRUE",
        ),
    ]);
    debug_assert_eq!(
        recs.len(),
        if sample { SAMPLE_RULES } else { DEFAULT_RULES }
    );
    recs.iter().flat_map(|(k, t)| rule_rec(*k, t)).collect()
}

/// Rules6 record: 2-byte rule type id (RefEDA's own export: 0x14 = PolygonConnect, 0x02 = Width) + u32 length +
/// the text parameters (NUL-terminated), as RefEDA writes it (checked on a RefEDA-saved synthetic board, R20261105T2309).
pub fn rule_rec(kind: u16, props: &str) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    let mut t = props.as_bytes().to_vec();
    t.push(0);
    out.extend((t.len() as u32).to_le_bytes());
    out.extend(t);
    out
}

/// RefEDA's polygon connect rule record text (key order of its own export) – `angle` 90 or 45, values in mil.
pub fn polygon_connect_rule(
    style: &str,
    conductor_mil: f64,
    entries: u8,
    angle: u16,
    gap_mil: f64,
) -> String {
    format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=PolygonConnect|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME=PolygonConnect|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=PROBEPC1|DEFINEDBYLOGICALDOCUMENT=FALSE|CONNECTSTYLE={style}|RELIEFCONDUCTORWIDTH={conductor_mil}mil|RELIEFENTRIES={entries}|POLYGONRELIEFANGLE={angle} Angle|AIRGAPWIDTH={gap_mil}mil"
    )
}

/// RefEDA's clearance rule record text (key order of its own export), all / all, different nets, `gap_mil` in mil.
pub fn clearance_rule(gap_mil: f64) -> String {
    format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=Clearance|NETSCOPE=DifferentNets|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME=Clearance|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=PROBECL1|DEFINEDBYLOGICALDOCUMENT=FALSE|GAP={gap_mil:.4}mil|GENERICCLEARANCE={gap_mil:.4}mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES="
    )
}

/// [`write_probe_p1`] plus a Rules6 stream with the given records (`(type id, text)`, see [`rule_rec`]); RefEDA adds
/// its default rules for every kind that is missing. Used for the LGEO relief probes (L3b: conductor width 0).
pub fn write_probe_p1_rules(
    path: &Path,
    neck: bool,
    closed: bool,
    rules: &[(u16, String)],
) -> std::io::Result<()> {
    let (lo, hi) = (10.0, 60.0);
    let mut outline = vec![(lo, lo), (hi, lo), (hi, hi), (lo, hi)];
    if closed {
        outline.push((lo, lo));
    }
    write_probe_outline(path, if neck { Some(5.0) } else { None }, &outline, rules)
}

/// The probe-P1 board (70 × 70 mm, 2 layers, net GND) with one Solid GND polygon on TOP whose outline is `outline`
/// (mm, as listed – repeat the first vertex to close it, RefEDA treats the last vertex as the closing one), Remove
/// necks `neck_mil` (None = off) and the given Rules6 records. LGEO probes P1c (bridge / notch outlines).
pub fn write_probe_outline(
    path: &Path,
    neck_mil: Option<f64>,
    outline: &[(f64, f64)],
    rules: &[(u16, String)],
) -> std::io::Result<()> {
    let m = |mm: f64| mm / 0.0254;
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1={a:.4}mil|VY1=0mil|KIND2=0|VX2={a:.4}mil|VY2={a:.4}mil|KIND3=0|VX3=0mil|VY3={a:.4}mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer(), a = m(70.0));
    write_probe_board_text(path, &board, neck_mil, outline, rules)
}

/// [`write_probe_outline`] with a custom BOARD outline (mm, listed as stored – repeat the first vertex to close):
/// LGEO probe P3, a slit drawn as a double line in the board outline itself.
pub fn write_probe_board(
    path: &Path,
    board_outline: &[(f64, f64)],
    neck_mil: Option<f64>,
    outline: &[(f64, f64)],
    rules: &[(u16, String)],
) -> std::io::Result<()> {
    let m = |mm: f64| mm / 0.0254;
    let verts: String = board_outline
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| format!("|KIND{i}=0|VX{i}={:.4}mil|VY{i}={:.4}mil", m(x), m(y)))
        .collect();
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil{verts}", legacy_layer_table_2layer());
    write_probe_board_text(path, &board, neck_mil, outline, rules)
}

fn write_probe_board_text(
    path: &Path,
    board: &str,
    neck_mil: Option<f64>,
    outline: &[(f64, f64)],
    rules: &[(u16, String)],
) -> std::io::Result<()> {
    let m = |mm: f64| mm / 0.0254;
    let nets = text_rec("|NAME=GND");
    let neckp = match neck_mil {
        Some(w) => format!("|REMOVENECKS=TRUE|NECKWIDTHTHRESHOLD={w}mil"),
        None => "|REMOVENECKS=FALSE|NECKWIDTHTHRESHOLD=5mil".to_string(),
    };
    let verts: String = outline
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| format!("|KIND{i}=0|VX{i}={:.4}mil|VY{i}={:.4}mil", m(x), m(y)))
        .collect();
    let poly = text_rec(&format!(
        "|LAYER=TOP|NET=0|NAME=GND_TOP|POLYGONTYPE=Polygon|REMOVEISLANDSBYAREA=FALSE|HATCHSTYLE=Solid|POURINDEX=0|POUROVER=FALSE|REMOVEDEAD=FALSE|ARCRESOLUTION=0.5mil{neckp}{verts}"
    ));
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (name, data) in [
        ("/Board6/Data", text_rec(board)),
        ("/Polygons6/Data", poly),
        ("/Nets6/Data", nets),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&1u32.to_le_bytes())?;
        c.create_stream(name)?.write_all(&data)?;
    }
    if !rules.is_empty() {
        c.create_storage("/Rules6")?;
        c.create_stream("/Rules6/Header")?
            .write_all(&(rules.len() as u32).to_le_bytes())?;
        let data: Vec<u8> = rules.iter().flat_map(|(k, t)| rule_rec(*k, t)).collect();
        c.create_stream("/Rules6/Data")?.write_all(&data)?;
    }
    c.flush()
}

/// LGEO probe P4 (R20261105T0308): the P1 board (closed square GND pour on Top, no neck removal) plus net SIG and a
/// FLAT region of SIG on Top – three collinear vertices (20, 35) → (50, 35) → (35, 35) mm, zero area – across the
/// pour. Question: is the flat region an obstacle for the pour? `flat = false` = control: the same region 1 mm tall
/// (20..50 × 35..36 mm). `cutout = true` = LGEO probe P3: the same region as a BOARD CUT-OUT (KIND=3, multi-layer,
/// no net) instead of a SIG copper region.
pub fn write_probe_p4(path: &Path, flat: bool, cutout: bool) -> std::io::Result<()> {
    let m = |mm: f64| mm / 0.0254;
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1={a:.4}mil|VY1=0mil|KIND2=0|VX2={a:.4}mil|VY2={a:.4}mil|KIND3=0|VX3=0mil|VY3={a:.4}mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer(), a = m(70.0));
    let nets = [text_rec("|NAME=GND"), text_rec("|NAME=SIG")].concat();
    let (lo, hi) = (m(10.0), m(60.0));
    let poly = text_rec(&format!(
        "|LAYER=TOP|NET=0|NAME=GND_TOP|POLYGONTYPE=Polygon|REMOVEISLANDSBYAREA=FALSE|HATCHSTYLE=Solid|POURINDEX=0|POUROVER=FALSE|REMOVEDEAD=FALSE|ARCRESOLUTION=0.5mil|REMOVENECKS=FALSE|NECKWIDTHTHRESHOLD=5mil|KIND0=0|VX0={lo:.4}mil|VY0={lo:.4}mil|KIND1=0|VX1={hi:.4}mil|VY1={lo:.4}mil|KIND2=0|VX2={hi:.4}mil|VY2={hi:.4}mil|KIND3=0|VX3={lo:.4}mil|VY3={hi:.4}mil|KIND4=0|VX4={lo:.4}mil|VY4={lo:.4}mil"
    ));
    let ring: Vec<(f64, f64)> = if flat {
        vec![(m(20.0), m(35.0)), (m(50.0), m(35.0)), (m(35.0), m(35.0))]
    } else {
        vec![
            (m(20.0), m(35.0)),
            (m(50.0), m(35.0)),
            (m(50.0), m(36.0)),
            (m(20.0), m(36.0)),
        ]
    };
    let mut b = vec![if cutout { 74u8 } else { 1 }];
    b.extend(0x000cu16.to_le_bytes());
    // net 1 (SIG) or none for the cut-out, no polygon, no component
    let net: [u8; 2] = if cutout { [0xff, 0xff] } else { [1, 0] };
    b.extend(net);
    b.extend([
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0,
    ]);
    let props: &[u8] = if cutout {
        b"V7_LAYER=MULTILAYER|NAME= |KIND=3|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0"
    } else {
        b"V7_LAYER=TOP|NAME= |KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0"
    };
    b.extend((props.len() as u32).to_le_bytes());
    b.extend(props);
    b.extend((ring.len() as u32).to_le_bytes());
    for (x, y) in ring {
        b.extend((x * 10000.0f64).to_le_bytes());
        b.extend((y * 10000.0f64).to_le_bytes());
    }
    let region = bin_rec(11, &b);
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (name, data, n) in [
        ("/Board6/Data", text_rec(&board), 1u32),
        ("/Polygons6/Data", poly, 1),
        ("/Regions6/Data", region, 1),
        ("/Nets6/Data", nets, 2),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&n.to_le_bytes())?;
        c.create_stream(name)?.write_all(&data)?;
    }
    c.flush()
}

/// Number of rule records of [`write_violations_pcbdoc`].
pub const VIOLATIONS_RULES: usize = 14;

/// `Violations/Violations.PrjPcb` + `Violations.PcbDoc` under `dir` (Q-041): a project of its own in a subfolder
/// of the sample folder, whose one board breaks every rule type the Design Rule Checker checks. Returns the project
/// path.
pub fn write_violations_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Violations");
    std::fs::create_dir_all(dir)?;
    write_violations_pcbdoc(&dir.join("Violations.PcbDoc"))?;
    let prj = dir.join("Violations.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Violations.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// Synthetic 2-layer board (40 × 30 mm, the sample board's outline and stack-up) with one deliberate violation of
/// every check of the Design Rule Checker, each in its own place (mil, from the lower left corner):
/// clearance (SIG / GND tracks 6 mil apart at y 100), short (tracks of A and B cross at 600, 100), board edge (a
/// track 5 mil from the lower edge), width (4 mil track), routing layers (a track on the bottom layer), hole to hole
/// (two vias, holes 7 mil apart), annular ring (3 mil), via style (80 mil via), hole size (120 mil hole),
/// un-routed net (OPEN, two free pads), height + un-connected pin (U1), a polygon that was never poured, a pad 2 mil
/// from a keep-out track, a pour whose stored copper has a 4 mil neck (minimum 8 mil), and a thermal relief that
/// keeps one spoke of four when its polygon is poured (tracks of net CUT around the pad).
/// Self-consistent with this crate's reader – not a proof of RefEDA compatibility.
pub fn write_violations_pcbdoc(path: &Path) -> std::io::Result<()> {
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1574.8031mil|VY1=0mil|KIND2=0|VX2=1574.8031mil|VY2=1181.1024mil|KIND3=0|VX3=0mil|VY3=1181.1024mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer());
    const NETS: [&str; 14] = [
        "GND", "SIG", "A", "B", "EDGE", "THIN", "LOW", "HOLES", "RING", "BIGVIA", "OPEN", "KEEP",
        "CUT", "BIGHOLE",
    ];
    let net = |name: &str| NETS.iter().position(|n| *n == name).unwrap() as u16;
    let nets: Vec<u8> = NETS
        .iter()
        .flat_map(|n| text_rec(&format!("|NAME={n}")))
        .collect();
    let comps = text_rec(
        "|LAYER=TOP|X=150mil|Y=450mil|PATTERN=TALL|ROTATION= 0.0|SOURCEDESIGNATOR=U1|HEIGHT=2000mil|NAMEON=TRUE|COMMENTON=FALSE|SOURCEDESCRIPTION=Tall part|SOURCELIBREFERENCE=TALL",
    );
    const NONE: u16 = 0xffff;
    let track = |layer: u8, flags: u16, n: u16, x1: f64, y1: f64, x2: f64, y2: f64, w: f64| {
        let mut t = prim_head_flags(layer, flags, n, NONE);
        for v in [x1, y1, x2, y2, w] {
            t.extend(mil4(v));
        }
        t.extend([0u8; 16]);
        bin_rec(4, &t)
    };
    let (top, bottom, keepout) = (1u8, 32u8, 56u8);
    let tracks = [
        // clearance: 6 mil between the two edges (rule 10 mil)
        track(top, 0x000c, net("SIG"), 100.0, 100.0, 400.0, 100.0, 10.0),
        track(top, 0x000c, net("GND"), 100.0, 116.0, 400.0, 116.0, 10.0),
        // short: two crossing tracks of different nets
        track(top, 0x000c, net("A"), 500.0, 100.0, 700.0, 100.0, 10.0),
        track(top, 0x000c, net("B"), 600.0, 50.0, 600.0, 150.0, 10.0),
        // board edge: 5 mil from the outline (rule 10 mil)
        track(top, 0x000c, net("EDGE"), 800.0, 10.0, 1000.0, 10.0, 10.0),
        // width: 4 mil (rule 10 … 20 mil)
        track(top, 0x000c, net("THIN"), 1100.0, 100.0, 1300.0, 100.0, 4.0),
        // routing layers: the rule allows the top layer only
        track(bottom, 0x000c, net("LOW"), 100.0, 250.0, 400.0, 250.0, 10.0),
        // keep-out track (keep-out layer + keep-out flag, everything restricted), 2 mil from pad K1
        {
            let mut r = track(keepout, 0x020c, NONE, 650.0, 400.0, 650.0, 500.0, 10.0);
            r[5 + crate::pcbdoc::TRACK_KEEPOUT_MASK] = tr_model::PrimFlags::KEEPOUT_ALL;
            r
        },
        // three sides around the thermal pad T1: the pour's clearance to them cuts three of its four spokes
        track(top, 0x000c, net("CUT"), 1100.0, 800.0, 1100.0, 900.0, 10.0),
        track(top, 0x000c, net("CUT"), 1200.0, 800.0, 1200.0, 900.0, 10.0),
        track(top, 0x000c, net("CUT"), 1100.0, 900.0, 1200.0, 900.0, 10.0),
    ];
    let via = |n: u16, x: f64, y: f64, d: f64, hole: f64| {
        let mut v = prim_head(74, n, NONE);
        for q in [x, y, d, hole] {
            v.extend(mil4(q));
        }
        v.extend([1u8, 32u8]);
        v.extend([0u8; 30]);
        bin_rec(3, &v)
    };
    let vias = [
        // hole to hole: 35 mil between the centres of two 28 mil holes = 7 mil (rule 10 mil)
        via(net("HOLES"), 500.0, 250.0, 40.0, 28.0),
        via(net("HOLES"), 535.0, 250.0, 40.0, 28.0),
        // annular ring 3 mil (rule 5 mil)
        via(net("RING"), 700.0, 250.0, 30.0, 24.0),
        // via style: 80 mil (rule 20 … 60 mil)
        via(net("BIGVIA"), 850.0, 250.0, 80.0, 28.0),
    ];
    let pad = sample_pad;
    let pads = [
        // hole size: 120 mil (rule 10 … 100 mil)
        pad(
            "H1",
            74,
            1050.0,
            250.0,
            160.0,
            160.0,
            120.0,
            net("BIGHOLE"),
            NONE,
        ),
        // un-routed net: two pads, no copper between them
        pad("A", top, 1250.0, 250.0, 30.0, 30.0, 0.0, net("OPEN"), NONE),
        pad("B", top, 1400.0, 250.0, 30.0, 30.0, 0.0, net("OPEN"), NONE),
        // un-connected pin: a component pad without a net
        pad("1", top, 150.0, 450.0, 35.0, 35.0, 0.0, NONE, 0),
        // keep-out: the pad's edge is 2 mil from the keep-out track
        pad("K1", 74, 692.0, 450.0, 70.0, 70.0, 40.0, net("KEEP"), NONE),
        // thermal relief pad of the pour GND_THERMAL
        pad("T1", 74, 1150.0, 850.0, 60.0, 60.0, 30.0, net("GND"), NONE),
    ];
    let rect = |x1: f64, y1: f64, x2: f64, y2: f64| -> String {
        [(x1, y1), (x2, y1), (x2, y2), (x1, y2), (x1, y1)]
            .iter()
            .enumerate()
            .map(|(i, (x, y))| format!("|KIND{i}=0|VX{i}={x}mil|VY{i}={y}mil"))
            .collect()
    };
    let polygon = |layer: &str, name: &str, index: u32, necks: &str, outline: String| {
        text_rec(&format!(
            "|LAYER={layer}|NET=0|NAME={name}|POLYGONTYPE=Polygon|HATCHSTYLE=Solid|POURINDEX={index}|POUROVER=FALSE|REMOVEDEAD=FALSE|ARCRESOLUTION=0.5mil{necks}{outline}"
        ))
    };
    let no_necks = "|REMOVENECKS=FALSE|NECKWIDTHTHRESHOLD=5mil";
    let polys = [
        // 0: stored copper = two blocks joined by a 4 mil bridge, minimum copper width 8 mil
        polygon(
            "BOTTOM",
            "GND_NECK",
            0,
            "|REMOVENECKS=TRUE|NECKWIDTHTHRESHOLD=8mil",
            rect(800.0, 400.0, 1200.0, 560.0),
        ),
        // 1: the pour around T1; its stored copper is a stale strip along the lower edge
        polygon(
            "TOP",
            "GND_THERMAL",
            1,
            no_necks,
            rect(1000.0, 700.0, 1300.0, 1000.0),
        ),
        // 2: never poured (no stored copper)
        polygon(
            "TOP",
            "NOT_POURED",
            2,
            no_necks,
            rect(300.0, 400.0, 500.0, 500.0),
        ),
    ];
    let dumbbell: &[(f64, f64)] = &[
        (820.0, 420.0),
        (960.0, 420.0),
        (960.0, 488.0),
        (1040.0, 488.0),
        (1040.0, 420.0),
        (1180.0, 420.0),
        (1180.0, 540.0),
        (1040.0, 540.0),
        (1040.0, 492.0),
        (960.0, 492.0),
        (960.0, 540.0),
        (820.0, 540.0),
    ];
    let strip: &[(f64, f64)] = &[
        (1010.0, 710.0),
        (1290.0, 710.0),
        (1290.0, 730.0),
        (1010.0, 730.0),
    ];
    let fills = |shape_based: bool| {
        [
            pour_fill((bottom, "BOTTOM"), net("GND"), 0, dumbbell, shape_based),
            pour_fill((top, "TOP"), net("GND"), 1, strip, shape_based),
        ]
        .concat()
    };
    let head = |kind: &str, net_scope: &str, name: &str, uid: &str| {
        format!(
            "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE={net_scope}|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE"
        )
    };
    let any = "AnyNet";
    let layer_ticks: String = (1..=30)
        .map(|n| format!("|MID LAYER {n}_V5=TRUE"))
        .collect();
    let rules: [(u16, String); VIOLATIONS_RULES] = [
        (
            0,
            head("Clearance", "DifferentNets", "Clearance", "VIOLCLEA")
                + "|GAP=10mil|GENERICCLEARANCE=10mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES=",
        ),
        (
            2,
            head("Width", any, "Width", "VIOLWIDT") + "|MAXLIMIT=20mil|MINLIMIT=10mil|PREFEREDWIDTH=10mil",
        ),
        (
            9,
            head("RoutingLayers", any, "RoutingLayers", "VIOLRLAY")
                + "|TOP LAYER_V5=TRUE"
                + &layer_ticks
                + "|BOTTOM LAYER_V5=FALSE",
        ),
        (
            11,
            head("RoutingVias", any, "RoutingVias", "VIOLRVIA")
                + "|HOLEWIDTH=28mil|WIDTH=50mil|VIASTYLE=Through Hole|MINHOLEWIDTH=10mil|MINWIDTH=20mil|MAXHOLEWIDTH=30mil|MAXWIDTH=60mil",
        ),
        (
            15,
            head("ShortCircuit", any, "ShortCircuit", "VIOLSHOR") + "|ALLOWED=FALSE",
        ),
        (
            16,
            head("UnRoutedNet", any, "UnRoutedNet", "VIOLUNRO") + "|CHECKBADCONNECTIONS=TRUE",
        ),
        (
            19,
            head("MinimumAnnularRing", any, "MinimumAnnularRing", "VIOLRING") + "|MINIMUMRING=5mil",
        ),
        (
            20,
            head("PolygonConnect", any, "PolygonConnect", "VIOLPCON")
                + "|CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH=10mil|RELIEFENTRIES=4|POLYGONRELIEFANGLE=90 Angle|AIRGAPWIDTH=10mil",
        ),
        (
            42,
            head("HoleSize", any, "HoleSize", "VIOLHOLE")
                + "|ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=10mil|MAXPERCENT=80.0|MINPERCENT=20.0",
        ),
        (
            45,
            head("UnConnectedPin", any, "UnConnectedPin", "VIOLUPIN"),
        ),
        (
            50,
            head("Height", any, "Height", "VIOLHEIG") + "|MINHEIGHT=0mil|PREFHEIGHT=500mil|MAXHEIGHT=1000mil",
        ),
        (
            52,
            head("HoleToHoleClearance", any, "HoleToHoleClearance", "VIOLHTOH")
                + "|GAP=10mil|ALLOWSTACKEDMICROVIAS=TRUE",
        ),
        (
            62,
            head("UnpouredPolygon", any, "UnpouredPolygon", "VIOLUPOL"),
        ),
        (
            63,
            // only the cell of tracks and the outline has a value: the other kinds are not checked, GAP has no effect
            head("BoardOutlineClearance", "DifferentNets", "BoardOutlineClearance", "VIOLEDGE")
                + "|GAP=0mil|GENERICCLEARANCE=0mil|OBJECTCLEARANCES=ClearanceObj_Track-ClearanceObj_OutlineEdge:100000",
        ),
    ];
    let rules_data: Vec<u8> = rules.iter().flat_map(|(k, t)| rule_rec(*k, t)).collect();
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (name, data, count) in [
        ("/Board6/Data", text_rec(&board), 1u32),
        ("/Polygons6/Data", polys.concat(), polys.len() as u32),
        ("/Regions6/Data", fills(false), 2),
        ("/ShapeBasedRegions6/Data", fills(true), 2),
        ("/Nets6/Data", nets, NETS.len() as u32),
        ("/Components6/Data", comps, 1),
        ("/Tracks6/Data", tracks.concat(), tracks.len() as u32),
        ("/Vias6/Data", vias.concat(), vias.len() as u32),
        ("/Pads6/Data", pads.concat(), pads.len() as u32),
        (
            "/Design Rule Checker Options6/Data",
            text_rec(&drc_options_record()),
            1,
        ),
        ("/Rules6/Data", rules_data, VIOLATIONS_RULES as u32),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&count.to_le_bytes())?;
        let mut s = c.create_stream(name)?;
        s.write_all(&data)?;
    }
    c.flush()
}

/// Number of rule records of [`write_more_violations_pcbdoc`].
pub const MORE_VIOLATIONS_RULES: usize = 11;

/// `MoreViolations/MoreViolations.PrjPcb` + `MoreViolations.PcbDoc` under `dir` (Q-052): a project of its own in
/// a subfolder of the sample folder, whose one board has exactly one violation of each of the nine checks of
/// Q-052. Returns the project path.
pub fn write_more_violations_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("MoreViolations");
    std::fs::create_dir_all(dir)?;
    write_more_violations_pcbdoc(&dir.join("MoreViolations.PcbDoc"), false)?;
    let prj = dir.join("MoreViolations.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=MoreViolations.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// Synthetic board (40 × 30 mm; top layer, an internal plane of net PLN, bottom layer) with ONE deliberate
/// violation of each check of Q-052, each in its own place (mil, from the lower left corner) – or, with `fixed`,
/// the same board with every one of them repaired (the check then lists nothing):
/// * Net Antennae: the track of net ANT from pad N1 ends open at (250, 100) – fixed: on pad N2;
/// * SMD To Corner (20 mil): the track of net CORN bends 10 mil outside pad C1 – fixed: 35 mil;
/// * SMD Entry (ends only): the track of net ENTRY leaves the 70 × 30 mil pad E1 through its long side – fixed:
///   through its end;
/// * SMD To Plane (100 mil): pad S1 of net PLN has 200 mil of track to its plane via – fixed: 80 mil;
/// * Differential Pairs Routing (max uncoupled length 100 mil): D_N keeps D_P company for 200 of its 500 mil –
///   fixed: all the way;
/// * Minimum Solder Mask Sliver (8 mil): the openings of pads M1 and M2 are 2 mil apart – fixed: 22 mil;
/// * Silk To Solder Mask Clearance (4 mil): a silkscreen line 1 mil above the opening of pad K1 – fixed: 9 mil;
/// * Silk To Silk Clearance (5 mil): a silkscreen line through the text "T1" – fixed: 80 mil above it;
/// * Component Clearance (10 mil): R2 stands 6 mil beside R1 – fixed: 30 mil.
///
/// Self-consistent with this crate's reader – not a proof of RefEDA compatibility.
pub fn write_more_violations_pcbdoc(path: &Path, fixed: bool) -> std::io::Result<()> {
    more_violations_pcbdoc(path, fixed, false)
}

/// `Courtyard/Courtyard.PrjPcb` + `Courtyard.PcbDoc` under `dir` (QUEUE Q-122): the REPAIRED board of
/// [`write_more_violations_pcbdoc`] (no violation) plus
/// * Mechanical 15 = "Top Courtyard" with layer type `CourtyardTop` (Board6 `LAYER71MECHKIND`) and a closed 4 mil
///   courtyard rectangle around each of R1 (x 1150 … 1258 mil) and R2 (x 1262 … 1370 mil), y 170 … 230 mil – the
///   pads stay 30 mil apart (the 10 mil Component Clearance passes on them), the courtyards are 4 mil apart: ONE
///   Component Clearance violation (0.102 mm);
/// * net STUB with the free SMD pads F1 (400, 800) mil, 70 × 30 mil, and F2 (700, 900) mil, 30 × 30 mil – nothing
///   routed: a route F1 → F2 under the board's SMD To Corner (20 mil) and SMD Entry (ends only) rules.
pub fn write_courtyard_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Courtyard");
    std::fs::create_dir_all(dir)?;
    more_violations_pcbdoc(&dir.join("Courtyard.PcbDoc"), true, true)?;
    let prj = dir.join("Courtyard.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Courtyard.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

fn more_violations_pcbdoc(path: &Path, fixed: bool, courtyard: bool) -> std::io::Result<()> {
    // the 2-layer table with Internal Plane 1 (legacy layer 39) between top (1) and bottom (32)
    let layers = legacy_layer_table_2layer()
        .replace("|LAYER1NEXT=32", "|LAYER1NEXT=39")
        .replace("|LAYER32PREV=1", "|LAYER32PREV=39")
        .replace(
            "|LAYER39PREV=0|LAYER39NEXT=0",
            "|LAYER39PREV=1|LAYER39NEXT=32",
        );
    // Q-122: Mechanical 15 (legacy layer 71) as the top courtyard layer
    let layers = if courtyard {
        layers.replace(
            "|LAYER71MECHENABLED=FALSE",
            "|LAYER71MECHENABLED=TRUE|LAYER71MECHKIND=CourtyardTop",
        )
    } else {
        layers
    };
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{layers}|PLANE1NETNAME=PLN|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1574.8031mil|VY1=0mil|KIND2=0|VX2=1574.8031mil|VY2=1181.1024mil|KIND3=0|VX3=0mil|VY3=1181.1024mil|KIND4=0|VX4=0mil|VY4=0mil");
    let all_nets = ["ANT", "CORN", "ENTRY", "PLN", "D_P", "D_N", "STUB"];
    let net_list = &all_nets[..if courtyard { 7 } else { 6 }];
    let net = |name: &str| net_list.iter().position(|n| *n == name).unwrap() as u16;
    let nets: Vec<u8> = net_list
        .iter()
        .flat_map(|n| text_rec(&format!("|NAME={n}")))
        .collect();
    let pairs = text_rec("|NAME=D|POSITIVENETNAME=D_P|NEGATIVENETNAME=D_N");
    // pick the violating or the repaired value
    let v = |bad: f64, good: f64| if fixed { good } else { bad };
    let r2x = v(1296.0, 1320.0);
    let comp = |name: &str, x: f64| {
        text_rec(&format!(
            "|LAYER=TOP|X={x}mil|Y=200mil|PATTERN=R0603|ROTATION= 0.0|SOURCEDESIGNATOR={name}|HEIGHT=40mil|NAMEON=FALSE|COMMENTON=FALSE|SOURCEDESCRIPTION=Resistor|SOURCELIBREFERENCE=RES"
        ))
    };
    let comps = [comp("R1", 1200.0), comp("R2", r2x)].concat();
    const NONE: u16 = 0xffff;
    let (top, plane_via, overlay) = (1u8, 74u8, 33u8);
    let track = |layer: u8, n: u16, x1: f64, y1: f64, x2: f64, y2: f64, w: f64| {
        let mut t = prim_head(layer, n, NONE);
        for q in [x1, y1, x2, y2, w] {
            t.extend(mil4(q));
        }
        t.extend([0u8; 16]);
        bin_rec(4, &t)
    };
    let (ant, corn, entry, pln, dp, dn) = (
        net("ANT"),
        net("CORN"),
        net("ENTRY"),
        net("PLN"),
        net("D_P"),
        net("D_N"),
    );
    let bend = v(125.0, 150.0);
    let via_x = v(800.0, 680.0);
    let dn_end = v(300.0, 600.0);
    let mut tracks = vec![
        // net antenna: 150 mil from pad N1 to an open end
        track(top, ant, 100.0, 100.0, 250.0, 100.0, 10.0),
        // SMD to corner: out of pad C1 (edge at x 115), a bend, up to pad C2
        track(top, corn, 100.0, 250.0, bend, 250.0, 10.0),
        track(top, corn, bend, 250.0, bend, 400.0, 10.0),
        // SMD to plane: from pad S1 to the via that reaches the plane
        track(top, pln, 600.0, 250.0, via_x, 250.0, 10.0),
        // the pair: D_P 500 mil, D_N beside it (6 mil between the copper)
        track(top, dp, 100.0, 600.0, 600.0, 600.0, 10.0),
        track(top, dn, 100.0, 616.0, dn_end, 616.0, 10.0),
        // silkscreen: a line above pad K1's opening (which ends at y 319), a line at the text T1
        track(
            overlay,
            NONE,
            850.0,
            v(322.0, 330.0),
            950.0,
            v(322.0, 330.0),
            4.0,
        ),
        track(
            overlay,
            NONE,
            880.0,
            v(520.0, 620.0),
            1000.0,
            v(520.0, 620.0),
            4.0,
        ),
    ];
    if courtyard {
        // the courtyards of R1 (component 0) and R2 (component 1) on Mechanical 15 (legacy layer 71)
        let court = |c: u16, x1: f64, x2: f64| {
            let p = [(x1, 170.0), (x2, 170.0), (x2, 230.0), (x1, 230.0)];
            (0..4)
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % 4]);
                    let mut t = prim_head(71, NONE, c);
                    for q in [a.0, a.1, b.0, b.1, 4.0] {
                        t.extend(mil4(q));
                    }
                    t.extend([0u8; 16]);
                    bin_rec(4, &t)
                })
                .collect::<Vec<_>>()
        };
        tracks.extend(court(0, 1150.0, 1258.0));
        tracks.extend(court(1, 1262.0, 1370.0));
    }
    // SMD entry: pad E1 is 70 mil along x – up is through its long side, to the right through its end
    tracks.push(if fixed {
        track(top, entry, 400.0, 250.0, 550.0, 250.0, 10.0)
    } else {
        track(top, entry, 400.0, 250.0, 400.0, 400.0, 10.0)
    });
    let mut via = prim_head(plane_via, pln, NONE);
    for q in [via_x, 250.0, 40.0, 20.0] {
        via.extend(mil4(q));
    }
    via.extend([1u8, 32u8]);
    via.extend([0u8; 30]);
    let pad = sample_pad;
    let (e2x, e2y) = if fixed {
        (550.0, 250.0)
    } else {
        (400.0, 400.0)
    };
    let mut pads = vec![
        pad("N1", top, 100.0, 100.0, 30.0, 30.0, 0.0, ant, NONE),
        pad("C1", top, 100.0, 250.0, 30.0, 30.0, 0.0, corn, NONE),
        pad("C2", top, bend, 400.0, 30.0, 30.0, 0.0, corn, NONE),
        pad("E1", top, 400.0, 250.0, 70.0, 30.0, 0.0, entry, NONE),
        pad("E2", top, e2x, e2y, 30.0, 30.0, 0.0, entry, NONE),
        pad("S1", top, 600.0, 250.0, 30.0, 30.0, 0.0, pln, NONE),
        pad("P1", top, 100.0, 600.0, 20.0, 12.0, 0.0, dp, NONE),
        pad("P2", top, 600.0, 600.0, 20.0, 12.0, 0.0, dp, NONE),
        pad("Q1", top, 100.0, 616.0, 20.0, 12.0, 0.0, dn, NONE),
        pad("Q2", top, dn_end, 616.0, 20.0, 12.0, 0.0, dn, NONE),
        // mask sliver: 30 mil pads, openings 4 mil larger all round
        pad("M1", top, 900.0, 100.0, 30.0, 30.0, 0.0, NONE, NONE),
        pad(
            "M2",
            top,
            v(940.0, 960.0),
            100.0,
            30.0,
            30.0,
            0.0,
            NONE,
            NONE,
        ),
        pad("K1", top, 900.0, 300.0, 30.0, 30.0, 0.0, NONE, NONE),
        // the two parts: pads 30 mil left and right of the part's origin
        pad("1", top, 1170.0, 200.0, 30.0, 30.0, 0.0, NONE, 0),
        pad("2", top, 1230.0, 200.0, 30.0, 30.0, 0.0, NONE, 0),
        pad("1", top, r2x - 30.0, 200.0, 30.0, 30.0, 0.0, NONE, 1),
        pad("2", top, r2x + 30.0, 200.0, 30.0, 30.0, 0.0, NONE, 1),
    ];
    if fixed {
        pads.push(pad("N2", top, 250.0, 100.0, 30.0, 30.0, 0.0, ant, NONE));
    }
    if courtyard {
        let stub = net("STUB");
        pads.push(pad("F1", top, 400.0, 800.0, 70.0, 30.0, 0.0, stub, NONE));
        pads.push(pad("F2", top, 700.0, 900.0, 30.0, 30.0, 0.0, stub, NONE));
    }
    // the free text "T1" on the top overlay, 40 mil high
    let mut g = prim_head(overlay, NONE, NONE);
    for q in [900.0, 500.0, 40.0] {
        g.extend(mil4(q));
    }
    g.extend([0u8, 0]);
    g.extend(0.0f64.to_le_bytes());
    g.push(0);
    g.extend(mil4(5.0));
    g.resize(252, 0);
    crate::pcbwrite::text_place::stands_at_position(&mut g);
    let mut text = vec![5u8];
    text.extend((g.len() as u32).to_le_bytes());
    text.extend(g);
    text.extend(3u32.to_le_bytes());
    text.extend([2u8, b'T', b'1']);
    let head = |kind: &str, net_scope: &str, uid: &str| {
        format!(
            "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE={net_scope}|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={kind}|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE"
        )
    };
    let any = "AnyNet";
    let rules: [(u16, String); MORE_VIOLATIONS_RULES] = [
        (
            0,
            head("Clearance", "DifferentNets", "MOREVCLR")
                + "|GAP=3mil|GENERICCLEARANCE=3mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES=",
        ),
        (
            13,
            head("SolderMaskExpansion", any, "MOREVMSK") + "|EXPANSION=4mil",
        ),
        (
            23,
            head("SMDToCorner", any, "MOREVCOR") + "|DISTANCE=200000",
        ),
        (
            24,
            head("ComponentClearance", any, "MOREVCMP")
                + "|GAP=10mil|VERTICALGAP=10mil|COLLISIONCHECKMODE=1|SHOWDISTANCES=TRUE",
        ),
        (
            46,
            head("SMDToPlane", any, "MOREVPLN") + "|DISTANCE=1000000",
        ),
        (
            51,
            head("DiffPairsRouting", any, "MOREVDPR")
                + "|MAXLIMIT=8mil|MINLIMIT=6mil|MOSTFREQGAP=6mil|MAXUNCOUPLEDLENGTH=100mil|TOPLAYER_MINWIDTH=10mil|TOPLAYER_MAXWIDTH=10mil|TOPLAYER_PREFWIDTH=10mil",
        ),
        (
            53,
            head("MinimumSolderMaskSliver", any, "MOREVSLV") + "|MINSOLDERMASKWIDTH=8mil",
        ),
        (
            54,
            head("SilkToSolderMaskClearance", any, "MOREVSTM")
                + "|CLEARANCETOEXPOSEDCOPPER=FALSE|MINSILKSCREENTOMASKGAP=4mil",
        ),
        (
            55,
            head("SilkToSilkClearance", any, "MOREVSTS") + "|SILKTOSILKCLEARANCE=5mil",
        ),
        (
            56,
            head("NetAntennae", any, "MOREVANT") + "|NETANTENNAETOLERANCE=0mil",
        ),
        (
            60,
            head("SMDEntry", any, "MOREVENT") + "|ANYANGLE=FALSE|CORNER=FALSE|SIDE=FALSE",
        ),
    ];
    let rules_data: Vec<u8> = rules.iter().flat_map(|(k, t)| rule_rec(*k, t)).collect();
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (name, data, count) in [
        ("/Board6/Data", text_rec(&board), 1u32),
        ("/Nets6/Data", nets, net_list.len() as u32),
        ("/DifferentialPairs6/Data", pairs, 1),
        ("/Components6/Data", comps, 2),
        ("/Tracks6/Data", tracks.concat(), tracks.len() as u32),
        ("/Vias6/Data", bin_rec(3, &via), 1),
        ("/Pads6/Data", pads.concat(), pads.len() as u32),
        ("/Texts6/Data", text, 1),
        (
            "/Design Rule Checker Options6/Data",
            text_rec(&drc_options_record()),
            1,
        ),
        ("/Rules6/Data", rules_data, MORE_VIOLATIONS_RULES as u32),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&count.to_le_bytes())?;
        let mut s = c.create_stream(name)?;
        s.write_all(&data)?;
    }
    c.flush()
}

/// Sample project `Dimensions/Dimensions.PrjPcb` (QUEUE Q-076, P-pcb-0415): a board with two free 40 mil SMD pads
/// A1 (300, 600) and A2 (800, 600) mil, a free track (300, 300) – (800, 300) mil on the top layer, and two
/// ASSOCIATIVE linear dimensions on Mechanical 1 in the record form of the corpus' associative dimensions
/// (`REFERENCEnOBJECTSTRING` Pad / Track, `OBJECTID` 2 / 4, `PRIM` = the record index in Pads6 / Tracks6,
/// `ANCHOR` 1 for a pad, 1 / 2 for the track's start / end): dimension 0 measures A1 – A2 (line at y = 750 mil),
/// dimension 1 the track's ends (line at y = 200 mil). Self-consistent with this crate's reader – not a proof of
/// RefEDA compatibility.
pub fn write_dimensions_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Dimensions");
    std::fs::create_dir_all(dir)?;
    write_dimensions_pcbdoc(&dir.join("Dimensions.PcbDoc"))?;
    let prj = dir.join("Dimensions.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Dimensions.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// The board of [`write_dimensions_project`].
pub fn write_dimensions_pcbdoc(path: &Path) -> std::io::Result<()> {
    use tr_model::{Layer, PadShape, Point};
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1181.1024mil|VY1=0mil|KIND2=0|VX2=1181.1024mil|VY2=984.252mil|KIND3=0|VX3=0mil|VY3=984.252mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer());
    const NONE: u16 = 0xffff;
    let top = 1u8;
    let pads = [
        sample_pad("A1", top, 300.0, 600.0, 40.0, 40.0, 0.0, NONE, NONE),
        sample_pad("A2", top, 800.0, 600.0, 40.0, 40.0, 0.0, NONE, NONE),
    ]
    .concat();
    let mut track = prim_head(top, NONE, NONE);
    for q in [300.0, 300.0, 800.0, 300.0, 10.0] {
        track.extend(mil4(q));
    }
    track.extend([0u8; 16]);
    let tracks = bin_rec(4, &track);
    // the dimension records: generated as the editor places them, then made associative
    let mut bb = tr_model::BoardBuilder::new(2, 0);
    let sq = PadShape::Simple {
        kind: tr_model::PadShapeKind::Rect,
        size_x: tr_model::mil(40.0),
        size_y: tr_model::mil(40.0),
        offset: Point::ORIGIN,
    };
    bb.add_smd_pad(
        None,
        "A1",
        Point::mil(300.0, 600.0),
        Layer::Copper(0),
        sq.clone(),
        None,
    );
    bb.add_smd_pad(
        None,
        "A2",
        Point::mil(800.0, 600.0),
        Layer::Copper(0),
        sq,
        None,
    );
    bb.add_track(
        Layer::Copper(0),
        Point::mil(300.0, 300.0),
        Point::mil(800.0, 300.0),
        tr_model::mil(10.0),
        None,
    );
    let b = bb.build();
    let mut dims = Vec::new();
    for (i, (y0, line, obj, oid)) in [(600.0, 750.0, "Pad", "2"), (300.0, 200.0, "Track", "4")]
        .into_iter()
        .enumerate()
    {
        let (_, mut rec) = crate::pcbdoc::new_linear_dimension(
            &b,
            Layer::Mechanical(1),
            Point::mil(300.0, y0),
            Point::mil(800.0, y0),
            Point::mil(550.0, line),
            0.0,
        )
        .ok_or_else(|| std::io::Error::other("sample dimension"))?;
        for (k, v) in rec.iter_mut() {
            let r = |n: usize| format!("REFERENCE{n}");
            for n in 0..2usize {
                if *k == r(n) + "OBJECTSTRING" {
                    *v = obj.into();
                } else if *k == r(n) + "OBJECTID" {
                    *v = oid.into();
                } else if *k == r(n) + "PRIM" {
                    *v = if obj == "Pad" {
                        n.to_string()
                    } else {
                        "0".into()
                    };
                } else if *k == r(n) + "ANCHOR" {
                    *v = if obj == "Pad" {
                        "1".into()
                    } else {
                        (n + 1).to_string()
                    };
                }
            }
        }
        dims.extend(
            crate::pcbwrite_dims::new_dimension_record(&rec, i)
                .map_err(|e| std::io::Error::other(e.to_string()))?,
        );
    }
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (name, data, count) in [
        ("/Board6/Data", text_rec(&board), 1u32),
        ("/Tracks6/Data", tracks, 1),
        ("/Pads6/Data", pads, 2),
        ("/Dimensions6/Data", dims, 2),
        // an empty text storage as every reference board has (QUEUE Q-113: exploded dimension strings are added)
        ("/Texts6/Data", Vec::new(), 0),
    ] {
        let dir = name.rsplit_once('/').map(|x| x.0).unwrap_or("");
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
        c.create_stream(format!("{dir}/Header"))?
            .write_all(&count.to_le_bytes())?;
        let mut s = c.create_stream(name)?;
        s.write_all(&data)?;
    }
    c.flush()
}
