//! Parts that come from KiCad files without a reference text (Q-137) still have their designator and comment strings in
//! a saved PcbDoc: RefEDA would name them "Designator1" and lose their names.
use std::path::Path;
use tr_conn::sync::{self, Footprint, FootprintSource, Placement, SyncOptions};
use tr_io_refeda::{pcbdoc::read_pcbdoc, pcblib::LibFootprint, pcbwrite::write_pcbdoc, sample};
use tr_model::{Board, BoardBuilder, ComponentId, Point, TextRole};

const PADS: &str = r#"(pad "1" smd rect (at -0.8 0) (size 0.9 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 0.8 0) (size 0.9 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))"#;

struct Lib(Vec<LibFootprint>);

impl FootprintSource for Lib {
    fn find(&self, name: &str, _library: &str) -> Result<Footprint, String> {
        let f = self.0.iter().find(|f| f.name == name).ok_or("not found")?;
        let p = f.placed("Sample.PcbLib");
        Ok(Footprint {
            component: p.component,
            parts: p.parts,
            records: Some(p.records),
            own_texts: false,
        })
    }
}

fn part(designator: &str, footprint: &str) -> tr_conn::CompiledComponent {
    let uid = format!("\\UID{designator:_>5}");
    tr_conn::CompiledComponent {
        designator: designator.into(),
        source_designator: designator.into(),
        uid_path: uid.clone(),
        uid_paths: vec![uid],
        hierarchy: vec![],
        comment: "4k7".into(),
        footprint: footprint.into(),
        footprint_library: "Sample.PcbLib".into(),
        lib_reference: "RES".into(),
        description: String::new(),
        kind: tr_model::ComponentKind::Standard,
        doc: "Child.SchDoc".into(),
        objects: vec![],
        pins: vec![("1".into(), None), ("2".into(), None)],
        back: Default::default(),
        parameters: Vec::new(),
    }
}

fn names(b: &Board, c: ComponentId) -> Vec<(TextRole, String)> {
    let own = b.texts().iter().filter(|t| t.component == Some(c));
    let own = own.filter(|t| t.role != TextRole::Free && !t.text.starts_with('.'));
    own.map(|t| (t.role, t.text.clone())).collect()
}

fn named(designator: &str) -> Vec<(TextRole, String)> {
    let text = |role, s: &str| (role, s.to_string());
    vec![
        text(TextRole::Designator, designator),
        text(TextRole::Comment, "4k7"),
    ]
}

fn save(b: &Board, path: &Path) -> Board {
    let template = std::fs::read(path).unwrap();
    write_pcbdoc(b, &template, path).unwrap();
    read_pcbdoc(path).unwrap().0
}

#[test]
fn a_part_from_a_kicad_file_without_a_reference_text_keeps_its_name() {
    let dir = std::env::temp_dir().join(format!("tr-ui-kicad-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = sample::write_sample_project(&dir).unwrap();
    let folder = prj.parent().unwrap().to_path_buf();
    let file = dir.join("BARE.kicad_mod");
    let text = format!("(footprint \"BARE\" (version 20241229) (layer \"F.Cu\")\n  {PADS})");
    std::fs::write(&file, text).unwrap();
    let mut app = tr_ui::TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    p.import_footprint(&file, "Sample.PcbLib", None).unwrap();

    // placed by an update from the schematic
    let board = folder.join("Placed.PcbDoc");
    std::fs::write(&board, tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap()).unwrap();
    let lib = Lib(tr_io_refeda::pcblib::read_pcblib(&folder.join("Sample.PcbLib")).unwrap());
    let design = tr_conn::Netlist {
        components: vec![part("R5", "BARE")],
        ..Default::default()
    };
    let (b, _) = read_pcbdoc(&board).unwrap();
    let mut list = sync::diff(&design, &b, &SyncOptions::default());
    let mut e = BoardBuilder::from_board(b);
    sync::execute(&mut list, &design, &mut e, &lib, &Placement::default());
    assert!(list.changes.iter().all(|c| c.done == Some(Ok(()))));
    let placed = save(&e.build(), &board);
    let r5 = placed.component_by_designator("R5").unwrap().id;
    assert_eq!(names(&placed, r5), named("R5"));

    // another footprint for a part that has no strings
    let mut bare = BoardBuilder::from_board(placed.clone());
    for t in placed.texts().iter().filter(|t| t.component == Some(r5)) {
        bare.remove(t.id);
    }
    let bare = bare.build();
    let other = tr_conn::Netlist {
        components: vec![part("R5", "R0603")],
        ..Default::default()
    };
    let mut list = sync::diff(&other, &bare, &SyncOptions::default());
    let mut e = BoardBuilder::from_board(bare);
    sync::execute(&mut list, &other, &mut e, &lib, &Placement::default());
    let swapped = e.build();
    let new = swapped.component_by_designator("R5").unwrap();
    assert_eq!(new.footprint, "R0603");
    assert_eq!(names(&swapped, new.id), named("R5"));

    // copied from a KiCad board that keeps the part's name on no layer of the board, so there is no text of it
    let pcb = format!(
        "(kicad_pcb (version 20241229) (generator \"hand\")\n (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))\n \
         (footprint \"BARE\" (layer \"F.Cu\") (at 50 50)\n  (property \"Reference\" \"R9\" (at 0 0)) (property \"Value\" \"4k7\" (at 0 0))\n  {PADS}))"
    );
    let k = tr_io_kicad::pcb_read::read_pcb_bytes("k", pcb.into_bytes()).unwrap();
    let r9 = k.board.component_by_designator("R9").unwrap().id;
    assert!(names(&k.board, r9).is_empty());
    let clip = tr_edit::BoardEditor::new(k.board.clone()).copy(&[r9.into()]);
    let mut ed = tr_edit::BoardEditor::new(placed);
    let new = ed.paste(&clip, Point::ORIGIN, "Paste");
    let copy = ComponentId(new[0].0);
    let name = ed.board.component(copy).unwrap().designator.clone();
    assert_eq!(name, "R10", "the next free number");
    assert_eq!(names(&ed.board, copy), named("R10"));
    let template = std::fs::read(&board).unwrap();
    // its footprint is not one of this file, so the writer refuses it: no part without a name gets into a file
    let refused = write_pcbdoc(&ed.board, &template, &board).unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("added component R10"), "{refused}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The sample board as a file whose components have no texts at all (what another tool may leave).
fn without_texts(path: &Path) {
    sample::write_sample_pcbdoc(path).unwrap();
    let mut c = cfb::open_rw(path).unwrap();
    c.create_stream("/Texts6/Data").unwrap();
    let mut header = c.create_stream("/Texts6/Header").unwrap();
    std::io::Write::write_all(&mut header, &0u32.to_le_bytes()).unwrap();
    drop(header);
    c.flush().unwrap();
}

/// A copy of a part without strings and a part whose footprint is changed are in the SAVED file with their names.
/// `TR_NAMES_DUMP` = a folder that keeps the saved boards.
#[test]
fn a_pasted_part_and_a_changed_footprint_are_saved_with_their_names() {
    let dir = std::env::temp_dir().join(format!("tr-ui-saved-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let keep = |path: &Path| {
        if let Some(to) = std::env::var_os("TR_NAMES_DUMP") {
            std::fs::copy(path, Path::new(&to).join(path.file_name().unwrap())).unwrap();
        }
    };
    let sampled = dir.join("Sample.PcbDoc");
    sample::write_sample_pcbdoc(&sampled).unwrap();
    keep(&sampled);

    let pasted = dir.join("Pasted.PcbDoc");
    without_texts(&pasted);
    let (b, _) = read_pcbdoc(&pasted).unwrap();
    let parts = ["R1", "MH1"].map(|d| b.component_by_designator(d).unwrap().id);
    assert!(parts.iter().all(|c| names(&b, *c).is_empty()));
    let mut ed = tr_edit::BoardEditor::new(b);
    let clip = ed.copy(&parts.map(Into::into));
    let step = Point::new(tr_model::mil(300.0), tr_model::mil(100.0));
    let new = ed.paste(&clip, step, "Paste");
    let designators: Vec<String> = new
        .iter()
        .map(|id| ed.board.component(ComponentId(id.0)).unwrap())
        .map(|c| c.designator.clone())
        .collect();
    let back = save(&ed.board, &pasted);
    keep(&pasted);
    assert_eq!(designators.len(), 2);
    for d in &designators {
        let c = back.component_by_designator(d).unwrap();
        let has = names(&back, c.id);
        assert_eq!(has.len(), 2, "{d}: {has:?}");
        assert_eq!(has[0], (TextRole::Designator, d.clone()));
    }

    let swapped = dir.join("Swapped.PcbDoc");
    without_texts(&swapped);
    let other = dir.join("Sample0805.PcbLib");
    sample::write_sample_0805_pcblib(&other).unwrap();
    let lib = Lib(tr_io_refeda::pcblib::read_pcblib(&other).unwrap());
    let (b, _) = read_pcbdoc(&swapped).unwrap();
    let mut r1 = part("R1", "R0805");
    let link = b.component_by_designator("R1").unwrap().source.clone();
    r1.uid_path = link.unwrap().unique_id;
    r1.uid_paths = vec![r1.uid_path.clone()];
    let design = tr_conn::Netlist {
        components: vec![r1],
        ..Default::default()
    };
    let mut list = sync::diff(&design, &b, &SyncOptions::default());
    let mut e = BoardBuilder::from_board(b);
    sync::execute(&mut list, &design, &mut e, &lib, &Placement::default());
    let back = save(&e.build(), &swapped);
    keep(&swapped);
    let r1 = back.component_by_designator("R1").unwrap();
    assert_eq!(r1.footprint, "R0805");
    let has = names(&back, r1.id);
    assert_eq!(has.len(), 2, "{has:?}");
    assert_eq!(has[0], (TextRole::Designator, "R1".into()));
    let _ = std::fs::remove_dir_all(dir);
}
