//! Look of an Off Sheet Connector (QUEUE Q-400 step 2): a stem and two chevrons, with the net name beyond them. The
//! file stores it as a power port record ([`SchObject::is_off_sheet_connector`]), but it draws none of the power
//! symbols of [`crate::power`]. The painter, the hit box and the selection frame all take the geometry from here.
//!
//! Measured in the reference tool (vector output, one sample of each state, orientation 0, mil from the hot spot):
//! - five lines, pen 9 to 10 mil, in the colour of the record; the other orientations are plain rotations;
//! - `Style` 0 (no key) is Left, 1 is Right; 2 and 7 draw as Left, and so does every other value here;
//! - the name is always horizontal, in the colour of the record and in the SYSTEM font of the sheet – the record's own
//!   `FontID` is ignored; it is drawn whether or not the record has `ShowNetName`;
//! - with the 10 pt system font its baseline lies at −30 (orientations 0 and 180°), +140 (90°) and −199 (270°); it
//!   starts at +140 (0°), ends at −140 (180°) or is centred on the stem (90° and 270°).
//!
//! Those points are the text's ascent / descent box centred on the stem 20 mil beyond the symbol (0°, 180°) or standing
//! on the end of the symbol (90°, 270°); that box places the name for the other font sizes too.
//!
//! UNVERIFIED: the name's place with a system font other than the measured one; the look on the reference's screen
//! (only its output was measured). A name `A\B\C` is drawn with a bar over A and B (measured); where exactly the bar
//! lies was measured for net labels only and is taken from [`crate::net_label`].

use crate::net_label::{NetLabelText, BAR_PEN_MIL};
use egui::Align;
use tr_model::sch::{SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};

/// (stored `Style`, name in Properties › Style).
pub const STYLES: [(i32, &str); 2] = [(0, "Left"), (1, "Right")];

/// Pen of the symbol in sheet mil.
pub const PEN_MIL: f64 = 10.0;

/// Where the symbol ends along its direction, in mil.
const END: f64 = 120.0;
/// Gap between the symbol and a name beside it, in mil.
const NAME_GAP: f64 = 20.0;

/// The [`STYLES`] entry a stored style draws as: 1 is Right, everything else Left.
pub fn drawn_style(style: i32) -> (i32, &'static str) {
    STYLES[usize::from(style == 1)]
}

/// The five lines of a stored style: ends (u, v) in mil, `u` along the connector's direction, `v` to its left.
fn lines(style: i32) -> [[(f64, f64); 2]; 5] {
    // each chevron: its apex on the stem's axis and where its two arms end
    let (stem, chevrons) = if drawn_style(style).0 == 1 {
        (70.0, [(70.0, 20.0), (120.0, 70.0)])
    } else {
        (20.0, [(20.0, 70.0), (70.0, 120.0)])
    };
    let arm = |k: usize, v: f64| [(chevrons[k].0, 0.0), (chevrons[k].1, v)];
    [
        [(0.0, 0.0), (stem, 0.0)],
        arm(0, 50.0),
        arm(0, -50.0),
        arm(1, 50.0),
        arm(1, -50.0),
    ]
}

/// `p` moved by `dx`, `dy`; a location from a damaged file stops at the end of the range.
fn shifted(p: Point, dx: Coord, dy: Coord) -> Point {
    Point::new(p.x.saturating_add(dx), p.y.saturating_add(dy))
}

/// The five lines of connector `o` on the sheet.
pub fn segments(o: &SchObject) -> [[Point; 2]; 5] {
    lines(o.style).map(|l| {
        l.map(|q| {
            let (x, y) = crate::power::to_world(o.orientation, q);
            shifted(o.location, x, y)
        })
    })
}

/// The sheet's system font (`SystemFont` of the sheet record; font 1 without a usable key).
pub fn system_font(sheet: &Sheet) -> u16 {
    sheet
        .objects
        .iter()
        .find(|o| o.kind == tr_model::sch::SchKind::Sheet)
        .and_then(|o| o.props.get("SystemFont"))
        .and_then(|v| v.trim().parse().ok())
        .filter(|id| sheet.font(*id).is_some())
        .unwrap_or(1)
}

/// How the name of a connector is placed.
#[derive(Debug, Clone, PartialEq)]
pub struct NamePlace {
    /// The name as drawn: without its negation marks, and the characters under a bar.
    pub shown: NetLabelText,
    /// The point of the baseline that `align` refers to.
    pub at: Point,
    /// The name starts at (`Min`), is centred on (`Center`) or ends at (`Max`) `at.x`.
    pub align: Align,
    /// The sheet font it is drawn in.
    pub font_id: u16,
    /// What it occupies.
    pub bbox: Rect,
}

/// Place of the connector's name; `None` without a name.
pub fn name_place(sheet: &Sheet, o: &SchObject) -> Option<NamePlace> {
    if o.text.is_empty() {
        return None;
    }
    let shown = NetLabelText::of(&o.text);
    let font_id = system_font(sheet);
    let (family, bold, size) = sheet
        .font(font_id)
        .map(|f| (f.name.as_str(), f.bold, f64::from(f.size)))
        .unwrap_or(("Times New Roman", false, 10.0));
    let em = crate::textlayout::em_mil(size);
    // a face without metrics: the proportions of Times New Roman and an average character
    let (ascent, descent, width) = match crate::sheet_fonts::face(family, bold).metrics() {
        Some(m) => (m.ascender_em(), m.descender_em(), m.width_em(&shown.text)),
        None => (0.891, 0.216, 0.6 * shown.text.chars().count() as f64),
    };
    let (ascent, descent, width) = (ascent * em, descent * em, width * em);
    let beside = (descent - ascent) / 2.0;
    let (x, y, align) = match o.orientation & 3 {
        0 => (END + NAME_GAP, beside, Align::Min),
        1 => (0.0, END + descent, Align::Center),
        2 => (-END - NAME_GAP, beside, Align::Max),
        _ => (0.0, -END - ascent, Align::Center),
    };
    let at = shifted(o.location, mil(x), mil(y));
    let left = -width * f64::from(align.to_factor());
    let bar = if shown.negated.is_empty() {
        0.0
    } else {
        BAR_PEN_MIL / 2.0 // half of the bar lies above the ascent
    };
    let bbox = Rect::new(
        shifted(at, mil(left), mil(-descent)),
        shifted(at, mil(left + width), mil(ascent + bar)),
    );
    Some(NamePlace {
        shown,
        at,
        align,
        font_id,
        bbox,
    })
}

/// What connector `o` occupies for hit tests and the selection frame: its lines and its name.
pub fn extent(sheet: &Sheet, o: &SchObject) -> Rect {
    let mut r = Rect::new(o.location, o.location);
    for p in segments(o).iter().flatten() {
        r.include(*p);
    }
    match name_place(sheet, o) {
        Some(n) => r.union(n.bbox),
        None => r,
    }
}
