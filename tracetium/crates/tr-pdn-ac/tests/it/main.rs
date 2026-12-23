mod design;
mod lumped;
mod mount;
mod planes;

use tr_pdn_ac::{Capacitor, Port};

pub fn cap(name: &str, c_f: f64, esr_ohm: f64, esl_h: f64) -> Capacitor {
    Capacitor {
        name: name.to_string(),
        c_f,
        esr_ohm,
        esl_h,
    }
}

pub fn port(x_m: f64, y_m: f64) -> Port {
    Port {
        x_m,
        y_m,
        radius_m: 0.15e-3,
    }
}

#[track_caller]
pub fn close(got: f64, want: f64, rel: f64) {
    assert!(
        ((got - want) / want).abs() <= rel,
        "got {got}, want {want} within {rel}"
    );
}
