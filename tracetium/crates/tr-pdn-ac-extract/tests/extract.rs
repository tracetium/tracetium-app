//! Synthetic boards. Expected areas, distances and inductances are worked out in the tests from the dimensions of the
//! board, not with functions of the crates under test.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use tr_model::{
    mm, Board, BoardBuilder, ComponentId, Contour, CopperKind, Hole, Layer, NetId, PadShape, Point,
    Rect, RegionKind, Shape, Side, StackEntry,
};
use tr_pdn::Material;
use tr_pdn_ac::{Regulator, SweepRange};
use tr_pdn_ac_extract::{
    extract, AcExtractError, AcInput, AcRequest, BoardCapacitor, Connection, Dielectric,
    DielectricValue, Evidence, Finding, NetRole, PartValue, PartValues,
};

const TOP: Layer = Layer::Copper(0);
const GND_LAYER: Layer = Layer::Copper(1);
const VDD_LAYER: Layer = Layer::Copper(2);
const BOTTOM: Layer = Layer::Copper(3);

fn p(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
}

fn close(got: f64, want: f64, rel: f64) {
    assert!((got / want - 1.0).abs() < rel, "got {got}, expected {want}");
}

/// Loop inductance of two parallel round vias: μ₀h/π · arcosh(s/d), written with ln.
fn vias_h(h: f64, d: f64, s: f64) -> f64 {
    let q = s / d;
    4e-7 * h * (q + (q * q - 1.0).sqrt()).ln()
}

/// Trace over a plane per metre (Hammerstad and Jensen, air-filled).
fn trace_h_per_m(w: f64, h: f64) -> f64 {
    let u = w / h;
    let f = 6.0 + (2.0 * PI - 6.0) * f64::exp(-(30.666 / u).powf(0.7528));
    2e-7 * (f / u + (1.0 + (2.0 / u).powi(2)).sqrt()).ln()
}

/// A rail on a 60 × 40 mm board: top, GND (layer 1), VDD (layer 2), bottom.
struct Rail {
    b: BoardBuilder,
    vdd: NetId,
    gnd: NetId,
}

/// Dielectrics of [`Rail`] from the top in mm.
const HEIGHTS: [f64; 3] = [0.2, 0.1, 0.3];

impl Rail {
    /// Board without planes.
    fn bare() -> Rail {
        let mut b = Board::builder(4, mm(1.6));
        b.outline(rect(0.0, 0.0, 60.0, 40.0));
        let mut st = b.board().stackup().clone();
        let mut heights = HEIGHTS.iter();
        for e in &mut st.entries {
            if let StackEntry::Dielectric {
                thickness, dk, df, ..
            } = e
            {
                *thickness = mm(*heights.next().unwrap());
                *dk = 4.2;
                *df = 0.015;
            }
        }
        b.stackup(st);
        let (vdd, gnd) = (b.net("VDD"), b.net("GND"));
        Rail { b, vdd, gnd }
    }

    /// Board with a GND plane of 50 × 30 mm and the VDD plane `vdd`. `vdd_vias` and `gnd_vias` get their clearance
    /// holes of 1 mm in the other plane.
    fn new(vdd: Contour, vdd_vias: &[(f64, f64)], gnd_vias: &[(f64, f64)]) -> Rail {
        let mut r = Rail::bare();
        let open = |at: &[(f64, f64)]| {
            at.iter()
                .map(|(x, y)| Contour::circle(p(*x, *y), mm(0.5)))
                .collect::<Vec<_>>()
        };
        let gnd = Shape {
            outer: rect(5.0, 5.0, 55.0, 35.0),
            holes: open(vdd_vias),
        };
        let vdd = Shape {
            outer: vdd,
            holes: open(gnd_vias),
        };
        r.b.add_region(GND_LAYER, gnd, RegionKind::Copper, Some(r.gnd));
        r.b.add_region(VDD_LAYER, vdd, RegionKind::Copper, Some(r.vdd));
        for v in vdd_vias {
            r.b.add_via(p(v.0, v.1), mm(0.6), mm(0.3), Some(r.vdd));
        }
        for v in gnd_vias {
            r.b.add_via(p(v.0, v.1), mm(0.6), mm(0.3), Some(r.gnd));
        }
        r
    }

    /// A two-pad part at (x, y) with pads of 0.5 × 0.5 mm, 1 mm apart, and tracks of 0.3 mm to vias 1 mm further out:
    /// VDD on the left, GND on the right.
    fn capacitor(&mut self, name: &str, comment: &str, x: f64, y: f64, side: Side) -> ComponentId {
        let c = self.part(name, comment, x, y, side);
        let layer = if side == Side::Top { TOP } else { BOTTOM };
        let (vdd, gnd) = (self.vdd, self.gnd);
        self.b
            .add_track(layer, p(x - 0.5, y), p(x - 1.5, y), mm(0.3), Some(vdd));
        self.b
            .add_track(layer, p(x + 0.5, y), p(x + 1.5, y), mm(0.3), Some(gnd));
        c
    }

    /// The pads of [`Rail::capacitor`] without tracks.
    fn part(&mut self, name: &str, comment: &str, x: f64, y: f64, side: Side) -> ComponentId {
        let c = self.b.add_component(name, "C0402", p(x, y), 0.0, side);
        self.b.component_mut(c).unwrap().comment = comment.into();
        let layer = if side == Side::Top { TOP } else { BOTTOM };
        let sq = || PadShape::rect(mm(0.5), mm(0.5));
        for (pin, dx, net) in [("1", -0.5, self.vdd), ("2", 0.5, self.gnd)] {
            self.b
                .add_smd_pad(Some(c), pin, p(x + dx, y), layer, sq(), Some(net));
        }
        c
    }

    fn request(&self) -> AcRequest {
        AcRequest {
            supply: self.vdd,
            ret: self.gnd,
            load: None,
            regulators: vec![],
            material: Material::annealed_copper(20.0),
            dielectric: Dielectric::default(),
            parts: BTreeMap::new(),
        }
    }

    fn read(&self) -> AcInput {
        extract(self.b.board(), &self.request()).unwrap()
    }
}

fn full() -> Contour {
    rect(5.0, 5.0, 55.0, 35.0)
}

/// Vias of capacitors at the given places, as [`Rail::capacitor`] needs them.
fn vias(at: &[(f64, f64)]) -> [Vec<(f64, f64)>; 2] {
    [-1.5, 1.5].map(|dx| at.iter().map(|(x, y)| (x + dx, *y)).collect())
}

fn rail_at(vdd: Contour, at: &[(f64, f64)]) -> Rail {
    let [v, g] = vias(at);
    Rail::new(vdd, &v, &g)
}

fn codes(i: &AcInput) -> Vec<&str> {
    i.assumptions.iter().map(|a| a.code.as_str()).collect()
}

fn only(i: &AcInput) -> &BoardCapacitor {
    assert_eq!(i.capacitors.len(), 1, "{:?}", i.findings);
    &i.capacitors[0]
}

fn all_values() -> PartValues {
    PartValues {
        c_f: None,
        esr_ohm: Some(0.01),
        esl_h: Some(0.4e-9),
    }
}

#[test]
fn a_clean_pair_gives_its_dimensions_and_a_mount_that_matches_the_hand_calculation() {
    let mut r = rail_at(full(), &[(20.0, 15.0)]);
    r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    let i = r.read();
    let f = &i.plane;
    assert_eq!((f.supply_layer, f.return_layer), (2, 1));
    // 50 × 30 mm without the two clearance holes of 1 mm
    let area = 1500.0 - 2.0 * PI * 0.25;
    close(f.a_m * f.b_m * 1e6, area, 1e-4);
    close(f.a_m / f.b_m, 50.0 / 30.0, 1e-6);
    // the rectangle has the area of the clearance holes less than the plane: that much copper lies outside
    close(f.mismatch, 2.0 * PI * 0.25 / area, 1e-2);
    close(f.separation_m, 0.1e-3, 1e-9);
    close(f.copper_m, 35e-6, 1e-9);
    let pair = f.pair().unwrap();
    close(pair.eps_r, 4.2, 1e-12);
    close(pair.loss_tangent, 0.015, 1e-12);
    close(pair.sigma_s_per_m, 5.8e7, 1e-2);

    // Pads end 0.25 mm from their centre, the vias are 1 mm from it: 0.75 mm of trace per side, 0.3 mm wide, 0.2 mm
    // over the GND plane. The vias are 3 mm apart and 0.2 mm long, drilled with 0.3 mm.
    let c = only(&i);
    let m = c.mount.unwrap();
    close(m.depth_m, 0.2e-3, 1e-9);
    close(m.via_diameter_m, 0.3e-3, 1e-9);
    close(m.via_spacing_m, 3e-3, 1e-9);
    close(m.trace_length_m, 1.5e-3, 1e-6);
    close(m.trace_width_m, 0.3e-3, 1e-9);
    let want = vias_h(0.2e-3, 0.3e-3, 3e-3) + 1.5e-3 * trace_h_per_m(0.3e-3, 0.2e-3);
    close(want, 0.760e-9, 1e-3); // worked out once with a calculator
    close(c.mount_l_h, want, 1e-6);

    // the VDD via crosses the pair: 18.5 - 5 and 15 - 5 mm from the corner
    close(c.port.x_m, 13.5e-3, 1e-3);
    close(c.port.y_m, 10e-3, 1e-3);
    close(c.port.radius_m, 0.15e-3, 1e-9);
    close(c.c_f.unwrap(), 100e-9, 1e-9);
    let value = Evidence::Value {
        text: "100nF".into(),
    };
    assert_eq!(c.evidence, [value, Evidence::Designator]);
    assert_eq!(
        codes(&i),
        [
            "plane-as-rectangle",
            "mount-one-via",
            "hole-size-as-drilled",
            "capacitance-nominal"
        ]
    );
    // ESR and ESL are not on the board and are not invented
    let missing = |value| Finding::MissingValue {
        designator: "C1".into(),
        value,
    };
    assert!(i.findings.contains(&missing(PartValue::Esr)));
    assert!(i.findings.contains(&missing(PartValue::Esl)));
    assert!(c.placed().is_none());
}

#[test]
fn the_result_feeds_the_impedance_calculation() {
    let mut r = Rail::new(
        full(),
        &[(18.5, 15.0), (40.0, 20.0), (10.0, 30.0)],
        &[(21.5, 15.0), (40.0, 22.0), (10.0, 32.0)],
    );
    r.capacitor("C1", "10uF", 20.0, 15.0, Side::Top);
    let one_pad = |r: &mut Rail, name: &str, x: f64, y: f64| {
        let c = r.b.add_component(name, "IC", p(x, y), 0.0, Side::Top);
        let (vdd, gnd) = (r.vdd, r.gnd);
        for (pin, dy, net) in [("7", 0.0, vdd), ("8", 0.2, vdd), ("9", 2.0, gnd)] {
            let sq = PadShape::rect(mm(1.0), mm(0.15));
            r.b.add_smd_pad(Some(c), pin, p(x, y + dy), TOP, sq, Some(net));
        }
        c
    };
    let u1 = one_pad(&mut r, "U1", 40.0, 20.0);
    let u2 = one_pad(&mut r, "U2", 10.0, 30.0);
    let mut q = r.request();
    q.load = Some(u1);
    q.regulators = vec![u2, u2];
    q.parts.insert("C1".into(), all_values());
    let i = extract(r.b.board(), &q).unwrap();
    // both supply pins of the load touch the land of one via
    assert_eq!(i.load.len(), 1);
    assert_eq!(i.load[0].pins, ["7", "8"]);
    close(i.load[0].at_m.0, 40e-3, 1e-9);
    assert_eq!(i.regulators.len(), 1);
    assert_eq!(i.regulators[0].designator, "U2");
    assert!(i.findings.is_empty(), "{:?}", i.findings);

    let pdn = i.pdn(0, vec![]).unwrap();
    assert_eq!(pdn.capacitors.len(), 1);
    let sweep = |pdn: &tr_pdn_ac::Pdn, lo, hi| {
        let range = SweepRange {
            f_min_hz: lo,
            f_max_hz: hi,
            per_decade: 10,
        };
        pdn.sweep(range).unwrap()
    };
    // far below every resonance the rail is the capacitor plus the plane: 10 µF + ε₀·4.2·1.5e-3/1e-4 (0.56 nF)
    let z = sweep(&pdn, 100.0, 200.0).points[0].z;
    close(-z.im, 1.0 / (2.0 * PI * 100.0 * (10e-6 + 0.56e-9)), 1e-3);
    let regulator = tr_pdn_ac::PlacedRegulator {
        regulator: Regulator {
            r_ohm: 0.005,
            l_h: 1e-9,
        },
        port: i.regulators[0].port,
    };
    let z = sweep(&i.pdn(0, vec![regulator]).unwrap(), 100.0, 200.0).points[0].z;
    // plus the way through both planes: 2 · 0.493 mΩ per square · ln(distance / radius) / π without edges = 1.68 mΩ
    // between vias of 0.15 mm radius 31.6 mm apart; the edges raise it, at most to twice that
    let planes = 2.0 / (5.8e7 * 35e-6) * (31.6f64 / 0.15).ln() / PI;
    assert!(z.re > 0.005 + planes && z.re < 0.005 + 2.0 * planes, "{z}");
    assert!(matches!(
        i.pdn(1, vec![]),
        Err(AcExtractError::Incomplete { .. })
    ));
}

#[test]
fn an_l_shaped_plane_becomes_a_rectangle_of_equal_area_and_says_so() {
    // 30 × 30 mm without its upper right quarter of 15 × 15 mm
    let l = Contour::from_points([
        p(5.0, 5.0),
        p(35.0, 5.0),
        p(35.0, 20.0),
        p(20.0, 20.0),
        p(20.0, 35.0),
        p(5.0, 35.0),
    ]);
    let mut r = Rail::new(
        l,
        &[(18.5, 10.0), (28.5, 30.0)],
        &[(21.5, 10.0), (31.5, 30.0)],
    );
    r.capacitor("C1", "100nF", 20.0, 10.0, Side::Top);
    r.capacitor("C2", "100nF", 30.0, 30.0, Side::Top);
    let i = r.read();
    let f = &i.plane;
    // one clearance hole in the GND plane and one in the L; those of C2 lie beside the L
    let clearances = 2.0 * PI * 0.25;
    close(f.a_m * f.b_m * 1e6, 675.0 - clearances, 1e-3);
    close(f.a_m, f.b_m, 1e-9);
    // equal area: side 30·√0.75 = 25.98 mm. Centred on the bounding box it reaches to 32.99 mm, so it covers a
    // square of 12.99 mm of the missing corner: 168.75 of 675 mm². The clearance holes add 1.57 mm².
    close(f.scale, 0.75f64.sqrt(), 2e-3);
    close(f.mismatch, (168.75 + 1.57) / 675.0, 5e-3);
    let a = i
        .assumptions
        .iter()
        .find(|a| a.code == "plane-as-rectangle")
        .unwrap();
    assert!(a.detail.contains("Area error: 25.2 %"), "{}", a.detail);
    // C2 sits over the missing corner: its via meets no facing copper
    assert_eq!(only(&i).designator, "C1");
    assert!(i.findings.iter().any(|f| matches!(
        f,
        Finding::NotConnected { designator, net: NetRole::Supply, why } if designator == "C2"
            && matches!(why, Connection::NoVia | Connection::OffPlane { .. })
    )));
}

#[test]
fn a_capacitor_on_each_side_uses_the_plane_nearest_to_it() {
    let mut r = rail_at(full(), &[(20.0, 15.0), (40.0, 25.0)]);
    r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    r.capacitor("C2", "100nF", 40.0, 25.0, Side::Bottom);
    let i = r.read();
    let [top, bottom] = &i.capacitors[..] else {
        panic!("{:?}", i.findings);
    };
    // from the top the VDD plane is the far one, from the bottom the GND plane
    close(top.port.x_m, 13.5e-3, 2e-3);
    close(bottom.port.x_m, 36.5e-3, 2e-3);
    let l = |h: f64| vias_h(h, 0.3e-3, 3e-3) + 1.5e-3 * trace_h_per_m(0.3e-3, h);
    close(top.mount_l_h, l(0.2e-3), 1e-6);
    close(bottom.mount_l_h, l(0.3e-3), 1e-6);
    close(bottom.mount.unwrap().depth_m, 0.3e-3, 1e-9);
}

#[test]
fn a_missing_dielectric_value_is_named_and_the_caller_can_state_it() {
    let mut r = rail_at(full(), &[(20.0, 15.0)]);
    r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    let mut st = r.b.board().stackup().clone();
    // what the readers store when the file states neither
    for e in &mut st.entries {
        if let StackEntry::Dielectric { name, dk, df, .. } = e {
            if name == "Dielectric 2" {
                (*dk, *df) = (1.0, 0.0);
            }
        }
    }
    r.b.stackup(st);
    let i = r.read();
    for value in [DielectricValue::Permittivity, DielectricValue::LossTangent] {
        assert!(i.findings.contains(&Finding::MissingDielectric {
            layer: "Dielectric 2".into(),
            value
        }));
    }
    assert_eq!((i.plane.eps_r, i.plane.loss_tangent), (None, None));
    assert!(i.plane.pair().is_none());
    assert_eq!(i.capacitors.len(), 1);
    assert!(matches!(
        i.pdn(0, vec![]),
        Err(AcExtractError::Incomplete { .. })
    ));

    let mut q = r.request();
    q.dielectric = Dielectric {
        eps_r: Some(3.9),
        loss_tangent: Some(0.0),
    };
    let i = extract(r.b.board(), &q).unwrap();
    let pair = i.plane.pair().unwrap();
    assert_eq!((pair.eps_r, pair.loss_tangent), (3.9, 0.0));
    let dielectric = |f: &Finding| matches!(f, Finding::MissingDielectric { .. });
    assert!(!i.findings.iter().any(dielectric));
}

#[test]
fn a_missing_dielectric_thickness_is_an_error() {
    let r = rail_at(full(), &[]);
    let mut b = r.b.board().clone();
    let mut st = b.stackup().clone();
    st.entries
        .retain(|e| !matches!(e, StackEntry::Dielectric { name, .. } if name == "Dielectric 2"));
    let mut builder = BoardBuilder::from_board(b);
    builder.stackup(st);
    b = builder.build();
    assert!(matches!(
        extract(&b, &r.request()),
        Err(AcExtractError::Copper(tr_pdn::PdnError::MissingData { .. }))
    ));
}

#[test]
fn nets_without_facing_copper_are_refused() {
    let mut r = Rail::bare();
    r.b.add_fill(GND_LAYER, p(5.0, 5.0), p(25.0, 35.0), 0.0, Some(r.gnd));
    r.b.add_fill(VDD_LAYER, p(30.0, 5.0), p(55.0, 35.0), 0.0, Some(r.vdd));
    let e = extract(r.b.board(), &r.request()).unwrap_err();
    assert_eq!(
        e.to_string(),
        "no copper of VDD faces copper of GND: there is no plane pair"
    );
    let mut q = r.request();
    q.ret = q.supply;
    assert_eq!(extract(r.b.board(), &q), Err(AcExtractError::SameNet));
}

#[test]
fn the_pair_is_the_piece_with_the_most_capacitance_and_the_rest_is_listed() {
    let mut r = rail_at(rect(5.0, 5.0, 25.0, 35.0), &[]);
    // a second VDD area on the same layer and one on the bottom
    r.b.add_fill(VDD_LAYER, p(30.0, 5.0), p(40.0, 15.0), 0.0, Some(r.vdd));
    r.b.add_fill(BOTTOM, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(r.vdd));
    let i = r.read();
    // 600 mm² / 0.1 mm is more than 900 mm² / 0.435 mm
    close(i.plane.a_m * i.plane.b_m, 600e-6, 1e-6);
    let pairs = i
        .findings
        .iter()
        .find_map(|f| match f {
            Finding::OtherFacingCopper { pairs } => Some(pairs),
            _ => None,
        })
        .unwrap();
    assert_eq!(pairs.len(), 2);
    assert_eq!((pairs[0].0, pairs[0].1), (2, 1));
    close(pairs[0].2, 100e-6, 1e-6);
    // the bottom faces the GND plane only where no VDD copper of layer 2 lies between
    assert_eq!((pairs[1].0, pairs[1].1), (3, 1));
    close(pairs[1].2, 800e-6, 1e-6);
}

#[test]
fn foreign_copper_between_the_planes_shields_them() {
    let mut r = Rail::bare();
    let other = r.b.net("3V3");
    r.b.add_fill(TOP, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(r.vdd));
    r.b.add_fill(VDD_LAYER, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(r.gnd));
    let i = r.read();
    close(i.plane.a_m * i.plane.b_m, 1500e-6, 1e-6);
    // 0.2 + 0.035 + 0.1 mm
    close(i.plane.separation_m, 0.335e-3, 1e-6);
    assert!(codes(&i).contains(&"copper-between-planes"));

    r.b.add_fill(GND_LAYER, p(5.0, 5.0), p(35.0, 35.0), 0.0, Some(other));
    let i = r.read();
    close(i.plane.a_m * i.plane.b_m, 600e-6, 1e-6);
}

#[test]
fn dielectrics_in_series_combine_by_their_capacitances() {
    let mut r = Rail::bare();
    r.b.add_fill(TOP, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(r.vdd));
    r.b.add_fill(VDD_LAYER, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(r.gnd));
    let mut st = r.b.board().stackup().clone();
    let mut values = [(4.0, 0.02), (3.0, 0.005), (9.0, 0.9)].into_iter();
    for e in &mut st.entries {
        if let StackEntry::Dielectric { dk, df, .. } = e {
            (*dk, *df) = values.next().unwrap();
        }
    }
    r.b.stackup(st);
    let i = r.read();
    // 0.2 mm of 4.0 and 0.1 mm of 3.0: 0.3 / (0.05 + 0.03333) = 3.6; losses 0.6 · 0.02 + 0.4 · 0.005
    close(i.plane.eps_r.unwrap(), 3.6, 1e-9);
    close(i.plane.loss_tangent.unwrap(), 0.014, 1e-9);
}

#[test]
fn negative_plane_layers_are_planes_too() {
    let mut r = Rail::bare();
    let mut st = r.b.board().stackup().clone();
    for e in &mut st.entries {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            thickness,
            ..
        } = e
        {
            if *index == 1 || *index == 2 {
                *kind = CopperKind::Plane;
                *plane_net = Some(if *index == 1 { "GND" } else { "VDD" }.into());
            }
            if *index == 1 {
                *thickness = mm(0.07);
            }
        }
    }
    r.b.stackup(st);
    r.b.add_via(p(18.5, 15.0), mm(0.6), mm(0.3), Some(r.vdd));
    r.b.add_via(p(21.5, 15.0), mm(0.6), mm(0.3), Some(r.gnd));
    r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    let i = r.read();
    assert_eq!((i.plane.supply_layer, i.plane.return_layer), (2, 1));
    // the board less a pull-back of 0.508 mm on every side
    close(i.plane.a_m, 58.984e-3, 2e-3);
    // 35 and 70 µm in parallel paths of the loop: 2 · 35 · 70 / 105
    close(i.plane.copper_m, 46.667e-6, 1e-4);
    assert!(codes(&i).contains(&"plane-copper-thickness"));
    let want = vias_h(0.2e-3, 0.3e-3, 3e-3) + 1.5e-3 * trace_h_per_m(0.3e-3, 0.2e-3);
    close(only(&i).mount_l_h, want, 1e-6);
}

#[test]
fn every_trace_piece_counts_with_its_length_and_width() {
    let mut r = Rail::new(full(), &[(16.0, 18.0)], &[(21.5, 15.0)]);
    r.part("C1", "100nF", 20.0, 15.0, Side::Top);
    let (vdd, gnd) = (r.vdd, r.gnd);
    // VDD: 1.5 mm straight, a quarter circle of 1 mm radius, 2 mm up; the last piece meets the middle of a longer track
    r.b.add_track(TOP, p(19.5, 15.0), p(18.0, 15.0), mm(0.2), Some(vdd));
    r.b.add_arc(
        TOP,
        p(18.0, 16.0),
        mm(1.0),
        180.0,
        270.0,
        mm(0.2),
        Some(vdd),
    );
    r.b.add_track(TOP, p(17.0, 16.0), p(17.0, 18.0), mm(0.4), Some(vdd));
    r.b.add_track(TOP, p(22.0, 18.0), p(16.0, 18.0), mm(0.4), Some(vdd));
    // a detour to the same via that is longer
    r.b.add_track(TOP, p(18.0, 15.0), p(12.0, 15.0), mm(0.2), Some(vdd));
    r.b.add_track(TOP, p(12.0, 15.0), p(16.0, 18.0), mm(0.2), Some(vdd));
    r.b.add_track(TOP, p(20.5, 15.0), p(21.5, 15.0), mm(0.3), Some(gnd));
    let i = r.read();
    let m = only(&i).mount.unwrap();
    let thin = 1.25e-3 + PI / 2.0 * 1e-3;
    let wide = 3e-3;
    close(m.trace_length_m, thin + wide + 0.75e-3, 1e-3);
    let h = 0.2e-3;
    let spacing = (5.5f64.powi(2) + 9.0).sqrt() * 1e-3;
    let want = vias_h(h, 0.3e-3, spacing)
        + thin * trace_h_per_m(0.2e-3, h)
        + wide * trace_h_per_m(0.4e-3, h)
        + 0.75e-3 * trace_h_per_m(0.3e-3, h);
    close(only(&i).mount_l_h, want, 1e-3);
    assert!(m.trace_width_m > 0.2e-3 && m.trace_width_m < 0.4e-3);
}

#[test]
fn vias_in_the_pads_have_no_trace() {
    let mut r = Rail::new(full(), &[(19.5, 15.0)], &[(20.6, 15.0)]);
    r.part("C1", "100nF", 20.0, 15.0, Side::Top);
    let i = r.read();
    let m = only(&i).mount.unwrap();
    assert_eq!(m.trace_length_m, 0.0);
    close(only(&i).mount_l_h, vias_h(0.2e-3, 0.3e-3, 1.1e-3), 1e-6);
}

#[test]
fn a_through_hole_capacitor_is_its_own_via_pair() {
    let mut r = Rail::new(full(), &[], &[]);
    let c =
        r.b.add_component("C1", "RADIAL", p(20.0, 15.0), 0.0, Side::Top);
    r.b.component_mut(c).unwrap().comment = "470uF".into();
    for (pin, x, net) in [("1", 17.5, r.vdd), ("2", 22.5, r.gnd)] {
        let (shape, hole) = (PadShape::round(mm(1.6)), Hole::round(mm(0.8), true));
        r.b.add_th_pad(Some(c), pin, p(x, 15.0), shape, hole, Some(net));
    }
    let i = r.read();
    close(only(&i).mount_l_h, vias_h(0.2e-3, 0.8e-3, 5e-3), 1e-6);
    close(only(&i).port.radius_m, 0.4e-3, 1e-9);
}

#[test]
fn copper_areas_between_pad_and_via_count_as_a_trace_as_wide_as_the_pad() {
    let [v, g] = vias(&[(20.0, 15.0)]);
    let mut r = Rail::new(full(), &v, &g);
    r.part("C1", "100nF", 20.0, 15.0, Side::Top);
    r.b.add_fill(TOP, p(17.0, 13.0), p(19.9, 17.0), 0.0, Some(r.vdd));
    r.b.add_fill(TOP, p(20.1, 13.0), p(23.0, 17.0), 0.0, Some(r.gnd));
    let i = r.read();
    let want = vias_h(0.2e-3, 0.3e-3, 3e-3) + 1.5e-3 * trace_h_per_m(0.5e-3, 0.2e-3);
    close(only(&i).mount_l_h, want, 1e-4);
    assert!(codes(&i).contains(&"mount-through-area"));
}

#[test]
fn on_a_two_layer_board_only_the_trace_of_the_other_net_counts() {
    let mut b = Board::builder(2, mm(1.0));
    b.outline(rect(0.0, 0.0, 60.0, 40.0));
    let (vdd, gnd) = (b.net("VDD"), b.net("GND"));
    let mut r = Rail { b, vdd, gnd };
    let open = |x0, x1| rect(x0, 14.0, x1, 16.0);
    r.b.add_region(
        TOP,
        Shape {
            outer: full(),
            holes: vec![open(20.1, 22.5)],
        },
        RegionKind::Copper,
        Some(vdd),
    );
    r.b.add_fill(GND_LAYER, p(5.0, 5.0), p(55.0, 35.0), 0.0, Some(gnd));
    r.part("C1", "100nF", 20.0, 15.0, Side::Top);
    r.b.add_track(TOP, p(20.5, 15.0), p(21.5, 15.0), mm(0.3), Some(gnd));
    r.b.add_via(p(21.5, 15.0), mm(0.6), mm(0.3), Some(gnd));
    let i = r.read();
    let c = only(&i);
    assert_eq!(c.mount, None);
    // 1 mm board less two copper layers of 35 µm
    close(c.mount_l_h, 0.75e-3 * trace_h_per_m(0.3e-3, 0.93e-3), 1e-6);
    close(c.port.x_m, 16.5e-3, 2e-3);
    let codes = codes(&i);
    assert!(codes.contains(&"mount-on-plane-layer"));
    // this stack-up is the one every new board has
    assert!(codes.contains(&"stack-up-is-the-default"));
}

#[test]
fn a_part_is_a_capacitor_only_with_more_than_its_designator() {
    let at: Vec<(f64, f64)> = (0..8).map(|i| (10.0 + 5.0 * f64::from(i), 15.0)).collect();
    let mut r = rail_at(full(), &at);
    let mut add = |i: usize, name: &str, comment: &str| {
        r.capacitor(name, comment, at[i].0, at[i].1, Side::Top)
    };
    add(0, "C1", "104");
    add(1, "K2", "22 uF 6.3V");
    add(2, "D3", "1N4148");
    add(3, "R4", "10k");
    add(4, "C5", "4u7");
    let described = add(5, "C6", "part 77");
    let by_parameter = add(6, "C7", "=Value");
    add(7, "C8", "?");
    let c = r.b.component_mut(described).unwrap();
    c.parameters
        .insert("Description".into(), "CAP CER 0402".into());
    let c = r.b.component_mut(by_parameter).unwrap();
    c.user_parameters = Some(vec![
        ("value".into(), "1 µF".into()),
        ("ESR".into(), "8 mOhm".into()),
        ("ESL".into(), "0.3nH".into()),
    ]);
    let mut q = r.request();
    q.parts.insert(
        "C8".into(),
        PartValues {
            c_f: Some(2e-6),
            ..all_values()
        },
    );
    q.parts.insert("C99".into(), all_values());
    let i = extract(r.b.board(), &q).unwrap();
    let names: Vec<&str> = i.capacitors.iter().map(|c| c.designator.as_str()).collect();
    assert_eq!(names, ["C5", "C6", "C7", "C8", "K2"]);
    let values: Vec<Option<f64>> = i.capacitors.iter().map(|c| c.c_f).collect();
    assert_eq!(values[1], None);
    for (got, want) in [(0, 4.7e-6), (2, 1e-6), (3, 2e-6), (4, 22e-6)] {
        close(values[got].unwrap(), want, 1e-9);
    }
    assert_eq!(i.capacitors[3].evidence[0], Evidence::Stated);
    let c7 = i.capacitors[2].placed().unwrap();
    close(c7.part.esr_ohm, 0.008, 1e-9);
    close(c7.part.esl_h, 0.3e-9, 1e-9);
    assert!(i.findings.contains(&Finding::MaybeCapacitor {
        designator: "C1".into(),
        text: "104".into()
    }));
    assert!(i.findings.contains(&Finding::MissingValue {
        designator: "C6".into(),
        value: PartValue::Capacitance
    }));
    assert!(i.findings.contains(&Finding::UnusedValues {
        designator: "C99".into()
    }));
}

#[test]
fn different_values_of_one_part_are_a_finding_not_a_choice() {
    let mut r = rail_at(full(), &[(20.0, 15.0)]);
    let c = r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    let c = r.b.component_mut(c).unwrap();
    c.parameters.insert("Value".into(), "0.1 uF".into());
    close(only(&r.read()).c_f.unwrap(), 100e-9, 1e-9);
    let id = r.read().capacitors[0].component;
    let c = r.b.component_mut(id).unwrap();
    c.parameters.insert("Value".into(), "1uF".into());
    let i = r.read();
    assert_eq!(only(&i).c_f, None);
    assert!(i.findings.contains(&Finding::ConflictingValue {
        designator: "C1".into(),
        value: PartValue::Capacitance,
        texts: vec!["100nF".into(), "1uF".into()],
    }));
}

#[test]
fn a_place_marked_as_not_fitted_is_a_free_site() {
    let mut r = rail_at(full(), &[(20.0, 15.0)]);
    r.capacitor("C1", "100nF DNP", 20.0, 15.0, Side::Top);
    let i = r.read();
    assert!(!only(&i).fitted);
    assert!(only(&i).placed().is_none());
    assert_eq!(
        i.findings,
        [Finding::NotFitted {
            designator: "C1".into()
        }]
    );
    let sites = i.sites();
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].mount_l_h, only(&i).mount_l_h);
}

#[test]
fn parts_without_a_usable_connection_are_reported() {
    let mut r = Rail::new(
        full(),
        &[(18.5, 15.0), (28.5, 15.0), (39.9, 25.0)],
        &[(21.5, 15.0), (40.1, 25.0)],
    );
    r.capacitor("C1", "100nF", 20.0, 15.0, Side::Top);
    // no GND via at its track
    r.capacitor("C2", "100nF", 30.0, 15.0, Side::Top);
    // both vias at the same place
    let c3 = r.part("C3", "100nF", 40.0, 25.0, Side::Top);
    // a third net
    let c4 = r.capacitor("C4", "100nF", 20.0, 15.0, Side::Top);
    let sig = r.b.net("SIG");
    let dot = PadShape::round(mm(0.2));
    r.b.add_smd_pad(Some(c4), "3", p(20.0, 20.0), TOP, dot, Some(sig));
    let i = r.read();
    assert_eq!(only(&i).designator, "C1");
    assert!(i.findings.contains(&Finding::NotConnected {
        designator: "C2".into(),
        net: NetRole::Return,
        why: Connection::NoVia
    }));
    assert!(i.findings.iter().any(|f| matches!(
        f,
        Finding::NotConnected { designator, why: Connection::ViasOverlap { .. }, .. } if designator == "C3"
    )));
    assert!(i.findings.contains(&Finding::MoreThanTwoNets {
        designator: "C4".into()
    }));
    // a load without a pad on the return net and one that is not on the board
    let u = r.b.add_component("U1", "IC", p(18.5, 15.0), 0.0, Side::Top);
    let dot = PadShape::round(mm(0.2));
    let at = p(18.5, 15.0);
    r.b.add_smd_pad(Some(u), "1", at, TOP, dot, Some(r.vdd));
    let mut q = r.request();
    q.load = Some(u);
    let i = extract(r.b.board(), &q).unwrap();
    assert_eq!(i.load.len(), 1);
    assert!(i.findings.contains(&Finding::NotConnected {
        designator: "U1".into(),
        net: NetRole::Return,
        why: Connection::NoPad
    }));
    r.b.remove(c3);
    q.load = Some(c3);
    assert!(matches!(
        extract(r.b.board(), &q),
        Err(AcExtractError::UnknownComponent { .. })
    ));
}

/// A load whose supply pad sits in its via while the pad on the net of the nearer plane is open.
#[test]
fn a_load_with_an_open_pad_on_the_nearer_plane_is_reported() {
    let dot = || PadShape::round(mm(0.2));
    for connected in [false, true] {
        let mut r = Rail::new(full(), &[(20.0, 15.0)], &[(25.0, 15.0)]);
        let u = r.b.add_component("U1", "IC", p(20.0, 15.0), 0.0, Side::Top);
        let (vdd, gnd) = (r.vdd, r.gnd);
        for (pin, x, net) in [("1", 20.0, vdd), ("2", 22.0, gnd), ("3", 23.0, gnd)] {
            r.b.add_smd_pad(Some(u), pin, p(x, 15.0), TOP, dot(), Some(net));
        }
        if connected {
            // one of the two pads is enough
            r.b.add_track(TOP, p(23.0, 15.0), p(25.0, 15.0), mm(0.2), Some(gnd));
        }
        let mut q = r.request();
        q.load = Some(u);
        let i = extract(r.b.board(), &q).unwrap();
        assert_eq!(i.load.len(), 1);
        let open = i.findings.contains(&Finding::NotConnected {
            designator: "U1".into(),
            net: NetRole::Return,
            why: Connection::NoVia,
        });
        assert_eq!(open, !connected, "{:?}", i.findings);
        assert!(codes(&i).contains(&"load-connection-not-included"));
    }
}

/// Six layers, the pair on layers 3 and 4: the two layers above it are named for a capacitor on top, none for one at
/// the bottom, which sits directly over its plane.
#[test]
fn copper_layers_above_the_pair_are_named() {
    let mut b = Board::builder(6, mm(1.6));
    b.outline(rect(0.0, 0.0, 60.0, 40.0));
    let (vdd, gnd) = (b.net("VDD"), b.net("GND"));
    let mut r = Rail { b, vdd, gnd };
    let plane = |holes: [f64; 2]| Shape {
        outer: full(),
        holes: holes
            .iter()
            .map(|x| Contour::circle(p(*x, 15.0), mm(0.5)))
            .collect(),
    };
    for (layer, net, holes) in [(3, gnd, [18.5, 38.5]), (4, vdd, [21.5, 41.5])] {
        r.b.add_region(
            Layer::Copper(layer),
            plane(holes),
            RegionKind::Copper,
            Some(net),
        );
    }
    for (x, net) in [(18.5, vdd), (21.5, gnd), (38.5, vdd), (41.5, gnd)] {
        r.b.add_via(p(x, 15.0), mm(0.6), mm(0.3), Some(net));
    }
    let said = |r: &Rail| {
        let i = r.read();
        assert_eq!(i.capacitors.len(), 1, "{:?}", i.findings);
        i.assumptions
            .into_iter()
            .find(|a| a.code == "copper-above-planes")
            .map(|a| a.detail)
    };
    let c =
        r.b.add_component("C1", "C0402", p(40.0, 15.0), 0.0, Side::Bottom);
    r.b.component_mut(c).unwrap().comment = "100nF".into();
    for (pin, x, net) in [("1", 38.5, vdd), ("2", 41.5, gnd)] {
        let sq = PadShape::rect(mm(0.5), mm(0.5));
        r.b.add_smd_pad(Some(c), pin, p(x, 15.0), Layer::Copper(5), sq, Some(net));
    }
    assert_eq!(said(&r), None);
    r.b.remove(c);
    r.capacitor("C2", "100nF", 20.0, 15.0, Side::Top);
    let text = said(&r).unwrap();
    assert!(
        text.contains("on layer 0") && text.contains("layers 1, 2."),
        "{text}"
    );
}

#[test]
fn a_via_at_the_edge_of_the_plane_is_moved_onto_the_rectangle() {
    let mut r = rail_at(full(), &[(6.7, 15.0)]);
    r.capacitor("C1", "100nF", 6.7, 15.0, Side::Top);
    let mut q = r.request();
    q.parts.insert("C1".into(), all_values());
    let i = extract(r.b.board(), &q).unwrap();
    // the via is 0.2 mm from the edge, its line source needs 0.15 · e^1.5 / 2 = 0.336 mm
    close(only(&i).port.x_m, 0.3361e-3, 1e-3);
    let moved = i
        .assumptions
        .iter()
        .find(|a| a.code == "port-moved-from-edge")
        .unwrap();
    assert!(moved.detail.contains("0.14 mm"), "{}", moved.detail);
}

#[test]
fn values_out_of_range_are_refused() {
    let r = rail_at(full(), &[]);
    let refused = |change: &dyn Fn(&mut AcRequest)| {
        let mut q = r.request();
        change(&mut q);
        matches!(
            extract(r.b.board(), &q),
            Err(AcExtractError::InvalidInput { .. })
        )
    };
    assert!(refused(&|q| q.dielectric.eps_r = Some(0.5)));
    assert!(refused(&|q| q.dielectric.loss_tangent = Some(f64::NAN)));
    assert!(refused(&|q| {
        let esr = PartValues {
            esr_ohm: Some(0.0),
            ..PartValues::default()
        };
        q.parts.insert("C1".into(), esr);
    }));
}

#[test]
fn the_same_board_gives_the_same_result() {
    let make = || {
        let at: Vec<(f64, f64)> = (0..6).map(|i| (10.0 + 6.0 * f64::from(i), 15.0)).collect();
        let mut r = rail_at(full(), &at);
        for (i, (x, y)) in at.iter().enumerate() {
            r.capacitor(&format!("C{i}"), "100nF", *x, *y, Side::Top);
        }
        format!("{:?}", r.read())
    };
    assert_eq!(make(), make());
}
