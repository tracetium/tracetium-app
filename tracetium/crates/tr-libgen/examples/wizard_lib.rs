//! Writes the ten acceptance packages of the reference wizard comparison (R0402, R0603, R1206, C0805, MiniMELF,
//! SOT-23, SOIC-8, SOIC-16, QFN-16 with exposed pad, TQFP-48; density N) into a copy of the synthetic sample PcbLib –
//! the file the night RefEDA check opens (no dialog, every footprint listed, pads as generated).
//! Usage: `cargo run -p tr-libgen --example wizard_lib -- <out.PcbLib>`; prints one line per pad (name|pad|x|y|sx|sy|rot mm)
//! and one `FPX|name|pads|3D bodies|arcs` line per footprint.
use tr_libgen::*;

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output .PcbLib path"));
    tr_io_refeda::sample::write_sample_pcblib(&out).unwrap();
    let r = Range::new;
    let chip = |kind, l: Range, w: Range, t: Range, h: f64| Package::Chip {
        kind,
        l,
        w,
        t,
        h: Range::nom(h),
    };
    let dual = |pins,
                pitch,
                bl: Range,
                bw: Range,
                span: Range,
                foot: Range,
                lead: Range,
                h: f64,
                pos: Option<Vec<usize>>,
                pre: &str| {
        Package::DualRow {
            pins,
            pitch,
            span,
            foot,
            lead,
            body_len: bl,
            body_wid: bw,
            h: Range::nom(h),
            standoff: if pre == "SOT" { 0.01 } else { 0.1 },
            positions: pos,
            prefix: pre.into(),
        }
    };
    let pkgs = vec![
        (
            "E2_R0402",
            chip(
                ChipKind::Resistor,
                r(0.95, 1.05),
                r(0.45, 0.55),
                r(0.15, 0.35),
                0.4,
            ),
        ),
        (
            "E2_R0603",
            chip(
                ChipKind::Resistor,
                r(1.5, 1.7),
                r(0.7, 0.9),
                r(0.2, 0.5),
                0.55,
            ),
        ),
        (
            "E2_R1206",
            chip(
                ChipKind::Resistor,
                r(3.0, 3.2),
                r(1.45, 1.75),
                r(0.25, 0.75),
                0.65,
            ),
        ),
        (
            "E2_C0805",
            chip(
                ChipKind::Capacitor,
                r(1.85, 2.15),
                r(1.1, 1.4),
                r(0.25, 0.75),
                1.4,
            ),
        ),
        (
            "E2_MINIMELF",
            Package::Melf {
                kind: ChipKind::Resistor,
                l: r(3.3, 3.7),
                d: r(1.4, 1.6),
                t: r(0.25, 0.5),
            },
        ),
        (
            "E2_SOT23",
            dual(
                3,
                0.95,
                r(2.8, 3.04),
                r(1.2, 1.4),
                r(2.1, 2.64),
                r(0.3, 0.55),
                r(0.3, 0.5),
                1.12,
                Some(vec![1, 3, 5]),
                "SOT",
            ),
        ),
        (
            "E2_SOIC8",
            dual(
                8,
                1.27,
                r(4.8, 5.0),
                r(3.8, 4.0),
                r(5.8, 6.2),
                r(0.4, 1.27),
                r(0.31, 0.51),
                1.75,
                None,
                "SOIC",
            ),
        ),
        (
            "E2_SOIC16",
            dual(
                16,
                1.27,
                r(9.8, 10.0),
                r(3.8, 4.0),
                r(5.8, 6.2),
                r(0.4, 1.27),
                r(0.31, 0.51),
                1.75,
                None,
                "SOIC",
            ),
        ),
        (
            "E2_QFN16",
            Package::Quad {
                pins: 16,
                pitch: 0.5,
                span: r(2.9, 3.1),
                foot: r(0.3, 0.5),
                lead: r(0.18, 0.3),
                body: r(2.9, 3.1),
                h: Range::nom(1.0),
                standoff: 0.0,
                no_lead: true,
                ep: Some((1.7, 1.7)),
            },
        ),
        (
            "E2_TQFP48",
            Package::Quad {
                pins: 48,
                pitch: 0.5,
                span: r(8.8, 9.2),
                foot: r(0.45, 0.75),
                lead: r(0.17, 0.27),
                body: r(6.9, 7.1),
                h: Range::nom(1.2),
                standoff: 0.05,
                no_lead: false,
                ep: None,
            },
        ),
    ];
    for (name, p) in pkgs {
        let g = generate(&p, Density::Nominal, Profile::RefEda, Some(name));
        let t = std::fs::read(&out).unwrap();
        add_to_library(&g, &t, &out).unwrap();
        println!(
            "FPX|{}|{}|{}|{}",
            g.name,
            g.pads.len(),
            g.bodies.len(),
            g.arcs.len()
        );
        for q in &g.pads {
            println!(
                "{}|{}|{:.4}|{:.4}|{:.4}|{:.4}|{}",
                g.name, q.name, q.x, q.y, q.size_x, q.size_y, q.rotation
            );
        }
    }
}
