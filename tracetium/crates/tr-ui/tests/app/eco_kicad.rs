//! QUEUE Q-120 part 5 – Design › Update PCB Document on a native KiCad project (the synthetic two-sheet project of
//! the tr-io-kicad fixtures and its board, plus a footprint library folder named by an `fp-lib-table`): the change
//! order compares with KiCad's own net names and symbol links, places the footprints of new parts from the
//! library files (their own reference and value texts, no strings added), is executed, saved into the KiCad board
//! and found in sync after a reopen.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::TracetiumApp;

const BOARD: &str = "demo.kicad_pcb";

/// The library footprint `R_0603` as the 7.0 dialect spells one (two pads, a silk line, a fab rectangle).
pub const R_0603: &str = r#"(footprint "R_0603" (version 20221018) (generator pcbnew)
  (layer "F.Cu")
  (descr "Resistor 0603")
  (attr smd)
  (fp_text reference "REF**" (at 0 -1.43) (layer "F.SilkS")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 40000000-0000-4000-8000-000000000001)
  )
  (fp_text value "R_0603" (at 0 1.43) (layer "F.Fab")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 40000000-0000-4000-8000-000000000002)
  )
  (fp_line (start -0.24 -0.52) (end 0.24 -0.52)
    (stroke (width 0.12) (type solid)) (layer "F.SilkS") (tstamp 40000000-0000-4000-8000-000000000003))
  (fp_rect (start -0.8 -0.4) (end 0.8 0.4)
    (stroke (width 0.1) (type solid)) (fill none) (layer "F.Fab") (tstamp 40000000-0000-4000-8000-000000000004))
  (pad "1" smd roundrect (at -0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (tstamp 40000000-0000-4000-8000-000000000005))
  (pad "2" smd roundrect (at 0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (tstamp 40000000-0000-4000-8000-000000000006))
)
"#;

fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-eco-kicad-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("syn.pretty")).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::write(dir.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    std::fs::write(dir.join(BOARD), lf(src.join("board7/board.kicad_pcb"))).unwrap();
    std::fs::write(dir.join("syn.pretty/R_0603.kicad_mod"), R_0603).unwrap();
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table\n  (lib (name \"syn\")(type \"KiCad\")(uri \"${KIPRJMOD}/syn.pretty\")(options \"\")(descr \"\"))\n)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    dir.join("demo.kicad_pro")
}

fn harness(prj: &Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn rows(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .eco
        .as_ref()
        .expect("the window is open")
        .list
        .changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect()
}

/// What the change order of the sample says (before Q-120 part 5: 16 rows, among them both new parts without a
/// footprint, "Change Net Name /VOUT -> VOUT" and "Remove Net VIN").
#[test]
fn the_change_order_compares_with_kicad_net_names_links_and_library_footprints() {
    let prj = sample("rows");
    let mut h = harness(&prj);
    assert_eq!(
        h.state_mut().open_eco(BOARD),
        Some(13),
        "{:?}",
        h.state().messages
    );
    assert_eq!(
        rows(&h),
        [
            "Add Components: R3 (R_0603)",
            "Add Components: R4 (R_0603)",
            "Update Component Links: R1",
            "Update Component Links: R2",
            "Remove Pins From Nets: H1-1 from GND",
            "Remove Pins From Nets: J1-1 from VIN",
            "Remove Pins From Nets: J1-2 from GND",
            "Add Pins To Nets: R3-1 to /VOUT",
            "Add Pins To Nets: R3-2 to GND",
            "Add Pins To Nets: R4-1 to /VOUT",
            "Add Pins To Nets: R4-2 to GND",
            "Remove Components: H1",
            "Remove Components: J1",
        ]
    );
}

fn info(h: &Harness<'static, TracetiumApp>) -> String {
    h.state()
        .eco
        .as_ref()
        .and_then(|w| w.info.clone())
        .unwrap_or_default()
}

fn board(app: &TracetiumApp) -> tr_model::Board {
    let p = app.project.as_ref().unwrap();
    p.boards
        .get(BOARD)
        .unwrap()
        .as_ref()
        .ok()
        .unwrap()
        .board()
        .clone()
}

/// Pad nets of a board as `R3-1 /VOUT` lines (pads without a net left out), sorted.
fn pad_nets(b: &tr_model::Board) -> Vec<String> {
    let mut v: Vec<String> = b
        .components()
        .iter()
        .flat_map(|c| {
            b.pads_of(c.id).filter_map(|p| {
                let net = b.net(p.net?)?;
                Some(format!("{}-{} {}", c.designator, p.name, net.name))
            })
        })
        .collect();
    v.sort();
    v
}

/// The whole change order of the sample: Validate, Execute (one undo step), Ctrl+S into the KiCad board, the project
/// opened again – no differences left; the file holds the two library footprints with their links and pad nets and
/// has lost the two footprints no sheet has.
#[test]
fn the_change_order_is_validated_executed_saved_and_in_sync_after_a_reopen() {
    let prj = sample("flow");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut h = harness(&prj);
    assert_eq!(
        h.state_mut().open_eco(BOARD),
        Some(13),
        "{:?}",
        h.state().messages
    );
    h.run();
    // two of the board's four footprints would go: the removals open disabled, with the sentence why
    h.get_by_label(
        "The schematic produced 4 components; 2 removals are proposed – enable them only if this is intended.",
    );
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(
        info(&h),
        "Validate Changes: 11 passed, 0 failed, 2 disabled"
    );
    {
        let w = h.state_mut().eco.as_mut().unwrap();
        let off: Vec<u32> = w
            .list
            .changes
            .iter()
            .filter(|c| !c.enabled)
            .map(|c| c.id)
            .collect();
        assert_eq!(off.len(), 2);
        w.set_enabled(&off, true);
    }
    h.run();
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 13 passed, 0 failed");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 13 done, 0 failed");
    let b = board(h.state());
    assert!(b.component_by_designator("H1").is_none());
    assert!(b.component_by_designator("J1").is_none());
    for d in ["R3", "R4"] {
        let c = b.component_by_designator(d).unwrap();
        assert_eq!(c.footprint, "R_0603", "{d}");
        assert_eq!(b.pads_of(c.id).count(), 2, "{d}");
    }
    let executed = pad_nets(&b);
    assert_eq!(
        executed
            .iter()
            .filter(|l| l.starts_with("R3-") || l.starts_with("R4-"))
            .collect::<Vec<_>>(),
        ["R3-1 /VOUT", "R3-2 GND", "R4-1 /VOUT", "R4-2 GND"]
    );
    h.get_by_label("Close").click();
    h.run();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(BOARD).unwrap();
    }
    let text = std::fs::read_to_string(dir.join(BOARD)).unwrap();
    assert!(
        text.starts_with("(kicad_pcb (version 20221018) (generator pcbnew)"),
        "the format line is kept"
    );
    assert_eq!(text.matches("(footprint \"syn:R_0603\"").count(), 4);
    assert!(!text.contains("syn:Slot") && !text.contains("syn:PinHeader_1x02"));
    assert_eq!(
        text.matches("(path \"/").count(),
        4,
        "every footprint is linked"
    );
    assert!(
        !text.contains("REF**"),
        "the library's placeholder reference is replaced"
    );

    let mut again = TracetiumApp::new();
    again.open_project(&prj).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let b2 = board(&again);
    assert_eq!(pad_nets(&b2), executed, "pad nets after the reopen");
    assert_eq!(b2.components().len(), 4);
    for d in ["R3", "R4"] {
        let (c, c2) = (
            b.component_by_designator(d).unwrap(),
            b2.component_by_designator(d).unwrap(),
        );
        assert_eq!(
            (c2.position, c2.rotation, c2.side, &c2.comment),
            (c.position, c.rotation, c.side, &c.comment),
            "{d}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Change Footprint on a KiCad board: R2's symbol names another footprint of the library. The old list goes, the
/// new one comes from the library file at the same place, side and angle, with the old strings and the pad nets
/// by pad name; saved and opened again there is no difference.
#[test]
fn a_changed_footprint_comes_from_the_library_at_the_old_place_and_is_saved() {
    let prj = sample("swap");
    let dir = prj.parent().unwrap().to_path_buf();
    let sheet = std::fs::read_to_string(dir.join("demo.kicad_sch")).unwrap();
    let at = sheet.find("(property \"Reference\" \"R2\"").unwrap();
    let field = at + sheet[at..].find("\"syn:R_0603\"").unwrap();
    let mut changed = sheet.clone();
    changed.replace_range(field..field + "\"syn:R_0603\"".len(), "\"syn:R_0805\"");
    std::fs::write(dir.join("demo.kicad_sch"), changed).unwrap();
    std::fs::write(
        dir.join("syn.pretty/R_0805.kicad_mod"),
        R_0603
            .replace("R_0603", "R_0805")
            .replace("Resistor 0603", "Resistor 0805")
            .replace("0.825 0", "1.0 0")
            .replace("(size 0.8 0.95)", "(size 1.0 1.3)"),
    )
    .unwrap();
    let mut h = harness(&prj);
    let before = board(h.state());
    assert_eq!(
        h.state_mut().open_eco(BOARD),
        Some(14),
        "{:?}",
        h.state().messages
    );
    assert!(
        rows(&h).contains(&"Change Component Footprints: R2: R_0603 -> R_0805".to_string()),
        "{:?}",
        rows(&h)
    );
    h.run();
    {
        let w = h.state_mut().eco.as_mut().unwrap();
        let off: Vec<u32> = w
            .list
            .changes
            .iter()
            .filter(|c| !c.enabled)
            .map(|c| c.id)
            .collect();
        w.set_enabled(&off, true);
    }
    h.run();
    h.get_by_label("Validate Changes").click();
    h.run();
    assert_eq!(info(&h), "Validate Changes: 14 passed, 0 failed");
    h.get_by_label("Execute Changes").click();
    h.run();
    assert_eq!(info(&h), "Execute Changes: 14 done, 0 failed");
    let b = board(h.state());
    let (old, new) = (
        before.component_by_designator("R2").unwrap(),
        b.component_by_designator("R2").unwrap(),
    );
    assert_eq!(new.footprint, "R_0805");
    assert_eq!(
        (new.position, new.rotation, new.side, &new.comment),
        (old.position, old.rotation, old.side, &old.comment)
    );
    assert_eq!(new.side, tr_model::Side::Bottom);
    let r2 = |b: &tr_model::Board| -> Vec<String> {
        pad_nets(b)
            .into_iter()
            .filter(|l| l.starts_with("R2-"))
            .collect()
    };
    assert_eq!(r2(&b), r2(&before), "pad nets by pad name");
    h.get_by_label("Close").click();
    h.run();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(BOARD).unwrap();
    }
    let text = std::fs::read_to_string(dir.join(BOARD)).unwrap();
    if let Ok(d) = std::env::var("TR_KICAD_DUMP") {
        std::fs::write(std::path::Path::new(&d).join("eco_swap.kicad_pcb"), &text).unwrap();
    }
    assert_eq!(
        text.matches("(footprint \"syn:R_0805\"\n    (layer \"B.Cu\")")
            .count(),
        1
    );
    assert_eq!(text.matches("(footprint \"syn:R_0603\"").count(), 3);
    assert_eq!(text.matches("(descr \"Resistor 0805\")").count(), 1);

    let mut again = TracetiumApp::new();
    again.open_project(&prj).unwrap();
    assert_eq!(again.open_eco(BOARD), Some(0), "{:?}", again.messages);
    let b2 = board(&again);
    let c2 = b2.component_by_designator("R2").unwrap();
    assert_eq!(
        (&c2.footprint, c2.position, c2.rotation, c2.side),
        (&new.footprint, new.position, new.rotation, new.side)
    );
    assert_eq!(pad_nets(&b2), pad_nets(&b));
    let _ = std::fs::remove_dir_all(&dir);
}
