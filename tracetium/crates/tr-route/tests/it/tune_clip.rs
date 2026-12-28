//! Length tuning against the target: exact with the clip on, a filled stretch with the clip off. The numbers of the
//! measured case are from the reference tool (a 10 mil track, gap 7.874 mil, amplitude 80 mil, arcs).
use tr_model::units::{mil, to_mil};
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::tune::{ChainTune, MeanderSettings, MeanderStyle, TuneSession, TuneStatus};
use tr_route::world::World;

const NET: NetId = NetId(7);

fn track(a: Pt, b: Pt, net: NetId) -> Item {
    Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: mil(10.0),
            layer: 0,
        },
        locked: false,
    }
}

fn at(x: f64, y: f64) -> Pt {
    Pt::new(mil(x), mil(y))
}

fn settings() -> MeanderSettings {
    MeanderSettings {
        max_amplitude: mil(80.0),
        spacing: mil(17.874),
        min_amplitude: mil(17.874),
        chamfer: mil(17.874) / 2,
        arcs: true,
        ..MeanderSettings::for_track(mil(10.0), mil(7.874))
    }
}

struct Board {
    w: World,
    clearance: ConstClearance,
}

impl Board {
    fn new(path: &[Pt], walls: &[(Pt, Pt)]) -> Board {
        let mut w = World::new(mil(50.0));
        for s in path.windows(2) {
            w.insert(track(s[0], s[1], NET));
        }
        for (a, b) in walls {
            w.insert(track(*a, *b, NetId(9)));
        }
        Board {
            w,
            clearance: ConstClearance(mil(7.874)),
        }
    }

    /// Pick at `from`, cursor at `to`, target in mil.
    fn tune(&self, from: Pt, to: Pt, target: f64, clip: bool, s: MeanderSettings) -> ChainTune {
        let mut t = TuneSession::new(&self.w, &self.clearance, s, mil(target) as f64);
        t.clip_to_target = clip;
        let id = self.w.iter().find(|i| i.net == NET).unwrap().id;
        t.start(id, from).unwrap();
        t.update(to).unwrap();
        t.settle().unwrap().clone()
    }

    fn assert_clear(&self, t: &ChainTune) {
        let mut others = World::new(mil(50.0));
        for i in self.w.iter().filter(|i| i.net != NET) {
            others.insert(i.clone());
        }
        for i in &t.added {
            assert!(others.colliding(i, &self.clearance).is_empty(), "{i:?}");
        }
    }
}

fn mils(t: &ChainTune) -> f64 {
    t.result.length / mil(1.0) as f64
}

/// The measured track: full half-waves add 152.328 mil each, thirteen of them and one of 56.351 mil make 6100 mil; the
/// tool cannot take the last 5.031 mil to 6000. Our bumps share the length, so both targets are met.
#[test]
fn both_measured_targets_are_reached() {
    let base = 6100.0 - 13.0 * 152.328 - (152.328 - 2.0 * (80.0 - 56.351));
    let b = Board::new(&[at(0.0, 0.0), at(base, 0.0)], &[]);
    let s = settings();
    for target in [6100.0, 6000.0] {
        let t = b.tune(at(200.0, 0.0), at(3500.0, 0.0), target, true, s);
        assert_eq!(t.result.status, TuneStatus::Reached, "{target}");
        assert!((mils(&t) - target).abs() < 0.01, "{target}: {}", mils(&t));
        let top = t
            .result
            .path
            .iter()
            .map(|p| to_mil(p.y))
            .fold(0.0, f64::max);
        assert!(top <= 80.01, "{top}");
    }
}

#[test]
fn without_the_clip_the_pattern_fills_the_stretch_and_goes_past_the_target() {
    let b = Board::new(&[at(0.0, 0.0), at(4000.0, 0.0)], &[]);
    let s = settings();
    let mut last = 4000.0;
    for x in [600.0, 1200.0, 2400.0, 3800.0] {
        let t = b.tune(at(200.0, 0.0), at(x, 0.0), 4300.0, false, s);
        // a bump takes 2 + 1 spacings with these corners; each has the full height
        let room = ((x - 200.0 - 17.874) / (3.0 * 17.874)).floor() as usize;
        assert!(
            t.result.bumps.abs_diff(room) <= 1,
            "{x}: {}",
            t.result.bumps
        );
        let each = (mils(&t) - 4000.0) / t.result.bumps as f64;
        let full = 160.0 + 4.0 * 8.937 * (std::f64::consts::FRAC_PI_2 - 2.0);
        assert!((each - full).abs() < 0.01, "{each} instead of {full}");
        assert!(mils(&t) > last);
        last = mils(&t);
        let beyond = |p: &Pt| p.y != 0 && (to_mil(p.x) < 200.0 || to_mil(p.x) > x);
        assert!(!t.result.path.iter().any(beyond), "copper past the cursor");
        assert!((to_mil(t.result.path[0].x), to_mil(t.result.path[0].y)) == (0.0, 0.0));
        // the target only decides what is said
        let far = b.tune(at(200.0, 0.0), at(x, 0.0), 90_000.0, false, s);
        assert_eq!(far.result.path, t.result.path);
        assert!(matches!(far.result.status, TuneStatus::Short { .. }));
    }
    let t = b.tune(at(200.0, 0.0), at(3800.0, 0.0), 4300.0, false, s);
    let TuneStatus::Long { excess } = t.result.status else {
        panic!("{:?}", t.result.status);
    };
    assert!((excess / mil(1.0) as f64 - (mils(&t) - 4300.0)).abs() < 1e-6);
    // no way to go: nothing is added; backwards works as forwards
    let none = b.tune(at(200.0, 0.0), at(205.0, 0.0), 4300.0, false, s);
    assert_eq!((none.result.bumps, mils(&none)), (0, 4000.0));
    let back = b.tune(at(3800.0, 0.0), at(200.0, 0.0), 4300.0, false, s);
    assert_eq!(back.result.bumps, t.result.bumps);
}

#[test]
fn a_filled_stretch_keeps_clear_of_other_copper() {
    let path = [at(0.0, 0.0), at(2000.0, 0.0)];
    let walls = [
        (at(500.0, 60.0), at(1000.0, 60.0)),
        (at(700.0, -50.0), at(1500.0, -50.0)),
    ];
    let b = Board::new(&path, &walls);
    let t = b.tune(at(50.0, 0.0), at(1950.0, 0.0), 2100.0, false, settings());
    assert!(t.result.bumps > 20, "{}", t.result.bumps);
    b.assert_clear(&t);
}

/// The measured tool ends its pattern one width before a 90° corner; ours goes on behind it.
#[test]
fn the_pattern_goes_on_behind_a_corner() {
    let path = [at(0.0, 0.0), at(1000.0, 0.0), at(1000.0, -1000.0)];
    let b = Board::new(&path, &[]);
    for clip in [true, false] {
        let t = b.tune(at(100.0, 0.0), at(1000.0, -900.0), 6000.0, clip, settings());
        assert!(t
            .result
            .path
            .iter()
            .any(|p| p.y > mil(20.0) && p.x < mil(900.0)));
        let behind = |p: &Pt| p.y < mil(-200.0) && (p.x - mil(1000.0)).abs() > mil(20.0);
        assert!(t.result.path.iter().any(behind), "clip {clip}");
        assert_eq!(*t.result.path.last().unwrap(), path[2]);
    }
}

/// Bumps held down by copper on both sides cannot take a rest smaller than one more bump adds.
#[test]
fn a_rest_smaller_than_a_bump_stays_missing_when_no_bump_can_grow() {
    let path = [at(0.0, 0.0), at(400.0, 0.0)];
    let walls = [
        (at(-100.0, 48.0), at(500.0, 48.0)),
        (at(-100.0, -48.0), at(500.0, -48.0)),
    ];
    let b = Board::new(&path, &walls);
    // the full height just fits between the walls
    let s = MeanderSettings {
        max_amplitude: mil(28.0),
        chamfer_fallback: false,
        ..settings()
    };
    let (from, to) = (at(0.0, 0.0), at(400.0, 0.0));
    let step = s.smallest_step() / mil(1.0) as f64;
    // sharing a length that does not fit would make every bump lower and leave more missing than need be
    let filled = mils(&b.tune(from, to, 400.0, false, s));
    let t = b.tune(from, to, filled + step / 2.0, true, s);
    let TuneStatus::Short { missing } = t.result.status else {
        panic!("{:?}", t.result.status);
    };
    assert!((mils(&t) - filled).abs() < 0.01, "{} of {filled}", mils(&t));
    assert!(t.result.bumps > 0 && missing < s.smallest_step());
    b.assert_clear(&t);
}

/// A slanted pair with a corner: the smaller chamfer reaches the target. Both results have the skew of the corner, but the
/// rounded vertices make it differ by a few units; that must not throw the longer result away.
#[test]
fn a_pair_that_can_reach_its_target_does() {
    use tr_route::diffpair::{pair_meander_settings, PairStyle, PairTuneSession};
    let (net_p, net_n) = (NetId(1), NetId(2));
    let st = PairStyle {
        net_p,
        net_n,
        width: mil(7.0),
        gap: mil(7.0),
        layer: 0,
        max_uncoupled: 0,
    };
    let (sin, cos) = 17.3_f64.to_radians().sin_cos();
    let at = |x: f64, y: f64| Pt::new(mil(x * cos - y * sin), mil(x * sin + y * cos));
    let (len, second) = (1113.959, 584.787 * std::f64::consts::FRAC_1_SQRT_2);
    let mut w = World::new(tr_route::gen::MM);
    let mut grabbed = Default::default();
    for (net, y) in [(net_n, -7.0), (net_p, 7.0)] {
        let corner = len - y * (std::f64::consts::PI / 8.0).tan();
        let points = [(0.0, y), (corner, y), (corner + second, y + second)];
        for leg in [[points[1], points[2]], [points[0], points[1]]] {
            grabbed = w.insert(Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: at(leg[0].0, leg[0].1),
                    b: at(leg[1].0, leg[1].1),
                    width: st.width,
                    layer: 0,
                },
                locked: false,
            });
        }
    }
    let cp = ConstClearance(mil(6.0845));
    let ms = MeanderSettings {
        spacing: mil(47.4),
        min_amplitude: mil(20.0),
        max_amplitude: mil(35.248),
        left_first: false,
        ..pair_meander_settings(&st, MeanderStyle::Trombone)
    };
    for extra in [664.99, 680.0, 692.5, 695.0] {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
        ts.start(grabbed, at(951.7, 7.0)).unwrap();
        ts.target = mil(len + 584.787 + extra) as f64;
        let result = (0..300)
            .find_map(|_| {
                let r = ts.update(at(31.68, 7.0)).unwrap().clone();
                ts.is_settled().then_some(r)
            })
            .expect("settles");
        assert_eq!(result.status, TuneStatus::Reached, "{extra} mil longer");
    }
}
