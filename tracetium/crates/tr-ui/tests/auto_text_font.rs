//! Automatic places of designators in an installed font (Q-137). Own test binary: the index of the installed fonts is
//! built once per process from `TR_FONT_DIRS`, here the bundled faces. The sizes expected here are worked out by hand
//! from the tables of the font file: Arimo has 2048 units per em and a cell of 1854 + 434 units, which is the height of
//! the text; a string goes from the left edge of its first letter to the right edge of its last one.
use tr_model::auto_text::AutoPlace;
use tr_model::units::to_mil;
use tr_model::{
    mil, BoardBuilder, ComponentId, Expansion, Font, Layer, PadShape, Point, Side, TextId, TextRole,
};

const CELL: f64 = 1854.0 + 434.0;
/// "R1": R steps 1479 and starts at 168, 1 ends at 1039; both stand on the line and are 1409 high.
const R1: [f64; 2] = [1479.0 - 168.0 + 1039.0, 1409.0];
/// "Cmgy": steps 1479 (from 104), 1706, 1139, y ends at 1020; from 425 below the line to 1430.
const CMGY: [f64; 3] = [1479.0 - 104.0 + 1706.0 + 1139.0 + 1020.0, -425.0, 1430.0];

/// The window, which gives the board the sizes of installed fonts; the bundled faces stand for installed ones.
fn app() -> tr_ui::TracetiumApp {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts");
        std::env::set_var("TR_FONT_DIRS", dir);
    });
    tr_ui::TracetiumApp::new()
}

/// A part at (1000, 1000) mil: a pad 100 x 50 mil with 4 mil of mask in its middle.
fn part(words: &str, height: f64, font: (&str, bool, bool)) -> (BoardBuilder, ComponentId, TextId) {
    let mut b = BoardBuilder::new(2, 0);
    let at = Point::mil(1000.0, 1000.0);
    let c = b.add_component("R1", "P", at, 0.0, Side::Top);
    let shape = PadShape::rect(mil(100.0), mil(50.0));
    let pad = b.add_smd_pad(Some(c), "1", at, Layer::Copper(0), shape, None);
    b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(mil(4.0));
    let t = b.add_text(Layer::Overlay(Side::Top), at, mil(height), words);
    let x = b.text_mut(t).unwrap();
    (x.component, x.role) = (Some(c), TextRole::Designator);
    // an outline font has no stroke, whatever its record says
    x.stroke_width = mil(10.0);
    let (name, bold, italic) = font;
    x.font = Font::TrueType {
        name: name.into(),
        bold,
        italic,
    };
    (b, c, t)
}

fn near(p: Point, x: f64, y: f64) {
    let (px, py) = (to_mil(p.x) - 1000.0, to_mil(p.y) - 1000.0);
    // whole mils, and the letters are drawn on a grid of 1200 steps per cell
    let ok = |a: f64, b: f64| (a - b).abs() <= 0.5 + 0.15;
    assert!(ok(px, x) && ok(py, y), "({px}, {py}) for ({x}, {y})");
}

#[test]
fn strings_in_an_installed_font_go_to_their_place() {
    let _app = app();
    let arimo = ("Arimo", false, false);
    let place = |b: &BoardBuilder, t| b.board().texts().get(t).unwrap().clone();
    let set = |b: &mut BoardBuilder, c, n| {
        b.set_text_place(c, TextRole::Designator, AutoPlace::from_code(n))
    };
    let edge = 50.0 + 4.0 + 20.0;

    // right of the part, centred; then upright; then left on the other side of the board
    let (mut b, c, t) = part("R1", 60.0, arimo);
    let [w, h] = R1.map(|v| v / CELL * 60.0);
    assert!(set(&mut b, c, 8));
    near(place(&b, t).position, edge, -h / 2.0);
    b.text_mut(t).unwrap().rotation = 90.0;
    b.turn_component(c, Point::mil(1000.0, 1000.0), 360.0);
    near(place(&b, t).position, edge + h, -w / 2.0);
    b.text_mut(t).unwrap().rotation = 0.0;
    assert!(b.turn_over_component(c, mil(1000.0)));
    b.turn_component(c, Point::mil(1000.0, 1000.0), 180.0);
    // mirrored: the string goes to the left from its position
    assert!(place(&b, t).mirrored);
    near(place(&b, t).position, -edge, -h / 2.0);

    // below, with letters under the line, and with the border of an inverted string
    let (mut b, c, t) = part("Cmgy", 100.0, arimo);
    let [w, _, top] = CMGY.map(|v| v / CELL * 100.0);
    assert!(set(&mut b, c, 6));
    let under = 25.0 + 4.0 + 20.0;
    near(place(&b, t).position, -w / 2.0, -under - top);
    b.text_mut(t).unwrap().inverted = Some((mil(20.0), mil(20.0)));
    assert!(set(&mut b, c, 4));
    let low = CMGY[1] / CELL * 100.0;
    near(place(&b, t).position, -w / 2.0, under + 20.0 - low);

    // no size, no automatic place: a face that is not here, a style that is not here, a space at the end, two lines
    for (words, font) in [
        ("R1", ("No Such Font", false, false)),
        ("R1", ("Arimo", false, true)),
        ("R1 ", arimo),
        ("R\n1", arimo),
        ("R\u{4e00}", arimo),
    ] {
        let (mut b, c, t) = part(words, 60.0, font);
        assert!(!set(&mut b, c, 8), "{words:?} {font:?}");
        assert!(b
            .board()
            .auto_place_refused(c, TextRole::Designator)
            .is_some());
        // a number from a file then turns with its component
        b.text_mut(t).unwrap().auto_place = AutoPlace::from_code(8);
        assert!(b.turn_component(c, Point::mil(1000.0, 1000.0), 90.0));
        assert_eq!(place(&b, t).rotation, 90.0);
    }
    let (mut b, c, _) = part("R1", 60.0, ("ARIMO", true, false));
    assert!(set(&mut b, c, 8), "the bold face is here");
}

/// The Arial strings of the boards the reference tool saved: to the unit where Arial is installed (the Windows run).
/// Elsewhere within two mils with Arimo, which has the same steps, but digits lower by 42 of 2048 units (1.1 mil at this
/// height); its 1 has a foot and is wider, so a string that ends with it is left out there.
#[test]
fn arial_strings_stand_where_the_reference_tool_put_them() {
    let _app = app();
    let installed = tr_out::ttfont::find_face("Arial", false, false).is_some();
    let font = if installed { "Arial" } else { "Arimo" };
    let rows = include_str!("../../tr-model/tests/it/auto_text_more.csv");
    let rows: Vec<Vec<&str>> = rows.lines().map(|l| l.split(',').collect()).collect();
    let n = |v: &str| v.parse::<f64>().unwrap();
    let mut compared = 0;
    for r in rows.iter().filter(|r| r[7] == "outline" && r[4] == "D") {
        let [at_x, at_y] = [n(r[0]), n(r[1])];
        let mut b = BoardBuilder::new(2, 0);
        let c = b.add_component(r[5], "P", Point::mil(at_x, at_y), 0.0, Side::Top);
        // the outline of the measured part, x -105 … 345 and y -155 … 95, as one pad
        let shape = PadShape::rect(mil(450.0), mil(250.0));
        let middle = Point::mil(at_x + 120.0, at_y - 30.0);
        let pad = b.add_smd_pad(Some(c), "1", middle, Layer::Copper(0), shape, None);
        b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(0);
        // the comment of the same part, where it is at the same place, makes the designator step aside
        let both = rows.iter().filter(|q| q[..2] == r[..2]);
        let strings: Vec<_> = both
            .map(|q| {
                let layer = Layer::Overlay(Side::Top);
                let t = b.add_text(layer, middle, mil(n(q[8])), q[5]);
                let x = b.text_mut(t).unwrap();
                x.component = Some(c);
                x.role = match q[4] {
                    "D" => TextRole::Designator,
                    _ => TextRole::Comment,
                };
                x.stroke_width = mil(6.0);
                x.rotation = n(q[6]);
                x.inverted = (q[9] != "0").then(|| (mil(n(q[9])), mil(n(q[9]))));
                x.font = Font::TrueType {
                    name: font.into(),
                    bold: false,
                    italic: false,
                };
                (t, x.role, q)
            })
            .collect();
        for (_, role, q) in &strings {
            assert!(b.set_text_place(c, *role, AutoPlace::from_code(n(q[3]) as i64)));
        }
        for (t, _, q) in strings {
            let d = b.board().texts().get(t).unwrap().position - Point::mil(n(q[13]), n(q[14]));
            if !installed && q[5].ends_with('1') {
                continue;
            }
            let off = d.x.abs().max(d.y.abs());
            let allowed = if installed { 0 } else { mil(2.0) };
            assert!(off <= allowed, "{font} {q:?}: {d:?}");
            compared += 1;
        }
    }
    assert_eq!(compared, if installed { 46 } else { 42 });
}
