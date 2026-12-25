//! Blank documents for Projects › Add New to Project (QUEUE Q-012): an empty A4 schematic sheet and an empty 2-layer
//! board (6000 × 4000 mil outline, no nets / parts / primitives). Built in memory; the editor keeps the bytes as the
//! save template until the document is saved for the first time.
//! The layouts follow the synthetic sample files of [`crate::sample`] (self-consistent with this crate's readers and
//! writers). That RefEDA opens them is UNVERIFIED (no oracle lane).

use std::io::Write;

fn rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

fn mem_cfb() -> std::io::Result<cfb::CompoundFile<std::io::Cursor<Vec<u8>>>> {
    cfb::CompoundFile::create(std::io::Cursor::new(Vec::new()))
}

fn add_stream(
    c: &mut cfb::CompoundFile<std::io::Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
) -> std::io::Result<()> {
    if let Some((dir, _)) = name.rsplit_once('/') {
        if !dir.is_empty() && !c.exists(dir) {
            c.create_storage(dir)?;
        }
    }
    c.create_stream(name)?.write_all(data)
}

/// An empty schematic sheet: file header + sheet record (A4 = sheet style 0, border on, Times New Roman 10 as font 1,
/// 10 mil snap / visible grid), no objects. The record has no `ReferenceZonesOn` key: `T` would switch the reference
/// zones off ([`tr_model::sch::Sheet::reference_zones`], QUEUE Q-428); without it the sheet shows them.
pub fn blank_schdoc_bytes() -> std::io::Result<Vec<u8>> {
    blank_schdoc_bytes_with(&[])
}

/// [`blank_schdoc_bytes`] with embedded images.
pub fn blank_schdoc_bytes_with(
    images: &[crate::storage::EmbeddedImage],
) -> std::io::Result<Vec<u8>> {
    let mut data = rec(
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=1|MinorVersion=9",
    );
    data.extend(rec("|RECORD=31|FontIdCount=1|Size1=10|FontName1=Times New Roman|UseMBCS=T|IsBOC=T|SheetStyle=0|BorderOn=T|TitleBlockOn=T|SheetNumberSpaceSize=4|AreaColor=16317695|SnapGridOn=T|SnapGridSize=10|VisibleGridOn=T|VisibleGridSize=10|CustomX=1500|CustomY=950|CustomXZones=6|CustomYZones=4|CustomMarginWidth=20|HotSpotGridOn=T|HotSpotGridSize=4|Display_Unit=4"));
    let mut c = mem_cfb()?;
    add_stream(&mut c, "/FileHeader", &data)?;
    add_stream(&mut c, "/Storage", &crate::storage::write_storage(images))?;
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

/// Board outline of a blank board in mil (width, height).
pub const BLANK_BOARD_MIL: (f64, f64) = (6000.0, 4000.0);

/// An empty 2-layer board: file headers, the board record (full legacy layer table and the layer stack in the newer
/// form – without it RefEDA shows the board grey and without its solder mask in 3D, Q-493 –, rectangular outline
/// [`BLANK_BOARD_MIL`]), empty sections for every primitive kind the writer can add records to (each with its
/// `Header` record count 0) and – like a new board of the reference, which is never without rules (Q-114) – the
/// design rules of [`crate::sample::default_rules`] and the Design Rule Checker options record of
/// [`crate::sample::blank_drc_options_record`] (measured on RefEDA 26 boards, Q-276).
pub fn blank_pcbdoc_bytes() -> std::io::Result<Vec<u8>> {
    blank_pcbdoc_bytes_of(BLANK_BOARD_MIL, &[], &[])
}

/// [`blank_pcbdoc_bytes`] with an outline of `(w, h)` mil from the origin, inner copper layers and enabled mechanical
/// layers as [`crate::sample::legacy_layer_table`] takes them.
pub fn blank_pcbdoc_bytes_of(
    (w, h): (f64, f64),
    inner: &[u8],
    mechanical: &[(u16, String)],
) -> std::io::Result<Vec<u8>> {
    // the newer form of the stack is known for a plain 2-layer board only
    let stack = if inner.is_empty() && mechanical.is_empty() {
        crate::sample::v8_stack_2layer()
    } else {
        String::new()
    };
    let board = format!(
        "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1={w}mil|VY1=0mil|KIND2=0|VX2={w}mil|VY2={h}mil|KIND3=0|VX3=0mil|VY3={h}mil|KIND4=0|VX4=0mil|VY4=0mil",
        crate::sample::legacy_layer_table(inner, mechanical) + &stack
    );
    let mut c = mem_cfb()?;
    for (name, data) in crate::sample::pcbdoc_file_headers() {
        add_stream(&mut c, name, &data)?;
    }
    add_stream(&mut c, "/Board6/Header", &1u32.to_le_bytes())?;
    add_stream(&mut c, "/Board6/Data", &rec(&board))?;
    for sec in [
        "Nets6",
        "Components6",
        "Polygons6",
        "Regions6",
        "ShapeBasedRegions6",
        "Tracks6",
        "Arcs6",
        "Vias6",
        "Pads6",
        "Fills6",
        "Texts6",
    ] {
        add_stream(&mut c, &format!("/{sec}/Header"), &0u32.to_le_bytes())?;
        add_stream(&mut c, &format!("/{sec}/Data"), &[])?;
    }
    add_stream(
        &mut c,
        "/Rules6/Header",
        &(crate::sample::DEFAULT_RULES as u32).to_le_bytes(),
    )?;
    add_stream(&mut c, "/Rules6/Data", &crate::sample::default_rules())?;
    add_stream(
        &mut c,
        "/Design Rule Checker Options6/Header",
        &1u32.to_le_bytes(),
    )?;
    add_stream(
        &mut c,
        "/Design Rule Checker Options6/Data",
        &rec(&crate::sample::blank_drc_options_record()),
    )?;
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_sheet_reads_back_empty_a4() {
        let b = blank_schdoc_bytes().unwrap();
        let s = crate::schdoc::read_schdoc_bytes("Sheet1.SchDoc", &b).unwrap();
        // only the sheet record (RECORD=31) – no drawn object
        assert_eq!(s.objects.len(), 1);
        // written again without a template and read back: still empty
        let dir = std::env::temp_dir().join(format!("tr_blank_sch_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Sheet1.SchDoc");
        std::fs::write(&p, &b).unwrap();
        crate::schdoc::write_schdoc(&s, Some(&b), &p).unwrap();
        let again = crate::schdoc::read_schdoc(&p).unwrap();
        assert_eq!(again.objects.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blank_board_with_inner_layers() {
        let mech = [(3, "Courtyard | Top".to_string()), (40, "far".to_string())];
        let b = blank_pcbdoc_bytes_of((500.0, 300.0), &[2, 39, 39, 99], &mech).unwrap();
        let (board, _) = crate::pcbdoc::read_pcbdoc_bytes("PCB1", &b).unwrap();
        let kinds: Vec<_> = (board.stackup().entries.iter())
            .filter_map(|e| match e {
                tr_model::StackEntry::Copper { name, kind, .. } => Some((name.as_str(), *kind)),
                _ => None,
            })
            .collect();
        use tr_model::CopperKind::{Plane, Signal};
        assert_eq!(
            kinds,
            [
                ("Top Layer", Signal),
                ("Mid-Layer 1", Signal),
                ("Internal Plane 1", Plane),
                ("Bottom Layer", Signal)
            ]
        );
        assert_eq!(
            board.stackup().mechanical,
            [(3, "Courtyard   Top".to_string())]
        );
        // 59 mil of dielectric as on the board with two layers, and 4 × 1.4 mil copper
        let mil = tr_model::units::to_mil(board.stackup().thickness());
        assert!((mil - 64.6).abs() < 0.001, "{mil}");
        assert_eq!(board.bbox().width(), tr_model::units::mil(500.0));
    }

    #[test]
    fn blank_board_reads_back_with_outline_and_no_objects() {
        let b = blank_pcbdoc_bytes().unwrap();
        let (board, _) = crate::pcbdoc::read_pcbdoc_bytes("PCB1", &b).unwrap();
        assert!(board.tracks().is_empty());
        assert!(board.components().is_empty());
        assert_eq!(board.copper_count(), 2);
        let bb = board.bbox();
        assert!(bb.width() > 0 && bb.height() > 0);
    }
}
