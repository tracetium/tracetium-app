use crate::{cap, close, port};
use std::f64::consts::TAU;
use tr_pdn_ac::*;

fn rail(caps: &[Capacitor], regulators: &[Regulator]) -> Pdn {
    Pdn {
        spreading: Spreading::Lumped { c_f: 0.0 },
        observe: port(0.0, 0.0),
        regulators: regulators
            .iter()
            .map(|&regulator| PlacedRegulator {
                regulator,
                port: port(0.0, 0.0),
            })
            .collect(),
        capacitors: caps
            .iter()
            .map(|c| PlacedCapacitor {
                part: c.clone(),
                port: port(0.0, 0.0),
                mount_l_h: 0.0,
            })
            .collect(),
    }
}

fn range(f_min_hz: f64, f_max_hz: f64) -> SweepRange {
    SweepRange {
        f_min_hz,
        f_max_hz,
        per_decade: 50,
    }
}

#[test]
fn target_impedance_is_ripple_over_current_step() {
    let t = TargetImpedance {
        supply_v: 1.2,
        ripple: 0.05,
        step_a: 3.0,
    };
    close(t.ohms().unwrap(), 0.02, 1e-12);
    let zero = TargetImpedance { step_a: 0.0, ..t };
    assert!(matches!(
        zero.ohms(),
        Err(PdnAcError::NotPositive {
            what: "current step",
            ..
        })
    ));
}

#[test]
fn one_capacitor_follows_its_series_resonance() {
    // 1 µF, 1 nH: f0 = 1/(2π √1e-15) = 5.032921 MHz, |Z| there is the ESR
    let c = cap("1u", 1e-6, 5e-3, 1e-9);
    let r = rail(std::slice::from_ref(&c), &[]);
    close(c.resonance_hz(0.0), 5.032_921e6, 1e-6);
    for f in [1e4, 1e6, 2e7, 1e9] {
        let x: f64 = TAU * f * 1e-9 - 1.0 / (TAU * f * 1e-6);
        close(r.impedance(f).unwrap().norm(), x.hypot(5e-3), 1e-12);
    }
    let s = r.sweep(range(1e5, 1e8)).unwrap();
    let dips: Vec<_> = s.points.iter().filter(|p| p.extremum.is_some()).collect();
    assert_eq!(dips.len(), 1);
    assert_eq!(dips[0].extremum, Some(Extremum::Dip));
    close(dips[0].f_hz, 5.032_921e6, 1e-4);
    close(dips[0].z.norm(), 5e-3, 1e-6);
}

#[test]
fn two_capacitors_show_the_antiresonance_of_the_closed_form() {
    let (a, b) = (
        cap("10u", 10e-6, 4e-3, 1.2e-9),
        cap("100n", 100e-9, 15e-3, 0.6e-9),
    );
    let r = rail(&[a.clone(), b.clone()], &[]);
    let f = antiresonance_hz((&a, 0.0), (&b, 0.0));
    // L = 1.8 nH, C = 10 µF · 0.1 µF / 10.1 µF = 99.0099 nF
    close(f, 11.921_97e6, 1e-5);
    // the branch reactances are ±X there: Z = (R1 R2 + X² + jX(R2 − R1)) / (R1 + R2)
    let x: f64 = TAU * f * 1.2e-9 - 1.0 / (TAU * f * 10e-6);
    let want = (4e-3 * 15e-3 + x * x).hypot(x * (15e-3 - 4e-3)) / (4e-3 + 15e-3);
    close(r.impedance(f).unwrap().norm(), want, 1e-9);
    let s = r.sweep(range(1e5, 1e9)).unwrap();
    let peaks: Vec<_> = s
        .points
        .iter()
        .filter(|p| p.extremum == Some(Extremum::Peak))
        .collect();
    assert_eq!(peaks.len(), 1);
    close(peaks[0].f_hz, f, 0.01);
    assert!(peaks[0].z.norm() >= want);
    close(peaks[0].z.norm(), want, 0.01);
}

#[test]
fn n_equal_capacitors_divide_the_impedance_by_n() {
    let c = cap("1u", 1e-6, 5e-3, 1e-9);
    let one = rail(std::slice::from_ref(&c), &[]);
    let five = rail(&vec![c; 5], &[]);
    for f in [1e4, 5e6, 1e9] {
        let d = five.impedance(f).unwrap() - one.impedance(f).unwrap() / 5.0;
        assert!(d.norm() < 1e-12 * one.impedance(f).unwrap().norm());
    }
}

#[test]
fn a_regulator_alone_is_its_output_resistance_and_inductance() {
    let r = rail(
        &[],
        &[Regulator {
            r_ohm: 2e-3,
            l_h: 10e-9,
        }],
    );
    let z = r.impedance(1e6).unwrap();
    close(z.re, 2e-3, 1e-12);
    close(z.im, TAU * 1e6 * 10e-9, 1e-12);
}

#[test]
fn bad_input_is_an_error_that_names_the_value() {
    assert_eq!(
        rail(&[], &[]).impedance(1e6),
        Err(PdnAcError::NothingConnected)
    );
    let nan = rail(&[cap("x", f64::NAN, 1e-3, 1e-9)], &[]);
    assert!(matches!(
        nan.impedance(1e6),
        Err(PdnAcError::NotPositive {
            what: "capacitance",
            ..
        })
    ));
    let ok = rail(&[cap("x", 1e-6, 1e-3, 1e-9)], &[]);
    assert!(ok.impedance(0.0).is_err());
    assert!(matches!(
        ok.sweep(range(1e6, 1e6)),
        Err(PdnAcError::EmptyRange { .. })
    ));
    let endless = SweepRange {
        per_decade: u32::MAX,
        ..range(1.0, 1e9)
    };
    assert!(matches!(
        ok.sweep(endless),
        Err(PdnAcError::TooLarge { .. })
    ));
}

#[test]
fn bands_above_the_target_are_listed() {
    let r = rail(&[cap("1u", 1e-6, 5e-3, 1e-9)], &[]);
    let s = r.sweep(range(1e5, 1e8)).unwrap();
    let bands = s.bands_above(0.1);
    assert_eq!(bands.len(), 2);
    // 1/(ωC) = 0.1 Ω near 1.6 MHz and ωL = 0.1 Ω near 16 MHz
    assert_eq!(bands[0].0, 1e5);
    close(bands[0].1, 1.59e6, 0.1);
    close(bands[1].0, 15.9e6, 0.15);
    assert_eq!(bands[1].1, 1e8);
}

#[test]
fn a_sweep_stops_when_it_is_told_to_and_is_the_plain_one_otherwise() {
    let caps = [cap("A", 100e-9, 0.01, 1e-9), cap("B", 1e-9, 0.01, 1e-9)];
    let net = rail(&caps, &[]);
    let r = range(1e5, 1e9);
    let plain = net.sweep(r).unwrap();
    assert_eq!(net.sweep_unless(r, &|| false).unwrap(), Some(plain));
    let asked = std::cell::Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 10
    };
    assert_eq!(net.sweep_unless(r, &stop).unwrap(), None);
    assert_eq!(asked.get(), 11, "nothing is calculated after the stop");
}
