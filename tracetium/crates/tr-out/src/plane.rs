//! Plane (negative) copper layers → positive layer image (DESIGN §2a).
//!
//! A `CopperKind::Plane` layer is copper everywhere except what is drawn on it, so the image is built with polarity
//! switches, which every output format here supports (Gerber `%LPD/LPC%`, ODB++ feature polarity, IPC-2581 set
//! polarity):
//! 1. dark: the board outline as one region (net = the plane net);
//! 2. clear: board cut-outs, a stroke of twice the pull-back along every board edge (= the plane pulled back from
//!    the edge), anti-pads (hole + 2 × clearance) for every hole of another net / no-connect / NPTH crossing the
//!    layer, the thermal-relief air gap as a donut for relief-connected holes of the plane net, split lines (tracks
//!    and arcs on the layer) and fills / regions drawn on the layer;
//! 3. dark: the relief spokes.
//!
//! Direct-connected holes of the plane net get nothing (solid copper). Slots are cleared as an oblong anti-pad;
//! a relief around a slot is not drawn (connected directly, reported).

use tr_model::rules::PlaneConnection;
use tr_model::{Board, ConnectStyle, Coord, Hole, Layer, NetId, RegionKind};

use crate::expansion::plane_clearance;
use crate::geom::{nm, pt, Nm, Pt};
use crate::gerber::{ApFunc, ApShape, LayerImage, Prim};
use crate::image::{contour_rverts, hole_geometry, push_contour_strokes};

/// The plane's net (by the stack-up's net name).
pub fn plane_net(board: &Board, i: u8) -> Option<NetId> {
    match board.stackup().copper(i) {
        Some(tr_model::StackEntry::Copper {
            plane_net: Some(n), ..
        }) => board.net_by_name(n).map(|n| n.id),
        _ => None,
    }
}

struct Relief {
    at: Pt,
    r_in: Nm,
    r_out: Nm,
    width: Nm,
    entries: u8,
    /// Direction of the first spoke, degrees.
    angle: f64,
}

/// Fill `img` (already set up as copper layer `i`) with the plane image.
pub fn plane_image(board: &Board, i: u8, img: &mut LayerImage) {
    let layer = Layer::Copper(i);
    let pnet = plane_net(board, i);
    let shape = board.shape();
    let skip =
        |img: &mut LayerImage, what: &'static str| *img.skipped.entry(what).or_default() += 1;

    // 1. dark plane over the whole board
    img.prims.push(Prim::Region {
        pts: contour_rverts(&shape.outline),
        net: pnet,
        pad: None,
    });

    // 2. clear
    img.prims.push(Prim::Polarity { dark: false });
    for (_, c) in &shape.cutouts {
        img.prims.push(Prim::Region {
            pts: contour_rverts(c),
            net: None,
            pad: None,
        });
    }
    let board_cutouts: Vec<_> = board
        .regions()
        .iter()
        .filter(|r| r.kind == RegionKind::BoardCutout)
        .collect();
    for r in &board_cutouts {
        img.prims.push(Prim::Region {
            pts: contour_rverts(&r.shape.outer),
            net: None,
            pad: None,
        });
    }
    let pull = img.apertures.get(
        ApShape::Circle(2 * nm(board.stackup().plane_pullback(i))),
        ApFunc::None,
    );
    push_contour_strokes(img, pull, &shape.outline);
    for (_, c) in &shape.cutouts {
        push_contour_strokes(img, pull, c);
    }
    for r in &board_cutouts {
        push_contour_strokes(img, pull, &r.shape.outer);
    }

    let mut reliefs: Vec<Relief> = Vec::new();
    // One hole: anti-pad, relief or nothing.
    let mut hole = |img: &mut LayerImage,
                    at: Pt,
                    slot: Option<(Pt, Pt)>,
                    dia: Coord,
                    net: Option<NetId>,
                    plated: bool,
                    comp: Option<&str>,
                    conn: PlaneConnection| {
        let connected = plated && net.is_some() && net == pnet;
        let style = if connected {
            conn.style
        } else {
            ConnectStyle::NoConnect
        };
        match (style, slot) {
            (ConnectStyle::Direct, _) => {}
            (ConnectStyle::Relief { .. }, Some(_)) => {
                skip(img, "plane relief around a slot (connected directly)")
            }
            (
                ConnectStyle::Relief {
                    conductor_width,
                    entries,
                    air_gap,
                },
                None,
            ) => {
                let r_in = nm(dia / 2 + conn.expansion);
                let r_out = r_in + nm(air_gap);
                let ap = img.apertures.get(
                    ApShape::Donut {
                        outer: 2 * r_out,
                        inner: 2 * r_in,
                    },
                    ApFunc::None,
                );
                img.prims.push(Prim::Flash {
                    ap,
                    at,
                    net: None,
                    pad: None,
                });
                reliefs.push(Relief {
                    at,
                    r_in,
                    r_out,
                    width: nm(conductor_width),
                    entries,
                    angle: conn
                        .relief_angle
                        .unwrap_or(tr_model::rules::PLANE_RELIEF_ANGLE),
                });
            }
            (ConnectStyle::NoConnect, _) => {
                let d = nm(dia + 2 * plane_clearance(board, net, comp, layer));
                let ap = img.apertures.get(ApShape::Circle(d), ApFunc::None);
                match slot {
                    None => img.prims.push(Prim::Flash {
                        ap,
                        at,
                        net: None,
                        pad: None,
                    }),
                    Some((a, b)) => img.prims.push(Prim::Line {
                        ap,
                        a,
                        b,
                        net: None,
                    }),
                }
            }
        }
    };
    for p in board.pads().iter() {
        let Some(h @ Hole { .. }) = &p.hole else {
            continue;
        };
        let (c, slot) = hole_geometry(p, h);
        let comp = p
            .component
            .and_then(|c| board.component(c))
            .map(|c| c.designator.as_str());
        hole(
            img,
            c,
            slot,
            h.diameter,
            p.net,
            h.plated,
            comp,
            board.plane_connection_pad(p),
        );
    }
    for v in board.vias().iter().filter(|v| v.spans(i)) {
        hole(
            img,
            pt(v.position),
            None,
            v.hole,
            v.net,
            true,
            None,
            board.plane_connection_via(v),
        );
    }
    // split lines and voids drawn on the plane layer
    for t in board
        .tracks()
        .iter()
        .filter(|t| t.layer == layer && !t.flags.keepout)
    {
        let ap = img
            .apertures
            .get(ApShape::Circle(nm(t.width)), ApFunc::None);
        img.prims.push(Prim::Line {
            ap,
            a: pt(t.start),
            b: pt(t.end),
            net: None,
        });
    }
    for a in board
        .arcs()
        .iter()
        .filter(|a| a.layer == layer && !a.flags.keepout)
    {
        if a.radius <= 0 {
            skip(img, "zero-radius arc");
            continue;
        }
        let ap = img
            .apertures
            .get(ApShape::Circle(nm(a.width)), ApFunc::None);
        let full = tr_model::units::norm_deg(a.end_angle - a.start_angle) == 0.0;
        let s = pt(a.start_point());
        let center = pt(a.center);
        if full {
            let opp = Pt::new(2 * center.x - s.x, 2 * center.y - s.y);
            for (x, y) in [(s, opp), (opp, s)] {
                img.prims.push(Prim::Arc {
                    ap,
                    start: x,
                    end: y,
                    center,
                    ccw: true,
                    net: None,
                });
            }
        } else {
            img.prims.push(Prim::Arc {
                ap,
                start: s,
                end: pt(a.end_point()),
                center,
                ccw: true,
                net: None,
            });
        }
    }
    for f in board
        .fills()
        .iter()
        .filter(|f| f.layer == layer && !f.flags.keepout)
    {
        crate::image::push_valid_region(img, &tr_model::Shape::new(f.contour()), None);
    }
    for r in board
        .regions()
        .iter()
        .filter(|r| r.layer == layer && r.kind == RegionKind::Copper && !r.flags.keepout)
    {
        crate::image::push_valid_region(img, &r.shape, None);
    }
    let polys = board.polygons().iter().filter(|p| p.layer == layer).count();
    if polys > 0 {
        *img.skipped
            .entry("polygon pour on a plane layer")
            .or_default() += polys;
    }
    let texts = board
        .texts()
        .iter()
        .filter(|t| t.layer == layer && !t.hidden)
        .count();
    if texts > 0 {
        *img.skipped
            .entry("text (no stroke font yet, DESIGN §6)")
            .or_default() += texts;
    }

    // 3. dark relief spokes (from inside the inner ring edge to beyond the outer edge)
    if !reliefs.is_empty() {
        img.prims.push(Prim::Polarity { dark: true });
        for r in &reliefs {
            let ap = img
                .apertures
                .get(ApShape::Circle(r.width), ApFunc::Conductor);
            let n = r.entries.max(1) as u32;
            for k in 0..n {
                let a0 = (tr_model::units::norm_deg(r.angle) * 1000.0).round() as u32;
                let (dx, dy) = spoke_dir((a0 + k * 360_000 / n) % 360_000);
                let a = Pt::new(
                    r.at.x + dx * r.r_in / 1_000_000,
                    r.at.y + dy * r.r_in / 1_000_000,
                );
                let b = Pt::new(
                    r.at.x + dx * r.r_out / 1_000_000,
                    r.at.y + dy * r.r_out / 1_000_000,
                );
                img.prims.push(Prim::Line {
                    ap,
                    a,
                    b,
                    net: pnet,
                });
            }
        }
    }
}

/// Unit direction ×10⁶ for a spoke at `mdeg` (exact for multiples of 90°).
fn spoke_dir(mdeg: u32) -> (i64, i64) {
    match mdeg {
        0 => (1_000_000, 0),
        90_000 => (0, 1_000_000),
        180_000 => (-1_000_000, 0),
        270_000 => (0, -1_000_000),
        m => {
            let a = (m as f64 / 1000.0).to_radians();
            (
                (a.cos() * 1e6).round() as i64,
                (a.sin() * 1e6).round() as i64,
            )
        }
    }
}

#[cfg(test)]
mod t {
    use super::*;
    use crate::image::{layer_image, OutLayer};
    use tr_model::{mil, mm, Point, Rect, RuleKind, Scope, StackEntry, Stackup};

    fn board(direct_gnd: bool) -> Board {
        let mut b = Board::builder(4, mm(1.6));
        let mut st = Stackup::simple(4, mm(1.6));
        if let StackEntry::Copper {
            kind, plane_net, ..
        } = &mut st.entries[2]
        {
            *kind = tr_model::CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
        b.stackup(st);
        b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(20.0, 10.0)));
        let gnd = b.net("GND");
        let sig = b.net("SIG");
        b.add_via(Point::mm(5.0, 5.0), mm(0.6), mm(0.3), Some(gnd));
        b.add_via(Point::mm(10.0, 5.0), mm(0.6), mm(0.3), Some(sig));
        b.add_via_span(Point::mm(15.0, 5.0), mm(0.6), mm(0.3), 2, 3, Some(sig));
        if direct_gnd {
            b.add_rule(
                "pc",
                1,
                Scope::Net("GND".into()),
                Scope::All,
                RuleKind::PlaneConnect {
                    style: ConnectStyle::Direct,
                },
            );
        }
        b.build()
    }

    #[test]
    fn plane_structure() {
        let b = board(false);
        let img = layer_image(&b, OutLayer::Copper(1));
        assert!(
            img.file_function.ends_with("Plane"),
            "{}",
            img.file_function
        );
        let mut runs = vec![];
        let mut flashes = vec![];
        let mut spokes = 0;
        let mut dark = true;
        for p in &img.prims {
            match p {
                Prim::Polarity { dark: d } => {
                    dark = *d;
                    runs.push(*d);
                }
                Prim::Flash { ap, at, .. } => {
                    flashes.push((dark, img.apertures.list[*ap as usize].0, *at))
                }
                Prim::Line { a, b, .. } if dark => {
                    spokes += 1;
                    // spokes run from the inner to the outer edge of the air gap
                    let r_in = 150_000 + nm(mil(20.0));
                    for (p, r) in [(a, r_in), (b, r_in + nm(mil(10.0)))] {
                        let (dx, dy) = ((p.x - 5_000_000) as f64, (p.y - 5_000_000) as f64);
                        assert!((dx.hypot(dy) - r as f64).abs() < 2.0, "{dx} {dy} {r}");
                        // on a diagonal: 45 / 135 / 225 / 315°
                        assert!((dx.abs() - dy.abs()).abs() < 2.0, "{dx} {dy}");
                    }
                }
                _ => {}
            }
        }
        assert_eq!(runs, vec![false, true]);
        assert_eq!(spokes, 4);
        // GND via: relief donut; SIG through via: anti-pad 0.3 + 2 × 20 mil; blind via (L3–L4) does not reach L2.
        let r_in = 150_000 + nm(mil(20.0));
        assert_eq!(
            flashes,
            vec![
                (
                    false,
                    ApShape::Donut {
                        outer: 2 * (r_in + nm(mil(10.0))),
                        inner: 2 * r_in
                    },
                    Pt::new(5_000_000, 5_000_000)
                ),
                (
                    false,
                    ApShape::Circle(300_000 + 2 * nm(mil(20.0))),
                    Pt::new(10_000_000, 5_000_000)
                ),
            ]
        );
        // dark board region first, with the plane net
        assert!(
            matches!(&img.prims[0], Prim::Region { net, .. } if *net == b.net_by_name("GND").map(|n| n.id))
        );
        // Gerber text: polarity switches survive the writer's sorting
        let mut img = img;
        let g = String::from_utf8(crate::gerber::write_gerber(
            &mut img,
            &b,
            &Default::default(),
        ))
        .unwrap();
        let lpc = g.find("%LPC*%").unwrap();
        let lpd = g.rfind("%LPD*%").unwrap();
        assert!(g.find("G36*").unwrap() < lpc && lpc < lpd);
        assert!(
            g.contains("C,1.316X1.316") || g.contains("X1.316"),
            "donut aperture: {g}"
        );
    }

    #[test]
    fn direct_connect_and_signal_layers() {
        let b = board(true);
        let img = layer_image(&b, OutLayer::Copper(1));
        let flashes = img
            .prims
            .iter()
            .filter(|p| matches!(p, Prim::Flash { .. }))
            .count();
        assert_eq!(flashes, 1, "only the SIG anti-pad");
        assert!(!img
            .prims
            .iter()
            .any(|p| matches!(p, Prim::Polarity { dark: true })));
        // signal layers have no polarity switches
        let s = layer_image(&b, OutLayer::Copper(0));
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Polarity { .. })));
    }

    /// tr-model's plane parameters drive the image (MODEL_REQUESTS #16): `PlaneConnectFull` via settings
    /// (style, relief expansion, spoke angle) and the stack-up's per-layer pull-back.
    #[test]
    fn model_plane_parameters() {
        let mut b = Board::builder(4, mm(1.6));
        let mut st = Stackup::simple(4, mm(1.6));
        if let StackEntry::Copper {
            kind, plane_net, ..
        } = &mut st.entries[2]
        {
            *kind = tr_model::CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
        st.plane_pullback.insert(1, mm(1.0));
        b.stackup(st);
        b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(20.0, 10.0)));
        let gnd = b.net("GND");
        b.add_via(Point::mm(5.0, 5.0), mm(0.6), mm(0.3), Some(gnd));
        b.add_th_pad(
            None,
            "1",
            Point::mm(12.0, 5.0),
            tr_model::PadShape::round(mm(1.6)),
            Hole::round(mm(0.8), true),
            Some(gnd),
        );
        b.add_rule(
            "pcf",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PlaneConnectFull {
                pad: ConnectStyle::Direct,
                via: ConnectStyle::Relief {
                    conductor_width: mil(8.0),
                    entries: 2,
                    air_gap: mil(12.0),
                },
                pad_expansion: mil(30.0),
                via_expansion: mil(8.0),
                relief_angle: Some(45.0),
            },
        );
        let board = b.build();
        let img = layer_image(&board, OutLayer::Copper(1));
        // pull-back stroke: 2 × 1 mm round aperture used for the edge strokes
        assert!(img
            .apertures
            .list
            .iter()
            .any(|(a, _)| *a == ApShape::Circle(2_000_000)));
        let r_in = 150_000 + nm(mil(8.0));
        let r_out = r_in + nm(mil(12.0));
        let donuts: Vec<_> = img
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Flash { ap, at, .. } => match img.apertures.list[*ap as usize].0 {
                    d @ ApShape::Donut { .. } => Some((d, *at)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        // only the via gets a relief – the pad is direct-connected by the rule's pad style
        assert_eq!(
            donuts,
            vec![(
                ApShape::Donut {
                    outer: 2 * r_out,
                    inner: 2 * r_in
                },
                Pt::new(5_000_000, 5_000_000)
            )]
        );
        let mut dark = true;
        let mut spokes = vec![];
        for p in &img.prims {
            match p {
                Prim::Polarity { dark: d } => dark = *d,
                Prim::Line { a, b, .. }
                    if dark
                        && (a.x - 5_000_000).abs() < 1_000_000
                        && (a.y - 5_000_000).abs() < 1_000_000 =>
                {
                    spokes.push((
                        a.x - 5_000_000,
                        a.y - 5_000_000,
                        b.x - 5_000_000,
                        b.y - 5_000_000,
                    ));
                }
                _ => {}
            }
        }
        // two spokes at 45° and 225°
        assert_eq!(spokes.len(), 2, "{spokes:?}");
        for (k, (ax, ay, bx, by)) in spokes.into_iter().enumerate() {
            let sgn = if k == 0 { 1 } else { -1 };
            assert!(sgn * ax > 0 && ax == ay, "{ax} {ay}");
            assert!(sgn * bx > 0 && bx == by, "{bx} {by}");
            let len = ((bx * bx + by * by) as f64).sqrt();
            assert!((len - r_out as f64).abs() < 2.0, "{len} vs {r_out}");
        }
    }
}
