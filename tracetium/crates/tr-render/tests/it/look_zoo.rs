//! Look zoo (QUEUE Q-227 phase 6): ONE synthetic object per fixed look bug, with the attributes the fix promises.
//!
//! Rule (AGENTS.md): every fix of a look bug – an object drawn wrong, not drawn, or drawn although the file hides it –
//! adds one entry to `cases()`: the bug in one line (`refs`), the smallest synthetic sheet that showed it, and the
//! expected texts / the texts that must not appear, with the position of a text where the fix is about position.
//! Only attributes that are measured in the reference or follow from a written rule are asserted; an UNVERIFIED look
//! is never an expectation here. Synthetic data only – no private file, no reference export.
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

/// A text the fix promises: its string and, when the bug was about position, the sheet point (mils) its anchor lies
/// near, with the tolerance in mils.
struct Text {
    string: &'static str,
    near: Option<((f64, f64), f64)>,
}

struct Case {
    /// The bug that was fixed, with its tracker reference.
    refs: &'static str,
    objects: Vec<SchObject>,
    additional: Vec<SchObject>,
    texts: Vec<Text>,
    /// Strings that must not be drawn.
    absent: Vec<&'static str>,
    /// Expected `PaintStats::unsupported` (placeholders drawn).
    placeholders: usize,
    placeholder: Option<Placeholder>,
    /// Where the fix is about a line style: the dashes drawn – how many, and the length of a dash and of the gap
    /// after it in mils (tolerance 2 mil).
    dashes: Option<(usize, f64, f64)>,
}

/// Our as-built marker (Q-227 phase 5c), not a measured reference look: an unfilled square and a label
/// whose left edge / vertical centre is 40 mil right of the anchor. All positions are literal sheet mils.
struct Placeholder {
    corners: [(f64, f64); 4],
    text_at: (f64, f64),
}

fn at(id: u32, kind: SchKind, x: f64, y: f64) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = Point::new(mil(x), mil(y));
    o.font_id = 1;
    o
}

fn cases() -> Vec<Case> {
    let mut pie = at(1, SchKind::Piechart, 1000.0, 1000.0);
    pie.radius = mil(150.0);
    let mut vertex_pie = at(1, SchKind::Piechart, 3200.0, 2500.0);
    vertex_pie.points = vec![
        Point::new(mil(2200.0), mil(1800.0)),
        Point::new(mil(2400.0), mil(1900.0)),
    ];
    let mut additional_pie = at(1, SchKind::Piechart, 4100.0, 3000.0);
    additional_pie.points = vec![
        Point::new(mil(3500.0), mil(2400.0)),
        Point::new(mil(3700.0), mil(2500.0)),
    ];
    let param = |id: u32, name: &str, value: &str| {
        let mut p = at(id, SchKind::Parameter, 3000.0, 3000.0);
        p.name = name.into();
        p.text = value.into();
        p.hidden = true;
        p
    };
    let label = |id: u32, text: &str, x: f64| {
        let mut l = at(id, SchKind::Label, x, 2000.0);
        l.text = text.into();
        l
    };
    let mut dashed = at(1, SchKind::Line, 1000.0, 3000.0);
    dashed.corner = Some(Point::new(mil(2440.0), mil(3000.0)));
    dashed.line_width = 2;
    dashed.props.set("LineStyle", "1");
    dashed.props.set("LineStyleExt", "1");
    let mut port = at(1, SchKind::Port, 1000.0, 1000.0);
    port.radius = mil(2000.0);
    port.radius2 = mil(100.0);
    port.justification = 1;
    port.name = "ZOO_PORT".into();
    let revision = |id: u32, y: f64, named: bool| {
        let mut p = at(id, SchKind::Parameter, 1000.0, y);
        p.name = "Revision".into();
        p.text = "July-2002: Re-released for DXP Platform.".into();
        p.param_name_shown = named;
        p
    };
    let mut a3 = at(0, SchKind::Sheet, 0.0, 0.0);
    for (k, v) in [
        ("SheetStyle", "1"),
        ("BorderOn", "T"),
        ("TitleBlockOn", "T"),
    ] {
        a3.props.set(k, v);
    }
    vec![
        Case {
            refs: "Q-355: Show Parameter Name draws name, colon, one space, value (measured); without it the value only",
            objects: vec![revision(1, 1000.0, true), revision(2, 2000.0, false)],
            additional: vec![],
            texts: vec![
                Text {
                    string: "Revision: July-2002: Re-released for DXP Platform.",
                    near: None,
                },
                Text {
                    string: "July-2002: Re-released for DXP Platform.",
                    near: None,
                },
            ],
            absent: vec![],
            placeholders: 0,
            placeholder: None,
            dashes: None,
        },
        Case {
            refs: "Q-227 phase 1: a pie chart (record 9) was dropped silently; now the visible placeholder on its anchor",
            objects: vec![pie],
            additional: vec![],
            texts: vec![Text {
                string: "unsupported: record 9",
                near: Some(((1040.0, 1000.0), 0.1)),
            }],
            absent: vec![],
            placeholders: 1,
            placeholder: Some(Placeholder {
                corners: [(980.0, 980.0), (1020.0, 980.0), (1020.0, 1020.0), (980.0, 1020.0)],
                text_at: (1040.0, 1000.0),
            }),
            dashes: None,
        },
        Case {
            refs: "Q-227 phase 5c: an unsupported object's first vertex takes precedence over its location",
            objects: vec![vertex_pie],
            additional: vec![],
            texts: vec![],
            absent: vec![],
            placeholders: 1,
            placeholder: Some(Placeholder {
                corners: [(2180.0, 1780.0), (2220.0, 1780.0), (2220.0, 1820.0), (2180.0, 1820.0)],
                text_at: (2240.0, 1800.0),
            }),
            dashes: None,
        },
        Case {
            refs: "Q-230: an unsupported object in the additional list has the same marker on its first vertex",
            objects: vec![],
            additional: vec![additional_pie],
            texts: vec![],
            absent: vec![],
            placeholders: 1,
            placeholder: Some(Placeholder {
                corners: [(3480.0, 2380.0), (3520.0, 2380.0), (3520.0, 2420.0), (3480.0, 2420.0)],
                text_at: (3540.0, 2400.0),
            }),
            dashes: None,
        },
        Case {
            refs: "Q-227 phase 3: a title-block text `=DrawnBy` whose document parameter is empty must draw nothing",
            objects: vec![
                param(1, "DrawnBy", ""),
                param(2, "Title", "Zoo title"),
                label(3, "=DrawnBy", 1000.0),
                label(4, "=Title", 2500.0),
            ],
            additional: vec![],
            texts: vec![Text {
                string: "Zoo title",
                near: None,
            }],
            absent: vec!["=DrawnBy", "DrawnBy", "*"],
            placeholders: 0,
            placeholder: None,
            dashes: None,
        },
        Case {
            refs: "Q-228 phase 1: a dashed sheet line (LineStyle 1) was drawn solid; on screen a dash is 3 pen widths, a gap 1",
            // Medium = 30 mil wide, 1440 mil long: 12 periods of 120 mil
            objects: vec![dashed],
            additional: vec![],
            texts: vec![],
            absent: vec![],
            placeholders: 0,
            placeholder: None,
            dashes: Some((12, 90.0, 30.0)),
        },
        Case {
            refs: "Q-228 phase 2: a port name with Alignment 1 (left) was drawn centred; it starts 98 mil from the port's Location end, on the centre line",
            // 2000 mil wide: centred, the name would start about 700 mil further right
            objects: vec![port],
            additional: vec![],
            texts: vec![Text {
                string: "ZOO_PORT",
                near: Some(((1098.0, 1000.0), 3.0)),
            }],
            absent: vec![],
            placeholders: 0,
            placeholder: None,
            dashes: None,
        },
        Case {
            refs: "Q-290: special string `=PartNo` for parameter `0042` dropped leading zeros; now shown verbatim",
            objects: vec![param(1, "PartNo", "0042"), label(2, "=PartNo", 1000.0)],
            additional: vec![],
            texts: vec![Text {
                string: "0042",
                near: None,
            }],
            absent: vec!["42"],
            placeholders: 0,
            placeholder: None,
            dashes: None,
        },
        Case {
            refs: "Q-306: the title block of an A3 sheet was a placeholder; now the measured Standard block at the frame corner (15300, 200)",
            // the baselines are measured, the checked point is half a text height above
            objects: vec![a3],
            additional: vec![],
            texts: vec![
                Text {
                    string: "A3",
                    near: Some(((11900.0, 500.0), 30.0)),
                },
                Text {
                    string: "Drawn By:",
                    near: Some(((13850.0, 250.0), 30.0)),
                },
            ],
            absent: vec!["A4", "unsupported: standard title block"],
            placeholders: 0,
            placeholder: None,
            dashes: None,
        },
    ]
}

/// A 6000 × 4000 mil sheet without a border, or the page its first object describes when that is a sheet record.
fn sheet(objects: Vec<SchObject>) -> Sheet {
    let page = objects.first().filter(|o| o.kind == SchKind::Sheet);
    let (width, height) = page.map_or((mil(6000.0), mil(4000.0)), |o| Sheet::record_size(&o.props));
    let border = page.is_some_and(|o| o.props.flag("BorderOn"));
    let mut all = match page {
        Some(_) => vec![],
        None => vec![SchObject::new(SchId(0), SchKind::Sheet)],
    };
    all.extend(objects);
    Sheet {
        file_name: "LookZoo.SchDoc".into(),
        width,
        height,
        fonts: vec![SchFont {
            name: "Arial".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border,
        objects: all,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// A drawn text: its string and its anchor in sheet mils.
type Painted = (String, (f64, f64));

/// A drawn straight piece: its ends in sheet mils.
type Piece = ((f64, f64), (f64, f64));

#[derive(Clone, Debug)]
struct PaintedPath {
    points: Vec<(f64, f64)>,
    closed: bool,
    fill: Color32,
}

#[derive(Clone, Debug)]
struct PaintedScene {
    texts: Vec<Painted>,
    placeholders: usize,
    pieces: Vec<Piece>,
    paths: Vec<PaintedPath>,
}

/// Every text shape the painter emits for `s`, and the number of placeholders drawn.
fn painted_texts(s: &Sheet) -> (Vec<Painted>, usize) {
    let scene = painted(s);
    (scene.texts, scene.placeholders)
}

/// Texts, line segments, paths (including open paths) and the number of placeholders drawn for `s`.
fn painted(s: &Sheet) -> PaintedScene {
    painted_at_zoom(s, 1.0)
}

fn painted_at_zoom(s: &Sheet, zoom: f64) -> PaintedScene {
    let ctx = Context::default();
    let mut out = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let mut v = View::new(Rect::from_min_max(
                Pos2::new(0.0, 0.0),
                Pos2::new(1800.0, 1200.0),
            ));
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
                0.0,
            );
            v.zoom_at(v.screen.center(), zoom);
            let (shapes, stats) = sheet_shapes(&painter, &v, s);
            let texts = shapes
                .iter()
                .filter_map(|sh| match sh {
                    Shape::Text(t) => {
                        // the galley's left edge at its vertical middle = the anchor of a left-aligned text
                        let anchor = Pos2::new(t.pos.x, t.pos.y + t.galley.rect.height() / 2.0);
                        let w = v.to_world(anchor);
                        Some((
                            t.galley.text().to_string(),
                            (w.x as f64 / mil(1.0) as f64, w.y as f64 / mil(1.0) as f64),
                        ))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            let m = |p: Pos2| {
                let w = v.to_world(p);
                (w.x as f64 / mil(1.0) as f64, w.y as f64 / mil(1.0) as f64)
            };
            let pieces = shapes
                .iter()
                .filter_map(|sh| match sh {
                    Shape::LineSegment { points, .. } => Some((m(points[0]), m(points[1]))),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let paths = shapes
                .iter()
                .filter_map(|sh| match sh {
                    Shape::Path(p) => Some(PaintedPath {
                        points: p.points.iter().map(|p| m(*p)).collect(),
                        closed: p.closed,
                        fill: p.fill,
                    }),
                    _ => None,
                })
                .collect();
            out = Some(PaintedScene {
                texts,
                placeholders: stats.unsupported,
                pieces,
                paths,
            });
        });
        full.textures_delta.clear();
    }
    out.unwrap()
}

/// The 0.1 mil bound covers f32 screen/world conversion, not a visual tolerance (Q-271 plan review D2).
fn placeholder_contract(scene: &PaintedScene, want: &Placeholder) -> Result<(), &'static str> {
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() <= 0.1 && (a.1 - b.1).abs() <= 0.1;
    if scene.placeholders != 1 {
        return Err("expected exactly one placeholder");
    }
    if scene.texts.len() != 1
        || scene.texts[0].0 != "unsupported: record 9"
        || !near(scene.texts[0].1, want.text_at)
    {
        return Err(
            "expected one exact label with its left edge / vertical centre at the stated position",
        );
    }
    if scene.paths.len() != 1 {
        return Err("expected exactly one square path");
    }
    let path = &scene.paths[0];
    if !path.closed || path.fill != Color32::TRANSPARENT || path.points.len() != 4 {
        return Err("expected a closed, unfilled path of exactly four corners");
    }
    // Accept any cyclic start and either winding, while requiring all four edges in perimeter order.
    let corners_match = (0..4).any(|start| {
        [false, true].into_iter().any(|reverse| {
            (0..4).all(|i| {
                let offset = if reverse { 4 - i } else { i };
                near(path.points[i], want.corners[(start + offset) % 4])
            })
        })
    });
    if !corners_match {
        return Err("square corners differ from the literal positions or perimeter order");
    }
    Ok(())
}

#[test]
fn every_fixed_look_bug_keeps_its_fix() {
    let mut failures = Vec::new();
    for case in cases() {
        let mut s = sheet(case.objects);
        s.additional = case.additional;
        let scene = painted(&s);
        if let Some(want) = &case.placeholder {
            // Both zooms keep the full marker and readable label in the fixed viewport.
            for zoom in [1.0, 0.75] {
                let sample = painted_at_zoom(&s, zoom);
                if let Err(reason) = placeholder_contract(&sample, want) {
                    failures.push(format!(
                        "{} at zoom {zoom}: {reason}; {sample:?}",
                        case.refs
                    ));
                }
            }
        }
        let PaintedScene {
            texts,
            placeholders,
            pieces,
            ..
        } = scene;
        if let Some((n, dash, gap)) = case.dashes {
            let len = |p: &Piece| ((p.1 .0 - p.0 .0).powi(2) + (p.1 .1 - p.0 .1).powi(2)).sqrt();
            let gap_after = |k: usize| {
                ((pieces[k + 1].0 .0 - pieces[k].1 .0).powi(2)
                    + (pieces[k + 1].0 .1 - pieces[k].1 .1).powi(2))
                .sqrt()
            };
            if pieces.len() != n
                || pieces.iter().any(|p| (len(p) - dash).abs() > 2.0)
                || (0..pieces.len().saturating_sub(1)).any(|k| (gap_after(k) - gap).abs() > 2.0)
            {
                failures.push(format!(
                    "{}: {} pieces {:?}…, expected {n} dashes of {dash} mil with gaps of {gap} mil",
                    case.refs,
                    pieces.len(),
                    pieces.first()
                ));
            }
        }
        if placeholders != case.placeholders {
            failures.push(format!(
                "{}: placeholders {placeholders}, expected {}",
                case.refs, case.placeholders
            ));
        }
        for want in &case.texts {
            let hits: Vec<_> = texts.iter().filter(|(t, _)| t == want.string).collect();
            match (hits.is_empty(), want.near) {
                (true, _) => {
                    failures.push(format!("{}: text {:?} not drawn", case.refs, want.string))
                }
                (false, Some(((x, y), tol))) => {
                    if !hits
                        .iter()
                        .any(|(_, (px, py))| (px - x).abs() <= tol && (py - y).abs() <= tol)
                    {
                        failures.push(format!(
                            "{}: text {:?} at {:?}, expected within {tol} mil of ({x}, {y})",
                            case.refs,
                            want.string,
                            hits.iter().map(|h| h.1).collect::<Vec<_>>()
                        ));
                    }
                }
                (false, None) => {}
            }
        }
        for no in &case.absent {
            if texts.iter().any(|(t, _)| t == no) {
                failures.push(format!(
                    "{}: text {no:?} drawn although it must not be",
                    case.refs
                ));
            }
        }
    }
    assert!(failures.is_empty(), "look zoo:\n{}", failures.join("\n"));
}

/// Q-428: a sheet whose record has `ReferenceZonesOn=T` was drawn with reference zones; the key switches them off. The
/// object is the sheet record itself, so it is not a row of `cases()`.
#[test]
fn a_sheet_with_reference_zones_on_t_draws_no_zones() {
    let mut s = sheet(vec![]);
    s.border = true;
    assert!(!painted(&s).texts.is_empty(), "zones without the key");
    s.objects[0].props.set("ReferenceZonesOn", "T");
    let scene = painted(&s);
    assert!(scene.texts.is_empty() && scene.pieces.is_empty());
}

/// Q-428: a label with Justification 1 (bottom-centre) was drawn a few mil above a label with Justification 0 on the
/// same Location.Y; the reference puts both on one baseline. The fix is a relation of two texts, so it is not a row
/// of `cases()`.
#[test]
fn a_centred_label_stands_on_the_line_of_a_left_aligned_one() {
    let label = |id: u32, x: f64, text: &str, just: u8| {
        let mut l = at(id, SchKind::Label, x, 2000.0);
        l.text = text.into();
        l.justification = just;
        l
    };
    let (texts, _) = painted_texts(&sheet(vec![
        label(1, 2000.0, "Sheet", 0),
        label(2, 3000.0, "12", 1),
    ]));
    let (left, centred) = (&texts[0], &texts[1]);
    assert!((left.1 .1 - centred.1 .1).abs() <= 0.1, "{texts:?}");
    assert!((2900.0..2990.0).contains(&centred.1 .0), "{texts:?}");
}

/// The zoo is not blind: a case that expects the wrong string or position fails.
#[test]
fn the_zoo_notices_a_wrong_expectation() {
    let mut pie = at(1, SchKind::Piechart, 1000.0, 1000.0);
    pie.radius = mil(150.0);
    let (texts, placeholders) = painted_texts(&sheet(vec![pie]));
    assert_eq!(placeholders, 1);
    let (_, (x, y)) = texts
        .iter()
        .find(|(t, _)| t == "unsupported: record 9")
        .expect("placeholder text");
    // the measured anchor is far from a wrong place
    assert!((x - 3000.0).abs() > 60.0 || (y - 3000.0).abs() > 60.0);
    assert!(!texts.iter().any(|(t, _)| t == "unsupported: record 10"));
    // a solid line is one path, not dashes
    let mut solid = at(1, SchKind::Line, 1000.0, 3000.0);
    solid.corner = Some(Point::new(mil(2440.0), mil(3000.0)));
    solid.line_width = 2;
    let pieces = painted(&sheet(vec![solid])).pieces;
    assert!(pieces.is_empty(), "{pieces:?}");
}

#[test]
fn placeholder_checks_reject_geometry_and_label_regressions() {
    for case in cases() {
        let Some(want) = case.placeholder else {
            continue;
        };
        let mut s = sheet(case.objects);
        s.additional = case.additional;
        for zoom in [1.0, 0.75] {
            let original = painted_at_zoom(&s, zoom);
            assert_eq!(placeholder_contract(&original, &want), Ok(()));
            for start in 0..4 {
                for reverse in [false, true] {
                    let mut sample = original.clone();
                    sample.paths[0].points.rotate_left(start);
                    if reverse {
                        sample.paths[0].points.reverse();
                    }
                    assert_eq!(placeholder_contract(&sample, &want), Ok(()));
                }
            }
            let rejects = |label: &str, change: fn(&mut PaintedScene)| {
                let mut sample = original.clone();
                change(&mut sample);
                assert!(
                    placeholder_contract(&sample, &want).is_err(),
                    "{} at zoom {zoom}: accepted {label}; {sample:?}",
                    case.refs
                );
            };
            rejects("square shifted 1 mil horizontally", |s| {
                for p in &mut s.paths[0].points {
                    p.0 += 1.0;
                }
            });
            rejects("square shifted 1 mil vertically", |s| {
                for p in &mut s.paths[0].points {
                    p.1 += 1.0;
                }
            });
            rejects("square widened 1 mil", |s| {
                s.paths[0].points[1].0 += 1.0;
                s.paths[0].points[2].0 += 1.0;
            });
            rejects("square heightened 1 mil", |s| {
                s.paths[0].points[2].1 += 1.0;
                s.paths[0].points[3].1 += 1.0;
            });
            rejects("label shifted 1 mil horizontally", |s| {
                s.texts[0].1 .0 += 1.0
            });
            rejects("label shifted 1 mil vertically", |s| s.texts[0].1 .1 += 1.0);
            rejects("missing square", |s| s.paths.clear());
            rejects("duplicate square", |s| s.paths.push(s.paths[0].clone()));
            rejects("missing corner", |s| {
                s.paths[0].points.pop();
            });
            rejects("extra corner", |s| {
                let first = s.paths[0].points[0];
                s.paths[0].points.push(first);
            });
            rejects("duplicated corner", |s| {
                s.paths[0].points[1] = s.paths[0].points[0];
            });
            rejects("crossed edges", |s| s.paths[0].points.swap(1, 2));
            rejects("open square", |s| s.paths[0].closed = false);
            rejects("filled square", |s| s.paths[0].fill = Color32::BLACK);
            rejects("wrong record text", |s| {
                s.texts[0].0 = "unsupported: record 10".into()
            });
            rejects("missing label", |s| s.texts.clear());
            rejects("duplicate label", |s| s.texts.push(s.texts[0].clone()));
            rejects("no placeholder counted", |s| s.placeholders = 0);
            rejects("two placeholders counted", |s| s.placeholders = 2);
        }
    }
}
