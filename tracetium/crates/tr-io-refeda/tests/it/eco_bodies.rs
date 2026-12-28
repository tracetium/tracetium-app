//! PcbDoc writer (QUEUE Q-096 phase 5): a footprint placed from a library comes with its vias and 3D bodies, and
//! the embedded STEP model its body names goes into the board file once. Every case runs the Engineering Change
//! Order on the synthetic sample board with the synthetic library `SampleBody.PcbLib`, saves, reads back and
//! compares again (no differences left).
use std::io::Read;
use tr_conn::sync::FootprintSource;
use tr_io_refeda::sample::SAMPLE_MODEL_ID;
use tr_model::{Board, BoardBuilder, BodyModel, Point, Side};

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr_eco_bodies_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    (dir, path)
}

const BODY_LIB: &str = "SampleBody.PcbLib";

fn library_of(footprint: &str) -> &'static str {
    if footprint == "R0603" {
        "Sample.PcbLib"
    } else {
        BODY_LIB
    }
}

struct Libs {
    lib: Vec<tr_io_refeda::pcblib::LibFootprint>,
    board: Board,
}

impl FootprintSource for Libs {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        if let Some(f) = self.lib.iter().find(|f| f.name == name) {
            let p = f.placed(library_of(name));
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

fn libs(dir: &std::path::Path) -> Vec<tr_io_refeda::pcblib::LibFootprint> {
    let a = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&a).unwrap();
    let b = dir.join(BODY_LIB);
    tr_io_refeda::sample::write_sample_body_pcblib(&b).unwrap();
    let mut v = tr_io_refeda::pcblib::read_pcblib(&a).unwrap();
    v.extend(tr_io_refeda::pcblib::read_pcblib(&b).unwrap());
    v
}

fn part(des: &str, footprint: &str, pins: &[(&str, Option<&str>)]) -> tr_conn::CompiledComponent {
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
        footprint_library: library_of(footprint).into(),
        lib_reference: "RES".into(),
        description: "Resistor".into(),
        kind: tr_model::ComponentKind::Standard,
        doc: "Child.SchDoc".into(),
        objects: vec![],
        pins: pins
            .iter()
            .map(|(p, n)| (p.to_string(), n.map(String::from)))
            .collect(),
        back: Default::default(),
        parameters: Vec::new(),
    }
}

fn r1() -> tr_conn::CompiledComponent {
    part("R1", "R0603", &[("1", Some("GND")), ("2", Some("SIG"))])
}

fn two_pins(des: &str, footprint: &str) -> tr_conn::CompiledComponent {
    part(des, footprint, &[("1", Some("GND")), ("2", Some("SIG"))])
}

fn design(parts: Vec<tr_conn::CompiledComponent>) -> tr_conn::Netlist {
    tr_conn::Netlist {
        components: parts,
        ..Default::default()
    }
}

/// Run the Engineering Change Order of `design` on the board at `path` (every row must pass), `edit`, save, read
/// back; returns (the edited board, the board read back, rows of a second comparison).
fn eco(
    path: &std::path::Path,
    design: &tr_conn::Netlist,
    lib: &[tr_io_refeda::pcblib::LibFootprint],
    edit: &dyn Fn(&mut BoardBuilder),
) -> (Board, Board, Vec<String>) {
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let opts = tr_conn::sync::SyncOptions::default();
    let mut list = tr_conn::sync::diff(design, &board, &opts);
    let src = Libs {
        lib: lib.to_vec(),
        board: board.clone(),
    };
    let mut b = BoardBuilder::from_board(board.clone());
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
    edit(&mut b);
    let edited = b.build();
    let template = std::fs::read(path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(path).unwrap();
    let again = tr_conn::sync::diff(design, &back, &opts);
    let rows = again
        .changes
        .iter()
        .map(|c| format!("{} {}", c.kind.group().title(), c.kind.object()))
        .collect();
    (edited, back, rows)
}

fn stream(path: &std::path::Path, name: &str) -> Vec<u8> {
    let mut c = cfb::open(path).unwrap();
    let mut v = Vec::new();
    if let Ok(mut s) = c.open_stream(name) {
        s.read_to_end(&mut v).unwrap();
    }
    v
}

fn has_stream(path: &std::path::Path, name: &str) -> bool {
    cfb::open(path).unwrap().is_stream(name)
}

fn header(path: &std::path::Path, stem: &str) -> u32 {
    let h = stream(path, &format!("/{stem}/Header"));
    u32::from_le_bytes([h[0], h[1], h[2], h[3]])
}

fn all_streams(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::open(path).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut v = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut v).unwrap();
            (n, v)
        })
        .collect()
}

/// Records of a binary per-kind stream (`u8 kind | u32 len | body`): the bodies.
fn bin_records(d: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= d.len() {
        let n = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        out.push(d[i + 5..i + 5 + n].to_vec());
        i += 5 + n;
    }
    out
}

fn text_records(d: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= d.len() {
        let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        out.push(String::from_utf8_lossy(&d[i + 4..i + 4 + n]).to_string());
        i += 4 + n;
    }
    out
}

fn u16_at(r: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([r[o], r[o + 1]])
}

/// Index of the `Components6` record of `des` (components are read in record order).
fn comp_index(b: &Board, des: &str) -> u16 {
    b.components()
        .iter()
        .position(|c| c.designator == des)
        .unwrap() as u16
}

fn mil(v: f64) -> tr_model::Coord {
    tr_model::units::mil(v)
}

#[test]
fn the_library_footprints_carry_a_via_bodies_and_a_model() {
    let (dir, _) = sample("lib");
    let lib = libs(&dir);
    let f = |n: &str| lib.iter().find(|f| f.name == n).unwrap();
    let a = f("R0603B").placed(BODY_LIB);
    assert_eq!(
        (
            a.parts.pads.len(),
            a.parts.vias.len(),
            a.parts.bodies.len(),
            a.left_out
        ),
        (2, 1, 2, 0)
    );
    let v = &a.parts.vias[0];
    assert_eq!(
        (v.position, v.diameter, v.hole, v.net, v.component),
        (Point::new(0, mil(45.0)), mil(24.0), mil(12.0), None, None)
    );
    assert_eq!(a.parts.copper, 2);
    let c = f("C0603M").placed(BODY_LIB);
    assert_eq!((c.parts.bodies.len(), c.left_out), (1, 0));
    assert_eq!(
        c.parts.bodies[0].model,
        BodyModel::Step {
            model_id: SAMPLE_MODEL_ID.into()
        }
    );
    assert_eq!(f("C0603M").board.embedded_models().len(), 1);
    // the straight-edged body in the older record form is placed (Q-154 part 1, RefEDA session Item 6i)
    let o = f("R0603V").placed(BODY_LIB);
    assert_eq!(f("R0603V").board.bodies().len(), 1);
    assert_eq!((o.parts.bodies.len(), o.left_out), (1, 0));
    // every part placed from one footprint shares one copy of its records
    let again = f("C0603M").placed(BODY_LIB);
    assert!(std::sync::Arc::ptr_eq(&c.records, &again.records));
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-154 part 1 (RefEDA session Item 6i): a library body in the older record form (outline in
/// `MAINCONTOURVERTEXCOUNT` / `VX<n>` keys) goes to the board in the board form – `V7_LAYER` first, `CAVITYHEIGHT=0mil`,
/// texture keys, an extruded model with `MODEL.2D` at the outline's centre, no `VX<n>` keys – in both body streams,
/// and reads back as the same body; a second save changes nothing.
#[test]
fn a_library_body_in_the_older_form_is_saved_in_the_board_form() {
    let (dir, path) = sample("oldform");
    let lib = libs(&dir);
    let d = design(vec![r1(), two_pins("R2", "R0603V")]);
    let (edited, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    let r2 = back.component_by_designator("R2").unwrap();
    let bodies = back.component_parts(r2.id).bodies;
    assert_eq!(bodies.len(), 1);
    let e2 = edited.component_by_designator("R2").unwrap();
    assert_eq!(
        edited.component_parts(e2.id).bodies[0].outline,
        bodies[0].outline
    );
    for name in ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"] {
        let data = stream(&path, name);
        let text = String::from_utf8_lossy(&data).to_string();
        let at = text
            .find("V7_LAYER=MECHANICAL13|")
            .unwrap_or_else(|| panic!("{name}: {text}"));
        let rec = &text[at..];
        let rec = &rec[..rec.find('\0').unwrap()];
        for want in [
            "|KIND=0|",
            "|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil|STANDOFFHEIGHT=",
            "|BODYPROJECTION=0|",
            "|TEXTURESIZEX=0.0001mil|",
            "|MODEL.EMBED=FALSE|MODEL.NAME=|MODEL.2D.X=",
            "|MODEL.3D.ROTZ=0.000|MODEL.3D.DZ=0mil|MODEL.MODELTYPE=0|MODEL.EXTRUDED.MINZ=",
        ] {
            assert!(rec.contains(want), "{name}: {want} not in {rec}");
        }
        for gone in ["MAINCONTOURVERTEXCOUNT", "|VX0=", "|KIND0="] {
            assert!(!rec.contains(gone), "{name}: {gone} in {rec}");
        }
        let id = rec
            .split('|')
            .find_map(|kv| kv.strip_prefix("MODELID="))
            .unwrap();
        assert!(id.starts_with('{') && id.len() == 38, "{id}");
    }
    // the body's model origin is the centre of its outline (component at its placed position, not turned)
    let (x0, x1) = (
        bodies[0]
            .outline
            .vertices
            .iter()
            .map(|v| v.p.x)
            .min()
            .unwrap(),
        bodies[0]
            .outline
            .vertices
            .iter()
            .map(|v| v.p.x)
            .max()
            .unwrap(),
    );
    let (y0, y1) = (
        bodies[0]
            .outline
            .vertices
            .iter()
            .map(|v| v.p.y)
            .min()
            .unwrap(),
        bodies[0]
            .outline
            .vertices
            .iter()
            .map(|v| v.p.y)
            .max()
            .unwrap(),
    );
    let c = bodies[0].position;
    assert!(
        (c.x - (x0 + x1) / 2).abs() <= 254 && (c.y - (y0 + y1) / 2).abs() <= 254,
        "{c:?} {x0} {x1} {y0} {y1}"
    );
    // a second save of the reopened board keeps the body as it is
    let before = stream(&path, "/ComponentBodies6/Data");
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&back, &template, &path).unwrap();
    assert_eq!(stream(&path, "/ComponentBodies6/Data"), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_part_placed_from_a_library_has_its_via_and_bodies_after_save_and_reopen() {
    let (dir, path) = sample("place");
    let lib = libs(&dir);
    // the sample board has no stream of 3D bodies: the save makes them
    assert!(!has_stream(&path, "/ComponentBodies6/Data"));
    let d = design(vec![r1(), two_pins("R2", "R0603B")]);
    let (edited, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    let r2 = back.component_by_designator("R2").unwrap();
    let parts = back.component_parts(r2.id);
    assert_eq!(
        (parts.pads.len(), parts.vias.len(), parts.bodies.len()),
        (2, 1, 2)
    );
    // the via stands 45 mil above the part's origin, through the board, without a net, owned by the part
    let v = &parts.vias[0];
    assert_eq!(v.position, r2.position + Point::new(0, mil(45.0)));
    assert!(v.is_through(back.copper_count()));
    assert_eq!((v.net, v.component), (None, Some(r2.id)));
    // the bodies: the box centred on the part, 0 … 18 mil, on the part's side
    let boxy = parts
        .bodies
        .iter()
        .find(|b| b.overall == mil(18.0))
        .expect("the extruded body");
    assert_eq!(
        (boxy.position, boxy.standoff, boxy.side),
        (r2.position, 0, Side::Top)
    );
    assert_eq!(boxy.outline.bbox().center(), r2.position);
    // what the file holds: one more via with the component's index and no net, two bodies in both body streams
    assert_eq!(header(&path, "Vias6"), 2);
    let vias = bin_records(&stream(&path, "/Vias6/Data"));
    let ix = comp_index(&back, "R2");
    assert_eq!(ix as usize, back.components().len() - 1);
    assert_eq!((u16_at(&vias[0], 7), u16_at(&vias[1], 7)), (0xffff, ix));
    assert_eq!(u16_at(&vias[1], 3), 0xffff);
    assert_eq!(header(&path, "ComponentBodies6"), 2);
    assert_eq!(header(&path, "ShapeBasedComponentBodies6"), 2);
    let plain = bin_records(&stream(&path, "/ComponentBodies6/Data"));
    let twin = bin_records(&stream(&path, "/ShapeBasedComponentBodies6/Data"));
    for (p, t) in plain.iter().zip(&twin) {
        assert_eq!(u16_at(p, 7), ix, "the body names the new component");
        // same head and properties; the twin's outline is (n + 1) 37-byte vertices where the plain one has n × 16
        let pl = u32::from_le_bytes([p[18], p[19], p[20], p[21]]) as usize;
        assert_eq!(p[..22 + pl], t[..22 + pl]);
        let n = u32::from_le_bytes(p[22 + pl..26 + pl].try_into().unwrap()) as usize;
        assert_eq!(p.len(), 26 + pl + 16 * n);
        assert_eq!(t.len(), 26 + pl + 37 * (n + 1));
    }
    // no model is needed for an extruded body or a cylinder
    assert!(!has_stream(&path, "/Models/Data"));
    // the board in the editor and the board read back are the same board
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first component of a board, with everything a footprint can hold, on a file without a storage for any of it.
#[test]
fn the_first_part_is_saved_on_a_board_file_without_the_storages_it_needs() {
    let (dir, path) = sample("first");
    let lib = libs(&dir);
    std::fs::write(&path, crate::first_objects::bare_board()).unwrap();
    let before = all_streams(&path);
    assert!(!before.iter().any(|(n, _)| n.starts_with("/Components6")));
    let d = design(vec![two_pins("R2", "R0603B")]);
    let (edited, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    let r2 = back.component_by_designator("R2").unwrap();
    let parts = back.component_parts(r2.id);
    let counts = (parts.pads.len(), parts.vias.len(), parts.bodies.len());
    assert_eq!(counts, (2, 1, 2));
    assert_eq!(header(&path, "Components6"), 1);
    assert_eq!(header(&path, "ComponentBodies6"), 2);
    assert_eq!(header(&path, "ShapeBasedComponentBodies6"), 2);
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    // the change order adds the nets of the part; every other stream of the file stays
    let after = all_streams(&path);
    for (n, data) in before.iter().filter(|(n, _)| !n.starts_with("/Nets6")) {
        assert!(after.contains(&(n.clone(), data.clone())), "{n} changed");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_placed_part_turned_and_flipped_before_the_save_takes_its_via_and_bodies_along() {
    let (dir, path) = sample("flip");
    let lib = libs(&dir);
    let d = design(vec![r1(), two_pins("R2", "R0603B")]);
    let (edited, back, rows) = eco(&path, &d, &lib, &|b| {
        let r2 = b.board().component_by_designator("R2").unwrap().clone();
        b.flip_component(r2.id, r2.position.x);
        b.rotate_component(r2.id, r2.position, 90.0);
        b.translate(r2.id, Point::new(mil(100.0), mil(-50.0)));
    });
    assert!(rows.is_empty(), "{rows:?}");
    let r2 = back.component_by_designator("R2").unwrap();
    assert_eq!(r2.side, Side::Bottom);
    let parts = back.component_parts(r2.id);
    assert_eq!((parts.vias.len(), parts.bodies.len()), (1, 2));
    // flipped about the vertical line through the origin the via stays above it; a quarter turn puts it to the left
    assert_eq!(
        parts.vias[0].position,
        r2.position + Point::new(mil(-45.0), 0)
    );
    assert!(parts.bodies.iter().all(|b| b.side == Side::Bottom));
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    // moved again after the reopen, the via and the bodies follow the part (a component of the FILE now)
    let mut b = BoardBuilder::from_board(back.clone());
    b.translate(r2.id, Point::new(mil(10.0), mil(20.0)));
    b.rotate_component(r2.id, r2.position + Point::new(mil(10.0), mil(20.0)), 90.0);
    let moved = b.build();
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&moved, &template, &path).unwrap();
    let (back2, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&moved, &back2),
        None
    );
    let r2b = back2.component_by_designator("R2").unwrap();
    assert_eq!(
        back2.component_parts(r2b.id).vias[0].position,
        r2b.position + Point::new(0, mil(-45.0))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_step_model_of_a_placed_body_is_embedded_once() {
    let (dir, path) = sample("model");
    let lib = libs(&dir);
    let packed = {
        let l = dir.join(BODY_LIB);
        stream(&l, "/Library/Models/0")
    };
    assert!(!packed.is_empty());
    // two parts of the footprint in one save: ONE model record, its data as stream Models/0
    let d = design(vec![
        r1(),
        two_pins("C1", "C0603M"),
        two_pins("C2", "C0603M"),
    ]);
    let (edited, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(header(&path, "Models"), 1);
    let recs = text_records(&stream(&path, "/Models/Data"));
    assert_eq!(recs.len(), 1);
    assert!(
        recs[0].starts_with(&format!(
            "|MODELSOURCE=Undefined|ID={SAMPLE_MODEL_ID}|ROTX="
        )),
        "{}",
        recs[0]
    );
    assert_eq!(stream(&path, "/Models/0"), packed);
    assert!(!has_stream(&path, "/Models/1"));
    let models = back.embedded_models();
    assert_eq!(models.len(), 1);
    assert_eq!(
        (models[0].id.as_str(), models[0].stream),
        (SAMPLE_MODEL_ID, Some(0))
    );
    let step: Vec<_> = back
        .bodies()
        .iter()
        .filter(|b| {
            b.model
                == BodyModel::Step {
                    model_id: SAMPLE_MODEL_ID.into(),
                }
        })
        .collect();
    assert_eq!(step.len(), 2);
    for des in ["C1", "C2"] {
        let c = back.component_by_designator(des).unwrap();
        assert!(step
            .iter()
            .any(|b| b.component == Some(c.id) && b.position == c.position));
    }
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    // the packed STEP text of the file is the model the library holds
    let raw = tr_io_refeda::pcbdoc::read_embedded_model_raw(&path, 0).unwrap();
    assert_eq!(raw, packed);
    // a third part in a later save: the board holds the model (same id, same default rotation) – no second record
    let d = design(vec![
        r1(),
        two_pins("C1", "C0603M"),
        two_pins("C2", "C0603M"),
        two_pins("C3", "C0603M"),
    ]);
    let (_, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(header(&path, "Models"), 1);
    assert_eq!(text_records(&stream(&path, "/Models/Data")).len(), 1);
    assert!(!has_stream(&path, "/Models/1"));
    assert_eq!(header(&path, "ComponentBodies6"), 3);
    assert_eq!(back.embedded_models().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removed_part_takes_its_via_and_bodies_along() {
    let (dir, path) = sample("remove");
    let lib = libs(&dir);
    let with = design(vec![
        r1(),
        two_pins("R2", "R0603B"),
        two_pins("R3", "R0603B"),
    ]);
    let (_, back, rows) = eco(&path, &with, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!((back.vias().len(), back.bodies().len()), (3, 4));
    // R2 (the middle component of the file) goes: its via and its two bodies go with it, R3 keeps its own
    let r3_before = {
        let c = back.component_by_designator("R3").unwrap();
        (c.position, back.component_parts(c.id).vias[0].position)
    };
    let r3_index_before = comp_index(&back, "R3");
    let without = design(vec![r1(), two_pins("R3", "R0603B")]);
    let (edited, back, rows) = eco(&path, &without, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    assert!(back.component_by_designator("R2").is_none());
    assert_eq!((back.vias().len(), back.bodies().len()), (2, 2));
    assert_eq!(header(&path, "Vias6"), 2);
    assert_eq!(header(&path, "ComponentBodies6"), 2);
    assert_eq!(header(&path, "ShapeBasedComponentBodies6"), 2);
    let r3 = back.component_by_designator("R3").unwrap();
    let parts = back.component_parts(r3.id);
    assert_eq!(
        (r3.position, parts.vias[0].position, parts.bodies.len()),
        (r3_before.0, r3_before.1, 2)
    );
    // R3 moved up by one in the file: its via and bodies name its new index
    let ix = comp_index(&back, "R3");
    assert_eq!(ix, r3_index_before - 1);
    let vias = bin_records(&stream(&path, "/Vias6/Data"));
    assert_eq!((u16_at(&vias[0], 7), u16_at(&vias[1], 7)), (0xffff, ix));
    for st in ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"] {
        assert!(bin_records(&stream(&path, st))
            .iter()
            .all(|b| u16_at(b, 7) == ix));
    }
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_with_placed_bodies_saved_without_a_change_is_stream_identical() {
    let (dir, path) = sample("same");
    let lib = libs(&dir);
    let d = design(vec![
        r1(),
        two_pins("R2", "R0603B"),
        two_pins("C1", "C0603M"),
    ]);
    let (_, back, rows) = eco(&path, &d, &lib, &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    let before = all_streams(&path);
    let template = std::fs::read(&path).unwrap();
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(&back, &template, &path).unwrap();
    assert_eq!(
        (stats.patched, stats.added, stats.deleted),
        (0, 0, 0),
        "{stats:?}"
    );
    assert_eq!(all_streams(&path), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Refused until Q-518: only the via's own record goes, everything else of the component stays.
#[test]
fn a_via_of_a_component_goes_without_it() {
    let (dir, path) = sample("one_via");
    let lib = libs(&dir);
    let d = design(vec![r1(), two_pins("R2", "R0603B")]);
    let (_, back, _) = eco(&path, &d, &lib, &|_| {});
    let before = std::fs::read(&path).unwrap();
    let records = bin_records(&stream(&path, "/Vias6/Data")).len();
    let r2 = back.component_by_designator("R2").unwrap().id;
    let via = back.component_parts(r2).vias[0].id;
    let mut b = BoardBuilder::from_board(back.clone());
    b.remove(via);
    let edited = b.build();
    tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &before, &path).unwrap();
    assert_eq!(
        bin_records(&stream(&path, "/Vias6/Data")).len(),
        records - 1
    );
    let (saved, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let r2 = saved.component_by_designator("R2").unwrap().id;
    let (is, was) = (
        saved.component_parts(r2),
        back.component_parts(back.component_by_designator("R2").unwrap().id),
    );
    assert_eq!(is.vias.len(), was.vias.len() - 1);
    assert_eq!(
        (is.pads.len(), is.tracks.len()),
        (was.pads.len(), was.tracks.len())
    );
    assert_eq!(
        (is.bodies.len(), is.texts.len()),
        (was.bodies.len(), was.texts.len())
    );
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &saved),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// RefEDA session Item 6i (Q-319): a placed extruded body whose part is turned and flipped keeps ROTZ 0 (the turn is
/// in its vertices), its origin is the centre of the box of the turned outline, BODYPROJECTION 0 → 1 on the flip and
/// it gets a new MODELID / CHECKSUM – the same text in both body streams.
#[test]
fn a_turned_and_flipped_extruded_body_keeps_rotz_and_takes_the_box_centre() {
    fn texts(path: &std::path::Path) -> Vec<String> {
        let plain = bin_records(&stream(path, "/ComponentBodies6/Data"));
        let twin = bin_records(&stream(path, "/ShapeBasedComponentBodies6/Data"));
        assert_eq!(plain.len(), twin.len());
        plain
            .iter()
            .zip(&twin)
            .map(|(p, t)| {
                let pl = u32::from_le_bytes([p[18], p[19], p[20], p[21]]) as usize;
                assert_eq!(
                    p[..22 + pl],
                    t[..22 + pl],
                    "both streams hold the same text"
                );
                String::from_utf8_lossy(&p[22..22 + pl]).to_string()
            })
            .collect()
    }
    fn key<'a>(t: &'a str, k: &str) -> &'a str {
        t.split('|')
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
            .unwrap_or_else(|| panic!("{k} not in {t}"))
            .trim_end_matches('\0')
    }
    let d = design(vec![r1(), two_pins("R2", "R0603V")]);
    // reference: placed, not turned
    let (dir0, path0) = sample("turn0");
    let (_, back0, rows) = eco(&path0, &d, &libs(&dir0), &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    let t0 = texts(&path0);
    assert_eq!(t0.len(), 1);
    // turned 30° and flipped to the bottom before the save
    let (dir, path) = sample("turn");
    let (edited, back, rows) = eco(&path, &d, &libs(&dir), &|b| {
        let r2 = b.board().component_by_designator("R2").unwrap().clone();
        b.flip_component(r2.id, r2.position.x);
        b.rotate_component(r2.id, r2.position, 30.0);
        // as the editor does after a turn by a free angle (tr-ui)
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, r2.id);
    });
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    let t = texts(&path);
    assert_eq!(t.len(), 1);
    let r2 = back.component_by_designator("R2").unwrap();
    let body = &back.component_parts(r2.id).bodies[0];
    assert_eq!(body.model, BodyModel::Extruded);
    assert_eq!(body.rotation, [0.0, 0.0, 0.0]);
    assert_eq!(key(&t[0], "MODEL.3D.ROTZ"), "0.000");
    assert_eq!(key(&t[0], "MODEL.2D.ROTATION"), "0.000");
    assert_eq!(
        (key(&t0[0], "BODYPROJECTION"), key(&t[0], "BODYPROJECTION")),
        ("0", "1")
    );
    assert_ne!(key(&t0[0], "MODELID"), key(&t[0], "MODELID"));
    assert_ne!(key(&t0[0], "MODEL.CHECKSUM"), key(&t[0], "MODEL.CHECKSUM"));
    // the outline really turned (not an axis-parallel box any more) and the origin is the centre of its box
    let b0 = &back0
        .component_parts(back0.component_by_designator("R2").unwrap().id)
        .bodies[0];
    assert_ne!(body.outline.bbox().width(), b0.outline.bbox().width());
    assert_eq!(Some(body.position), body.extruded_origin());
    let c = body.outline.bbox().center();
    assert!((body.position.x - c.x).abs() <= 254 && (body.position.y - c.y).abs() <= 254);
    let _ = std::fs::remove_dir_all(&dir0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-321 (RefEDA session Item 6i): an older-form library body with arc vertices goes to the board with
/// `ISSHAPEBASED=TRUE`, the plain ring as the library polygonized it and the shape-based twin with the arcs kept
/// (line vertices zero after x / y, the closing vertex = vertex 0 with the library's centre and angles); turned
/// 30° and flipped, the arcs turn, the closing vertex keeps them and both streams keep one text (`MODEL.2D` from the
/// polygon); a second save changes nothing.
#[test]
fn an_older_form_library_body_with_arcs_keeps_its_arcs_on_the_board() {
    fn recs(path: &std::path::Path) -> (Vec<u8>, Vec<u8>) {
        let plain = bin_records(&stream(path, "/ComponentBodies6/Data"));
        let twin = bin_records(&stream(path, "/ShapeBasedComponentBodies6/Data"));
        assert_eq!((plain.len(), twin.len()), (1, 1));
        let pl =
            u32::from_le_bytes([plain[0][18], plain[0][19], plain[0][20], plain[0][21]]) as usize;
        assert_eq!(
            plain[0][..22 + pl],
            twin[0][..22 + pl],
            "both streams hold the same text"
        );
        (plain[0].clone(), twin[0].clone())
    }
    // (is arc, x, y, cx, cy, r, sa, ea) per 37-byte vertex, and the plain point count
    type V = (u8, i32, i32, i32, i32, i32, f64, f64);
    fn ring(p: &[u8], t: &[u8]) -> (usize, Vec<V>, String) {
        let pl = u32::from_le_bytes([p[18], p[19], p[20], p[21]]) as usize;
        let o = 22 + pl;
        let np = u32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]]) as usize;
        assert_eq!(p.len(), o + 4 + np * 16);
        let n = u32::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]) as usize;
        assert_eq!(t.len(), o + 4 + (n + 1) * 37);
        let i = |a: usize| i32::from_le_bytes(t[a..a + 4].try_into().unwrap());
        let f = |a: usize| f64::from_le_bytes(t[a..a + 8].try_into().unwrap());
        let vs = (0..=n)
            .map(|k| {
                let v = o + 4 + k * 37;
                (
                    t[v],
                    i(v + 1),
                    i(v + 5),
                    i(v + 9),
                    i(v + 13),
                    i(v + 17),
                    f(v + 21),
                    f(v + 29),
                )
            })
            .collect();
        (np, vs, String::from_utf8_lossy(&p[22..o]).to_string())
    }
    let d = design(vec![r1(), two_pins("R2", "R0603A")]);
    let (dir0, path0) = sample("arcs0");
    let (edited0, back0, rows) = eco(&path0, &d, &libs(&dir0), &|_| {});
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited0, &back0),
        None
    );
    let (p0, t0) = recs(&path0);
    let (np, v0, text0) = ring(&p0, &t0);
    assert!(
        text0.contains("|ISSHAPEBASED=TRUE|CAVITYHEIGHT=0mil|"),
        "{text0}"
    );
    assert!(
        !text0.contains("MAINCONTOURVERTEXCOUNT") && !text0.contains("|CX0="),
        "{text0}"
    );
    // 8 vertices, 4 arcs of 10 mil / 90° at 0.5 mil: start + 3 polygon points + end each, 4 straight vertices
    assert_eq!((v0.len(), np), (9, 4 * 5 + 4));
    assert_eq!(v0.iter().take(8).filter(|v| v.0 == 1).count(), 4);
    for v in v0.iter().take(8).filter(|v| v.0 == 0) {
        assert_eq!((v.3, v.4, v.5, v.6, v.7), (0, 0, 0, 0.0, 0.0), "{v:?}");
    }
    let (a, z) = (v0[0], v0[8]);
    assert_eq!(
        (a.0, a.1, a.2, a.5, a.6, a.7),
        (z.0, z.1, z.2, z.5, z.6, z.7)
    );
    // the closing vertex keeps the library centre (-30, -10 mil), vertex 0 has the placed one
    assert_eq!((z.3, z.4), (-300_000, -100_000));
    assert_ne!((a.3, a.4), (z.3, z.4));
    assert_eq!((a.6, a.7), (180.0, 270.0));
    let back_r2 = back0.component_by_designator("R2").unwrap();
    assert_eq!(back0.component_parts(back_r2.id).bodies.len(), 1);
    // turned 30° and flipped before the save
    let (dir, path) = sample("arcs");
    let (edited, back, rows) = eco(&path, &d, &libs(&dir), &|b| {
        let r2 = b.board().component_by_designator("R2").unwrap().clone();
        b.flip_component(r2.id, r2.position.x);
        b.rotate_component(r2.id, r2.position, 30.0);
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, r2.id);
    });
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&edited, &back),
        None
    );
    let (p, t) = recs(&path);
    let (np1, v1, text1) = ring(&p, &t);
    assert_eq!(np1, np);
    assert!(
        text1.contains("|BODYPROJECTION=1|") && text1.contains("|MODEL.3D.ROTZ=0.000|"),
        "{text1}"
    );
    assert_ne!((v1[0].6, v1[0].7), (180.0, 270.0), "the arc turned");
    assert_eq!(
        (v1[8].3, v1[8].4, v1[8].6, v1[8].7),
        (z.3, z.4, 180.0, 270.0),
        "closing vertex as in the library"
    );
    // a second save of the reopened board keeps both body streams as they are
    let before = (
        stream(&path, "/ComponentBodies6/Data"),
        stream(&path, "/ShapeBasedComponentBodies6/Data"),
    );
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbwrite::write_pcbdoc(&back, &template, &path).unwrap();
    assert_eq!(
        (
            stream(&path, "/ComponentBodies6/Data"),
            stream(&path, "/ShapeBasedComponentBodies6/Data")
        ),
        before
    );
    let _ = std::fs::remove_dir_all(&dir0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The polygon rule of an arc in a body ring (Item 6i, measured body: r 24.5521 mil, 181.107° → 271.097°,
/// `ARCRESOLUTION=0.5mil`): 4 points at the middle angles of 4 steps, radius r / cos(step / 2) – the first one
/// 25.033 mil from the centre at 192.357°, as RefEDA stored it.
#[test]
fn an_arc_of_a_body_ring_is_cut_as_refeda_cuts_it() {
    let p = tr_io_refeda::pcblib::arc_ring_points_for_test(
        (69843307.0, 11154726.0),
        245521.0,
        181.106932684751,
        271.096998916095,
        5000.0,
    );
    let want = [
        (6959.8776, 1110.1161),
        (6963.7882, 1101.1669),
        (6970.8256, 1094.3951),
        (6979.9185, 1090.8316),
    ];
    assert_eq!(p.len(), want.len());
    for ((x, y), (wx, wy)) in p.iter().zip(want) {
        assert!(
            (x / 1e4 - wx).abs() < 2e-4 && (y / 1e4 - wy).abs() < 2e-4,
            "{x} {y}"
        );
    }
}
