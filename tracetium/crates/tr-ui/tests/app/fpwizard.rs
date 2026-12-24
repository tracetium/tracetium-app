//! R5 library wizard: PCB Library › Footprint Wizard… and Tools › IPC Compliant Footprint Wizard… – live preview,
//! density change, a typed field, a field error, Finish writes the footprint into the library (read back with the
//! reader), Cancel closes without writing.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn synthetic_project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-fpwizard-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn double_click_at(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
}

fn open_library(prj: &std::path::Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click_at(&mut h, at);
    h.get_by_label("PCB Library – 1 footprints");
    h
}

fn names(p: &std::path::Path) -> Vec<String> {
    tr_io_refeda::pcblib::read_pcblib(p)
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect()
}

fn set_field(h: &mut Harness<'static, TracetiumApp>, now: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(now))
        .unwrap_or_else(|| panic!("a field showing {now:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..now.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.run();
}

#[test]
fn library_panel_wizard_writes_chip_and_soic_footprints() {
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut h = open_library(&prj);
    h.get_by_label("Footprint Wizard…").click();
    h.run();
    h.get_by_label("IPC Compliant Footprint Wizard");
    // default: 0603 chip resistor, nominal density – the reference wizard gives centres ±0.7625, pads 0.875 × 0.9 mm
    h.get_by_label("Footprint RESC1608X55N");
    h.get_by_label_contains("Z 2.40 · G 0.65 · X 0.90 mm – 2 pads 0.8");
    h.get_by_label_contains("silkscreen, 3 3D bodies; height 0.55 mm");
    h.get_by_label("Least (L)").click();
    h.run();
    h.get_by_label("Footprint RESC1608X55L");
    h.get_by_label("Finish").click();
    h.run();
    h.run();
    assert!(h.query_by_label("IPC Compliant Footprint Wizard").is_none());
    assert_eq!(names(&lib), ["R0603", "RESC1608X55L"]);
    h.get_by_label("PCB Library – 2 footprints");
    // SOIC, typed pin count 14
    h.get_by_label("Footprint Wizard…").click();
    h.run();
    h.get_by_label("SOIC / SOP").click();
    h.run();
    h.get_by_label("Footprint SOIC127P600X175-8N");
    set_field(&mut h, "8", "14");
    h.get_by_label("Footprint SOIC127P600X175-14N");
    // an odd pin count is refused with a sentence, Finish disabled
    set_field(&mut h, "14", "13");
    h.get_by_label("Pins: a dual-row package needs an even pin count");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Finish")).is_disabled());
    set_field(&mut h, "13", "14");
    h.get_by_label("Finish").click();
    h.run();
    h.run();
    assert_eq!(
        names(&lib),
        ["R0603", "RESC1608X55L", "SOIC127P600X175-14N"]
    );
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let so = fps
        .iter()
        .find(|f| f.name == "SOIC127P600X175-14N")
        .unwrap();
    assert_eq!(so.board.pads().iter().count(), 14);
    // 3D bodies as the reference wizard writes them: chip = 2 end caps + body, SOIC = 1 body standing on A1
    assert_eq!(so.board.bodies().iter().count(), 1);
    let b = so.board.bodies().iter().next().unwrap();
    assert!(
        (b.standoff - tr_model::mm(0.1)).abs() <= 254
            && (b.overall - tr_model::mm(1.75)).abs() <= 254
    );
    let chip = fps.iter().find(|f| f.name == "RESC1608X55L").unwrap();
    assert_eq!(chip.board.bodies().iter().count(), 3);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Added SOIC127P600X175-14N to ")));
}

#[test]
fn tools_menu_wizard_and_cancel() {
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut h = open_library(&prj);
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("IPC Compliant Footprint Wizard…").click();
    h.run();
    h.get_by_label("QFN").click();
    h.run();
    h.get_by_label_contains("Exposed pad paste -0.312 mm (40 % of the pad area)");
    h.get_by_label("Footprint QFN50P300X300X100-17N");
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.query_by_label("IPC Compliant Footprint Wizard").is_none());
    assert_eq!(names(&lib), ["R0603"]);
}

/// R5 batch import: Batch CSV field + Import CSV – the reference wizard's batch format, good rows added, a bad row
/// reported and skipped.
#[test]
fn batch_csv_import_adds_the_good_rows() {
    let prj = synthetic_project();
    let dir = prj.parent().unwrap().to_path_buf();
    let lib = dir.join("Sample.PcbLib");
    let csv = dir.join("wizard_batch.csv");
    std::fs::write(
        &csv,
        // with the UTF-8 mark, as a spreadsheet saves it
        "\u{feff}Chip2PinSM,,,,,,,,,,,,\nFootprintName,FootprintDescription,Lmin,Lmax,Wmin,Wmax,Tmin,Tmax,Amin,Amax,PackageType,PolarityPin,DensityLevel\nE2B_R0603,,1.5,1.7,0.7,0.9,0.2,0.5,,0.5,R,,N\nE2B_C0402,,0.95,1.05,0.45,0.55,0.15,0.35,,0.4,C,,M\nBAD,,1.7,1.5,0.7,0.9,0.2,0.5,,0.55,R,,N\n",
    )
    .unwrap();
    let mut h = open_library(&prj);
    h.get_by_label("Footprint Wizard…").click();
    h.run();
    // the field right of "Batch CSV:" (empty, no label of its own)
    let row_y = h.get_by_label("Batch CSV:").rect().center().y;
    h.query_all(by().role(Role::TextInput))
        .find(|n| (n.rect().center().y - row_y).abs() < 10.0)
        .expect("batch field")
        .focus();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(&csv.display().to_string());
    h.run();
    h.get_by_label("Import CSV").click();
    h.run();
    h.run();
    assert_eq!(names(&lib), ["E2B_C0402", "E2B_R0603", "R0603"]);
    let m = &h.state().messages;
    assert!(
        m.iter()
            .any(|l| l.contains("Skipped row 5 BAD: L: min is larger than max")),
        "{m:?}"
    );
    assert!(
        m.iter()
            .any(|l| l.starts_with("Imported 2 of 3 footprints from ")),
        "{m:?}"
    );
    h.get_by_label("PCB Library – 3 footprints");
    // the batch rows carry the same 3D bodies / density as a single Finish
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let c = fps.iter().find(|f| f.name == "E2B_C0402").unwrap();
    assert_eq!(c.board.bodies().iter().count(), 3);
}

/// R20261107T0909: a QFN with a large exposed pad through Batch CSV › Import CSV gets the reference wizard's paste
/// array – 2 × 2 top-paste fill records, the pad's own paste opening closed (−E2 / 2); a 1.7 mm pad keeps one opening.
#[test]
fn batch_csv_import_qfn_paste_array() {
    let prj = synthetic_project();
    let dir = prj.parent().unwrap().to_path_buf();
    let lib = dir.join("Sample.PcbLib");
    let csv = dir.join("wizard_batch_qfn.csv");
    std::fs::write(
        &csv,
        "QFN,,,,,,,,,,,,,,,,,,,,,,,,,\nFootprintName,FootprintDescription,Dmin,Dmax,Emin,Emax,Bmin,Bmax,Lmin,Lmax,Amin,Amax,A1min,A1max,cmin,cmax,PinCountD,PinCountE,PitchD,PitchE,Pin1,D2min,D2max,E2min,E2max,DensityLevel\nE2B_QFN20,,3.9,4.1,3.9,4.1,0.18,0.3,0.35,0.45,0.8,1.0,0.0,,,,5,5,0.5,0.5,S2,2.6,2.8,2.6,2.8,N\nE2B_QFN16,,2.9,3.1,2.9,3.1,0.18,0.3,0.3,0.5,0.8,1.0,0.0,,,,4,4,0.5,0.5,S2,1.6,1.8,1.6,1.8,N\n",
    )
    .unwrap();
    let mut h = open_library(&prj);
    h.get_by_label("Footprint Wizard…").click();
    h.run();
    let row_y = h.get_by_label("Batch CSV:").rect().center().y;
    h.query_all(by().role(Role::TextInput))
        .find(|n| (n.rect().center().y - row_y).abs() < 10.0)
        .expect("batch field")
        .focus();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(&csv.display().to_string());
    h.run();
    h.get_by_label("Import CSV").click();
    h.run();
    h.run();
    assert_eq!(names(&lib), ["E2B_QFN16", "E2B_QFN20", "R0603"]);
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let paste = |name: &str| {
        let f = fps.iter().find(|f| f.name == name).unwrap();
        let fills = f
            .board
            .fills()
            .iter()
            .filter(|q| q.layer == tr_model::Layer::Paste(tr_model::Side::Top))
            .count();
        let ep = f
            .board
            .pads()
            .iter()
            .find(|p| p.position.x == 0 && p.position.y == 0)
            .unwrap();
        (fills, ep.rotation, ep.paste_mask)
    };
    let (n, rot, e) = paste("E2B_QFN20");
    assert_eq!((n, rot), (4, 90.0));
    match e {
        tr_model::Expansion::Manual(v) => assert!((v - tr_model::mm(-1.35)).abs() <= 254, "{v}"),
        other => panic!("{other:?}"),
    }
    let (n, rot, _) = paste("E2B_QFN16");
    assert_eq!((n, rot), (0, 0.0));
}

/// The reference's SOT23 batch family (PinOrder is a quoted field with commas) through Batch CSV › Import CSV.
#[test]
fn batch_csv_import_reads_sot23_rows() {
    let prj = synthetic_project();
    let dir = prj.parent().unwrap().to_path_buf();
    let lib = dir.join("Sample.PcbLib");
    let csv = dir.join("wizard_batch_sot23.csv");
    std::fs::write(
        &csv,
        "SOT23,,,,,,,,,,,,,,,,,,,,,,,,\nFootprintName,FootprintDescription,Emin,Emax,Bmin,Bmax,Lmin,Lmax,E1min,E1max,Dmin,Dmax,Amin,Amax,A1min,A1max,A2min,A2max,cmin,cmax,PinCount,PinOrder,Pitch,Pitch1,DensityLevel\nE2B_SOT23-5,,2.6,3.0,0.3,0.5,0.3,0.6,1.5,1.7,2.8,3.0,0.9,1.45,0.0,,,,,,5,\"1,2,3,4,5\",0.95,1.9,N\nE2B_SOT23-4,,2.6,3.0,0.3,0.5,0.3,0.6,1.5,1.7,2.8,3.0,0.9,1.45,0.0,,,,,,4,,0.95,1.9,N\n",
    )
    .unwrap();
    let mut h = open_library(&prj);
    h.get_by_label("Footprint Wizard…").click();
    h.run();
    let row_y = h.get_by_label("Batch CSV:").rect().center().y;
    h.query_all(by().role(Role::TextInput))
        .find(|n| (n.rect().center().y - row_y).abs() < 10.0)
        .expect("batch field")
        .focus();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(&csv.display().to_string());
    h.run();
    h.get_by_label("Import CSV").click();
    h.run();
    h.run();
    assert_eq!(names(&lib), ["E2B_SOT23-5", "R0603"]);
    let m = &h.state().messages;
    assert!(m.iter().any(|l| l.contains("Skipped row 4 E2B_SOT23-4: PinCount 4: SOT-23 has 3, 5 or 6 pins")), "{m:?}");
    assert!(
        m.iter()
            .any(|l| l.starts_with("Imported 1 of 2 footprints from ")),
        "{m:?}"
    );
}

/// Q-300 step 2: the window fed through its fields (Tools menu, QFN, typed D min 2.9375 and exposed pad X 1.6125 – more
/// than 3 decimals) and `WizardSpec` with the same input write the same footprint: same name, same pads read back.
#[test]
fn window_finish_equals_wizard_spec() {
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut h = open_library(&prj);
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("IPC Compliant Footprint Wizard…").click();
    h.run();
    h.get_by_label("QFN").click();
    h.run();
    set_field(&mut h, "2.9", "2.9375");
    // X is the first of the two "1.7" fields
    set_field(&mut h, "1.7", "1.6125");
    h.get_by_label("Finish").click();
    h.run();
    h.run();
    assert!(h.query_by_label("IPC Compliant Footprint Wizard").is_none());
    let spec = tr_ui::fpwizard::WizardSpec {
        family: "qfn".into(),
        dims: vec![("D".into(), Some(2.9375), None)],
        ep: Some(Some((1.6125, 1.7))),
        ..Default::default()
    };
    let g = spec.generate().unwrap();
    let other = std::env::temp_dir().join(format!(
        "tr-ui-fpwizard-spec-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&other);
    let other_lib = tr_io_refeda::sample::write_sample_project(&other)
        .unwrap()
        .parent()
        .unwrap()
        .join("Sample.PcbLib");
    let t = std::fs::read(&other_lib).unwrap();
    tr_libgen::add_to_library(&g, &t, &other_lib).unwrap();
    let pads = |p: &std::path::Path| {
        let fps = tr_io_refeda::pcblib::read_pcblib(p).unwrap();
        let f = fps.iter().find(|f| f.name == g.name).unwrap_or_else(|| {
            panic!(
                "{} in {:?}",
                g.name,
                fps.iter().map(|f| &f.name).collect::<Vec<_>>()
            )
        });
        let mut v: Vec<_> = f
            .board
            .pads()
            .iter()
            .map(|p| {
                format!(
                    "{} {:?} {:?} {:?} {:?}",
                    p.name,
                    p.position,
                    p.rotation.to_bits(),
                    p.stack,
                    p.paste_mask
                )
            })
            .collect();
        v.sort();
        v
    };
    let a = pads(&lib);
    assert_eq!(a.len(), 17);
    assert_eq!(a, pads(&other_lib));
    assert_eq!(names(&lib), names(&other_lib));
}
