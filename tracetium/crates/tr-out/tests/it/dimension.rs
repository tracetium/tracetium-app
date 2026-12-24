//! Dimension objects (tr-model `Dimension`) in the fabrication outputs: RefEDA plots the generated dimension lines
//! as draws with the line width and the value text like a board text, on the dimension's (mechanical) layer.
//! A dimension on a layer that is not plotted produces nothing; the documentation / Smart PDF gets a page for the
//! mechanical layer that holds the dimension.

use std::collections::HashMap;

use tr_model::{
    units::mm, Board, BoardBuilder, Contour, DimLine, DimText, Dimension, Font, Layer, Point, Rect,
};
use tr_out::gerber::GerberOptions;

const W_LINE: f64 = 0.1;
const W_TEXT: f64 = 0.12;

fn lines() -> Vec<(Point, Point)> {
    let p = Point::mm;
    vec![
        // dimension line + four arrow strokes
        (p(10.0, 5.0), p(30.0, 5.0)),
        (p(10.0, 5.0), p(11.0, 5.3)),
        (p(10.0, 5.0), p(11.0, 4.7)),
        (p(30.0, 5.0), p(29.0, 5.3)),
        (p(30.0, 5.0), p(29.0, 4.7)),
        // extension lines
        (p(10.0, 3.0), p(10.0, 6.0)),
        (p(30.0, 3.0), p(30.0, 6.0)),
    ]
}

fn dim(layer: Layer) -> Dimension {
    Dimension {
        measured: Vec::new(),
        arcs: Vec::new(),
        more_texts: Vec::new(),
        layer,
        kind: 1,
        lines: lines()
            .into_iter()
            .map(|(start, end)| DimLine {
                start,
                end,
                width: mm(W_LINE),
            })
            .collect(),
        text: Some(DimText {
            text: "20.00mm".into(),
            position: Point::mm(16.0, 6.0),
            height: mm(1.0),
            stroke_width: mm(W_TEXT),
            rotation: 0.0,
            font: Font::Stroke,
        }),
    }
}

fn base() -> BoardBuilder {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(40.0, 20.0),
    )));
    b
}

fn board_with(dims: &[Layer]) -> Board {
    let mut b = base();
    for &l in dims {
        b.push_dimension(dim(l));
    }
    b.build()
}

/// The same graphics as plain tracks + a plain text on mechanical layer 13.
fn board_as_primitives() -> Board {
    let mut b = base();
    for (s, e) in lines() {
        b.add_track(Layer::Mechanical(13), s, e, mm(W_LINE), None);
    }
    let t = b.add_text(
        Layer::Mechanical(13),
        Point::mm(16.0, 6.0),
        mm(1.0),
        "20.00mm",
    );
    b.text_mut(t).unwrap().stroke_width = mm(W_TEXT);
    b.build()
}

fn opts() -> GerberOptions {
    GerberOptions {
        software_version: "test".into(),
        ..Default::default()
    }
}

fn mech(board: &Board, layers: &[u16]) -> Vec<tr_out::OutFile> {
    tr_out::mechanical_layer_files(board, layers, &opts())
}

/// (aperture diameter mm, start nm, end nm).
type Draw = (f64, (i64, i64), (i64, i64));

/// D01 draws of a `%FSLAX46Y46*%` / `%MOMM*%` file (integer = nm): (aperture diameter mm, start, end).
fn draws(gbr: &str) -> Vec<Draw> {
    let mut aps: HashMap<String, f64> = HashMap::new();
    let mut cur = String::new();
    let (mut x, mut y) = (0i64, 0i64);
    let mut out = Vec::new();
    for raw in gbr.split(['\n', '*']) {
        let l = raw.trim().trim_start_matches('%');
        if let Some(r) = l.strip_prefix("ADD") {
            if let Some((num, rest)) = r.split_once('C') {
                if let Some(d) = rest.strip_prefix(',') {
                    let d = d.split('X').next().unwrap();
                    aps.insert(num.to_string(), d.parse().unwrap());
                }
            }
            continue;
        }
        if l.starts_with('D') && l[1..].chars().all(|c| c.is_ascii_digit()) && l.len() > 1 {
            let n = &l[1..];
            if n != "01" && n != "02" && n != "03" {
                cur = n.to_string();
            }
            continue;
        }
        if !(l.starts_with('X') || l.starts_with('Y')) || !l.ends_with("D01") && !l.ends_with("D02")
        {
            continue;
        }
        if l.contains('I') || l.contains('J') {
            continue; // arc segment
        }
        let body = &l[..l.len() - 3];
        let (mut nx, mut ny) = (x, y);
        if let Some(i) = body.find('X') {
            let end = body[i + 1..]
                .find('Y')
                .map(|k| i + 1 + k)
                .unwrap_or(body.len());
            nx = body[i + 1..end].parse().unwrap();
        }
        if let Some(i) = body.find('Y') {
            ny = body[i + 1..].parse().unwrap();
        }
        if l.ends_with("D01") {
            if let Some(&d) = aps.get(&cur) {
                out.push((d, (x, y), (nx, ny)));
            }
        }
        x = nx;
        y = ny;
    }
    out
}

fn text(f: &tr_out::OutFile) -> String {
    String::from_utf8(f.bytes.clone()).unwrap()
}

#[test]
fn dimension_lines_and_text_reach_the_mechanical_gerber() {
    let b = board_with(&[Layer::Mechanical(13)]);
    let files = mech(&b, &[13]);
    assert_eq!(files.len(), 1);
    let g = text(&files[0]);
    let d = draws(&g);
    let line_draws: Vec<_> = d.iter().filter(|x| (x.0 - W_LINE).abs() < 1e-9).collect();
    assert_eq!(line_draws.len(), lines().len(), "{g}");
    for (s, e) in lines() {
        // model units → nm (the Gerber integer)
        let k = mm(1.0) / 1_000_000;
        let (s, e) = ((s.x / k, s.y / k), (e.x / k, e.y / k));
        assert!(
            line_draws
                .iter()
                .any(|x| (x.1 == s && x.2 == e) || (x.1 == e && x.2 == s)),
            "missing draw {s:?}-{e:?}\n{g}"
        );
    }
    let text_draws = d.iter().filter(|x| (x.0 - W_TEXT).abs() < 1e-9).count();
    assert!(text_draws >= 7, "text strokes missing ({text_draws})\n{g}");
    // identical to the same lines drawn as tracks and the text as a plain board text (same code paths)
    let reference = mech(&board_as_primitives(), &[13]);
    assert_eq!(g, text(&reference[0]));
    assert!(files[0].skipped.is_empty(), "{:?}", files[0].skipped);
}

#[test]
fn dimension_on_unplotted_layer_produces_nothing() {
    let empty = mech(&board_with(&[]), &[13]);
    let other = mech(&board_with(&[Layer::Mechanical(14)]), &[13]);
    assert_eq!(text(&empty[0]), text(&other[0]));
    assert!(draws(&text(&other[0])).is_empty());
    // the fabrication set (no mechanical layers) is unchanged by a dimension on a mechanical layer
    let a = tr_out::fabrication_set(&board_with(&[]), &opts());
    let b = tr_out::fabrication_set(&board_with(&[Layer::Mechanical(13)]), &opts());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.name, y.name);
        if !x.name.ends_with(".gbrjob") {
            assert_eq!(x.bytes, y.bytes, "{}", x.name);
        }
    }
}

#[test]
fn dimension_on_silk_is_plotted_with_the_silk() {
    let b = board_with(&[Layer::Overlay(tr_model::Side::Top)]);
    let img = tr_out::image::layer_image(&b, tr_out::image::OutLayer::Silk(tr_model::Side::Top));
    let g = String::from_utf8(tr_out::gerber::write_gerber(&mut img.clone(), &b, &opts())).unwrap();
    let n = draws(&g)
        .iter()
        .filter(|x| (x.0 - W_LINE).abs() < 1e-9)
        .count();
    assert_eq!(n, lines().len(), "{g}");
}

#[test]
fn pdf_gets_a_page_with_the_dimension_strokes() {
    let plain = board_with(&[]);
    let b = board_with(&[Layer::Mechanical(13), Layer::Mechanical(14)]);
    assert_eq!(tr_out::pdf::dimension_mech_layers(&b), vec![13, 14]);
    let p0 = tr_out::pdf::layer_pages(&plain);
    let p1 = tr_out::pdf::layer_pages(&b);
    assert_eq!(p1.len(), p0.len() + 2);
    assert_eq!(p0.len(), tr_out::gerber_layers(&plain).len());
    // Gerber-set pages unchanged
    for (a, c) in p0.iter().zip(&p1) {
        assert_eq!(a.content, c.content);
    }
    let pg = &p1[p0.len()];
    assert!(pg.content.contains("mech_13.gbr"), "{}", pg.content);
    // the dimension line (10,5)-(30,5) in mm user space, width 0.1, plus the text strokes (width 0.12)
    assert!(
        pg.content.contains("0.1 w 10 5 m 30 5 l S"),
        "{}",
        pg.content
    );
    // the layer's own image follows the grey profile underlay
    let own = pg.content.rsplit("0 G 0 g\n").next().unwrap();
    let n_line = own.matches("0.1 w ").count();
    let n_text = own.matches("0.12 w ").count();
    assert_eq!(n_line, lines().len(), "{}", pg.content);
    assert!(n_text >= 7, "{}", pg.content);
    let pdf = tr_out::pdf::documentation_pdf(&b);
    assert!(pdf.starts_with(b"%PDF"));
}

/// An angular dimension has arcs and a baseline dimension several texts: both reach the Gerber like the same arc and
/// texts of the board.
#[test]
fn arcs_and_every_text_of_a_dimension_are_plotted() {
    let layer = Layer::Mechanical(13);
    let mut d = dim(layer);
    d.lines.clear();
    d.arcs.push(tr_model::DimArc {
        center: Point::mm(20.0, 8.0),
        radius: mm(6.0),
        start_angle: 20.0,
        sweep: 100.0,
        width: mm(W_LINE),
    });
    let mut second = d.text.clone().unwrap();
    second.text = "7.50mm".into();
    second.position = Point::mm(16.0, 12.0);
    d.more_texts.push(second);
    let mut with_dimension = base();
    with_dimension.push_dimension(d);

    let mut primitives = base();
    let (center, r, w) = (Point::mm(20.0, 8.0), mm(6.0), mm(W_LINE));
    primitives.add_arc(layer, center, r, 20.0, 120.0, w, None);
    for (y, words) in [(6.0, "20.00mm"), (12.0, "7.50mm")] {
        let t = primitives.add_text(layer, Point::mm(16.0, y), mm(1.0), words);
        primitives.text_mut(t).unwrap().stroke_width = mm(W_TEXT);
    }
    let plotted = |b: BoardBuilder| text(&mech(&b.build(), &[13])[0]);
    let got = plotted(with_dimension);
    assert!(got.contains("G03") || got.contains("G02"), "{got}");
    assert_eq!(got, plotted(primitives));
}
