//! QUEUE Q-215 ph3 step (b) (spec docs/features Q-215 §7c.5): connectors and Direct connections of the multi-board
//! assembly document – Assembly › Import Connectors… (the components a board marks System = Connector, else the
//! designators J / P / X / CN to tick), Connect Direct on two selected connectors, the pin map table (Pin B is a
//! pick list), save / reopen, and Reload Boards after the board FILE changed: a connector renamed under the same
//! source key is followed with a Messages line, a deleted one stays and is shown as not on the board any more.
//! Synthetic board files only; they are read, never written.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::assembly_doc::ConnectorStatus;
use tr_ui::TracetiumApp;

pub(super) fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key, m: egui::Modifiers) {
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: m,
        });
    }
    h.run();
}

pub(super) fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-asmcon-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// One footprint of a synthetic board: designator, the path of its symbol (the file's own identity of the
/// component), whether it carries the parameter System = Connector, and its pads (pin, net).
pub(super) struct Fp<'a> {
    pub(super) designator: &'a str,
    pub(super) key: Option<&'a str>,
    pub(super) system: bool,
    pub(super) pins: &'a [(&'a str, &'a str)],
}

/// The text of a synthetic `.kicad_pcb` with the footprints `fps`.
fn board_text(fps: &[Fp]) -> String {
    let mut nets: Vec<&str> = Vec::new();
    for f in fps {
        for (_, n) in f.pins {
            if !nets.contains(n) {
                nets.push(n);
            }
        }
    }
    let mut stamp = 0u32;
    let mut tstamp = || {
        stamp += 1;
        format!("(tstamp 21600000-0000-4000-8000-{stamp:012})")
    };
    let mut t = String::from(
        "(kicad_pcb (version 20221018) (generator pcbnew)\n\n  (general\n    (thickness 1.6)\n  )\n\n  (paper \"A4\")\n\n  (layers\n    (0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n    (37 \"F.SilkS\" user \"F.Silkscreen\")\n    (39 \"F.Mask\" user)\n    (44 \"Edge.Cuts\" user)\n    (49 \"F.Fab\" user)\n  )\n\n  (setup\n    (pad_to_mask_clearance 0)\n  )\n\n  (net 0 \"\")\n",
    );
    for (i, n) in nets.iter().enumerate() {
        t.push_str(&format!("  (net {} \"{n}\")\n", i + 1));
    }
    for (i, f) in fps.iter().enumerate() {
        t.push_str(&format!(
            "\n  (footprint \"syn:Header\" (layer \"F.Cu\")\n    {}\n    (at {} 60)\n",
            tstamp(),
            105 + 8 * i
        ));
        if f.system {
            t.push_str("    (property \"System\" \"Connector\")\n");
        }
        if let Some(k) = f.key {
            t.push_str(&format!("    (path \"{k}\")\n"));
        }
        t.push_str("    (attr through_hole)\n");
        t.push_str(&format!(
            "    (fp_text reference \"{}\" (at 0 -2.33) (layer \"F.SilkS\")\n        (effects (font (size 1 1) (thickness 0.15)))\n      {}\n    )\n",
            f.designator,
            tstamp()
        ));
        t.push_str(&format!(
            "    (fp_text value \"V\" (at 0 4.87) (layer \"F.Fab\")\n        (effects (font (size 1 1) (thickness 0.15)))\n      {}\n    )\n",
            tstamp()
        ));
        for (j, (pin, net)) in f.pins.iter().enumerate() {
            let n = nets.iter().position(|x| x == net).unwrap() + 1;
            t.push_str(&format!(
                "    (pad \"{pin}\" thru_hole oval (at 0 {}) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")\n      (net {n} \"{net}\") {})\n",
                2.54 * j as f64,
                tstamp()
            ));
        }
        t.push_str("  )\n");
    }
    t.push_str(&format!(
        "\n  (gr_rect (start 100 50) (end 180 80)\n    (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\") {})\n)\n",
        tstamp()
    ));
    t
}

/// A synthetic board project `<dir>/<name>.kicad_pro` + `<name>.kicad_pcb`. Returns the project file.
pub(super) fn board_project(dir: &Path, name: &str, fps: &[Fp]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let pro = dir.join(format!("{name}.kicad_pro"));
    std::fs::write(
        &pro,
        format!("{{\n  \"meta\": {{\n    \"filename\": \"{name}.kicad_pro\",\n    \"version\": 1\n  }}\n}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join(format!("{name}.kicad_pcb")), board_text(fps)).unwrap();
    pro
}

const MAIN_PINS: &[(&str, &str)] = &[("1", "VIN"), ("2", "GND"), ("3", "SIG")];
const PSU_PINS: &[(&str, &str)] = &[("1", "5V"), ("2", "0V"), ("3", "SIG_IN")];

/// Board "Main": J1 and J2 are marked as connectors, U1 is not.
fn main_board(dir: &Path) -> PathBuf {
    board_project(
        dir,
        "Main",
        &[
            Fp {
                designator: "J1",
                key: Some("/a1"),
                system: true,
                pins: MAIN_PINS,
            },
            Fp {
                designator: "J2",
                key: Some("/a2"),
                system: true,
                pins: &[("1", "GND")],
            },
            Fp {
                designator: "U1",
                key: Some("/a3"),
                system: false,
                pins: &[("1", "VIN"), ("2", "GND")],
            },
        ],
    )
}

/// Board "Psu" marks no connector: the designator rule offers J3, J4 and P2 – not JP1, not PS1.
fn psu_footprints<'a>(j3: &'a str, with_j3: bool) -> Vec<Fp<'a>> {
    let mut v = Vec::new();
    if with_j3 {
        v.push(Fp {
            designator: j3,
            key: Some("/b3"),
            system: false,
            pins: PSU_PINS,
        });
    }
    v.push(Fp {
        designator: "J4",
        key: Some("/b4"),
        system: false,
        pins: &[("1", "0V")],
    });
    v.push(Fp {
        designator: "P2",
        key: None,
        system: false,
        pins: &[("A1", "5V")],
    });
    v.push(Fp {
        designator: "JP1",
        key: Some("/b6"),
        system: false,
        pins: &[("1", "5V"), ("2", "0V")],
    });
    v.push(Fp {
        designator: "PS1",
        key: Some("/b7"),
        system: false,
        pins: &[("1", "5V")],
    });
    v
}

/// The candidates of one board entry in the Import Connectors window: (designator, ticked, already a connector).
type Offered = Vec<(String, bool, bool)>;

/// The connector rows of the assembly `key`, in table order: (name, pin count, status text).
fn connectors(app: &TracetiumApp, key: &str) -> Vec<(String, usize, String)> {
    let d = &app.assembly_docs[key];
    d.connector_rows()
        .into_iter()
        .map(|id| {
            (
                d.ed.end_name(id),
                d.assembly().connector(id).unwrap().pins().len(),
                d.connector_status(id).text(),
            )
        })
        .collect()
}

/// The connection rows of the assembly `key`, in table order: (name, pairs).
fn connections(app: &TracetiumApp, key: &str) -> Vec<(String, Vec<(String, String)>)> {
    let d = &app.assembly_docs[key];
    d.connection_rows()
        .into_iter()
        .map(|id| {
            let n = d.assembly().connection(id).unwrap();
            (d.ed.connection_name(n), n.pin_map().to_vec())
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// Assembly › <entry> through the menu bar.
fn assembly_menu(h: &mut Harness<'static, TracetiumApp>, entry: &str) {
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    h.get_by_label(entry).click();
    h.run_steps(10);
}

pub(super) fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).is_disabled()
}

#[test]
fn connectors_imported_connected_and_the_pin_map_edited() {
    let dir = temp("flow");
    let main = main_board(&dir.join("boards"));
    let psu = board_project(&dir.join("boards"), "Psu", &psu_footprints("J3", true));
    let board_bytes = |p: &Path| std::fs::read(p.with_extension("kicad_pcb")).unwrap();
    let (main_before, psu_before) = (board_bytes(&main), board_bytes(&psu));
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let file = dir.join("Sys").join("Sys.TrMbd");
    assert_eq!(app.assembly_add_board(&k, &main, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &psu, None).unwrap(), "MB2");
    let mut h = harness(app);
    assert!(h.query_by_label_contains("No connectors yet").is_some());

    // the menu: nothing to connect / disconnect / remove yet
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    for label in ["Connect Direct", "Disconnect  Del", "Remove Connector  Del"] {
        assert!(disabled(&h, label), "{label}");
    }
    assert!(!disabled(&h, "Import Connectors…"));
    h.get_by_label("Import Connectors…").click();
    h.run_steps(10);

    // Import Connectors: MB1 marks its connectors (ticked), MB2 marks none – the likely ones ticked
    {
        let d = h.state().assembly_import.as_ref().expect("the window");
        let seen: Vec<(String, Offered)> = d
            .groups
            .iter()
            .map(|g| {
                (
                    g.designator.clone(),
                    g.rows
                        .iter()
                        .map(|r| (r.component.designator.clone(), r.ticked, r.known))
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                (
                    "MB1".to_string(),
                    vec![
                        ("J1".to_string(), true, false),
                        ("J2".to_string(), true, false)
                    ]
                ),
                (
                    "MB2".to_string(),
                    vec![
                        ("J3".to_string(), true, false),
                        ("J4".to_string(), true, false),
                        ("P2".to_string(), true, false)
                    ]
                ),
            ]
        );
    }
    assert!(h
        .query_by_label("MB1 – components marked System = Connector")
        .is_some());
    assert!(h
        .query_by_label_contains("MB2 – no component is marked as a connector")
        .is_some());
    assert!(h.query_by_label("MB1:J2 – 1 pin").is_some());
    assert!(h.query_by_label("5 of 5 ticked").is_some());
    let because = "header (footprint name)";
    assert_eq!(h.query_all_by_label(because).count(), 3, "each says why");
    h.get_by_label("Untick all of MB2").click();
    h.run_steps(5);
    assert!(h.query_by_label("2 of 5 ticked").is_some());
    h.get_by_label("MB2:J3 – 3 pins").click();
    h.run_steps(5);
    h.get_by_label("Import").click();
    h.run_steps(10);
    assert!(h.state().assembly_import.is_none(), "the window closed");
    assert_eq!(
        connectors(h.state(), &k),
        vec![
            ("MB1:J1".to_string(), 3, "ok".to_string()),
            ("MB1:J2".to_string(), 1, "ok".to_string()),
            ("MB2:J3".to_string(), 3, "ok".to_string()),
        ]
    );
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Import Connectors MB2 (1)"),
        "one transaction per board"
    );
    // offered again: the imported ones are greyed and never imported twice
    h.state_mut().open_import_connectors(&k);
    {
        let d = h.state().assembly_import.as_ref().unwrap();
        assert!(d.groups[0].rows.iter().all(|r| r.known && !r.ticked));
        assert!(d.groups[1].rows[0].known);
        assert!(d.picks().is_empty());
    }
    h.run_steps(5);
    assert!(h
        .query_by_label("MB1:J1 – 3 pins (already a connector)")
        .is_some());
    assert!(disabled(&h, "Import"));
    h.get_by_label("Cancel").click();
    h.run_steps(5);
    assert!(h.state().assembly_import.is_none());

    // a click selects one connector, Ctrl+click adds the second; Connect Direct joins them pin to pin
    h.get_by_label("MB1:J1").click();
    h.run_steps(5);
    assert_eq!(h.state().assembly_docs[&k].sel_connectors.len(), 1);
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    assert!(
        disabled(&h, "Connect Direct"),
        "one connector is not a pair"
    );
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    h.get_by_label("MB2:J3")
        .click_modifiers(egui::Modifiers::CTRL);
    h.run_steps(5);
    assert_eq!(h.state().assembly_docs[&k].sel_connectors.len(), 2);
    assembly_menu(&mut h, "Connect Direct");
    assert_eq!(
        connections(h.state(), &k),
        vec![(
            "MB1:J1 – MB2:J3".to_string(),
            pairs(&[("1", "1"), ("2", "2"), ("3", "3")])
        )]
    );
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Connect MB1:J1 – MB2:J3")
    );
    let cnx = h.state().assembly_docs[&k]
        .connection_by_name("MB1:J1 – MB2:J3")
        .unwrap();
    assert_eq!(
        h.state().assembly_docs[&k].sel_connection,
        Some(cnx),
        "the new connection is the selected row"
    );

    // its pin map: the pins of A with the nets of both boards
    assert!(h.query_by_label("Pin map of MB1:J1 – MB2:J3").is_some());
    let rows = h.state().assembly_docs[&k].pin_rows(cnx);
    let seen: Vec<(&str, &str, Option<&str>, &str)> = rows
        .iter()
        .map(|r| {
            (
                r.a.as_str(),
                r.net_a.as_str(),
                r.b.as_deref(),
                r.net_b.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("1", "VIN", Some("1"), "5V"),
            ("2", "GND", Some("2"), "0V"),
            ("3", "SIG", Some("3"), "SIG_IN"),
        ]
    );
    assert!(h.query_by_label("SIG_IN").is_some());

    // the Pin B cell of pin 1 is a pick list of B's pins: 1 → 3 is one transaction
    h.get_by_label("Pin B of 1").click();
    h.run_steps(10);
    h.get_by_label("pin 3 for 1").click();
    h.run_steps(10);
    let want = pairs(&[("1", "3"), ("2", "2"), ("3", "3")]);
    assert_eq!(connections(h.state(), &k)[0].1, want);
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Change Pin Map MB1:J1 – MB2:J3")
    );
    // "–" takes the pair of pin 2 out; the row stays with an empty Pin B
    h.get_by_label("Pin B of 2").click();
    h.run_steps(10);
    h.get_by_label("no pin for 2").click();
    h.run_steps(10);
    let want = pairs(&[("1", "3"), ("3", "3")]);
    assert_eq!(connections(h.state(), &k)[0].1, want);
    let rows = h.state().assembly_docs[&k].pin_rows(cnx);
    assert_eq!(rows.len(), 3);
    assert_eq!((rows[1].a.as_str(), rows[1].b.as_deref()), ("2", None));
    // the same pair again is no transaction
    let depth = h.state().assembly_docs[&k].ed.undo_depth();
    {
        let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
        d.set_pair(cnx, "1", Some("3"), Some("3")).unwrap();
        assert_eq!(d.ed.undo_depth(), depth);
    }

    // saved, closed, opened again: the same connectors, pairs and IDs
    key(&mut h, egui::Key::S, egui::Modifiers::CTRL);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    let text = std::fs::read_to_string(&file).unwrap();
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(h.state().assembly_docs.is_empty());
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run();
    assert_eq!(connections(h.state(), &k)[0].1, want);
    assert_eq!(
        h.state().assembly_docs[&k].connection_by_name("MB1:J1 – MB2:J3"),
        Some(cnx)
    );
    assert_eq!(connectors(h.state(), &k).len(), 3);
    assert!(connectors(h.state(), &k).iter().all(|c| c.2 == "ok"));
    assert!(!h.state().assembly_docs[&k].is_dirty());

    // Delete on the selected connection disconnects; Undo brings the same connection back
    h.get_by_label("MB1:J1 – MB2:J3").click();
    h.run_steps(5);
    key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
    assert!(connections(h.state(), &k).is_empty());
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Disconnect MB1:J1 – MB2:J3")
    );
    assert_eq!(connectors(h.state(), &k).len(), 3, "the connectors stay");
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(connections(h.state(), &k)[0].1, want);

    // Remove Connector takes the connection with it; Undo restores both
    h.get_by_label("MB1:J1").click();
    h.run_steps(5);
    assembly_menu(&mut h, "Remove Connector  Del");
    assert_eq!(connectors(h.state(), &k).len(), 2);
    assert!(connections(h.state(), &k).is_empty());
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Remove Connector MB1:J1")
    );
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(connections(h.state(), &k)[0].1, want);

    // Remove Board of a board with connectors asks once: Cancel keeps it, Remove takes everything, Undo restores
    h.get_by_label("MB2").click();
    h.run_steps(5);
    key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
    assert!(h
        .query_by_label_contains("MB2 has 1 connector and 1 connection.")
        .is_some());
    assert!(h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .is_some());
    h.get_by_label("Cancel").click();
    h.run_steps(5);
    assert!(h.state().assembly_docs[&k].confirm_remove.is_none());
    assert!(h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .is_some());
    key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
    h.get_by_label("Remove").click();
    h.run_steps(5);
    assert!(h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .is_none());
    assert_eq!(connectors(h.state(), &k).len(), 2);
    assert!(connections(h.state(), &k).is_empty());
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(connectors(h.state(), &k).len(), 3);
    assert_eq!(connections(h.state(), &k)[0].1, want);
    assert!(!h.state().assembly_docs[&k].is_dirty(), "back at the file");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    // the boards were only read
    assert_eq!(board_bytes(&main), main_before);
    assert_eq!(board_bytes(&psu), psu_before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reload_follows_a_renamed_connector_and_keeps_a_deleted_one() {
    let dir = temp("reload");
    let main = main_board(&dir.join("boards"));
    let psu = board_project(&dir.join("boards"), "Psu", &psu_footprints("J3", true));
    let psu_board = psu.with_extension("kicad_pcb");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let file = dir.join("Sys").join("Sys.TrMbd");
    app.assembly_add_board(&k, &main, None).unwrap();
    app.assembly_add_board(&k, &psu, None).unwrap();
    app.open_import_connectors(&k);
    {
        let d = app.assembly_import.as_mut().unwrap();
        assert!(d.tick("MB2", "J3", true));
        assert!(d.tick("MB2", "J4", false));
        assert!(d.tick("MB2", "P2", true));
        assert!(!d.tick("MB2", "JP1", true), "not a connector designator");
        assert!(!d.tick("MB2", "PS1", true));
    }
    assert_eq!(app.assembly_import_ticked().unwrap(), 4);
    {
        let d = app.assembly_docs.get_mut(&k).unwrap();
        let a = d.connector_by_name("MB1:J1").unwrap();
        let b = d.connector_by_name("MB2:J3").unwrap();
        d.select_connector(a, false);
        d.select_connector(b, true);
    }
    assert!(app.assembly_command(&k, tr_ui::AssemblyCommandKind::ConnectDirect));
    assert!(app.save_assembly(&k));
    let j3 = app.assembly_docs[&k].connector_by_name("MB2:J3").unwrap();
    let cnx = app.assembly_docs[&k]
        .connection_by_name("MB1:J1 – MB2:J3")
        .unwrap();
    let depth = app.assembly_docs[&k].ed.undo_depth();

    // the board file changes: J3 becomes J5 (the same symbol path). Nothing happens before Reload Boards.
    std::fs::write(&psu_board, board_text(&psu_footprints("J5", true))).unwrap();
    assert!(app.assembly_docs[&k].connector_by_name("MB2:J3").is_some());
    app.assembly_reload(&k);
    assert!(
        app.messages.iter().any(|m| m == "J3 is now J5 on MB2"),
        "{:?}",
        app.messages
    );
    {
        let d = &app.assembly_docs[&k];
        assert_eq!(
            d.connector_by_name("MB2:J5"),
            Some(j3),
            "the same reference follows"
        );
        assert!(d.connector_by_name("MB2:J3").is_none());
        assert_eq!(d.connector_status(j3), ConnectorStatus::Ok);
        assert_eq!(d.connection_by_name("MB1:J1 – MB2:J5"), Some(cnx));
        assert_eq!(
            d.assembly().connection(cnx).unwrap().pin_map(),
            pairs(&[("1", "1"), ("2", "2"), ("3", "3")]).as_slice(),
            "a reload never rewrites a pin map"
        );
        assert_eq!(d.undo_label(), Some("Update Connectors MB2"));
        assert_eq!(d.ed.undo_depth(), depth + 1);
        assert!(d.is_dirty());
    }
    // nothing changed on the board since: another reload is no transaction and says nothing new
    let said = app.messages.len();
    app.assembly_reload(&k);
    assert_eq!(app.assembly_docs[&k].ed.undo_depth(), depth + 1);
    assert_eq!(app.messages.len(), said + 1, "only the Reload Boards line");
    assert!(app.save_assembly(&k));
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("\"J5\"") && !saved.contains("\"J3\""));

    // the connector is deleted from the board: the reference and its connection stay, shown as not on the board
    std::fs::write(&psu_board, board_text(&psu_footprints("J5", false))).unwrap();
    app.assembly_reload(&k);
    assert!(
        app.messages
            .iter()
            .any(|m| m == "J5 on MB2 is not on the board any more"),
        "{:?}",
        app.messages
    );
    {
        let d = &app.assembly_docs[&k];
        assert_eq!(d.connector_by_name("MB2:J5"), Some(j3), "kept");
        assert_eq!(d.connector_status(j3), ConnectorStatus::Unresolved);
        assert_eq!(d.connector_status(j3).text(), "not on the board any more");
        assert_eq!(d.connection_by_name("MB1:J1 – MB2:J5"), Some(cnx));
        assert_eq!(d.ed.undo_depth(), depth + 1, "no transaction");
        assert!(!d.is_dirty(), "the file is still what is shown");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    // drawn red in the tab, with the other connectors still ok
    let mut h = harness(app);
    assert!(h.query_by_label("not on the board any more").is_some());
    assert_eq!(
        connectors(h.state(), &k)
            .iter()
            .filter(|c| c.2 == "ok")
            .count(),
        3
    );

    // opened again while the board differs: the Status says what changed, nothing is modified until Reload Boards
    std::fs::write(&psu_board, board_text(&psu_footprints("J8", true))).unwrap();
    h.state_mut().close_assembly(&k);
    h.run_steps(5);
    assert!(h.state().assembly_docs.is_empty());
    h.state_mut().open_assembly(&file).unwrap();
    h.run_steps(5);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.connector_by_name("MB2:J5"), Some(j3));
        assert_eq!(
            d.connector_status(j3),
            ConnectorStatus::Changed("J5 is now J8 on MB2".into())
        );
        assert!(!d.is_dirty());
    }
    assert!(h
        .query_by_label("changed on the board (J5 is now J8 on MB2) – Reload Boards updates it")
        .is_some());
    assembly_menu(&mut h, "Reload Boards");
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.connector_by_name("MB2:J8"), Some(j3));
        assert_eq!(d.connector_status(j3), ConnectorStatus::Ok);
        assert!(d.is_dirty());
    }
    // Undo of the update puts the stored designator back (the Status then names the difference again)
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.connector_by_name("MB2:J5"), Some(j3));
        assert!(matches!(
            d.connector_status(j3),
            ConnectorStatus::Changed(_)
        ));
        assert!(!d.is_dirty());
    }
    assert_eq!(
        std::fs::read(&psu_board).unwrap(),
        board_text(&psu_footprints("J8", true)).into_bytes(),
        "the board file was only read"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_that_cannot_be_read_offers_nothing_and_changes_nothing() {
    let dir = temp("unread");
    let main = main_board(&dir.join("boards"));
    let main_board_file = main.with_extension("kicad_pcb");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.assembly_add_board(&k, &main, None).unwrap();
    app.open_import_connectors(&k);
    assert_eq!(app.assembly_import_ticked().unwrap(), 2);
    let depth = app.assembly_docs[&k].ed.undo_depth();

    // the board document disappears (the project still lists it): the references stay as they are
    let bytes = std::fs::read(&main_board_file).unwrap();
    std::fs::rename(&main_board_file, dir.join("away.kicad_pcb")).unwrap();
    app.assembly_reload(&k);
    {
        let d = &app.assembly_docs[&k];
        assert_eq!(d.ed.undo_depth(), depth);
        assert_eq!(connectors(&app, &k).len(), 2);
        assert!(connectors(&app, &k).iter().all(|c| c.2 == "board not read"));
        let mb1 = d.board_by_designator("MB1").unwrap();
        assert!(d.board_read(mb1).is_err());
    }
    assert!(
        !app.messages.iter().any(|m| m.contains("not on the board")),
        "an unread board says nothing about its connectors: {:?}",
        app.messages
    );
    app.open_import_connectors(&k);
    {
        let d = app.assembly_import.as_ref().unwrap();
        assert!(d.groups[0].error.is_some() && d.groups[0].rows.is_empty());
        assert!(d.picks().is_empty());
    }
    app.assembly_import = None;

    // back again: Reload Boards finds them as stored
    std::fs::write(&main_board_file, bytes).unwrap();
    app.assembly_reload(&k);
    assert!(connectors(&app, &k).iter().all(|c| c.2 == "ok"));
    assert_eq!(app.assembly_docs[&k].ed.undo_depth(), depth);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fixture files of the install step `mbconnect` (tools/install_steps.json), written below `dir` with LF line
/// ends as install_test.sh writes them. Returns the two board project files (main, psu).
fn mbconnect_fixtures(dir: &Path) -> (PathBuf, PathBuf) {
    let steps: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/install_steps.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let step = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["script"] == "mbconnect")
        .expect("install step `mbconnect`");
    let fixtures = step["fixtures"].as_array().unwrap();
    assert_eq!(fixtures.len(), 4);
    for f in fixtures {
        let rel = f["path"].as_str().unwrap();
        let name = rel
            .strip_prefix("sample_mbconnect/")
            .expect("a file of the step's sample folder");
        let text: String = f["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| format!("{}\n", l.as_str().unwrap()))
            .collect();
        assert!(text.is_ascii(), "{rel}: install_test.ps1 writes ASCII");
        std::fs::write(dir.join(name), text).unwrap();
    }
    (dir.join("main.kicad_pro"), dir.join("psu.kicad_pro"))
}

/// What install_test.sh / .ps1 read from the `Sys.TrMbd` the ui-script `mbconnect` saves – IDs resolved to names,
/// so the random ID order of the lists does not matter: boards (designator, project, board), connector references
/// (board designator, designator, source key, pins) and connections (kind, end a, end b, pin map). The source key
/// is the footprint path as the reader stores it: `\a1` for `(path "/a1")`.
fn mbconnect_facts(text: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("?").to_string();
    let list = |key: &str| v[key].as_array().cloned().unwrap_or_default();
    let board_of = |id: &serde_json::Value| {
        list("boards")
            .iter()
            .find(|b| &b["id"] == id)
            .map(|b| s(&b["designator"]))
            .unwrap_or_else(|| "?".into())
    };
    let end_of = |id: &serde_json::Value| {
        list("connectors")
            .iter()
            .find(|c| &c["id"] == id)
            .map(|c| format!("{}:{}", board_of(&c["board"]), s(&c["designator"])))
            .unwrap_or_else(|| "?".into())
    };
    let mut boards: Vec<String> = list("boards")
        .iter()
        .map(|b| {
            format!(
                "{} {} {}",
                s(&b["designator"]),
                s(&b["project"]),
                s(&b["board"])
            )
        })
        .collect();
    boards.sort();
    let mut connectors: Vec<String> = list("connectors")
        .iter()
        .map(|c| format!("{} {} {}", end_of(&c["id"]), s(&c["source_key"]), c["pins"]))
        .collect();
    connectors.sort();
    let connections: Vec<String> = list("connections")
        .iter()
        .map(|n| {
            format!(
                "{} {} {} {}",
                s(&n["kind"]),
                end_of(&n["a"]),
                end_of(&n["b"]),
                n["pin_map"]
            )
        })
        .collect();
    (boards, connectors, connections)
}

/// The value a screen reader (and the ui-script step WaitValue) reads from the widget `label`.
fn value_of(h: &Harness<'static, TracetiumApp>, label: &str) -> Option<String> {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).value()
}

/// QUEUE Q-215 ph3 step (c): the sequence of the installed ui-script `mbconnect` on the fixture files of its install
/// step, with the labels the script uses – so a changed label, fixture or file field fails here before a desktop
/// run. The facts asserted on the saved file are the ones install_test.sh / .ps1 check.
#[test]
fn the_mbconnect_script_sequence_on_its_install_fixtures() {
    let dir = temp("mbconnect");
    let (main, psu) = mbconnect_fixtures(&dir);
    let fixture_bytes = || -> Vec<Vec<u8>> {
        [
            "main.kicad_pro",
            "main.kicad_pcb",
            "psu.kicad_pro",
            "psu.kicad_pcb",
        ]
        .iter()
        .map(|n| std::fs::read(dir.join(n)).unwrap())
        .collect()
    };
    let before = fixture_bytes();
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let file = dir.join("Sys").join("Sys.TrMbd");
    assert_eq!(app.assembly_add_board(&k, &main, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &psu, None).unwrap(), "MB2");
    let mut h = harness(app);
    assert!(h.query_by_label("Boards (2)").is_some());
    assert!(h.query_by_label("Connectors (0)").is_some());

    assembly_menu(&mut h, "Import Connectors…");
    assert!(h
        .query_by_label("MB1 – components marked System = Connector")
        .is_some());
    assert!(h
        .query_by_label("MB2 – no component is marked as a connector; the likely ones are ticked")
        .is_some());
    assert!(h.query_by_label("MB1:J1 – 3 pins").is_some());
    assert!(h.query_by_label("MB2:J2 – 2 pins").is_some());
    assert!(
        h.query_by_label_contains("MB1:U1").is_none(),
        "U1 is no connector"
    );
    h.get_by_label("MB2:J2 – 2 pins").click();
    h.run_steps(5);
    h.get_by_label("Import").click();
    h.run_steps(10);
    assert!(h.query_by_label("Connectors (2)").is_some());
    assert!(h.query_by_label("Connections (0)").is_some());
    assert_eq!(h.query_all_by_label("ok").count(), 4);
    assert!(h.query_by_label("MB2:J2").is_none());

    h.get_by_label("MB1:J1").click();
    h.run_steps(5);
    h.get_by_label("MB2:J1")
        .click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(5);
    assembly_menu(&mut h, "Connect Direct");
    assert!(h.query_by_label("Connections (1)").is_some());
    assert!(h.query_by_label("MB1:J1 – MB2:J1").is_some());
    assert!(h.query_by_label("Pin map of MB1:J1 – MB2:J1").is_some());
    assert!(h.query_by_label("SIG").is_some());
    assert!(h.query_by_label("SIG_IN").is_some());
    let shown = |h: &Harness<'static, TracetiumApp>| -> Vec<Option<String>> {
        ["Pin B of 1", "Pin B of 2", "Pin B of 3"]
            .iter()
            .map(|l| value_of(h, l))
            .collect()
    };
    let vals =
        |v: [&str; 3]| -> Vec<Option<String>> { v.iter().map(|x| Some(x.to_string())).collect() };
    assert_eq!(shown(&h), vals(["1", "2", "3"]));
    for (a, b) in [("1", "2"), ("2", "1")] {
        h.get_by_label(&format!("Pin B of {a}")).click();
        h.run_steps(10);
        h.get_by_label(&format!("pin {b} for {a}")).click();
        h.run_steps(10);
    }
    assert_eq!(shown(&h), vals(["2", "1", "3"]));
    h.get_by_label("Edit").click();
    h.run_steps(10);
    h.get_by_label("Undo Change Pin Map MB1:J1 – MB2:J1  Ctrl+Z")
        .click();
    h.run_steps(10);
    assert_eq!(shown(&h), vals(["2", "2", "3"]));
    h.get_by_label("Edit").click();
    h.run_steps(10);
    h.get_by_label("Redo Change Pin Map MB1:J1 – MB2:J1  Ctrl+Y")
        .click();
    h.run_steps(10);
    assert_eq!(shown(&h), vals(["2", "1", "3"]));

    key(&mut h, egui::Key::S, egui::Modifiers::CTRL);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    let text = std::fs::read_to_string(&file).unwrap();
    let (boards, connectors, connections) = mbconnect_facts(&text);
    assert_eq!(
        boards,
        [
            "MB1 ../main.kicad_pro main.kicad_pcb",
            "MB2 ../psu.kicad_pro psu.kicad_pcb"
        ]
    );
    assert_eq!(
        connectors,
        [r#"MB1:J1 \a1 ["1","2","3"]"#, r#"MB2:J1 \b1 ["1","2","3"]"#]
    );
    assert_eq!(
        connections,
        [r#"direct MB1:J1 MB2:J1 [["1","2"],["2","1"],["3","3"]]"#]
    );

    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(h.state().assembly_docs.is_empty());
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run();
    assert!(h.query_by_label("Connectors (2)").is_some());
    assert!(h.query_by_label("Connections (1)").is_some());
    assert_eq!(h.query_all_by_label("ok").count(), 4);
    h.get_by_label("MB1:J1 – MB2:J1").click();
    h.run_steps(5);
    assert!(h.query_by_label("Pin map of MB1:J1 – MB2:J1").is_some());
    assert_eq!(shown(&h), vals(["2", "1", "3"]));
    assert!(!h.state().assembly_docs[&k].is_dirty());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        text,
        "opening writes nothing"
    );
    assert_eq!(fixture_bytes(), before, "the board projects are only read");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new user on boards that mark no connector: the likely ones are ticked, a board without any says what to do.
#[test]
fn unclear_parts_stay_unticked_and_a_board_without_connectors_says_what_to_do() {
    let dir = temp("likely");
    let fp = |designator, key| Fp {
        designator,
        key: Some(key),
        system: false,
        pins: MAIN_PINS,
    };
    let main = board_project(&dir, "Main", &[fp("J1", "/a1"), fp("X1", "/a2")]);
    // X1 gets a crystal footprint, the rest of the synthetic board stays
    let file = main.with_extension("kicad_pcb");
    let text = std::fs::read_to_string(&file).unwrap();
    let at = text.rfind("syn:Header").unwrap();
    let crystal = format!("{}syn:Crystal_SMD{}", &text[..at], &text[at + 10..]);
    std::fs::write(&file, crystal).unwrap();
    let bare = board_project(&dir, "Bare", &[fp("U1", "/b1")]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.assembly_add_board(&k, &main, None).unwrap();
    app.assembly_add_board(&k, &bare, None).unwrap();
    let mut h = harness(app);
    // the empty Connectors table has the button that fills it
    h.get_by_label("+ Import Connectors…").click();
    h.run_steps(10);
    let d = h.state().assembly_import.as_ref().expect("the window");
    let ticks: Vec<bool> = d.groups[0].rows.iter().map(|r| r.ticked).collect();
    assert_eq!(ticks, [true, false]);
    assert!(h
        .query_by_label("looks like a crystal (footprint name)")
        .is_some());
    assert!(h
        .query_by_label_contains("No component has the designator of a connector")
        .is_some());
    assert_eq!(connectors(h.state(), &k).len(), 0, "nothing before Import");
    // a cable that ends on a part which is no connector: Show all components, find it, tick it
    assert!(h.query_by_label("MB2:U1 – 3 pins").is_none());
    h.get_by_label("Show all components").click();
    h.run_steps(5);
    assert!(h.query_by_label("MB2:U1 – 3 pins").is_some());
    h.state_mut().assembly_import.as_mut().unwrap().find = "zz".into();
    h.run_steps(5);
    assert!(h.query_by_label("MB2:U1 – 3 pins").is_none());
    h.state_mut().assembly_import.as_mut().unwrap().find = "u1".into();
    h.run_steps(5);
    h.get_by_label("MB2:U1 – 3 pins").click();
    h.run_steps(5);
    h.get_by_label("Show all components").click();
    h.run_steps(5);
    assert!(
        h.query_by_label("MB2:U1 – 3 pins").is_some(),
        "a ticked one stays in sight"
    );
    assert!(h.query_by_label("2 of 3 ticked").is_some());
    h.get_by_label("Import").click();
    h.run_steps(10);
    let names: Vec<String> = connectors(h.state(), &k).into_iter().map(|c| c.0).collect();
    assert_eq!(names, ["MB1:J1", "MB2:U1"]);
    let _ = std::fs::remove_dir_all(&dir);
}
