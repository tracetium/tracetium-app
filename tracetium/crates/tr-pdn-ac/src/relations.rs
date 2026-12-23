/// A physical relation used by this crate, for reports and reviews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    pub name: &'static str,
    pub formula: &'static str,
    pub source: &'static str,
    pub validity: &'static str,
}

/// Every relation behind the results, with its source and range of validity.
pub const RELATIONS: &[Relation] = &[
    Relation {
        name: "Target impedance",
        formula: "Z_target = V · ripple / ΔI",
        source: "L. D. Smith, R. E. Anderson, D. W. Forehand, T. J. Pelc, T. Roy, Power distribution system \
                 design methodology and capacitor selection for modern CMOS technology, \
                 IEEE Trans. Advanced Packaging 22(3), 1999",
        validity: "one flat limit up to the frequency where package and die take over; assumes the current step can \
                   have its full size at any frequency, several resonance peaks at the limit can add up",
    },
    Relation {
        name: "Capacitor",
        formula: "Z = ESR + jω(ESL + L_mount) + 1/(jωC)",
        source: "series R-L-C circuit, e.g. L. D. Smith et al., 1999 (above)",
        validity: "ESR, ESL and C constant over frequency; C is the value under DC bias; around and above the series \
                   resonance real parts deviate, because ESR and ESL depend on frequency",
    },
    Relation {
        name: "Parallel resonance of two capacitors",
        formula: "f = 1 / (2π √((L₁ + L₂) · C₁C₂/(C₁ + C₂)))",
        source: "circuit theory: zero loop reactance of the two series R-L-C branches",
        validity: "exact for the loop reactance; close to the maximum of |Z| when ESR is small against √(L/C)",
    },
    Relation {
        name: "Regulator",
        formula: "Z = R_out + jωL_out",
        source: "L. D. Smith et al., 1999 (above), without the slew branch of its four-element model",
        validity: "small signal, below and around the control bandwidth the values were fitted for",
    },
    Relation {
        name: "Rectangular plane pair",
        formula: "Z_ij = Z_s/(ab) ΣΣ ε_m ε_n f_m(i) f_m(j) g_n(i) g_n(j) / (k_mn² + Z_s Y_p)",
        source: "cavity model; M. Xu, H. Wang, T. H. Hubing, Application of the Cavity Model to Lossy Power-Return \
                 Plane Structures in Printed Circuit Boards, IEEE Trans. Advanced Packaging 26(1), 2003, pp. 73-80 \
                 (complex propagation constant from series impedance and shunt admittance); the sum over n is the \
                 Fourier series of cosh",
        validity: "solid rectangular planes, open edges without fringing, separation and vias small against the \
                   wavelength (1/20 is reported), one homogeneous dielectric with constant permittivity and loss",
    },
    Relation {
        name: "Foil impedance",
        formula: "Z_foil = (γ/σ) coth(γt), γ = (1 + j)/δ, δ = √(2/(ωμ₀σ))",
        source: "S. Ramo, J. R. Whinnery, T. Van Duzer, Fields and Waves in Communication Electronics, plane conductor \
                 of finite thickness",
        validity: "smooth copper, field on the dielectric side only; from the sheet resistance 1/(σt) at low frequency \
                   to the skin effect at high frequency",
    },
    Relation {
        name: "Round via as a line source",
        formula: "w = e^(3/2) · r",
        source: "geometric mean distances of a circle (r) and of a straight line (w·e^(-3/2)): E. B. Rosa, The self \
                 and mutual inductances of linear conductors, Bulletin of the Bureau of Standards 4(2), 1908",
        validity: "current spreads evenly around the via: other vias and the plane edge several radii away",
    },
    Relation {
        name: "Via pair of a mount",
        formula: "L = μ₀h/π · arcosh(s/2r)",
        source: "external inductance of the two-wire line, e.g. F. W. Grover, Inductance Calculations, 1946",
        validity: "exact per length for a long pair with skin effect; overestimates vias much shorter than their \
                   spacing, because the end effects are left out",
    },
    Relation {
        name: "Trace of a mount",
        formula: "L' = μ₀/2π · ln(F·h/w + √(1 + (2h/w)²)), F = 6 + (2π - 6) exp(-(30.666·h/w)^0.7528)",
        source: "E. Hammerstad, O. Jensen, Accurate Models for Microstrip Computer-Aided Design, IEEE MTT-S 1980 \
                 (impedance of the air-filled line divided by the speed of light)",
        validity: "better than 0.1 % for w/h < 1000 as a long line; short traces and pads are an approximation",
    },
];
