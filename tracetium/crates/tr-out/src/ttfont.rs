//! TrueType text → filled outlines (Gerber regions) from an INSTALLED font file.
//!
//! RefEDA draws a TrueType text with the operating system's font; its Gerber holds the glyph outlines as regions.
//! No font is bundled (which font to ship as a substitute is an owner decision); the face is looked up by family
//! name + bold / italic in the system font folders (plus `TR_FONT_DIRS`, a path list). A family that is not
//! installed returns `None` – the caller then keeps the stroke-font fallback and counts it.
//!
//! Placement (corpus observation, R20261105T0709 – one board, Consolas digits, UNPROVEN for other fonts): the anchor
//! is the left end of the BASELINE (a "2" of the reference sits with its flat foot exactly on the anchor y, a "3"
//! overshoots 0.022 mm below it); the scale maps the text height to the font's cell height
//! (OS/2 usWinAscent + usWinDescent, else hhea ascender − descender) – a 3 mm Consolas "2" is 1.657 mm tall in the
//! reference. Mirrored texts run left of the anchor, rotation is about the anchor (same as the stroke font).
//! Grid (N-072, RefEDA measured 2026-11-20): the glyph outline is taken at a fixed cell of 1200 units, hinted for a
//! monochrome target with integer coordinates, and one unit is `round(height_coords / 1200)` coords – see
//! [`text_line_contours`].
//!
//! Font parsing: `ttf-parser` (character map, metrics) and `skrifa` (hinted outlines; both MIT OR Apache-2.0, pure
//! Rust). Curves are flattened into straight edges; the glyph
//! contours of a text are united with the non-zero fill rule (TrueType contour orientation) into pieces with holes.

use crate::geom::{Nm, Pt};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Segments per quadratic / cubic curve of the 1200-unit cell outline (RefEDA uses a finer fixed flattening – its "g"
/// has 309 vertices – the extremes are on-curve points either way).
const CURVE_STEPS: usize = 8;

#[derive(Clone)]
struct FaceRef {
    path: PathBuf,
    index: u32,
    bold: bool,
    italic: bool,
    /// 0 = the family name of the index key is this face's own family name (name id 1 – the name a document
    /// stores for a font); 1 = only its typographic family (name id 16) is: a width or weight variant that has a
    /// family name of its own ("Arial Narrow", "Arial Black" under "Arial").
    variant: u8,
    /// Position of the folder the file was found in, in [`font_dirs`] (system folders before the user's).
    dir: usize,
}

/// family (lower case) → faces
type Index = HashMap<String, Vec<FaceRef>>;

fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("TR_FONT_DIRS") {
        v.extend(std::env::split_paths(&p));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        v.push(Path::new(&w).join("Fonts"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(
            Path::new(&l)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    if let Some(h) = std::env::var_os("HOME") {
        let h = Path::new(&h);
        v.push(h.join(".local/share/fonts"));
        v.push(h.join(".fonts"));
        v.push(h.join("Library/Fonts"));
    }
    for d in [
        "/usr/share/fonts",
        "/usr/local/share/fonts",
        "/System/Library/Fonts",
        "/Library/Fonts",
    ] {
        v.push(PathBuf::from(d));
    }
    v
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out);
            }
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc") {
                out.push(p);
            }
        }
    }
}

/// The names a face is found by (lower case), each with its rank: 0 = the face's own family name (name id 1),
/// 1 = its typographic family (name id 16) when that is another name.
fn family_names(face: &ttf_parser::Face) -> Vec<(String, u8)> {
    let mut v: Vec<(String, u8)> = Vec::new();
    for (id, rank) in [
        (ttf_parser::name_id::FAMILY, 0u8),
        (ttf_parser::name_id::TYPOGRAPHIC_FAMILY, 1u8),
    ] {
        for n in face.names() {
            if n.name_id != id {
                continue;
            }
            if let Some(s) = n.to_string() {
                let s = s.trim().to_lowercase();
                if !s.is_empty() && !v.iter().any(|x| x.0 == s) {
                    v.push((s, rank));
                }
            }
        }
    }
    v
}

fn build_index() -> Index {
    let mut files: Vec<(usize, PathBuf)> = Vec::new();
    for (k, d) in font_dirs().iter().enumerate() {
        let mut found = Vec::new();
        walk(d, 4, &mut found);
        files.extend(found.into_iter().map(|f| (k, f)));
    }
    let mut idx: Index = HashMap::new();
    for (dir, f) in files {
        let Ok(data) = std::fs::read(&f) else {
            continue;
        };
        let n = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
        for i in 0..n {
            let Ok(face) = ttf_parser::Face::parse(&data, i) else {
                continue;
            };
            for (fam, variant) in family_names(&face) {
                idx.entry(fam).or_default().push(FaceRef {
                    path: f.clone(),
                    index: i,
                    bold: face.is_bold(),
                    italic: face.is_italic(),
                    variant,
                    dir,
                });
            }
        }
    }
    idx
}

fn index() -> &'static Index {
    static IDX: OnceLock<Index> = OnceLock::new();
    IDX.get_or_init(build_index)
}

fn substitutions() -> &'static Mutex<std::collections::BTreeSet<String>> {
    static SUBST: OnceLock<Mutex<std::collections::BTreeSet<String>>> = OnceLock::new();
    SUBST.get_or_init(Default::default)
}

/// Requested styles (family + bold / italic) that `find_face` had to serve with another face of the family because the
/// exact face is not installed – texts drawn with them differ from the reference (e.g. bold Consolas drawn regular).
pub fn substituted_faces() -> Vec<String> {
    substitutions()
        .lock()
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default()
}

/// How well `f` serves a request for the style (`bold`, `italic`): 0 = that style.
fn style_score(f: &FaceRef, bold: bool, italic: bool) -> u8 {
    (f.bold != bold) as u8 * 2 + (f.italic != italic) as u8
}

/// The face of `faces` (all found by one family name) for a style: the style first, then a face whose OWN family
/// name was asked for before a width / weight variant that only shares the typographic family ("Arial" is never
/// served by Arial Narrow while Arial is installed – both stand in the same folder and the variant's file name can
/// sort first), then the folder order of [`font_dirs`] (a system font before a font of the same name installed for
/// one user – OUR rule, what the operating system does with such a pair is UNVERIFIED), then the path.
fn choose(faces: &[FaceRef], bold: bool, italic: bool) -> Option<&FaceRef> {
    faces.iter().min_by_key(|f| {
        (
            style_score(f, bold, italic),
            f.variant,
            f.dir,
            f.path.clone(),
            f.index,
        )
    })
}

/// Which installed font file serves `family` in this style: file name (no folder), face index, the face's full
/// name and font revision – for messages (a text drawn with another version of a font differs from the reference
/// by micrometres). `None` = the family is not installed.
pub fn face_description(family: &str, bold: bool, italic: bool) -> Option<String> {
    let faces = index().get(&family.trim().to_lowercase())?;
    let best = choose(faces, bold, italic)?;
    let file = best
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let data = std::fs::read(&best.path).ok()?;
    let face = ttf_parser::Face::parse(&data, best.index).ok()?;
    let name = |id: u16| {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id)
            .find_map(|n| n.to_string())
            .unwrap_or_default()
    };
    // `head.fontRevision` (16.16 fixed) at offset 4 of the table
    let revision = face
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"head"))
        .and_then(|t| t.get(4..8))
        .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64 / 65536.0);
    Some(format!(
        "{file} #{} \"{}\" ({}), revision {}, units per em {}, {} bytes, font folder {} of {} candidates, own family name: {}",
        best.index,
        name(ttf_parser::name_id::FULL_NAME),
        name(ttf_parser::name_id::VERSION),
        revision.map_or("?".to_string(), |r| format!("{r:.3}")),
        face.units_per_em(),
        data.len(),
        best.dir,
        faces.len(),
        best.variant == 0,
    ))
}

/// Font file bytes + face index of the installed face for `family` (exact style, else the same family's closest).
pub fn find_face(family: &str, bold: bool, italic: bool) -> Option<(Arc<Vec<u8>>, u32)> {
    static DATA: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>> = OnceLock::new();
    let faces = index().get(&family.trim().to_lowercase())?;
    let score = |f: &FaceRef| style_score(f, bold, italic);
    let best = choose(faces, bold, italic)?;
    if score(best) > 0 {
        if let Ok(mut s) = substitutions().lock() {
            s.insert(format!("{} bold={bold} italic={italic}", family.trim()));
        }
    }
    let cache = DATA.get_or_init(Default::default);
    let mut m = cache.lock().ok()?;
    if let Some(d) = m.get(&best.path) {
        return Some((d.clone(), best.index));
    }
    let d = Arc::new(std::fs::read(&best.path).ok()?);
    m.insert(best.path.clone(), d.clone());
    Some((d, best.index))
}

struct Flat {
    contours: Vec<Vec<(f64, f64)>>,
    cur: Vec<(f64, f64)>,
    last: (f64, f64),
}

impl Flat {
    fn close_cur(&mut self) {
        if self.cur.len() >= 3 {
            self.contours.push(std::mem::take(&mut self.cur));
        } else {
            self.cur.clear();
        }
    }
}

/// Every point the scaler hands over, and every point of a flattened curve, is snapped to the integer grid of the
/// reference cell (N-072: every vertex of a RefEDA TrueType text is a whole multiple of the internal unit).
fn snap(v: f32) -> f64 {
    (v as f64).round()
}

impl skrifa::outline::OutlinePen for Flat {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close_cur();
        self.last = (snap(x), snap(y));
        self.cur.push(self.last);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.last = (snap(x), snap(y));
        self.cur.push(self.last);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x0, y0) = self.last;
        let (x1, y1, x, y) = (snap(x1), snap(y1), snap(x), snap(y));
        for k in 1..=CURVE_STEPS {
            let t = k as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            self.cur.push((
                (u * u * x0 + 2.0 * u * t * x1 + t * t * x).round(),
                (u * u * y0 + 2.0 * u * t * y1 + t * t * y).round(),
            ));
        }
        self.last = (x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.last;
        let (x1, y1, x2, y2, x, y) = (snap(x1), snap(y1), snap(x2), snap(y2), snap(x), snap(y));
        for k in 1..=CURVE_STEPS {
            let t = k as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.cur.push((
                (a * x0 + b * x1 + c * x2 + d * x).round(),
                (a * y0 + b * y1 + c * y2 + d * y).round(),
            ));
        }
        self.last = (x, y);
    }
    fn close(&mut self) {
        self.close_cur();
    }
}

/// Cell height in font units (OS/2 usWinAscent + usWinDescent, else hhea ascender − descender).
pub fn cell_units(face: &ttf_parser::Face) -> f64 {
    if let Some(os2) = face.tables().os2 {
        let c = os2.windows_ascender() as f64 + os2.windows_descender().unsigned_abs() as f64;
        if c > 0.0 {
            return c;
        }
    }
    (face.ascender() as f64 - face.descender() as f64).max(1.0)
}

/// Height of the fixed cell (in internal units) RefEDA takes every TrueType glyph outline at (N-072, measured
/// 2026-11-20 at 100 mm and 1 mm: the same integer outline at both heights).
pub const REF_CELL: f64 = 1200.0;

/// RefEDA coordinate unit (1e-7 inch) in nm.
const COORD_NM: f64 = 2.54;

/// Size of one internal unit in nm for a text of `height` nm: `round(height_coords / 1200)` coords (N-072:
/// 100 mm → 32808 coords, 1 mm → 328). Heights below one coord per unit keep the exact ratio.
pub fn unit_nm(height: Nm) -> f64 {
    let u = (height as f64 / COORD_NM / REF_CELL).round();
    if u >= 1.0 {
        u * COORD_NM
    } else {
        height as f64 / REF_CELL
    }
}

/// A parsed font face: `ttf-parser` for the character map and metrics, `skrifa` for the hinted outlines.
pub struct TextFace<'a> {
    tt: ttf_parser::Face<'a>,
    sk: skrifa::FontRef<'a>,
    /// Identity of the face for the glyph cache: file length, face index, `head` checkSumAdjustment (a checksum of
    /// the whole file).
    id: (usize, u32, u32),
}

impl<'a> TextFace<'a> {
    /// Face `index` of a font file (collections have several).
    pub fn parse(data: &'a [u8], index: u32) -> Option<Self> {
        let tt = ttf_parser::Face::parse(data, index).ok()?;
        let sum = tt
            .raw_face()
            .table(ttf_parser::Tag::from_bytes(b"head"))
            .and_then(|h| h.get(8..12))
            .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        Some(Self {
            tt,
            sk: skrifa::FontRef::from_index(data, index).ok()?,
            id: (data.len(), index, sum),
        })
    }

    /// The `ttf-parser` view (names, tables).
    pub fn tt(&self) -> &ttf_parser::Face<'a> {
        &self.tt
    }

    /// Pixels per em at which the cell height is [`REF_CELL`] (GDI-style: a positive font height is the cell height,
    /// rounded to whole pixels per em).
    pub fn ref_ppem(&self) -> f32 {
        (REF_CELL * self.tt.units_per_em() as f64 / cell_units(&self.tt))
            .round()
            .max(1.0) as f32
    }
}

/// One glyph at the reference cell: contours on the integer grid and the advance (whole units).
struct CellGlyph {
    contours: Vec<Vec<(f64, f64)>>,
    advance: f64,
}

/// Glyph outlines of a face at the reference cell, hinted with the TrueType interpreter for a monochrome target
/// (N-072 reproduced on Arial "g" / "H" / "HH" at 100 mm and 1 mm and on the TTINV probe: Arial 5 mm / 2 mm and
/// Consolas 3 mm within 0.01 µm); a face the interpreter refuses is scaled unhinted to the same grid.
struct CellOutlines<'a> {
    face: &'a TextFace<'a>,
    outlines: skrifa::outline::OutlineGlyphCollection<'a>,
    hinting: Option<skrifa::outline::HintingInstance>,
    ppem: f32,
}

impl<'a> CellOutlines<'a> {
    fn new(face: &'a TextFace<'a>) -> Self {
        use skrifa::outline::{Engine, HintingInstance, HintingOptions, Target};
        use skrifa::MetadataProvider as _;
        let outlines = face.sk.outline_glyphs();
        let ppem = face.ref_ppem();
        let hinting = HintingInstance::new(
            &outlines,
            skrifa::instance::Size::new(ppem),
            skrifa::instance::LocationRef::default(),
            HintingOptions {
                engine: Engine::Interpreter,
                target: Target::Mono,
            },
        )
        .ok();
        Self {
            face,
            outlines,
            hinting,
            ppem,
        }
    }

    fn glyph(&self, g: ttf_parser::GlyphId) -> CellGlyph {
        use skrifa::outline::DrawSettings;
        let linear = (self.face.tt.glyph_hor_advance(g).unwrap_or(0) as f64 * self.ppem as f64
            / self.face.tt.units_per_em().max(1) as f64)
            .round();
        let mut fl = Flat {
            contours: Vec::new(),
            cur: Vec::new(),
            last: (0.0, 0.0),
        };
        let Some(glyph) = self.outlines.get(skrifa::GlyphId::new(g.0 as u32)) else {
            return CellGlyph {
                contours: Vec::new(),
                advance: linear,
            };
        };
        let unhinted = DrawSettings::unhinted(
            skrifa::instance::Size::new(self.ppem),
            skrifa::instance::LocationRef::default(),
        );
        let drawn = match &self.hinting {
            Some(h) => glyph
                .draw(DrawSettings::hinted(h, false), &mut fl)
                .or_else(|_| {
                    fl.contours.clear();
                    fl.cur.clear();
                    glyph.draw(unhinted, &mut fl)
                }),
            None => glyph.draw(unhinted, &mut fl),
        };
        fl.close_cur();
        let advance = drawn
            .ok()
            .and_then(|m| m.advance_width)
            .map(|a| (a as f64).round())
            .unwrap_or(linear);
        CellGlyph {
            contours: fl.contours,
            advance,
        }
    }
}

/// Glyphs already drawn at the reference cell, per face ([`TextFace`] id) and glyph id. The cell does not depend on
/// the text height, so a glyph is hinted once per process: creating the TrueType interpreter instance of a face runs
/// its font program, far too slow to repeat for every text of a board (the DRC and the outputs draw the same texts
/// many times – desktop run 44737726931: ui-script drcdialog timed out on Windows, where the faces are installed).
type GlyphKey = ((usize, u32, u32), u16);
fn glyph_cache() -> &'static Mutex<HashMap<GlyphKey, Arc<CellGlyph>>> {
    static CACHE: OnceLock<Mutex<HashMap<GlyphKey, Arc<CellGlyph>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Glyph `g` of `face` at the reference cell: from [`glyph_cache`], else drawn (the interpreter instance `cell` is
/// created on the first miss of a text).
fn cell_glyph<'a>(
    face: &'a TextFace<'a>,
    cell: &mut Option<CellOutlines<'a>>,
    g: ttf_parser::GlyphId,
) -> Arc<CellGlyph> {
    let key = (face.id, g.0);
    if let Some(hit) = glyph_cache().lock().ok().and_then(|m| m.get(&key).cloned()) {
        return hit;
    }
    let drawn = Arc::new(cell.get_or_insert_with(|| CellOutlines::new(face)).glyph(g));
    if let Ok(mut m) = glyph_cache().lock() {
        m.insert(key, drawn.clone());
    }
    drawn
}

/// Glyph contours of `text` in board nm (not yet united; TrueType orientation kept).
pub fn text_contours(
    face: &TextFace,
    text: &str,
    anchor: Pt,
    height: Nm,
    rotation: f64,
    mirrored: bool,
) -> Vec<Vec<Pt>> {
    text_line_contours(face, text, anchor, height, rotation, mirrored)
        .into_iter()
        .flatten()
        .collect()
}

/// Glyph contours of `text` per text line (`\n`-separated), in board nm.
///
/// Model (N-072, RefEDA measured 2026-11-20): the outline of every glyph is taken at a fixed cell of
/// [`REF_CELL`] units with integer coordinates; one unit is [`unit_nm`] of the text height (a whole number of
/// coords); advances are whole units; the first glyph's left ink edge is the anchor, the baseline the anchor's y.
pub fn text_line_contours(
    face: &TextFace,
    text: &str,
    anchor: Pt,
    height: Nm,
    rotation: f64,
    mirrored: bool,
) -> Vec<Vec<Vec<Pt>>> {
    let mut lines = Vec::new();
    if height <= 0 {
        return lines;
    }
    let mut cell: Option<CellOutlines> = None;
    let ppem = face.ref_ppem() as f64;
    let s = unit_nm(height);
    let (c, sn) = crate::font::cos_sin(rotation);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: f64, ly: f64| -> Pt {
        let x = sx * lx;
        Pt::new(
            anchor.x + (x * c - ly * sn).round() as Nm,
            anchor.y + (x * sn + ly * c).round() as Nm,
        )
    };
    for (li, line) in text.split('\n').enumerate() {
        let mut out = Vec::new();
        let base_y = -(li as f64) * height as f64;
        let mut pen: Option<f64> = None;
        for ch in line.chars() {
            let Some(g) = face.tt.glyph_index(ch) else {
                *pen.get_or_insert(0.0) += (ppem * 0.5).round();
                continue;
            };
            let glyph = cell_glyph(face, &mut cell, g);
            // RefEDA probe R20261105T1708 (Arial + Consolas) and N-072: the INK of the first glyph starts at the
            // anchor – its left side bearing is dropped; the baseline stays at anchor y.
            let at = *pen.get_or_insert_with(|| {
                let min = glyph
                    .contours
                    .iter()
                    .flatten()
                    .map(|p| p.0)
                    .fold(f64::INFINITY, f64::min);
                if min.is_finite() {
                    -min
                } else {
                    0.0
                }
            });
            for cnt in &glyph.contours {
                let mut v: Vec<Pt> = cnt
                    .iter()
                    .map(|&(x, y)| place((at + x) * s, base_y + y * s))
                    .collect();
                v.dedup();
                while v.len() > 1 && v.first() == v.last() {
                    v.pop();
                }
                if v.len() >= 3 {
                    out.push(v);
                }
            }
            pen = Some(at + glyph.advance);
        }
        lines.push(out);
    }
    lines
}

/// Contours → pieces (first contour outer, rest holes), non-zero fill rule.
pub fn unite(cs: &[Vec<Pt>]) -> Vec<Vec<Vec<Pt>>> {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::float::simplify::SimplifyShape;
    if cs.is_empty() {
        return Vec::new();
    }
    let subj: Vec<Vec<[f64; 2]>> = cs
        .iter()
        .map(|c| c.iter().map(|p| [p.x as f64, p.y as f64]).collect())
        .collect();
    subj.simplify_shape(FillRule::NonZero)
        .into_iter()
        .map(|sh| {
            sh.into_iter()
                .map(|c| {
                    let mut v: Vec<Pt> = c
                        .into_iter()
                        .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
                        .collect();
                    v.dedup();
                    while v.len() > 1 && v.first() == v.last() {
                        v.pop();
                    }
                    v
                })
                .filter(|c| c.len() >= 3)
                .collect::<Vec<_>>()
        })
        .filter(|sh: &Vec<Vec<Pt>>| !sh.is_empty())
        .collect()
}

/// Which installed face to use: family name + style.
#[derive(Debug, Clone, Copy)]
pub struct FontSpec<'a> {
    pub family: &'a str,
    pub bold: bool,
    pub italic: bool,
}

/// TrueType text → region pieces (outer + holes) in board nm, or `None` when the family is not installed.
pub fn outline_pieces(
    font: FontSpec,
    text: &str,
    anchor: Pt,
    height: Nm,
    rotation: f64,
    mirrored: bool,
) -> Option<Vec<Vec<Vec<Pt>>>> {
    let (data, i) = find_face(font.family, font.bold, font.italic)?;
    let face = TextFace::parse(&data, i)?;
    Some(unite(&text_contours(
        &face, text, anchor, height, rotation, mirrored,
    )))
}

/// Like [`outline_pieces`], but united per text line: RefEDA's ODB++ export writes a multi-line TrueType text as one
/// surface per line (a reference board bottom overlay: a 4-line text = 4 surfaces).
pub fn outline_line_pieces(
    font: FontSpec,
    text: &str,
    anchor: Pt,
    height: Nm,
    rotation: f64,
    mirrored: bool,
) -> Option<Vec<Vec<Vec<Vec<Pt>>>>> {
    let (data, i) = find_face(font.family, font.bold, font.italic)?;
    let face = TextFace::parse(&data, i)?;
    Some(
        text_line_contours(&face, text, anchor, height, rotation, mirrored)
            .iter()
            .map(|cs| unite(cs))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(path: &str, bold: bool, variant: u8, dir: usize) -> FaceRef {
        FaceRef {
            path: PathBuf::from(path),
            index: 0,
            bold,
            italic: false,
            variant,
            dir,
        }
    }

    /// A family name is served by the face that carries it as its own family name, from the first font folder –
    /// not by whichever file name sorts first (desktop run on f94f495: the exact-number test of an "Arial" text
    /// failed on a machine where another face answered to the name).
    #[test]
    fn a_family_is_served_by_its_own_face_from_the_first_folder() {
        let narrow = face("C:/WINDOWS/Fonts/ARIALN.TTF", false, 1, 0);
        let regular = face("C:/WINDOWS/Fonts/arial.ttf", false, 0, 0);
        let bold = face("C:/WINDOWS/Fonts/arialbd.ttf", true, 0, 0);
        let black = face("C:/WINDOWS/Fonts/ariblk.ttf", true, 1, 0);
        let user = face(
            "C:/Users/x/AppData/Local/Microsoft/Windows/Fonts/arial.ttf",
            false,
            0,
            1,
        );
        let all = [
            narrow.clone(),
            user.clone(),
            black.clone(),
            bold.clone(),
            regular.clone(),
        ];
        let pick = |f: &[FaceRef], b: bool| choose(f, b, false).map(|x| x.path.clone());
        // both file names that sort before "arial.ttf" lose: the width variant and the copy of one user
        assert!(narrow.path < regular.path && user.path < regular.path);
        assert_eq!(pick(&all, false), Some(regular.path.clone()));
        assert_eq!(pick(&all, true), Some(bold.path.clone()));
        // the style still comes first: without a bold face of its own the family's bold variant serves bold
        assert_eq!(
            pick(&[narrow.clone(), regular.clone(), black.clone()], true),
            Some(black.path.clone())
        );
        // a variant serves the name when nothing else carries it; a user's font when the system has none
        assert_eq!(
            pick(std::slice::from_ref(&narrow), false),
            Some(narrow.path.clone())
        );
        assert_eq!(
            pick(&[narrow.clone(), user.clone()], false),
            Some(user.path.clone())
        );
        assert_eq!(pick(&[], false), None);
    }

    /// Any installed sans face (CI images have DejaVu; Liberation on many Linux boxes) – skipped when none.
    fn some_face() -> Option<(Arc<Vec<u8>>, u32)> {
        ["DejaVu Sans", "Liberation Sans", "Arial"]
            .iter()
            .find_map(|f| find_face(f, false, false))
    }

    #[test]
    fn o_is_one_piece_with_a_hole_and_h_sits_on_the_baseline() {
        let Some((data, i)) = some_face() else {
            eprintln!("no sans font installed – skipped");
            return;
        };
        let face = TextFace::parse(&data, i).unwrap();
        let h: Nm = 3_000_000;
        let o = unite(&text_contours(&face, "O", Pt::new(0, 0), h, 0.0, false));
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].len(), 2, "outer + counter");
        let hh = unite(&text_contours(
            &face,
            "H",
            Pt::new(1000, 2000),
            h,
            0.0,
            false,
        ));
        assert_eq!(hh.len(), 1);
        let ys: Vec<Nm> = hh[0][0].iter().map(|p| p.y).collect();
        assert_eq!(*ys.iter().min().unwrap(), 2000, "baseline at the anchor");
        let cap = (ys.iter().max().unwrap() - 2000) as f64 / h as f64;
        assert!(cap > 0.45 && cap < 0.8, "cap height / cell height = {cap}");
        // "1 2" → digits are separate pieces, the space only advances
        let d = unite(&text_contours(&face, "1 2", Pt::new(0, 0), h, 0.0, false));
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn mirrored_runs_left_and_rotation_turns_about_the_anchor() {
        let Some((data, i)) = some_face() else {
            eprintln!("no sans font installed – skipped");
            return;
        };
        let face = TextFace::parse(&data, i).unwrap();
        let a = Pt::new(5_000_000, 5_000_000);
        let m = text_contours(&face, "L", a, 2_000_000, 0.0, true);
        assert!(m.iter().flatten().all(|p| p.x <= a.x));
        let r = text_contours(&face, "L", a, 2_000_000, 90.0, false);
        assert!(r.iter().flatten().all(|p| p.x <= a.x && p.y >= a.y));
    }

    #[test]
    fn unknown_family_is_none() {
        assert!(outline_pieces(
            FontSpec {
                family: "No Such Font 123",
                bold: false,
                italic: false,
            },
            "A",
            Pt::new(0, 0),
            1,
            0.0,
            false
        )
        .is_none());
    }
}
