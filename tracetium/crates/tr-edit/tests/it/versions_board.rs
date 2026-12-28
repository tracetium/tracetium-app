//! Two versions of a board compared object by object: nothing between a board and itself, one difference for one edit.
use tr_edit::versions::{boards, Change, Difference, ObjRef};
use tr_model::{
    mm, Board, BoardBuilder, Contour, Hole, Layer, PadShape, Point, PourSettings, Rect, Side,
};

fn board() -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 80.0)));
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    b.net("SPARE");
    for (n, x) in [("R1", 10.0), ("R2", 30.0)] {
        let c = b.add_component(n, "R0603", Point::mm(x, 10.0), 0.0, Side::Top);
        for (pad, dx, net) in [("1", -1.0, gnd), ("2", 1.0, sig)] {
            let land = PadShape::rect(mm(0.8), mm(0.9));
            let at = Point::mm(x + dx, 10.0);
            b.add_smd_pad(Some(c), pad, at, Layer::Copper(0), land, Some(net));
        }
        let t = b.add_track(
            Layer::Overlay(Side::Top),
            Point::mm(x - 1.0, 11.0),
            Point::mm(x + 1.0, 11.0),
            mm(0.15),
            None,
        );
        b.track_mut(t).unwrap().component = Some(c);
    }
    let top = Layer::Copper(0);
    b.add_track(
        top,
        Point::mm(11.0, 10.0),
        Point::mm(20.0, 10.0),
        mm(0.3),
        Some(sig),
    );
    b.add_track(
        top,
        Point::mm(20.0, 10.0),
        Point::mm(29.0, 10.0),
        mm(0.3),
        Some(sig),
    );
    b.add_arc(
        top,
        Point::mm(50.0, 50.0),
        mm(5.0),
        0.0,
        90.0,
        mm(0.3),
        Some(gnd),
    );
    b.add_via(Point::mm(60.0, 10.0), mm(0.6), mm(0.3), Some(gnd));
    b.add_via(Point::mm(70.0, 10.0), mm(0.6), mm(0.3), Some(gnd));
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 70.0),
        mm(1.5),
        "REV A",
    );
    let hole = Hole::round(mm(3.2), false);
    b.add_th_pad(
        None,
        "H1",
        Point::mm(95.0, 75.0),
        PadShape::round(mm(3.2)),
        hole,
        None,
    );
    let area = Contour::rect(Rect::new(Point::mm(40.0, 20.0), Point::mm(90.0, 60.0)));
    b.add_polygon("POUR", top, area, Some(gnd), PourSettings::default());
    b.build()
}

fn edited(f: impl FnOnce(&mut BoardBuilder)) -> Board {
    let mut b = BoardBuilder::from_board(board());
    f(&mut b);
    b.build()
}

fn one(v: Vec<Difference>) -> Difference {
    assert_eq!(v.len(), 1, "{v:#?}");
    v.into_iter().next().unwrap()
}

#[test]
fn a_board_does_not_differ_from_itself() {
    assert_eq!(boards(&board(), &board()), []);
}

type Edit = Box<dyn FnOnce(&mut BoardBuilder)>;

#[test]
fn each_edit_is_one_difference_that_says_what_changed() {
    let r1 = |b: &BoardBuilder| b.board().component_by_designator("R1").unwrap().id;
    let free_track = |b: &BoardBuilder| {
        let t = b.board().tracks().iter().find(|t| t.component.is_none());
        t.unwrap().id
    };
    let cases: Vec<(&str, Edit)> = vec![
        (
            "R1 moved 2.000 mm",
            Box::new(move |b| {
                let c = r1(b);
                b.translate(c, Point::mm(2.0, 0.0));
            }),
        ),
        (
            "R1 rotation 0.00° → 90.00°",
            Box::new(move |b| {
                let c = r1(b);
                b.rotate_component(c, Point::mm(10.0, 10.0), 90.0);
            }),
        ),
        (
            "R1 rotation 0.00° → 33.00°",
            Box::new(move |b| {
                let c = r1(b);
                b.rotate_component(c, Point::mm(10.0, 10.0), 33.0);
            }),
        ),
        (
            "R1 comment (empty) → 10k",
            Box::new(move |b| {
                let c = r1(b);
                b.component_mut(c).unwrap().comment = "10k".into();
            }),
        ),
        (
            "R1 designator R1 → R9",
            Box::new(move |b| {
                // no schematic link on this board: paired by footprint and place
                let c = r1(b);
                b.component_mut(c).unwrap().designator = "R9".into();
            }),
        ),
        (
            "R1 pad 2 shape Rect 0.8000 × 0.9000 mm → Rect 1.2000 × 0.9000 mm",
            Box::new(move |b| {
                let c = r1(b);
                let p = b.board().pads_of(c).find(|p| p.name == "2").unwrap().id;
                b.pad_mut(p).unwrap().stack = tr_model::PadStack::Smd {
                    layer: Layer::Copper(0),
                    shape: PadShape::rect(mm(1.2), mm(0.9)),
                };
            }),
        ),
        (
            "R1 pad 1 moved",
            Box::new(move |b| {
                let c = r1(b);
                let p = b.board().pads_of(c).next().unwrap().id;
                b.pad_mut(p).unwrap().position = Point::mm(8.9, 10.0);
            }),
        ),
        (
            "R1 track: 1 changed",
            Box::new(move |b| {
                let c = r1(b);
                let t = b.board().tracks().iter().find(|t| t.component == Some(c));
                let t = t.unwrap().id;
                b.track_mut(t).unwrap().width = mm(0.2);
            }),
        ),
        (
            "Track Top Layer width 0.3000 mm → 0.5000 mm",
            Box::new(move |b| {
                let t = free_track(b);
                b.track_mut(t).unwrap().width = mm(0.5);
            }),
        ),
        (
            "Track Top Layer end moved",
            Box::new(move |b| {
                let t = free_track(b);
                b.track_mut(t).unwrap().start = Point::mm(11.0, 12.0);
            }),
        ),
        (
            "Via diameter 0.6000 mm → 0.8000 mm",
            Box::new(|b| {
                let v = b.board().vias().iter().next().unwrap().id;
                b.via_mut(v).unwrap().diameter = mm(0.8);
            }),
        ),
        (
            "Via moved 1.000 mm",
            Box::new(|b| {
                let v = b.board().vias().iter().next().unwrap().id;
                b.via_mut(v).unwrap().position = Point::mm(61.0, 10.0);
            }),
        ),
        (
            "Text REV A text REV A → REV B",
            Box::new(|b| {
                let t = b.board().texts().iter().next().unwrap().id;
                b.text_mut(t).unwrap().text = "REV B".into();
            }),
        ),
        (
            "Pad H1 hole 3.2000 mm not plated → 3.2000 mm plated",
            Box::new(|b| {
                let p = b.board().pads().iter().find(|p| p.name == "H1").unwrap().id;
                let h = b.pad_mut(p).unwrap().hole.as_mut().unwrap();
                h.plated = true;
            }),
        ),
        (
            "Polygon POUR remove dead copper yes → no",
            Box::new(|b| {
                let p = b.board().polygons().iter().next().unwrap().id;
                let p = b.polygon_mut(p).unwrap();
                p.settings.remove_dead_copper = false;
            }),
        ),
        (
            "Polygon POUR poured copper changed",
            Box::new(|b| {
                let p = b.board().polygons().iter().next().unwrap().id;
                let p = b.polygon_mut(p).unwrap();
                p.fill = Some(vec![tr_model::Shape::new(p.outline.clone())]);
            }),
        ),
        (
            "Board Outline size 100.000 × 80.000 mm → 100.000 × 90.000 mm",
            Box::new(|b| {
                b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 90.0)));
            }),
        ),
        (
            "Net SPARE name SPARE → SPARE2",
            Box::new(|b| {
                // no pad says which net it was: removed and added, see below
                let n = b.board().net_by_name("SPARE").unwrap().id;
                b.net_mut(n).unwrap().name = "SPARE2".into();
            }),
        ),
        (
            "Net SIG name SIG → CLK",
            Box::new(|b| {
                let n = b.board().net_by_name("SIG").unwrap().id;
                b.net_mut(n).unwrap().name = "CLK".into();
            }),
        ),
    ];
    for (said, edit) in cases {
        let v = boards(&board(), &edited(edit));
        if said.starts_with("Net SPARE") {
            let v: Vec<_> = v.iter().map(|d| (d.change, d.title())).collect();
            let want = [
                (Change::Removed, "Net SPARE".to_string()),
                (Change::Added, "Net SPARE2".to_string()),
            ];
            assert_eq!(v, want);
            continue;
        }
        let d = one(v);
        assert_eq!((d.change, d.summary().as_str()), (Change::Changed, said));
        assert!(d.kind == "Net" || d.old.is_some() && d.new.is_some());
    }
}

#[test]
fn a_part_on_the_other_side_is_one_difference() {
    let v = boards(
        &board(),
        &edited(|b| {
            let c = b.board().component_by_designator("R1").unwrap().id;
            b.flip_component(c, mm(10.0));
        }),
    );
    let s = one(v).summary();
    assert!(s.contains("side Top → Bottom") && !s.contains("pad"), "{s}");
}

#[test]
fn an_object_of_one_version_is_removed_or_added() {
    let less = edited(|b| {
        let v = b.board().vias().iter().next().unwrap().id;
        b.remove(v);
    });
    let d = one(boards(&board(), &less));
    assert_eq!((d.change, d.title().as_str()), (Change::Removed, "Via"));
    assert!(matches!(d.old, Some(ObjRef::Board(_))) && d.new.is_none());
    assert_eq!(d.at, Some(Point::mm(60.0, 10.0)));
    let d = one(boards(&less, &board()));
    assert_eq!((d.change, d.title().as_str()), (Change::Added, "Via"));
    // a whole part goes as one
    let less = edited(|b| {
        let c = b.board().component_by_designator("R2").unwrap().id;
        b.remove(c);
    });
    let d = one(boards(&board(), &less));
    assert_eq!(
        (d.change, d.title().as_str()),
        (Change::Removed, "Component R2")
    );
}

#[test]
fn a_track_written_from_its_other_end_is_no_difference() {
    let turned = edited(|b| {
        let t = b.board().tracks().iter().find(|t| t.component.is_none());
        let t = t.unwrap().id;
        let t = b.track_mut(t).unwrap();
        (t.start, t.end) = (t.end, t.start);
    });
    assert_eq!(boards(&board(), &turned), []);
}

/// Two equal vias moved: which one is which cannot be known, so nothing is claimed.
#[test]
fn what_cannot_be_paired_is_removed_and_added() {
    let v = boards(
        &board(),
        &edited(|b| {
            let ids: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
            for (n, id) in ids.into_iter().enumerate() {
                b.via_mut(id).unwrap().position = Point::mm(65.0 + n as f64, 30.0);
            }
        }),
    );
    let n = |c: Change| v.iter().filter(|d| d.change == c).count();
    assert_eq!((n(Change::Removed), n(Change::Added), v.len()), (2, 2, 4));
}

/// Another program writes the same outline from another corner and the other way round.
#[test]
fn an_outline_written_the_other_way_round_is_no_difference() {
    let arc = |c: Point, ccw: bool| Some(tr_model::ArcEdge { center: c, ccw });
    let at = Point::mm;
    let corner = at(20.0, 20.0);
    let v = |p: Point, arc| tr_model::Vertex { p, arc };
    let one = Contour {
        vertices: vec![
            v(at(0.0, 0.0), None),
            v(at(30.0, 0.0), None),
            v(at(30.0, 20.0), arc(corner, true)),
            v(at(20.0, 30.0), None),
            v(at(0.0, 30.0), None),
        ],
    };
    let other = Contour {
        vertices: vec![
            v(at(20.0, 30.0), arc(corner, false)),
            v(at(30.0, 20.0), None),
            v(at(30.0, 0.0), None),
            v(at(0.0, 0.0), None),
            v(at(0.0, 30.0), None),
        ],
    };
    let with = |c: &Contour| {
        edited(|b| {
            b.outline(c.clone());
            b.add_region(
                Layer::Copper(0),
                tr_model::Shape::new(c.clone()),
                tr_model::RegionKind::Copper,
                None,
            );
        })
    };
    assert_eq!(boards(&with(&one), &with(&other)), []);
    // the arc bulging the other way is a difference
    let mut dented = one.clone();
    dented.vertices[2].arc = arc(at(30.0, 30.0), false);
    assert_eq!(boards(&with(&one), &with(&dented)).len(), 2);
}

/// A rule says which of its values changed; what every record carries says nothing.
#[test]
fn a_changed_rule_names_its_values() {
    let with = |gap: &str, layer: &str| {
        edited(|b| {
            let r = [
                ("LAYER", layer),
                ("RULEKIND", "Clearance"),
                ("SCOPE1EXPRESSION", "All"),
                ("SCOPE2EXPRESSION", "All"),
                ("NAME", "Clearance"),
                ("ENABLED", "TRUE"),
                ("PRIORITY", "1"),
                ("GAP", gap),
            ];
            let r = r.map(|(k, v)| (k.to_string(), v.to_string()));
            b.add_rule_record(Some(0), r.to_vec());
        })
    };
    let d = one(boards(&with("10mil", "TOP"), &with("8mil", "UNKNOWN")));
    assert_eq!(d.summary(), "Design Rule Clearance GAP 10mil → 8mil");
    assert_eq!(boards(&with("10mil", "TOP"), &with("10mil", "UNKNOWN")), []);
}

/// Two rules of one name are two rules: a change of the first one is not lost behind the second.
#[test]
fn rules_of_one_name_are_compared_one_by_one() {
    let with = |gaps: &[&str]| {
        edited(|b| {
            for gap in gaps {
                let r = [
                    ("RULEKIND", "Clearance"),
                    ("NAME", "Clearance"),
                    ("GAP", gap),
                ];
                let r = r.map(|(k, v)| (k.to_string(), v.to_string()));
                b.add_rule_record(Some(0), r.to_vec());
            }
        })
    };
    let d = one(boards(&with(&["10mil", "5mil"]), &with(&["8mil", "5mil"])));
    assert_eq!(d.summary(), "Design Rule Clearance GAP 10mil → 8mil");
    let d = one(boards(&with(&["10mil", "5mil"]), &with(&["10mil"])));
    assert_eq!(d.change, Change::Removed);
}

#[test]
fn a_neck_width_taken_from_the_rules_is_a_change() {
    let d = one(boards(
        &board(),
        &edited(|b| {
            let id = b.board().polygons().iter().next().unwrap().id;
            b.polygon_mut(id).unwrap().settings.neck_from_rule = true;
        }),
    ));
    assert_eq!(d.summary(), "Polygon POUR neck from the rules no → yes");
}

/// A damaged file can name any place: a part at the end of the number range is compared like every other.
#[test]
fn places_at_the_end_of_the_range_are_compared() {
    let r1 = |b: &BoardBuilder| b.board().component_by_designator("R1").unwrap().id;
    let ends = [i64::MIN, -i64::MAX, i64::MAX];
    for (x, y) in ends.iter().flat_map(|x| ends.map(|y| (*x, y))) {
        let far = Point::new(x, y);
        for turn in [0.0, 30.0, 90.0, 180.0, 270.0] {
            let part = edited(|b| {
                let c = b.component_mut(r1(b)).unwrap();
                (c.position, c.rotation) = (far, turn);
            });
            assert_eq!(boards(&part, &part), [], "{far:?}");
            for d in [boards(&board(), &part), boards(&part, &board())] {
                let d = one(d);
                assert_eq!((d.change, d.name.as_str()), (Change::Changed, "R1"));
                assert!(d.summary().contains("moved"), "{}", d.summary());
            }
        }
        // every kind of free object too
        let all = edited(|b| {
            let top = Layer::Copper(0);
            b.add_track(top, far, Point::new(y, x), mm(0.3), None);
            b.add_via(far, mm(0.6), mm(0.3), None);
            b.add_arc(top, far, mm(5.0), 0.0, 90.0, mm(0.3), None);
            b.add_text(Layer::Overlay(Side::Top), far, mm(1.0), "FAR");
            let ring = Contour::from_points([Point::ORIGIN, far, Point::new(y, 0)]);
            b.add_polygon("FAR", top, ring, None, PourSettings::default());
        });
        assert_eq!(boards(&all, &all), [], "{far:?}");
        assert_eq!(boards(&board(), &all).len(), 5, "{far:?}");
        assert_eq!(boards(&all, &board()).len(), 5, "{far:?}");
    }
}

/// A logo: thousands of nameless lines of one part, all changed. Each is looked for near its place only.
#[test]
fn timing_a_part_with_thousands_of_changed_lines_is_compared_in_time() {
    let logo = |width: f64, side: Side| {
        edited(|b| {
            let c = b.add_component("LOGO", "LOGO", Point::mm(50.0, 40.0), 0.0, side);
            for i in 0..8000 {
                let at = Point::mm(f64::from(i % 100) * 0.1, f64::from(i / 100) * 0.1);
                let to = at + Point::mm(0.05, 0.0);
                let t = b.add_track(Layer::Overlay(side), at, to, mm(width), None);
                b.track_mut(t).unwrap().component = Some(c);
            }
        })
    };
    let (old, new) = (logo(0.1, Side::Top), logo(0.2, Side::Top));
    let start = std::time::Instant::now();
    assert_eq!(
        one(boards(&old, &new)).summary(),
        "LOGO track: 8000 changed"
    );
    let under = logo(0.2, Side::Bottom);
    let d = one(boards(&old, &under));
    assert!(d.summary().contains("track: 8000 changed"), "{d:?}");
    let took = start.elapsed();
    println!("8000 lines twice: {took:?}");
    assert!(took.as_secs_f64() < 5.0, "{took:?}");
}

/// How a pad or a via joins a pour is compared with all its values, and so is the unit of the board.
#[test]
fn connections_set_on_an_object_and_the_unit_are_compared() {
    use tr_model::{ConnectDetail, ConnectStyle, LayerConnect};
    let via = |angle: f64| {
        edited(|b| {
            let id = b.board().vias().iter().next().unwrap().id;
            let v = b.via_mut(id).unwrap();
            v.connect = Some(ConnectStyle::NoConnect);
            v.connect_detail.angle = Some(angle);
        })
    };
    let pad = |gap: i64| {
        edited(|b| {
            let id = b.board().pads().iter().last().unwrap().id;
            b.pad_mut(id).unwrap().layer_connects.top = Some(LayerConnect {
                style: ConnectStyle::NoConnect,
                detail: ConnectDetail {
                    closed_gap: Some(gap),
                    ..Default::default()
                },
            });
        })
    };
    for (old, new, what) in [
        (board(), via(45.0), "Via"),
        (via(45.0), via(90.0), "Via"),
        (board(), pad(mm(0.2)), "Pad H1"),
        (pad(mm(0.2)), pad(mm(0.3)), "Pad H1"),
    ] {
        let d = one(boards(&old, &new));
        assert_eq!(d.summary(), format!("{what} connection changed"));
    }
    let mil = edited(|b| {
        b.shows_mil(true);
    });
    assert_eq!(one(boards(&board(), &mil)).summary(), "Board unit mm → mil");
}

/// A rectangle is compared by its corners: a quarter turn shows, half a turn is the same copper.
#[test]
fn a_turned_fill_is_a_change_and_half_a_turn_is_none() {
    let with = |angle: f64| {
        edited(|b| {
            b.add_fill(
                Layer::Copper(0),
                Point::mm(10.0, 30.0),
                Point::mm(20.0, 32.0),
                angle,
                None,
            );
        })
    };
    // 45° and 135°: the boxes around both are the same
    let d = one(boards(&with(45.0), &with(135.0)));
    assert_eq!((d.kind.as_str(), d.details.len()), ("Fill", 1), "{d:?}");
    assert_eq!(d.details[0].text(), "rotated");
    for angle in [0.0, 45.0, 90.0] {
        assert_eq!(boards(&with(angle), &with(angle + 180.0)), [], "{angle}");
    }
}

/// A free-form land: the direction of an arc is a change, the corner it is written from is none, and a corner that
/// goes from one hole to the other is a change.
#[test]
fn a_free_form_land_is_compared_by_its_shape() {
    use tr_model::{ArcEdge, Shape, Vertex};
    let with = |shape: Shape| {
        edited(|b| {
            let land = PadShape::Custom { shape };
            b.add_smd_pad(
                None,
                "X1",
                Point::mm(10.0, 30.0),
                Layer::Copper(0),
                land,
                None,
            );
        })
    };
    let bowl = |ccw: bool, from: usize| {
        let mut c = Contour::from_points(
            [(-1.0, 0.0), (1.0, 0.0), (1.0, 2.0), (-1.0, 2.0)].map(|(x, y)| Point::mm(x, y)),
        );
        let center = Point::ORIGIN;
        c.vertices[0] = Vertex {
            p: c.vertices[0].p,
            arc: Some(ArcEdge { center, ccw }),
        };
        c.vertices.rotate_left(from);
        Shape::new(c)
    };
    let d = one(boards(&with(bowl(true, 0)), &with(bowl(false, 0))));
    assert_eq!(d.summary(), "Pad X1 land outline changed");
    for from in 1..4 {
        assert_eq!(boards(&with(bowl(true, 0)), &with(bowl(true, from))), []);
    }
    let square = |x: f64| Contour::rect(Rect::new(Point::mm(x, 0.5), Point::mm(x + 0.2, 0.7)));
    let holes = |v: Vec<Contour>| {
        let mut s = bowl(true, 0);
        s.holes = v;
        with(s)
    };
    let two = holes(vec![square(-0.5), square(0.5)]);
    assert_eq!(boards(&two, &holes(vec![square(0.5), square(-0.5)])), []);
    assert_eq!(boards(&two, &holes(vec![square(0.5)])).len(), 1);
}

/// The arcs of a hole and of the outline of a 3D body count too.
#[test]
fn an_arc_that_bulges_the_other_way_is_a_change_everywhere() {
    use tr_model::{ArcEdge, BodyModel, RegionKind, Shape, Vertex};
    let round = |ccw: bool| {
        let p = [(40.0, 5.0), (42.0, 5.0), (42.0, 8.0), (40.0, 8.0)];
        let mut c = Contour::from_points(p.map(|(x, y)| Point::mm(x, y)));
        let center = Point::mm(41.0, 5.0);
        c.vertices[0] = Vertex {
            p: c.vertices[0].p,
            arc: Some(ArcEdge { center, ccw }),
        };
        c
    };
    let region = |ccw| {
        edited(|b| {
            let mut s = Shape::new(Contour::rect(Rect::new(
                Point::mm(38.0, 2.0),
                Point::mm(45.0, 10.0),
            )));
            s.holes = vec![round(ccw)];
            b.add_region(Layer::Copper(0), s, RegionKind::Copper, None);
        })
    };
    let d = one(boards(&region(true), &region(false)));
    assert_eq!(d.summary(), "Region Top Layer arcs changed");
    let body = |ccw| {
        edited(|b| {
            let id = b.add_body(
                None,
                Layer::Mechanical(1),
                Side::Top,
                BodyModel::Extruded,
                Point::mm(41.0, 6.0),
                [0.0; 3],
                0,
            );
            b.body_mut(id).unwrap().outline = round(ccw);
        })
    };
    let d = one(boards(&body(true), &body(false)));
    assert!(d.summary().ends_with("arcs changed"), "{}", d.summary());
}

/// A part with one of everything that a flip or a turn changes.
fn rich() -> (Board, tr_model::ComponentId) {
    use tr_model::{RegionKind, Shape, TextRole};
    let mut b = BoardBuilder::from_board(board());
    let c = b.board().component_by_designator("R1").unwrap().id;
    let top = Layer::Copper(0);
    let f = b.add_fill(top, Point::mm(8.0, 12.0), Point::mm(12.0, 13.0), 30.0, None);
    b.fill_mut(f).unwrap().component = Some(c);
    let area =
        Contour::from_points([(8.0, 7.0), (12.0, 7.0), (9.0, 8.0)].map(|p| Point::mm(p.0, p.1)));
    let r = b.add_region(top, Shape::new(area), RegionKind::Copper, None);
    b.region_mut(r).unwrap().component = Some(c);
    let silk = Layer::Overlay(Side::Top);
    let a = b.add_arc(
        silk,
        Point::mm(10.0, 10.0),
        mm(3.0),
        20.0,
        110.0,
        mm(0.15),
        None,
    );
    b.arc_mut(a).unwrap().component = Some(c);
    let t = b.add_text(silk, Point::mm(9.0, 14.0), mm(1.0), "R1");
    let t = b.text_mut(t).unwrap();
    (t.component, t.role) = (Some(c), TextRole::Designator);
    let mut land = PadShape::rect(mm(0.8), mm(1.4));
    if let PadShape::Simple { offset, .. } = &mut land {
        *offset = Point::mm(0.1, 0.3);
    }
    let p = b.add_th_pad(
        Some(c),
        "3",
        Point::mm(11.0, 12.0),
        land,
        Hole::round(mm(0.5), true),
        None,
    );
    b.pad_mut(p).unwrap().rotation = 30.0;
    (b.build(), c)
}

/// A part that is only flipped, turned and moved says that and nothing about its parts; an edit made along with it is
/// said too, whatever it is.
#[test]
fn an_edit_made_along_with_a_flip_is_in_the_details() {
    let (old, c) = rich();
    let gone = |turn: f64, by: Point, f: &dyn Fn(&mut BoardBuilder)| {
        let mut b = BoardBuilder::from_board(old.clone());
        b.flip_component(c, mm(10.0));
        let at = b.board().component(c).unwrap().position;
        b.rotate_component(c, at, turn);
        b.translate(c, by);
        f(&mut b);
        let d = one(boards(&old, &b.build()));
        let what: Vec<String> = d.details.iter().map(|d| d.what.clone()).collect();
        what.into_iter()
            .filter(|w| w != "side" && w != "rotation" && !w.starts_with("moved "))
            .collect::<Vec<_>>()
    };
    for turn in [0.0, 30.0, 90.0, 180.0, 270.0] {
        for by in [Point::ORIGIN, Point::mm(3.0, -2.0)] {
            assert_eq!(gone(turn, by, &|_| {}), [""; 0], "{turn} {by:?}");
        }
    }
    let part = |b: &BoardBuilder, kind: &str| -> u64 {
        let b = b.board();
        match kind {
            "pad" => {
                b.pads()
                    .iter()
                    .rfind(|x| x.component == Some(c))
                    .unwrap()
                    .id
                    .0
            }
            "arc" => {
                b.arcs()
                    .iter()
                    .find(|x| x.component == Some(c))
                    .unwrap()
                    .id
                    .0
            }
            "fill" => {
                b.fills()
                    .iter()
                    .find(|x| x.component == Some(c))
                    .unwrap()
                    .id
                    .0
            }
            _ => {
                b.texts()
                    .iter()
                    .find(|x| x.component == Some(c))
                    .unwrap()
                    .id
                    .0
            }
        }
    };
    type Edit<'e> = (&'e str, &'e dyn Fn(&mut BoardBuilder));
    let edits: [Edit; 6] = [
        ("pad 3 moved", &|b| {
            let id = tr_model::PadId(part(b, "pad"));
            b.pad_mut(id).unwrap().position.x += mm(0.2);
        }),
        ("pad 3 shape", &|b| {
            let id = tr_model::PadId(part(b, "pad"));
            let tr_model::PadStack::Through { top, .. } = &mut b.pad_mut(id).unwrap().stack else {
                panic!()
            };
            *top = PadShape::rect(mm(3.0), mm(3.0));
        }),
        ("arc: 1 changed", &|b| {
            let id = tr_model::ArcId(part(b, "arc"));
            b.arc_mut(id).unwrap().start_angle += 5.0;
        }),
        ("fill: 1 changed", &|b| {
            let id = tr_model::FillId(part(b, "fill"));
            b.fill_mut(id).unwrap().rotation += 90.0;
        }),
        ("text Designator mirrored", &|b| {
            let id = tr_model::TextId(part(b, "text"));
            let t = b.text_mut(id).unwrap();
            t.mirrored = !t.mirrored;
        }),
        ("text Designator layer", &|b| {
            let id = tr_model::TextId(part(b, "text"));
            b.text_mut(id).unwrap().layer = Layer::Overlay(Side::Top);
        }),
    ];
    for (said, edit) in edits {
        assert_eq!(gone(90.0, Point::mm(3.0, 0.0), edit), [said]);
    }
}

/// A quarter turn of a rectangle inside a part shows too, also when the part itself was turned.
#[test]
fn a_fill_turned_inside_a_part_is_a_change() {
    let (old, c) = rich();
    for turn in [0.0, 30.0, 90.0, 270.0] {
        let turned = |more: f64| {
            let mut b = BoardBuilder::from_board(old.clone());
            let at = b.board().component(c).unwrap().position;
            b.rotate_component(c, at, turn);
            let f = b.board().fills().iter().next().unwrap().id;
            b.fill_mut(f).unwrap().rotation += more;
            let v = boards(&old, &b.build());
            v.iter().any(|d| d.summary().contains("fill: 1 changed"))
        };
        assert!(!turned(0.0) && !turned(180.0), "{turn}");
        assert!(turned(90.0), "{turn}");
    }
}

/// Outlines and areas at the end of the number range: compared, not computed into an overflow.
#[test]
fn outlines_at_the_end_of_the_range_are_compared() {
    use tr_model::{ArcEdge, RegionKind, Shape};
    let far = |a: Point, b: Point, arc: bool| {
        let mut c = Contour::from_points([a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]);
        if arc {
            let (center, ccw) = (Point::ORIGIN, true);
            c.vertices[0].arc = Some(ArcEdge { center, ccw });
        }
        edited(|x| {
            x.outline(c.clone());
            x.add_region(
                Layer::Copper(0),
                Shape::new(c.clone()),
                RegionKind::Copper,
                None,
            );
            x.add_polygon("FAR", Layer::Copper(0), c, None, PourSettings::default());
            x.add_fill(Layer::Copper(0), a, b, 45.0, None);
        })
    };
    let (lo, hi) = (i64::MIN, i64::MAX);
    for (a, b) in [
        (Point::new(lo, lo), Point::new(hi, hi)),
        (Point::new(lo, 0), Point::new(hi, 10)),
        (Point::new(hi - 5, lo), Point::new(hi, lo + 5)),
    ] {
        for arc in [false, true] {
            let x = far(a, b, arc);
            assert_eq!(boards(&x, &x), []);
            for v in [boards(&board(), &x), boards(&x, &board())] {
                assert_eq!(v.len(), 4, "{v:?}");
                assert!(v.iter().any(|d| d.kind == "Board Outline"));
            }
        }
    }
    // a far part that changed sides: said, not skipped
    let r1 = |b: &BoardBuilder| b.board().component_by_designator("R1").unwrap().id;
    let over = edited(|b| {
        let c = b.component_mut(r1(b)).unwrap();
        (c.side, c.position) = (Side::Bottom, Point::new(lo, hi));
    });
    let d = one(boards(&board(), &over));
    assert!(d.details.iter().any(|d| d.what.contains("not compared")));
}
