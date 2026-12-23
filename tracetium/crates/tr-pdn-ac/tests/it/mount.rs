use crate::close;
use std::f64::consts::{PI, TAU};
use tr_pdn_ac::*;

#[test]
fn far_vias_follow_the_logarithm_and_near_ones_are_refused() {
    // arcosh x → ln 2x: μ0 h/π · ln(2 s/d)
    let l = via_pair_inductance(1e-3, 0.2e-3, 20e-3).unwrap();
    close(l, MU_0 * 1e-3 / PI * 200f64.ln(), 1e-4);
    assert!(matches!(
        via_pair_inductance(1e-3, 0.3e-3, 0.3e-3),
        Err(PdnAcError::ViasOverlap { .. })
    ));
}

#[test]
fn trace_inductance_has_the_wide_and_the_narrow_limit() {
    // wide: parallel plates μ0 h/w (fringing vanishes slowly); narrow: μ0/2π ln(8 h/w)
    close(
        microstrip_inductance_per_m(1.0, 1e-3).unwrap(),
        MU_0 * 1e-3,
        0.01,
    );
    close(
        microstrip_inductance_per_m(1e-6, 1e-3).unwrap(),
        MU_0 / TAU * 8000f64.ln(),
        // F is 6 there, not 2π: ln(6 + 2) + ln(h/w)
        1e-6,
    );
}

#[test]
fn a_mount_adds_vias_and_traces() {
    let m = Mount {
        depth_m: 0.2e-3,
        via_diameter_m: 0.25e-3,
        via_spacing_m: 1.5e-3,
        trace_length_m: 1e-3,
        trace_width_m: 0.5e-3,
    };
    let want = via_pair_inductance(0.2e-3, 0.25e-3, 1.5e-3).unwrap()
        + 1e-3 * microstrip_inductance_per_m(0.5e-3, 0.2e-3).unwrap();
    close(m.inductance_h().unwrap(), want, 1e-12);
    let bare = Mount {
        trace_length_m: 0.0,
        ..m
    };
    assert!(bare.inductance_h().unwrap() < want);
}
