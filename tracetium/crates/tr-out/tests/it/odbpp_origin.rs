//! ODB++ on a board whose origin is not at (0,0): like RefEDA's own ODB++ export, every board-space coordinate
//! (profile, layer features, drills, components / toeprints) is written relative to the board origin and the
//! step header carries X_DATUM / Y_DATUM / X_ORIGIN / Y_ORIGIN = 0.
use tr_model::{BoardBuilder, Point};
use tr_out::geom::pt;
use tr_out::odbpp::{odbpp, OdbOptions};
use tr_out::synth::synth_board;

fn nums(f: &[&str], from: usize, n: usize) -> Vec<f64> {
    f[from..from + n]
        .iter()
        .map(|v| v.parse::<f64>().unwrap())
        .collect()
}

#[test]
fn odbpp_coordinates_are_relative_to_board_origin() {
    let mut bb = BoardBuilder::from_board(synth_board(7, 4, 600));
    bb.origin(Point::mm(50.0, 50.0));
    let board = bb.build();
    let o = pt(board.origin());
    let job = odbpp(&board, &OdbOptions::default());
    let file = |suffix: &str| -> String {
        let (_, b) = job
            .files
            .iter()
            .find(|(p, _)| p.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"));
        String::from_utf8_lossy(b).into_owned()
    };

    // stephdr: datum and origin 0
    let hdr = file("steps/pcb/stephdr");
    for k in ["X_DATUM", "Y_DATUM", "X_ORIGIN", "Y_ORIGIN"] {
        let v: f64 = hdr
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .unwrap_or_else(|| panic!("{k} missing"))
            .parse()
            .unwrap();
        assert_eq!(v, 0.0, "{k}");
    }

    // profile: the outline spans 0..200 x 0..150 mm in board space → -50..150 x -50..100 relative to the origin
    let prof = file("steps/pcb/profile");
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for l in prof.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if matches!(f.first(), Some(&"OB") | Some(&"OS") | Some(&"OC")) {
            let v = nums(&f, 1, 2);
            x0 = x0.min(v[0]);
            x1 = x1.max(v[0]);
            y0 = y0.min(v[1]);
            y1 = y1.max(v[1]);
        }
    }
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(
        close(x0, -50.0) && close(x1, 150.0) && close(y0, -50.0) && close(y1, 100.0),
        "profile bbox {x0} {x1} {y0} {y1}"
    );

    // layer features: a via's position (minus the origin) is flashed on some layer as a P record
    let mut flashes = std::collections::HashSet::new();
    for (p, b) in &job.files {
        if p.contains("/steps/pcb/layers/") && p.ends_with("/features") {
            for l in String::from_utf8_lossy(b).lines() {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.first() == Some(&"P") {
                    let v = nums(&f, 1, 2);
                    flashes.insert(((v[0] * 1e6).round() as i64, (v[1] * 1e6).round() as i64));
                }
            }
        }
    }
    let via = board
        .vias()
        .iter()
        .next()
        .expect("synthetic board has vias");
    let q = pt(via.position) - o;
    assert!(
        flashes.contains(&(q.x, q.y)),
        "via at {q:?} (origin-relative) not flashed"
    );

    // components: every CMP sits at the component position minus the origin
    let mut cmps = 0;
    for side in ["top", "bot"] {
        let Some((_, b)) = job
            .files
            .iter()
            .find(|(p, _)| p.ends_with(&format!("comp_+_{side}/components")))
        else {
            continue;
        };
        for l in String::from_utf8_lossy(b).lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.first() == Some(&"CMP") {
                let v = nums(&f, 2, 2);
                let refdes = f[6];
                let c = board
                    .components()
                    .iter()
                    .find(|c| c.designator == refdes)
                    .expect("component of CMP");
                let e = pt(c.position) - o;
                assert!(
                    close(v[0], e.x as f64 / 1e6) && close(v[1], e.y as f64 / 1e6),
                    "{refdes}: CMP {v:?} vs {e:?}"
                );
                cmps += 1;
            }
        }
    }
    assert!(cmps > 0, "no CMP records");
}

/// A 100 % rounded-rectangle pad keeps RefEDA's `rect<w>x<h>xr<min/2>` symbol name (oracle: 1100x1350 →
/// rect1100x1350xr550), not `oval<w>x<h>` (same geometry).
#[test]
fn odbpp_full_round_rect_pads_keep_rect_symbol() {
    use tr_model::{PadShape, PadShapeKind, PadStack};
    let board = synth_board(7, 4, 600);
    let ids: Vec<_> = board
        .pads()
        .iter()
        .filter(|p| {
            matches!(
                &p.stack,
                PadStack::Smd {
                    shape: PadShape::Simple {
                        kind: PadShapeKind::RoundedRect { .. },
                        ..
                    },
                    ..
                }
            )
        })
        .map(|p| p.id)
        .collect();
    assert!(!ids.is_empty(), "synthetic board has rounded-rect pads");
    let mut bb = BoardBuilder::from_board(board);
    for id in ids {
        if let Some(PadStack::Smd {
            shape: PadShape::Simple { kind, .. },
            ..
        }) = bb.pad_mut(id).map(|p| &mut p.stack)
        {
            *kind = PadShapeKind::RoundedRect { radius_pct: 100 };
        }
    }
    let board = bb.build();
    let job = odbpp(&board, &OdbOptions::default());
    let top = job
        .files
        .iter()
        .find(|(p, _)| p.ends_with("/layers/top_layer/features"))
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .expect("top copper features");
    // synth rounded-rect pads are 0.9 x 1.0 mm (either orientation)
    assert!(
        top.lines()
            .any(|l| l.ends_with(" rect900x1000xr450") || l.ends_with(" rect1000x900xr450")),
        "no rect…xr450 symbol on top copper"
    );
    assert!(
        !top.lines()
            .any(|l| l.ends_with(" oval900x1000") || l.ends_with(" oval1000x900")),
        "100 % rounded rect written as oval"
    );
}
