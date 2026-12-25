//! Pour diagnostics (`tr_geom::diag`, run 15): piece numbers and the
//! classified XOR main's corpus comparison reports.
use tr_geom::boolean;
use tr_geom::diag::{diff, fill_shapes, pieces, summarize, DiffClass};
use tr_geom::model::{from_model, gid, pour_polygon, ModelClearance};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec};
use tr_model::*;

fn board(remove_dead: bool) -> (BoardBuilder, PolygonId, NetId) {
    let s = generate(&GenSpec {
        n_layers: 2,
        size: 30 * MM,
        pads: 150,
        tracks: 500,
        vias: 40,
        nets: 30,
        seed: 5,
    });
    let mut b = BoardBuilder::from_board(s.board);
    let p = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(s.gnd),
        PourSettings {
            remove_dead_copper: remove_dead,
            ..PourSettings::default()
        },
    );
    (b, p, s.gnd)
}

#[test]
fn pieces_tell_islands_from_connected_copper() {
    let tol = 5 * UM;
    let mut counts = Vec::new();
    for remove in [true, false] {
        let (b, p, gnd) = board(remove);
        let g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        let fill = pour_polygon(&g, b.board(), p, &rule).unwrap();
        let s = fill_shapes(&fill, tol);
        let info = pieces(&g, b.board(), 0, Some(gnd), Some(gid(p)), &s);
        assert_eq!(info.len(), s.len());
        let connected = info.iter().filter(|i| i.touches_net()).count();
        if remove {
            assert_eq!(
                connected,
                info.len(),
                "dead copper removed: every piece touches GND copper"
            );
        }
        for i in &info {
            // the width is told to 1 µm: only a speck below 1 µm² between three holes (necks are kept) has none
            let speck = (UM as f64).powi(2);
            assert!(i.area > 0.0 && (i.width > 0 || i.area < speck));
            // the default pour keeps away from the board edge only by slack
            assert!(i.edge_dist >= 0.0 && i.edge_dist < i.edge_dist_max);
        }
        counts.push((info.len(), connected));
    }
    // keeping dead copper adds exactly the unconnected pieces
    assert_eq!(counts[1].1, counts[0].0, "{counts:?}");
    assert!(counts[1].0 > counts[0].0, "{counts:?}");
}

#[test]
fn width_of_a_strip() {
    let b = Board::builder(2, MM);
    let g = from_model(b.board());
    let rect = boolean::to_polys(
        &tr_geom::shape::Shape::Rect {
            c: Point::new(5 * MM, 5 * MM),
            hx: MM / 2,
            hy: 3 * MM,
            rot_deg: 30.0,
            corner: tr_geom::shape::Corner::Sharp,
        },
        UM,
        false,
    );
    let i = &pieces(&g, b.board(), 0, None, None, &rect)[0];
    assert!((i.width - MM).abs() <= 2 * UM, "{}", i.width);
    assert!(i.nearest.is_none() && i.edge_dist.is_infinite());
}

#[test]
fn diff_classifies_an_edge_strip_islands_and_clearance() {
    let tol = 5 * UM;
    let (mut b, p, gnd) = board(false);
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let plain = fill_shapes(&pour_polygon(&g, b.board(), p, &rule).unwrap(), tol);
    // "stored" = the same pour with an edge rule and dead copper removed
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 400 * UM },
    );
    b.polygon_mut(p).unwrap().settings.remove_dead_copper = true;
    let rule2 = ModelClearance::new(b.board());
    let stored = fill_shapes(&pour_polygon(&g, b.board(), p, &rule2).unwrap(), tol);
    let d = diff(
        &g,
        b.board(),
        0,
        Some(gnd),
        Some(gid(p)),
        &plain,
        &stored,
        (UM * UM) as f64,
    );
    let sum = summarize(&d);
    eprintln!("diff summary: {sum:?}");
    let get = |c: DiffClass, e: bool| sum.get(&(c, e)).copied().unwrap_or((0, 0.0));
    // the re-pour has more copper everywhere: no stored-only pieces
    assert!(d.iter().all(|x| x.extra), "{sum:?}");
    let (n_edge, a_edge) = get(DiffClass::Edge, true);
    let (n_isl, _) = get(DiffClass::Island, true);
    assert!(n_edge > 0 && n_isl > 0, "{sum:?}");
    // the edge strip: ~400 µm wide along a 120 mm perimeter (minus what
    // obstacles and islands already take)
    let mm2 = (MM * MM) as f64;
    assert!(
        a_edge > 15.0 * mm2 && a_edge < 55.0 * mm2,
        "edge strip {} mm²",
        a_edge / mm2
    );
    for x in d.iter().filter(|x| x.class == DiffClass::Edge) {
        assert!(
            x.info.edge_dist < 10.0 * UM as f64,
            "edge piece {} from the edge",
            x.info.edge_dist
        );
    }
    // stable: equal inputs, no pieces
    assert!(diff(
        &g,
        b.board(),
        0,
        Some(gnd),
        Some(gid(p)),
        &stored,
        &stored,
        0.0
    )
    .is_empty());
}

#[test]
fn polygon_diff_of_a_current_fill_is_empty() {
    use tr_geom::diag::polygon_diff;
    use tr_geom::model::pour_all;
    let (mut b, p, _) = board(true);
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    pour_all(&mut g, &mut b, &rule);
    let (poured, stored, d) = polygon_diff(&g, b.board(), p, &rule).unwrap();
    assert!(!poured.is_empty() && !stored.is_empty());
    assert!(d.is_empty(), "{:?}", summarize(&d));
    // change a setting: the stored fill is now stale, the diff says where
    b.polygon_mut(p).unwrap().settings.remove_dead_copper = false;
    let (_, _, d) = polygon_diff(&g, b.board(), p, &rule).unwrap();
    assert!(
        !d.is_empty() && d.iter().all(|x| x.extra && x.class == DiffClass::Island),
        "{:?}",
        summarize(&d)
    );
}
