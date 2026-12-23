//! Sheet text in the document's own font (QUEUE Q-055).
//!
//! A sheet font table names a family (`FontName<n>`, e.g. "Times New Roman"). The face drawn for it is, in order:
//! 1. the installed face of that family (system font folders, `tr_out::ttfont` – bold picks the bold face);
//! 2. a bundled metric-compatible substitute: Tinos (Times New Roman / Times / serif names), Arimo (Arial / Helvetica /
//!    every other name) or Cousine (Courier New / Courier / monospaced names) – SIL OFL 1.1,
//!    `assets/fonts/OFL-croscore.txt`. Same advance widths as the family they stand for, so line lengths match.
//!
//! The painter draws a text with egui family `sheet:<name>:<r|b>` once that family is bound to the context; until
//! then it draws with the UI font and [`request`]s the face, and [`install_pending`] (called every frame by the UI
//! theme) binds every requested face from the next frame on. Italic stays egui's slant (the Smart PDF shears the
//! same upright face), underline a stroke. The Smart PDF embeds exactly the face the view laid out with
//! ([`pdf_font`]), so text widths on the page equal the widths on the canvas. `TR_SHEET_FONTS=bundled` skips the
//! system lookup (deterministic tests).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

type BundledCache = HashMap<(u8, bool), Arc<Vec<u8>>>;
type FaceCache = HashMap<(String, bool), Arc<SheetFace>>;

/// Prefix of the egui families of sheet fonts.
pub const FAMILY_PREFIX: &str = "sheet:";

/// Where a drawn face comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The installed face of the requested family.
    System,
    /// A bundled metric-compatible substitute.
    Bundled,
}

/// The face drawn for a requested (family, bold).
#[derive(Debug)]
pub struct SheetFace {
    /// Requested family as written in the font table.
    pub requested: String,
    pub bold: bool,
    /// Family name of the face actually used ("Times New Roman", "Tinos" …).
    pub family: String,
    pub source: Source,
    pub data: Arc<Vec<u8>>,
    pub index: u32,
    /// The same face for the Smart PDF (`None` = not embeddable: collection / CFF / restricted licence – the PDF
    /// then embeds the bundled substitute, metric-compatible for the families above).
    pub pdf: Option<tr_out::pdf::PdfFont>,
    /// Advance widths / vertical metrics for the sheet-unit text layout (QUEUE Q-229), read on first use.
    metrics: OnceLock<Option<Arc<crate::textlayout::FaceMetrics>>>,
}

impl SheetFace {
    /// Metrics of the face drawn (QUEUE Q-229 layout); `None` only when the font file cannot be parsed.
    pub fn metrics(&self) -> Option<Arc<crate::textlayout::FaceMetrics>> {
        self.metrics
            .get_or_init(|| {
                crate::textlayout::FaceMetrics::from_ttf(&self.data, self.index).map(Arc::new)
            })
            .clone()
    }
}

/// Generic class of a family name → which bundled face stands for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generic {
    Serif,
    Sans,
    Mono,
}

/// The bundled substitute class of a family name.
pub fn generic(name: &str) -> Generic {
    let l = name.trim().to_lowercase();
    let has = |k: &[&str]| k.iter().any(|w| l.contains(w));
    if has(&[
        "courier",
        "mono",
        "consol",
        "lucida console",
        "fixedsys",
        "terminal",
        "cousine",
    ]) {
        Generic::Mono
    } else if has(&[
        "times",
        "tinos",
        "roman",
        "serif",
        "georgia",
        "garamond",
        "cambria",
        "book antiqua",
        "palatino",
        "century",
        "bodoni",
        "baskerville",
    ]) && !l.contains("sans")
    {
        Generic::Serif
    } else {
        Generic::Sans
    }
}

/// Family name of the bundled face for a class.
pub fn bundled_family(g: Generic) -> &'static str {
    match g {
        Generic::Serif => "Tinos",
        Generic::Sans => "Arimo",
        Generic::Mono => "Cousine",
    }
}

fn bundled_bytes(g: Generic, bold: bool) -> &'static [u8] {
    match (g, bold) {
        (Generic::Serif, false) => include_bytes!("../../../assets/fonts/Tinos-Regular.ttf"),
        (Generic::Serif, true) => include_bytes!("../../../assets/fonts/Tinos-Bold.ttf"),
        (Generic::Sans, false) => include_bytes!("../../../assets/fonts/Arimo-Regular.ttf"),
        (Generic::Sans, true) => include_bytes!("../../../assets/fonts/Arimo-Bold.ttf"),
        (Generic::Mono, false) => include_bytes!("../../../assets/fonts/Cousine-Regular.ttf"),
        (Generic::Mono, true) => include_bytes!("../../../assets/fonts/Cousine-Bold.ttf"),
    }
}

fn bundled_data(g: Generic, bold: bool) -> Arc<Vec<u8>> {
    static DATA: OnceLock<Mutex<BundledCache>> = OnceLock::new();
    let m = DATA.get_or_init(Default::default);
    let mut m = m.lock().unwrap_or_else(|e| e.into_inner());
    m.entry((g as u8, bold))
        .or_insert_with(|| Arc::new(bundled_bytes(g, bold).to_vec()))
        .clone()
}

fn system_allowed() -> bool {
    !std::env::var("TR_SHEET_FONTS").is_ok_and(|v| v.eq_ignore_ascii_case("bundled"))
}

/// Normalised cache key of a requested family.
fn key(name: &str) -> String {
    let k = name.trim().to_lowercase();
    if k.is_empty() {
        "arial".into()
    } else {
        k
    }
}

/// Family name of an installed face in the font file's own spelling: the name-table family that equals the
/// requested name without regard to case (the lookup found the face by it), else the file's first family name,
/// else the requested name. The request itself cannot be used: the face cache is shared by every spelling of a
/// family, and the first caller is the binder, which asks with the lower-case cache key ("arial").
fn own_family(data: &[u8], index: u32, requested: &str) -> String {
    let want = requested.trim().to_lowercase();
    let mut first: Option<String> = None;
    if let Ok(face) = ttf_parser::Face::parse(data, index) {
        for n in face.names() {
            if n.name_id != ttf_parser::name_id::FAMILY
                && n.name_id != ttf_parser::name_id::TYPOGRAPHIC_FAMILY
            {
                continue;
            }
            let Some(s) = n.to_string() else {
                continue;
            };
            let s = s.trim().to_string();
            if s.is_empty() {
                continue;
            }
            if s.to_lowercase() == want {
                return s;
            }
            first.get_or_insert(s);
        }
    }
    first.unwrap_or_else(|| requested.trim().to_string())
}

/// The face drawn for `name` (bold or regular): installed family, else the bundled substitute. Cached per process.
pub fn face(name: &str, bold: bool) -> Arc<SheetFace> {
    static CACHE: OnceLock<Mutex<FaceCache>> = OnceLock::new();
    let k = (key(name), bold);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(f) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&k) {
        return f.clone();
    }
    let g = generic(name);
    let bundled_pdf = || tr_out::pdf::PdfFont::from_ttf(bundled_data(g, bold), 0);
    let system = if system_allowed() && !name.trim().is_empty() {
        tr_out::ttfont::find_face(name, bold, false)
    } else {
        None
    };
    let f = match system {
        Some((data, index)) => {
            let pdf = tr_out::pdf::PdfFont::from_ttf(data.clone(), index).or_else(bundled_pdf);
            SheetFace {
                requested: name.trim().to_string(),
                bold,
                family: own_family(&data, index, name),
                source: Source::System,
                data,
                index,
                pdf,
                metrics: OnceLock::new(),
            }
        }
        None => SheetFace {
            requested: name.trim().to_string(),
            bold,
            family: bundled_family(g).to_string(),
            source: Source::Bundled,
            data: bundled_data(g, bold),
            index: 0,
            pdf: bundled_pdf(),
            metrics: OnceLock::new(),
        },
    };
    let f = Arc::new(f);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(k, f.clone());
    f
}

/// The egui family a sheet font is drawn with once bound.
pub fn family(name: &str, bold: bool) -> egui::FontFamily {
    egui::FontFamily::Name(
        format!(
            "{FAMILY_PREFIX}{}:{}",
            key(name),
            if bold { 'b' } else { 'r' }
        )
        .into(),
    )
}

/// (family key, bold) of a sheet family, `None` for other families.
pub fn parse_family(f: &egui::FontFamily) -> Option<(String, bool)> {
    let egui::FontFamily::Name(n) = f else {
        return None;
    };
    let rest = n.strip_prefix(FAMILY_PREFIX)?;
    let (name, b) = rest.rsplit_once(':')?;
    Some((name.to_string(), b == "b"))
}

/// The PDF font embedded for a sheet family (the face the view laid out with), `None` for other families.
pub fn pdf_font(f: &egui::FontFamily) -> Option<(Arc<SheetFace>, tr_out::pdf::PdfFont)> {
    let (name, bold) = parse_family(f)?;
    let face = face(&name, bold);
    let pdf = face.pdf.clone()?;
    Some((face, pdf))
}

fn pending() -> &'static Mutex<BTreeSet<(String, bool)>> {
    static P: OnceLock<Mutex<BTreeSet<(String, bool)>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Ask for `name` (bold / regular) to be bound by the next [`install_pending`].
pub fn request(name: &str, bold: bool) {
    pending()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((key(name), bold));
}

/// Families of `ctx` that are bound sheet fonts.
pub fn bound(ctx: &egui::Context) -> BTreeSet<egui::FontFamily> {
    ctx.fonts(|f| {
        f.definitions()
            .families
            .keys()
            .filter(|k| parse_family(k).is_some())
            .cloned()
            .collect()
    })
}

/// Bind every requested sheet face that `ctx` does not have yet (active from the next frame on); returns how many.
/// Cheap when nothing is missing (one lookup per requested face).
/// Each sheet family falls back to the context's proportional fonts for glyphs the face lacks.
pub fn install_pending(ctx: &egui::Context) -> usize {
    // every face ever requested stays wanted: a context that lost or never had it (a second context, fonts set
    // again) binds it here too
    let want: Vec<(String, bool)> = {
        let p = pending().lock().unwrap_or_else(|e| e.into_inner());
        if p.is_empty() {
            return 0;
        }
        p.iter().cloned().collect()
    };
    let missing = ctx.fonts(|f| {
        let fams = &f.definitions().families;
        want.iter().any(|(n, b)| !fams.contains_key(&family(n, *b)))
    });
    if !missing {
        return 0;
    }
    let mut defs = ctx.fonts(|f| f.definitions().clone());
    let fallback = defs
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut added = 0;
    for (name, bold) in want {
        let fam = family(&name, bold);
        if defs.families.contains_key(&fam) {
            continue;
        }
        let f = face(&name, bold);
        let data_key = format!(
            "{FAMILY_PREFIX}{}:{}:{}",
            f.family.to_lowercase(),
            bold as u8,
            f.index
        );
        if !defs.font_data.contains_key(&data_key) {
            let mut fd = egui::FontData::from_owned(f.data.to_vec());
            fd.index = f.index;
            defs.font_data.insert(data_key.clone(), Arc::new(fd));
        }
        let mut list = vec![data_key];
        list.extend(fallback.iter().cloned());
        defs.families.insert(fam, list);
        added += 1;
    }
    if added > 0 {
        ctx.set_fonts(defs);
        ctx.request_repaint();
    }
    added
}

/// Ask for every font of a sheet's font table (regular or bold as the entry says).
pub fn request_sheet(sheet: &tr_model::sch::Sheet) {
    for f in &sheet.fonts {
        request(&f.name, f.bold);
    }
}

/// Every font of a sheet's table is bound to `ctx`.
pub fn sheet_ready(ctx: &egui::Context, sheet: &tr_model::sch::Sheet) -> bool {
    let b = bound(ctx);
    sheet
        .fonts
        .iter()
        .all(|f| b.contains(&family(&f.name, f.bold)))
}

/// Faces resolved so far: (requested family, bold, family drawn, source) – for the UI and tests.
pub fn describe(name: &str, bold: bool) -> String {
    let f = face(name, bold);
    format!(
        "{} → {} ({})",
        name.trim(),
        f.family,
        match f.source {
            Source::System => "installed",
            Source::Bundled => "bundled",
        }
    )
}
