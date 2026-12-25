//! Assembly › Assembly BOM: one bill of materials for all boards of a multi-board assembly – equal parts of different
//! boards on one line, every part named with its board, a board used twice counted twice. The expected files are
//! written out by hand. Synthetic projects only.
use super::assembly_connect::{harness, temp};
use super::assembly_harness::joined;
use super::assembly_parts::{with_case, BOX};
use super::assembly_step::wait_done;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::toast::ToastKind;
use tr_ui::TracetiumApp;

/// A KiCad board project with parts (designator, value, footprint).
fn kicad_project(dir: &Path, name: &str, parts: &[(&str, &str, &str)]) -> PathBuf {
    let mut b = String::from(
        "(kicad_pcb (version 20221018) (generator pcbnew) (general (thickness 1.6)) (paper \"A4\")
          (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (net 0 \"\")\n",
    );
    for (i, (des, value, footprint)) in parts.iter().enumerate() {
        b += &format!(
            "(footprint \"{footprint}\" (layer \"F.Cu\") (at {} 10)
              (fp_text reference \"{des}\" (at 0 0) (layer \"F.SilkS\"))
              (fp_text value \"{value}\" (at 0 1) (layer \"F.Fab\"))
              (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\")))\n",
            5 + 5 * i
        );
    }
    std::fs::write(dir.join(format!("{name}.kicad_pcb")), b + ")\n").unwrap();
    let project = dir.join(format!("{name}.kicad_pro"));
    std::fs::write(&project, "{}\n").unwrap();
    project
}

fn bom_dir(h: &Harness<'static, TracetiumApp>, k: &str) -> PathBuf {
    let dir = h.state().assembly_docs[k].dir();
    dir.join("Project Outputs for Sys/BOM")
}

fn csv(h: &Harness<'static, TracetiumApp>, k: &str) -> String {
    std::fs::read_to_string(bom_dir(h, k).join("Sys BOM.csv")).unwrap()
}

fn export(h: &mut Harness<'static, TracetiumApp>, k: &str) {
    h.state_mut().messages.clear();
    assert!(h.state_mut().assembly_export_bom(k));
    assert!(!h.state_mut().assembly_export_bom(k), "one at a time");
    wait_done(h, k);
}

/// Main (MB1) and Psu twice (MB2, MB3).
fn three_boards(tag: &str) -> (Harness<'static, TracetiumApp>, String, PathBuf) {
    let dir = temp(tag);
    let main = kicad_project(
        &dir,
        "Main",
        &[
            ("R1", "10k", "R:0603"),
            ("R10", "10k", "R:0603"),
            ("R2", "1k", "R:0603"),
            ("U1", "MCU", "QFN"),
        ],
    );
    let psu = kicad_project(
        &dir,
        "Psu",
        &[
            ("R1", "10k", "R:0603"),
            ("R5", "10k", "R:0805"),
            ("U1", "BUCK", "SOIC"),
        ],
    );
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    for p in [&main, &psu, &psu] {
        app.assembly_add_board(&k, p, None).unwrap();
    }
    (harness(app), k, psu)
}

#[test]
fn equal_parts_of_all_boards_are_one_line_and_a_board_used_twice_counts_twice() {
    let (mut h, k, _) = three_boards("bom");
    h.get_by_label("Assembly BOM").click();
    wait_done(&mut h, &k);
    assert_eq!(
        csv(&h, &k),
        "Line,Quantity,Designators,Value,Footprint,Fitted\r\n\
         1,4,\"MB1:R1, MB1:R10, MB2:R1, MB3:R1\",10k,0603,Yes\r\n\
         2,1,MB1:R2,1k,0603,Yes\r\n\
         3,1,MB1:U1,MCU,QFN,Yes\r\n\
         4,2,\"MB2:R5, MB3:R5\",10k,0805,Yes\r\n\
         5,2,\"MB2:U1, MB3:U1\",BUCK,SOIC,Yes\r\n"
    );
    let xlsx = std::fs::read(bom_dir(&h, &k).join("Sys BOM.xlsx")).unwrap();
    assert!(xlsx.starts_with(b"PK"));
    // only the two finished files are in the folder
    assert_eq!(std::fs::read_dir(bom_dir(&h, &k)).unwrap().count(), 2);
    let app = h.state();
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.text, "Assembly BOM written · 10 parts in 5 lines");
    assert_eq!(toast.kind, ToastKind::Ok);
    let line = "BOM of Sys: 3 boards, 10 parts in 5 lines → ";
    let m = &app.messages;
    assert!(m.iter().any(|l| l.starts_with(line)), "{m:?}");
}

#[test]
fn a_board_that_cannot_be_read_is_named_and_without_any_the_old_files_stay() {
    let (mut h, k, psu) = three_boards("bom-missing");
    std::fs::remove_file(psu.with_extension("kicad_pcb")).unwrap();
    export(&mut h, &k);
    let first = csv(&h, &k);
    assert_eq!(
        first,
        "Line,Quantity,Designators,Value,Footprint,Fitted\r\n\
         1,2,\"MB1:R1, MB1:R10\",10k,0603,Yes\r\n\
         2,1,MB1:R2,1k,0603,Yes\r\n\
         3,1,MB1:U1,MCU,QFN,Yes\r\n"
    );
    let app = h.state();
    for d in ["MB2", "MB3"] {
        let start = format!("[Error] {d}: board left out – ");
        let n = app.messages.iter().filter(|l| l.starts_with(&start));
        assert_eq!(n.count(), 1, "{:?}", app.messages);
    }
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Warning);
    assert!(
        toast.text.ends_with(" · 2 boards left out"),
        "{}",
        toast.text
    );

    std::fs::remove_file(psu.with_file_name("Main.kicad_pcb")).unwrap();
    export(&mut h, &k);
    assert_eq!(csv(&h, &k), first);
    let toast = h.state().toast.as_ref().unwrap();
    assert_eq!(toast.text, "Assembly BOM: nothing written");
}

#[test]
fn parts_without_a_footprint_come_from_the_schematic_once_per_board() {
    let dir = temp("bom-sch");
    let project = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    // C7 is in the schematic only
    tr_io_refeda::sample::write_schdoc_records(
        &dir.join("Extra.SchDoc"),
        &[
            "|RECORD=1|LibReference=CAP|PartCount=2|Location.X=100|Location.Y=100|CurrentPartId=1|Color=128",
            "|RECORD=34|OwnerIndex=1|Location.X=120|Location.Y=110|Text=C7|Name=Designator|Color=8388608",
            "|RECORD=41|OwnerIndex=1|Location.X=120|Location.Y=90|Text=100n|Name=Comment|Color=8388608",
        ],
    )
    .unwrap();
    let list = |doc: &str| {
        let text = std::fs::read_to_string(&project).unwrap();
        let next = format!("\r\n[Document90]\r\nDocumentPath={doc}\r\n");
        std::fs::write(&project, text + &next).unwrap();
    };
    list("Extra.SchDoc");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    for _ in 0..2 {
        app.assembly_add_board(&k, &project, Some("Demo.PcbDoc"))
            .unwrap();
    }
    let mut h = harness(app);
    export(&mut h, &k);
    let quantity = |h: &Harness<'static, TracetiumApp>, designators: &str| {
        let text = csv(h, &k);
        let line = text.lines().find(|l| l.contains(designators));
        line.map(|l| l.split(',').nth(1).unwrap().to_string())
    };
    let two = Some("2".to_string());
    assert_eq!(quantity(&h, "MB1:R1, MB2:R1"), two);
    assert_eq!(quantity(&h, "MB1:C7, MB2:C7"), two);
    let said = |h: &Harness<'static, TracetiumApp>, line: &str| {
        let m = &h.state().messages;
        assert!(m.iter().any(|l| l == line), "{line} in {m:?}");
    };
    for d in ["MB1", "MB2"] {
        said(
            &h,
            &format!(
                "[Info] {d}: 1 part without a footprint on the board listed from the schematic"
            ),
        );
    }
    said(
        &h,
        "[Info] MB1: the project has 2 variants; the assembly BOM lists every part as fitted",
    );

    // a second board in the project, without R1: R1 is a part of the first board only, and nothing says for which
    // board C7 is
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    std::fs::write(dir.join("Second.PcbDoc"), blank).unwrap();
    list("Second.PcbDoc");
    h.state_mut()
        .assembly_add_board(&k, &project, Some("Second.PcbDoc"))
        .unwrap();
    export(&mut h, &k);
    assert_eq!(quantity(&h, "MB1:R1, MB2:R1"), two);
    let text = csv(&h, &k);
    assert!(!text.contains("MB3:") && !text.contains("C7"), "{text}");
    said(
        &h,
        "[Warning] MB1: 1 part of the schematic on no board of the project, not listed: C7",
    );

    // the second board cannot be read: C7 may be on it
    std::fs::write(dir.join("Second.PcbDoc"), "no board").unwrap();
    export(&mut h, &k);
    said(
        &h,
        "[Warning] MB1: 1 part of the schematic on no board of the project, or on a board that cannot be read (Second.PcbDoc), not listed: C7",
    );
}

#[test]
fn the_bom_is_in_the_reports_menu_too_and_greyed_without_an_assembly() {
    let open = |h: &mut Harness<'static, TracetiumApp>| {
        h.get_by_label("Reports").click();
        h.run_steps(10);
    };
    let mut h = harness(TracetiumApp::new());
    open(&mut h);
    let item = h.get_by_label("Assembly BOM");
    assert!(item.accesskit_node().is_disabled());

    let (mut h, k, _) = three_boards("bom-menu");
    // the tab's button has the same name
    let button = h.get_by_label("Assembly BOM").rect();
    open(&mut h);
    let item = h
        .get_all_by_label("Assembly BOM")
        .find(|n| n.rect() != button);
    item.expect("in the menu").click();
    wait_done(&mut h, &k);
    assert!(bom_dir(&h, &k).join("Sys BOM.csv").is_file());
}

/// Two wheels from one file are one line; the cable is its housings and wires until its file is gone.
#[test]
fn mechanical_parts_and_cables_are_listed_and_a_lost_cable_is_named() {
    let (mut app, k, ends) = joined("bom-parts");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    std::fs::write(doc.dir().join("Wheel.step"), BOX).unwrap();
    for _ in 0..2 {
        doc.add_part_file(&doc.dir().join("Wheel.step")).unwrap();
    }
    let mut h = harness(app);
    export(&mut h, &k);
    let text = csv(&h, &k);
    for row in [
        ",2,\"Wheel, Wheel 2\",Wheel,,",
        ",2,\"W1:P1, W1:P2\",\"Connector, 2 pins\",,",
        ",2,\"W1:wire 1, W1:wire 2\",Wire,,",
    ] {
        assert!(text.contains(row), "{row} in {text}");
    }
    let m = &h.state().messages;
    let line = "BOM of Sys: 2 boards, 2 mechanical parts, 1 cable, ";
    assert!(m.iter().any(|l| l.starts_with(line)), "{m:?}");
    // the 3D file has no cables and says so
    assert!(h.state_mut().assembly_export_step(&k));
    wait_done(&mut h, &k);
    let said = "[Info] cables are not in the STEP file: W1";
    assert!(h.state().messages.iter().any(|l| l == said));

    let file = h.state().assembly_docs[&k].dir().join("Harnesses/W1.TrHar");
    std::fs::remove_file(file).unwrap();
    h.state_mut().assembly_reload(&k);
    export(&mut h, &k);
    assert!(!csv(&h, &k).contains("W1:"));
    let app = h.state();
    let start = "[Error] W1: cable left out – ";
    assert!(app.messages.iter().any(|l| l.starts_with(start)));
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Warning);
    assert!(
        toast.text.ends_with(" · 1 cable left out"),
        "{}",
        toast.text
    );
}

#[test]
fn different_files_of_one_name_are_different_lines() {
    let (mut app, k, _, dir) = with_case("bom-names");
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("other/Case.step"), BOX).unwrap();
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    for file in ["parts/Case.step", "other/Case.step", "parts/Case.step"] {
        doc.add_part_file(&dir.join(file)).unwrap();
    }
    let mut h = harness(app);
    export(&mut h, &k);
    let text = csv(&h, &k);
    for row in [
        ",2,\"Case, Case 3\",parts/Case.step,,",
        ",1,Case 2,other/Case.step,,",
    ] {
        assert!(text.contains(row), "{row} in {text}");
    }
}
