//! Lengths of wires taken from the 3D view, and the wire list of an assembly.
use super::assembly_3d::show_3d;
use super::assembly_cables::{cabled, laid};
use super::assembly_harness::joined;
use egui_kittest::kittest::Queryable;
use tr_model::units::UNITS_PER_MM;
use tr_ui::assembly_canvas::ViewMode;
use tr_ui::assembly_cmds::AsmCmd;
use tr_ui::assembly_harness_edit::Col;
use tr_ui::assembly_parts::Field;

/// A small box.
const BOX: &[u8] = include_bytes!("../../../tr-io-refeda/src/sample_box.step");

/// The length of a line through `points`, mm.
fn long(points: &[[f64; 3]]) -> f64 {
    let step = |w: &[[f64; 3]]| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>();
    points.windows(2).map(|w| step(w).sqrt()).sum()
}

#[test]
fn wires_take_their_lengths_from_the_cable_laid_in_3d() {
    let (mut h, k) = cabled("wl-take");
    let tube = laid(&mut h, &k);
    let id = tube.id.harness;
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.select_harness(id);
    doc.set_view_mode(ViewMode::Tables);
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    let ways = doc.wire_ways(id).unwrap();
    assert_eq!(ways.len(), 2);
    // a wire is about as long as the middle of its cable; at the ends it goes to its own pin
    let middle = long(&tube.points);
    for way in ways.values() {
        assert!((way.unwrap() - middle).abs() < 6.0, "{way:?} {middle}");
    }

    h.get_by_label("Take Lengths from 3D").click();
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(
        doc.undo_label(),
        Some("Take Lengths of 2 Wires of W1 from 3D")
    );
    for w in &doc.harness_read(id).unwrap().wires {
        let mm = (ways[&w.id].unwrap() + 20.0).ceil() as i64;
        assert_eq!(w.length, mm * UNITS_PER_MM);
    }

    // a wire shorter than its way is only told; one undo step brings the lengths back
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.undo();
    assert!(doc
        .harness_read(id)
        .unwrap()
        .wires
        .iter()
        .all(|w| w.length == 0));

    // the board moves: the ways are not those of the assembly any more, until the 3D view lays them again
    let board = doc.rows()[1];
    let place = [0, 90 * UNITS_PER_MM, 0];
    doc.ed.set_origin(board, place).unwrap();
    assert!(doc.wire_ways(id).is_none());
    let all: Vec<_> = ways.keys().copied().collect();
    let why = doc.take_lengths(id, &all, "20").unwrap_err();
    assert!(why.starts_with("Show the 3D view first"), "{why}");
    show_3d(&mut h);
    laid(&mut h, &k);
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let further = doc.wire_ways(id).unwrap();
    assert!(all.iter().all(|w| further[w] > ways[w]));
    assert!(doc.take_lengths(id, &all, "a bit").is_err());
    for far in ["1000001", "92233720368", "1e300"] {
        let why = doc.take_lengths(id, &all, far).unwrap_err();
        assert!(why.contains("greatest length"), "{far}: {why}");
    }
    assert_eq!(doc.take_lengths(id, &all[..1], "0"), Ok(0));
    let now = doc.harness_read(id).unwrap();
    assert_eq!(now.wires.iter().filter(|w| w.length > 0).count(), 1);
}

#[test]
fn another_step_file_of_a_part_ends_the_lengths_until_the_cables_are_laid_again() {
    let (mut h, k) = cabled("wl-step");
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    for name in ["Case.step", "Other.step"] {
        std::fs::write(doc.dir().join(name), BOX).unwrap();
    }
    let part = doc.add_part_file("Case.step".as_ref()).unwrap();
    let place = [-60, 0, 60].map(|mm| mm * UNITS_PER_MM);
    doc.ed.set_origin(part, place).unwrap();
    show_3d(&mut h);
    let id = laid(&mut h, &k).id.harness;
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.set_view_mode(ViewMode::Tables);
    assert!(doc.wire_ways(id).is_some());
    doc.set_part_text(part, Field::File, "Other.step").unwrap();
    assert!(doc.wire_ways(id).is_none());
    show_3d(&mut h);
    laid(&mut h, &k);
    assert!(h.state().assembly_docs[&k].wire_ways(id).is_some());
}

#[test]
fn the_wire_list_names_every_wire_and_counts_the_parts() {
    let (mut app, k, ends) = joined("wl-list");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    assert!(!AsmCmd::WireList.enabled(doc));
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    assert!(AsmCmd::WireList.enabled(doc));
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let wires: Vec<_> = {
        let h = doc.harness_read(w1).unwrap();
        h.wires_in_order().iter().map(|w| w.id).collect()
    };
    doc.set_wires(w1, &wires, Col::Area, "0.35").unwrap();
    doc.set_wires(w1, &wires[..1], Col::Colour, "red").unwrap();
    doc.set_wires(w1, &wires[..1], Col::Length, "123").unwrap();
    doc.edit_harness(w1, "Parts", |h| {
        h.connectors[0].mpn = "XHP-3".into();
        h.connectors[0].maker = "A, B".into();
        Ok(())
    })
    .unwrap();
    // the same file once more: a second cable
    let file = doc.assembly().harness(w1).unwrap().file.clone();
    doc.add_harness_file(file.as_ref()).unwrap();

    let files = app.assembly_wire_list(&k);
    let doc = &app.assembly_docs[&k];
    let dir = doc.dir().join("Project Outputs for Sys/Wire List");
    let names = ["Sys Wire List.csv", "Sys Harness Parts.csv"];
    assert_eq!(files, names.map(|n| dir.join(n)));
    let [list, parts] = [&files[0], &files[1]].map(|f| std::fs::read_to_string(f).unwrap());
    let list: Vec<&str> = list.lines().collect();
    assert_eq!(list.len(), 5);
    assert_eq!(
        list[1],
        "W1,P1.1,MB1:J1,VIN,P2.1,MB2:J2,VIN,VIN,red,0.35,,123,,,"
    );
    assert_eq!(
        list[3], "W2,P1.1,,,P2.1,,,VIN,red,0.35,,123,,,",
        "not plugged in"
    );
    let has = |line: &str| assert!(parts.lines().any(|l| l == line), "{line}\n{parts}");
    has("Housing,XHP-3,\"A, B\",2 cavities,2,pcs,\"W1, W2\"");
    // a contact for each cavity a wire goes to: 2 wires, 2 ends, 2 cables
    has("Contact,,,,8,pcs,\"W1, W2\"");
    has("Wire,,,\"red, 0.35 mm2\",0.25,m,\"W1, W2\"");
    has("Wire without a length,,,0.35 mm2,2,pcs,\"W1, W2\"");
    let said = app.messages.join("\n");
    assert!(
        said.contains("Wire List of Sys: 4 wires of 2 harnesses"),
        "{said}"
    );
    assert!(said.contains("2 wires are without a length"), "{said}");
}

#[test]
fn reload_boards_names_the_harness_with_changes_it_keeps() {
    let (mut app, k, ends) = joined("wl-reload");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    app.assembly_reload(&k);
    assert!(!app.messages.join("\n").contains("not read again"));

    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let wire = doc.harness_read(w1).unwrap().wires[0].id;
    doc.set_wires(w1, &[wire], Col::Colour, "red").unwrap();
    let file = doc.assembly().harness(w1).unwrap().file.clone();
    app.assembly_reload(&k);
    let said = app.messages.join("\n");
    assert!(said.contains("not saved: Harnesses/W1.TrHar"), "{said}");

    // taken out and added again it still has its change
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.select_harness(w1);
    doc.remove_selected_harness().unwrap();
    let again = doc.add_harness_file(file.as_ref()).unwrap();
    let h = doc.harness_read(again).unwrap();
    assert!(h.wires.iter().any(|w| w.colour == "red"));
}
