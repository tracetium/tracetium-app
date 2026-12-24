//! A damaged rule may ask for a gap, conductor or clearance of any size a file can hold; the pour and the plane then
//! keep little or no copper, but they do not crash (Q-438).
use tr_geom::model::{from_model, pour_polygon, ModelClearance};
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::shape::{MM, UM};
use tr_model::units::mil;
use tr_model::*;

/// 30 x 20 mm, 4 layers: a GND pour on the top, layer 1 a GND plane, a GND via and one of another net.
fn board(kinds: Vec<RuleKind>, own: Option<ConnectStyle>) -> (Board, PolygonId) {
    let mut b = Board::builder(4, 16 * MM / 10);
    let area = Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM));
    b.outline_rect(area);
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let mut st = b.board().stackup().clone();
    for e in &mut st.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            (*kind, *plane_net) = (CopperKind::Plane, Some("GND".into()));
        }
    }
    b.stackup(st);
    for (x, net) in [(10, gnd), (20, sig)] {
        b.add_via(Point::new(x * MM, 10 * MM), 600 * UM, 300 * UM, Some(net));
    }
    let settings = PourSettings {
        connect: own,
        ..PourSettings::default()
    };
    let outline = Contour::rect(area);
    let poly = b.add_polygon("GND", Layer::Copper(0), outline, Some(gnd), settings);
    for k in kinds {
        b.add_rule("r", 1, Scope::All, Scope::All, k);
    }
    (b.build(), poly)
}

/// Whether the pour and the plane have copper.
fn copper((b, poly): &(Board, PolygonId)) -> (bool, bool) {
    let rule = ModelClearance::new(b);
    let fill = pour_polygon(&from_model(b), b, *poly, &rule).unwrap();
    let planes = PlaneCache::build(b, PlaneOpts::default());
    (
        !fill.is_empty(),
        !planes.layer(1).unwrap().copper().is_empty(),
    )
}

fn relief(conductor_width: Coord, air_gap: Coord) -> ConnectStyle {
    ConnectStyle::Relief {
        conductor_width,
        entries: 4,
        air_gap,
    }
}

#[test]
fn huge_gaps_and_widths_do_not_crash_pours_and_planes() {
    let small = mil(10.0);
    let normal = copper(&board(vec![], None));
    assert_eq!(normal, (true, true));
    // 214748 mil is the largest length the board file can hold
    for huge in [mil(40_000.0), mil(214_748.0), Coord::MAX / 8] {
        // with a huge gap only the conductors of the via are left
        let pour = |style| vec![RuleKind::PolygonConnect { style }];
        assert_eq!(
            copper(&board(pour(relief(small, huge)), None)),
            (true, true)
        );
        assert_eq!(
            copper(&board(pour(relief(huge, small)), None)),
            (true, true)
        );
        assert_eq!(
            copper(&board(vec![], Some(relief(small, huge)))),
            (true, true)
        );
        let clearance = vec![RuleKind::Clearance { gap: huge }];
        assert!(!copper(&board(clearance, None)).0);
        let clearance = vec![RuleKind::PlaneClearance { gap: huge }];
        assert_eq!(copper(&board(clearance, None)), (true, false));
        for (style, expansion) in [
            (relief(small, huge), small),
            (relief(huge, small), small),
            (relief(small, small), huge),
        ] {
            let k = RuleKind::PlaneConnectFull {
                pad: style,
                via: style,
                pad_expansion: expansion,
                via_expansion: expansion,
                relief_angle: None,
            };
            let _ = copper(&board(vec![k], None));
        }
    }
}
