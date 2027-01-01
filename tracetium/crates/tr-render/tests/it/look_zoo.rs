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
            absent: vec!["A4", "unsupported: title block"],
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

/// Q-400: an Off Sheet Connector was drawn as a power symbol. Measured for the style Right: a stem of 70 mil and two
/// chevrons with their apexes at 70 and 120 mil, the name 140 mil from the hot spot, level with the stem.
#[test]
fn an_off_sheet_connector_draws_its_chevrons() {
    let mut o = at(1, SchKind::PowerPort, 1000.0, 1000.0);
    o.text = "ZOO_OS".into();
    o.style = 1;
    o.props.set("IsCrossSheetConnector", "T");
    let scene = painted(&sheet(vec![o]));
    let ends: Vec<_> = scene
        .paths
        .iter()
        .map(|p| {
            let whole = |k: usize| (p.points[k].0.round(), p.points[k].1.round());
            (whole(0), whole(1))
        })
        .collect();
    let want = [
        ((1000.0, 1000.0), (1070.0, 1000.0)),
        ((1070.0, 1000.0), (1020.0, 1050.0)),
        ((1070.0, 1000.0), (1020.0, 950.0)),
        ((1120.0, 1000.0), (1070.0, 1050.0)),
        ((1120.0, 1000.0), (1070.0, 950.0)),
    ];
    assert_eq!(ends, want);
    let [(text, (x, y))] = &scene.texts[..] else {
        panic!("one name: {:?}", scene.texts);
    };
    assert_eq!(text, "ZOO_OS");
    assert!(
        (x - 1140.0).abs() < 3.0 && (y - 1000.0).abs() < 3.0,
        "{x}, {y}"
    );
}

/// The name of a power port was drawn at a distance of our own. Measured with fonts 10 and 20: the text box is
/// horizontal, centred on the axis of the port, and starts 200 mil from the hot spot of a Power Ground that points down
/// and 220 mil from one that points right.
#[test]
fn the_name_of_a_power_port_starts_at_the_measured_distance() {
    let port = |id: u32, x: f64, text: &str, orientation: u8| {
        let mut o = at(id, SchKind::PowerPort, x, 3000.0);
        o.text = text.into();
        o.style = 4;
        o.orientation = orientation;
        o
    };
    let sheet = sheet(vec![
        port(1, 1000.0, "ZOO_DOWN", 3),
        port(2, 3000.0, "ZOO_RIGHT", 0),
    ]);
    let (texts, _) = painted_texts(&sheet);
    let place = |t: &str| texts.iter().find(|(s, _)| s == t).unwrap().1;
    let (down, right) = (place("ZOO_DOWN"), place("ZOO_RIGHT"));
    // a text is given by the middle of its left edge
    let box_ = |id: u32| {
        let o = sheet.objects.iter().find(|o| o.id == SchId(id)).unwrap();
        tr_render::pick::extent_box(&sheet, o).unwrap()
    };
    assert!((right.0 - 3220.0).abs() < 3.0, "{right:?}");
    assert!((right.1 - 3000.0).abs() < 3.0, "{right:?}");
    let half = (1000.0 - down.0).abs();
    assert!(half > 100.0 && down.1 < 2800.0, "{down:?}");
    // the frame reaches as far below the text's middle as the text's top lies above it
    let low = box_(1).min.y as f64 / tr_model::units::mil(1.0) as f64;
    assert!(
        (down.1 - low - (2800.0 - down.1)).abs() < 6.0,
        "{down:?} {low}"
    );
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

/// Q-404: the arrow at the end of a line (EndLineShape 2) was not drawn; measured: its tip lies 15 mil beyond the last
/// vertex, its base 40 mil before it and 40 mil wide, filled in the colour of the line.
#[test]
fn a_line_with_an_end_shape_has_its_arrow_head() {
    let mut line = at(1, SchKind::Polyline, 0.0, 0.0);
    line.points = vec![Point::mil(1000.0, 1000.0), Point::mil(2000.0, 1000.0)];
    line.line_width = 1;
    line.props.set("EndLineShape", "2");
    let scene = painted(&sheet(vec![line]));
    let head = scene
        .paths
        .iter()
        .find(|p| p.fill != Color32::TRANSPARENT && p.points.len() == 3)
        .expect("a filled triangle");
    for (x, y) in [(2015.0, 1000.0), (1960.0, 1020.0), (1960.0, 980.0)] {
        assert!(
            head.points
                .iter()
                .any(|p| (p.0 - x).abs() < 0.5 && (p.1 - y).abs() < 0.5),
            "{head:?}"
        );
    }
}

/// Q-338: a net label `R\E\S\E\T\` was drawn with its backslashes; the reference shows RESET under one bar whose centre
/// lies 97.9 mil above the hot spot (Arial 10). The bar is a line beside a text, so it is not a row of `cases()`.
#[test]
fn a_negated_net_label_has_a_bar_and_no_backslashes() {
    let mut l = at(1, SchKind::NetLabel, 2000.0, 2000.0);
    l.text = r"R\E\S\E\T\".into();
    let scene = painted(&sheet(vec![l]));
    assert_eq!(scene.texts.len(), 1);
    assert_eq!(scene.texts[0].0, "RESET");
    let [((x0, y0), (x1, y1))] = scene.pieces[..] else {
        panic!("one bar: {:?}", scene.pieces);
    };
    assert!((x0 - 2000.0).abs() <= 3.0 && x1 > x0 + 200.0, "{x0} {x1}");
    assert!(
        (y0 - 2097.9).abs() <= 3.5 && (y1 - y0).abs() <= 0.1,
        "{y0} {y1}"
    );
}

/// Q-509: a pin name `C\S\` was drawn as CS without its bar. The rule is the net label's; the place of the bar over a
/// pin name is not measured, so only its presence over the name is asserted.
#[test]
fn a_negated_pin_name_has_a_bar_and_no_backslashes() {
    let mut p = at(1, SchKind::Pin, 2000.0, 2000.0);
    p.name = r"C\S\".into();
    p.show_name = true;
    p.pin_length = mil(300.0);
    let scene = painted(&sheet(vec![p]));
    assert_eq!(scene.texts.len(), 1);
    assert_eq!(scene.texts[0].0, "CS");
    let bars = scene.pieces.iter().filter(|((x0, _), (x1, _))| {
        // the pin line itself is 300 mil long
        (x1 - x0).abs() < 200.0
    });
    assert_eq!(bars.count(), 1, "{:?}", scene.pieces);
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

/// A fixed bug in the shape of a body: the closed outline the painter must draw, corners in sheet mils.
struct ShapeCase {
    refs: &'static str,
    objects: Vec<SchObject>,
    corners: Vec<(f64, f64)>,
}

fn shape_cases() -> Vec<ShapeCase> {
    let port = |io: &str, height: f64| {
        let mut p = at(1, SchKind::Port, 1000.0, 1000.0);
        p.radius = mil(1000.0);
        p.radius2 = mil(height);
        p.props.set("IOType", io);
        p
    };
    let wire = |id: u32, x0: f64, x1: f64| {
        let mut w = at(id, SchKind::Wire, x0, 1000.0);
        w.points = [x0, x1].map(|x| Point::new(mil(x), mil(1000.0))).to_vec();
        w
    };
    let entry = |kind: &str| {
        let mut symbol = at(1, SchKind::SheetSymbol, 1000.0, 3000.0);
        symbol.corner = Some(Point::new(mil(3000.0), mil(2000.0)));
        let mut e = at(2, SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(SchId(1));
        e.radius = mil(500.0);
        e.props.set("ArrowKind", kind);
        vec![symbol, e]
    };
    vec![
        ShapeCase {
            refs: "Q-235: an output port wired on both ends had a tip; it is a plain rectangle",
            objects: vec![port("1", 100.0), wire(2, 500.0, 1000.0), wire(3, 2000.0, 2500.0)],
            corners: vec![(1000.0, 1050.0), (2000.0, 1050.0), (2000.0, 950.0), (1000.0, 950.0)],
        },
        ShapeCase {
            refs: "Q-235: an input port wired on both ends had one tip; it has two",
            objects: vec![port("2", 100.0), wire(2, 500.0, 1000.0), wire(3, 2000.0, 2500.0)],
            corners: vec![
                (1050.0, 1050.0),
                (1950.0, 1050.0),
                (2000.0, 1000.0),
                (1950.0, 950.0),
                (1050.0, 950.0),
                (1000.0, 1000.0),
            ],
        },
        ShapeCase {
            refs: "Q-235: a port of Height 50 was drawn 50 mil high; it is drawn 100 mil high",
            objects: vec![port("0", 50.0), wire(2, 500.0, 1000.0)],
            corners: vec![(1000.0, 1050.0), (2000.0, 1050.0), (2000.0, 950.0), (1000.0, 950.0)],
        },
        ShapeCase {
            refs: "Q-235: an unspecified Triangle entry was a 150 mil rectangle; it is an 80 mil square",
            objects: entry("Triangle"),
            corners: vec![(1000.0, 2540.0), (1080.0, 2540.0), (1080.0, 2460.0), (1000.0, 2460.0)],
        },
        ShapeCase {
            refs: "Q-235: an unspecified Arrow entry was a 150 mil rectangle; it is a bar 120 x 20 mil",
            objects: entry("Arrow"),
            corners: vec![(1000.0, 2510.0), (1120.0, 2510.0), (1120.0, 2490.0), (1000.0, 2490.0)],
        },
        ShapeCase {
            refs: "Q-235: an unspecified Arrow Tail entry was a rectangle; both ends are notched 40 mil",
            objects: entry("Arrow Tail"),
            corners: vec![
                (1000.0, 2540.0),
                (1150.0, 2540.0),
                (1110.0, 2500.0),
                (1150.0, 2460.0),
                (1000.0, 2460.0),
                (1040.0, 2500.0),
            ],
        },
    ]
}

/// The closed outline is drawn corner by corner as listed (0.1 mil = the f32 screen conversion).
#[test]
fn every_fixed_body_shape_keeps_its_corners() {
    for case in shape_cases() {
        let scene = painted(&sheet(case.objects));
        let hit = scene.paths.iter().any(|p| {
            p.closed
                && p.points.len() == case.corners.len()
                && p.points
                    .iter()
                    .zip(&case.corners)
                    .all(|(a, b)| (a.0 - b.0).abs() <= 0.1 && (a.1 - b.1).abs() <= 0.1)
        });
        assert!(hit, "{}: {:?}", case.refs, scene.paths);
    }
}

/// Q-437: a 3D body was not drawn in the 2D board view; now its stored outline with the hatch (pixel values and draw
/// order: `body_look.rs`).
#[test]
fn a_3d_body_is_drawn_in_the_2d_board_view() {
    use tr_model::layer::{Layer, Side};
    let square = tr_model::Contour::rect(WRect::new(Point::ORIGIN, Point::mm(10.0, 10.0)));
    let mut b = tr_model::BoardBuilder::new(2, tr_model::units::mm(1.6));
    let (layer, model) = (Layer::Mechanical(1), tr_model::BodyModel::Extruded);
    let id = b.add_body(None, layer, Side::Top, model, Point::ORIGIN, [0.0; 3], 0);
    b.body_mut(id).unwrap().outline = square;
    let scene = tr_render::board::build_scene(&b.build());
    let mut st = tr_render::PaintStats::default();
    let mut full = Context::default().run_ui(Default::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(400.0, 400.0)));
        st = tr_render::board::paint_board(&painter, &v, &scene, &|_| true, None);
    });
    full.textures_delta.clear();
    assert_eq!((st.bodies, st.hatched_bodies, st.unsupported), (1, 1, 0));
}

/// Q-520: a named region (`KIND=2`), which is no copper, was drawn as a solid copper region; now its outline only.
#[test]
fn a_named_region_is_drawn_as_an_outline() {
    use tr_model::{BoardBuilder, Contour, Layer, RegionKind};
    // the area of the triangles that one region of 10 × 10 mm draws on the top layer, in mm²
    let area = |kind| {
        let square = Contour::rect(WRect::new(Point::ORIGIN, Point::mm(10.0, 10.0)));
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        b.add_region(Layer::Copper(0), tr_model::Shape::new(square), kind, None);
        let scene = tr_render::board::build_scene(&b.build());
        let mm = tr_model::units::mm(1.0) as f64;
        let layers = scene.layers.iter().filter(|l| l.layer == Layer::Copper(0));
        let mut sum = 0.0;
        for l in layers {
            for t in l.idx.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| l.pos[i as usize].map(|v| v / mm));
                sum += ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
            }
        }
        sum
    };
    assert!((area(RegionKind::Copper) - 100.0).abs() < 0.1);
    let named = area(RegionKind::Named);
    assert!(named > 0.1 && named < 10.0, "{named}");
}

/// Q-279: a track on any mechanical layer was drawn in one and the same pink. Expected: the measured default colours of
/// layers 1 to 16 (they repeat in fours, 16 is black). On screen 16 is a dark grey, because black does not show on the
/// dark canvas. A board object, so it is not a row of `cases()`.
#[test]
fn a_track_on_each_mechanical_layer_has_the_measured_colour() {
    use tr_model::{BoardBuilder, Layer};
    const MEASURED: [u32; 16] = [
        0xff00ff, 0x800080, 0x008000, 0x808000, 0xff00ff, 0x800080, 0x008000, 0x808000, 0xff00ff,
        0x800080, 0x008000, 0x808000, 0xff00ff, 0x800080, 0x008000, 0x000000,
    ];
    let rgb = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    // colours of the meshes the board painter emits for one track on `layer`
    let drawn = |layer: Layer| -> Vec<Color32> {
        let mut b = BoardBuilder::new(2, mil(62.0));
        let (from, to) = (Point::mil(100.0, 100.0), Point::mil(900.0, 100.0));
        b.add_track(layer, from, to, mil(10.0), None);
        let scene = tr_render::board::build_scene(&b.build());
        let ctx = Context::default();
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 1000.0)));
            let world = WRect::new(Point::ORIGIN, Point::mil(1000.0, 1000.0));
            v.fit(world, 0.0);
            tr_render::board::paint_board(&painter, &v, &scene, &|_| true, None);
        });
        full.textures_delta.clear();
        let colours = full.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Mesh(m) => Some(m.vertices[0].color),
            _ => None,
        });
        colours.collect()
    };
    for (n, want) in (1..).zip(MEASURED) {
        let layer = Layer::Mechanical(n);
        let output = tr_render::palette::with_document_colours(|| drawn(layer));
        assert_eq!(output, [rgb(want)], "Mechanical {n} in an output");
        let screen = if n == 16 { 0x5a5e66 } else { want };
        assert_eq!(drawn(layer), [rgb(screen)], "Mechanical {n} on screen");
    }
    // 32 is the second measured black one; numbers outside the measured range never panic
    let output = |n| {
        let layer = Layer::Mechanical(n);
        tr_render::palette::with_document_colours(|| tr_render::board::layer_color(layer, 2))
    };
    assert_eq!(output(32), Color32::BLACK);
    assert_eq!(output(0), rgb(MEASURED[0]));
    assert_eq!(output(u16::MAX), rgb(MEASURED[2]));
}

/// Dots of buses and signal harnesses were not drawn (harness) or only from a record that the reference never stores
/// (bus). Measured: a bus that ends on a harness and a harness that ends on a bus have a dot, a wire on either has none.
#[test]
fn buses_and_harnesses_have_dots_without_a_record() {
    const HARNESS: SchKind = SchKind::Other(tr_render::harness::SIGNAL_HARNESS);
    let long = [(1000.0, 2000.0), (3000.0, 2000.0)];
    let stub = [(2000.0, 2000.0), (2000.0, 3000.0)];
    let line = |id: u32, kind: SchKind, ends: [(f64, f64); 2]| {
        let mut o = SchObject::new(SchId(id), kind);
        o.points = ends.map(|(x, y)| Point::mil(x, y)).to_vec();
        o
    };
    let dots = |s: &Sheet| -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        let mut full = Context::default().run_ui(Default::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(1800.0, 1200.0)));
            v.fit(
                WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
                0.0,
            );
            let (shapes, _) = sheet_shapes(&painter, &v, s);
            let centres = shapes.iter().filter_map(|shape| match shape {
                Shape::Circle(c) => Some(v.to_world(c.center)),
                _ => None,
            });
            let whole = |c| (c as f64 / mil(1.0) as f64).round() as i64;
            out = centres.map(|c| (whole(c.x), whole(c.y))).collect();
        });
        full.textures_delta.clear();
        out
    };
    let (wire, bus) = (SchKind::Wire, SchKind::Bus);
    for (through, end, dot) in [
        (bus, bus, true),
        (HARNESS, HARNESS, true),
        (HARNESS, bus, true),
        (bus, HARNESS, true),
        (bus, wire, false),
        (wire, bus, false),
        (HARNESS, wire, false),
        (wire, HARNESS, false),
    ] {
        let mut s = sheet(vec![]);
        for (kind, ends) in [(through, long), (end, stub)] {
            let list = if kind == HARNESS {
                &mut s.additional
            } else {
                &mut s.objects
            };
            list.push(line(list.len() as u32, kind, ends));
        }
        let want = if dot { vec![(2000, 2000)] } else { vec![] };
        assert_eq!(dots(&s), want, "{end:?} on {through:?}");
        // a KiCad sheet has a record for each of its dots
        s.file_name = "LookZoo.kicad_sch".into();
        assert_eq!(dots(&s), [], "{end:?} on {through:?}");
    }
}

/// Every dot had one size, and an automatic one the colour of its record or line. Measured: an automatic dot is dark blue
/// and as wide as the widest line at it asks for, one that the user placed has its own size and colour.
#[test]
fn dots_have_the_measured_size_and_colour() {
    const HARNESS: SchKind = SchKind::Other(tr_render::harness::SIGNAL_HARNESS);
    let line = |kind: SchKind, class: u8, ends: [(f64, f64); 2]| {
        let mut o = SchObject::new(SchId(0), kind);
        o.points = ends.map(|(x, y)| Point::mil(x, y)).to_vec();
        o.color = 255;
        o.line_width = class;
        o.props.set("LineWidth", class.to_string());
        o
    };
    let junction = |size: Option<u8>| {
        let mut o = SchObject::new(SchId(0), SchKind::Junction);
        o.location = Point::mil(2000.0, 2000.0);
        o.color = 128;
        if let Some(size) = size {
            o.props.set("Locked", "T");
            o.props.set("Size", size.to_string());
        }
        o
    };
    // diameter in mil and colour of every dot
    let dots = |s: &Sheet| -> Vec<(i64, Color32)> {
        let mut out = Vec::new();
        let mut full = Context::default().run_ui(Default::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(1800.0, 1200.0)));
            let page = WRect::new(Point::ORIGIN, Point::new(s.width, s.height));
            v.fit(page, 0.0);
            let (shapes, _) = sheet_shapes(&painter, &v, s);
            let one = v.len(mil(1000.0)) / 1000.0;
            let circles = shapes.iter().filter_map(|shape| match shape {
                Shape::Circle(c) => Some(((2.0 * c.radius / one).round() as i64, c.fill)),
                _ => None,
            });
            out = circles.collect();
        });
        full.textures_delta.clear();
        out
    };
    let blue = Color32::from_rgb(0, 0, 128);
    let (long, stub) = (
        [(1000.0, 2000.0), (3000.0, 2000.0)],
        [(2000.0, 2000.0), (2000.0, 3000.0)],
    );
    for (class, wire, bus) in [(0, 40, 60), (1, 40, 60), (2, 60, 100), (3, 100, 140)] {
        // the widest line decides, the one that passes or the one that ends
        for (a, b) in [(class, 0), (0, class)] {
            let w = |c, ends| line(SchKind::Wire, c, ends);
            let s = sheet(vec![w(a, long), w(b, stub), junction(None)]);
            assert_eq!(dots(&s), [(wire, blue)], "wire {a} {b}");
            for kind in [SchKind::Bus, HARNESS] {
                let mut s = sheet(vec![]);
                let list = if kind == HARNESS {
                    &mut s.additional
                } else {
                    &mut s.objects
                };
                list.extend([line(kind, a, long), line(kind, b, stub)]);
                assert_eq!(dots(&s), [(bus, blue)], "{kind:?} {a} {b}");
            }
        }
    }
    let own = Color32::from_rgb(128, 0, 0);
    for (size, diameter) in [(0, 40), (1, 60), (2, 100), (3, 200)] {
        let wide = line(SchKind::Wire, 3, long);
        let s = sheet(vec![wide, junction(Some(size))]);
        assert_eq!(dots(&s), [(diameter, own)], "placed, size {size}");
    }
}

/// Wires, buses and bus entries had one width whatever `LineWidth` they have. Measured in the vector export, with pens
/// that are whole steps of 1/300 inch on a page of scale 0.516: 1 / 2 / 5 / 8 steps for a wire and a bus entry, 3 / 5 / 8 /
/// 11 for a bus. The PDF output has the same widths as the screen.
#[test]
fn wires_and_buses_are_as_wide_as_their_line_width() {
    const STEP: f64 = 1000.0 / 300.0 / 0.516;
    // widths in mil of the lines on the screen and in the PDF
    let widths = |s: &Sheet| -> (Vec<f64>, Vec<f64>) {
        let (mut screen, mut pdf) = (Vec::new(), Vec::new());
        let mut full = Context::default().run_ui(Default::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(9000.0, 6000.0)));
            let page = WRect::new(Point::ORIGIN, Point::new(s.width, s.height));
            v.fit(page, 0.0);
            let (shapes, _) = tr_render::sheet::object_shapes(&painter, &v, s);
            let one = f64::from(v.len(mil(1000.0))) / 1000.0;
            screen = (shapes.iter())
                .filter_map(|shape| match shape {
                    Shape::LineSegment { stroke, .. } => Some(f64::from(stroke.width) / one),
                    Shape::Path(p) => Some(f64::from(p.stroke.width) / one),
                    _ => None,
                })
                .collect();
            let content = tr_render::sheet_pdf::sheet_page(&painter, s).content;
            let words: Vec<&str> = content.split_whitespace().collect();
            pdf = (words.windows(2))
                .filter(|w| w[1] == "w")
                .map(|w| w[0].parse::<f64>().unwrap() / 0.0254)
                .collect();
        });
        full.textures_delta.clear();
        (screen, pdf)
    };
    for (kind, steps) in [
        (SchKind::Wire, [1.0, 2.0, 5.0, 8.0]),
        (SchKind::BusEntry, [1.0, 2.0, 5.0, 8.0]),
        (SchKind::Bus, [3.0, 5.0, 8.0, 11.0]),
    ] {
        let mut o = at(1, kind, 1000.0, 1000.0);
        if kind == SchKind::BusEntry {
            o.corner = Some(Point::mil(1100.0, 1100.0));
        } else {
            o.points = vec![Point::mil(1000.0, 1000.0), Point::mil(2000.0, 1000.0)];
        }
        let mut drawn = Vec::new();
        for (class, steps) in (0..).zip(steps) {
            o.line_width = class;
            let (screen, pdf) = widths(&sheet(vec![o.clone()]));
            assert_eq!(screen.len(), 1, "{kind:?} {class}");
            let pen = (screen[0] / STEP).round().max(1.0);
            assert_eq!(pen, steps, "{kind:?} {class}: {} mil", screen[0]);
            // the thinnest line is one device step in both, not a size in mil
            let same = |w: &f64| (w - screen[0]).abs() < 0.2;
            assert!(class == 0 && kind != SchKind::Bus || pdf.iter().any(same));
            drawn.push(screen[0]);
        }
        assert!(drawn.windows(2).all(|w| w[0] < w[1]), "{kind:?} {drawn:?}");
        // a KiCad sheet has no such classes
        o.line_width = 3;
        let mut s = sheet(vec![o]);
        s.file_name = "LookZoo.kicad_sch".into();
        assert!((widths(&s).0[0] - drawn[1]).abs() < 0.01, "{kind:?}");
    }
}

/// The copper of a pad was drawn around its hole although the file sets it beside the hole. Expected, measured in the
/// reference tool: a shift of 15 / 7 mil on a pad turned by 30° puts the copper 9.49 / 13.56 mil from the hole.
#[test]
fn a_pad_with_its_hole_off_the_middle_is_drawn_so() {
    use tr_model::{Hole, PadShape, PadShapeKind};
    let mut b = tr_model::BoardBuilder::new(2, mil(62.0));
    let shape = PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mil(100.0),
        size_y: mil(60.0),
        offset: Point::mil(15.0, 7.0),
    };
    let hole = Hole::round(mil(24.0), true);
    let id = b.add_th_pad(None, "1", Point::mil(500.0, 500.0), shape, hole, None);
    b.pad_mut(id).unwrap().rotation = 30.0;
    let scene = tr_render::board::build_scene(&b.build());
    let middle = |m: &tr_render::board::LayerMesh| {
        [0, 1].map(|axis| {
            let all = m.pos.iter().map(|p| p[axis]);
            let (lo, hi) = (
                all.clone().fold(f64::MAX, f64::min),
                all.fold(f64::MIN, f64::max),
            );
            (lo + hi) / 2.0
        })
    };
    let hole = middle(&scene.holes);
    let lands = scene.layers.iter().filter(|m| m.pos.len() >= 4);
    let mut seen = 0;
    for land in lands {
        let at = middle(land);
        for (axis, want) in [9.49, 13.56].into_iter().enumerate() {
            let got = (at[axis] - hole[axis]) / mil(1.0) as f64;
            assert!(
                (got - want).abs() < 0.02,
                "{:?}: {got} mil, {want}",
                land.layer
            );
        }
        seen += 1;
    }
    assert!(seen > 0, "the pad is drawn");
}

/// An elliptical arc ended beside its place: its angles are the directions of its ends from the centre, not the
/// parameter of the ellipse. Measured with the radii 400 and 250: the end at 30 degrees is 294 right of the centre
/// and 170 above it.
#[test]
fn an_elliptical_arc_ends_in_the_direction_of_its_angle() {
    for (from, to, first, last, over_the_top) in [
        (0.0, 30.0, (400.0, 0.0), (294.0, 170.0), false),
        (30.0, 180.0, (294.0, 170.0), (-400.0, 0.0), true),
        (210.0, 330.0, (-294.0, -170.0), (294.0, -170.0), false),
        (0.0, 360.0, (400.0, 0.0), (400.0, 0.0), true),
        (90.0, 90.0, (0.0, 250.0), (0.0, 250.0), true),
    ] {
        let mut o = at(1, SchKind::EllipticalArc, 1000.0, 1000.0);
        (o.radius, o.radius2) = (mil(400.0), mil(250.0));
        (o.start_angle, o.end_angle) = (from, to);
        let scene = painted(&sheet(vec![o]));
        let points: Vec<_> = scene.paths.iter().flat_map(|p| &p.points).collect();
        let near = |p: &(f64, f64), q: (f64, f64)| {
            (p.0 - 1000.0 - q.0).abs() < 1.0 && (p.1 - 1000.0 - q.1).abs() < 1.0
        };
        assert!(near(points[0], first), "{from}: {:?}", points[0]);
        let end = points.last().unwrap();
        assert!(near(end, last), "{to}: {end:?}");
        // the drawn points stand up to 6 degrees apart, 1.4 of 250 below the top
        let top = points.iter().map(|p| p.1 - 1000.0).fold(-250.0, f64::max);
        assert_eq!(top > 248.0, over_the_top, "{from} {to}: {top}");
    }
}

/// A line of a symbol that slopes down came out as the other diagonal once its part was turned or mirrored, its ends were
/// sorted like the corners of a rectangle (Q-488). Expected: the line goes from its first to its second end, whichever
/// way it slopes.
#[test]
fn a_slanted_line_goes_between_its_own_two_ends() {
    for (from, to) in [
        ((1000.0, 1000.0), (1200.0, 1100.0)),
        ((1000.0, 1100.0), (1200.0, 1000.0)),
        ((1200.0, 1000.0), (1000.0, 1100.0)),
    ] {
        let mut o = at(1, SchKind::Line, from.0, from.1);
        o.corner = Some(Point::new(mil(to.0), mil(to.1)));
        let scene = painted(&sheet(vec![o]));
        let near =
            |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).abs() < 1.0 && (p.1 - q.1).abs() < 1.0;
        let ends = scene
            .paths
            .iter()
            .filter_map(|p| Some((*p.points.first()?, *p.points.last()?)));
        let mut drawn = scene.pieces.iter().copied().chain(ends);
        assert!(
            drawn.any(|(a, b)| near(a, from) && near(b, to)),
            "{from:?} {to:?}: {:?}",
            scene.pieces
        );
    }
}
