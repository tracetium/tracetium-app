//! The wizard's footprints written into a library (synthetic sample PcbLib, CI): every family reads back with the same
//! pads (name, centre, size, shape, rotation) and its silkscreen / assembly / courtyard lines; the other footprint of
//! the library is untouched; a second footprint of the same name is refused.
use tr_libgen::*;
use tr_model::pcb::{PadShape, PadStack};
use tr_model::units::UNITS_PER_MM;
use tr_model::{Layer, Side};

fn families() -> Vec<Package> {
    let r = Range::new;
    vec![
        Package::Chip {
            kind: ChipKind::Resistor,
            l: r(1.5, 1.7),
            w: r(0.7, 0.9),
            t: r(0.2, 0.5),
            h: Range::nom(0.55),
        },
        Package::Chip {
            kind: ChipKind::Inductor,
            l: r(0.95, 1.05),
            w: r(0.45, 0.55),
            t: r(0.15, 0.35),
            h: Range::nom(0.4),
        },
        Package::Melf {
            kind: ChipKind::Diode,
            l: r(3.3, 3.7),
            d: r(1.4, 1.6),
            t: r(0.25, 0.5),
        },
        Package::DualRow {
            pins: 8,
            pitch: 1.27,
            span: r(5.8, 6.2),
            foot: r(0.4, 1.27),
            lead: r(0.31, 0.51),
            body_len: r(4.8, 5.0),
            body_wid: r(3.8, 4.0),
            h: Range::nom(1.75),
            standoff: 0.1,
            positions: None,
            prefix: "SOIC".into(),
        },
        Package::Quad {
            pins: 16,
            pitch: 0.5,
            span: r(2.9, 3.1),
            foot: r(0.3, 0.5),
            lead: r(0.18, 0.3),
            body: r(2.9, 3.1),
            h: Range::nom(1.0),
            standoff: 0.1,
            no_lead: true,
            ep: Some((1.7, 1.7)),
        },
        Package::Quad {
            pins: 48,
            pitch: 0.5,
            span: r(8.8, 9.2),
            foot: r(0.45, 0.75),
            lead: r(0.17, 0.27),
            body: r(6.9, 7.1),
            h: Range::nom(1.2),
            standoff: 0.1,
            no_lead: false,
            ep: None,
        },
    ]
}

#[test]
fn every_family_reads_back_from_the_library() {
    let dir = std::env::temp_dir().join(format!("tr_libgen_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Wizard.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&path).unwrap();
    let before = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    let mut names = Vec::new();
    for pkg in families() {
        let g = generate(&pkg, Density::Nominal, Profile::RefEda, None);
        let template = std::fs::read(&path).unwrap();
        add_to_library(&g, &template, &path).unwrap_or_else(|e| panic!("{}: {e}", g.name));
        names.push(g);
    }
    let after = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    assert_eq!(after.len(), before.len() + names.len());
    // the sample's own footprint is unchanged
    let old = after.iter().find(|f| f.name == before[0].name).unwrap();
    assert!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&old.board, &before[0].board).is_none()
    );
    let mm = |c: i64| c as f64 / UNITS_PER_MM as f64;
    for g in &names {
        let f = after.iter().find(|f| f.name == g.name).unwrap();
        assert_eq!(f.description, g.description);
        assert!((mm(f.height) - g.height).abs() < 1e-4, "{} height", g.name);
        assert_eq!(f.board.pads().iter().count(), g.pads.len(), "{}", g.name);
        // the exposed pad's manual paste expansion survives the write
        for gp in g.pads.iter().filter(|p| p.paste.is_some()) {
            let p = f.board.pads().iter().find(|p| p.name == gp.name).unwrap();
            match p.paste_mask {
                tr_model::Expansion::Manual(e) => {
                    assert!((mm(e) - gp.paste.unwrap()).abs() < 1e-4, "{} paste", g.name)
                }
                other => panic!("{} pad {}: paste {other:?}", g.name, gp.name),
            }
        }
        // 3D bodies: same count, each with its outline box and heights (cylinders read back as their box)
        assert_eq!(
            f.board.bodies().iter().count(),
            g.bodies.len(),
            "{} bodies",
            g.name
        );
        for gb in &g.bodies {
            assert!(
                f.board.bodies().iter().any(|b| {
                    let r = b.outline.bbox();
                    (mm(b.standoff) - gb.standoff).abs() < 1e-4
                        && (mm(b.overall) - gb.overall).abs() < 1e-4
                        && (mm(r.min.x) - gb.rect.0).abs() < 1e-4
                        && (mm(r.min.y) - gb.rect.1).abs() < 1e-4
                        && (mm(r.max.x) - gb.rect.2).abs() < 1e-4
                        && (mm(r.max.y) - gb.rect.3).abs() < 1e-4
                }),
                "{}: body {gb:?} not read back",
                g.name
            );
        }
        for gp in &g.pads {
            let p = f.board.pads().iter().find(|p| p.name == gp.name).unwrap();
            let PadStack::Smd {
                layer,
                shape: PadShape::Simple { size_x, size_y, .. },
            } = &p.stack
            else {
                panic!("{} pad {}: not an SMD pad", g.name, gp.name)
            };
            assert_eq!(*layer, Layer::Copper(0));
            for (a, b) in [
                (gp.x, mm(p.position.x)),
                (gp.y, mm(p.position.y)),
                (gp.size_x, mm(*size_x)),
                (gp.size_y, mm(*size_y)),
                (gp.rotation, p.rotation),
            ] {
                assert!(
                    (a - b).abs() < 1e-4,
                    "{} pad {}: {a} vs {b}",
                    g.name,
                    gp.name
                );
            }
        }
        let on = |l: Layer| f.board.tracks().iter().filter(|t| t.layer == l).count();
        let want = |k: LineLayer| g.lines.iter().filter(|l| l.layer == k).count();
        assert_eq!(
            on(Layer::Overlay(Side::Top)),
            want(LineLayer::Silk),
            "{}",
            g.name
        );
        assert_eq!(on(Layer::Mechanical(13)), 4, "{}", g.name);
        assert_eq!(
            on(Layer::Mechanical(15)),
            6,
            "{} courtyard + centre cross",
            g.name
        );
        assert_eq!(
            f.board.arcs().iter().count(),
            g.arcs.len(),
            "{} pin-1 marks",
            g.name
        );
        // small chips (0603 and below) leave less than 0.3 mm of silk between the pads
        let tiny = g.pads.len() == 2 && g.body.0 < 2.0;
        assert!(
            tiny || want(LineLayer::Silk) >= 2,
            "{}: silk outline missing",
            g.name
        );
    }
    // same name again: refused, library unchanged
    let template = std::fs::read(&path).unwrap();
    let g = &names[0];
    assert!(tr_io_refeda::pcblib::add_pcblib_footprint_from(
        &template,
        &g.name,
        "",
        0,
        &to_board(g),
        &path
    )
    .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), template);
    let _ = std::fs::remove_dir_all(&dir);
}
