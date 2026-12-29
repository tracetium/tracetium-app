//! PcbDoc writer (QUEUE Q-148): what real library footprints bring that the sample footprints did not – every case
//! is a synthetic footprint built here, placed by an Engineering Change Order, saved, read back and compared.
//! * a box that ends between two file units (half a line width): the designator / comment strings of the placed
//!   part stand on the file's length grid;
//! * arcs and fills on a board file that has no arc / fill section yet;
//! * a custom pad shape (a region that names its pad) on a board that already has pads, twice;
//! * a slot turned against its pad, flipped as a component of the file;
//! * tracks and arcs that are members of a union of the library file.
use std::io::{Read, Write};
use tr_conn::sync::FootprintSource;
use tr_model::{
    Board, BoardBuilder, HoleKind, Layer, PadShape, PadShapeKind, Point, Side, TextRole,
};

const LIB: &str = "Shapes.PcbLib";

fn mil(v: f64) -> tr_model::Coord {
    tr_model::units::mil(v)
}

fn mil4(v: f64) -> [u8; 4] {
    ((v * 10000.0).round() as i32).to_le_bytes()
}

/// Head of a free primitive of a library footprint.
fn head(layer: u8) -> Vec<u8> {
    let mut b = vec![layer];
    b.extend(0x000cu16.to_le_bytes());
    b.extend([0xff; 10]);
    b
}

/// A through pad at (x, y) mil, 60 × 100 mil, hole 30 mil – a slot 70 mil long turned by `slot` degrees against
/// the pad when given (per-layer block: byte 262 = hole type, i32 at 263 = length, f64 at 267 = angle).
fn through_pad(name: &str, x: f64, y: f64, slot: Option<f64>) -> Vec<u8> {
    let mut g = head(74);
    for v in [x, y, 60.0, 100.0, 60.0, 100.0, 60.0, 100.0, 30.0] {
        g.extend(mil4(v));
    }
    g.extend([1u8, 1, 1]); // round
    g.extend(0.0f64.to_le_bytes());
    g.extend([1u8, 0, 0]); // plated, simple stack
    g.extend([0u8; 40]);
    let mut per = Vec::new();
    if let Some(a) = slot {
        per = vec![0u8; 596];
        per[262] = 2;
        per[263..267].copy_from_slice(&mil4(70.0));
        per[267..275].copy_from_slice(&a.to_le_bytes());
    }
    let mut out = vec![2u8];
    let mut name_b = vec![name.len() as u8];
    name_b.extend(name.as_bytes());
    for blk in [name_b, vec![0], b"|&|0".to_vec(), vec![0], g, per] {
        out.extend((blk.len() as u32).to_le_bytes());
        out.extend(blk);
    }
    out
}

/// A top copper region (a rectangle in mil) that is the custom shape of pad record `pad_index` (1-based).
fn pad_region(pad_index: usize, r: (f64, f64, f64, f64)) -> Vec<u8> {
    let mut b = head(1);
    b.extend([0u8; 5]);
    let props = format!("|V7_LAYER=TOP|NAME= |KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|PADINDEX={pad_index}|CAVITYHEIGHT=0mil");
    b.extend((props.len() as u32).to_le_bytes());
    b.extend(props.as_bytes());
    let pts = [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)];
    b.extend((pts.len() as u32).to_le_bytes());
    for (x, y) in pts {
        b.extend((x * 10000.0).to_le_bytes());
        b.extend((y * 10000.0).to_le_bytes());
    }
    let mut out = vec![11u8];
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
    out
}

fn smd(b: &mut BoardBuilder, name: &str, x: f64) {
    b.add_smd_pad(
        None,
        name,
        Point::new(mil(x), 0),
        Layer::Copper(0),
        PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mil(35.0),
            size_y: mil(35.0),
            offset: Point::ORIGIN,
        },
        None,
    );
}

/// Append raw records to the `Data` stream of footprint `name` of the library at `path`.
fn append_records(path: &std::path::Path, name: &str, records: &[Vec<u8>]) {
    let mut c = cfb::open_rw(path).unwrap();
    let mut data = Vec::new();
    c.open_stream(format!("/{name}/Data"))
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    let mut hdr = Vec::new();
    c.open_stream(format!("/{name}/Header"))
        .unwrap()
        .read_to_end(&mut hdr)
        .unwrap();
    let n = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) + records.len() as u32;
    for r in records {
        data.extend_from_slice(r);
    }
    c.create_stream(format!("/{name}/Data"))
        .unwrap()
        .write_all(&data)
        .unwrap();
    c.create_stream(format!("/{name}/Header"))
        .unwrap()
        .write_all(&n.to_le_bytes())
        .unwrap();
    c.flush().unwrap();
}

/// The library of this file: `OFFGRID` (two SMD pads, a silkscreen track whose half width is half a file unit, an
/// arc, a fill), `CUSTOM` (two SMD pads; pad 2 has a custom shape region), `SLOT` (two SMD pads and two through
/// pads with slots at 90° and 30°).
pub(crate) fn library(dir: &std::path::Path) -> Vec<tr_io_refeda::pcblib::LibFootprint> {
    let path = dir.join(LIB);
    tr_io_refeda::sample::write_sample_pcblib(&path).unwrap();
    let add = |name: &str, fp: &Board| {
        let t = std::fs::read(&path).unwrap();
        tr_io_refeda::pcblib::add_pcblib_footprint_from(&t, name, "", 0, fp, &path).unwrap();
    };
    // 254 × 59055 internal units wide (0.15 mm): half of it is between two file units
    let odd = 254 * 59055;
    let mut b = BoardBuilder::new(2, 0);
    smd(&mut b, "1", -30.0);
    smd(&mut b, "2", 30.0);
    let silk = Layer::Overlay(Side::Top);
    b.add_track(
        silk,
        Point::new(mil(-55.0), mil(25.0)),
        Point::new(mil(55.0), mil(25.0)),
        odd,
        None,
    );
    b.add_arc(
        silk,
        Point::new(mil(-60.0), 0),
        mil(5.0),
        0.0,
        360.0,
        odd,
        None,
    );
    b.add_fill(
        Layer::Mechanical(13),
        Point::new(mil(-10.0), mil(-8.0)),
        Point::new(mil(10.0), mil(8.0)),
        0.0,
        None,
    );
    add("OFFGRID", &b.build());
    let mut b = BoardBuilder::new(2, 0);
    smd(&mut b, "1", -30.0);
    smd(&mut b, "2", 30.0);
    let two = b.build();
    add("CUSTOM", &two);
    append_records(&path, "CUSTOM", &[pad_region(2, (15.0, -25.0, 45.0, 25.0))]);
    add("SLOT", &two);
    append_records(
        &path,
        "SLOT",
        &[
            through_pad("3", -200.0, 0.0, Some(90.0)),
            through_pad("4", 200.0, 0.0, Some(30.0)),
        ],
    );
    tr_io_refeda::pcblib::read_pcblib(&path).unwrap()
}

struct Libs {
    lib: Vec<tr_io_refeda::pcblib::LibFootprint>,
    board: Board,
}

impl FootprintSource for Libs {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        if let Some(f) = self.lib.iter().find(|f| f.name == name) {
            let p = f.placed(LIB);
            return Ok(tr_conn::sync::Footprint {
                component: p.component,
                parts: p.parts,
                records: Some(p.records),
                own_texts: false,
            });
        }
        self.board
            .components()
            .iter()
            .find(|c| c.footprint == name)
            .and_then(|c| tr_conn::sync::Footprint::from_board(&self.board, c.id))
            .ok_or_else(|| format!("footprint {name} not found"))
    }
}

fn part(des: &str, footprint: &str, pins: &[&str]) -> tr_conn::CompiledComponent {
    let uid = if des == "R1" {
        "\\CHILDSHT\\ABCDEFGH".to_string()
    } else {
        format!("\\CHILDSHT\\UID{des:_>5}")
    };
    tr_conn::CompiledComponent {
        designator: des.into(),
        source_designator: des.into(),
        uid_path: uid.clone(),
        uid_paths: vec![uid],
        hierarchy: vec![],
        comment: "10k".into(),
        footprint: footprint.into(),
        footprint_library: if footprint == "R0603" {
            "Sample.PcbLib".into()
        } else {
            LIB.into()
        },
        lib_reference: "RES".into(),
        description: "Resistor".into(),
        kind: tr_model::ComponentKind::Standard,
        doc: "Child.SchDoc".into(),
        objects: vec![],
        pins: pins
            .iter()
            .map(|p| {
                let net = (des == "R1").then(|| if *p == "1" { "GND" } else { "SIG" }.to_string());
                (p.to_string(), net)
            })
            .collect(),
        back: Default::default(),
        parameters: Vec::new(),
    }
}

/// The design of the sample board (its R1) plus `parts`, or `parts` alone for the blank board.
fn design(sample: bool, mut parts: Vec<tr_conn::CompiledComponent>) -> tr_conn::Netlist {
    if sample {
        parts.insert(0, part("R1", "R0603", &["1", "2"]));
    }
    tr_conn::Netlist {
        components: parts,
        ..Default::default()
    }
}

fn workdir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr_eco_shapes_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The board of File › New (every section present and empty) or the sample board.
fn board_file(dir: &std::path::Path, sample: bool) -> std::path::PathBuf {
    let path = dir.join(if sample {
        "Sample.PcbDoc"
    } else {
        "Blank.PcbDoc"
    });
    if sample {
        tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    } else {
        std::fs::write(&path, tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap()).unwrap();
    }
    path
}

/// Run the change order of `design` on the board at `path` (every row must pass), save, read back: (the edited
/// board, the board read back). The two must be the same board and no difference row may be left.
fn eco(
    path: &std::path::Path,
    design: &tr_conn::Netlist,
    lib: &[tr_io_refeda::pcblib::LibFootprint],
) -> (Board, Board) {
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let opts = tr_conn::sync::SyncOptions::default();
    let mut list = tr_conn::sync::diff(design, &board, &opts);
    let src = Libs {
        lib: lib.to_vec(),
        board: board.clone(),
    };
    let mut b = BoardBuilder::from_board(board);
    tr_conn::sync::execute(
        &mut list,
        design,
        &mut b,
        &src,
        &tr_conn::sync::Placement::default(),
    );
    for c in &list.changes {
        assert_eq!(c.done, Some(Ok(())), "{:?} {:?}", c.kind, c.check);
    }
    let edited = b.build();
    let template = std::fs::read(path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    let again = tr_conn::sync::diff(design, &back, &opts);
    assert!(
        again.changes.is_empty(),
        "{} row(s) left",
        again.changes.len()
    );
    (edited, back)
}

fn has_stream(path: &std::path::Path, name: &str) -> bool {
    cfb::open(path).unwrap().is_stream(name)
}

fn stream(path: &std::path::Path, name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    cfb::open(path)
        .unwrap()
        .open_stream(name)
        .unwrap()
        .read_to_end(&mut v)
        .unwrap();
    v
}

fn header(path: &std::path::Path, stem: &str) -> u32 {
    let h = stream(path, &format!("/{stem}/Header"));
    u32::from_le_bytes([h[0], h[1], h[2], h[3]])
}

#[test]
fn the_strings_of_a_part_whose_box_ends_between_file_units_stand_on_the_file_grid() {
    let dir = workdir("offgrid");
    let lib = library(&dir);
    let f = lib.iter().find(|f| f.name == "OFFGRID").unwrap();
    // the footprint's box really ends between two file units (else this test proves nothing)
    let placed = f.placed(LIB);
    let top = placed
        .parts
        .tracks
        .iter()
        .map(|t| t.bbox().max.y)
        .max()
        .unwrap();
    assert_ne!(top % 254, 0, "the silkscreen line ends on a file unit");
    for sample in [false, true] {
        let path = board_file(&dir, sample);
        let d = design(sample, vec![part("Z1", "OFFGRID", &["1", "2"])]);
        let (_, back) = eco(&path, &d, &lib);
        let z = back.component_by_designator("Z1").unwrap();
        let parts = back.component_parts(z.id);
        assert_eq!(
            (
                parts.pads.len(),
                parts.tracks.len(),
                parts.arcs.len(),
                parts.fills.len()
            ),
            (2, 1, 1, 1),
            "sample board: {sample}"
        );
        for role in [TextRole::Designator, TextRole::Comment] {
            let t = parts.texts.iter().find(|t| t.role == role).unwrap();
            assert_eq!((t.position.x % 254, t.position.y % 254), (0, 0), "{role:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcs_and_fills_of_a_footprint_go_into_a_board_file_without_those_sections() {
    let dir = workdir("sections");
    let lib = library(&dir);
    let path = board_file(&dir, true);
    assert!(!has_stream(&path, "/Arcs6/Data"));
    assert!(!has_stream(&path, "/Fills6/Data"));
    let d = design(true, vec![part("Z1", "OFFGRID", &["1", "2"])]);
    let (_, back) = eco(&path, &d, &lib);
    assert_eq!((header(&path, "Arcs6"), header(&path, "Fills6")), (1, 1));
    let z = back.component_by_designator("Z1").unwrap();
    let parts = back.component_parts(z.id);
    assert_eq!(parts.arcs[0].center, z.position + Point::new(mil(-60.0), 0));
    assert_eq!(parts.arcs[0].radius, mil(5.0));
    let f = &parts.fills[0];
    assert_eq!(f.layer, Layer::Mechanical(13));
    assert_eq!(
        (f.corner1, f.corner2),
        (
            z.position + Point::new(mil(-10.0), mil(-8.0)),
            z.position + Point::new(mil(10.0), mil(8.0))
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_custom_shape_of_a_placed_pad_names_its_own_pad_on_a_board_that_has_pads() {
    let dir = workdir("custom");
    let lib = library(&dir);
    let f = lib.iter().find(|f| f.name == "CUSTOM").unwrap();
    let placed = f.placed(LIB);
    assert_eq!(placed.parts.regions.len(), 1);
    assert!(
        placed.parts.regions[0].pad.is_some(),
        "the fixture's region names no pad"
    );
    for sample in [false, true] {
        let path = board_file(&dir, sample);
        let (before, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        let d = design(
            sample,
            vec![
                part("Z1", "CUSTOM", &["1", "2"]),
                part("Z2", "CUSTOM", &["1", "2"]),
            ],
        );
        let (_, back) = eco(&path, &d, &lib);
        for des in ["Z1", "Z2"] {
            let z = back.component_by_designator(des).unwrap();
            let parts = back.component_parts(z.id);
            assert_eq!(parts.regions.len(), 1, "{des}");
            let pad = parts.regions[0].pad.and_then(|p| back.pads().get(p));
            let pad = pad.unwrap_or_else(|| panic!("{des}: the region names no pad"));
            assert_eq!(
                (pad.component, pad.name.as_str()),
                (Some(z.id), "2"),
                "{des}, sample board: {sample}"
            );
            // the shape lies around its pad
            assert!(parts.regions[0].shape.outer.bbox().contains(pad.position));
        }
        // in the file: the 1-based record of the pad, behind the pads the board had
        let n = before.pads().len();
        let text = String::from_utf8_lossy(&stream(&path, "/Regions6/Data")).to_string();
        for ix in [n + 2, n + 4] {
            assert!(
                text.contains(&format!("|PADINDEX={ix}|")),
                "PADINDEX={ix} missing (the board had {n} pads)"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_slot_turned_against_its_pad_turns_the_other_way_when_its_part_is_flipped() {
    let dir = workdir("slot");
    let lib = library(&dir);
    let path = board_file(&dir, false);
    let d = design(false, vec![part("Z1", "SLOT", &["1", "2", "3", "4"])]);
    let (_, back) = eco(&path, &d, &lib);
    let slot = |b: &Board, name: &str| -> f64 {
        let z = b.component_by_designator("Z1").unwrap();
        let p = b.pads_of(z.id).find(|p| p.name == name).unwrap();
        match p.hole.as_ref().map(|h| &h.kind) {
            Some(HoleKind::Slot { rotation, length }) => {
                assert_eq!(*length, mil(70.0));
                *rotation
            }
            other => panic!("pad {name}: {other:?}"),
        }
    };
    assert_eq!((slot(&back, "3"), slot(&back, "4")), (90.0, 30.0));
    // flipped as a component of the file, saved again
    let z = back.component_by_designator("Z1").unwrap().clone();
    let mut b = BoardBuilder::from_board(back.clone());
    b.flip_component(z.id, z.position.x);
    let edited = b.build();
    assert_eq!((slot(&edited, "3"), slot(&edited, "4")), (270.0, 330.0));
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
    let (again, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!((slot(&again, "3"), slot(&again, "4")), (270.0, 330.0));
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &again),
        None
    );
    // turned on the bottom side (QUEUE Q-154, RefEDA Item 6j: flip 30 → 330, then a turn to 270 kept 330): the slot
    // angle is relative to its pad, only a flip negates it
    let z = again.component_by_designator("Z1").unwrap().clone();
    let mut b = BoardBuilder::from_board(again.clone());
    b.rotate_component(z.id, z.position, 90.0);
    let turned = b.build();
    assert_eq!((slot(&turned, "3"), slot(&turned, "4")), (270.0, 330.0));
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&turned, &template, &path).unwrap();
    let (back_turned, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        (slot(&back_turned, "3"), slot(&back_turned, "4")),
        (270.0, 330.0)
    );
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&turned, &back_turned),
        None
    );
    // turned back, so the flip below starts from the board it had
    let z = back_turned.component_by_designator("Z1").unwrap().clone();
    let mut b = BoardBuilder::from_board(back_turned.clone());
    b.rotate_component(z.id, z.position, 270.0);
    let again = b.build();
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&again, &template, &path).unwrap();
    let (again, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // and back: the file holds the first angles again
    let mut b = BoardBuilder::from_board(again.clone());
    let z = again.component_by_designator("Z1").unwrap().clone();
    b.flip_component(z.id, z.position.x);
    let edited = b.build();
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
    let (third, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!((slot(&third, "3"), slot(&third, "4")), (90.0, 30.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_placed_track_or_arc_is_no_member_of_a_union_of_the_library_file() {
    let dir = workdir("union");
    let mut lib = library(&dir);
    let f = lib.iter_mut().find(|f| f.name == "OFFGRID").unwrap();
    // what the reader gives for a library whose footprint groups its outline in a union
    let mut b = BoardBuilder::from_board(f.board.clone());
    let (t, a) = (
        f.board.tracks().iter().next().unwrap().id,
        f.board.arcs().iter().next().unwrap().id,
    );
    b.track_mut(t).unwrap().union_index = 2;
    b.arc_mut(a).unwrap().union_index = 2;
    f.board = b.build();
    let placed = f.placed(LIB);
    assert_eq!(placed.parts.tracks[0].union_index, 0);
    assert_eq!(placed.parts.arcs[0].union_index, 0);
    // the whole path: what the editor holds after the transfer is what the saved file reads back as
    let path = board_file(&dir, false);
    let d = design(false, vec![part("Z1", "OFFGRID", &["1", "2"])]);
    eco(&path, &d, &lib);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The four shield pads of a USB-C receptacle: a slot made in the footprint editor, saved in the library, placed by
/// the change order, turned and flipped. Every slot stays along its pad.
#[test]
fn a_part_with_slots_made_here_is_placed_turned_and_flipped() {
    let dir = workdir("own_slot");
    let path = dir.join(LIB);
    tr_io_refeda::sample::write_sample_pcblib(&path).unwrap();
    let mut b = BoardBuilder::new(2, 0);
    smd(&mut b, "1", 0.0);
    for (k, (x, y)) in [
        (-170.0, 0.0),
        (170.0, 0.0),
        (-170.0, -165.0),
        (170.0, -165.0),
    ]
    .into_iter()
    .enumerate()
    {
        let shape = PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x: mil(40.0),
            size_y: mil(80.0),
            offset: Point::ORIGIN,
        };
        let hole = tr_model::Hole {
            kind: HoleKind::Slot {
                length: mil(60.0),
                rotation: 90.0,
            },
            ..tr_model::Hole::round(mil(24.0), true)
        };
        let at = Point::new(mil(x), mil(y));
        b.add_th_pad(None, &format!("S{k}"), at, shape, hole, None);
    }
    let t = std::fs::read(&path).unwrap();
    tr_io_refeda::pcblib::add_pcblib_footprint_from(&t, "USBC", "", 0, &b.build(), &path).unwrap();
    let lib = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    let board = board_file(&dir, false);
    let d = design(false, vec![part("J1", "USBC", &["1", "S0"])]);
    let (_, back) = eco(&board, &d, &lib);
    let slots = |b: &Board, along: f64| {
        let j = b.component_by_designator("J1").unwrap();
        let pads: Vec<_> = b.pads_of(j.id).filter(|p| p.name != "1").collect();
        assert_eq!(pads.len(), 4);
        for p in pads {
            let h = p.hole.unwrap();
            let HoleKind::Slot { length, rotation } = h.kind else {
                panic!("{:?}", h.kind)
            };
            assert_eq!((h.diameter, length, h.plated), (mil(24.0), mil(60.0), true));
            assert_eq!(
                (p.rotation + rotation).rem_euclid(180.0),
                along,
                "{}",
                p.name
            );
        }
    };
    slots(&back, 90.0);
    let change = |b: &Board, f: &dyn Fn(&mut BoardBuilder, &tr_model::Component)| {
        let j = b.component_by_designator("J1").unwrap().clone();
        let mut e = BoardBuilder::from_board(b.clone());
        f(&mut e, &j);
        let e = e.build();
        let template = std::fs::read(&board).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&e, &template, &board).unwrap();
        tr_io_refeda::pcbdoc::read_pcbdoc(&board).unwrap().0
    };
    let turned = change(&back, &|b, j| {
        b.rotate_component(j.id, j.position, 30.0);
    });
    slots(&turned, 120.0);
    let flipped = change(&turned, &|b, j| {
        b.flip_component(j.id, j.position.x);
    });
    slots(&flipped, 60.0);
    let _ = std::fs::remove_dir_all(&dir);
}
