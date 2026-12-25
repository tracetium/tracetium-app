//! QUEUE Q-404: the end shapes of sheet lines. The expected corners are the measured ones, in mils.
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{sheet_shapes, sheet_shapes_culled_by, PaintStats};
use tr_render::view::View;

type P = (f64, f64);

fn line(pts: &[P], keys: &[(&str, &str)]) -> SchObject {
    let mut o = SchObject::new(SchId(1), SchKind::Polyline);
    o.points = pts.iter().map(|p| Point::new(mil(p.0), mil(p.1))).collect();
    o.line_width = 1;
    for (k, v) in keys {
        o.props.set(k, *v);
    }
    o
}

fn sheet(o: SchObject) -> Sheet {
    Sheet {
        file_name: "Ends.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), o],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn view(area: WRect) -> View {
    let mut v = View::new(Rect::from_min_size(Pos2::ZERO, egui::vec2(4000.0, 3000.0)));
    v.fit(area, 0.0);
    v
}

fn with_painter<R>(f: impl Fn(&egui::Painter) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        out = Some(f(&ui.ctx().layer_painter(LayerId::background())));
    });
    full.textures_delta.clear();
    out.unwrap()
}

/// One drawn path or disc in sheet mils: corners (a disc: its centre and the point right of it), filled, stroke width.
#[derive(Debug, Clone)]
struct Seen {
    pts: Vec<P>,
    filled: bool,
    closed: bool,
    pen: f32,
}

/// What the painter draws for `o` without the paper; whole sheet in view, 1 px per mil.
fn seen(o: SchObject) -> (Vec<Seen>, PaintStats) {
    let s = sheet(o);
    let v = view(WRect::new(Point::ORIGIN, Point::new(s.width, s.height)));
    let (shapes, stats) = with_painter(|p| sheet_shapes(p, &v, &s));
    let m = |p: Pos2| {
        let w = v.to_world(p);
        (w.x as f64 / mil(1.0) as f64, w.y as f64 / mil(1.0) as f64)
    };
    let list = shapes.iter().filter_map(|x| match x {
        Shape::Path(p) => Some(Seen {
            pts: p.points.iter().map(|q| m(*q)).collect(),
            filled: p.fill != Color32::TRANSPARENT,
            closed: p.closed,
            pen: p.stroke.width,
        }),
        Shape::Circle(c) => Some(Seen {
            pts: vec![m(c.center), m(c.center + egui::vec2(c.radius, 0.0))],
            filled: true,
            closed: true,
            pen: c.stroke.width,
        }),
        _ => None,
    });
    (list.collect(), stats)
}

fn same(got: &[P], want: &[P]) -> bool {
    let near = |a: &P, b: &P| (a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1;
    got.len() == want.len()
        && want
            .iter()
            .all(|w| got.iter().filter(|g| near(g, w)).count() == 1)
}

/// The outlines of the end shapes: every path after the line itself that is stroked, and the discs.
fn outlines(o: SchObject) -> Vec<Vec<P>> {
    let (all, stats) = seen(o);
    assert!(stats.line_ends > 0, "{stats:?}");
    all.into_iter()
        .skip(1)
        .filter(|s| s.pen > 0.0 || s.pts.len() == 2)
        .map(|s| s.pts)
        .collect()
}

/// The measured corners at the end (2000, 1500) of a line that runs to the right, relative to it, for unit 10.
fn table() -> [(&'static str, Vec<Vec<P>>); 6] {
    [
        (
            "1",
            vec![vec![(-40.0, 13.333), (0.0, 0.0), (-40.0, -13.333)]],
        ),
        ("2", vec![vec![(15.0, 0.0), (-40.0, 20.0), (-40.0, -20.0)]]),
        (
            "3",
            vec![
                vec![(20.0, 10.0), (0.0, 0.0), (20.0, -10.0)],
                vec![(0.0, 10.0), (-20.0, 0.0), (0.0, -10.0)],
            ],
        ),
        (
            "4",
            vec![vec![
                (10.0, 0.0),
                (30.0, 15.0),
                (0.0, 15.0),
                (-20.0, 0.0),
                (0.0, -15.0),
                (30.0, -15.0),
            ]],
        ),
        ("5", vec![vec![(0.0, 0.0), (10.0, 0.0)]]),
        (
            "6",
            vec![vec![
                (-15.0, -15.0),
                (15.0, -15.0),
                (15.0, 15.0),
                (-15.0, 15.0),
            ]],
        ),
    ]
}

/// `want` moved to `at` after `turn`, times `k`.
fn placed(want: &[Vec<P>], k: f64, at: P, turn: impl Fn(P) -> P) -> Vec<Vec<P>> {
    want.iter()
        .map(|l| {
            l.iter()
                .map(|p| {
                    let q = turn((p.0 * k, p.1 * k));
                    (at.0 + q.0, at.1 + q.1)
                })
                .collect()
        })
        .collect()
}

fn check(got: Vec<Vec<P>>, want: Vec<Vec<P>>, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: {got:?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(same(g, w), "{what}: {g:?}, expected {w:?}");
    }
}

#[test]
fn every_shape_has_the_measured_corners_at_every_width_and_size() {
    // unit in tens of mils: line width 0 and 1 → 10, 2 → 30, 3 → 50, times size + 1
    for (width, w) in [(0u8, 1.0), (1, 1.0), (2, 3.0), (3, 5.0)] {
        for size in 0..4 {
            for (n, want) in table() {
                let size_key = size.to_string();
                let mut o = line(
                    &[(1000.0, 1500.0), (2000.0, 1500.0)],
                    &[("EndLineShape", n), ("LineShapeSize", &size_key)],
                );
                o.line_width = width;
                let k = w * (size as f64 + 1.0);
                check(
                    outlines(o),
                    placed(&want, k, (2000.0, 1500.0), |p| p),
                    &format!("shape {n} width {width} size {size}"),
                );
            }
        }
    }
}

#[test]
fn a_shape_turns_with_its_own_leg_and_the_start_is_the_mirror_image() {
    let r = std::f64::consts::FRAC_1_SQRT_2;
    for (n, want) in table() {
        // the disc of a circle has no direction
        let want_at = |at: P, turn: &dyn Fn(P) -> P| {
            if n == "5" {
                placed(&want, 1.0, at, |p| p)
            } else {
                placed(&want, 1.0, at, turn)
            }
        };
        // the start leg goes down (the shape points up), the end leg up to the right
        let bent = [
            (1000.0, 2000.0),
            (1000.0, 1000.0),
            (2000.0, 1000.0),
            (2500.0, 1500.0),
        ];
        check(
            outlines(line(&bent, &[("StartLineShape", n)])),
            want_at((1000.0, 2000.0), &|p| (-p.1, p.0)),
            &format!("start {n}"),
        );
        check(
            outlines(line(&bent, &[("EndLineShape", n)])),
            want_at((2500.0, 1500.0), &|p| ((p.0 - p.1) * r, (p.0 + p.1) * r)),
            &format!("end {n}"),
        );
        // both ends of a horizontal line shorter than its shapes, in full size
        let short = [(1000.0, 1500.0), (1010.0, 1500.0)];
        let mut both = want_at((1000.0, 1500.0), &|p| (-p.0, p.1));
        both.extend(want_at((1010.0, 1500.0), &|p| p));
        check(
            outlines(line(&short, &[("StartLineShape", n), ("EndLineShape", n)])),
            both,
            &format!("short {n}"),
        );
    }
}

#[test]
fn a_dashed_line_has_a_solid_shape_and_solid_shapes_are_filled() {
    let dashed = line(
        &[(1000.0, 1500.0), (2000.0, 1500.0)],
        &[
            ("EndLineShape", "2"),
            ("LineStyle", "1"),
            ("LineStyleExt", "1"),
        ],
    );
    let (all, stats) = seen(dashed);
    assert_eq!((stats.styled_lines, stats.line_ends), (1, 1));
    // the dashes are segments; the fill and the closed outline are the only paths
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].filled && all[1].closed && !all[1].filled);
    assert_eq!(all[1].pen, 10.0);
    // an open arrow is not filled
    let (all, _) = seen(line(
        &[(1000.0, 1500.0), (2000.0, 1500.0)],
        &[("EndLineShape", "1")],
    ));
    assert!(all.iter().all(|s| !s.filled && !s.closed), "{all:?}");
}

#[test]
fn a_plain_line_and_values_that_are_not_known_have_no_shape() {
    let pts = [(1000.0, 1500.0), (2000.0, 1500.0)];
    let mut plain = line(&[], &[("StartLineShape", "2"), ("EndLineShape", "2")]);
    plain.kind = SchKind::Line;
    plain.location = Point::new(mil(1000.0), mil(1500.0));
    plain.corner = Some(Point::new(mil(2000.0), mil(1500.0)));
    let one_point = [(1000.0, 1500.0), (1000.0, 1500.0)];
    for o in [
        plain,
        line(&pts, &[]),
        line(&pts, &[("EndLineShape", "7"), ("StartLineShape", "-1")]),
        line(&one_point, &[("EndLineShape", "2")]),
    ] {
        let (_, stats) = seen(o);
        assert_eq!((stats.line_ends, stats.objects), (0, 1), "{stats:?}");
    }
}

/// The line ends left of the view, its large arrow head reaches into it.
#[test]
fn a_shape_that_reaches_into_the_view_is_drawn() {
    let mut o = line(
        &[(500.0, 1500.0), (990.0, 1500.0)],
        &[("EndLineShape", "4"), ("LineShapeSize", "3")],
    );
    o.line_width = 3;
    let s = sheet(o);
    let v = view(WRect::new(
        Point::new(mil(1100.0), mil(1200.0)),
        Point::new(mil(1900.0), mil(1800.0)),
    ));
    let (culled, all) = with_painter(|p| {
        (
            sheet_shapes(p, &v, &s).1,
            sheet_shapes_culled_by(p, &v, &s, None).1,
        )
    });
    assert_eq!((culled.line_ends, all.line_ends), (1, 1));
}

/// The vector page has the arrow head as a filled triangle with an outline.
#[test]
fn the_pdf_page_has_the_shape() {
    let s = sheet(line(
        &[(1000.0, 1500.0), (2000.0, 1500.0)],
        &[("EndLineShape", "2")],
    ));
    let page = with_painter(|p| tr_render::sheet_pdf::sheet_page(p, &s));
    assert_eq!(page.stats.line_ends, 1);
    let corners = |end: &str| {
        page.content.lines().any(|l| {
            let n: Vec<f64> = l
                .split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect();
            let pts: Vec<P> = n
                .chunks(2)
                .filter(|c| c.len() == 2)
                .map(|c| (c[0] / 0.0254, c[1] / 0.0254))
                .collect();
            l.trim_end().ends_with(end)
                && pts.len() == 3
                && [(2015.0, 1500.0), (1960.0, 1520.0), (1960.0, 1480.0)]
                    .iter()
                    .all(|w| {
                        pts.iter()
                            .any(|g| (g.0 - w.0).abs() < 0.2 && (g.1 - w.1).abs() < 0.2)
                    })
        })
    };
    assert!(corners("h f") && corners("h S"), "{}", page.content);
}
