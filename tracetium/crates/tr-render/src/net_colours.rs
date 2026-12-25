//! Net colours (QUEUE Q-483): the look of a coloured net on a sheet and on a board. The window hands the colours over
//! for one picture on this thread; outputs (Smart PDF, print) never have any.
//!
//! On a sheet the wires, buses, bus entries, junctions, net labels and port frames of the net take the colour, and a
//! pale band lies under its lines, so that also a colour near the usual wire colour is seen. On a board the copper of
//! the net takes the colour with a share of its layer colour, layer by layer – a coloured net on the bottom never
//! covers the copper above it. UNVERIFIED against the reference tool: both looks are our own.

use crate::board::BoardScene;
use egui::Color32;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use tr_model::sch::{SchId, SchKind, SchObject};

/// The coloured objects of one sheet.
pub type SheetColours = HashMap<SchId, Color32>;
/// The copper of the coloured nets of one board: one scene per colour.
pub type BoardColours = Vec<(Color32, BoardScene)>;

/// Smallest contrast of a line to light paper (WCAG 2 for graphics) and of a text (WCAG 2 AA). A thin line on dark
/// paper needs as much as a text: there the blues are hard to see.
const LINE_CONTRAST: f32 = 3.0;
const TEXT_CONTRAST: f32 = 4.5;
/// Share of the net colour in the band under a line; the rest is paper.
const BAND: f32 = 0.35;
/// Share of the net colour in the copper of a net; the rest is the layer colour.
const COPPER: f32 = 0.75;

thread_local! {
    /// The colours of the sheet being painted and its paper.
    static SHEET: RefCell<Option<(Rc<SheetColours>, Color32)>> = const { RefCell::new(None) };
    static BOARD: RefCell<Option<Rc<BoardColours>>> = const { RefCell::new(None) };
}

/// Run `f` with the net colours of the sheet it paints; `paper`: the colour behind the objects.
pub fn with_sheet<R>(
    colours: Option<Rc<SheetColours>>,
    paper: Color32,
    f: impl FnOnce() -> R,
) -> R {
    let old = SHEET.with(|c| c.replace(colours.map(|m| (m, paper))));
    let _back = crate::palette::AtEnd(|| SHEET.with(|c| *c.borrow_mut() = old.clone()));
    f()
}

/// Run `f` with the net colours of the board it paints.
pub fn with_board<R>(colours: Option<Rc<BoardColours>>, f: impl FnOnce() -> R) -> R {
    let old = BOARD.with(|c| c.replace(colours));
    let _back = crate::palette::AtEnd(|| BOARD.with(|c| *c.borrow_mut() = old.clone()));
    f()
}

/// The colours of the board being painted.
pub(crate) fn board() -> Option<Rc<BoardColours>> {
    BOARD.with(|c| c.borrow().clone())
}

/// Does a sheet object of this kind take the colour of its net? Pins, parts and power ports keep theirs.
pub fn takes_colour(k: SchKind) -> bool {
    use SchKind::{Bus, BusEntry, Junction, NetLabel, Port, Wire};
    matches!(k, Wire | Bus | BusEntry | Junction | NetLabel | Port)
}

/// The colour `o` is drawn in, readable on the paper. `None`: its own.
pub(crate) fn ink(o: &SchObject) -> Option<Color32> {
    let (c, paper) = raw(o)?;
    let least = match o.kind {
        SchKind::NetLabel => TEXT_CONTRAST,
        _ if dark(paper) => TEXT_CONTRAST,
        _ => LINE_CONTRAST,
    };
    Some(readable(c, paper, least))
}

/// The colour of the band under the line `o`.
pub(crate) fn band(o: &SchObject) -> Option<Color32> {
    let line = matches!(o.kind, SchKind::Wire | SchKind::Bus | SchKind::BusEntry);
    let (c, paper) = raw(o).filter(|_| line)?;
    Some(mix(c, paper, BAND))
}

fn raw(o: &SchObject) -> Option<(Color32, Color32)> {
    SHEET.with(|c| {
        let c = c.borrow();
        let (map, paper) = c.as_ref().filter(|_| takes_colour(o.kind))?;
        map.get(&o.id).map(|x| (*x, *paper))
    })
}

/// The colour of a net on a board: `c`, lighter when it could not be seen on the dark background.
pub fn on_board(c: Color32) -> Color32 {
    readable(c, crate::palette::PCB_BG, LINE_CONTRAST)
}

/// The copper of a net in `net` on a layer in `layer`.
pub(crate) fn copper(net: Color32, layer: Color32) -> Color32 {
    let c = mix(on_board(net), layer.to_opaque(), COPPER);
    // a layer that is drawn faded stays faded
    c.gamma_multiply(f32::from(layer.a()) / 255.0)
}

/// `share` of `a`, the rest of `b`.
fn mix(a: Color32, b: Color32, share: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) * share + f32::from(y) * (1.0 - share)).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn luminance(c: Color32) -> f32 {
    let l = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
}

/// Contrast of two colours as WCAG 2 defines it (1 … 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn dark(paper: Color32) -> bool {
    contrast(Color32::WHITE, paper) > contrast(Color32::BLACK, paper)
}

/// `c` made darker (light paper) or lighter (dark paper) in small steps until its contrast to `paper` is `least`.
fn readable(c: Color32, paper: Color32, least: f32) -> Color32 {
    let away = if dark(paper) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    (0..=20u8)
        .map(|k| mix(away, c, f32::from(k) / 20.0))
        .find(|x| contrast(*x, paper) >= least)
        .unwrap_or(away)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yellow on white and dark blue on the dark sheet are the hard cases.
    #[test]
    fn every_colour_is_readable_on_light_and_dark_paper() {
        let papers = [
            Color32::WHITE,
            Color32::from_rgb(255, 252, 248),
            crate::palette::SCH_SHEET,
            Color32::from_gray(128),
        ];
        for paper in papers {
            for i in 0..64u8 {
                let v = |n: u8| ((i >> (2 * n)) & 3) * 85;
                let c = Color32::from_rgb(v(0), v(1), v(2));
                for least in [LINE_CONTRAST, TEXT_CONTRAST] {
                    let r = readable(c, paper, least);
                    assert!(contrast(r, paper) >= least, "{c:?} on {paper:?}: {r:?}");
                    if contrast(c, paper) >= least {
                        assert_eq!(r, c, "a readable colour stays as chosen");
                    }
                }
            }
        }
    }
}
