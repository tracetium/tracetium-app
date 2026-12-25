//! Putting a board on the board its connectors plug into: the place and the turn are checked by where the joined
//! pins end up in the assembly, with [`Transform::apply_mm`], not with the formulas of the module.

use std::collections::BTreeMap;

use tr_model::assembly::{Assembly, Transform, ROTATION_ONE};
use tr_model::assembly_check::BoardFacts;
use tr_model::assembly_mate::{mate, mates_of, Seat, NO_HEIGHT};
use tr_model::our_id::{OurId, SeededIds};
use tr_model::units::{mm, to_mm};
use tr_model::Side;

const T: f64 = 1.6;

struct Rig {
    ids: SeededIds,
    asm: Assembly,
    boards: [OurId; 2],
    seats: [BTreeMap<String, Seat>; 2],
}

impl Rig {
    fn new() -> Rig {
        let mut ids = SeededIds::new(77);
        let mut asm = Assembly::new("Stack", &mut ids).unwrap();
        let boards = ["a", "b"].map(|n| {
            asm.add_board(&mut ids, &format!("{n}.PrjPcb"), &format!("{n}.PcbDoc"))
                .unwrap()
        });
        Rig {
            ids,
            asm,
            boards,
            seats: Default::default(),
        }
    }

    /// A connector on board 0 or 1 with pins 1, 2, 3 … at `at`.
    fn connector(
        &mut self,
        board: usize,
        name: &str,
        side: Side,
        h: f64,
        at: &[[f64; 2]],
    ) -> OurId {
        let names: Vec<String> = (1..=at.len()).map(|n| n.to_string()).collect();
        let pins: Vec<&str> = names.iter().map(String::as_str).collect();
        self.seats[board].insert(
            name.to_string(),
            Seat {
                side,
                through: false,
                height: mm(h),
                pins: names
                    .iter()
                    .cloned()
                    .zip(at.iter().map(|p| p.map(mm)))
                    .collect(),
            },
        );
        self.asm
            .add_connector(&mut self.ids, self.boards[board], name, None, &pins)
            .unwrap()
    }

    fn join(&mut self, a: OurId, b: OurId) {
        self.asm.connect_direct(&mut self.ids, a, b).unwrap();
    }

    fn facts(&self) -> BTreeMap<OurId, Result<BoardFacts, String>> {
        (0..2)
            .map(|i| {
                let f = BoardFacts::default().with_seats(mm(T), self.seats[i].clone());
                (self.boards[i], Ok(f))
            })
            .collect()
    }

    /// Moves board 1 onto board 0.
    fn mate(&self) -> Result<tr_model::assembly_mate::Mated, String> {
        mate(&self.asm, &self.facts(), self.boards[1], self.boards[0])
    }

    /// The largest distance in the plane of board 0 and the distances along its Z of the joined pins `b` → `a`,
    /// taken at the side of each board that carries the connector.
    fn check(&self, to: &Transform, a: &str, b: &str) -> (f64, f64) {
        let fixed = self.asm.board(self.boards[0]).unwrap().transform;
        let (sa, sb) = (&self.seats[0][a], &self.seats[1][b]);
        let z = |s: &Seat| if s.side == Side::Top { T } else { 0.0 };
        let normal = {
            let (p, q) = (fixed.apply_mm([0.0; 3]), fixed.apply_mm([0.0, 0.0, 1.0]));
            [0, 1, 2].map(|k| q[k] - p[k])
        };
        let (mut flat, mut up) = (0f64, 0f64);
        for (name, p) in &sb.pins {
            let q = sa.pins[name];
            let p = to.apply_mm([to_mm(p[0]), to_mm(p[1]), z(sb)]);
            let q = fixed.apply_mm([to_mm(q[0]), to_mm(q[1]), z(sa)]);
            let d = [0, 1, 2].map(|k| p[k] - q[k]);
            up = (0..3).map(|k| d[k] * normal[k]).sum();
            let rest = [0, 1, 2].map(|k| d[k] - up * normal[k]);
            flat = flat.max((rest[0].powi(2) + rest[1].powi(2) + rest[2].powi(2)).sqrt());
        }
        (flat, up)
    }
}

/// Two rows of three pins at 2.54 mm, `at` = pin 1, `quarter` turns, mirrored for a connector seen from behind.
fn rows(at: [f64; 2], quarter: usize, mirror: bool) -> Vec<[f64; 2]> {
    (0..6)
        .map(|i| {
            let (x, y) = ((i / 2) as f64 * 2.54, (i % 2) as f64 * 2.54);
            let y = if mirror { -y } else { y };
            let (x, y) = [(x, y), (-y, x), (-x, -y), (y, -x)][quarter % 4];
            [at[0] + x, at[1] + y]
        })
        .collect()
}

#[test]
fn a_socket_below_goes_on_the_header_above_in_every_quarter_turn() {
    for quarter in 0..4 {
        let mut r = Rig::new();
        let a = r.connector(0, "J1", Side::Top, 2.5, &rows([30.0, 20.0], 0, false));
        let b = r.connector(
            1,
            "P1",
            Side::Bottom,
            8.5,
            &rows([5.0, -7.0], quarter, false),
        );
        r.join(a, b);
        let m = r.mate().unwrap();
        let (flat, up) = r.check(&m.transform, "J1", "P1");
        assert!(
            flat < 1e-6 && (up - 8.5).abs() < 1e-6,
            "{quarter}: {flat} {up}"
        );
        assert_eq!((m.gap, m.gap_known), (mm(8.5), true));
        assert_eq!(m.connectors, [(b, a)]);
        // exact entries, the top side stays up
        assert!(m.transform.check().is_ok());
        assert_eq!(m.transform.rotation[2], [0, 0, ROTATION_ONE]);
        assert!(m
            .transform
            .rotation
            .iter()
            .flatten()
            .all(|v| v % ROTATION_ONE == 0));
    }
}

#[test]
fn connectors_on_the_same_side_put_one_board_upside_down_on_the_other() {
    // both on top: seen from above, the pins of the turned board are mirrored
    for (side, up) in [(Side::Top, 4.0), (Side::Bottom, -4.0)] {
        let mut r = Rig::new();
        let a = r.connector(0, "J1", side, 4.0, &rows([10.0, 10.0], 0, false));
        let b = r.connector(1, "J1", side, 3.0, &rows([50.0, 40.0], 1, true));
        // joined from the moved board's side: the pin map is read the other way round
        r.join(b, a);
        let m = r.mate().unwrap();
        let (flat, got) = r.check(&m.transform, "J1", "J1");
        assert!(flat < 1e-6 && (got - up).abs() < 1e-6, "{flat} {got}");
        assert!(m.transform.check().is_ok());
        assert_eq!(m.transform.rotation[2][2], -ROTATION_ONE);
    }
}

#[test]
fn the_other_board_may_stand_anywhere_and_at_any_angle() {
    let mut r = Rig::new();
    let a = r.connector(0, "J1", Side::Top, 0.0, &rows([10.0, 10.0], 0, false));
    // the socket stands at 30° on its board, its pads 0.2 mm nearer to the middle than the ones of the header
    let turned: Vec<[f64; 2]> = rows([0.0, 0.0], 0, false)
        .into_iter()
        .map(|[x, y]| {
            let y = if y > 0.0 { y - 0.2 } else { y + 0.2 };
            let (s, c) = 30f64.to_radians().sin_cos();
            [c * x - s * y, s * x + c * y]
        })
        .collect();
    let b = r.connector(1, "P1", Side::Bottom, 0.0, &turned);
    r.join(a, b);
    r.asm.board_mut(r.boards[0]).unwrap().transform = Transform {
        origin: [mm(100.0), mm(-40.0), mm(7.0)],
        rotation: Transform::rotation_of_angles([90.0, 0.0, 17.0]).unwrap(),
    };
    let m = r.mate().unwrap();
    let (flat, up) = r.check(&m.transform, "J1", "P1");
    assert!((flat - 0.2).abs() < 1e-3, "{flat}");
    assert!((m.off_mm - 0.2).abs() < 1e-6);
    assert!((up - 10.0).abs() < 1e-3, "{up}");
    assert_eq!((m.gap, m.gap_known), (NO_HEIGHT, false));
    assert!(m.transform.check().is_ok());
}

#[test]
fn every_connection_that_fits_counts_and_a_cable_beside_it_does_not() {
    let mut r = Rig::new();
    let a1 = r.connector(0, "J1", Side::Top, 2.5, &rows([10.0, 10.0], 0, false));
    let a2 = r.connector(
        0,
        "J2",
        Side::Top,
        2.5,
        &[[60.0, 10.0], [60.0, 12.0], [60.0, 14.0]],
    );
    let a3 = r.connector(0, "J3", Side::Top, 2.5, &[[0.0, 0.0], [0.0, 2.0]]);
    let b1 = r.connector(1, "P1", Side::Bottom, 8.0, &rows([0.0, 0.0], 0, false));
    let b2 = r.connector(
        1,
        "P2",
        Side::Bottom,
        9.0,
        &[[50.0, 0.0], [50.0, 2.0], [50.0, 4.0]],
    );
    let b3 = r.connector(1, "P3", Side::Bottom, 20.0, &[[33.0, 0.0], [33.0, 2.0]]);
    for (a, b) in [(a3, b3), (a2, b2), (a1, b1)] {
        r.join(a, b);
    }
    let m = r.mate().unwrap();
    assert_eq!(m.connectors, [(b1, a1), (b2, a2)]);
    assert_eq!(m.gap, mm(9.0));
    assert_eq!(m.transform.origin, [mm(10.0), mm(10.0), mm(T + 9.0)]);
}

#[test]
fn what_does_not_fit_is_refused_in_words() {
    // a cable: the plugs have another pitch
    let mut r = Rig::new();
    let a = r.connector(
        0,
        "J1",
        Side::Top,
        5.0,
        &[[0.0, 0.0], [0.0, 2.0], [0.0, 4.0]],
    );
    let b = r.connector(
        1,
        "P1",
        Side::Top,
        5.0,
        &[[0.0, 0.0], [0.0, 5.0], [0.0, 10.0]],
    );
    r.join(a, b);
    let why = r.mate().unwrap_err();
    assert!(
        why.contains("MB2:P1 and MB1:J1") && why.contains("3.0 mm apart"),
        "{why}"
    );
    // a mirrored pin map of two rows
    let mut r = Rig::new();
    let a = r.connector(0, "J1", Side::Top, 5.0, &rows([0.0, 0.0], 0, false));
    let b = r.connector(1, "P1", Side::Bottom, 5.0, &rows([0.0, 0.0], 0, true));
    r.join(a, b);
    assert!(r.mate().unwrap_err().contains("do not lie over each other"));
    // one pin, no connection, a board that is not read
    let mut r = Rig::new();
    let a = r.connector(0, "J1", Side::Top, 5.0, &[[0.0, 0.0]]);
    let b = r.connector(1, "P1", Side::Bottom, 5.0, &[[0.0, 0.0]]);
    assert!(r
        .mate()
        .unwrap_err()
        .contains("MB2 and MB1 are not connected"));
    r.join(a, b);
    assert!(r.mate().unwrap_err().contains("fewer than two joined pins"));
    let mut facts = r.facts();
    facts.insert(r.boards[0], Err("no file".to_string()));
    let why = mate(&r.asm, &facts, r.boards[1], r.boards[0]).unwrap_err();
    assert_eq!(why, "MB1 is not read: no file");
}

#[test]
fn the_board_with_the_most_joined_pins_comes_first() {
    let mut r = Rig::new();
    let c = r.asm.add_board(&mut r.ids, "c.PrjPcb", "c.PcbDoc").unwrap();
    let a = r.connector(0, "J1", Side::Top, 0.0, &[[0.0, 0.0], [0.0, 2.0]]);
    let b = r.connector(1, "P1", Side::Top, 0.0, &[[0.0, 0.0], [0.0, 2.0]]);
    let b2 = r.connector(1, "P2", Side::Top, 0.0, &rows([0.0, 0.0], 0, false));
    let pins = ["1", "2", "3", "4", "5", "6"];
    let c1 = r
        .asm
        .add_connector(&mut r.ids, c, "X1", None, &pins)
        .unwrap();
    r.join(a, b);
    r.join(b2, c1);
    assert_eq!(mates_of(&r.asm, r.boards[1]), [c, r.boards[0]]);
    assert_eq!(mates_of(&r.asm, r.boards[0]), [r.boards[1]]);
    r.asm.connect_harness(&mut r.ids, a).unwrap();
    assert_eq!(mates_of(&r.asm, r.boards[0]), [r.boards[1]]);
}

#[test]
fn a_through_hole_header_may_point_down_although_its_board_has_it_on_the_top() {
    // the pins of a module's header, seen from above, are the ones of the socket under it: with both parts on the
    // top side as the files have them, only a header soldered in from below fits
    let mut r = Rig::new();
    let a = r.connector(0, "J1", Side::Top, 8.5, &rows([30.0, 20.0], 0, false));
    let b = r.connector(1, "J1", Side::Top, 2.5, &rows([4.0, 6.0], 0, false));
    r.join(a, b);
    assert!(r.mate().is_err(), "surface-mounted: it cannot point down");
    r.seats[1].get_mut("J1").unwrap().through = true;
    let m = r.mate().unwrap();
    assert_eq!(m.transform.origin, [mm(26.0), mm(14.0), mm(T + 8.5)]);
    assert_eq!(m.transform.rotation, Transform::IDENTITY.rotation);
    // with one row of pins both ways fit: what the files say counts
    let mut r = Rig::new();
    let row = [[0.0, 0.0], [2.54, 0.0], [5.08, 0.0]];
    let a = r.connector(0, "J1", Side::Top, 8.5, &row);
    let b = r.connector(1, "J1", Side::Top, 2.5, &row);
    r.join(a, b);
    r.seats[1].get_mut("J1").unwrap().through = true;
    assert_eq!(r.mate().unwrap().transform.rotation[2][2], -ROTATION_ONE);
}

/// A module on two single rows of pins, as most development modules are: the headers go through the board and the
/// file has them on the top side. One row fits either way up; only both rows together say that the module is not
/// upside down.
#[test]
fn two_single_rows_together_say_which_way_up_the_module_is() {
    let row = |x: f64| -> Vec<[f64; 2]> { (0..8).map(|i| [x, i as f64 * 2.54]).collect() };
    let mut r = Rig::new();
    let a1 = r.connector(0, "J1", Side::Top, 8.5, &row(30.0));
    let a2 = r.connector(0, "J2", Side::Top, 8.5, &row(45.24));
    let b1 = r.connector(1, "J1", Side::Top, 2.5, &row(3.0));
    let b2 = r.connector(1, "J2", Side::Top, 2.5, &row(18.24));
    for s in r.seats.iter_mut().flat_map(|s| s.values_mut()) {
        s.through = true;
    }
    r.join(a1, b1);
    // one row alone: the sides of the files
    assert_eq!(r.mate().unwrap().transform.rotation[2][2], -ROTATION_ONE);
    r.join(a2, b2);
    let m = r.mate().unwrap();
    assert_eq!(m.transform.rotation, Transform::IDENTITY.rotation);
    assert_eq!((m.connectors.len(), m.missed.len()), (2, 0));
    for j in ["J1", "J2"] {
        assert!(r.check(&m.transform, j, j).0 < 1e-3, "{j}");
    }
}

/// A connection whose pins cannot lie over each other together with the others is named, not left out silently.
#[test]
fn a_connection_that_does_not_fit_with_the_others_is_named() {
    let row =
        |x: f64, n: usize| -> Vec<[f64; 2]> { (0..n).map(|i| [x, i as f64 * 2.54]).collect() };
    let mut r = Rig::new();
    let a1 = r.connector(0, "J1", Side::Top, 8.5, &row(30.0, 8));
    let a2 = r.connector(0, "J2", Side::Top, 8.5, &row(60.0, 4));
    let b1 = r.connector(1, "J1", Side::Bottom, 2.5, &row(3.0, 8));
    let b2 = r.connector(1, "J2", Side::Bottom, 2.5, &row(18.24, 4));
    r.join(a1, b1);
    r.join(a2, b2);
    let m = r.mate().unwrap();
    assert_eq!((m.connectors, m.missed), (vec![(b1, a1)], vec![(b2, a2)]));
    assert_eq!(m.gone, vec![]);
    // a connector that is not on its board any more is not said to lie somewhere else
    r.seats[1].remove("J2");
    let m = r.mate().unwrap();
    assert_eq!((m.missed, m.gone), (vec![], vec![(b2, a2)]));
}
