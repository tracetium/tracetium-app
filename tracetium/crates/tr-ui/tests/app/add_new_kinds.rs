//! QUEUE Q-354 step 4 (D0, P1 #47, P-env-0102): the menus Add New to Project offers. One shared list of kinds
//! (Schematic, PCB, Schematic Library, PCB Library) in File › New, Project › Add New to Project and the project's
//! right-click menu; a kind the open project cannot take is shown disabled with the reason as hover text, never left
//! out. A PrjPcb project takes all four; a KiCad project takes a new sheet, a board only while it has none, and no
//! library (KiCad libraries live in library tables). Synthetic samples, no private data.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::adddoc::NewDocKind;
use tr_ui::TracetiumApp;

const KINDS: [&str; 4] = ["Schematic", "PCB", "Schematic Library", "PCB Library"];

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-q354-kinds-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The synthetic two-sheet KiCad project of the tr-io-kicad fixtures (LF line ends), with or without its board.
fn kicad(tag: &str, board: bool) -> PathBuf {
    let d = temp(tag);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::write(d.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    if board {
        std::fs::write(
            d.join("demo.kicad_pcb"),
            lf(src.join("board7/board.kicad_pcb")),
        )
        .unwrap();
    }
    std::fs::write(
        d.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    d.join("demo.kicad_pro")
}

fn harness(prj: &Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .with_max_steps(32)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// The Projects panel's project entry › right-click › Add New to Project (the submenu is open afterwards; the same
/// add_new_items list as File › New and Project › Add New to Project).
fn open_add_new(h: &mut Harness<'static, TracetiumApp>) {
    let prj = h.state().project.as_ref().unwrap().file_label();
    let at = h.get_by_label(&format!("{prj} project")).rect().center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.query_all_by_label_contains("Add New to Project")
        .last()
        .expect("context › Add New to Project")
        .click();
    h.run();
}

/// Enabled state of every kind in the open submenu, in KINDS order.
fn enabled(h: &Harness<'static, TracetiumApp>) -> Vec<bool> {
    KINDS
        .iter()
        .map(|k| {
            !h.query_all_by_label(k)
                .last()
                .expect(k)
                .accesskit_node()
                .is_disabled()
        })
        .collect()
}

/// A PrjPcb project: all four kinds enabled; Schematic Library from the menu opens the notice tab of Schlib1.SchLib
/// and writes nothing.
#[test]
fn prjpcb_menu_offers_all_four_kinds() {
    let base = temp("prjpcb");
    let prj = tr_io_refeda::sample::write_sample_project(&base.join("prj")).unwrap();
    let mut h = harness(&prj);
    open_add_new(&mut h);
    assert_eq!(enabled(&h), [true; 4]);
    {
        let p = h.state().project.as_ref().unwrap();
        for k in NewDocKind::ALL {
            assert_eq!(p.add_new_refusal(k), None, "{k:?}");
        }
    }
    h.query_all_by_label("Schematic Library")
        .last()
        .unwrap()
        .click();
    h.run();
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Schlib1.SchLib"));
    assert!(h
        .query_by_label_contains("Schlib1.SchLib (not saved) – it holds Component_1.")
        .is_some());
    assert!(!prj.parent().unwrap().join("Schlib1.SchLib").exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// A KiCad project with its board: Schematic enabled, PCB and both libraries disabled with the reason; Schematic from
/// the menu adds Sheet1.kicad_sch in memory (nothing on disk).
#[test]
fn kicad_menu_disables_board_and_libraries_with_the_reason() {
    let prj = kicad("board", true);
    let dir = prj.parent().unwrap().to_path_buf();
    let mut h = harness(&prj);
    open_add_new(&mut h);
    assert_eq!(enabled(&h), [true, false, false, false]);
    {
        let p = h.state().project.as_ref().unwrap();
        assert_eq!(
            p.add_new_refusal(NewDocKind::Pcb).as_deref(),
            Some("This KiCad project already has its board demo.kicad_pcb")
        );
        for k in [NewDocKind::SchLib, NewDocKind::PcbLib] {
            assert_eq!(
                p.add_new_refusal(k).as_deref(),
                Some("KiCad libraries live in library tables – not changed here")
            );
        }
    }
    h.query_all_by_label("Schematic").last().unwrap().click();
    h.run();
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Sheet1.kicad_sch"));
    assert!(
        !dir.join("Sheet1.kicad_sch").exists(),
        "nothing on disk before the save"
    );
    assert_eq!(
        h.state().dirty_documents().len(),
        2,
        "{:?}",
        h.state().dirty_documents()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A KiCad project without its board: PCB is enabled and makes demo.kicad_pcb in memory only.
#[test]
fn kicad_menu_offers_the_board_while_the_project_has_none() {
    let prj = kicad("noboard", false);
    let dir = prj.parent().unwrap().to_path_buf();
    let mut h = harness(&prj);
    open_add_new(&mut h);
    assert_eq!(enabled(&h), [true, true, false, false]);
    h.query_all_by_label("PCB").last().unwrap().click();
    h.run();
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "demo.kicad_pcb"));
    assert!(!dir.join("demo.kicad_pcb").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
