//! Q-494: Project › Variants › Manage Variants… – the window, the project file it writes and what follows the variants
//! (bill of materials, pick and place, paste, 3D view).
use egui_kittest::{
    kittest::{NodeT, Queryable},
    Harness,
};
use std::path::{Path, PathBuf};
use tr_io_refeda::project::{parse_variants, project_text};
use tr_ui::variants::Fit;
use tr_ui::{OutputKind, TracetiumApp};

type H = Harness<'static, TracetiumApp>;
const PCB: &str = "Demo.PcbDoc";

fn sample(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr_ui_variants_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    tr_io_refeda::sample::write_sample_project(&d).unwrap()
}

/// The sample project whose top sheet has R1, R2, R3 and U1 of two gates (the measured example), the other sheet empty.
fn four_parts(tag: &str) -> PathBuf {
    four_parts_with(tag, "R1")
}

/// [`four_parts`] with the designator `first` in the place of R1.
fn four_parts_with(tag: &str, first: &str) -> PathBuf {
    let prj = sample(tag);
    let mut top = Vec::new();
    let parts = [
        (first, "RES", "1", 2, "RONEAAAA", "10k"),
        ("R2", "RES", "1", 2, "RTWOBBBB", "RES2"),
        ("R3", "RES", "1", 2, "RTHREECC", "1k"),
        ("U1", "DUAL", "2", 3, "UPARTTWO", "LM358"),
        ("U1", "DUAL", "1", 3, "UPARTONE", "LM358"),
    ];
    for (i, (des, lib, part, count, uid, comment)) in parts.iter().enumerate() {
        let (x, owner) = (200 + 100 * i, top.len());
        top.push(format!("|RECORD=1|Location.X={x}|Location.Y=300|CurrentPartId={part}|PartCount={count}|LibReference={lib}|UniqueID={uid}"));
        for (kind, name, text) in [
            (34, "Designator", *des),
            (41, "Comment", *comment),
            (41, "Value", "2k"),
        ] {
            top.push(format!("|RECORD={kind}|OwnerIndex={}|Location.X={x}|Location.Y=305|Text={text}|Name={name}|Color=8388608", owner + 1));
        }
    }
    let d = prj.parent().unwrap();
    let top: Vec<&str> = top.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&d.join("Top.SchDoc"), &top).unwrap();
    let title =
        "|RECORD=41|Location.X=0|Location.Y=0|Text=sheet|Name=Title|IsHidden=T|Color=8388608";
    tr_io_refeda::sample::write_schdoc_records(&d.join("Child.SchDoc"), &[title]).unwrap();
    // a project without a variant
    let t = text(&prj);
    let end = t.find("[ProjectVariant1]").unwrap();
    std::fs::write(&prj, &t[..end]).unwrap();
    prj
}

fn text(prj: &Path) -> String {
    project_text(std::fs::read(prj).unwrap())
}

fn app(prj: &Path) -> TracetiumApp {
    let mut a = TracetiumApp::new();
    a.open_project(prj).unwrap();
    a
}

fn harness(prj: &Path) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app(prj));
    h.run();
    click(&mut h, "Project");
    click(&mut h, "Variants ⏵");
    click(&mut h, "Manage Variants…");
    h
}

fn click(h: &mut H, label: &str) {
    let hit = h.query_all_by_label(label).next();
    hit.unwrap_or_else(|| panic!("no widget {label:?}")).click();
    h.run_steps(4);
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

fn window(a: &mut TracetiumApp) -> &mut tr_ui::variants::VariantsWindow {
    a.variants_window.as_mut().expect("the window is open")
}

#[test]
fn the_window_shows_the_parts_and_the_variants() {
    let prj = sample("shows");
    let before = text(&prj);
    let mut h = harness(&prj);
    for l in [
        "R1 in Without R1: Not Fitted",
        "R1 in R1 22k: Alternate: 22k",
        "Copy Variant…",
    ] {
        assert!(has(&h, l), "{l}");
    }
    // an alternate part is shown and not edited
    click(&mut h, "R1 in R1 22k: Alternate: 22k");
    assert!(h.get_by_label("Not Fitted").accesskit_node().is_disabled());
    // nothing was changed: OK writes nothing
    click(&mut h, "OK");
    assert!(h.state().variants_window.is_none());
    assert_eq!(text(&prj), before);
}

/// Clicked through: a new variant, a part left out by a double click, a value typed, a copy with the opposite fit, a
/// rename, the filter; Apply writes one step that Undo Last Apply takes back.
#[test]
fn two_variants_with_opposite_parts_are_made_in_the_window() {
    let prj = four_parts("clicks");
    let before = std::fs::read(&prj).unwrap();
    let mut h = harness(&prj);
    assert!(has(
        &h,
        "The project has no variants yet: every output fits every part."
    ));
    assert!(h
        .get_by_label("Copy Variant…")
        .accesskit_node()
        .is_disabled());
    click(&mut h, "Add Variant…");
    h.get_by_label("Name of the variant").type_text("Lite");
    h.run_steps(3);
    click(&mut h, "Add");
    click(&mut h, "R1 in Lite: Fitted");
    click(&mut h, "Not Fitted");
    assert!(has(&h, "R1 in Lite: Not Fitted"));
    click(&mut h, "R2 in Lite: Fitted");
    let field = h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Value");
    field.focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Value")
        .type_text("22k");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(has(&h, "R2 in Lite: Fitted, 1 value"), "typed value");
    click(&mut h, "Copy Variant…");
    assert!(has(&h, "Copy"));
    click(&mut h, "Copy");
    assert!(has(&h, "R1 in Lite copy: Not Fitted"));
    let w = window(h.state_mut());
    // the copy is the first one; made the opposite of the other
    assert_eq!(w.variants()[0].name, "Lite copy");
    assert!(w.set_fitted(0, "R1", true) && w.set_fitted(0, "R2", false));
    w.only_differences = true;
    h.run_steps(3);
    assert!(has(&h, "R2 in Lite copy: Not Fitted, 1 value") && !has(&h, "R3 in Lite: Fitted"));
    assert_eq!(
        std::fs::read(&prj).unwrap(),
        before,
        "nothing is written before Apply"
    );
    click(&mut h, "Apply");
    let v = parse_variants(&text(&prj));
    assert_eq!(
        v.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["Lite copy", "Lite"]
    );
    let out = |i: usize| v[i].not_fitted.iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        (out(0), out(1)),
        (vec!["R2".to_string()], vec!["R1".to_string()])
    );
    assert_eq!(v[1].params["R2"]["Value"], "22k");
    // one step back, and forth
    let after = std::fs::read(&prj).unwrap();
    click(&mut h, "Undo Last Apply");
    assert_eq!(std::fs::read(&prj).unwrap(), before);
    assert!(window(h.state_mut()).variants().is_empty());
    click(&mut h, "Redo Last Apply");
    assert_eq!(std::fs::read(&prj).unwrap(), after);
    // opened again: the same table
    let mut b = app(&prj);
    b.open_variants();
    assert_eq!(window(&mut b).variants(), v);
}

/// A part of two gates is one row; its line names the link of the last gate (measured: the second gate, also when
/// it comes first in the file).
#[test]
fn a_part_of_two_gates_is_one_row() {
    let prj = four_parts("gates");
    let mut a = app(&prj);
    a.open_variants();
    let w = window(&mut a);
    let names: Vec<&str> = w.parts().iter().map(|p| p.designator.as_str()).collect();
    assert_eq!(names, ["R1", "R2", "R3", "U1"]);
    assert!(w.add("Lite") && w.set_fitted(0, "U1", false));
    assert!(a.apply_variants());
    let row = "\r\nVariationCount=1\r\nVariation1=Designator=U1|UniqueId=\\UPARTTWO|Kind=1|AlternatePart=\r\n";
    assert!(text(&prj).contains(row), "{}", text(&prj));
}

/// A part deleted from the sheet while a variant names it: told in Messages and in the window, removed on request.
#[test]
fn a_part_that_was_deleted_is_reported() {
    let prj = four_parts("deleted");
    let mut a = app(&prj);
    a.open_variants();
    let w = window(&mut a);
    assert!(w.add("Lite") && w.set_fitted(0, "R3", false) && w.set_value(0, "R2", "Value", "5k"));
    assert!(a.apply_variants());
    let p = a.project.as_mut().unwrap();
    let ed = p.editor("Top.SchDoc").unwrap();
    let of = |ed: &tr_edit::SheetEditor| {
        ed.sheet
            .live()
            .find(|o| o.text == "R3")
            .and_then(|o| o.owner)
    };
    let id = of(ed).unwrap();
    ed.modify(id, "test", |o| o.deleted = true);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), a);
    h.run_steps(5);
    // the open window sees it
    assert!(has(&h, "Not in the schematic, but named by a variant: R3"));
    assert_eq!(window(h.state_mut()).fit(0, "R3"), Fit::NotFitted);
    h.state_mut().variants_window = None;
    h.state_mut().open_variants();
    h.run_steps(4);
    let told = |m: &String| m.contains("named by a variant: R3");
    assert!(h.state().messages.iter().any(told));
    click(&mut h, "Remove From Variants");
    click(&mut h, "OK");
    let v = parse_variants(&text(&prj));
    assert!(v[0].not_fitted.is_empty());
    assert_eq!(v[0].params["R2"]["Value"], "5k");
}

fn written(a: &mut TracetiumApp, kind: OutputKind, ends: &str) -> String {
    let files = a.generate_outputs(PCB, kind);
    let f = files.iter().find(|f| f.to_string_lossy().ends_with(ends));
    let f = f.unwrap_or_else(|| panic!("no {ends} in {files:?}: {:?}", a.messages));
    project_text(std::fs::read(f).unwrap())
}

/// The bill of materials, pick and place and the paste of two variants with the opposite fit; a value of a variant.
#[test]
fn the_outputs_follow_the_applied_variants() {
    let prj = four_parts("outputs");
    let mut a = app(&prj);
    a.open_variants();
    let w = window(&mut a);
    assert!(w.add("With") && w.add("Without"));
    assert!(w.set_fitted(1, "R1", false) && w.set_fitted(0, "R3", false));
    assert!(w.set_value(0, "R1", "Comment", "47k"));
    assert!(a.apply_variants());
    let paste = |a: &mut TracetiumApp| {
        written(a, OutputKind::Gerber, "paste_top.gbr")
            .matches("D03*")
            .count()
    };
    a.variant = Some("With".into());
    let bom = written(&mut a, OutputKind::Bom, ".csv");
    let fitted = |bom: &str, part: &str| {
        let line = bom
            .lines()
            .find(|l| l.split(',').any(|f| f == part))
            .unwrap();
        line.ends_with(",Yes")
    };
    assert!(bom.contains("47k"), "{bom}");
    assert_eq!(
        ["R1", "R2", "R3", "U1"].map(|p| fitted(&bom, p)),
        [true, true, false, true]
    );
    assert!(written(&mut a, OutputKind::PickPlace, ".csv").contains("R1"));
    let with = paste(&mut a);
    a.variant = Some("Without".into());
    let bom = written(&mut a, OutputKind::Bom, ".csv");
    assert!(!bom.contains("47k"), "{bom}");
    assert_eq!(
        ["R1", "R2", "R3", "U1"].map(|p| fitted(&bom, p)),
        [false, true, true, true]
    );
    assert!(!written(&mut a, OutputKind::PickPlace, ".csv").contains("R1"));
    let without = paste(&mut a);
    assert!(without < with, "paste flashes {without} < {with}");
}

/// A part that has another designator on the board (the project's annotation file, as Update PCB reads it): the window,
/// the project file and the outputs name it as the board does. R9 of the sheet is R1 of the board.
#[test]
fn a_part_with_a_board_designator_is_named_as_on_the_board() {
    let prj = four_parts_with("annotated", "R9");
    let names = prj.with_extension("tr-annotation");
    std::fs::write(&names, "\\RONEAAAA=R1\r\n").unwrap();
    let mut a = app(&prj);
    a.open_variants();
    let w = window(&mut a);
    assert!(w.add("Lite") && !w.set_fitted(0, "R9", false) && w.set_fitted(0, "R1", false));
    assert!(a.apply_variants());
    let v = parse_variants(&text(&prj));
    assert!(v[0].not_fitted.contains("R1"), "{v:?}");
    let place = |a: &mut TracetiumApp| written(a, OutputKind::PickPlace, ".csv");
    assert!(place(&mut a).contains("R1"));
    a.variant = Some("Lite".into());
    assert!(!place(&mut a).contains("R1"));
    // the bill of materials lists the part once, as the board names it
    let bom = written(&mut a, OutputKind::Bom, ".csv");
    let is_r1 = |l: &&str| l.split(',').any(|f| f == "R1");
    let lines: Vec<&str> = bom.lines().filter(is_r1).collect();
    assert!(lines.len() == 1 && lines[0].ends_with(",No"), "{bom}");
    assert!(!bom.contains("R9"), "{bom}");
    // the file changes while the window is open: the part has the name of its sheet again
    std::fs::write(&names, "").unwrap();
    let mut h = Harness::builder()
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), a);
    h.run_steps(5);
    let named = |p: &tr_ui::variants::Part| p.designator == "R9";
    assert!(window(h.state_mut()).parts().iter().any(named));
}

/// The current variant keeps its place under a new name; a removed one is current no more. A variant the project does
/// not have writes no file (before Q-494: every part was fitted without a word).
#[test]
fn the_current_variant_follows_and_an_unknown_one_writes_nothing() {
    let prj = four_parts("current");
    let mut a = app(&prj);
    a.open_variants();
    assert!(window(&mut a).add("One") && window(&mut a).add("Two"));
    assert!(a.apply_variants());
    a.variant = Some("Two".into());
    let w = window(&mut a);
    assert!(w.rename(1, "Second") && w.copy(0, "Zero"));
    assert!(a.apply_variants());
    assert_eq!(a.variant.as_deref(), Some("Second"));
    assert!(a.undo_variants());
    assert_eq!(a.variant.as_deref(), Some("Two"));
    assert!(window(&mut a).remove(1) && a.apply_variants());
    assert_eq!(a.variant, None);
    assert!(a
        .messages
        .iter()
        .any(|m| m.starts_with("The current variant was removed")));
    a.variant = Some("Two".into());
    for kind in [OutputKind::Bom, OutputKind::PickPlace, OutputKind::Gerber] {
        assert!(a.generate_outputs(PCB, kind).is_empty());
        assert!(a.messages[0].starts_with("[Error] the project has no variant \"Two\""));
    }
    assert!(a.release("A").unwrap_err().contains("no variant \"Two\""));
}

/// A project file changed by something else is not overwritten, and the waiting changes stay.
#[test]
fn a_project_file_changed_meanwhile_is_not_overwritten() {
    let prj = four_parts("meanwhile");
    let mut a = app(&prj);
    a.open_variants();
    assert!(window(&mut a).add("One"));
    let other = text(&prj) + "[Other]\r\nKey=1\r\n";
    std::fs::write(&prj, &other).unwrap();
    assert!(!a.apply_variants());
    assert_eq!(text(&prj), other);
    assert!(window(&mut a).pending());
    assert!(a
        .messages
        .iter()
        .any(|m| m.starts_with("[Error]") && m.contains("nothing was written")));
}

/// Waiting changes are asked about when the window closes and when the project closes.
#[test]
fn waiting_changes_are_asked_about() {
    let prj = four_parts("asks");
    let before = text(&prj);
    let mut h = harness(&prj);
    assert!(window(h.state_mut()).add("One"));
    h.run_steps(3);
    let gone = tr_ui::project_windows::Gone::Project;
    assert_eq!(h.state().unapplied_windows(gone), ["Project Variants"]);
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert!(has(
        &h,
        "The changes of the variants are not applied. Discard them?"
    ));
    click(&mut h, "Keep Editing");
    assert!(window(h.state_mut()).pending());
    click(&mut h, "Cancel");
    assert!(h.state().variants_window.is_none());
    assert_eq!(text(&prj), before);
}

/// Without a schematic there is nothing to manage; the menu item says so.
#[test]
fn without_a_schematic_the_command_is_off() {
    let mut a = TracetiumApp::new();
    a.open_variants();
    assert!(a.variants_window.is_none());
    assert!(a
        .messages
        .iter()
        .any(|m| m.contains("Open a project with a schematic sheet first.")));
}

/// The 3D bodies of a part that is not fitted are left out, those of the others and of no part stay.
#[test]
fn the_bodies_of_a_part_that_is_not_fitted_are_left_out() {
    use tr_model::{BoardBuilder, BodyModel, Side};
    let mut b = BoardBuilder::new(2, 0);
    let at = tr_model::Point::new(0, 0);
    let r1 = b.add_component("R1", "RES", at, 0.0, Side::Top);
    let r2 = b.add_component("R2", "RES", at, 0.0, Side::Top);
    for c in [Some(r1), Some(r2), None] {
        b.add_body(
            c,
            tr_model::Layer::Mechanical(1),
            Side::Top,
            BodyModel::Extruded,
            at,
            [0.0; 3],
            0,
        );
    }
    let board = b.build();
    let out = |names: &[&str]| {
        let set = names.iter().map(|n| n.to_string()).collect();
        tr_ui::variants::board_without_bodies(&board, &set)
    };
    let left: Vec<_> = out(&["R1"])
        .unwrap()
        .bodies()
        .iter()
        .map(|x| x.component)
        .collect();
    assert_eq!(left, [Some(r2), None]);
    assert!(out(&[]).is_none() && out(&["R9"]).is_none());

    // the STEP file: R1 is gone with its body and is not named as a part that has no model
    let models = |names: &[&str]| {
        let set = names.iter().map(|n| n.to_string()).collect();
        tr_ui::board_models::BoardModels::of(&board, None, None).without(&set)
    };
    let mut b = BoardBuilder::from_board(board.clone());
    b.add_component("R3", "RES", at, 0.0, Side::Top);
    let with_r3 = b.build();
    let one = models(&["R1"]);
    assert_eq!((one.bodies_left_out, one.board.bodies().len()), (1, 2));
    assert!(one.parts_without(&Default::default()).is_empty());
    assert_eq!(models(&[]).bodies_left_out, 0);
    let all = tr_ui::board_models::BoardModels::of(&with_r3, None, None);
    let set = ["R3".to_string()].into();
    assert_eq!(all.parts_without(&Default::default()), ["R3"]);
    assert!(all
        .without(&set)
        .parts_without(&Default::default())
        .is_empty());
}

/// tracetium-app#213-r1-3: a typed value the project file cannot hold stays in its field with the reason; OK and Apply
/// write nothing (also not a rename that waits with it) and say so in Messages.
#[test]
fn a_refused_value_stays_and_nothing_is_written() {
    let prj = four_parts("refused");
    let mut h = harness(&prj);
    assert!(window(h.state_mut()).add("Lite") && h.state_mut().apply_variants());
    let before = text(&prj);
    let w = window(h.state_mut());
    assert!(w.rename(0, "Small"));
    assert!(w.select("R1", 0));
    w.type_value("Comment", "invalid|value");
    assert!(!h.state_mut().apply_variants());
    let w = window(h.state_mut());
    assert_eq!(w.typed(), Some(("Comment", "invalid|value")));
    assert!(
        w.problem().is_some_and(|e| e.contains('|')),
        "{:?}",
        w.problem()
    );
    // the field keeps it while another cell is clicked
    assert!(!w.select("R2", 0));
    assert_eq!(w.typed(), Some(("Comment", "invalid|value")));
    assert_eq!(text(&prj), before);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("a value was refused, nothing written")));
    h.run_steps(3);
    click(&mut h, "OK");
    assert!(h.state().variants_window.is_some(), "OK closed the window");
    assert_eq!(text(&prj), before);
    // corrected, it is written with the rename
    window(h.state_mut()).type_value("Comment", "47k");
    assert!(h.state_mut().apply_variants());
    let v = parse_variants(&text(&prj));
    assert_eq!(v[0].name, "Small");
    assert_eq!(v[0].params["R1"]["Comment"], "47k");
}

/// The sample project with sheets but no part on them, and no variant.
fn no_parts(tag: &str) -> PathBuf {
    let prj = sample(tag);
    let d = prj.parent().unwrap();
    let title =
        "|RECORD=41|Location.X=0|Location.Y=0|Text=sheet|Name=Title|IsHidden=T|Color=8388608";
    for s in ["Top.SchDoc", "Child.SchDoc"] {
        tr_io_refeda::sample::write_schdoc_records(&d.join(s), &[title]).unwrap();
    }
    let t = text(&prj);
    let end = t.find("[ProjectVariant1]").unwrap();
    std::fs::write(&prj, &t[..end]).unwrap();
    prj
}

/// tracetium-app#213-r1-4 and r1-7: with no part in the schematic a variant is chosen by its column head; Copy, Rename
/// and Remove work on it from the buttons and from the right-click menu of the head.
#[test]
fn a_variant_is_chosen_by_its_head_without_parts() {
    let prj = no_parts("heads");
    let mut h = harness(&prj);
    assert!(has(&h, "The schematic has no parts with a designator yet."));
    let w = window(h.state_mut());
    assert!(w.add("A") && w.add("B"));
    assert_eq!(
        w.current_variant(),
        Some(1),
        "a new variant is the chosen one"
    );
    h.run_steps(3);
    click(&mut h, "Variant A");
    assert_eq!(window(h.state_mut()).current_variant(), Some(0));
    assert!(!h
        .get_by_label("Rename Variant…")
        .accesskit_node()
        .is_disabled());
    click(&mut h, "Remove Variant");
    let names: Vec<String> = window(h.state_mut())
        .variants()
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert_eq!(names, ["B"]);
    // the right-click menu of a head
    assert!(window(h.state_mut()).add("C"));
    h.run_steps(3);
    h.get_by_label("Variant B").click_secondary();
    h.run_steps(4);
    menu(&mut h, "Copy Variant…");
    click(&mut h, "Copy");
    h.get_by_label("Variant C").click_secondary();
    h.run_steps(4);
    menu(&mut h, "Remove Variant");
    let names: Vec<String> = window(h.state_mut())
        .variants()
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert_eq!(names, ["B copy", "B"]);
}

/// tracetium-app#213-r1-7: the right-click menu of a cell fits a part or leaves it out.
#[test]
fn a_cell_menu_fits_and_leaves_out() {
    let prj = four_parts("cellmenu");
    let mut h = harness(&prj);
    assert!(window(h.state_mut()).add("Lite"));
    h.run_steps(3);
    let cell = "R2 in Lite: Fitted";
    assert!(has(&h, cell), "no cell {cell:?}");
    h.get_by_label(cell).click_secondary();
    h.run_steps(4);
    assert!(h.get_by_label("Fitted").accesskit_node().is_disabled());
    click(&mut h, "Not Fitted");
    assert_eq!(window(h.state_mut()).fit(0, "R2"), Fit::NotFitted);
}

/// Click the item of the open right-click menu (the buttons above the table have the same names).
fn menu(h: &mut H, label: &str) {
    let n = h.query_all_by_label(label).count();
    assert_eq!(n, 2, "{label:?}: the menu is not open");
    h.query_all_by_label(label).last().unwrap().click();
    h.run_steps(4);
}
