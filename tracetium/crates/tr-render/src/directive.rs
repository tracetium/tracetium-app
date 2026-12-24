//! The look of a directive – a Parameter Set (record 43) and the differential-pair directive (QUEUE Q-228, owner
//! click-through 2026-11-21: sheet objects must look like the reference).
//!
//! Measured in the reference (scratch sheet with sets of both Styles at Orientation 0..3, long names, a set with a
//! visible parameter and two differential-pair directives; read from its vector export, the captures agree). Location
//! = (0, 0), y up, mil, Orientation 0 (the drawing turns with Orientation in quarter turns counter-clockwise):
//! - `Style` absent / 0 = Large: a stem (0, 0) .. (60, 0) and a circle of diameter 120 centred at (120, 0), both with
//!   the 10-mil pen; a serif "i" centred in the circle; the label (`Name`) starts 20 mil after the circle on the same
//!   baseline as the "i". The label text is never turned: Orientation 1 puts it centred above the circle (its bottom
//!   ~20 mil above), 2 right-aligned ending 20 mil before the circle, 3 centred below (its top ~20 mil below). A long
//!   name is not clipped.
//! - `Style` 1 = Tiny: a stem of 20 and a circle of diameter 40 centred at (40, 0), hairline; no "i" and no label.
//! - A set with a child parameter `DifferentialPair` = `True` is drawn as the differential-pair directive whatever its
//!   Style: no circle, no label; a hairline leader (0, 0) .. (50, 50); two 10-mil zig-zags from x 50 to 210 – the P line
//!   at y 75 with a 20-mil bump up between x 90 and 170 (45° flanks), the N line at y 50 with the mirrored dip down. A
//!   shadow copy in [`SHADOW_RGB`] offset by (+10, -10) is drawn first, its leader from the location to (60, 40).
//! - Strokes in the set's `Color` (the factory default is red, 255); no fill. A visible child parameter draws only its
//!   value at its own location (the ordinary parameter painter).
//!
//! UNVERIFIED (not measured; listed for the RefEDA lane): the label position for a sheet whose system font is not
//! Times New Roman 10 (the label uses the sheet's font 1), the differential pair turned by Orientation 1..3 and its
//! shadow for a Color other than red, the look of Blanket / Compile Mask / PCB Layout directives.
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect};

/// Colour of the differential pair's shadow copy (measured on a red directive).
pub const SHADOW_RGB: (u8, u8, u8) = (0xD0, 0xA1, 0x9E);

/// No directive draws its strokes, and none starts its label, farther than this from its location along X or Y, in any
/// look and orientation: the shadow of a differential pair ends 220 mil away, and half its pen is 5.
pub const REACH_MIL: f64 = 225.0;

/// Corners of the drawn circles (a closed polygon close enough to the circle at every zoom).
const CIRCLE_SEGMENTS: usize = 48;

/// How a directive is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectiveStyle {
    Large,
    Tiny,
    DiffPair,
}

impl DirectiveStyle {
    /// From the set's Style and its child parameters (a `DifferentialPair` = `True` child wins over the Style).
    pub fn of(sheet: &Sheet, o: &SchObject) -> DirectiveStyle {
        let pair = sheet.children(o.id).any(|c| {
            c.kind == SchKind::Parameter
                && c.name.trim().eq_ignore_ascii_case("DifferentialPair")
                && matches!(c.text.trim().to_ascii_lowercase().as_str(), "true" | "t")
        });
        if pair {
            DirectiveStyle::DiffPair
        } else if o.style == 1 {
            DirectiveStyle::Tiny
        } else {
            DirectiveStyle::Large
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// One stroke: points (sheet coordinates), closed, the 10-mil pen (else hairline), part of the shadow copy.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub pts: Vec<Point>,
    pub closed: bool,
    pub thick: bool,
    pub shadow: bool,
}

/// The drawing of one directive: strokes in drawing order, the centre of the "i" (Large only), the label anchor with
/// its justification (sheet text codes: 1 bottom-centre, 3 left-centre, 5 right-centre, 7 top-centre; Large only) and
/// the box of the strokes.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectiveLook {
    pub style: DirectiveStyle,
    pub strokes: Vec<Stroke>,
    pub info_at: Option<Point>,
    pub label: Option<(Point, u8)>,
    pub bbox: Rect,
}

fn circle(cx: f64, r: f64) -> Vec<(f64, f64)> {
    (0..CIRCLE_SEGMENTS)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / CIRCLE_SEGMENTS as f64;
            (cx + r * t.cos(), r * t.sin())
        })
        .collect()
}

/// The directive's drawing at its location, turned by its Orientation (see the module notes).
pub fn look(sheet: &Sheet, o: &SchObject) -> DirectiveLook {
    let style = DirectiveStyle::of(sheet, o);
    let turns = o.orientation & 3;
    let at = o.location;
    let turn = |(x, y): (f64, f64)| {
        let (mut x, mut y) = (x, y);
        for _ in 0..turns {
            (x, y) = (-y, x);
        }
        (x, y)
    };
    let place = |q: (f64, f64)| {
        let (x, y) = turn(q);
        at + Point::new(mil(x), mil(y))
    };
    let mk = |pts: Vec<(f64, f64)>, closed: bool, thick: bool, shadow: bool| Stroke {
        pts: pts.into_iter().map(place).collect(),
        closed,
        thick,
        shadow,
    };
    let mut strokes = Vec::new();
    let mut info_at = None;
    let mut label = None;
    match style {
        DirectiveStyle::Large => {
            strokes.push(mk(vec![(0.0, 0.0), (60.0, 0.0)], false, true, false));
            strokes.push(mk(circle(120.0, 60.0), true, true, false));
            let c = place((120.0, 0.0));
            info_at = Some(c);
            let g = mil(80.0);
            label = Some(match turns {
                0 => (c + Point::new(g, 0), 3),
                1 => (c + Point::new(0, g), 1),
                2 => (c - Point::new(g, 0), 5),
                _ => (c - Point::new(0, g), 7),
            });
        }
        DirectiveStyle::Tiny => {
            strokes.push(mk(vec![(0.0, 0.0), (20.0, 0.0)], false, false, false));
            strokes.push(mk(circle(40.0, 20.0), true, false, false));
        }
        DirectiveStyle::DiffPair => {
            let zig = |dx: f64, dy: f64, y: f64, bump: f64| {
                [50.0, 90.0, 110.0, 150.0, 170.0, 210.0]
                    .iter()
                    .enumerate()
                    .map(|(k, x)| (x + dx, if (2..=3).contains(&k) { bump } else { y } + dy))
                    .collect::<Vec<_>>()
            };
            for (dx, dy, shadow) in [(10.0, -10.0, true), (0.0, 0.0, false)] {
                strokes.push(mk(zig(dx, dy, 75.0, 95.0), false, true, shadow));
                strokes.push(mk(zig(dx, dy, 50.0, 30.0), false, true, shadow));
                strokes.push(mk(
                    vec![(0.0, 0.0), (50.0 + dx, 50.0 + dy)],
                    false,
                    false,
                    shadow,
                ));
            }
        }
    }
    let mut bbox = Rect::new(at, at);
    for p in strokes.iter().flat_map(|s| s.pts.iter()) {
        bbox = bbox.union(Rect::new(*p, *p));
    }
    DirectiveLook {
        style,
        strokes,
        info_at,
        label,
        bbox,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, SchObject};

    fn set(style: i32, orientation: u8) -> (Sheet, SchObject) {
        let mut o = SchObject::new(SchId(1), SchKind::ParameterSet);
        o.location = Point::new(mil(1000.0), mil(1000.0));
        o.style = style;
        o.orientation = orientation;
        let s = Sheet {
            file_name: "D.SchDoc".into(),
            width: mil(11500.0),
            height: mil(7600.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: false,
            objects: vec![SchObject::new(SchId(0), SchKind::Sheet), o.clone()],
            header: tr_model::sch::Props::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        (s, o)
    }

    fn at(x: f64, y: f64) -> Point {
        Point::new(mil(x), mil(y))
    }

    #[test]
    fn large_turns_the_circle_but_not_the_label() {
        let (s, o) = set(0, 0);
        let l = look(&s, &o);
        assert_eq!(l.style, DirectiveStyle::Large);
        assert_eq!(
            l.strokes[0].pts,
            vec![at(1000.0, 1000.0), at(1060.0, 1000.0)]
        );
        assert_eq!(l.info_at, Some(at(1120.0, 1000.0)));
        assert_eq!(l.label, Some((at(1200.0, 1000.0), 3)));
        assert_eq!(l.bbox, Rect::new(at(1000.0, 940.0), at(1180.0, 1060.0)));
        let (s, o) = set(0, 3);
        let l = look(&s, &o);
        assert_eq!(l.strokes[0].pts[1], at(1000.0, 940.0));
        assert_eq!(l.info_at, Some(at(1000.0, 880.0)));
        assert_eq!(l.label, Some((at(1000.0, 800.0), 7)));
    }

    #[test]
    fn tiny_has_no_label_and_a_hairline() {
        let (s, o) = set(1, 1);
        let l = look(&s, &o);
        assert_eq!(l.style, DirectiveStyle::Tiny);
        assert!(l.label.is_none() && l.info_at.is_none());
        assert!(l.strokes.iter().all(|s| !s.thick));
        assert_eq!(l.bbox, Rect::new(at(980.0, 1000.0), at(1020.0, 1060.0)));
    }

    #[test]
    fn a_differential_pair_child_wins_over_the_style() {
        let (mut s, o) = set(1, 0);
        let mut c = SchObject::new(SchId(2), SchKind::Parameter);
        c.owner = Some(SchId(1));
        c.name = "DifferentialPair".into();
        c.text = "True".into();
        c.hidden = true;
        s.objects.push(c);
        let l = look(&s, &o);
        assert_eq!(l.style, DirectiveStyle::DiffPair);
        assert_eq!(l.strokes.len(), 6);
        assert!(l.strokes[..3].iter().all(|s| s.shadow));
        assert_eq!(
            l.strokes[3].pts,
            [
                (50, 75),
                (90, 75),
                (110, 95),
                (150, 95),
                (170, 75),
                (210, 75)
            ]
            .iter()
            .map(|(x, y)| at(1000.0 + *x as f64, 1000.0 + *y as f64))
            .collect::<Vec<_>>()
        );
        assert_eq!(l.strokes[2].pts[1], at(1060.0, 1040.0));
        assert_eq!(l.strokes[5].pts[1], at(1050.0, 1050.0));
    }
}
