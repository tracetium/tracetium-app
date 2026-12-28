use crate::{cap, port};
use tr_pdn_ac::*;

fn parts() -> Vec<Capacitor> {
    vec![
        cap("100 nF", 80e-9, 20e-3, 0.3e-9),
        cap("1 uF", 0.7e-6, 8e-3, 0.35e-9),
        cap("10 uF", 6e-6, 4e-3, 0.5e-9),
        cap("100 uF", 70e-6, 3e-3, 1.2e-9),
    ]
}

/// 1.2 V rail on a 100 × 80 mm board, load in the middle, 16 sites in two rings around it.
fn board(target_ohm: f64, f_max_hz: f64) -> DesignInput {
    let ring = |r: f64, turn: f64| {
        (0..8).map(move |i| {
            let phi = (f64::from(i) + turn) * std::f64::consts::FRAC_PI_4;
            port(0.05 + r * phi.cos(), 0.04 + r * phi.sin())
        })
    };
    DesignInput {
        pdn: Pdn {
            spreading: Spreading::Planes(PlanePair {
                a_m: 0.1,
                b_m: 0.08,
                separation_m: 1e-4,
                eps_r: 4.3,
                loss_tangent: 0.02,
                copper_m: 35e-6,
                sigma_s_per_m: 5.8e7,
            }),
            observe: port(0.05, 0.04),
            regulators: vec![PlacedRegulator {
                regulator: Regulator {
                    r_ohm: 1e-3,
                    l_h: 15e-9,
                },
                port: port(0.01, 0.01),
            }],
            capacitors: Vec::new(),
        },
        target_ohm,
        range: SweepRange {
            f_min_hz: 1e3,
            f_max_hz,
            per_decade: 30,
        },
        parts: parts(),
        sites: ring(8e-3, 0.0)
            .chain(ring(14e-3, 0.5))
            .enumerate()
            .map(|(i, port)| Site {
                name: format!("S{i}"),
                port,
                mount_l_h: 0.5e-9,
            })
            .collect(),
        max_added: 16,
    }
}

#[test]
fn the_proposal_meets_the_target_and_explains_every_part() {
    let input = board(0.03, 2e7);
    let d = design(&input).unwrap();
    assert!(d.before.worst().z.norm() > input.target_ohm);
    assert!(d.met, "{:?}", d.after.worst());
    assert!(!d.added.is_empty() && d.added.len() <= 16);
    assert_eq!(d.count_per_part.iter().sum::<usize>(), d.added.len());
    let mut sites: Vec<_> = d.added.iter().map(|s| s.site).collect();
    sites.sort_unstable();
    sites.dedup();
    assert_eq!(sites.len(), d.added.len(), "one capacitor per site");
    let text = d.added[0].to_string();
    assert!(text.contains("x the target at"), "{text}");

    // the verdict holds in an independent, much finer sweep of the proposed rail
    let mut rail = input.pdn.clone();
    rail.capacitors
        .extend(d.added.iter().map(|s| PlacedCapacitor {
            part: input.parts[s.part].clone(),
            port: input.sites[s.site].port,
            mount_l_h: input.sites[s.site].mount_l_h,
        }));
    let fine = rail
        .sweep(SweepRange {
            per_decade: 400,
            ..input.range
        })
        .unwrap();
    assert!(fine.worst().z.norm() <= input.target_ohm * 1.001);

    // no capacitor is superfluous
    for i in 0..rail.capacitors.len() {
        let mut fewer = rail.clone();
        fewer.capacitors.remove(i);
        let worst = fewer.sweep(input.range).unwrap().worst().z.norm();
        assert!(worst > input.target_ohm, "capacitor {i} is not needed");
    }
}

#[test]
fn the_same_input_gives_the_same_proposal() {
    let input = board(0.03, 2e7);
    assert_eq!(design(&input).unwrap(), design(&input).unwrap());
}

#[test]
fn an_unreachable_target_is_not_claimed_and_the_connection_limit_is_named() {
    let input = board(0.01, 3e8);
    let d = design(&input).unwrap();
    assert!(!d.met);
    let limit = d
        .connection_limit_hz
        .expect("the connections limit the rail");
    assert!((1e7..3e8).contains(&limit), "{limit}");
}

#[test]
fn a_rail_that_already_meets_the_target_gets_no_capacitor() {
    let mut input = board(10.0, 1e6);
    input.pdn.spreading = Spreading::Lumped { c_f: 0.0 };
    let d = design(&input).unwrap();
    assert!(d.met && d.added.is_empty() && d.removed.is_empty());
    assert_eq!(d.before, d.after);
}

#[test]
fn a_lumped_rail_is_designed_by_count_alone() {
    let mut input = board(0.03, 1e7);
    input.pdn.spreading = Spreading::Lumped { c_f: 0.0 };
    let d = design(&input).unwrap();
    assert!(d.met, "{:?}", d.after.worst());
}

#[test]
fn an_empty_choice_is_an_error() {
    let mut input = board(0.03, 1e7);
    input.parts.clear();
    assert_eq!(
        design(&input),
        Err(PdnAcError::NothingToChoose { what: "part" })
    );
}

#[test]
fn a_coarse_grid_does_not_change_the_proposal() {
    // 10 points per decade are raised to the 30 of `board`, so both give the same proposal
    let fine = board(0.05, 3e7);
    let mut coarse = fine.clone();
    coarse.range.per_decade = 10;
    let d = design(&coarse).unwrap();
    assert!(d.met, "{:?}", d.after.worst());
    assert_eq!(d, design(&fine).unwrap());
}

/// Told to stop at any moment it gives nothing; not told to, the proposal of the plain call.
#[test]
fn a_design_stops_when_it_is_told_to() {
    let input = board(0.05, 20e6);
    let asked = std::cell::Cell::new(0_usize);
    let after = |most: usize| {
        asked.set(0);
        design_unless(&input, &|| {
            asked.set(asked.get() + 1);
            asked.get() > most
        })
        .unwrap()
    };
    assert_eq!(after(usize::MAX).unwrap(), design(&input).unwrap());
    let all = asked.get();
    for most in [0, all / 3, all / 2, all - 1] {
        assert!(after(most).is_none(), "{most} of {all}");
        assert!(
            asked.get() < most + 200,
            "it went on for {} questions",
            asked.get()
        );
    }
}
