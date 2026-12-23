//! Q-300 step 2: the wizard's input without the window (`WizardSpec`, for MCP `footprint_wizard`) makes exactly the
//! footprint of the IPC Compliant Footprint Wizard window fed the same input – field by field and as written to a
//! library (pads bit-identical) – and refuses bad input with the window's sentences.
use std::path::{Path, PathBuf};
use tr_libgen::GenFootprint;
use tr_ui::fpwizard::{Family, FpWizard, WizardSpec};

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tr-ui-wizspec-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The window after choosing `f` and typing `fields` (caption-free: (dimension key, min text, max text)).
fn typed(f: Family, fields: &[(&str, &str, &str)]) -> FpWizard {
    let mut w = FpWizard::new("Lib.PcbLib");
    w.set_family(f);
    for (k, a, b) in fields {
        let d = w.dims.iter_mut().find(|d| d.key == *k).unwrap();
        d.min = a.to_string();
        d.max = b.to_string();
    }
    w
}

fn spec(family: &str, dims: &[(&str, f64, f64)]) -> WizardSpec {
    WizardSpec {
        family: family.into(),
        dims: dims
            .iter()
            .map(|(k, a, b)| (k.to_string(), Some(*a), Some(*b)))
            .collect(),
        ..WizardSpec::default()
    }
}

/// Every f64 of a footprint as its bits, every other field as it is (Debug of f64 is the shortest round-trip text, so
/// two equal strings mean bit-equal numbers).
fn bits(g: &GenFootprint) -> String {
    let pads: Vec<_> = g
        .pads
        .iter()
        .map(|p| {
            (
                p.name.clone(),
                [p.x, p.y, p.size_x, p.size_y, p.rotation].map(f64::to_bits),
                format!("{:?}", p.form),
                p.paste.map(f64::to_bits),
            )
        })
        .collect();
    format!("{pads:?} {g:?}")
}

/// Written into a fresh library (the empty template + this footprint), read back: pads with every stored field.
fn written(dir: &Path, file: &str, g: &GenFootprint) -> String {
    let path = dir.join(file);
    let t = tr_io_refeda::pcblib::empty_pcblib_bytes().unwrap();
    tr_libgen::add_to_library(g, &t, &path).unwrap();
    let fps = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    assert_eq!(fps.len(), 1);
    let f = &fps[0];
    assert_eq!(f.name, g.name);
    let mut v: Vec<_> = f
        .board
        .pads()
        .iter()
        .map(|p| {
            format!(
                "{} {:?} {:?} {:?} {:?} {:?}",
                p.name,
                p.position,
                p.rotation.to_bits(),
                p.stack,
                p.solder_mask,
                p.paste_mask
            )
        })
        .collect();
    v.sort();
    assert_eq!(v.len(), g.pads.len());
    format!(
        "{v:?} bodies {} fills {}",
        f.board.bodies().iter().count(),
        f.board.fills().iter().count()
    )
}

fn same(dir: &Path, tag: &str, s: &WizardSpec, w: &FpWizard) -> GenFootprint {
    let a = s.generate().unwrap();
    let b = w.generate().unwrap();
    assert_eq!(bits(&a), bits(&b), "{tag}: generated footprint");
    assert_eq!(
        written(dir, &format!("{tag}-spec.PcbLib"), &a),
        written(dir, &format!("{tag}-window.PcbLib"), &b),
        "{tag}: written library"
    );
    a
}

#[test]
fn spec_equals_the_window_for_chip_soic_sot23_qfn() {
    let dir = tmp_dir("four");
    // Chip 0805 resistor (2.0 × 1.25 mm body), nominal density
    let s = spec(
        "chip",
        &[
            ("L", 1.85, 2.15),
            ("W", 1.1, 1.4),
            ("T", 0.25, 0.75),
            ("H", 0.4, 0.6),
        ],
    );
    let w = typed(
        Family::Chip,
        &[
            ("L", "1.85", "2.15"),
            ("W", "1.1", "1.4"),
            ("T", "0.25", "0.75"),
            ("H", "0.4", "0.6"),
        ],
    );
    let g = same(&dir, "chip0805", &s, &w);
    assert_eq!(g.name, "RESC2013X60N");
    assert_eq!(g.pads.len(), 2);
    // SOIC-8: the window's example package typed again, density M, own name
    let mut s = spec("SOIC", &[]);
    s.pins = Some(8);
    s.pitch = Some(1.27);
    s.density = Some("M".into());
    s.name = Some("MY_SOIC8".into());
    let mut w = typed(Family::Soic, &[]);
    w.density = tr_libgen::Density::Most;
    w.name = "MY_SOIC8".into();
    let g = same(&dir, "soic8", &s, &w);
    assert_eq!((g.name.as_str(), g.pads.len()), ("MY_SOIC8", 8));
    // SOT-23-3, least density, wider span typed
    let mut s = spec("sot-23", &[("E", 2.2, 2.6)]);
    s.density = Some("least".into());
    let mut w = typed(Family::Sot23, &[("E", "2.2", "2.6")]);
    w.density = tr_libgen::Density::Least;
    let g = same(&dir, "sot23", &s, &w);
    assert_eq!(g.pads.len(), 3);
    assert!(g.name.starts_with("SOT"), "{}", g.name);
    // QFN-16 3 × 3 with a 1.65 mm exposed pad
    let mut s = spec("qfn", &[("D", 2.9, 3.1)]);
    s.pins = Some(16);
    s.pitch = Some(0.5);
    s.ep = Some(Some((1.65, 1.65)));
    let mut w = typed(Family::Qfn, &[("D", "2.9", "3.1")]);
    w.ep = ("1.65".into(), "1.65".into());
    let g = same(&dir, "qfn16", &s, &w);
    assert_eq!(g.pads.len(), 17);
    // no exposed pad: Some(None) empties both fields as a user would
    let mut s = spec("qfn", &[]);
    s.ep = Some(None);
    let mut w = typed(Family::Qfn, &[]);
    w.ep = (String::new(), String::new());
    assert_eq!(same(&dir, "qfn16noep", &s, &w).pads.len(), 16);
    // nothing given = the window right after choosing the family
    for (key, f) in [("melf", Family::Melf), ("qfp", Family::Qfp)] {
        same(&dir, key, &spec(key, &[]), &typed(f, &[]));
    }
}

/// Plan-review r1 S2-2: more than 3 decimals reach the maths unrounded (the window's example format rounds to 3).
#[test]
fn spec_keeps_more_than_three_decimals() {
    let dir = tmp_dir("dec");
    let mut s = spec("chip", &[("L", 1.2345, 1.3455), ("T", 0.0625, 0.3125)]);
    s.kind = Some("Capacitor".into());
    let mut w = typed(
        Family::Chip,
        &[("L", "1.2345", "1.3455"), ("T", "0.0625", "0.3125")],
    );
    w.kind = tr_libgen::ChipKind::Capacitor;
    let g = same(&dir, "dec", &s, &w);
    assert!(g.name.starts_with("CAPC"), "{}", g.name);
    let wiz = s.wizard("Lib.PcbLib").unwrap();
    let l = wiz.dims.iter().find(|d| d.key == "L").unwrap();
    assert_eq!((l.min.as_str(), l.max.as_str()), ("1.2345", "1.3455"));
    // typed rounded to 3 decimals gives another footprint – so the test above can see rounding
    let mut r = typed(
        Family::Chip,
        &[("L", "1.235", "1.346"), ("T", "0.063", "0.313")],
    );
    r.kind = tr_libgen::ChipKind::Capacitor;
    assert_ne!(bits(&g), bits(&r.generate().unwrap()));
}

#[test]
fn spec_errors_are_the_window_sentences() {
    // field checks of the window: the same sentence for the same input
    let cases: [(WizardSpec, FpWizard); 4] = [
        (
            WizardSpec {
                pins: Some(7),
                ..spec("soic", &[])
            },
            {
                let mut w = typed(Family::Soic, &[]);
                w.pins = "7".into();
                w
            },
        ),
        (
            WizardSpec {
                pins: Some(5),
                ..spec("sot23", &[])
            },
            {
                let mut w = typed(Family::Sot23, &[]);
                w.pins = "5".into();
                w
            },
        ),
        (
            spec("chip", &[("L", 1.7, 1.5)]),
            typed(Family::Chip, &[("L", "1.7", "1.5")]),
        ),
        (
            spec("qfp", &[("b", -0.1, 0.27)]),
            typed(Family::Qfp, &[("b", "-0.1", "0.27")]),
        ),
    ];
    let want = [
        "Pins: a dual-row package needs an even pin count",
        "Pins: SOT-23 here is the 3-pin package",
        "Body length L: min is larger than max",
        "Lead width b min: must be ≥ 0",
    ];
    for ((s, w), want) in cases.iter().zip(want) {
        assert_eq!(s.generate().unwrap_err(), want);
        assert_eq!(w.generate().unwrap_err(), want);
    }
    // input the window cannot even take: the sentence says what is possible
    let err = |s: WizardSpec| s.generate().unwrap_err();
    assert_eq!(
        err(spec("sot223", &[])),
        "Package \"sot223\": one of chip, melf, soic, sot23, qfn, qfp"
    );
    assert_eq!(
        err(spec("soic", &[("W", 1.0, 2.0)])),
        "Dimension \"W\": SOIC / SOP has E, L, b, D, E1, H, A1"
    );
    assert_eq!(
        err(WizardSpec {
            pins: Some(2),
            ..spec("chip", &[])
        }),
        "Pins: Chip has no pin count"
    );
    assert_eq!(
        err(WizardSpec {
            pitch: Some(0.5),
            ..spec("melf", &[])
        }),
        "Pitch: MELF has no pin pitch"
    );
    assert_eq!(
        err(WizardSpec {
            ep: Some(Some((1.0, 1.0))),
            ..spec("qfp", &[])
        }),
        "Exposed pad: only QFN has one, not QFP"
    );
    assert_eq!(
        err(WizardSpec {
            kind: Some("resistor".into()),
            ..spec("soic", &[])
        }),
        "Component: only Chip and MELF have a component kind, not SOIC / SOP"
    );
    assert_eq!(
        err(WizardSpec {
            kind: Some("capacitor".into()),
            ..spec("melf", &[])
        }),
        "Component \"capacitor\": one of resistor, diode"
    );
    assert_eq!(
        err(WizardSpec {
            density: Some("X".into()),
            ..spec("chip", &[])
        }),
        "Density \"X\": L, N or M"
    );
}
