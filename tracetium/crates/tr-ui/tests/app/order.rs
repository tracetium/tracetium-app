//! File › Fabrication Outputs › Order PCB… (QUEUE Q-116): the window shows the board's parameters and the files of
//! the fabrication package, Save Package writes ONE deterministic zip with a manifest, a board with unsaved changes
//! has to be saved first, nothing is uploaded.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::io::Read;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";

fn harness(tag: &str, doc: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    harness_with(tag, doc, &|_| {})
}

/// [`harness`] with the sample project's files changed by `prepare` (its folder) before the project is opened.
fn harness_with(
    tag: &str,
    doc: &str,
    prepare: &dyn Fn(&std::path::Path),
) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-order-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    prepare(&dir);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// The package is built on a worker thread (Q-149): ONE frame takes the click / the change that starts the build
/// (`Harness::run` would go on drawing frames while the thread works), then wait for the package and draw the
/// window with it.
fn built(h: &mut Harness<'static, TracetiumApp>) {
    h.step();
    h.state_mut().order_pcb_wait();
    h.run();
    h.run();
}

fn shown(h: &Harness<'static, TracetiumApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// (name, bytes) of every entry of a zip file, in file order.
fn zip_entries(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().to_string(), b)
        })
        .collect()
}

#[test]
fn the_window_shows_the_board_parameters_and_the_files_and_saves_one_package() {
    let (mut h, dir) = harness("save", BOARD);
    // the command is in File › Fabrication Outputs
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Fabrication Outputs").click();
    h.run();
    h.get_by_label("Order PCB…").click();
    built(&mut h);
    assert!(h.state().order_pcb_is_open());
    assert!(shown(&h, "Board: Demo.PcbDoc · Variant: [No Variations]"));
    // the parameters of the sample board, as the one function gives them
    let (pkg, manifest) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
    let board = {
        let p = h.state().project.as_ref().unwrap();
        p.boards
            .get(BOARD)
            .unwrap()
            .as_ref()
            .ok()
            .unwrap()
            .board()
            .clone()
    };
    let want = tr_out::fab_package::board_parameters(&board, &Default::default());
    assert_eq!(pkg.parameters, want);
    assert_eq!(want.copper_layers, 2);
    // the sample board is 40 × 30 mm (its file stores mils: a few nanometres off)
    let (bw, bh) = want.size.unwrap();
    assert!(
        (tr_model::units::to_mm(bw) - 40.0).abs() < 1e-5
            && (tr_model::units::to_mm(bh) - 30.0).abs() < 1e-5,
        "{bw} × {bh}"
    );
    assert!(want.min_track_width.is_some() && want.min_hole.is_some());
    for (name, value, _) in tr_ui::order::parameter_rows(&want) {
        assert!(shown(&h, name), "row {name}");
        assert!(shown(&h, &value), "value {value} of {name}");
    }
    assert!(shown(&h, "40.00 × 30.00 mm"));
    assert!(shown(&h, "Quantity"));
    // the files: every one of the package and the manifest
    for f in &pkg.files {
        assert!(shown(&h, &f.name), "{} listed", f.name);
    }
    assert!(shown(&h, "manifest.json"));
    assert!(shown(
        &h,
        &format!("In the package: {} files", pkg.files.len() + 1)
    ));
    // offline: Save Package and Close, no upload, no error line
    assert!(shown(&h, "Offline: nothing is uploaded."));
    assert!(h.state().order_pcb.as_ref().unwrap().error.is_none());
    for absent in ["Send", "Upload", "Submit"] {
        assert!(h.query_by_label(absent).is_none(), "no {absent} button");
    }
    h.get_by_label("Save Package").click();
    h.run();
    h.run();
    let out = dir
        .join("Project Outputs for Demo")
        .join("Order")
        .join("Demo_Demo.zip");
    assert!(out.is_file(), "{}", out.display());
    assert_eq!(
        h.state().order_pcb.as_ref().unwrap().saved.as_deref(),
        Some(out.as_path())
    );
    assert!(shown(&h, "Saved: "));
    let line = h
        .state()
        .messages
        .iter()
        .find(|m| m.starts_with("Order PCB: package saved – "))
        .cloned()
        .expect("Messages names the package");
    assert!(
        line.contains(&format!("{} files", pkg.files.len() + 1)) && line.ends_with("Demo_Demo.zip"),
        "{line}"
    );
    // the zip: the package's files in order, then the manifest; the manifest names every file with its digest
    let entries = zip_entries(&out);
    let names: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    let mut want_names: Vec<&str> = pkg.files.iter().map(|f| f.name.as_str()).collect();
    want_names.push("manifest.json");
    assert_eq!(names, want_names);
    for (f, e) in pkg.files.iter().zip(&entries) {
        assert_eq!(f.bytes, e.1, "{}", f.name);
    }
    let m: serde_json::Value = serde_json::from_slice(&entries.last().unwrap().1).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&entries.last().unwrap().1),
        manifest
    );
    assert_eq!(m["schema"], 1);
    assert_eq!(m["project"], "Demo");
    assert_eq!(m["board"], "Demo.PcbDoc");
    assert_eq!(m["quantity"], 5);
    assert_eq!(m["parameters"]["copper_layers"], 2);
    assert_eq!(m["parameters"]["board_width_mm"], 40.0);
    assert_eq!(m["parameters"]["board_height_mm"], 30.0);
    let listed = m["files"].as_array().unwrap();
    assert_eq!(listed.len(), pkg.files.len());
    for (row, f) in listed.iter().zip(&pkg.files) {
        assert_eq!(row["name"], f.name.as_str());
        assert_eq!(row["bytes"], f.bytes.len());
        assert_eq!(row["sha256"], tr_ui::release::sha256_hex(&f.bytes).as_str());
    }
    for want in [
        "gerber/copper_l1.gbr",
        "gerber/copper_l2.gbr",
        "gerber/profile.gbr",
        "assembly/bom.csv",
        "assembly/pick_place.csv",
    ] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    assert!(
        names.iter().any(|n| n.ends_with(".drl")) && names.iter().any(|n| n.ends_with(".gbrjob"))
    );
    // saved again: the same bytes
    let first = std::fs::read(&out).unwrap();
    h.get_by_label("Save Package").click();
    h.run();
    assert_eq!(
        std::fs::read(&out).unwrap(),
        first,
        "the same board gives the same package"
    );
    // Enter is the default button: the file is written again
    std::fs::remove_file(&out).unwrap();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(std::fs::read(&out).unwrap(), first, "Enter = Save Package");
    // a changed quantity is in the next package's manifest
    h.state_mut().order_pcb.as_mut().unwrap().quantity = 20;
    built(&mut h);
    h.get_by_label("Save Package").click();
    h.run();
    let entries = zip_entries(&out);
    let m: serde_json::Value = serde_json::from_slice(&entries.last().unwrap().1).unwrap();
    assert_eq!(m["quantity"], 20);
    // Close closes; the next window starts with the quantity of this session
    h.get_by_label("Close").click();
    h.run();
    assert!(!h.state().order_pcb_is_open());
    h.state_mut().open_order_pcb(BOARD);
    built(&mut h);
    assert_eq!(h.state().order_pcb.as_ref().unwrap().quantity, 20);
    // Esc closes it too
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(!h.state().order_pcb_is_open(), "Esc closes the window");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_with_unsaved_changes_is_saved_before_its_package() {
    let (mut h, dir) = harness("unsaved", BOARD);
    h.state_mut().open_order_pcb(BOARD);
    built(&mut h);
    assert!(h.state().order_pcb.as_ref().unwrap().built.is_some());
    // the board is edited behind the window
    let moved = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(BOARD).unwrap();
        let via = tr_model::ObjectId::from(ed.board.vias().iter().next().unwrap().id);
        // 40 mil: a distance the board file stores exactly (the editor's own moves are on that grid)
        ed.move_by(&[via], tr_model::Point::new(tr_model::mil(40.0), 0), "Move");
        ed.board.vias().iter().next().unwrap().position
    };
    h.run();
    h.run();
    {
        let w = h.state().order_pcb.as_ref().unwrap();
        assert!(w.unsaved && w.built.is_none());
    }
    assert!(shown(
        &h,
        "Demo.PcbDoc has unsaved changes – the package is built from the saved file."
    ));
    assert!(!shown(&h, "In the package:"));
    // Save Package is disabled; asked through the code it refuses with the reason and writes nothing
    let e = h.state_mut().save_order_package().unwrap_err();
    assert!(e.contains("has unsaved changes"), "{e}");
    let out = dir
        .join("Project Outputs for Demo")
        .join("Order")
        .join("Demo_Demo.zip");
    assert!(!out.exists());
    h.run();
    // Save All in the window: the package is built from the saved board
    h.get_by_label("Save All").click();
    built(&mut h);
    {
        let w = h.state().order_pcb.as_ref().unwrap();
        assert!(
            !w.unsaved && w.built.is_some(),
            "{:?} {:?}",
            w.error,
            h.state().messages
        );
    }
    assert!(shown(&h, "In the package:"));
    h.get_by_label("Save Package").click();
    h.run();
    assert!(out.is_file());
    // the saved file holds the via where it was moved to: the package is the saved state
    let (saved, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(BOARD)).unwrap();
    assert_eq!(saved.vias().iter().next().unwrap().position, moved);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_command_needs_a_board() {
    let (mut h, dir) = harness("sheet", "Top.SchDoc");
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Fabrication Outputs").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Order PCB…")).is_disabled(),
        "greyed without a board in front"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-149: the package is made on a worker thread from a snapshot – the window never shows a half state, a change
/// made while a build runs gives the package of the last state, and the build time is kept.
#[test]
fn the_package_is_built_on_a_worker_thread() {
    let (mut h, dir) = harness("worker", BOARD);
    h.state_mut().open_order_pcb(BOARD);
    // started, not taken yet: nothing is shown as the package before a frame takes the result
    assert!(h.state().order_pcb_building());
    assert!(h.state().order_pcb.as_ref().unwrap().built.is_none());
    // every frame until the result is in: the window says it is building, or lists the package – never both,
    // never neither, and Save Package is enabled only with the package
    let mut frames = 0;
    loop {
        h.step();
        let (building, listed) = (
            shown(&h, "Building the package…"),
            shown(&h, "In the package:"),
        );
        assert!(building != listed, "building {building}, listed {listed}");
        // (the first frame of a window is its sizing pass: nothing in it is enabled yet)
        if frames > 0 {
            let save = h.get_by_label("Save Package");
            assert_eq!(
                egui_kittest::kittest::NodeT::accesskit_node(&save).is_disabled(),
                building
            );
            if listed {
                break;
            }
        }
        frames += 1;
        assert!(frames < 2000, "the package never arrived");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.state().order_pcb_building());
    assert!(h.state().order_pcb.as_ref().unwrap().build_ms.is_some());
    assert!(shown(&h, "Board parameters") && shown(&h, "Copper layers"));
    // a change while a build runs: the result of the older state is dropped, the package is the last state's
    h.state_mut().order_pcb.as_mut().unwrap().quantity = 7;
    h.state_mut().order_pcb_refresh();
    assert!(h.state().order_pcb_building());
    h.state_mut().order_pcb.as_mut().unwrap().quantity = 9;
    h.state_mut().order_pcb_refresh();
    assert!(h.state().order_pcb_building());
    assert!(h.state_mut().order_pcb_wait());
    assert!(!h.state().order_pcb_building());
    let (_, manifest) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
    let m: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(m["quantity"], 9);
    // asked through the code while a build runs, Save Package waits for it and writes that package
    h.state_mut().order_pcb.as_mut().unwrap().quantity = 11;
    h.state_mut().order_pcb_refresh();
    assert!(h.state().order_pcb_building());
    let out = h.state_mut().save_order_package().unwrap();
    let entries = zip_entries(&out);
    let m: serde_json::Value = serde_json::from_slice(&entries.last().unwrap().1).unwrap();
    assert_eq!(m["quantity"], 11);
    // nothing to wait for now
    assert!(!h.state_mut().order_pcb_wait());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-149: the bill of materials of the package comes from the board's components or – the user's choice – from
/// the compiled schematic, exactly as Reports › Bill of Materials writes it; the manifest names the source and the
/// choice is kept for the session.
#[test]
fn the_bill_of_materials_comes_from_the_board_or_from_the_compiled_schematic() {
    // a part that is on a sheet and not on the board: R1 of Child.SchDoc becomes R7 (the board keeps its R1)
    let (mut h, dir) = harness_with("bom", BOARD, &|dir| {
        let child = dir.join("Child.SchDoc");
        let bytes = std::fs::read(&child).unwrap();
        let mut sh = tr_io_refeda::schdoc::read_schdoc(&child).unwrap();
        let n = sh
            .objects
            .iter_mut()
            .filter(|o| o.kind == tr_model::sch::SchKind::Designator && o.text == "R1")
            .map(|o| {
                o.text = "R7".into();
                o.raw = None;
            })
            .count();
        assert_eq!(n, 1);
        tr_io_refeda::schdoc::write_schdoc(&sh, Some(&bytes), &child).unwrap();
    });
    h.state_mut().open_order_pcb(BOARD);
    built(&mut h);
    let bom = |h: &Harness<'static, TracetiumApp>| -> (Vec<u8>, serde_json::Value) {
        let (pkg, manifest) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
        let f = pkg
            .files
            .iter()
            .find(|f| f.name == "assembly/bom.csv")
            .unwrap();
        (f.bytes.clone(), serde_json::from_str(&manifest).unwrap())
    };
    let board = {
        let p = h.state().project.as_ref().unwrap();
        p.boards
            .get(BOARD)
            .unwrap()
            .as_ref()
            .ok()
            .unwrap()
            .board()
            .clone()
    };
    // the default: the components of the board
    assert!(shown(&h, "Bill of materials from"));
    let (from_board, m) = bom(&h);
    assert_eq!(m["bom_source"], "board");
    assert_eq!(
        from_board,
        tr_out::assembly::bom_csv(&board, &Default::default())
    );
    assert!(!shown(&h, "BOM from the compiled schematic"));
    // the other choice
    h.get_by_label("Compiled schematic").click();
    built(&mut h);
    let added = h.state().order_pcb.as_ref().unwrap().bom_added;
    assert!(
        shown(
            &h,
            &format!(
                "BOM from the compiled schematic: {added} part(s) without a footprint on the board added"
            )
        ),
        "the window says where the BOM comes from"
    );
    let (from_sch, m) = bom(&h);
    assert_eq!(m["bom_source"], "schematic");
    // … is the file of Reports › Bill of Materials, byte for byte
    let files = h
        .state_mut()
        .generate_outputs(BOARD, tr_ui::OutputKind::Bom);
    let csv = files
        .iter()
        .find(|f| f.extension().is_some_and(|e| e == "csv"))
        .expect("Reports › Bill of Materials writes a csv");
    assert_eq!(from_sch, std::fs::read(csv).unwrap());
    // the part the schematic adds is in it and not in the board's list; the board's part is in both
    assert_eq!(added, 1);
    let (sch_text, board_text) = (
        String::from_utf8_lossy(&from_sch).to_string(),
        String::from_utf8_lossy(&from_board).to_string(),
    );
    assert!(
        sch_text.contains("R7") && sch_text.contains("R1"),
        "{sch_text}"
    );
    assert!(
        !board_text.contains("R7") && board_text.contains("R1"),
        "{board_text}"
    );
    // the pick-and-place file is what stands on the board, whatever the BOM source
    let (pkg, _) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
    let pnp = pkg
        .files
        .iter()
        .find(|f| f.name == "assembly/pick_place.csv")
        .unwrap();
    assert_eq!(
        pnp.bytes,
        tr_out::assembly::pick_and_place_csv(
            &board,
            &Default::default(),
            &tr_out::assembly::PnpOptions::beside_gerber()
        )
    );
    assert!(!String::from_utf8_lossy(&pnp.bytes).contains("R7"));
    // saved: the manifest in the zip says so
    h.get_by_label("Save Package").click();
    h.run();
    let out = dir
        .join("Project Outputs for Demo")
        .join("Order")
        .join("Demo_Demo.zip");
    let entries = zip_entries(&out);
    let m: serde_json::Value = serde_json::from_slice(&entries.last().unwrap().1).unwrap();
    assert_eq!(m["bom_source"], "schematic");
    // kept for the session: the next window starts with it
    h.get_by_label("Close").click();
    h.run();
    h.state_mut().open_order_pcb(BOARD);
    built(&mut h);
    assert_eq!(
        h.state().order_pcb.as_ref().unwrap().bom_source,
        tr_ui::order::BomSource::Schematic
    );
    // and back
    h.get_by_label("Board components").click();
    built(&mut h);
    let (again, m) = bom(&h);
    assert_eq!(m["bom_source"], "board");
    assert_eq!(again, from_board);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board file has an origin of its own: the package is the one of the same board without it, so the parts still
/// stand on their pads – also when a variant's own values write the placement file again.
#[test]
fn the_placement_of_the_package_counts_from_the_origin_of_its_gerber_files() {
    let package = |tag: &str, prepare: &dyn Fn(&std::path::Path), variant: Option<&str>| {
        let (mut h, dir) = harness_with(tag, BOARD, prepare);
        h.state_mut().variant = variant.map(Into::into);
        h.state_mut().open_order_pcb(BOARD);
        built(&mut h);
        let (pkg, _) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(BOARD)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let text = |name: &str| {
            let f = pkg.files.iter().find(|f| f.name == name).unwrap();
            String::from_utf8(f.bytes.clone()).unwrap()
        };
        let files = ["assembly/pick_place.csv", "gerber/copper_l1.gbr"].map(text);
        (files, board.origin())
    };
    let own_origin = |dir: &std::path::Path| {
        let file = dir.join(BOARD);
        let mut bytes = std::fs::read(&file).unwrap();
        let (old, new) = (
            b"|ORIGINX=0mil|ORIGINY=0mil|",
            b"|ORIGINX=9mil|ORIGINY=8mil|",
        );
        let at: Vec<usize> = (0..bytes.len())
            .filter(|i| bytes[*i..].starts_with(old))
            .collect();
        assert_eq!(at.len(), 1);
        bytes[at[0]..][..new.len()].copy_from_slice(new);
        std::fs::write(&file, bytes).unwrap();
    };
    for (variant, value) in [(None, "10k"), (Some("R1 22k"), "22k")] {
        let ([placed, copper], origin) = package("origin0", &|_| {}, variant);
        assert_eq!(origin, tr_model::Point::ORIGIN);
        // R1 stands between its two pads
        assert!(
            placed.contains(&format!("R1,{value},R0603,Top,15.2400,15.2400,")),
            "{placed}"
        );
        for pad in ["X14478000Y15240000D03*", "X16002000Y15240000D03*"] {
            assert!(copper.contains(pad), "{pad}");
        }
        let (files, origin) = package("origin9", &own_origin, variant);
        let mil = tr_model::mil;
        assert_eq!(origin, tr_model::Point::new(mil(9.0), mil(8.0)));
        assert_eq!(files, [placed, copper]);
    }
}

/// The operations of a Gerber file: flashes, draws and regions.
fn operations(gerber: &[u8]) -> usize {
    let text = String::from_utf8_lossy(gerber);
    let of = |what: &str| text.lines().filter(|l| l.ends_with(what)).count();
    of("D03*") + of("D01*") + of("G36*")
}

/// QUEUE Q-288: a part the current variant does not fit gets no paste in the order package, in the Gerber files and in
/// those of an OutJob; copper and mask stay, and Messages says it. Without a variant every part has its paste.
#[test]
fn the_paste_of_every_gerber_output_follows_the_variant() {
    let note = "[Info] No paste for 1 part the variant \"Without R1\" does not fit";
    let mut pads = Vec::new();
    for variant in [None, Some("Without R1".to_string())] {
        let tag = format!("paste-{}", variant.is_some());
        let (mut h, dir) = harness(&tag, BOARD);
        h.state_mut().variant = variant.clone();
        // the order package
        h.state_mut().open_order_pcb(BOARD);
        built(&mut h);
        let (pkg, _) = h.state().order_pcb.as_ref().unwrap().built.clone().unwrap();
        let of = |n: &str| operations(&pkg.files.iter().find(|f| f.name == n).unwrap().bytes);
        let order = ["paste_top", "mask_top", "copper_l1"].map(|n| of(&format!("gerber/{n}.gbr")));
        // File › Fabrication Outputs › Gerber Files + NC Drill
        let files = h
            .state_mut()
            .generate_outputs(BOARD, tr_ui::OutputKind::Gerber);
        let file = |ends: &str| {
            let path = files.iter().find(|p| p.ends_with(ends)).unwrap();
            operations(&std::fs::read(path).unwrap())
        };
        let gerber = ["paste_top.gbr", "mask_top.gbr", "copper_l1.gbr"].map(file);
        assert_eq!(gerber, order);
        let said = h.state().messages.iter().any(|m| m == note);
        assert_eq!(said, variant.is_some(), "{:?}", h.state().messages);
        // the Gerber X2 output of the OutJob
        let files = h.state_mut().generate_outjob("Demo.OutJob");
        let paste = files.iter().find(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.contains("Paste") && name.contains("Top")
        });
        let paste = operations(&std::fs::read(paste.expect("a paste file")).unwrap());
        assert_eq!(paste, gerber[0]);
        let said = h.state().messages.iter().filter(|m| m.contains("No paste"));
        let want =
            "[Info] Gerber X2 Files: No paste for 1 part the variant \"Without R1\" does not fit";
        let want: Vec<&str> = variant.iter().map(|_| want).collect();
        assert_eq!(said.collect::<Vec<_>>(), want);
        pads.push(gerber);
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(pads[0][0] > pads[1][0], "{pads:?}");
    assert_eq!(pads[0][1..], pads[1][1..]);
}
