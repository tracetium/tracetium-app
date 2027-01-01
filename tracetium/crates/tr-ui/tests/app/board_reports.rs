//! Q-503: Reports › Board Information… and Net Lengths…. The expected numbers are worked out by hand from the drawn
//! geometry, or taken from the drill files, never from the code of the report.
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mm, Point, Rect};
use tr_model::{
    Board, CopperKind, DielectricKind, Hole, HoleKind, Layer, RuleKind, Scope, Side, StackEntry,
    Stackup,
};
use tr_ui::board_report::{Format, Report, Table, Unit, Unrouted};
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const MM: Unit = Unit { mil: false };

fn tables(b: &Board, report: Report) -> Vec<Table> {
    report.tables(b, &Unrouted::new(), &BTreeSet::new(), MM)
}

fn table<'a>(tables: &'a [Table], name: &str) -> &'a Table {
    tables.iter().find(|t| t.name == name).unwrap()
}

/// The texts of the row whose first cell is `first`.
fn row<'a>(t: &'a Table, first: &str) -> Vec<&'a str> {
    let r = t.rows.iter().find(|r| r.cells[0].text == first);
    let r = r.unwrap_or_else(|| panic!("no row {first} in {:?}", t.rows));
    r.cells.iter().map(|c| c.text.as_str()).collect()
}

fn texts(t: &Table) -> Vec<Vec<&str>> {
    let cells = |r: &'_ tr_ui::board_report::Row| r.cells.len();
    assert!(t.rows.iter().all(|r| cells(r) == t.heads.len()));
    t.rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.text.as_str()).collect())
        .collect()
}

/// Four copper layers of 0.035 mm with 0.2 / 1.0 / 0.2 mm between them.
fn four_layers() -> Stackup {
    let mut s = Stackup::simple(4, mm(1.6));
    s.entries.clear();
    for i in 0..4u8 {
        s.entries.push(StackEntry::Copper {
            index: i,
            name: format!("L{}", i + 1),
            kind: CopperKind::Signal,
            thickness: mm(0.035),
            plane_net: None,
        });
        if i < 3 {
            s.entries.push(StackEntry::Dielectric {
                name: format!("D{}", i + 1),
                kind: DielectricKind::Core,
                thickness: mm(if i == 1 { 1.0 } else { 0.2 }),
                dk: 4.2,
                df: 0.02,
                material: "FR-4".into(),
            });
        }
    }
    s
}

/// A 40 × 30 mm board with one route of every kind.
fn known_board() -> Board {
    let mut b = Board::builder(4, mm(1.6));
    b.stackup(four_layers());
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let [a, p, n] = ["A", "D_P", "D_N"].map(|x| b.net(x));
    let l = Layer::Copper;
    // A: 3-4-5 slope on L1, a blind via, 6 mm on L2, a half circle of radius 2 mm on L2
    b.add_track(
        l(0),
        Point::mm(0.0, 0.0),
        Point::mm(3.0, 4.0),
        mm(0.2),
        Some(a),
    );
    b.add_via_span(Point::mm(3.0, 4.0), mm(0.6), mm(0.3), 0, 1, Some(a));
    b.add_track(
        l(1),
        Point::mm(3.0, 4.0),
        Point::mm(9.0, 4.0),
        mm(0.15),
        Some(a),
    );
    b.add_arc(
        l(1),
        Point::mm(9.0, 6.0),
        mm(2.0),
        270.0,
        90.0,
        mm(0.12),
        Some(a),
    );
    // a track of a hatched pour is no route
    let (from, to) = (Point::mm(0.0, 25.0), Point::mm(5.0, 25.0));
    let hatch = b.add_track(l(0), from, to, mm(0.1), Some(a));
    b.track_mut(hatch).unwrap().pour = Some(tr_model::PolygonId(999));
    // a through via used on one layer only adds nothing
    b.add_via(Point::mm(9.0, 8.0), mm(0.6), mm(0.3), Some(a));
    // the pair: 10 mm and 10.5 mm
    b.add_track(
        l(0),
        Point::mm(10.0, 20.0),
        Point::mm(20.0, 20.0),
        mm(0.2),
        Some(p),
    );
    b.add_track(
        l(0),
        Point::mm(10.0, 21.0),
        Point::mm(20.5, 21.0),
        mm(0.2),
        Some(n),
    );
    b.add_net_class("USB", vec![p, n]);
    b.add_diff_pair("D", p, n);
    b.add_rule(
        "Length",
        1,
        Scope::Net("A".into()),
        Scope::All,
        RuleKind::Length {
            min: mm(5.0),
            max: mm(12.0),
        },
    );
    let u = b.add_component("U1", "X", Point::mm(20.0, 10.0), 0.0, Side::Top);
    let mut hole = Hole::round(mm(1.0), true);
    hole.kind = HoleKind::Slot {
        length: mm(2.5),
        rotation: 0.0,
    };
    b.add_th_pad(
        Some(u),
        "1",
        Point::mm(20.0, 10.0),
        tr_model::PadShape::round(mm(2.0)),
        hole,
        None,
    );
    b.build()
}

#[test]
fn lengths_of_a_known_board_match_the_hand_calculation() {
    let b = known_board();
    let t = tables(&b, Report::NetLengths);
    // 5 + 6 + 2π mm; the blind via goes from the middle of L1 to the middle of L2: 0.0175 + 0.2 + 0.0175 mm
    let tracks = 11.0 + 2.0 * PI;
    let nets = table(&t, "Nets");
    let want = [
        "A".to_string(),
        "".into(),
        format!("{:.3}", tracks + 0.235),
        format!("{tracks:.3}"),
        "0.235".into(),
        "2".into(),
        "0".into(),
        "5.000".into(),
        "12.000".into(),
        "Too long".into(),
    ];
    assert_eq!(row(nets, "A"), want);
    assert_eq!(row(nets, "D_N")[1..4], ["USB", "10.500", "10.500"]);
    let class = [
        "USB", "2", "20.500", "10.000", "D_P", "10.500", "D_N", "0.500", "0",
    ];
    assert_eq!(texts(table(&t, "Classes")), [class]);
    let pair = ["D", "D_P", "10.000", "D_N", "10.500", "0.500", "0"];
    assert_eq!(texts(table(&t, "Differential Pairs")), [pair]);
}

#[test]
fn board_information_of_a_known_board_matches_the_hand_calculation() {
    let b = known_board();
    let t = tables(&b, Report::BoardInformation);
    let g = table(&t, "General");
    for (name, value) in [
        ("Board width", "40.000"),
        ("Board height", "30.000"),
        ("Board area without cut-outs", "1200.00"),
        ("Board thickness", "1.540"),
        ("Copper layers", "4"),
        ("Components on top", "1"),
        ("Nets", "3"),
        ("Holes", "3"),
        ("Smallest hole", "0.300"),
        ("Narrowest copper track or arc", "0.120"),
    ] {
        assert_eq!(row(g, name)[1], value, "{name}");
    }
    let holes = [
        ["0.300", "Round", "", "Yes", "Through", "1", "0", "1"],
        ["0.300", "Round", "", "Yes", "L1 – L2", "1", "0", "1"],
        ["1.000", "Slot", "2.500", "Yes", "Through", "1", "1", "0"],
    ];
    assert_eq!(texts(table(&t, "Holes")), holes);
    let objects = table(&t, "Objects");
    assert_eq!(row(objects, "Tracks"), ["Tracks", "4", "0"]);
    assert_eq!(row(objects, "Tracks of hatched pours")[1], "1");
    assert_eq!(row(objects, "Through pads"), ["Through pads", "1", "1"]);
    assert_eq!(row(objects, "Blind and buried vias")[1], "1");
    let layers = texts(table(&t, "Layers"));
    let physical = layers.iter().filter(|r| !r[2].is_empty());
    assert_eq!(physical.count(), 7);
    assert_eq!(layers[1], ["D1", "Core", "0.200", "FR-4", "4.20", ""]);
}

#[test]
fn a_net_with_one_pad_is_not_too_short_for_its_length_rule() {
    let mut b = Board::builder(2, mm(1.6));
    let [lone, two] = ["LONE", "TWO"].map(|n| b.net(n));
    for (x, net) in [(0.0, lone), (5.0, two), (9.0, two)] {
        let hole = Hole::round(mm(1.0), true);
        let shape = tr_model::PadShape::round(mm(2.0));
        b.add_th_pad(None, "1", Point::mm(x, 0.0), shape, hole, Some(net));
    }
    let (min, max) = (mm(5.0), mm(12.0));
    let kind = RuleKind::Length { min, max };
    b.add_rule("Length", 1, Scope::All, Scope::All, kind);
    let t = tables(&b.build(), Report::NetLengths);
    let state = |net: &str| row(table(&t, "Nets"), net)[9].to_string();
    assert_eq!(state("LONE"), "Nothing to route");
    assert_eq!(state("TWO"), "Too short");
}

#[test]
fn an_empty_board_reports_zeros_and_empty_tables() {
    let b = Board::builder(2, mm(1.6)).build();
    for report in [Report::BoardInformation, Report::NetLengths] {
        for t in tables(&b, report) {
            texts(&t);
            let full = ["General", "Layers", "Objects"].contains(&t.name);
            assert_eq!(t.rows.is_empty(), !full, "{}", t.name);
            assert!(full || !t.empty.is_empty(), "{}", t.name);
        }
    }
    let t = tables(&b, Report::BoardInformation);
    assert_eq!(row(table(&t, "General"), "Board outline")[1], "none");
    assert_eq!(row(table(&t, "General"), "Holes")[1], "0");
    let counts = texts(table(&t, "Objects"));
    assert!(counts
        .iter()
        .all(|r| r[1] == "0" && ["", "0"].contains(&r[2])));
}

fn harness(project: &Path, doc: &str) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(project).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-reports-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample(tag: &str) -> (PathBuf, Harness<'static, TracetiumApp>) {
    let dir = folder(tag);
    let project = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (dir, harness(&project, PCB))
}

fn board(h: &Harness<'static, TracetiumApp>, doc: &str) -> Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[doc].as_ref().unwrap().board().clone()
}

/// Holes per drill size, read back from the text of the drill files.
fn drilled(b: &Board) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for set in tr_out::excellon::drill_sets(b) {
        let bytes = tr_out::excellon::write_excellon(&set, b.copper_count(), &Default::default());
        let text = String::from_utf8(bytes).unwrap();
        let mut sizes = BTreeMap::new();
        let mut now = String::new();
        for l in text.lines() {
            if let (Some((tool, size)), true) = (l.split_once('C'), l.starts_with('T')) {
                let size: f64 = size.parse().unwrap();
                sizes.insert(tool.to_string(), format!("{size:.3}"));
            } else if l.starts_with('T') {
                now = sizes.get(l).cloned().unwrap_or_default();
            } else if l.starts_with('X') || l.starts_with("G00X") {
                *out.entry(now.clone()).or_default() += 1;
            }
        }
    }
    out
}

#[test]
fn hole_counts_match_the_written_drill_files() {
    let (dir, h) = sample("holes");
    for b in [board(&h, PCB), known_board()] {
        let t = tables(&b, Report::BoardInformation);
        let mut got: BTreeMap<String, usize> = BTreeMap::new();
        for r in texts(table(&t, "Holes")) {
            *got.entry(r[0].into()).or_default() += r[5].parse::<usize>().unwrap();
        }
        assert!(!got.is_empty());
        assert_eq!(got, drilled(&b));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The numbers of the KiCad board, worked out from the coordinates in its file.
#[test]
fn a_kicad_board_reports_the_numbers_of_its_file() {
    const DOC: &str = "demo.kicad_pcb";
    let dir = folder("kicad");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::copy(fixtures.join("demo7").join(f), dir.join(f)).unwrap();
    }
    std::fs::copy(fixtures.join("board7/board.kicad_pcb"), dir.join(DOC)).unwrap();
    let project = dir.join("demo.kicad_pro");
    let text = r#"{ "meta": { "filename": "demo.kicad_pro", "version": 1 } }"#;
    std::fs::write(&project, text).unwrap();
    let mut h = harness(&project, DOC);
    h.state_mut()
        .open_board_report(DOC, Report::BoardInformation);
    h.state_mut().open_board_report(DOC, Report::NetLengths);
    h.run();

    let info = &h.state().board_info.as_ref().unwrap().tables;
    let g = table(info, "General");
    assert_eq!(row(g, "Board width")[1], "30.000");
    assert_eq!(row(g, "Board height")[1], "25.000");
    // one corner rounded with 2 mm, one round cut-out of radius 1.5 mm
    let area = 30.0 * 25.0 - (4.0 - PI) - PI * 1.5 * 1.5;
    let area = format!("{area:.2}");
    assert_eq!(row(g, "Board area without cut-outs")[1], area);
    assert_eq!(row(g, "Board cut-outs")[1], "1");
    assert_eq!(row(g, "Components on bottom")[1], "1");
    let holes = [
        ["0.400", "Round", "", "Yes", "Through", "1", "0", "1"],
        ["0.800", "Slot", "2.400", "Yes", "Through", "1", "1", "0"],
        ["1.000", "Round", "", "Yes", "Through", "2", "2", "0"],
        ["1.200", "Slot", "3.000", "No", "Through", "1", "1", "0"],
    ];
    assert_eq!(texts(table(info, "Holes")), holes);
    let zone = &texts(table(info, "Polygons"))[0];
    assert_eq!((zone[2], zone[4], zone[6]), ("GND", "Not poured", "75.00"));

    // GND has three pads and no copper between them: two connections, the two shortest of the three distances
    let open = texts(table(info, "Unrouted"));
    let of = |net: &str| -> Vec<&Vec<&str>> { open.iter().filter(|r| r[0] == net).collect() };
    assert_eq!((open.len(), of("GND").len()), (4, 2));
    // in the file the tracks of VIN and /VOUT end at the other pad of the resistor, 1.65 mm from their own
    assert_eq!((of("VIN")[0][3], of("/VOUT")[0][3]), ("1.650", "1.650"));
    let b = board(&h, DOC);
    let gnd = b.net_by_name("GND").unwrap().id;
    let at = b.pads().iter().filter(|p| p.net == Some(gnd));
    let at: Vec<Point> = at.map(|p| p.position).collect();
    let far = |i: usize, j: usize| {
        let d = at[i] - at[j];
        (d.x as f64).hypot(d.y as f64) / mm(1.0) as f64
    };
    let all = [far(0, 1), far(1, 2), far(2, 0)];
    let shortest = all.iter().sum::<f64>() - all.iter().copied().fold(0.0, f64::max);
    let got: f64 = of("GND").iter().map(|r| r[3].parse::<f64>().unwrap()).sum();
    assert!((got - shortest).abs() < 0.0011, "{got} {shortest}");

    let nets = table(&h.state().net_lengths.as_ref().unwrap().tables, "Nets");
    assert_eq!(row(nets, "VIN")[3], format!("{:.3}", 7.46 + 1.715));
    // two straight pieces, a quarter circle of radius 2 mm, a 45° piece and a straight one
    let vout = 1.175 + PI + 6.0 + 2.825 * 2f64.sqrt() + 1.175;
    assert_eq!(row(nets, "/VOUT")[3], format!("{vout:.3}"));
    assert_eq!(row(nets, "GND")[6..], ["2", "", "", "Not routed"]);
    let _ = std::fs::remove_dir_all(dir);
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

#[test]
fn the_menu_opens_the_window_and_a_click_on_a_row_selects_the_net() {
    let (dir, mut h) = sample("window");
    click(&mut h, "Reports");
    click(&mut h, "Net Lengths…");
    let nets = table(&h.state().net_lengths.as_ref().unwrap().tables, "Nets");
    let label = row(nets, "GND").join(" | ");
    click(&mut h, &label);
    let b = board(&h, PCB);
    let gnd = b.net_by_name("GND").unwrap().id;
    let selected = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    let pads = b.pads().iter().filter(|p| p.net == Some(gnd));
    assert!(pads.clone().count() > 0);
    assert!(pads.map(|p| p.id.into()).all(|id| selected.contains(&id)));
    assert!(selected.iter().all(|id| {
        let pad = b.pad(tr_model::PadId(id.0)).and_then(|p| p.net);
        let track = b.track(tr_model::TrackId(id.0)).and_then(|t| t.net);
        let via = b.via(tr_model::ViaId(id.0)).and_then(|v| v.net);
        pad.or(track).or(via) == Some(gnd)
    }));
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(PCB), "the report only reads");

    // the second click on a head turns the order around
    click(&mut h, "Sort by Net");
    click(&mut h, "Sort by Net");
    assert_eq!(
        h.state().net_lengths.as_ref().unwrap().sort,
        Some((0, true))
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tables_follow_an_edit_and_its_undo_and_the_length_unit() {
    let (dir, mut h) = sample("follow");
    h.state_mut()
        .open_board_report(PCB, Report::BoardInformation);
    h.run();
    let tracks = |h: &Harness<'static, TracetiumApp>| {
        let t = &h.state().board_info.as_ref().unwrap().tables;
        row(table(t, "Objects"), "Tracks")[1]
            .parse::<usize>()
            .unwrap()
    };
    let before = tracks(&h);
    let ed = |h: &mut Harness<'static, TracetiumApp>, undo: bool| {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        if undo {
            assert!(ed.undo());
        } else {
            let (a, b) = (Point::mm(1.0, 1.0), Point::mm(2.0, 1.0));
            ed.add_tracks(&[(Layer::Copper(0), a, b, mm(0.2), None)], "test");
        }
        h.run();
    };
    ed(&mut h, false);
    assert_eq!(tracks(&h), before + 1);
    ed(&mut h, true);
    assert_eq!(tracks(&h), before);

    let width = |h: &Harness<'static, TracetiumApp>| {
        let t = &h.state().board_info.as_ref().unwrap().tables;
        let r = row(table(t, "General"), "Board width");
        (r[1].parse::<f64>().unwrap(), r[2].to_string())
    };
    tr_ui::set_board_units_mil(&h.ctx.clone(), false);
    h.run();
    let (metric, unit) = width(&h);
    assert_eq!(unit, "mm");
    tr_ui::set_board_units_mil(&h.ctx.clone(), true);
    h.run();
    let (mil, unit) = width(&h);
    assert_eq!(unit, "mil");
    assert!((mil * 0.0254 - metric).abs() < 0.001, "{mil} {metric}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_distances_follow_a_drag_while_the_button_is_down() {
    let (dir, mut h) = sample("drag");
    h.state_mut()
        .open_board_report(PCB, Report::BoardInformation);
    h.run();
    let distance = |h: &Harness<'static, TracetiumApp>| {
        let t = &h.state().board_info.as_ref().unwrap().tables;
        row(table(t, "Unrouted"), "DP_P")[3].to_string()
    };
    let b = board(&h, PCB);
    let net = b.net_by_name("DP_P").unwrap().id;
    let mut ends: Vec<Point> = b
        .pads()
        .iter()
        .filter(|p| p.net == Some(net))
        .map(|p| p.position)
        .collect();
    ends.sort_by_key(|p| p.x);
    let before = distance(&h);
    let pos = h.state().project.as_ref().unwrap().views[PCB].to_screen(ends[1]);
    let press = |h: &mut Harness<'static, TracetiumApp>, pos, pressed| {
        let button = egui::PointerButton::Primary;
        let modifiers = egui::Modifiers::NONE;
        h.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        });
    };
    h.hover_at(pos);
    h.run();
    press(&mut h, pos, true);
    h.run_steps(2);
    let mut to = pos;
    for _ in 0..8 {
        to += egui::vec2(6.0, 9.0);
        h.hover_at(to);
        h.run_steps(2);
    }
    let p = h.state().project.as_ref().unwrap();
    let ed = &p.boards[PCB].as_ref().unwrap().ed;
    let (_, delta) = ed.drag_state().expect("the button is still down");
    let now = ends[1] + delta - ends[0];
    let now = (now.x as f64).hypot(now.y as f64) / mm(1.0) as f64;
    assert_ne!(distance(&h), before);
    assert_eq!(distance(&h), format!("{now:.3}"));
    press(&mut h, to, false);
    h.run();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn export_writes_one_csv_for_every_table() {
    let (dir, mut h) = sample("export");
    h.state_mut()
        .open_board_report(PCB, Report::BoardInformation);
    h.run();
    click(&mut h, "Export CSV");
    let out = dir.join("Project Outputs for Demo");
    let w = h.state().board_info.clone().unwrap();
    assert_eq!(w.tables.len(), 6);
    for t in &w.tables {
        let file = out.join(format!("Board Information - Demo - {}.csv", t.name));
        let text = std::fs::read_to_string(&file).unwrap();
        // a spreadsheet reads the accents of a file with the UTF-8 mark
        let text = text.strip_prefix('\u{feff}').expect("the UTF-8 mark");
        assert_eq!(text.lines().count(), t.rows.len() + 1, "{}", t.name);
        assert!(text.starts_with(&t.heads[0]));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A part of an .xlsx, a zip of XML files.
fn part(xlsx: &Path, name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::fs::File::open(xlsx).unwrap()).unwrap();
    let mut text = String::new();
    let mut f = z.by_name(name).unwrap();
    std::io::Read::read_to_string(&mut f, &mut text).unwrap();
    text
}

#[test]
fn export_writes_one_workbook_with_numbers_as_numbers() {
    let (dir, mut h) = sample("export_excel");
    let out = dir.join("Project Outputs for Demo");
    for report in [Report::BoardInformation, Report::NetLengths] {
        h.state_mut().open_board_report(PCB, report);
        h.run();
        let w = match report {
            Report::BoardInformation => h.state_mut().board_info.take(),
            Report::NetLengths => h.state_mut().net_lengths.take(),
        };
        let w = w.unwrap();
        let files = h.state_mut().export_board_report(&w, Format::Excel);
        assert_eq!(files, [out.join(format!("{} - Demo.xlsx", report.title()))]);
        let book = part(&files[0], "xl/workbook.xml");
        assert_eq!(book.matches("<sheet ").count(), w.tables.len());
        for (i, t) in w.tables.iter().enumerate() {
            assert!(book.contains(&format!("<sheet name=\"{}\"", t.name)));
            let sheet = part(&files[0], &format!("xl/worksheets/sheet{}.xml", i + 1));
            assert_eq!(sheet.matches("<row ").count(), t.rows.len() + 1);
            // a text cell has t="s"; a number has no type
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            let numbers = cells.filter(|c| c.number.is_some()).count();
            let texts = sheet.matches("t=\"s\"").count();
            let values = sheet.matches("<v>").count();
            assert_eq!(values - texts, numbers, "{}", t.name);
        }
    }
    // the button; SIG is one straight track of 9.398 mm
    h.state_mut().open_board_report(PCB, Report::NetLengths);
    h.run();
    let file = out.join("Net Lengths - Demo.xlsx");
    std::fs::remove_file(&file).unwrap();
    click(&mut h, "Export Excel");
    let nets = part(&file, "xl/worksheets/sheet1.xml");
    assert!(nets.contains("<v>9.398</v>"), "{nets}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn without_a_board_both_commands_are_listed_and_say_why_they_are_off() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    click(&mut h, "Reports");
    for item in ["Board Information…", "Net Lengths…"] {
        let node = h.get_by_label(item);
        assert!(node.accesskit_node().is_disabled(), "{item}");
    }
    h.get_by_label("Net Lengths…").hover();
    h.run_steps(300);
    h.get_by_label(tr_ui::board_report::NO_BOARD);
}
