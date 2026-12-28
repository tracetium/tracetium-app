//! Q-301 step 7: the symbols of a `.kicad_sym` file imported as new parts into a project schematic library – pins
//! (number, name, type, electrical end), body graphics, designator prefix and footprint model read back from the
//! written file; units past 1, texts, pin types and off-grid pins named; a taken name skipped, never overwritten; a
//! newer format version refused without touching the library.
use std::path::{Path, PathBuf};
use tr_model::sch::{PinElectrical, SchKind};
use tr_model::units::Point;
use tr_ui::project::SymbolError;
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "tr-ui-symimport-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base).unwrap();
    (base, prj)
}

fn parts_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures/place10/parts.kicad_sym")
}

fn component(lib: &Path, name: &str) -> tr_io_refeda::schlib::LibComponent {
    tr_io_refeda::schlib::read_schlib(lib)
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name} not in {}", lib.display()))
}

/// (number, name, type, electrical end) of every pin.
fn pins(
    c: &tr_io_refeda::schlib::LibComponent,
) -> Vec<(String, String, Option<PinElectrical>, Point)> {
    c.objects
        .iter()
        .filter(|o| o.kind == SchKind::Pin)
        .map(|o| {
            (
                o.props.get("Designator").unwrap_or_default().to_string(),
                o.name.clone(),
                o.electrical,
                o.pin_end(),
            )
        })
        .collect()
}

/// (text, hidden, location) of the part's one Comment parameter.
fn comment(c: &tr_io_refeda::schlib::LibComponent) -> (String, bool, Point) {
    let all: Vec<_> = c
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Parameter)
        .collect();
    assert_eq!(all.len(), 1, "{}", c.name);
    assert_eq!(all[0].name, "Comment");
    (all[0].text.clone(), all[0].hidden, all[0].location)
}

#[test]
fn the_value_of_a_symbol_becomes_the_comment_of_the_part() {
    let (base, prj) = sample("value");
    let dir = prj.parent().unwrap().to_path_buf();
    let src = base.join("values.kicad_sym");
    let symbol = |name: &str, value: &str| {
        format!(
            r#"  (symbol "{name}" (property "Reference" "R") (property "Value" "{value}")
    (symbol "{name}_1_1" (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))))
"#
        )
    };
    let text = [
        ("OWN", "OWN"),
        ("EXPR", "=Value"),
        ("NONE", ""),
        ("TILDE", "~"),
        ("BAR", "a|b"),
    ]
    .map(|(n, v)| symbol(n, v))
    .concat();
    std::fs::write(
        &src,
        format!("(kicad_symbol_lib (version 20241209) (generator \"hand\")\n{text})\n"),
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let r = p.import_symbols(&src, Some("Sample.SchLib"), &[]).unwrap();
    assert_eq!(
        r.warnings,
        ["symbol \"BAR\": Value holds a '|' or a control character – not stored as comment"]
    );
    let lib = dir.join("Sample.SchLib");
    for (name, text, hidden) in [
        ("OWN", "OWN", false),
        ("EXPR", "=Value", false),
        ("NONE", "*", false),
        ("TILDE", "*", false),
        ("BAR", "*", false),
    ] {
        let (t, h, _) = comment(&component(&lib, name));
        assert_eq!((t.as_str(), h), (text, hidden), "{name}");
    }
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn the_symbols_of_a_file_become_parts_with_their_pins_and_bodies() {
    let (base, prj) = sample("ok");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    let r = p
        .import_symbols(
            &parts_fixture(),
            Some("Sample.SchLib"),
            &["DUAL".into(), "LED".into()],
        )
        .unwrap();
    assert_eq!(r.library, "Sample.SchLib");
    assert!(!r.created);
    let names: Vec<&str> = r.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["DUAL", "LED"], "{r:?}");
    assert!(
        r.message
            .starts_with("Imported 2 parts from parts.kicad_sym into Sample.SchLib: DUAL, LED"),
        "{}",
        r.message
    );
    assert!(
        r.message.contains("undo does not take it back"),
        "{}",
        r.message
    );
    assert!(
        r.warnings
            .iter()
            .any(|w| w.contains("\"DUAL\": units 2–2 not imported")),
        "{:?}",
        r.warnings
    );
    let lib = dir.join("Sample.SchLib");
    let dual = component(&lib, "DUAL");
    assert_eq!(
        pins(&dual),
        [
            (
                "1".into(),
                "A".into(),
                Some(PinElectrical::Input),
                Point::mil(-200.0, 0.0)
            ),
            (
                "2".into(),
                "Y".into(),
                Some(PinElectrical::Output),
                Point::mil(200.0, 0.0)
            ),
        ]
    );
    let rect = dual
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Rectangle)
        .expect("body rectangle");
    assert_eq!(
        (rect.location, rect.corner, rect.solid),
        (
            Point::mil(-100.0, -100.0),
            Some(Point::mil(100.0, 100.0)),
            true
        )
    );
    assert_eq!(r.parts[0].designator, "U?");
    let led = component(&lib, "LED");
    assert_eq!(
        pins(&led),
        [
            (
                "1".into(),
                "K".into(),
                Some(PinElectrical::Passive),
                Point::mil(-150.0, 0.0)
            ),
            (
                "2".into(),
                "A".into(),
                Some(PinElectrical::Passive),
                Point::mil(150.0, 0.0)
            ),
        ]
    );
    assert_eq!(r.parts[1].designator, "D?");
    assert!(r.parts[1].graphics >= 2, "{:?}", r.parts[1]);
    // every graphic is a body of its part, also once the part is placed and its sheet is saved (Q-452)
    let body = |o: &&tr_model::sch::SchObject| o.props.get("IsNotAccesible") == Some("T");
    assert_eq!(
        dual.objects.iter().filter(body).count(),
        r.parts[0].graphics
    );
    assert_eq!(led.objects.iter().filter(body).count(), r.parts[1].graphics);
    let blank = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc_bytes("A.SchDoc", &blank).unwrap();
    let mut ed = tr_edit::SheetEditor::new(sheet);
    ed.paste(&led.objects, Point::mil(3000.0, 3000.0), "Place Part");
    let out = dir.join("A.SchDoc");
    tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&blank), &out).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&out).unwrap();
    let marked: Vec<SchKind> = back.live().filter(body).map(|o| o.kind).collect();
    assert_eq!(marked.len(), r.parts[1].graphics);
    assert!(!marked.contains(&SchKind::Pin) && !marked.contains(&SchKind::Designator));
    // the library's other parts still read; a second import of the same names writes nothing
    let before = std::fs::read(&lib).unwrap();
    let e = p
        .import_symbols(&parts_fixture(), Some("Sample.SchLib"), &["LED".into()])
        .unwrap_err();
    assert!(
        matches!(&e, SymbolError::Invalid(t) if t.contains("already has a part LED")),
        "{e:?}"
    );
    assert_eq!(std::fs::read(&lib).unwrap(), before);
    // a derived symbol takes its parent's pins; its footprint is linked only when a project PcbLib holds it
    let r = p
        .import_symbols(&parts_fixture(), None, &["LED_RED".into()])
        .unwrap();
    assert_eq!(r.parts[0].pins, 2);
    assert_eq!(r.parts[0].footprint, None);
    assert!(
        r.warnings.iter().any(|w| w.contains("holds LED_0603")),
        "{:?}",
        r.warnings
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn off_grid_pins_unknown_types_and_texts_are_named_and_a_project_without_schlib_gets_one() {
    let (base, prj) = sample("grid");
    let dir = prj.parent().unwrap().to_path_buf();
    let src = base.join("odd.kicad_sym");
    std::fs::write(
        &src,
        r#"(kicad_symbol_lib (version 20241209) (generator "hand")
  (symbol "ODD" (property "Reference" "J") (property "Value" "Odd part") (property "Description" "two pins")
    (symbol "ODD_0_1"
      (circle (center 0 0) (radius 1.27) (stroke (width 0.254) (type default)) (fill (type none)))
      (arc (start 1.27 0) (mid 0 1.27) (end -1.27 0) (stroke (width 0.254) (type default)) (fill (type none)))
      (text "X" (at 0 0 0) (effects (font (size 1.27 1.27)))))
    (symbol "ODD_1_1"
      (pin unspecified line (at -5.0 0 0) (length 2.54) (name "P") (number "1"))
      (pin input inverted hide (at 5.08 0 180) (length 2.54) (name "Q") (number "2")))))
"#,
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    // drop the project's SchLib from the project so the import creates one
    let had = p
        .project
        .documents
        .iter()
        .any(|d| d.path.to_ascii_lowercase().ends_with(".schlib"));
    let r = p.import_symbols(&src, Some("Parts.SchLib"), &[]).unwrap();
    assert!(r.created, "{r:?} (project had a SchLib: {had})");
    assert_eq!(r.library, "Parts.SchLib");
    for want in [
        "pin 1: moved onto the 10-mil grid (end -196.85, 0 → -200, 0 mil",
        "pin 1: type unspecified written as passive",
        "pin 2: hidden in the file, written visible",
        "pin 2: shape inverted written as a plain line",
        "1 body text not imported",
    ] {
        assert!(
            r.warnings.iter().any(|w| w.contains(want)),
            "{want}: {:?}",
            r.warnings
        );
    }
    let lib = dir.join("Parts.SchLib");
    let c = component(&lib, "ODD");
    assert_eq!(
        comment(&c),
        ("Odd part".into(), false, Point::mil(-50.0, -150.0))
    );
    assert_eq!(c.description, "two pins");
    let ps = pins(&c);
    assert_eq!(ps[0].3, Point::mil(-200.0, 0.0));
    assert_eq!(ps[0].2, Some(PinElectrical::Passive));
    assert_eq!(ps[1].2, Some(PinElectrical::Input));
    assert!(
        c.objects.iter().any(|o| o.kind == SchKind::Ellipse),
        "circle"
    );
    let arc = c
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Arc)
        .expect("arc");
    assert_eq!(arc.location, Point::new(0, 0));
    assert!(
        (arc.start_angle - 0.0).abs() < 1e-3 && (arc.end_angle - 180.0).abs() < 1e-3,
        "{arc:?}"
    );
    assert!(p
        .project
        .documents
        .iter()
        .any(|d| d.path.eq_ignore_ascii_case("Parts.SchLib")));
    // a newer format version is refused and nothing is written
    let newer = base.join("newer.kicad_sym");
    std::fs::write(
        &newer,
        format!(
            "(kicad_symbol_lib (version {}) (generator \"x\"))\n",
            tr_io_kicad::symbols::NEWEST_SYM_VERSION + 1
        ),
    )
    .unwrap();
    let before = std::fs::read(&lib).unwrap();
    let e = p
        .import_symbols(&newer, Some("Parts.SchLib"), &[])
        .unwrap_err();
    assert!(
        matches!(&e, SymbolError::Failed(t) if t.contains("newer than")),
        "{e:?}"
    );
    assert_eq!(std::fs::read(&lib).unwrap(), before);
    let e = p
        .import_symbols(&src, Some("Parts.SchLib"), &["NOPE".into()])
        .unwrap_err();
    assert!(
        matches!(&e, SymbolError::Invalid(t) if t.contains("has no symbol \"NOPE\"")),
        "{e:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}
