//! SMD To Plane on a large net: every pad looks at the copper near it, not at the whole net.
use crate::common::*;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tr_check::{run_batch, BatchOptions};
use tr_model::{
    Board, CopperKind, Layer, PadShape, RuleKind, RuleType, Scope, StackEntry, Stackup,
};

/// 1000 SMD pads of a plane net in rows of 50, each with a short track; `joined` = the tracks of a row are joined.
/// Every `each`th pad has a via at the end of its track (0 = none has).
fn plane_net(joined: bool, each: i64) -> Board {
    let mut b = Board::builder(4, 1600 * UM);
    let mut s = Stackup::simple(4, 1600 * UM);
    for e in &mut s.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            *kind = CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
    }
    b.stackup(s);
    let distance = 1500 * UM;
    let kind = RuleKind::SmdToPlane { distance };
    b.add_rule("Plane", 1, Scope::All, Scope::All, kind);
    let (top, net) = (Layer::Copper(0), b.net("GND"));
    for k in 0..1000 {
        let (x, y) = (k % 50 * 2500, k / 50 * 2500);
        let end = p(x, y + 1000);
        let shape = PadShape::round(800 * UM);
        b.add_smd_pad(None, "1", p(x, y), top, shape, Some(net));
        b.add_track(top, p(x, y), end, 200 * UM, Some(net));
        if joined && k % 50 > 0 {
            b.add_track(top, p(x - 2500, y + 1000), end, 200 * UM, Some(net));
        }
        if each > 0 && k % each == 0 {
            b.add_via(end, 500 * UM, 250 * UM, Some(net));
        }
    }
    b.build()
}

#[test]
fn timing_smd_to_plane_of_a_net_with_a_thousand_pads() {
    // pads with a via of their own pass; the others are 3.5 mm or more away, or have no way at all
    for (joined, each, far) in [(false, 1, 0), (true, 5, 800), (true, 0, 1000)] {
        let b = plane_net(joined, each);
        let options = BatchOptions {
            types: [RuleType::SmdToPlane].into(),
            stop_after: 0,
            polygon_necks: false,
            ..BatchOptions::default()
        };
        let start = Instant::now();
        let v = run_batch(&b, &options, &AtomicBool::new(false), &mut |_| {}).violations;
        let took = start.elapsed();
        let no_way = v.iter().filter(|v| v.actual.is_none()).count();
        assert_eq!((v.len(), no_way), (far, if each == 0 { far } else { 0 }));
        assert!(took < Duration::from_secs(5), "{joined} {each}: {took:?}");
    }
}
