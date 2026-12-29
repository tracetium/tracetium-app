//! What a board text draws, for the checks and the pour: the stroke font of tr-out ([`tr_out::font`]) for a stroke
//! text, the glyph outlines of the installed face ([`tr_out::ttfont`]) for a TrueType text (the stroke glyphs when
//! the face is not installed), the bars of a barcode. The readable line under a barcode is not included.
//!
//! [`geometry_with_texts`] is the board geometry in which texts on copper layers are copper: RefEDA measures the
//! clearance to the box around such a text, reports it as a short when it touches a net, and keeps pours away from
//! that box (measured, [`tr_geom::model::TEXT_COPPER`]). A board without a rule record of that format, such as one read
//! from KiCad, counts the drawn glyphs themselves (UNVERIFIED against KiCad).

use std::sync::Arc;
use tr_geom::board::GeomBoard;
use tr_geom::model::{from_model_with_text, TextCopper, TextGeom, TextGeometry};
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::shape::{Poly, Pt};
use tr_model::{Board, Font, Text};
use tr_out::barcode::{bars, bars_sym, modules, Kind, Sym};
use tr_out::geom::{nm, pt};

/// tr-out nanometres to board units.
const K: i64 = tr_model::units::UNITS_PER_NM;

/// The texts of a board as the outputs draw them.
pub struct BoardTexts {
    /// How a text on a copper layer takes space: the box around it (boards of RefEDA) or its glyphs.
    pub copper: TextCopper,
}

impl BoardTexts {
    /// The texts of `b`: boxes when every stored rule record comes from a file of RefEDA, else glyphs.
    pub fn of(b: &Board) -> BoardTexts {
        // every record of RefEDA carries this key, those made from a KiCad project do not (a rule added to such a
        // board later does)
        let mut records = b.rules().iter().filter(|r| !r.raw.is_empty()).peekable();
        let from_file = records.peek().is_some() && records.all(|r| r.param("UNIQUEID").is_some());
        let copper = if from_file {
            TextCopper::Box
        } else {
            TextCopper::Glyphs
        };
        BoardTexts { copper }
    }
}

/// The board's geometry with its copper texts.
pub fn geometry_with_texts(b: &Board) -> GeomBoard {
    geometry_and_planes(b).0
}

/// [`geometry_with_texts`] and the cache of its plane layers.
pub fn geometry_and_planes(b: &Board) -> (GeomBoard, PlaneCache) {
    from_model_with_text(b, PlaneOpts::default(), Some(Arc::new(BoardTexts::of(b))))
}

fn poly(rings: &[Vec<tr_out::geom::Pt>]) -> Option<Poly> {
    let mut rings = rings
        .iter()
        .map(|r| r.iter().map(|q| Pt::new(q.x * K, q.y * K)).collect());
    Some(Poly {
        outer: rings.next()?,
        holes: rings.collect(),
    })
}

/// The bars of a barcode text; `None` for a kind that is not drawn or characters it cannot hold.
fn barcode(t: &Text, kind: &str, s: &str) -> Option<Vec<Poly>> {
    let kind = Kind::parse(kind)?;
    let (at, line, height) = (pt(t.position), nm(t.stroke_width), nm(t.height));
    let quads = match &t.barcode {
        None => bars(kind, s, at, line, height, t.rotation, t.mirrored),
        Some(p) => {
            let n = modules(kind, s).ok()?.iter().map(|w| *w as u32).sum();
            let sym = Sym::from_params(p, line, height, n);
            bars_sym(kind, s, at, sym, t.rotation, t.mirrored)
        }
    };
    let quads = quads.ok()?;
    Some(quads.iter().filter_map(|q| poly(&[q.to_vec()])).collect())
}

/// The glyph outlines of a TrueType text, one area per piece; `None` for another font or a face that is not
/// installed.
fn outlines(t: &Text, s: &str) -> Option<Vec<Poly>> {
    let Font::TrueType { name, bold, italic } = &t.font else {
        return None;
    };
    let spec = tr_out::ttfont::FontSpec {
        family: name,
        bold: *bold,
        italic: *italic,
    };
    let (at, height) = (pt(t.position), nm(t.height));
    let pieces = tr_out::ttfont::outline_pieces(spec, s, at, height, t.rotation, t.mirrored)?;
    Some(pieces.iter().filter_map(|p| poly(p)).collect())
}

/// The strokes of a text in the stroke font.
fn strokes(t: &Text, s: &str) -> TextGeom {
    let width = nm(t.stroke_width).max(0);
    let (at, height) = (pt(t.position), nm(t.height));
    let laid = tr_out::font::layout(s, at, height, width, t.rotation, t.mirrored);
    let line = |l: &Vec<tr_out::geom::Pt>| l.iter().map(|q| Pt::new(q.x * K, q.y * K)).collect();
    TextGeom::Strokes {
        lines: laid.strokes.iter().map(line).collect(),
        width: width * K,
    }
}

impl TextGeometry for BoardTexts {
    fn geometry(&self, b: &Board, t: &Text) -> Option<TextGeom> {
        let s = tr_out::font::resolve(b, t);
        let drawn = match &t.font {
            Font::Barcode { kind } => TextGeom::Areas(barcode(t, kind, &s)?),
            _ => outlines(t, &s).map_or_else(|| strokes(t, &s), TextGeom::Areas),
        };
        let empty = match &drawn {
            TextGeom::Strokes { lines, .. } => lines.is_empty(),
            TextGeom::Areas(a) => a.is_empty(),
        };
        (!empty).then_some(drawn)
    }

    fn copper(&self) -> TextCopper {
        self.copper
    }
}
