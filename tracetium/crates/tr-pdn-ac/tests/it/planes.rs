use crate::{cap, close, port};
use std::f64::consts::{PI, TAU};
use tr_pdn_ac::*;

fn plane() -> PlanePair {
    PlanePair {
        a_m: 0.1,
        b_m: 0.08,
        separation_m: 1e-4,
        eps_r: 4.3,
        loss_tangent: 0.02,
        copper_m: 35e-6,
        sigma_s_per_m: 5.8e7,
    }
}

fn bare(plane: PlanePair, observe: Port) -> Pdn {
    Pdn {
        spreading: Spreading::Planes(plane),
        observe,
        regulators: Vec::new(),
        capacitors: Vec::new(),
    }
}

#[test]
fn at_low_frequency_the_planes_are_a_plate_capacitor() {
    let p = plane();
    // 8.854e-12 · 4.3 · 0.008 / 1e-4 = 3.0458 nF
    close(p.capacitance_f(), 3.045_84e-9, 1e-5);
    for f in [1.0, 1e3, 1e5] {
        let z = bare(p, port(0.03, 0.02)).impedance(f).unwrap();
        close(-z.im, 1.0 / (TAU * f * p.capacitance_f()), 1e-3);
        // dielectric loss: the phase angle is atan(tan δ)
        close(-z.re / z.im, 0.02, 0.01);
    }
}

#[test]
fn a_full_width_port_sees_an_open_transmission_line() {
    // current injected along the whole middle line: two open lines of length b/2 in parallel,
    // each (Z_c / a) coth(γ b/2),
    // lossless −j·η·d/a · cot(kb/2)
    let mut p = plane();
    p.loss_tangent = 0.0;
    p.sigma_s_per_m = 1e15;
    let middle = Port {
        x_m: 0.05,
        y_m: 0.04,
        radius_m: 0.1 * (-1.5f64).exp() * (1.0 - 1e-12),
    };
    let r = bare(p, middle);
    let eta = (MU_0 / (EPS_0 * 4.3)).sqrt();
    for f in [1e7, 2e8, 7e8, 1.5e9] {
        let k = TAU * f * (MU_0 * EPS_0 * 4.3).sqrt();
        let want = -eta * 1e-4 / 0.1 / (k * 0.04).tan() / 2.0;
        let z = r.impedance(f).unwrap();
        close(z.im, want, 1e-3);
    }
}

#[test]
fn the_impedance_peaks_at_the_first_cavity_modes() {
    let p = plane();
    let s = bare(p, port(0.001, 0.001))
        .sweep(SweepRange {
            f_min_hz: 3e8,
            f_max_hz: 1.02e9,
            per_decade: 100,
        })
        .unwrap();
    let peaks: Vec<f64> = s
        .points
        .iter()
        .filter(|q| q.extremum == Some(Extremum::Peak))
        .map(|q| q.f_hz)
        .collect();
    // c/(2 √4.3 · 0.1 m) = 722.8 MHz, c/(2 √4.3 · 0.08 m) = 903.6 MHz
    close(p.mode_hz(1, 0), 722.85e6, 1e-4);
    close(p.mode_hz(0, 1), 903.56e6, 1e-4);
    assert_eq!(peaks.len(), 2, "{peaks:?}");
    // the foil inductance slows the wave down a little (skin depth against the 100 µm dielectric)
    close(peaks[0], p.mode_hz(1, 0), 0.02);
    close(peaks[1], p.mode_hz(0, 1), 0.02);
}

#[test]
fn the_loop_between_two_vias_is_the_logarithm_of_their_distance() {
    // Large planes, a via at the load and a short at 5 mm: the loop is (Z_s/π) ln(s/r), for copper loss (real part at
    // low frequency) as for the magnetic field (imaginary part).
    let mut p = plane();
    (p.a_m, p.b_m) = (0.4, 0.4);
    let (at, short) = (port(0.2, 0.2), port(0.203, 0.204));
    let mut r = bare(p, at);
    r.regulators.push(PlacedRegulator {
        regulator: Regulator {
            r_ohm: 1e-9,
            l_h: 0.0,
        },
        port: short,
    });
    let log = (5e-3f64 / 0.15e-3).ln() / PI;
    let slow = r.impedance(100.0).unwrap();
    close(slow.re, 2.0 / (5.8e7 * 35e-6) * log, 5e-3);
    // 3 MHz: low enough that the plane capacitance (0.9 Ω) does not bypass the loop (4 mΩ), and copper much thicker
    // than the skin depth of 38 µm, so each foil adds its internal reactance R_s to ωμ0 d
    p.copper_m = 0.5e-3;
    r.spreading = Spreading::Planes(p);
    let f = 3e6;
    let rs = (PI * f * MU_0 / 5.8e7).sqrt();
    let fast = r.impedance(f).unwrap();
    close(fast.im, (TAU * f * MU_0 * 1e-4 + 2.0 * rs) * log, 0.01);
}

#[test]
fn the_network_is_reciprocal_and_passive() {
    let p = plane();
    let c = PlacedCapacitor {
        part: cap("100n", 100e-9, 20e-3, 0.4e-9),
        port: port(0.08, 0.06),
        mount_l_h: 0.5e-9,
    };
    let mut r = bare(p, port(0.02, 0.02));
    r.capacitors = vec![
        c.clone(),
        PlacedCapacitor {
            port: port(0.021, 0.022),
            ..c
        },
    ];
    let mut swapped = r.clone();
    swapped.capacitors.reverse();
    for f in [1e3, 1e6, 5e7, 7.2e8, 3e9] {
        let z = r.impedance(f).unwrap();
        assert!(z.re > 0.0, "f {f}: {z}");
        assert!((z - swapped.impedance(f).unwrap()).norm() < 1e-6 * z.norm());
    }
}

#[test]
fn electrically_small_planes_agree_with_the_lumped_rail() {
    let mut p = plane();
    (p.a_m, p.b_m) = (0.01, 0.01);
    let mut r = bare(p, port(0.005, 0.005));
    r.capacitors.push(PlacedCapacitor {
        part: cap("1u", 1e-6, 10e-3, 1e-9),
        port: port(0.007, 0.005),
        mount_l_h: 1e-9,
    });
    let mut lumped = r.clone();
    lumped.spreading = Spreading::Lumped {
        c_f: p.capacitance_f(),
    };
    for f in [1e4, 1e5, 1e6] {
        let (a, b) = (r.impedance(f).unwrap(), lumped.impedance(f).unwrap());
        assert!((a - b).norm() < 0.01 * b.norm(), "f {f}: {a} vs {b}");
    }
}

#[test]
fn a_via_off_the_board_and_an_invalid_range_are_reported() {
    // on the edge or hanging over it by a part of the via, in either direction
    for at in [
        port(0.1, 0.02),
        port(1e-4, 0.02),
        port(0.02, 0.08),
        port(0.02, 1e-4),
    ] {
        assert!(matches!(
            bare(plane(), at).impedance(1e6),
            Err(PdnAcError::PortOffPlane { .. })
        ));
    }
    let mut thick = plane();
    thick.separation_m = 1.5e-3;
    let mut r = bare(thick, port(0.02, 0.02));
    r.regulators.push(PlacedRegulator {
        regulator: Regulator {
            r_ohm: 1e-3,
            l_h: 1e-9,
        },
        port: port(0.0204, 0.02),
    });
    let s = r
        .sweep(SweepRange {
            f_min_hz: 1e6,
            f_max_hz: 1e10,
            per_decade: 10,
        })
        .unwrap();
    assert!(matches!(
        s.cautions[..],
        [Caution::PlanesTooFarApart { .. }, Caution::ViasClose { .. }]
    ));
}

#[test]
fn every_relation_names_its_source_and_validity() {
    for r in RELATIONS {
        assert!(!r.source.is_empty() && !r.validity.is_empty(), "{}", r.name);
    }
}

#[test]
fn two_parts_on_one_spot_are_pointed_out() {
    let mut r = bare(plane(), port(0.02, 0.02));
    let c = PlacedCapacitor {
        part: cap("1u", 1e-6, 10e-3, 1e-9),
        port: port(0.05, 0.05),
        mount_l_h: 1e-9,
    };
    r.capacitors = vec![c.clone(), c];
    let s = r
        .sweep(SweepRange {
            f_min_hz: 1e6,
            f_max_hz: 1e7,
            per_decade: 10,
        })
        .unwrap();
    assert_eq!(s.cautions, [Caution::ViasClose { distance_m: 0.0 }]);
}
