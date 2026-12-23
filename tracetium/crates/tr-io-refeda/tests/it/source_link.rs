//! The schematic link of a placed footprint (QUEUE Q-044): the PcbDoc reader keeps the `SOURCE…` keys of a
//! `Components6` record in `Component::source`; a copy of a component is not linked.
use tr_model::{BoardBuilder, SourceLink};

#[test]
fn reader_keeps_the_source_keys_and_a_copy_is_not_linked() {
    let dir = std::env::temp_dir().join(format!("tr_source_link_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let r1 = board.component_by_designator("R1").unwrap();
    // the sample record has SOURCEDESIGNATOR / SOURCEDESCRIPTION / SOURCELIBREFERENCE and the unique id path of R1
    // on the child sheet (sheet symbol CHILDSHT of the top sheet – the sample project is in sync with its board)
    assert_eq!(
        r1.source,
        Some(SourceLink {
            unique_id: "\\CHILDSHT\\ABCDEFGH".into(),
            hierarchical_path: String::new(),
            footprint_library: String::new(),
            component_library: String::new(),
            lib_reference: "RES".into(),
            description: "Resistor".into(),
        })
    );
    let mut b = BoardBuilder::from_board(board.clone());
    let id = r1.id;
    b.component_mut(id)
        .unwrap()
        .source
        .as_mut()
        .unwrap()
        .unique_id = "\\AAAAAAAA".into();
    let linked = b.board().component(id).unwrap().clone();
    let parts = b.board().component_parts(id);
    let copy = b.add_component_copy(&linked, &parts);
    let c = b.board().component(copy).unwrap();
    assert_eq!(
        c.source.as_ref().unwrap().unique_id,
        "",
        "a copy is not the schematic part"
    );
    assert_eq!(c.source.as_ref().unwrap().lib_reference, "RES");
    assert_eq!(
        b.board()
            .component(id)
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .unique_id,
        "\\AAAAAAAA"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
