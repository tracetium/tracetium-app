//! The openings of a plane layer around holes of other nets, against sizes measured in RefEDA 26.10.1: the hole plus
//! twice the Power Plane Clearance, in the shape of the hole; a clearance of 0 leaves an opening of the hole's size.

use tr_model::{
    BoardBuilder, Contour, CopperKind, Hole, HoleKind, PadShape, Point, Rect, RuleKind, Scope,
    StackEntry, Stackup,
};
use tr_out::gerber::{ApShape, Prim};
use tr_out::image::{layer_image, OutLayer};

const MIL: i64 = tr_model::units::UNITS_PER_MIL;

/// Width and height in mil of every opening, in the order via, pad, slot.
fn openings(gap: Option<i64>) -> Vec<(i64, i64)> {
    let mut b = BoardBuilder::new(4, tr_model::units::mm(1.6));
    let far = Point::new(2_000 * MIL, 1_000 * MIL);
    b.outline(Contour::rect(Rect::new(Point::ORIGIN, far)));
    let mut st = Stackup::simple(4, tr_model::units::mm(1.6));
    let coppers = st.entries.iter_mut().filter_map(|e| match e {
        StackEntry::Copper {
            kind, plane_net, ..
        } => Some((kind, plane_net)),
        _ => None,
    });
    for (kind, net) in coppers.skip(1).take(1) {
        *kind = CopperKind::Plane;
        *net = Some("GND".into());
    }
    b.stackup(st);
    b.net("GND");
    let sig = b.net("SIG");
    if let Some(gap) = gap {
        let kind = RuleKind::PlaneClearance { gap: gap * MIL };
        b.add_rule("Gap", 1, Scope::All, Scope::All, kind);
    }
    let at = |x: i64| Point::new(x * MIL, 500 * MIL);
    b.add_via(at(300), 40 * MIL, 20 * MIL, Some(sig));
    let land = PadShape::round(120 * MIL);
    let round = Hole::round(30 * MIL, true);
    b.add_th_pad(None, "1", at(700), land.clone(), round, Some(sig));
    let mut slot = round;
    slot.kind = HoleKind::Slot {
        length: 80 * MIL,
        rotation: 0.0,
    };
    b.add_th_pad(None, "2", at(1_200), land, slot, Some(sig));

    let img = layer_image(&b.build(), OutLayer::Copper(1));
    let size = |ap: u32| match img.apertures.list[ap as usize].0 {
        ApShape::Circle(d) => d,
        ref s => panic!("{s:?}"),
    };
    let mut out = Vec::new();
    for p in &img.prims {
        match p {
            Prim::Flash { ap, at, .. } => out.push((at.x, size(*ap), size(*ap))),
            Prim::Line { ap, a, b, .. } if a.y == 500 * 25_400 && a.y == b.y => {
                out.push(((a.x + b.x) / 2, size(*ap) + (b.x - a.x).abs(), size(*ap)))
            }
            _ => {}
        }
    }
    out.sort_unstable();
    out.iter()
        .map(|&(_, w, h)| (w / 25_400, h / 25_400))
        .collect()
}

#[test]
fn a_plane_opens_by_the_hole_and_twice_the_clearance() {
    let measured = [
        (Some(0), [(20, 20), (30, 30), (80, 30)]),
        (Some(8), [(36, 36), (46, 46), (96, 46)]),
        (Some(20), [(60, 60), (70, 70), (120, 70)]),
        (Some(35), [(90, 90), (100, 100), (150, 100)]),
        (None, [(60, 60), (70, 70), (120, 70)]),
    ];
    for (gap, want) in measured {
        assert_eq!(openings(gap), want, "{gap:?}");
    }
}
