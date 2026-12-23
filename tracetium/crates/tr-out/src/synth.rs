//! Deterministic synthetic tr-model boards for tests and benchmarks (no `rand`, no external data).
//!
//! Covers every construct the writers handle: all pad shape kinds (incl. chamfered, octagon, custom with arc and
//! hole), pad offsets, rotations, TH / SMD / NPTH, slots, through / blind / buried vias, tracks, arcs (quarter,
//! half, full, arbitrary angles), fills (rotated), regions with holes, polygon fills, outline with arc corners,
//! a board cut-out, silk, texts (counted as skipped), mask / paste rules.

use tr_model::units::UNITS_PER_UM;
use tr_model::{
    mm, Board, BoardBuilder, Contour, Coord, Hole, HoleKind, Layer, PadShape, PadShapeKind, Point,
    PourSettings, Rect, RegionKind, RuleKind, Shape, Side, Vertex,
};

use crate::assembly::Variant;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % (hi - lo) as u64) as i64
    }
    /// Model coordinate on a 1 µm grid in [lo, hi) mm.
    pub fn coord(&mut self, lo_mm: f64, hi_mm: f64) -> Coord {
        self.range((lo_mm * 1000.0) as i64, (hi_mm * 1000.0) as i64) * UNITS_PER_UM
    }
    pub fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.range(0, v.len() as i64) as usize]
    }
}

/// Objects the budget counts: pads, vias, tracks, arcs, fills, regions, polygon fill shapes.
pub fn object_count(b: &Board) -> usize {
    b.pads().len()
        + b.vias().len()
        + b.tracks().len()
        + b.arcs().len()
        + b.fills().len()
        + b.regions().len()
        + b.polygons()
            .iter()
            .map(|p| p.fill.as_ref().map_or(0, |f| f.len()))
            .sum::<usize>()
}

/// Rounded-rectangle contour with CCW arc corners.
pub fn rounded_rect(r: Rect, rad: Coord) -> Contour {
    let (x0, y0, x1, y1) = (r.min.x, r.min.y, r.max.x, r.max.y);
    let arc = |cx, cy| {
        Some(tr_model::ArcEdge {
            center: Point::new(cx, cy),
            ccw: true,
        })
    };
    let v = |x, y, a| Vertex {
        p: Point::new(x, y),
        arc: a,
    };
    Contour {
        vertices: vec![
            v(x0 + rad, y0, None),
            v(x1 - rad, y0, arc(x1 - rad, y0 + rad)),
            v(x1, y0 + rad, None),
            v(x1, y1 - rad, arc(x1 - rad, y1 - rad)),
            v(x1 - rad, y1, None),
            v(x0 + rad, y1, arc(x0 + rad, y1 - rad)),
            v(x0, y1 - rad, None),
            v(x0, y0 + rad, arc(x0 + rad, y0 + rad)),
        ],
    }
}

/// A board with `copper` layers and roughly `objects` objects.
pub fn synth_board(seed: u64, copper: u8, objects: usize) -> Board {
    synth_board_variant(seed, copper, objects).0
}

/// Same, plus an assembly variant with every 17th component not fitted.
pub fn synth_board_variant(seed: u64, copper: u8, objects: usize) -> (Board, Variant) {
    let mut r = Rng::new(seed);
    let (w, h) = (200.0, 150.0);
    let mut b = BoardBuilder::new(copper, mm(1.6));
    b.name(format!("synth{seed}"));
    if copper >= 4 {
        // L2 is a GND plane (negative layer): exercises anti-pads, reliefs, split lines.
        let mut st = tr_model::Stackup::simple(copper, mm(1.6));
        for e in &mut st.entries {
            if let tr_model::StackEntry::Copper {
                index: 1,
                kind,
                plane_net,
                ..
            } = e
            {
                *kind = tr_model::CopperKind::Plane;
                *plane_net = Some("GND".into());
            }
        }
        b.stackup(st);
    }
    b.outline(rounded_rect(
        Rect::new(Point::ORIGIN, Point::mm(w, h)),
        mm(3.0),
    ));
    b.add_cutout(Contour::rect(Rect::new(
        Point::mm(95.0, 70.0),
        Point::mm(105.0, 80.0),
    )));
    b.origin(Point::mm(5.0, 5.0));
    b.add_rule(
        "mask",
        1,
        tr_model::Scope::All,
        tr_model::Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: mm(0.05),
        },
    );
    b.add_rule(
        "paste",
        1,
        tr_model::Scope::All,
        tr_model::Scope::All,
        RuleKind::PasteMaskExpansion {
            expansion: mm(-0.025),
        },
    );
    let nets: Vec<_> = (0..(objects / 20).max(4))
        .map(|i| match i {
            0 => b.net("GND"),
            1 => b.net("+3V3"),
            2 => b.net("A,B*C"), // attribute escaping
            _ => b.net(&format!("N{i}")),
        })
        .collect();
    let net = |r: &mut Rng| Some(nets[r.range(0, nets.len() as i64) as usize]);
    let last = copper - 1;
    let mut variant = Variant::default();
    let mut comp = 0usize;
    let mut pads = 0usize;

    // ~30 % pads in components.
    while pads < objects * 30 / 100 {
        comp += 1;
        let kind = r.range(0, 12);
        let at = Point::new(r.coord(8.0, w - 30.0), r.coord(8.0, h - 30.0));
        let pre = match kind {
            0..=5 => "R",
            6..=8 => "U",
            9 => "J",
            10 => "D",
            _ => "MH",
        };
        let des = format!("{pre}{comp}");
        let side = if r.range(0, 4) == 0 && kind < 9 {
            Side::Bottom
        } else {
            Side::Top
        };
        let rot = if kind >= 9 {
            0.0
        } else {
            r.pick(&[0.0, 90.0, 180.0, 270.0, 45.0, 30.0])
        };
        let (value, fp) = match kind {
            0..=2 => (["10k", "4k7", "100R", "1k"][comp % 4], "R0603"),
            3..=5 => (["22R", "47k", "10k"][comp % 3], "R0805"),
            6..=8 => (["MCU-A", "OPAMP-Q", "LDO-3V3"][comp % 3], "SOIC16"),
            9 => ("HDR-1x8", "PINHDR_1x8_2.54"),
            10 => ("LED-G", "LED_CUSTOM"),
            _ => ("MH3.2", "MOUNT_3.2"),
        };
        let c = b.add_component(&des, fp, at, rot, side);
        {
            let cm = b.component_mut(c).expect("just added");
            cm.comment = value.into();
            cm.parameters.insert("MPN".into(), format!("SYN-{fp}"));
        }
        if comp.is_multiple_of(17) {
            variant.not_fitted.insert(des.clone());
        }
        if (6..=8).contains(&kind) {
            // extruded body (assembly outline), rotated with the part
            let ol = tr_model::Contour::rect(tr_model::Rect::new(
                at - Point::mm(2.0, 5.2),
                at + Point::mm(2.0, 5.2),
            ))
            .rotated(at, rot);
            let ov = Layer::Overlay(side);
            let body = b.add_body(
                Some(c),
                ov,
                side,
                tr_model::BodyModel::Extruded,
                at,
                [0.0, 0.0, rot],
                0,
            );
            if let Some(bm) = b.body_mut(body) {
                bm.outline = ol;
                bm.overall = mm(1.75);
            }
        }
        let pins: i64 = match kind {
            0..=5 => 2,
            6..=8 => 16,
            9 => 8,
            10 => 2,
            _ => 1,
        };
        let layer = Layer::Copper(if side == Side::Top { 0 } else { last });
        let pitch = if kind >= 6 { mm(1.27) } else { mm(1.9) };
        for p in 0..pins {
            // bottom parts: footprint mirrored in Y first, then rotated (tr-model 0.13.1 `Component` convention =
            // RefEDA's own flip; the pins lie on the local x axis, so the mirror leaves them – and the x offset below – in
            // place; before 0.13.1 they were mirrored in X)
            let pos = at + Point::new(p * pitch, 0).rotated(Point::ORIGIN, rot);
            let name = (p + 1).to_string();
            let simple = |k, x: f64, y: f64| PadShape::Simple {
                kind: k,
                size_x: mm(x),
                size_y: mm(y),
                offset: Point::ORIGIN,
            };
            let id = match kind {
                0..=2 => b.add_smd_pad(
                    Some(c),
                    &name,
                    pos,
                    layer,
                    simple(PadShapeKind::Rect, 0.9, 1.0),
                    net(&mut r),
                ),
                3..=5 => {
                    let k = if p == 0 && kind == 5 {
                        PadShapeKind::Chamfered {
                            chamfer_pct: 50,
                            corners: 0b0101,
                        }
                    } else {
                        PadShapeKind::RoundedRect { radius_pct: 50 }
                    };
                    b.add_smd_pad(Some(c), &name, pos, layer, simple(k, 0.9, 1.0), net(&mut r))
                }
                6..=8 => {
                    let mut s = simple(PadShapeKind::Round, 1.5, 0.5);
                    if let PadShape::Simple { offset, .. } = &mut s {
                        *offset = Point::mm(0.1, 0.0);
                    }
                    b.add_smd_pad(Some(c), &name, pos, layer, s, net(&mut r))
                }
                9 => {
                    let s = if p == 0 {
                        simple(PadShapeKind::Rect, 1.7, 1.7)
                    } else if p == 7 {
                        simple(PadShapeKind::Octagon, 1.7, 1.7)
                    } else {
                        PadShape::round(mm(1.7))
                    };
                    let mut hole = Hole::round(mm(1.0), true);
                    if p == 4 {
                        hole.kind = HoleKind::Slot {
                            length: mm(1.6),
                            rotation: 90.0,
                        };
                    }
                    b.add_th_pad(Some(c), &name, pos, s, hole, net(&mut r))
                }
                10 => {
                    // Custom pad: half disc + rectangle, with a small square hole in the copper.
                    let mut outer =
                        Contour::from_points([Point::mm(-0.6, -0.5), Point::mm(0.0, -0.5)]);
                    outer.vertices[1].arc = Some(tr_model::ArcEdge {
                        center: Point::mm(0.0, 0.0),
                        ccw: true,
                    });
                    outer.vertices.push(Vertex::line(Point::mm(0.0, 0.5)));
                    outer.vertices.push(Vertex::line(Point::mm(-0.6, 0.5)));
                    let mut sh = Shape::new(outer);
                    sh.holes.push(Contour::rect(Rect::new(
                        Point::mm(-0.4, -0.1),
                        Point::mm(-0.2, 0.1),
                    )));
                    b.add_smd_pad(
                        Some(c),
                        &name,
                        pos,
                        layer,
                        PadShape::Custom { shape: sh },
                        net(&mut r),
                    )
                }
                _ => b.add_th_pad(
                    Some(c),
                    &name,
                    pos,
                    PadShape::round(mm(3.2)),
                    Hole::round(mm(3.2), false),
                    None,
                ),
            };
            b.pad_mut(id).expect("just added").rotation = rot;
            pads += 1;
        }
        // Silkscreen box per component (on its side).
        let silk = Layer::Overlay(side);
        let len = pitch * (pins - 1);
        let corners = [
            Point::new(-mm(1.5), -mm(1.5)),
            Point::new(len + mm(1.5), -mm(1.5)),
            Point::new(len + mm(1.5), mm(1.5)),
            Point::new(-mm(1.5), mm(1.5)),
        ]
        .map(|q| at + q.rotated(Point::ORIGIN, rot));
        for i in 0..4 {
            b.add_track(silk, corners[i], corners[(i + 1) % 4], mm(0.15), None);
        }
        if comp % 50 == 1 {
            b.add_text(silk, at, mm(1.0), &des);
        } else if comp % 50 == 2 || comp % 50 == 3 {
            // owned designator / comment special strings, turned with the part, mirrored on the bottom
            let (s, role) = if comp % 50 == 2 {
                (".Designator", tr_model::TextRole::Designator)
            } else {
                (".Comment", tr_model::TextRole::Comment)
            };
            let t = b.add_text(silk, at + Point::new(0, mm(2.0)), mm(0.8), s);
            let tm = b.text_mut(t).expect("just added");
            tm.component = Some(c);
            tm.role = role;
            tm.rotation = rot;
            tm.mirrored = side == Side::Bottom;
            tm.stroke_width = mm(0.12);
        }
    }
    // ~10 % vias; blind / buried spans on ≥ 4 layers.
    for i in 0..objects * 10 / 100 {
        let p = Point::new(r.coord(2.0, w - 2.0), r.coord(2.0, h - 2.0));
        let d = r.pick(&[mm(0.6), mm(0.8)]);
        let hole = r.pick(&[mm(0.3), mm(0.4)]);
        let n = net(&mut r);
        let v = if copper >= 4 && i % 10 == 0 {
            b.add_via_span(p, mm(0.45), mm(0.2), 0, 1, n)
        } else if copper >= 6 && i % 10 == 1 {
            b.add_via_span(p, mm(0.45), mm(0.2), 2, copper - 3, n)
        } else {
            b.add_via(p, d, hole, n)
        };
        if i % 7 == 0 {
            b.via_mut(v).expect("just added").tented_top = true;
        }
    }
    // ~45 % tracks.
    for _ in 0..objects * 45 / 100 {
        let l = Layer::Copper(r.range(0, copper as i64) as u8);
        let a = Point::new(r.coord(2.0, w - 8.0), r.coord(2.0, h - 8.0));
        let len = r.coord(0.5, 5.0);
        let e = match r.range(0, 3) {
            0 => Point::new(a.x + len, a.y),
            1 => Point::new(a.x, a.y + len),
            _ => Point::new(a.x + len, a.y + len),
        };
        let wd = r.pick(&[mm(0.15), mm(0.2), mm(0.254), mm(0.5)]);
        b.add_track(l, a, e, wd, net(&mut r));
    }
    // ~10 % arcs: quarter / half / full / arbitrary.
    for i in 0..objects * 10 / 100 {
        let l = Layer::Copper(r.range(0, copper as i64) as u8);
        let c = Point::new(r.coord(8.0, w - 8.0), r.coord(8.0, h - 8.0));
        let rad = r.coord(0.5, 5.0);
        let (s, e) = match i % 8 {
            0 => (0.0, 0.0),
            1 => (30.0, 75.0),
            2 => (300.0, 20.0),
            _ => {
                let s = 90.0 * r.range(0, 4) as f64;
                (s, s + 90.0 * r.range(1, 3) as f64)
            }
        };
        b.add_arc(l, c, rad, s, e, mm(0.2), net(&mut r));
    }
    // Rest: fills, regions (some with holes), polygon fills.
    let have = object_count(b.board());
    let rest = objects.saturating_sub(have).max(objects * 5 / 100);
    for i in 0..rest {
        let l = Layer::Copper(r.range(0, copper as i64) as u8);
        let (x, y) = (r.coord(2.0, w - 14.0), r.coord(2.0, h - 14.0));
        let (dx, dy) = (r.coord(2.0, 10.0), r.coord(2.0, 10.0));
        match i % 5 {
            0 => {
                let rot = r.pick(&[0.0, 0.0, 30.0]);
                b.add_fill(
                    l,
                    Point::new(x, y),
                    Point::new(x + dx, y + dy),
                    rot,
                    Some(nets[0]),
                );
            }
            1 | 2 => {
                let mut sh = Shape::new(Contour::from_points([
                    Point::new(x, y),
                    Point::new(x + dx, y),
                    Point::new(x + dx, y + dy),
                    Point::new(x, y + dy / 2),
                ]));
                if i % 5 == 2 {
                    let hx = x + dx / 2;
                    let hy = y + dy / 4;
                    sh.holes.push(Contour::rect(Rect::new(
                        Point::new(hx - dx / 8, hy - dy / 16),
                        Point::new(hx + dx / 8, hy + dy / 16),
                    )));
                }
                b.add_region(l, sh, RegionKind::Copper, Some(nets[0]));
            }
            3 => {
                let id = b.add_polygon(
                    &format!("P{i}"),
                    l,
                    Contour::rect(Rect::new(Point::new(x, y), Point::new(x + dx, y + dy))),
                    Some(nets[1]),
                    PourSettings::default(),
                );
                let mut sh = Shape::new(Contour::rect(Rect::new(
                    Point::new(x, y),
                    Point::new(x + dx, y + dy),
                )));
                sh.holes.push(Contour::circle(
                    Point::new(x + dx / 2, y + dy / 2),
                    dx.min(dy) / 4,
                ));
                b.polygon_mut(id).expect("just added").fill = Some(vec![sh]);
            }
            _ => {
                // Region with an arc edge, no hole (exact G02/G03 inside G36).
                let mut c = Contour::from_points([
                    Point::new(x, y),
                    Point::new(x + dx, y),
                    Point::new(x + dx, y + dy),
                ]);
                c.vertices[1].arc = Some(tr_model::ArcEdge {
                    center: Point::new(x + dx, y + dy / 2),
                    ccw: true,
                });
                b.add_region(
                    Layer::Copper(r.range(0, copper as i64) as u8),
                    Shape::new(c),
                    RegionKind::Copper,
                    Some(nets[0]),
                );
            }
        }
    }
    // Board-level texts: full printable charset on the top silk, copper text, rotated / TrueType / barcode texts.
    let all: String = (32u8..127).map(char::from).collect();
    let (t0, t1) = all.split_at(48);
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mm(1.0), mm(h - 1.5)),
        mm(1.0),
        &format!("{t0}\n{t1}"),
    );
    let ct = b.add_text(
        Layer::Copper(0),
        Point::new(mm(1.0), mm(0.5)),
        mm(1.2),
        "ES-OUT REV 1.0",
    );
    b.text_mut(ct).expect("just added").stroke_width = mm(0.2);
    let rt = b.add_text(
        Layer::Overlay(Side::Bottom),
        Point::new(mm(w - 2.0), mm(5.0)),
        mm(1.5),
        "BOTTOM 45",
    );
    {
        let t = b.text_mut(rt).expect("just added");
        t.rotation = 45.0;
        t.mirrored = true;
    }
    let tt = b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mm(w / 2.0), mm(1.0)),
        mm(1.0),
        "TrueType 10\u{b5}F",
    );
    b.text_mut(tt).expect("just added").font = tr_model::Font::TrueType {
        name: "Arial".into(),
        bold: false,
        italic: false,
    };
    let bc = b.add_text(
        Layer::Overlay(Side::Top),
        Point::new(mm(w / 2.0), mm(3.0)),
        mm(2.0),
        "12345",
    );
    b.text_mut(bc).expect("just added").font = tr_model::Font::Barcode {
        kind: "Code39".into(),
    };
    (b.build(), variant)
}

/// Tiny 4-layer board, 20 × 10 mm, GND plane on L2: a GND via at (5, 5) (relief) and a SIG via at (15, 5)
/// (anti-pad), both 0.3 mm holes – used by the plane pixel tests.
pub fn plane_test_board() -> Board {
    let mut b = BoardBuilder::new(4, mm(1.6));
    let mut st = tr_model::Stackup::simple(4, mm(1.6));
    if let tr_model::StackEntry::Copper {
        kind, plane_net, ..
    } = &mut st.entries[2]
    {
        *kind = tr_model::CopperKind::Plane;
        *plane_net = Some("GND".into());
    }
    b.stackup(st);
    b.name("plane_test");
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(20.0, 10.0),
    )));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_via(Point::mm(5.0, 5.0), mm(0.6), mm(0.3), Some(gnd));
    b.add_via(Point::mm(15.0, 5.0), mm(0.6), mm(0.3), Some(sig));
    b.build()
}

/// The same board with every through-hole pad flagged `remove_unused_inner` (exercises `crate::unused`).
pub fn with_unused_inner_removed(board: Board) -> Board {
    let ids: Vec<_> = board
        .pads()
        .iter()
        .filter(|p| !p.is_smd())
        .map(|p| p.id)
        .collect();
    let mut b = BoardBuilder::from_board(board);
    for id in ids {
        if let Some(tr_model::PadStack::Through {
            remove_unused_inner,
            ..
        }) = b.pad_mut(id).map(|p| &mut p.stack)
        {
            *remove_unused_inner = true;
        }
    }
    b.build()
}

#[cfg(test)]
mod t {
    #[test]
    fn deterministic_and_sized() {
        let a = super::synth_board(3, 6, 2000);
        let b = super::synth_board(3, 6, 2000);
        assert_eq!(a.pads().len(), b.pads().len());
        assert_eq!(a.tracks().as_slice(), b.tracks().as_slice());
        let n = super::object_count(&a);
        assert!((2000..2600).contains(&n), "{n}");
    }
}
