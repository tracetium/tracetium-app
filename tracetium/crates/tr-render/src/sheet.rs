//! Schematic sheet painter.

use crate::view::View;
use egui::{epaint::TextShape, Align2, Color32, FontId, Painter, Pos2, Shape, Stroke};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect as WRect};

/// What a paint call drew (for tests and the smoke report).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PaintStats {
    pub objects: usize,
    pub shapes: usize,
    pub texts: usize,
    pub culled: usize,
    /// Sheet entries drawn (owner click-test #3: entries must stay visible when zooming in).
    pub sheet_entries: usize,
    /// Pointed ends of the drawn sheet entries (0, 1 or 2 each), entries per arrow kind (Block & Triangle,
    /// Triangle, Arrow, Arrow Tail) and harness-type entries – the measured look of QUEUE Q-228 phase 3.
    pub sheet_entry_tips: usize,
    pub sheet_entry_kinds: [usize; 4],
    pub harness_entries: usize,
    /// Harness objects drawn (QUEUE Q-230, [`crate::harness`]): connectors, their entries, connector-type labels,
    /// signal harnesses, harness-type ports.
    pub harness_connectors: usize,
    pub harness_connector_entries: usize,
    pub harness_types: usize,
    pub signal_harnesses: usize,
    pub harness_ports: usize,
    /// No ERC markers drawn per Symbol (Thin Cross, Thick Cross, Small Cross, Checkbox, Triangle) – the measured
    /// glyphs of QUEUE Q-228 ([`crate::noerc`]).
    pub no_erc_symbols: [usize; 5],
    /// Directives drawn per look (Large, Tiny, differential pair) – the measured glyphs of QUEUE Q-228
    /// ([`crate::directive`]).
    pub directive_styles: [usize; 3],
    /// Pins drawn with a direction symbol per electrical type (Input, I/O, Output) – the measured triangles of QUEUE
    /// Q-228 ([`crate::pinsym`]).
    pub pin_direction_symbols: [usize; 3],
    /// Ports drawn in the measured look (QUEUE Q-228; single-point ports of imports are not counted) and the arrow
    /// tips on them (0, 1 or 2 per port).
    pub ports: usize,
    pub port_tips: usize,
    /// 3D bodies of a board on shown layers (also outside the window), and those drawn with their hatch (QUEUE Q-437,
    /// [`crate::board_body`]).
    pub bodies: usize,
    pub hatched_bodies: usize,
    /// Embedded images drawn from a registered texture (tester issue #4).
    pub images: usize,
    /// Text-frame lines cut by the frame rectangle (ClipToRect, tester issue #3): lines partly outside are cut
    /// geometrically, lines wholly outside are invisible – none is left out of the layout (QUEUE Q-229).
    pub clipped_rows: usize,
    /// Text-frame lines drawn (whole or cut by the frame; QUEUE Q-229) – the same number at every zoom.
    pub frame_lines: usize,
    /// The part of [`Self::frame_lines`] drawn in ClipToRect frames (QUEUE Q-229, ui-script `tfzoom`).
    pub clip_frame_lines: usize,
    /// Single-line texts anchored on their baseline box (justification 0, QUEUE Q-229 ph4).
    pub baseline_texts: usize,
    /// Clip groups (`q … re W n … Q`) the PDF writer wrote around cut text-frame lines (QUEUE Q-229 ph4; set by
    /// [`crate::sheet_pdf`], 0 on the screen).
    pub pdf_clip_groups: usize,
    /// Object mentions drawn as the mentioned object's name (wire net name / designator) – tester issue #3.
    pub mentions: usize,
    /// Sheet texts drawn with the value of their special string / expression, and expressions drawn as written behind
    /// the unresolved marker (QUEUE Q-231).
    pub special_resolved: usize,
    pub special_unresolved: usize,
    /// Reference-zone labels drawn on the sheet border (numbers + letters, both sides).
    pub zone_labels: usize,
    /// Objects of the part floating on the cursor during Place › Part (QUEUE Q-015) – set by the UI overlay.
    pub floating: usize,
    /// Electrical hot spot crosses drawn (the cursor snapped onto a hot spot with the electrical grid on, QUEUE
    /// Q-016) – set by the UI overlay.
    pub hotspots: usize,
    /// Texts drawn with a bold / italic / underlined sheet font (font table `Bold<n>` / `Italic<n>` / `Underline<n>`,
    /// QUEUE Q-020).
    pub bold: usize,
    pub italic: usize,
    pub underline: usize,
    /// Lines / polylines drawn dashed, dotted or dash-dot, and the dashes and dots drawn for them (QUEUE Q-228).
    pub styled_lines: usize,
    pub style_marks: usize,
    /// Power ports drawn per stored Style ordinal 0…10 (QUEUE Q-056; an unknown ordinal counts as Bar).
    pub power_styles: [usize; 11],
    /// Off Sheet Connectors drawn (QUEUE Q-400).
    pub off_sheet_connectors: usize,
    /// Texts drawn with the document's own font face (QUEUE Q-055, `sheet_fonts`) and texts still drawn with the UI
    /// font because their face is bound only from the next frame on.
    pub doc_font: usize,
    pub doc_font_pending: usize,
    /// Board layers drawn in the one grey of a masked Find Similar / Filter result (QUEUE Q-124) – set by the UI.
    pub mono: usize,
    /// Board meshes / strings left out because View Configuration hides their object kind (QUEUE Q-146).
    pub hidden_kinds: usize,
    /// Board meshes drawn see-through (Object Visibility › Transparency above 0 %, Q-146).
    pub see_through: usize,
    /// Board meshes drawn in a layer colour set in View Configuration (Q-146).
    pub recoloured: usize,
    /// Objects of a kind the painter has no look for, drawn as the visible placeholder `unsupported: record <n>`
    /// (QUEUE Q-227: never dropped silently, never an invented shape).
    pub unsupported: usize,
    /// Designators drawn with a part suffix, per [`tr_model::sch::PartSuffixStyle`] (Alpha `U1A`, dot `U1.1`, colon
    /// `U1:1`; QUEUE Q-032).
    pub part_suffixes: [usize; 3],
    /// Standard title blocks drawn as measured (A4, QUEUE Q-240).
    pub title_block: usize,
    /// Standard title blocks on a sheet form without a measured look, drawn as the placeholder
    /// `unsupported: standard title block` (Q-240, D-112).
    pub title_block_placeholder: usize,
    /// Special strings whose value came (at least partly) from a project parameter (QUEUE Q-240).
    pub special_from_project: usize,
    /// Parameters drawn as `<Name>: <Value>` (Show Parameter Name, QUEUE Q-340).
    pub param_names: usize,
    /// Bars drawn over negated characters of net labels, one per run (QUEUE Q-338).
    pub negation_bars: usize,
}

/// Ink of the placeholder of an unsupported object: a colour no sheet object uses by default, readable on the light
/// and on the brand paper.
pub const UNSUPPORTED_INK: Color32 = Color32::from_rgb(214, 0, 147);

/// Font family the sheet painter uses for bold sheet fonts (registered by the UI theme: IBM Plex Sans SemiBold).
/// Without it (bare painters in tests) bold texts fall back to the regular face.
pub const BOLD_FAMILY: &str = "plex-semibold";

/// The font family + egui text format of a sheet font at `px` screen pixels: the document's own face when
/// `doc_family` is given (QUEUE Q-055, already the bold face for a bold font), else bold → [`BOLD_FAMILY`] when the
/// painter knows it; italic → egui's slanted glyphs, underline → a stroke under each row (QUEUE Q-020).
pub fn text_format(
    font: Option<&tr_model::sch::SchFont>,
    px: f32,
    col: Color32,
    bold_family: bool,
    doc_family: Option<egui::FontFamily>,
) -> egui::TextFormat {
    let (bold, italic, underline) = font
        .map(|f| (f.bold, f.italic, f.underline))
        .unwrap_or((false, false, false));
    let family = if let Some(f) = doc_family {
        f
    } else if bold && bold_family {
        egui::FontFamily::Name(BOLD_FAMILY.into())
    } else {
        egui::FontFamily::Proportional
    };
    egui::TextFormat {
        font_id: FontId::new(px, family),
        color: col,
        italics: italic,
        underline: if underline {
            Stroke::new((px * 0.07).max(1.0), col)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    }
}

/// Colour of an object's line (`fill` = false) or area (`fill` = true): the file's colour, or – with the brand
/// canvas palette (BRAND.md §2, default) – the colour of its role (wire, net label, power port, pin, text, part body).
pub fn ink(o: &SchObject, fill: bool) -> Color32 {
    use crate::palette::*;
    if !brand() {
        return color(if fill { o.area_color } else { o.color });
    }
    if fill {
        return SCH_FILL;
    }
    match o.kind {
        SchKind::Wire | SchKind::Bus | SchKind::BusEntry | SchKind::Junction => SCH_WIRE,
        SchKind::NetLabel => SCH_NET,
        SchKind::PowerPort => SCH_PWR,
        SchKind::Pin => SCH_PIN,
        SchKind::Label
        | SchKind::Designator
        | SchKind::Parameter
        | SchKind::TextFrame
        | SchKind::SheetName
        | SchKind::SheetFileName => SCH_TXT,
        _ => SCH_BODY,
    }
}

/// Colour of an object's own text (port name, sheet entry name, text frame): the record's `TextColor`, or the brand
/// palette's text colour when document colours are off (BRAND.md §2 – canvases use the brand roles).
pub fn text_ink(o: &SchObject) -> Color32 {
    if crate::palette::brand() {
        crate::palette::SCH_TXT
    } else {
        color(o.props.get_i64("TextColor").unwrap_or(0) as u32)
    }
}

static IMAGES: std::sync::Mutex<Vec<(String, egui::TextureId)>> = std::sync::Mutex::new(Vec::new());

/// UniqueID of an object → the text its mentions show.
type Names = std::collections::HashMap<String, String>;

/// Display text of mentioned objects by their UniqueID (see [`mention_text`]); set by the UI per open project.
static MENTIONS: std::sync::Mutex<Option<Names>> = std::sync::Mutex::new(None);

/// Set the names object mentions show (UniqueID → wire net name / component designator) – the UI computes them from
/// the compiled project; an empty map clears them.
pub fn set_mentions(map: std::collections::HashMap<String, String>) {
    *MENTIONS.lock().unwrap_or_else(|e| e.into_inner()) = Some(map);
}

thread_local! {
    /// Set while [`inventory_headless`] paints on this thread: mentions resolve to nothing, as in a process where no
    /// project is open. The headless report then never depends on the names another open document set in
    /// [`MENTIONS`] (QUEUE Q-241: parallel tests in one process shared the map and the counts differed run to run).
    static HEADLESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The names of [`with_mentions`] on this thread; `None` = the ones of the window ([`MENTIONS`]).
    static OWN_MENTIONS: std::cell::RefCell<Option<std::rc::Rc<Names>>> =
        const { std::cell::RefCell::new(None) };
    /// Set by [`with_image_pixels`]: sheet images are the registered pixels, not the window's textures.
    static OWN_PIXELS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The images of [`with_images`] on this thread; `None` = the registered ones ([`IMAGE_PIXELS`]).
    static OWN_IMAGES: std::cell::RefCell<Option<std::rc::Rc<[NamedPixels]>>> =
        const { std::cell::RefCell::new(None) };
    /// The sheet of [`with_sheet_images`] on this thread.
    static OF_SHEET: std::cell::RefCell<Option<std::sync::Arc<SheetImages>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with `names` for the object mentions painted on this thread. The names the window uses ([`set_mentions`])
/// stay as they are.
pub fn with_mentions<R>(
    names: std::collections::HashMap<String, String>,
    f: impl FnOnce() -> R,
) -> R {
    let old = OWN_MENTIONS.with(|m| m.replace(Some(names.into())));
    let _back = crate::palette::AtEnd(|| {
        OWN_MENTIONS.with(|m| m.replace(old.clone()));
    });
    f()
}

/// Run `f` for a picture painted outside the window: embedded images get the stand-in ids of their registered pixels
/// ([`output_image`]) as in an output, because a texture of the window is unknown to another egui context. The colours
/// stay the ones of the window.
pub fn with_image_pixels<R>(f: impl FnOnce() -> R) -> R {
    let old = OWN_PIXELS.with(|p| p.replace(true));
    let _back = crate::palette::AtEnd(|| OWN_PIXELS.with(|p| p.set(old)));
    f()
}

/// Run `f` with exactly `images` as the pixels of the embedded images painted on this thread. Two sheets can embed
/// different images under one name: a picture of one sheet then never shows the image of the other. The registered
/// images ([`register_image_pixels`]) stay as they are.
pub fn with_images<R>(images: Vec<DecodedImage>, f: impl FnOnce() -> R) -> R {
    let mut own = Vec::new();
    for im in images {
        put_pixels(&mut own, im);
    }
    let old = OWN_IMAGES.with(|m| m.replace(Some(own.into())));
    let _back = crate::palette::AtEnd(|| {
        OWN_IMAGES.with(|m| m.replace(old.clone()));
    });
    f()
}

/// The embedded images of one sheet of the open project ([`register_sheet_images`]).
#[derive(Debug, Default)]
pub struct SheetImages {
    textures: Vec<(String, egui::TextureId)>,
    pixels: Vec<NamedPixels>,
    /// Lower-case names of embedded images nobody can decode: drawn as a frame, never as another sheet's image.
    unreadable: Vec<String>,
}

/// The painted sheet embeds an image under this lower-case name, but it cannot be decoded.
fn unreadable(key: &str) -> bool {
    let of = |s: &SheetImages| s.unreadable.iter().any(|k| k == key);
    OF_SHEET.with(|m| m.borrow().as_deref().is_some_and(of))
}

/// Run `f`, which paints a sheet of the open project, with the sheet's own `images` first: in the window their
/// textures, in outputs and pictures outside the window their pixels. A name the sheet does not embed (an image pasted
/// from another sheet) is still looked up among the registered images of the project.
pub fn with_sheet_images<R>(
    images: Option<std::sync::Arc<SheetImages>>,
    f: impl FnOnce() -> R,
) -> R {
    let old = OF_SHEET.with(|m| m.replace(images));
    let _back = crate::palette::AtEnd(|| {
        OF_SHEET.with(|m| m.replace(old.clone()));
    });
    f()
}

/// Register the decoded images of one sheet with their window textures and return them for [`with_sheet_images`].
/// `unreadable`: the names of its images that cannot be decoded.
pub fn register_sheet_images(
    images: Vec<(DecodedImage, egui::TextureId)>,
    unreadable: &[String],
) -> SheetImages {
    let mut own = SheetImages {
        unreadable: unreadable.iter().map(|n| n.to_ascii_lowercase()).collect(),
        ..Default::default()
    };
    for (image, texture) in images {
        put_texture(&mut own.textures, &image.0, texture);
        put_pixels(&mut own.pixels, image);
    }
    let mut g = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    for (name, texture) in &own.textures {
        put_texture(&mut g, name, *texture);
    }
    let mut g = IMAGE_PIXELS.lock().unwrap_or_else(|e| e.into_inner());
    for (key, px) in &own.pixels {
        g.retain(|(k, _)| k != key);
        g.push((key.clone(), px.clone()));
    }
    own
}

/// Tester issue #3: a text frame / text can hold OBJECT MENTIONS `@{"Id":"<sheet id>\<object id>","ObjectType":n}`
/// (n 1 = a wire, 2 = a component – corpus census: 5 mentions on 3 sheets). RefEDA's print shows the wire's NET NAME
/// and the component's DESIGNATOR in place of the token (checked on a corpus project's schematic PDF, local only), so the
/// raw JSON never shows. Unresolved mentions (map not set, object not found) show nothing (UNVERIFIED what RefEDA
/// shows then). The stored text is never changed.
pub fn mention_text(text: &str) -> std::borrow::Cow<'_, str> {
    mention_text_counted(text).0
}

/// [`mention_text`] plus the number of mentions that resolved to a name (paint statistics, installed proof of #3).
pub fn mention_text_counted(text: &str) -> (std::borrow::Cow<'_, str>, usize) {
    if !text.contains("@{\"Id\"") {
        return (std::borrow::Cow::Borrowed(text), 0);
    }
    let mut resolved = 0;
    let headless = HEADLESS.with(|h| h.get());
    let own = OWN_MENTIONS.with(|m| m.borrow().clone());
    let g = MENTIONS.lock().unwrap_or_else(|e| e.into_inner());
    let names = own.as_deref().or(g.as_ref()).filter(|_| !headless);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("@{\"Id\":\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(end) = after.find('}') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let token = &after[..=end];
        let id = token["@{\"Id\":\"".len()..].split('"').next().unwrap_or("");
        let obj = id.rsplit('\\').next().unwrap_or(id);
        if let Some(name) = names.and_then(|m| m.get(obj)) {
            out.push_str(name);
            resolved += 1;
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    (std::borrow::Cow::Owned(out), resolved)
}

/// Register the texture of an embedded image under the Image record's `FileName` (case-insensitive; the UI decodes
/// the SchDoc's `Storage` stream and keeps the texture alive).
pub fn register_image(file_name: &str, tex: egui::TextureId) {
    let mut g = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    put_texture(&mut g, file_name, tex);
}

/// Adds a texture to `list`; it replaces one of the same name.
fn put_texture(list: &mut Vec<(String, egui::TextureId)>, file_name: &str, tex: egui::TextureId) {
    let key = file_name.to_ascii_lowercase();
    list.retain(|(k, _)| *k != key);
    list.push((key, tex));
}

/// The registered texture of an embedded image, if any. While an output (Smart PDF) or a picture outside the window
/// ([`with_image_pixels`]) is drawn it is the stand-in id of the image's registered pixels
/// ([`register_image_pixels`], [`output_image`]) – the PDF writer embeds them.
pub fn image_texture(file_name: &str) -> Option<egui::TextureId> {
    if file_name.is_empty() {
        return None;
    }
    let key = file_name.to_ascii_lowercase();
    if crate::palette::in_output() || OWN_PIXELS.with(|p| p.get()) {
        return pixels(|(k, _)| *k == key, unreadable(&key))
            .map(|px| egui::TextureId::User(OUTPUT_IMAGE_BASE + px.id));
    }
    let find = |list: &[(String, egui::TextureId)]| {
        let mut named = list.iter().filter(|(k, _)| *k == key);
        named.next().map(|(_, t)| *t)
    };
    let own = OF_SHEET.with(|m| m.borrow().as_ref().and_then(|s| find(&s.textures)));
    if own.is_none() && unreadable(&key) {
        return None;
    }
    own.or_else(|| find(&IMAGES.lock().unwrap_or_else(|e| e.into_inner())))
}

/// Decoded pixels of an embedded image for outputs (QUEUE Q-228, RefEDA measurement "Kind 9": the Smart PDF holds
/// every sheet image at its source resolution with its alpha as a soft mask).
#[derive(Debug)]
pub struct ImagePixels {
    /// Unique per registration (the output texture stand-in is `OUTPUT_IMAGE_BASE + id`).
    pub id: u64,
    pub w: u32,
    pub h: u32,
    /// Straight (not premultiplied) RGBA, `w * h * 4` bytes, rows from the top.
    pub rgba: Vec<u8>,
}

/// First user texture id of the output stand-ins (far above any id the UI hands out).
const OUTPUT_IMAGE_BASE: u64 = 0x7472_0000_0000;

/// An image under its lower-case file name.
type NamedPixels = (String, std::sync::Arc<ImagePixels>);

/// A decoded image of a sheet file: file name, width, height, straight RGBA rows from the top.
pub type DecodedImage = (String, u32, u32, Vec<u8>);

static IMAGE_PIXELS: std::sync::Mutex<Vec<NamedPixels>> = std::sync::Mutex::new(Vec::new());
static IMAGE_PIXEL_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Register the decoded pixels of an embedded image under the Image record's `FileName` (case-insensitive) so
/// outputs can embed it; `rgba` must hold `w * h * 4` bytes (otherwise nothing is registered).
pub fn register_image_pixels(file_name: &str, w: u32, h: u32, rgba: Vec<u8>) {
    let mut g = IMAGE_PIXELS.lock().unwrap_or_else(|e| e.into_inner());
    put_pixels(&mut g, (file_name.to_string(), w, h, rgba));
}

/// Adds an image to `list`; it replaces one of the same name.
fn put_pixels(list: &mut Vec<NamedPixels>, (file_name, w, h, rgba): DecodedImage) {
    if w == 0 || h == 0 || rgba.len() != w as usize * h as usize * 4 {
        return;
    }
    let key = file_name.to_ascii_lowercase();
    let id = IMAGE_PIXEL_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    list.retain(|(k, _)| *k != key);
    list.push((key, std::sync::Arc::new(ImagePixels { id, w, h, rgba })));
}

/// The first image for which `is` holds, among the ones this thread paints with.
/// `own_only`: not among those of other sheets.
fn pixels(
    is: impl Fn(&NamedPixels) -> bool,
    own_only: bool,
) -> Option<std::sync::Arc<ImagePixels>> {
    let find = |list: &[NamedPixels]| list.iter().find(|e| is(e)).map(|(_, px)| px.clone());
    match OWN_IMAGES.with(|m| m.borrow().clone()) {
        Some(own) => find(&own),
        None => OF_SHEET
            .with(|m| m.borrow().as_ref().and_then(|s| find(&s.pixels)))
            .or_else(|| {
                let all = IMAGE_PIXELS.lock().unwrap_or_else(|e| e.into_inner());
                find(&all).filter(|_| !own_only)
            }),
    }
}

/// The registered pixels behind an output texture stand-in (see [`image_texture`]).
pub fn output_image(tex: egui::TextureId) -> Option<std::sync::Arc<ImagePixels>> {
    let egui::TextureId::User(u) = tex else {
        return None;
    };
    let id = u.checked_sub(OUTPUT_IMAGE_BASE)?;
    pixels(|(_, px)| px.id == id, false)
}

/// How a sheet text's special string was shown (QUEUE Q-231).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    /// Not a special string (no leading `=`), or a single unknown name left as written.
    Plain,
    /// The value of a name or of an expression.
    Resolved,
    /// An expression that could not be evaluated: shown as written behind [`UNRESOLVED_MARK`].
    Unresolved,
}

/// Visible marker in front of a special-string expression that could not be evaluated (unknown name or function,
/// syntax error, circular reference) – never a guessed value (QUEUE Q-231).
pub const UNRESOLVED_MARK: &str = "[?] ";

/// Special strings (tester issue #4: title-block fields showed "=Title" instead of the value): a free text "=Name"
/// shows the value of the sheet parameter Name (document parameters = RECORD 41 not owned by a part; case-insensitive,
/// like the reference tool's "Convert Special Strings"); `=DocumentName` = the file name. A single unknown name stays
/// as written. Expressions (`=A+'-'+B`, `Copy(…)`, … – [`crate::special`]) show their value (QUEUE Q-231); one that
/// cannot be evaluated is shown as written behind [`UNRESOLVED_MARK`].
pub fn special_string<'a>(sheet: &Sheet, text: &'a str) -> std::borrow::Cow<'a, str> {
    special_string_state(sheet, text).0
}

/// [`special_string`] plus how the text was resolved (for the paint statistics).
pub fn special_string_state<'a>(
    sheet: &Sheet,
    text: &'a str,
) -> (std::borrow::Cow<'a, str>, Special) {
    let (shown, state, _) = special_string_source(sheet, text);
    (shown, state)
}

/// [`special_string_state`] plus whether a project parameter gave a value (QUEUE Q-240 paint statistics).
pub fn special_string_source<'a>(
    sheet: &Sheet,
    text: &'a str,
) -> (std::borrow::Cow<'a, str>, Special, bool) {
    use std::borrow::Cow;
    let Some(expr) = text.strip_prefix('=') else {
        return (Cow::Borrowed(text), Special::Plain, false);
    };
    let name = expr.trim();
    if name.is_empty() {
        return (Cow::Borrowed(text), Special::Plain, false);
    }
    let from_project = std::cell::Cell::new(false);
    let prj = PROJECT_PARAMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let lookup = |n: &str| -> Option<String> {
        if n.eq_ignore_ascii_case("DocumentName") {
            return Some(sheet.file_name.clone());
        }
        let doc_param = |o: &&SchObject| {
            o.kind == SchKind::Parameter
                && !o.deleted
                && o.owner.is_none_or(|w| w.0 == 0)
                && o.name.eq_ignore_ascii_case(n)
        };
        let doc = sheet.objects.iter().find(doc_param).map(|p| p.text.clone());
        // QUEUE Q-240 (measured in RefEDA, reports/refeda-session/README.md › Kind 8): a document parameter with a
        // real value wins; its value `*` (what a new sheet stores for all 27 template parameters) gives way to the
        // project parameter of that name, and is drawn itself when the project has none
        if let Some(v) = doc.as_ref().filter(|v| v.as_str() != DOC_PARAM_UNSET) {
            return Some(v.clone());
        }
        // owner 2026-11-07 (title block showed =Customer / =Project): project parameters (PrjPcb [ParameterN])
        if let Some((_, v)) = prj.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)) {
            from_project.set(true);
            return Some(v.clone());
        }
        doc
    };
    let single = name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    let (shown, state) = match crate::special::Evaluator::new(&lookup).eval(name) {
        Ok(v) => (Cow::Owned(v), Special::Resolved),
        Err(crate::special::ExprError::Unknown(_)) if single => {
            (Cow::Borrowed(text), Special::Plain)
        }
        Err(_) => (
            Cow::Owned(format!("{UNRESOLVED_MARK}{text}")),
            Special::Unresolved,
        ),
    };
    let from_project = state == Special::Resolved && from_project.get();
    (shown, state, from_project)
}

/// The value a new sheet stores in each of its document parameters (`Text=*`): "not set here" – a special string
/// takes the project parameter of the same name instead (QUEUE Q-240).
pub const DOC_PARAM_UNSET: &str = "*";

/// Project parameters (`[ParameterN]` Name / Value of the open project) for special strings – the UI sets them when
/// a project opens (an empty list clears them).
static PROJECT_PARAMS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Set the project parameters `=Name` special strings fall back to (sheet document parameters win).
pub fn set_project_parameters(params: Vec<(String, String)>) {
    *PROJECT_PARAMS.lock().unwrap_or_else(|e| e.into_inner()) = params;
}

/// Stored colours are 0x00BBGGRR.
pub fn color(c: u32) -> Color32 {
    Color32::from_rgb(
        (c & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        ((c >> 16) & 0xff) as u8,
    )
}

fn line_width(class: u8) -> Coord {
    match class {
        0 => 0,
        1 => mil(10.0),
        2 => mil(30.0),
        _ => mil(50.0),
    }
}

/// Justification 0..=8 → anchor (bottom-left … top-right, 3 per row).
fn anchor(j: u8) -> Align2 {
    match j {
        1 => Align2::CENTER_BOTTOM,
        2 => Align2::RIGHT_BOTTOM,
        3 => Align2::LEFT_CENTER,
        4 => Align2::CENTER_CENTER,
        5 => Align2::RIGHT_CENTER,
        6 => Align2::LEFT_TOP,
        7 => Align2::CENTER_TOP,
        8 => Align2::RIGHT_TOP,
        _ => Align2::LEFT_BOTTOM,
    }
}

/// The sheet's Standard title block (sheet record key `TitleBlockOn`, QUEUE Q-240).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBlock {
    /// `TitleBlockOn` is not `T` (an absent key counts as off – UNVERIFIED default; a new sheet stores `T`).
    Off,
    /// On, on the one sheet form measured in RefEDA: A4 standard sheet (`SheetStyle` 0 or absent, no custom size),
    /// Standard block style (`DocumentBorderStyle` 0 or absent), border on.
    StandardA4,
    /// On, on a sheet form whose block was never measured (other sizes, custom size, ANSI style, no border): drawn
    /// as the visible placeholder [`TITLE_BLOCK_PLACEHOLDER`] (D-112: never an invented shape, never dropped).
    Unmeasured,
}

/// The placeholder text of a Standard title block on a sheet form without a measured look.
pub const TITLE_BLOCK_PLACEHOLDER: &str = "unsupported: standard title block";

/// Which title block `sheet` shows.
pub fn title_block(sheet: &Sheet) -> TitleBlock {
    let Some(p) = sheet.objects.first().map(|o| &o.props) else {
        return TitleBlock::Off;
    };
    if !p.flag("TitleBlockOn") {
        return TitleBlock::Off;
    }
    let measured = sheet.border
        && !p.flag("UseCustomSheet")
        && p.get_i64("SheetStyle").unwrap_or(0) == 0
        && p.get_i64("DocumentBorderStyle").unwrap_or(0) == 0;
    if measured {
        TitleBlock::StandardA4
    } else {
        TitleBlock::Unmeasured
    }
}

/// Today's date as the Standard title block shows it (RefEDA: MM.DD.YYYY, a different order than `=CurrentDate`);
/// set by the UI (empty = the field stays empty).
static TITLE_BLOCK_DATE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Set the date of the Standard title block's Date field (already formatted MM.DD.YYYY).
pub fn set_title_block_date(date: String) {
    *TITLE_BLOCK_DATE.lock().unwrap_or_else(|e| e.into_inner()) = date;
}

/// Full paths of the open project's documents, for the title block's File field (set by the UI with the project
/// parameters; a sheet not in the list shows its file name).
static DOCUMENT_PATHS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Set the full paths of the open project's documents (an empty list clears them).
pub fn set_document_paths(paths: Vec<String>) {
    *DOCUMENT_PATHS.lock().unwrap_or_else(|e| e.into_inner()) = paths;
}

/// The File field of the Standard title block (measured: `C:\Users\..\Sheet2.SchDoc` = the first two parts of the
/// full path, `..`, the file name). A path of three parts or fewer is shown whole (UNVERIFIED); without a known path
/// the file name alone.
pub fn title_block_file(sheet: &Sheet) -> String {
    let paths = DOCUMENT_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    let full = paths.iter().find(|p| {
        p.rsplit(['/', '\\'])
            .next()
            .is_some_and(|f| f.eq_ignore_ascii_case(&sheet.file_name))
    });
    let Some(full) = full else {
        return sheet.file_name.clone();
    };
    let sep = if full.contains('\\') { '\\' } else { '/' };
    let parts: Vec<&str> = full.split(['/', '\\']).collect();
    if parts.len() <= 3 {
        return full.clone();
    }
    let file = parts[parts.len() - 1];
    format!("{}{sep}{}{sep}..{sep}{file}", parts[0], parts[1])
}

/// Standard title block of an A4 sheet as measured in RefEDA (reports/refeda-session/README.md › Kind 8, Smart PDF of
/// tests-local/refeda-session/D112_titleblock): 3500 × 800 mil in the inner corner bottom right, thinnest lines,
/// captions and values in the sheet's font 1 (Times New Roman 10 on a new sheet), black. Offsets in mil from the
/// block's bottom-left corner; texts by their first glyph origin on the baseline. With the reference zones off the
/// block sits in the sheet corner itself, 200 mil further right and down on A4 (measured, QUEUE Q-428).
mod std_block {
    pub const W: f64 = 3500.0;
    pub const H: f64 = 800.0;
    /// Lines inside the block (its right and bottom edge are the inner frame).
    pub const LINES: [[f64; 4]; 8] = [
        [0.0, 800.0, 3500.0, 800.0],
        [0.0, 500.0, 3500.0, 500.0],
        [0.0, 200.0, 3500.0, 200.0],
        [0.0, 100.0, 3500.0, 100.0],
        [0.0, 800.0, 0.0, 0.0],
        [2500.0, 500.0, 2500.0, 200.0],
        [500.0, 500.0, 500.0, 200.0],
        [2000.0, 200.0, 2000.0, 0.0],
    ];
    pub const CAPTIONS: [(&str, f64, f64); 8] = [
        ("Title", 47.7, 718.4),
        ("Size", 47.7, 418.9),
        ("Number", 550.3, 418.9),
        ("Revision", 2547.5, 418.9),
        ("Date:", 47.7, 119.4),
        ("Sheet   of", 2048.2, 119.4),
        ("File:", 47.7, 19.6),
        ("Drawn By:", 2048.2, 19.6),
    ];
    /// The only filled fields (Title, Number, Revision, Sheet / of and Drawn By stay empty: the block reads no
    /// parameters – measured with Title / DocumentNumber / Revision / DrawnBy set).
    pub const SIZE_AT: (f64, f64) = (97.6, 269.2);
    pub const DATE_AT: (f64, f64) = (500.4, 119.4);
    pub const FILE_AT: (f64, f64) = (500.4, 19.6);
}

/// Width and height of the measured Standard title block, mil.
pub const STANDARD_BLOCK_SIZE_MIL: (f64, f64) = (std_block::W, std_block::H);

/// Bottom-left corner of the sheet's Standard title block; None when it shows none or one that was never measured.
pub fn standard_block_origin(sheet: &Sheet) -> Option<Point> {
    if title_block(sheet) != TitleBlock::StandardA4 {
        return None;
    }
    let m = sheet.reference_zones().map(|z| z.2).unwrap_or(0);
    Some(Point::new(sheet.width - m - mil(std_block::W), m))
}

/// Where the placeholder of an unmeasured title block sits (its square's centre): 2000 mil left of and 400 mil above
/// the inner corner bottom right – inside the area a block occupies (the Messages row jumps here).
pub fn title_block_placeholder_at(sheet: &Sheet) -> Point {
    let m = sheet.reference_zones().map(|z| z.2).unwrap_or(0);
    Point::new(sheet.width - m - mil(2000.0), m + mil(400.0))
}

/// Ink of the sheet frame, reference zones and Standard title block: black (document colours) or the brand frame colour.
fn frame_ink(brand: bool) -> Color32 {
    if brand {
        crate::palette::SCH_FRAME
    } else {
        Color32::BLACK
    }
}

/// Draw the sheet's Standard title block (QUEUE Q-240): the measured A4 block, or the placeholder on a sheet form
/// without a measured look.
fn standard_title_block(cx: &mut Ctx<'_>, brand: bool) {
    if title_block(cx.sheet) == TitleBlock::Off {
        return;
    }
    let Some(o) = standard_block_origin(cx.sheet) else {
        let at = title_block_placeholder_at(cx.sheet);
        let d = mil(20.0);
        let s = Stroke::new(1.0, UNSUPPORTED_INK);
        cx.poly(
            &[
                at + Point::new(-d, -d),
                at + Point::new(d, -d),
                at + Point::new(d, d),
                at + Point::new(-d, d),
            ],
            true,
            s,
            None,
        );
        cx.text(
            at + Point::new(2 * d, 0),
            TITLE_BLOCK_PLACEHOLDER,
            1,
            0,
            3,
            UNSUPPORTED_INK,
        );
        cx.stats.title_block_placeholder += 1;
        return;
    };
    let col = frame_ink(brand);
    let at = |x: f64, y: f64| o + Point::new(mil(x), mil(y));
    let st = Stroke::new(1.0, col);
    for [x0, y0, x1, y1] in std_block::LINES {
        let seg = [cx.v.to_screen(at(x0, y0)), cx.v.to_screen(at(x1, y1))];
        cx.shapes.push(Shape::line_segment(seg, st));
    }
    for (s, x, y) in std_block::CAPTIONS {
        cx.text_on_baseline(at(x, y), s, 1, 0, false, col);
    }
    let size = "A4";
    cx.text_on_baseline(
        at(std_block::SIZE_AT.0, std_block::SIZE_AT.1),
        size,
        1,
        0,
        false,
        col,
    );
    let date = TITLE_BLOCK_DATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    cx.text_on_baseline(
        at(std_block::DATE_AT.0, std_block::DATE_AT.1),
        &date,
        1,
        0,
        false,
        col,
    );
    let file = title_block_file(cx.sheet);
    cx.text_on_baseline(
        at(std_block::FILE_AT.0, std_block::FILE_AT.1),
        &file,
        1,
        0,
        false,
        col,
    );
    cx.stats.title_block += 1;
}

/// Reference zones (owner 2026-11-07, the reference tool's "Show Reference Zones"): inner frame at the margin,
/// ticks at the zone boundaries in the margin bands, column numbers 1…n along top and bottom (left → right), row
/// letters A…n along left and right (top → bottom), centred in their bands – positions as in the reference tool's
/// own schematic print (zones divide the whole sheet width / height). Border colour: black (document colours) or
/// the brand frame colour. Nothing is drawn when the file switches the zones off ([`Sheet::reference_zones`]).
fn border_zones(cx: &mut Ctx<'_>, outer: egui::Rect, brand: bool) {
    let Some((nx, ny, m)) = cx.sheet.reference_zones() else {
        return;
    };
    let (w, h) = (cx.sheet.width, cx.sheet.height);
    if m <= 0 || 2 * m >= w.min(h) {
        return;
    }
    let col = frame_ink(brand);
    let st = Stroke::new(1.0, col);
    let inner = egui::Rect::from_two_pos(
        cx.v.to_screen(Point::new(m, m)),
        cx.v.to_screen(Point::new(w - m, h - m)),
    );
    cx.shapes
        .push(Shape::rect_stroke(inner, 0.0, st, egui::StrokeKind::Inside));
    let _ = outer;
    let seg = |cx: &mut Ctx<'_>, a: Point, b: Point| {
        cx.shapes.push(Shape::line_segment(
            [cx.v.to_screen(a), cx.v.to_screen(b)],
            st,
        ));
    };
    for i in 1..nx {
        let x = w * i as Coord / nx as Coord;
        seg(cx, Point::new(x, 0), Point::new(x, m));
        seg(cx, Point::new(x, h - m), Point::new(x, h));
    }
    for j in 1..ny {
        let y = h * j as Coord / ny as Coord;
        seg(cx, Point::new(0, y), Point::new(m, y));
        seg(cx, Point::new(w - m, y), Point::new(w, y));
    }
    for i in 0..nx {
        let x = w * (2 * i as Coord + 1) / (2 * nx as Coord);
        let n = (i + 1).to_string();
        cx.text(Point::new(x, h - m / 2), &n, 1, 0, 4, col);
        cx.text(Point::new(x, m / 2), &n, 1, 0, 4, col);
        cx.stats.zone_labels += 2;
    }
    for j in 0..ny {
        // rows from the top: A is the top row
        let y = h - h * (2 * j as Coord + 1) / (2 * ny as Coord);
        let l = zone_letter(j);
        cx.text(Point::new(m / 2, y), &l, 1, 0, 4, col);
        cx.text(Point::new(w - m / 2, y), &l, 1, 0, 4, col);
        cx.stats.zone_labels += 2;
    }
}

/// The layout of a text frame's text in sheet mil (QUEUE Q-229, [`crate::textlayout`]): breaks, line starts and
/// baselines from the face actually drawn (`sheet_fonts`; a frame without a font = Times New Roman 10), independent of
/// the zoom. `shown` is the text as drawn (object mentions replaced, [`mention_text`]). `None` for an object that is
/// not a text frame with a corner.
pub fn frame_layout(
    sheet: &Sheet,
    o: &SchObject,
    shown: &str,
) -> Option<crate::textlayout::Layout> {
    frame_layout_with_metrics(sheet, o, shown).map(|(l, _)| l)
}

type FrameLayout = (
    crate::textlayout::Layout,
    std::sync::Arc<crate::textlayout::FaceMetrics>,
);

fn frame_layout_with_metrics(sheet: &Sheet, o: &SchObject, shown: &str) -> Option<FrameLayout> {
    use crate::textlayout::{frame_margin_mil, layout_frame, Frame, HAlign};
    use tr_model::units::to_mil;
    if o.kind != SchKind::TextFrame {
        return None;
    }
    let c = o.corner?;
    let font = sheet.font(o.font_id);
    let (name, bold, size) =
        font.map(|f| (f.name.as_str(), f.bold, f.size))
            .unwrap_or(("Times New Roman", false, 10));
    let metrics = crate::sheet_fonts::face(name, bold).metrics()?;
    let f = Frame {
        left: to_mil(o.location.x.min(c.x)),
        bottom: to_mil(o.location.y.min(c.y)),
        right: to_mil(o.location.x.max(c.x)),
        top: to_mil(o.location.y.max(c.y)),
        // Alignment: absent / 0 = centre, 1 = left, 2 = right (measured, Kind 7)
        align: HAlign::from_record(o.props.get_i64("Alignment").unwrap_or(0)),
        wrap: o.props.flag("WordWrap"),
        clip: o.props.flag("ClipToRect"),
        margin: frame_margin_mil(
            o.props.get_i64("TextMargin").unwrap_or(0),
            o.props.get_i64("TextMargin_Frac").unwrap_or(0),
        ),
    };
    Some((layout_frame(&metrics, size as f64, shown, &f), metrics))
}

/// The glyph mesh of a one-line galley at `pos` (screen), cut geometrically to `clip` (QUEUE Q-229: ClipToRect cuts
/// a line that crosses the frame edge mid-glyph instead of leaving it out). Every triangle of the galley's mesh is
/// clipped to the rectangle (Sutherland–Hodgman), texture coordinates interpolated; `tex` = font atlas size.
pub fn clipped_text_mesh(
    galley: &egui::Galley,
    pos: Pos2,
    clip: egui::Rect,
    tex: [usize; 2],
) -> egui::Mesh {
    use egui::epaint::Vertex;
    let mut m = egui::Mesh::with_texture(egui::TextureId::default());
    let (iu, iv) = (1.0 / tex[0].max(1) as f32, 1.0 / tex[1].max(1) as f32);
    let lerp = |a: &Vertex, b: &Vertex, t: f32| Vertex {
        pos: a.pos + (b.pos - a.pos) * t,
        uv: a.uv + (b.uv - a.uv) * t,
        color: a.color,
    };
    for row in &galley.rows {
        let vs = &row.visuals.mesh.vertices;
        for tri in row.visuals.mesh.indices.chunks_exact(3) {
            let mut poly: Vec<Vertex> = tri
                .iter()
                .filter_map(|&i| vs.get(i as usize))
                .map(|v| Vertex {
                    pos: pos + row.pos.to_vec2() + v.pos.to_vec2(),
                    uv: Pos2::new(v.uv.x * iu, v.uv.y * iv),
                    color: v.color,
                })
                .collect();
            if poly.len() != 3 {
                continue;
            }
            // the four half-planes of the rectangle (signed distance inside ≥ 0)
            for edge in 0..4 {
                let d = |v: &Vertex| match edge {
                    0 => v.pos.x - clip.min.x,
                    1 => clip.max.x - v.pos.x,
                    2 => v.pos.y - clip.min.y,
                    _ => clip.max.y - v.pos.y,
                };
                let mut out = Vec::with_capacity(poly.len() + 2);
                for k in 0..poly.len() {
                    let (a, b) = (&poly[k], &poly[(k + 1) % poly.len()]);
                    let (da, db) = (d(a), d(b));
                    if da >= 0.0 {
                        out.push(*a);
                    }
                    if (da >= 0.0) != (db >= 0.0) {
                        out.push(lerp(a, b, da / (da - db)));
                    }
                }
                poly = out;
                if poly.len() < 3 {
                    break;
                }
            }
            if poly.len() < 3 {
                continue;
            }
            let base = m.vertices.len() as u32;
            m.vertices.extend(poly.iter().copied());
            for k in 1..poly.len() as u32 - 1 {
                m.indices.extend([base, base + k, base + k + 1]);
            }
        }
    }
    m
}

/// A shape an output clips to a rectangle (QUEUE Q-229 ph4): a text-frame line that crosses its ClipToRect frame.
/// Carried as the callback of a [`Shape::Callback`] only while an output is drawn ([`crate::palette::in_output`]);
/// the PDF writer wraps the shape in `q <clip> re W n … Q`. Never produced for the screen.
#[derive(Debug, Clone)]
pub struct OutputClip {
    /// Screen rectangle of the frame (the clip).
    pub clip: egui::Rect,
    /// The clipped shape (a one-line [`TextShape`]).
    pub shape: Shape,
}

/// How a single-line sheet text is anchored on its point.
#[derive(Clone, Copy)]
enum TextAnchor {
    /// The object's justification on the text box (0 = the baseline box, QUEUE Q-229 ph4).
    Just(u8),
    /// Horizontally centred, vertically on the baseline box like justification 0 (QUEUE Q-428).
    CentreOnBaseline,
    /// A text on its measured baseline point: starting at, centred on or ending at its x.
    Baseline(egui::Align),
}

/// Row letter of zone `j` (0 = A … 25 = Z).
pub fn zone_letter(j: u32) -> String {
    char::from(b'A' + (j % 26) as u8).to_string()
}

struct Ctx<'a> {
    p: &'a Painter,
    v: &'a View,
    shapes: Vec<Shape>,
    stats: PaintStats,
    sheet: &'a Sheet,
    vis: WRect,
    /// The painter's fonts include [`BOLD_FAMILY`].
    bold_family: bool,
    /// Sheet font families bound to the painter's context (QUEUE Q-055).
    doc_families: std::collections::BTreeSet<egui::FontFamily>,
    /// The sheet's wire and bus pieces, collected when the first port is drawn (a port's shape depends on the end
    /// a wire touches).
    wire_segments: Option<Vec<(Point, Point)>>,
}

impl Ctx<'_> {
    /// The objects of `Sheet::additional` with the measured harness looks ([`crate::harness`]); another kind there
    /// gets the placeholder like any unsupported object.
    fn additional(&mut self) {
        use crate::harness::*;
        let sheet = self.sheet;
        let brand = crate::palette::brand();
        let mm = |m: f64| self.v.len(mil(m)).max(1.0);
        for o in sheet.additional.iter().filter(|o| !o.deleted) {
            match o.kind {
                SchKind::Other(CONNECTOR) => {
                    let f = Frame::of(o);
                    let fill = ink(o, true);
                    for piece in f.fill() {
                        let q: Vec<Pos2> = piece.iter().map(|w| self.v.to_screen(*w)).collect();
                        self.shapes
                            .push(Shape::convex_polygon(q, fill, Stroke::NONE));
                    }
                    let st = Stroke::new(mm(BRACKET_MIL), ink(o, false));
                    for line in f.bracket() {
                        self.poly(&line, false, st, None);
                    }
                    self.stats.harness_connectors += 1;
                }
                SchKind::Other(ENTRY) => {
                    let Some(c) = owner(sheet, o) else {
                        self.unsupported_additional(o);
                        continue;
                    };
                    let e = Frame::of(c).entry(entry_distance_mil(o));
                    let col = ink(o, false);
                    self.poly(&e.dot, true, Stroke::new(1.0, col), Some(col));
                    let font = o
                        .props
                        .get_i64("TextFontID")
                        .unwrap_or(1)
                        .clamp(1, u16::MAX as i64) as u16;
                    self.text(
                        e.text_at,
                        &o.name,
                        font,
                        e.text_orient,
                        e.text_just,
                        text_ink(o),
                    );
                    self.stats.harness_connector_entries += 1;
                }
                SchKind::Other(CONNECTOR_TYPE) => {
                    if !o.hidden {
                        let col = if brand {
                            crate::palette::SCH_TXT
                        } else {
                            ink(o, false)
                        };
                        self.text(o.location, &o.text, o.font_id, o.orientation, 0, col);
                    }
                    self.stats.harness_types += 1;
                }
                SchKind::Other(SIGNAL_HARNESS) => {
                    let line = ink(o, false);
                    let outer = if brand {
                        crate::palette::SCH_FILL
                    } else {
                        color(file_colour(HARNESS_OUTER))
                    };
                    for seg in signal_harness(o) {
                        self.poly(
                            &[seg.a, seg.b],
                            false,
                            Stroke::new(mm(seg.outer_mil), outer),
                            None,
                        );
                        let hs = Stroke::new(mm(HATCH_WIDTH_MIL), line);
                        for (a, b) in &seg.hatches {
                            self.poly(&[*a, *b], false, hs, None);
                        }
                        self.poly(
                            &[seg.a, seg.b],
                            false,
                            Stroke::new(mm(HARNESS_CENTRE_MIL), line),
                            None,
                        );
                    }
                    self.stats.signal_harnesses += 1;
                }
                _ => self.unsupported_additional(o),
            }
        }
    }
    /// The placeholder for an object of the second list (its owner, if any, indexes that list).
    fn unsupported_additional(&mut self, o: &SchObject) {
        let covered = o
            .owner
            .and_then(|w| self.sheet.additional.get(w.0 as usize))
            .is_some_and(|w| {
                !crate::harness::is_harness(w) && kind_class(w.kind) == KindClass::Unsupported
            });
        if covered {
            return;
        }
        let at = unsupported_anchor(o);
        let d = mil(20.0);
        let s = Stroke::new(1.0, UNSUPPORTED_INK);
        self.poly(
            &[
                at + Point::new(-d, -d),
                at + Point::new(d, -d),
                at + Point::new(d, d),
                at + Point::new(-d, d),
            ],
            true,
            s,
            None,
        );
        self.text(
            at + Point::new(2 * d, 0),
            &unsupported_label(o.kind),
            1,
            0,
            3,
            UNSUPPORTED_INK,
        );
        self.stats.unsupported += 1;
    }
    /// The placeholder of an object the painter has no look for (QUEUE Q-227): a small square on its anchor and the
    /// text `unsupported: record <n>` beside it. A part of an unsupported object is covered by its owner's.
    fn unsupported(&mut self, o: &SchObject) {
        if covered_by_owner(self.sheet, o) {
            return;
        }
        let at = unsupported_anchor(o);
        let d = mil(20.0);
        let s = Stroke::new(1.0, UNSUPPORTED_INK);
        self.poly(
            &[
                at + Point::new(-d, -d),
                at + Point::new(d, -d),
                at + Point::new(d, d),
                at + Point::new(-d, d),
            ],
            true,
            s,
            None,
        );
        self.text(
            at + Point::new(2 * d, 0),
            &unsupported_label(o.kind),
            1,
            0,
            3,
            UNSUPPORTED_INK,
        );
        self.stats.unsupported += 1;
    }
    fn stroke(&self, o: &SchObject) -> Stroke {
        Stroke::new(self.v.len(line_width(o.line_width)).max(1.0), ink(o, false))
    }
    /// A closed shape filled piece by piece (convex pieces) and outlined once.
    fn pieces(&mut self, s: &crate::sheet_entry::Shape, stroke: Stroke, fill: Color32) {
        for p in &s.pieces {
            if p.len() >= 3 {
                let q: Vec<Pos2> = p.iter().map(|w| self.v.to_screen(*w)).collect();
                self.shapes
                    .push(Shape::convex_polygon(q, fill, Stroke::NONE));
            }
        }
        self.poly(&s.outline, true, stroke, None);
    }
    fn poly(&mut self, pts: &[Point], closed: bool, stroke: Stroke, fill: Option<Color32>) {
        if pts.len() < 2 {
            return;
        }
        let s: Vec<Pos2> = pts.iter().map(|p| self.v.to_screen(*p)).collect();
        if let Some(f) = fill {
            if pts.len() >= 3 {
                self.shapes
                    .push(Shape::convex_polygon(s.clone(), f, Stroke::NONE));
            }
        }
        if closed {
            self.shapes.push(Shape::closed_line(s, stroke));
        } else {
            self.shapes.push(Shape::line(s, stroke));
        }
        self.stats.shapes += 1;
    }
    /// A line / polyline in its stored line style (QUEUE Q-228; measured looks: [`crate::linestyle`]). Solid: the
    /// plain line. On screen the pattern follows the pen width; in an output every leg carries whole periods of its
    /// width class.
    fn styled(&mut self, o: &SchObject, pts: &[Point], stroke: Stroke) {
        let style = o.line_style();
        if style == tr_model::sch::LineStyle::Solid || pts.len() < 2 {
            self.poly(pts, false, stroke, None);
            return;
        }
        let s: Vec<Pos2> = pts.iter().map(|p| self.v.to_screen(*p)).collect();
        let clip = egui::Rect::from_two_pos(
            self.v.to_screen(self.vis.min),
            self.v.to_screen(self.vis.max),
        );
        let output = crate::palette::in_output();
        let marks = if output {
            // the Smallest width has the pattern of Small
            let w = self.v.len(line_width(o.line_width.max(1)));
            crate::linestyle::output_marks(&s, style, w, clip)
        } else {
            crate::linestyle::screen_marks(&s, style, stroke.width, clip)
        };
        let r = (stroke.width / 2.0).max(0.5);
        for m in &marks {
            match *m {
                crate::linestyle::Mark::Dash(a, b) => {
                    // (the PDF writer strokes with round ends – the measured dash lengths are without them)
                    self.shapes.push(Shape::line_segment([a, b], stroke));
                }
                crate::linestyle::Mark::Dot(c) => {
                    self.shapes.push(Shape::circle_filled(c, r, stroke.color));
                }
            }
        }
        self.stats.shapes += 1;
        self.stats.styled_lines += 1;
        self.stats.style_marks += marks.len();
    }
    /// The egui family of a sheet font: the document's own face once bound (QUEUE Q-055), else `None` (UI font this
    /// frame, the face is requested); counts the font's styles.
    fn doc_family(&mut self, font: Option<&tr_model::sch::SchFont>) -> Option<egui::FontFamily> {
        if let Some(f) = font {
            self.stats.bold += f.bold as usize;
            self.stats.italic += f.italic as usize;
            self.stats.underline += f.underline as usize;
        }
        font.and_then(|f| {
            let fam = crate::sheet_fonts::family(&f.name, f.bold);
            if self.doc_families.contains(&fam) {
                self.stats.doc_font += 1;
                Some(fam)
            } else {
                crate::sheet_fonts::request(&f.name, f.bold);
                self.stats.doc_font_pending += 1;
                None
            }
        })
    }
    /// A single-line sheet text (labels, designators, parameters, pin and port texts …). Glyph scale = the measured em
    /// (8.98 mil × the font size, [`crate::textlayout::em_mil`]; QUEUE Q-229 ph4). Justification 0 (bottom-left) is
    /// anchored on the BASELINE box (spec Q-229 §2 / §3.5, RefEDA Kind 8): the first glyph origin on `at.x`, the
    /// baseline of the last line the face's `hhea` descent above `at.y` (Times 10: 19.4 mil). Justifications 1–8 are
    /// not measured and keep the text-box anchor (spec §8), except a record's own 1 ([`Self::record_text`]). Rotations
    /// turn the anchor offset about `at`.
    fn text(&mut self, at: Point, s: &str, font_id: u16, orient: u8, just: u8, col: Color32) {
        self.text_anchored(at, s, font_id, orient, TextAnchor::Just(just), col);
    }
    /// The text of a label or parameter with the `Justification` of its record. 1 (bottom-centre) sits on the same
    /// baseline as 0 (measured in RefEDA 26.10.1 on Times 10, Orientation 0: baselines 0.0 mil apart, QUEUE Q-428) and
    /// stays centred on `at.x`; the other codes are drawn as by [`Self::text`].
    fn record_text(&mut self, at: Point, s: &str, o: &SchObject, col: Color32) {
        let how = match o.justification {
            1 => TextAnchor::CentreOnBaseline,
            j => TextAnchor::Just(j),
        };
        self.text_anchored(at, s, o.font_id, o.orientation, how, col);
    }
    /// A pin text placed by its measured baseline point (crate::pinsym::labels): the first glyph origin (or, right
    /// aligned, the end of the line) on `at`, the first row's baseline through `at` – the face's real ascent, not an
    /// assumed fraction of the size (QUEUE Q-229 ph4).
    fn text_on_baseline(
        &mut self,
        at: Point,
        s: &str,
        font_id: u16,
        orient: u8,
        right_aligned: bool,
        col: Color32,
    ) {
        self.text_anchored(
            at,
            s,
            font_id,
            orient,
            TextAnchor::Baseline(if right_aligned {
                egui::Align::Max
            } else {
                egui::Align::Min
            }),
            col,
        );
    }
    fn text_anchored(
        &mut self,
        at: Point,
        s: &str,
        font_id: u16,
        orient: u8,
        how: TextAnchor,
        col: Color32,
    ) {
        if s.is_empty() {
            return;
        }
        let font = self.sheet.font(font_id);
        let size_pt = font.map(|f| f.size).unwrap_or(10) as f64;
        let px = self.v.len(mil(crate::textlayout::em_mil(size_pt))).max(1.0);
        if px < 2.0 {
            return; // too small to read – skip (keeps zoomed-out sheets cheap)
        }
        let s = s.replace("~1", "\n");
        let doc_family = self.doc_family(font);
        let fmt = text_format(font, px, col, self.bold_family, doc_family);
        let galley = self
            .p
            .layout_job(egui::text::LayoutJob::simple_format(s, fmt));
        let pos = self.v.to_screen(at);
        let just = match how {
            TextAnchor::Just(j) => j,
            TextAnchor::CentreOnBaseline => 1,
            TextAnchor::Baseline(_) => 6,
        };
        let a = anchor(just);
        let size = galley.size();
        // offset of the anchor inside the unrotated text box
        let mut off = egui::vec2(a.x().to_factor() * size.x, a.y().to_factor() * size.y);
        if let TextAnchor::Baseline(align) = how {
            let first = galley.rows.first().and_then(|r| {
                r.row
                    .glyphs
                    .first()
                    .map(|g| (r.pos.x + g.pos.x, r.pos.y + g.pos.y))
            });
            if let Some((gx, gy)) = first {
                let x = match align {
                    egui::Align::Min => gx,
                    egui::Align::Center => size.x / 2.0,
                    egui::Align::Max => size.x,
                };
                off = egui::vec2(x, gy);
            }
        } else if just == 0 || matches!(how, TextAnchor::CentreOnBaseline) {
            let (name, bold) = font
                .map(|f| (f.name.as_str(), f.bold))
                .unwrap_or(("Times New Roman", false));
            let descent = crate::sheet_fonts::face(name, bold)
                .metrics()
                .map(|m| m.descender_em());
            let last = galley.rows.last().and_then(|r| {
                r.row
                    .glyphs
                    .first()
                    .map(|g| (r.pos.x + g.pos.x, r.pos.y + g.pos.y))
            });
            if let (Some(d), Some((gx, gy))) = (descent, last) {
                off.y = gy + d as f32 * px;
                if just == 0 {
                    off.x = gx;
                }
                self.stats.baseline_texts += 1;
            }
        }
        let angle = -(orient as f32) * std::f32::consts::FRAC_PI_2;
        let (sn, cs) = angle.sin_cos();
        let rot = egui::vec2(off.x * cs - off.y * sn, off.x * sn + off.y * cs);
        self.shapes.push(
            TextShape::new(pos - rot, galley, col)
                .with_angle(angle)
                .into(),
        );
        self.stats.texts += 1;
    }
    /// The text of a text frame (QUEUE Q-229): one draw item per line of [`frame_layout`], placed by its baseline in
    /// sheet units, so the breaks and the line count never depend on the zoom. egui never wraps: each line is laid
    /// out alone and its glyph scale corrected so the drawn width equals the layout width. ClipToRect cuts lines that
    /// cross the frame edge geometrically (glyph quads clipped to the frame) and leaves out only lines wholly outside.
    /// Below 2 px per em a line is a thin bar of its width (spec §8) – drawn, never re-laid out.
    fn text_frame(&mut self, o: &SchObject, shown: &str, col: Color32) {
        let Some((lay, metrics)) = frame_layout_with_metrics(self.sheet, o, shown) else {
            return;
        };
        let font = self.sheet.font(o.font_id);
        let doc_family = self.doc_family(font);
        self.stats.texts += 1;
        let em_px = self.v.len(mil(lay.em));
        let to_s = |x: f64, y: f64| self.v.to_screen(Point::new(mil(x), mil(y)));
        let clip = lay.clip.map(|c| {
            (
                c,
                egui::Rect::from_two_pos(to_s(c.left, c.bottom), to_s(c.right, c.top)),
            )
        });
        for line in &lay.lines {
            let text = line.text.trim_end_matches(' ');
            // the line's ink box (glyph outlines, sheet units) decides whether the frame cuts it
            let Some((lo, hi)) = metrics.ink_em(text) else {
                continue; // nothing to draw (spaces only)
            };
            let (top, bottom) = (line.baseline + hi * lay.em, line.baseline + lo * lay.em);
            let (right, left) = (line.x0 + line.width, line.x0);
            let cut = match clip {
                None => None,
                Some((c, sr)) => {
                    const EPS: f64 = 1e-6;
                    if top <= c.bottom + EPS
                        || bottom >= c.top - EPS
                        || right <= c.left + EPS
                        || left >= c.right - EPS
                    {
                        self.stats.clipped_rows += 1; // wholly outside: invisible
                        continue;
                    }
                    let inside = top <= c.top + EPS
                        && bottom >= c.bottom - EPS
                        && left >= c.left - EPS
                        && right <= c.right + EPS;
                    if inside {
                        None
                    } else {
                        self.stats.clipped_rows += 1;
                        Some(sr)
                    }
                }
            };
            if em_px < 2.0 {
                let r = egui::Rect::from_two_pos(
                    to_s(left, line.baseline),
                    to_s(right, line.baseline + 0.5 * lay.em),
                );
                let r = cut.map_or(r, |c| r.intersect(c));
                if r.is_positive() {
                    self.shapes.push(Shape::rect_filled(r, 0.0, col));
                }
                self.stats.frame_lines += 1;
                self.stats.clip_frame_lines += clip.is_some() as usize;
                continue;
            }
            let lay_line = |px: f32| {
                let fmt = text_format(font, px, col, self.bold_family, doc_family.clone());
                self.p
                    .layout_job(egui::text::LayoutJob::simple_format(text.to_string(), fmt))
            };
            let mut galley = lay_line(em_px);
            let want = self.v.len(mil(line.width));
            let got = galley.size().x;
            if got > 0.0 && (got - want).abs() > 0.5 {
                galley = lay_line(em_px * want / got);
            }
            let Some((gx, gy)) = galley.rows.first().and_then(|r| {
                r.row
                    .glyphs
                    .first()
                    .map(|g| (r.pos.x + g.pos.x, r.pos.y + g.pos.y))
            }) else {
                continue;
            };
            let pos = to_s(line.x0, line.baseline) - egui::vec2(gx, gy);
            match cut {
                None => self.shapes.push(TextShape::new(pos, galley, col).into()),
                // an output (Smart PDF) keeps the line as text and clips it with the frame rectangle (spec §2:
                // `q … re W n … Q` per line that needs it), never as a glyph-atlas mesh the PDF cannot write
                Some(c) if crate::palette::in_output() => {
                    self.shapes.push(Shape::Callback(egui::PaintCallback {
                        rect: c,
                        callback: std::sync::Arc::new(OutputClip {
                            clip: c,
                            shape: TextShape::new(pos, galley, col).into(),
                        }),
                    }));
                }
                Some(c) => {
                    let tex = self.p.ctx().fonts(|f| f.font_image_size());
                    let m = clipped_text_mesh(&galley, pos, c, tex);
                    if !m.is_empty() {
                        self.shapes.push(Shape::mesh(m));
                    }
                }
            }
            self.stats.frame_lines += 1;
            self.stats.clip_frame_lines += clip.is_some() as usize;
        }
    }
    fn arc(&mut self, c: Point, rx: Coord, ry: Coord, a0: f64, a1: f64, stroke: Stroke) {
        let mut sweep = (a1 - a0).rem_euclid(360.0);
        if sweep == 0.0 {
            sweep = 360.0;
        }
        let n = ((sweep / 6.0).ceil() as usize).max(4);
        let pts: Vec<Point> = (0..=n)
            .map(|k| {
                let t = (a0 + sweep * k as f64 / n as f64).to_radians();
                Point::new(
                    c.x + (rx as f64 * t.cos()) as Coord,
                    c.y + (ry as f64 * t.sin()) as Coord,
                )
            })
            .collect();
        self.poly(&pts, false, stroke, None);
    }
}

fn bbox(o: &SchObject) -> WRect {
    let mut r = WRect::new(o.location, o.location);
    if let Some(c) = o.corner {
        r.include(c);
    }
    for p in &o.points {
        r.include(*p);
    }
    let e = o.radius.max(o.radius2).max(o.pin_length).max(mil(100.0));
    r.inflate(e)
}

/// Longest text an object draws, in world units (conservative: every glyph counted as one font height wide,
/// plus one height). Texts extend from their anchor in any direction (justification + 90° steps).
fn text_extent(sheet: &Sheet, o: &SchObject) -> Coord {
    let chars = |t: &str| t.split("~1").map(|l| l.chars().count()).max().unwrap_or(0);
    let n = chars(&o.text).max(chars(&o.name));
    if n == 0 {
        return 0;
    }
    let size = sheet
        .font(o.font_id)
        .map(|f| f.size)
        .unwrap_or(10)
        .max(sheet.font(1).map(|f| f.size).unwrap_or(10)) as Coord
        * mil(10.0);
    (n as Coord + 1) * size
}

/// How a sheet entry is drawn for its side (0 left, 1 right, 2 top, 3 bottom): the unit direction from the
/// symbol's edge into the symbol, and the orientation (0 along X, 1 upwards) and justification of its name.
pub fn entry_layout(side: i32) -> (Point, u8, u8) {
    crate::sheet_entry::layout(side)
}

/// The world box that contains everything `sheet_shapes` draws for `o` – used to cull objects outside the view.
/// Never cull by the anchor alone: a text reaches far from its anchor, and a sheet entry is drawn on its owner
/// sheet symbol (its own location is not used). Owner click-test #3 (2026-10-31): zoomed in, entries and texts
/// whose anchor left the view vanished.
fn cull_box(sheet: &Sheet, o: &SchObject) -> WRect {
    let mut r = bbox(o);
    if o.kind == SchKind::SheetEntry {
        if let Some(sym) = o.owner.and_then(|s| sheet.get(s)) {
            r = bbox(sym);
        }
    }
    if o.kind == SchKind::Port {
        r.include(o.location + Point::new(o.radius, o.radius));
    }
    if o.kind == SchKind::ParameterSet {
        // the label starts beside the circle, so its extent is added to this box below
        let reach = mil(crate::directive::REACH_MIL);
        r.include(o.location + Point::new(reach, reach));
        r.include(o.location - Point::new(reach, reach));
    }
    if kind_class(o.kind) == KindClass::Unsupported {
        // the placeholder text (font 1) starts beside the anchor
        r.include(unsupported_anchor(o));
        let size = sheet.font(1).map(|f| f.size).unwrap_or(10) as Coord * mil(10.0);
        r = r.inflate((unsupported_label(o.kind).chars().count() as Coord + 2) * size);
    }
    r.inflate(text_extent(sheet, o))
}

/// Paint `sheet` with the view; returns what was drawn.
pub fn paint_sheet(painter: &Painter, view: &View, sheet: &Sheet) -> PaintStats {
    let (shapes, stats) = sheet_shapes(painter, view, sheet);
    painter.extend(shapes);
    stats
}

/// The shapes `paint_sheet` draws (screen space of `view`), without drawing them – also used for vector PDF export
/// ([`crate::sheet_pdf`]). `painter` is needed for text layout only.
pub fn sheet_shapes(painter: &Painter, view: &View, sheet: &Sheet) -> (Vec<Shape>, PaintStats) {
    // a few screen points of margin: strokes and anti-aliasing reach past an object's geometric box
    let margin = (8.0 / view.scale.max(1e-12)) as Coord;
    sheet_shapes_culled_by(painter, view, sheet, Some(view.visible().inflate(margin)))
}

/// [`sheet_shapes`] with an explicit cull rectangle (`None` = draw every object). Tests compare both to prove that
/// culling never drops something that reaches into the view.
pub fn sheet_shapes_culled_by(
    painter: &Painter,
    view: &View,
    sheet: &Sheet,
    vis: Option<WRect>,
) -> (Vec<Shape>, PaintStats) {
    shapes_of(painter, view, sheet, vis, true, None)
}

/// The shapes of `sheet`'s objects only – no canvas, paper or border (QUEUE Q-015, P-schematic-0182): the part floating
/// on the cursor during Place › Part is a small temporary sheet drawn over the document with this.
pub fn object_shapes(painter: &Painter, view: &View, sheet: &Sheet) -> (Vec<Shape>, PaintStats) {
    shapes_of(painter, view, sheet, None, false, None)
}

/// Is `o` a text the reference draws after all other children of its component (RefEDA "Kind 9", 2026-11-22: the
/// Designator and the Comment parameter come on top of the body, pins and images whatever their record order)?
fn drawn_after_siblings(sheet: &Sheet, o: &SchObject) -> bool {
    let text = o.kind == SchKind::Designator
        || (o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"));
    text && o
        .owner
        .and_then(|w| sheet.get(w))
        .is_some_and(|c| c.kind == SchKind::Component)
}

/// Paint order of `sheet.objects` (indices): record order, except that a component's Designator and Comment move to
/// just after the last record owned by that component (measured, RefEDA "Kind 9"). Everything else keeps its record
/// order – images, body graphics and pins included.
pub fn draw_order(sheet: &Sheet) -> Vec<usize> {
    let n = sheet.objects.len();
    if !sheet.objects.iter().any(|o| drawn_after_siblings(sheet, o)) {
        return (0..n).collect();
    }
    // last record index of each owner's direct children
    let mut last = vec![usize::MAX; n];
    for (i, o) in sheet.objects.iter().enumerate() {
        if let Some(w) = o.owner {
            if let Some(slot) = last.get_mut(w.0 as usize) {
                *slot = i;
            }
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut pending: Vec<(usize, usize)> = Vec::new(); // (owner index, object index)
    for (i, o) in sheet.objects.iter().enumerate() {
        if drawn_after_siblings(sheet, o) {
            pending.push((o.owner.map_or(usize::MAX, |w| w.0 as usize), i));
        } else {
            order.push(i);
        }
        if let Some(w) = o.owner.map(|w| w.0 as usize) {
            if last.get(w) == Some(&i) && pending.iter().any(|p| p.0 == w) {
                order.extend(pending.iter().filter(|p| p.0 == w).map(|p| p.1));
                pending.retain(|p| p.0 != w);
            }
        }
    }
    order.extend(pending.into_iter().map(|p| p.1));
    order
}

fn shapes_of(
    painter: &Painter,
    view: &View,
    sheet: &Sheet,
    vis: Option<WRect>,
    paper: bool,
    mut trace: Option<&mut Vec<(SchId, bool)>>,
) -> (Vec<Shape>, PaintStats) {
    let all = WRect::new(
        Point::new(Coord::MIN / 4, Coord::MIN / 4),
        Point::new(Coord::MAX / 4, Coord::MAX / 4),
    );
    let mut cx = Ctx {
        p: painter,
        v: view,
        shapes: Vec::with_capacity(sheet.objects.len() * 2),
        stats: PaintStats::default(),
        sheet,
        vis: vis.unwrap_or(all),
        bold_family: painter.ctx().fonts(|f| {
            f.definitions()
                .families
                .contains_key(&egui::FontFamily::Name(BOLD_FAMILY.into()))
        }),
        doc_families: crate::sheet_fonts::bound(painter.ctx()),
        wire_segments: None,
    };
    // sheet background + border
    let brand = crate::palette::brand();
    if paper {
        let bg = if brand {
            crate::palette::SCH_SHEET
        } else if sheet.area_color == 0 {
            Color32::from_rgb(255, 252, 248)
        } else {
            color(sheet.area_color)
        };
        // around the paper: the brand canvas grey (owner 2026-11-07 – the only brand colour on a document canvas); in
        // outputs the page is the paper itself
        if !crate::palette::in_output() {
            cx.shapes
                .push(Shape::rect_filled(view.screen, 0.0, crate::palette::SCH_BG));
        }
        let r = egui::Rect::from_two_pos(
            view.to_screen(Point::ORIGIN),
            view.to_screen(Point::new(sheet.width, sheet.height)),
        );
        cx.shapes.push(Shape::rect_filled(r, 0.0, bg));
        if sheet.border {
            cx.shapes.push(Shape::rect_stroke(
                r,
                0.0,
                Stroke::new(
                    1.0,
                    if brand {
                        crate::palette::SCH_FRAME
                    } else {
                        Color32::BLACK
                    },
                ),
                egui::StrokeKind::Inside,
            ));
            border_zones(&mut cx, r, brand);
        }
        standard_title_block(&mut cx, brand);
    }
    let comp_color = if brand {
        crate::palette::SCH_PIN
    } else {
        Color32::from_rgb(0, 0, 128)
    };
    // the object being painted and the shape count before it (for the inventory's trace; an arm may `continue`)
    let mut painting: Option<(SchId, usize)> = None;
    for o in draw_order(sheet).into_iter().map(|i| &sheet.objects[i]) {
        if let (Some((id, n)), Some(t)) = (painting.take(), trace.as_deref_mut()) {
            t.push((id, cx.shapes.len() > n));
        }
        if o.deleted || o.kind.is_non_graphical() || !sheet.child_visible(o) {
            continue;
        }
        if !cull_box(sheet, o).intersects(&cx.vis) {
            cx.stats.culled += 1;
            continue;
        }
        cx.stats.objects += 1;
        painting = Some((o.id, cx.shapes.len()));
        let st = cx.stroke(o);
        match o.kind {
            SchKind::Wire => {
                let s = Stroke::new(view.len(mil(10.0)).max(1.0), ink(o, false));
                cx.poly(&o.points, false, s, None);
            }
            SchKind::Bus => {
                let s = Stroke::new(view.len(mil(30.0)).max(2.0), ink(o, false));
                cx.poly(&o.points, false, s, None);
            }
            SchKind::Polyline => cx.styled(o, &o.points, st),
            SchKind::Polygon => {
                let fill = o.solid.then(|| ink(o, true));
                cx.poly(&o.points, true, st, fill);
            }
            SchKind::Bezier => {
                let mut pts = Vec::new();
                for seg in o.points.windows(4).step_by(3) {
                    for k in 0..=16 {
                        let t = k as f64 / 16.0;
                        let u = 1.0 - t;
                        let f = |a: Coord, b: Coord, c: Coord, d: Coord| {
                            (u * u * u * a as f64
                                + 3.0 * u * u * t * b as f64
                                + 3.0 * u * t * t * c as f64
                                + t * t * t * d as f64) as Coord
                        };
                        pts.push(Point::new(
                            f(seg[0].x, seg[1].x, seg[2].x, seg[3].x),
                            f(seg[0].y, seg[1].y, seg[2].y, seg[3].y),
                        ));
                    }
                }
                cx.poly(&pts, false, st, None);
            }
            SchKind::Line => {
                if let Some(c) = o.corner {
                    cx.styled(o, &[o.location, c], st);
                }
            }
            SchKind::Rectangle | SchKind::RoundRect | SchKind::Image => {
                if let Some(c) = o.corner {
                    let pts = [
                        o.location,
                        Point::new(c.x, o.location.y),
                        c,
                        Point::new(o.location.x, c.y),
                    ];
                    // tester issue #4: an embedded image (logo) is drawn from its texture when the UI registered
                    // one for the record's FileName; otherwise only its frame. Q-228 (RefEDA "Kind 9"): exactly in
                    // the Location / Corner box, alpha honoured (no background box), no smoothing; the draw order is
                    // the record order (children of a part included) – this loop walks the file order
                    let tex = (o.kind == SchKind::Image)
                        .then(|| image_texture(o.props.get("FileName").unwrap_or("")))
                        .flatten();
                    if let Some(tex) = tex {
                        let r =
                            egui::Rect::from_two_pos(view.to_screen(o.location), view.to_screen(c));
                        cx.shapes.push(Shape::image(
                            tex,
                            r,
                            egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        ));
                        cx.stats.images += 1;
                    } else {
                        let fill = (o.solid && o.kind != SchKind::Image).then(|| ink(o, true));
                        cx.poly(&pts, true, st, fill);
                    }
                }
            }
            // Compile Mask directive (Q-092): an active mask is a translucent area with its border (width = Border /
            // LineWidth, Q-133); a collapsed
            // (disabled) one only its small corner triangle
            SchKind::CompileMask => {
                if let Some(c) = o.corner {
                    let lo = Point::new(o.location.x.min(c.x), o.location.y.min(c.y));
                    let hi = Point::new(o.location.x.max(c.x), o.location.y.max(c.y));
                    let edge = ink(o, false);
                    if compile_mask_active(o) {
                        let a = ink(o, true);
                        let fill = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 90);
                        let pts = [lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y)];
                        // Properties › Border (key LineWidth, Q-133): Medium is visibly thicker in RefEDA
                        cx.poly(&pts, true, st, Some(fill));
                    }
                    let t = mil(60.0);
                    let tl = Point::new(lo.x, hi.y);
                    cx.poly(
                        &[tl, tl + Point::new(t, 0), tl + Point::new(0, -t)],
                        true,
                        Stroke::new(1.0, edge),
                        Some(edge),
                    );
                }
            }
            SchKind::Ellipse => {
                let ry = if o.radius2 > 0 { o.radius2 } else { o.radius };
                // a solid ellipse is filled with its AreaColor (like rectangles / polygons)
                let pts: Vec<Point> = (0..60)
                    .map(|k| {
                        let t = (k as f64 * 6.0).to_radians();
                        Point::new(
                            o.location.x + (o.radius as f64 * t.cos()) as Coord,
                            o.location.y + (ry as f64 * t.sin()) as Coord,
                        )
                    })
                    .collect();
                cx.poly(&pts, true, st, o.solid.then(|| ink(o, true)));
            }
            SchKind::Arc => cx.arc(
                o.location,
                o.radius,
                o.radius,
                o.start_angle,
                o.end_angle,
                st,
            ),
            SchKind::EllipticalArc => {
                let ry = if o.radius2 > 0 { o.radius2 } else { o.radius };
                cx.arc(o.location, o.radius, ry, o.start_angle, o.end_angle, st)
            }
            SchKind::Junction => {
                let c = view.to_screen(o.location);
                cx.shapes.push(Shape::circle_filled(
                    c,
                    view.len(mil(20.0)).max(1.5),
                    ink(o, false),
                ));
            }
            SchKind::NoErc => {
                // the measured glyph of its Symbol (QUEUE Q-228, crate::noerc)
                let look = crate::noerc::look(o);
                let c = ink(o, false);
                let thin = Stroke::new(1.0, c);
                let thick = Stroke::new(view.len(mil(crate::noerc::THICK_PEN_MIL)).max(1.0), c);
                if let Some(f) = &look.fill {
                    let q: Vec<Pos2> = f.iter().map(|p| view.to_screen(*p)).collect();
                    cx.shapes.push(Shape::convex_polygon(q, c, Stroke::NONE));
                }
                for s in &look.strokes {
                    cx.poly(&s.pts, s.closed, if s.thick { thick } else { thin }, None);
                }
                cx.stats.no_erc_symbols[look.symbol.index()] += 1;
            }
            SchKind::ParameterSet => {
                // directive: the measured look of its Style / differential pair (QUEUE Q-228, crate::directive);
                // its visible parameters are drawn as texts by their own arm
                let look = crate::directive::look(sheet, o);
                let c = ink(o, false);
                let (r, g, b) = crate::directive::SHADOW_RGB;
                let pale = Color32::from_rgb(r, g, b);
                let pen = view.len(mil(10.0)).max(1.0);
                for s in &look.strokes {
                    let col = if s.shadow { pale } else { c };
                    let st = Stroke::new(if s.thick { pen } else { 1.0 }, col);
                    cx.poly(&s.pts, s.closed, st, None);
                }
                if let Some(i) = look.info_at {
                    cx.text(i, "i", 1, 0, 4, c);
                }
                if let Some((p, just)) = look.label {
                    cx.text(p, &o.name, 1, 0, just, c);
                }
                cx.stats.directive_styles[look.style.index()] += 1;
            }
            SchKind::Pin => {
                if o.hidden {
                    continue;
                }
                // pin line and texts: black in the reference look (measured, crate::pinsym), the palette colour in ours
                let (line_col, text_col) = if brand {
                    (comp_color, crate::palette::SCH_TXT)
                } else {
                    (Color32::BLACK, Color32::BLACK)
                };
                let s = Stroke::new(view.len(mil(10.0)).max(1.0), line_col);
                cx.poly(&[o.location, o.pin_end()], false, s, None);
                // direction symbol of Input / I/O / Output on top of the pin line (QUEUE Q-228, crate::pinsym)
                if let Some(d) = crate::pinsym::PinDirection::of(o) {
                    let (fill, edge) = if brand {
                        (crate::palette::SCH_FILL, comp_color)
                    } else {
                        (Color32::from_rgb(0xF8, 0xFC, 0xFF), Color32::BLACK)
                    };
                    for t in crate::pinsym::triangles(o) {
                        cx.poly(&t, true, Stroke::new(1.0, edge), Some(fill));
                    }
                    cx.stats.pin_direction_symbols[d.index()] += 1;
                }
                // designator outside / name inside the body, each placed on its measured baseline point
                // (crate::pinsym::labels) with the galley's own baseline – the face's ascent at the measured em, not an
                // assumed 0.8 × size (QUEUE Q-229 ph4)
                let (des, nam) = crate::pinsym::labels(o);
                if o.show_designator {
                    cx.text_on_baseline(
                        des.baseline,
                        &o.text,
                        1,
                        des.orient,
                        des.right_aligned,
                        text_col,
                    );
                }
                if o.show_name {
                    let name = o.name.replace('\\', "");
                    cx.text_on_baseline(
                        nam.baseline,
                        &name,
                        1,
                        nam.orient,
                        nam.right_aligned,
                        text_col,
                    );
                }
            }
            SchKind::NetLabel => {
                // backslashes negate: bars instead of the marks (QUEUE Q-338, crate::net_label)
                let shown = crate::net_label::NetLabelText::of(&o.text);
                let (n, c) = (cx.shapes.len(), ink(o, false));
                cx.text(o.location, &shown.text, o.font_id, o.orientation, 0, c);
                if let Some(t) = cx.shapes.get(n) {
                    let bars = crate::net_label::bars(sheet, o.font_id, &shown, t, view, c);
                    cx.stats.negation_bars += bars.len();
                    cx.shapes.extend(bars);
                }
            }
            SchKind::Label | SchKind::SheetName | SchKind::SheetFileName => {
                if !o.hidden {
                    let (shown, state, from_project) = special_string_source(sheet, &o.text);
                    if from_project {
                        cx.stats.special_from_project += 1;
                    }
                    match state {
                        Special::Resolved => cx.stats.special_resolved += 1,
                        Special::Unresolved => cx.stats.special_unresolved += 1,
                        Special::Plain => {}
                    }
                    let (shown, n) = mention_text_counted(&shown);
                    let shown = shown.into_owned();
                    cx.stats.mentions += n;
                    cx.record_text(o.location, &shown, o, ink(o, false))
                }
            }
            SchKind::Designator | SchKind::Parameter => {
                if !o.hidden {
                    // a part of a multi-part component shows its part letter (U3A, U3B – P-schematic-0170)
                    let shown = sheet.designator_shown(o);
                    if o.kind == SchKind::Designator && shown.len() != o.text.len() {
                        cx.stats.part_suffixes[tr_model::sch::part_suffix_style().index()] += 1;
                    }
                    if o.kind == SchKind::Parameter && shown.len() != o.text.len() {
                        cx.stats.param_names += 1;
                    }
                    cx.record_text(o.location, &shown, o, ink(o, false))
                }
            }
            // stored as a power port, with a look of its own (QUEUE Q-400, crate::off_sheet)
            SchKind::PowerPort if o.is_off_sheet_connector() => {
                let c = ink(o, false);
                let pen = view.len(mil(crate::off_sheet::PEN_MIL)).max(1.0);
                for l in crate::off_sheet::segments(o) {
                    cx.poly(&l, false, Stroke::new(pen, c), None);
                }
                if let Some(n) = crate::off_sheet::name_place(sheet, o) {
                    let how = TextAnchor::Baseline(n.align);
                    let k = cx.shapes.len();
                    cx.text_anchored(n.at, &n.shown.text, n.font_id, 0, how, c);
                    if let Some(t) = cx.shapes.get(k) {
                        let bars = crate::net_label::bars(sheet, n.font_id, &n.shown, t, view, c);
                        cx.stats.negation_bars += bars.len();
                        cx.shapes.extend(bars);
                    }
                }
                cx.stats.off_sheet_connectors += 1;
            }
            SchKind::PowerPort => {
                // the symbol of the port's Style (QUEUE Q-056: 11 styles, crate::power)
                let s = Stroke::new(view.len(mil(10.0)).max(1.0), ink(o, false));
                let g = crate::power::glyph(o.style);
                let at = |q: (f64, f64)| {
                    let (x, y) = crate::power::to_world(o.orientation, q);
                    o.location + Point::new(x, y)
                };
                for st in &g.strokes {
                    let pts: Vec<Point> = st.pts.iter().map(|q| at(*q)).collect();
                    cx.poly(&pts, st.closed, s, st.filled.then(|| ink(o, false)));
                }
                let k = if (0..=10).contains(&o.style) {
                    o.style as usize
                } else {
                    crate::power::STYLE_BAR as usize
                };
                cx.stats.power_styles[k] += 1;
                let tp = at((g.text_u + 30.0, 0.0));
                let just = match o.orientation & 3 {
                    0 => 3,
                    2 => 5,
                    1 => 1,
                    _ => 7,
                };
                cx.text(tp, &o.text, o.font_id, 0, just, ink(o, false));
            }
            // a single-point port (an imported hierarchical label): the plain box around its name, as before
            SchKind::Port if o.props.flag("SinglePoint") => {
                let (dx, dy) = if o.style >= 4 { (0, 1) } else { (1, 0) };
                let w = if o.radius > 0 { o.radius } else { mil(500.0) };
                let h = if o.radius2 > 0 { o.radius2 } else { mil(100.0) } / 2;
                let a = o.location;
                let b = a + Point::new(dx * w, dy * w);
                let (nx, ny) = (-dy * h, dx * h);
                let pts = [
                    a + Point::new(nx, ny),
                    b + Point::new(nx, ny),
                    b - Point::new(nx, ny),
                    a - Point::new(nx, ny),
                ];
                cx.poly(
                    &pts,
                    true,
                    Stroke::new(1.0, ink(o, false)),
                    Some(ink(o, true)),
                );
                let mid = Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
                cx.text(
                    mid,
                    &o.name,
                    o.font_id,
                    if dy != 0 { 1 } else { 0 },
                    4,
                    text_ink(o),
                );
            }
            SchKind::Port => {
                // shape from the I/O type and the wired end, name by Alignment (QUEUE Q-228; measured looks:
                // crate::port)
                let wires = cx
                    .wire_segments
                    .get_or_insert_with(|| crate::port::wire_segments(sheet));
                let wired = crate::port::wired_ends(o, wires);
                // a harness type gives the measured harness look (QUEUE Q-230, crate::harness)
                let look = if crate::harness::harness_port(o) && !crate::palette::brand() {
                    let (look, shadow) = crate::harness::port_look(o);
                    let c = crate::sheet_entry::HARNESS_COLOURS;
                    let rgb = |i: usize| color(crate::harness::file_colour(c[i]));
                    cx.poly(&shadow, true, Stroke::new(1.0, rgb(3)), Some(rgb(2)));
                    cx.poly(&look.outline, true, Stroke::new(1.0, rgb(1)), Some(rgb(0)));
                    cx.stats.harness_ports += 1;
                    look
                } else {
                    let look = crate::port::look(o, wired);
                    cx.poly(
                        &look.outline,
                        true,
                        Stroke::new(1.0, ink(o, false)),
                        Some(ink(o, true)),
                    );
                    look
                };
                cx.stats.ports += 1;
                cx.stats.port_tips += look.tips.0 as usize + look.tips.1 as usize;
                cx.text(
                    look.text_at,
                    &o.name,
                    o.font_id,
                    look.text_orient,
                    look.text_just,
                    text_ink(o),
                );
            }
            SchKind::SheetSymbol => {
                if let Some(c) = o.corner {
                    let pts = [
                        o.location,
                        Point::new(c.x, o.location.y),
                        c,
                        Point::new(o.location.x, c.y),
                    ];
                    // filled with the record's AreaColor when IsSolid (all 37 corpus symbols: T, light green)
                    cx.poly(
                        &pts,
                        true,
                        Stroke::new(1.5, ink(o, false)),
                        o.solid.then(|| ink(o, true)),
                    );
                }
            }
            SchKind::SheetEntry => {
                if let Some(at) = crate::pick::sheet_entry_point(sheet, o) {
                    // the measured look inside the symbol from its edge: body by I/O type and arrow kind, name 50 mil
                    // after the body (QUEUE Q-228 phase 3; crate::sheet_entry)
                    let look = crate::sheet_entry::look(o, at);
                    cx.stats.sheet_entries += 1;
                    cx.stats.sheet_entry_tips += look.tips.0 as usize + look.tips.1 as usize;
                    cx.stats.sheet_entry_kinds[look.kind.index()] += 1;
                    let (fill, line) = if look.harness && !crate::palette::brand() {
                        cx.stats.harness_entries += 1;
                        let c = crate::sheet_entry::HARNESS_COLOURS;
                        if let Some(s) = &look.shadow {
                            cx.pieces(
                                s,
                                Stroke::new(1.0, Color32::from_rgb(c[3][0], c[3][1], c[3][2])),
                                Color32::from_rgb(c[2][0], c[2][1], c[2][2]),
                            );
                        }
                        (
                            Color32::from_rgb(c[0][0], c[0][1], c[0][2]),
                            Color32::from_rgb(c[1][0], c[1][1], c[1][2]),
                        )
                    } else {
                        cx.stats.harness_entries += look.harness as usize;
                        (ink(o, true), ink(o, false))
                    };
                    cx.pieces(&look.body, Stroke::new(1.0, line), fill);
                    let font = o
                        .props
                        .get_i64("TextFontID")
                        .unwrap_or(1)
                        .clamp(1, u16::MAX as i64) as u16;
                    cx.text(
                        look.text_at,
                        &o.name,
                        font,
                        look.text_orient,
                        look.text_just,
                        text_ink(o),
                    );
                }
            }
            SchKind::TextFrame => {
                if let Some(c) = o.corner {
                    let pts = [
                        o.location,
                        Point::new(c.x, o.location.y),
                        c,
                        Point::new(o.location.x, c.y),
                    ];
                    let fill = o.solid.then(|| ink(o, true));
                    let stroke = if o.props.flag("ShowBorder") {
                        st
                    } else {
                        Stroke::NONE
                    };
                    cx.poly(&pts, true, stroke, fill);
                    // QUEUE Q-229: the lines come from the layout in sheet units (same breaks at every zoom), the
                    // frame clips them geometrically (tester issue #3: text overflowed its frame)
                    let (shown, n) = mention_text_counted(&o.text);
                    cx.stats.mentions += n;
                    cx.text_frame(o, &shown, text_ink(o));
                }
            }
            SchKind::BusEntry => {
                if let Some(c) = o.corner {
                    cx.poly(
                        &[o.location, c],
                        false,
                        Stroke::new(view.len(mil(10.0)).max(1.0), ink(o, false)),
                        None,
                    );
                }
            }
            // a kind without a look of its own: the visible placeholder, never nothing (QUEUE Q-227)
            SchKind::Piechart | SchKind::Other(_) => cx.unsupported(o),
            // drawn by its children (pins, body graphics, designator, parameters)
            SchKind::Component => {}
            // no graphics by design – skipped above (`SchKind::is_non_graphical`)
            SchKind::Sheet
            | SchKind::Template
            | SchKind::ImplementationList
            | SchKind::Implementation
            | SchKind::ImplMapList
            | SchKind::ImplMap
            | SchKind::ImplParamList => {}
        }
    }
    if let (Some((id, n)), Some(t)) = (painting.take(), trace) {
        t.push((id, cx.shapes.len() > n));
    }
    // the file's second record list: harness connectors, entries, types, signal harnesses (QUEUE Q-230)
    cx.additional();
    (cx.shapes, cx.stats)
}

/// What the painter does with an object kind (QUEUE Q-227). No `_` arm: a new [`SchKind`] must be classed here and
/// in the painter's own match before the crate compiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindClass {
    /// The painter has a look for it.
    Painted,
    /// No graphics of its own by design; the text says why.
    Container(&'static str),
    /// No look yet: drawn as the placeholder `unsupported: record <n>`.
    Unsupported,
}

pub fn kind_class(kind: SchKind) -> KindClass {
    use SchKind::*;
    match kind {
        Pin | Label | Bezier | Polyline | Polygon | Ellipse | RoundRect | EllipticalArc | Arc
        | Line | Rectangle | SheetSymbol | SheetEntry | PowerPort | Port | NoErc | NetLabel
        | Bus | Wire | TextFrame | Junction | Image | SheetName | SheetFileName | Designator
        | BusEntry | Parameter | ParameterSet | CompileMask => KindClass::Painted,
        Component => KindClass::Container("drawn by its children"),
        Sheet => KindClass::Container("the sheet itself: paper, border and zones"),
        Template => KindClass::Container("its graphics are separate records it owns"),
        ImplementationList | Implementation | ImplMapList | ImplMap | ImplParamList => {
            KindClass::Container("model link, no graphics")
        }
        Piechart | Other(_) => KindClass::Unsupported,
    }
}

/// The text of the placeholder drawn for an object the painter has no look for: the stored record number, never a
/// guessed name.
pub fn unsupported_label(kind: SchKind) -> String {
    format!("unsupported: record {}", kind.record())
}

/// Where the placeholder of an unsupported object sits: its first vertex, else its stored location.
pub fn unsupported_anchor(o: &SchObject) -> Point {
    o.points.first().copied().unwrap_or(o.location)
}

/// Is `o` an unsupported object whose owner is unsupported too? Then the owner's placeholder stands for it (the parts
/// of one unsupported object do not pile up as separate placeholders).
fn covered_by_owner(sheet: &Sheet, o: &SchObject) -> bool {
    o.owner
        .and_then(|w| sheet.get(w))
        .is_some_and(|w| kind_class(w.kind) == KindClass::Unsupported)
}

/// One verdict per stored object (QUEUE Q-227).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Verdict {
    /// At least one shape.
    Drawn,
    /// Shown as `unsupported: record <n>` (its own placeholder or its unsupported owner's).
    Placeholder,
    /// A kind without graphics of its own ([`KindClass::Container`]).
    Container,
    /// The file hides it: hidden flag, another part / display mode of its component, an empty text, deleted.
    Hidden,
    /// Nothing was drawn and nothing says why – the failure the inventory exists to find.
    Silent,
}

/// Counts of one record number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InventoryRow {
    pub record: u32,
    pub drawn: usize,
    pub placeholder: usize,
    pub container: usize,
    pub hidden: usize,
    pub silent: usize,
}

/// What became of every object of a sheet when it is painted whole (QUEUE Q-227).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    /// One row per record number present, ascending.
    pub rows: Vec<InventoryRow>,
    /// The objects with the verdict [`Verdict::Silent`].
    pub silent_ids: Vec<SchId>,
    /// Every object with its verdict, in file order.
    pub verdicts: Vec<(SchId, Verdict)>,
}

impl Inventory {
    pub fn silent(&self) -> usize {
        self.rows.iter().map(|r| r.silent).sum()
    }
    pub fn placeholders(&self) -> usize {
        self.rows.iter().map(|r| r.placeholder).sum()
    }
    pub fn objects(&self) -> usize {
        self.verdicts.len()
    }
    /// The record numbers shown as placeholders with their object counts, ascending.
    pub fn placeholder_records(&self) -> Vec<(u32, usize)> {
        self.rows
            .iter()
            .filter(|r| r.placeholder > 0)
            .map(|r| (r.record, r.placeholder))
            .collect()
    }
    /// The first object (file order) shown as a placeholder.
    pub fn first_placeholder(&self) -> Option<SchId> {
        self.verdicts
            .iter()
            .find(|(_, v)| *v == Verdict::Placeholder)
            .map(|(i, _)| *i)
    }
    pub fn verdict(&self, id: SchId) -> Option<Verdict> {
        self.verdicts
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, v)| *v)
    }
}

/// Does the file itself say that `o` shows nothing? (hidden flag of the kinds that have one; a text object without
/// text; a text whose special string names a value that is empty – e.g. a title-block field `=DrawnBy` of a sheet
/// whose document parameter DrawnBy has no value)
fn file_hides(sheet: &Sheet, o: &SchObject) -> bool {
    use SchKind::*;
    match o.kind {
        Pin => o.hidden,
        Label | SheetName | SheetFileName => {
            o.hidden || o.text.is_empty() || {
                let (shown, state) = special_string_state(sheet, &o.text);
                state == Special::Resolved && shown.is_empty()
            }
        }
        Designator | Parameter => o.hidden || o.text.is_empty(),
        NetLabel => o.text.is_empty(),
        _ => false,
    }
}

/// The inventory of `sheet`: the whole sheet is painted by the canvas painter itself (no culling, a scale at which
/// every text of 1 pt and more is laid out) and every stored object gets one [`Verdict`].
pub fn inventory(painter: &Painter, sheet: &Sheet) -> Inventory {
    inventory_with_stats(painter, sheet, None).0
}

/// [`inventory`] together with the [`PaintStats`] of that whole-sheet paint. `undrawn` is a TEST HOOK of the gate
/// itself: the objects of that record number are judged as if the painter had drawn nothing for them, so a test can
/// prove that a silent kind is reported (the painter and the picture are not changed by it).
pub fn inventory_with_stats(
    painter: &Painter,
    sheet: &Sheet,
    undrawn: Option<u32>,
) -> (Inventory, PaintStats) {
    // 0.25 screen points per mil: a 1 pt sheet font (10 mil) is 2.5 points high – above the painter's 2 point cut
    let scale = 0.25 / mil(1.0) as f64;
    let view = View {
        scale,
        center: (sheet.width as f64 / 2.0, sheet.height as f64 / 2.0),
        screen: egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(
                (sheet.width as f64 * scale) as f32,
                (sheet.height as f64 * scale) as f32,
            ),
        ),
    };
    let mut trace = Vec::with_capacity(sheet.objects.len());
    let (_, stats) = shapes_of(painter, &view, sheet, None, true, Some(&mut trace));
    let drew: std::collections::HashMap<SchId, bool> = trace.into_iter().collect();
    let mut inv = Inventory::default();
    let mut rows: std::collections::BTreeMap<u32, InventoryRow> = Default::default();
    for o in &sheet.objects {
        let forced = undrawn == Some(o.kind.record());
        let drawn = !forced && drew.get(&o.id).copied().unwrap_or(false);
        let class = kind_class(o.kind);
        let v = if o.deleted {
            Verdict::Hidden
        } else if matches!(class, KindClass::Container(_)) {
            Verdict::Container
        } else if !sheet.child_visible(o) {
            Verdict::Hidden
        } else if class == KindClass::Unsupported {
            if drawn || (!forced && covered_by_owner(sheet, o)) {
                Verdict::Placeholder
            } else {
                Verdict::Silent
            }
        } else if drawn {
            Verdict::Drawn
        } else if file_hides(sheet, o) {
            Verdict::Hidden
        } else {
            Verdict::Silent
        };
        let record = o.kind.record();
        let row = rows.entry(record).or_insert(InventoryRow {
            record,
            ..Default::default()
        });
        match v {
            Verdict::Drawn => row.drawn += 1,
            Verdict::Placeholder => row.placeholder += 1,
            Verdict::Container => row.container += 1,
            Verdict::Hidden => row.hidden += 1,
            Verdict::Silent => {
                row.silent += 1;
                inv.silent_ids.push(o.id);
            }
        }
        inv.verdicts.push((o.id, v));
    }
    // the second list (QUEUE Q-230): rows only – its objects are not addressable by `SchId` among the sheet's own
    for o in sheet.additional.iter().filter(|o| !o.deleted) {
        let record = o.kind.record();
        let row = rows.entry(record).or_insert(InventoryRow {
            record,
            ..Default::default()
        });
        let entry_ok = o.kind != SchKind::Other(crate::harness::ENTRY)
            || crate::harness::owner(sheet, o).is_some();
        if crate::harness::is_harness(o) && entry_ok {
            row.drawn += 1;
        } else {
            row.placeholder += 1;
        }
    }
    inv.rows = rows.into_values().collect();
    (inv, stats)
}

/// [`inventory_with_stats`] without a window: the sheet is painted through a bare [`egui::Context`] of its own (the
/// built-in fonts; two passes, so the texts are laid out with loaded fonts). For the Messages warning at open and the
/// headless `--render-inventory`.
pub fn inventory_headless(sheet: &Sheet, undrawn: Option<u32>) -> (Inventory, PaintStats) {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            HEADLESS.with(|h| h.set(self.0));
        }
    }
    let _reset = Reset(HEADLESS.with(|h| h.replace(true)));
    let ctx = egui::Context::default();
    let mut out = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            out = Some(inventory_with_stats(&painter, sheet, undrawn));
        });
        // nothing is shown: the font atlas of this context is never uploaded anywhere
        full.textures_delta.clear();
    }
    out.unwrap_or_default()
}

/// Does `sheet` hold an object that is shown as a placeholder? A plain scan (no painting) – the cheap question
/// asked at every document open before the inventory itself is made.
pub fn has_unsupported(sheet: &Sheet) -> bool {
    sheet
        .objects
        .iter()
        .any(|o| !o.deleted && kind_class(o.kind) == KindClass::Unsupported)
        || sheet
            .additional
            .iter()
            .any(|o| !o.deleted && !crate::harness::is_harness(o))
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    /// Tester issue #3: object mentions show the wire's net name / the component's designator, never the raw token.
    #[test]
    fn mentions_show_net_name_and_designator() {
        set_mentions(
            [("WIREAAAA", "NET_A"), ("PARTBBBB", "U7")]
                .into_iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        );
        assert_eq!(
            mention_text("@{\"Id\":\"SHEETAAA\\WIREAAAA\",\"ObjectType\":1}~1note text"),
            "NET_A~1note text"
        );
        assert_eq!(
            mention_text("see @{\"Id\":\"SHEETBBB\\PARTBBBB\",\"ObjectType\":2} and @{\"Id\":\"A\\NOPE\",\"ObjectType\":2}."),
            "see U7 and ."
        );
        assert_eq!(mention_text("plain text"), "plain text");
        assert_eq!(
            mention_text_counted("a @{\"Id\":\"S\\WIREAAAA\",\"ObjectType\":1} b @{\"Id\":\"S\\NOPE\",\"ObjectType\":1}").1,
            1,
            "only resolved mentions are counted"
        );
    }
}

#[cfg(test)]
mod special_string_tests {
    use super::*;
    use tr_model::sch::{Props, SchId};

    fn sheet_with(objs: Vec<SchObject>) -> Sheet {
        Sheet {
            file_name: "Power.SchDoc".into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects: objs,
            header: Props::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }

    /// QUEUE Q-241 (CI desktop 45023400395): the headless inventory never counts mentions resolved by the names an
    /// open document set process-wide – the same sheet gives the same stats whatever another thread set meanwhile,
    /// and the painter outside it still resolves them.
    #[test]
    fn the_headless_inventory_ignores_the_mention_names_of_open_documents() {
        let mut label = SchObject::new(SchId(1), SchKind::Label);
        label.text = "see @{\"Id\":\"SHEETQ\\WIREAAAA\",\"ObjectType\":1}".into();
        let s = sheet_with(vec![label]);
        let (_, before) = inventory_headless(&s, None);
        // the very map of `mentions_show_net_name_and_designator`, so the two tests never race on different names
        set_mentions(
            [("WIREAAAA", "NET_A"), ("PARTBBBB", "U7")]
                .into_iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        );
        let (_, after) = inventory_headless(&s, None);
        assert_eq!(after.mentions, 0, "no project names in the headless report");
        assert_eq!(after, before);
        assert_eq!(mention_text(&s.objects[0].text), "see NET_A");
    }

    /// Tester issue #4: a title-block text "=Title" shows the sheet parameter's value; a part's own parameter of the
    /// same name does not count; unknown names and plain texts stay as written.
    #[test]
    fn title_block_special_strings_show_the_sheet_parameters() {
        let mut head = SchObject::new(SchId(0), SchKind::Sheet);
        head.text = String::new();
        let mut title = SchObject::new(SchId(1), SchKind::Parameter);
        title.name = "Title".into();
        title.text = "Power supply".into();
        let comp = SchObject::new(SchId(2), SchKind::Component);
        let mut comp_rev = SchObject::new(SchId(3), SchKind::Parameter);
        comp_rev.name = "Revision".into();
        comp_rev.text = "part-level".into();
        comp_rev.owner = Some(SchId(2));
        let mut rev = SchObject::new(SchId(4), SchKind::Parameter);
        rev.name = "Revision".into();
        rev.text = "B".into();
        rev.owner = Some(SchId(0));
        let s = sheet_with(vec![head, title, comp, comp_rev, rev]);
        assert_eq!(special_string(&s, "=Title"), "Power supply");
        assert_eq!(special_string(&s, "=title"), "Power supply");
        assert_eq!(special_string(&s, "=Revision"), "B");
        assert_eq!(special_string(&s, "=DocumentName"), "Power.SchDoc");
        assert_eq!(special_string(&s, "=Unknown"), "=Unknown");
        assert_eq!(special_string(&s, "Plain = text"), "Plain = text");
        assert_eq!(special_string(&s, "="), "=");
    }

    /// Q-240 (RefEDA Kind 8, D112_titleblock): document parameter with a value > project parameter > document `*`;
    /// `=Date` is the parameter, not a system date; names are case-insensitive; doc + project operands mix.
    #[test]
    fn parameter_precedence_document_value_then_project_then_asterisk() {
        let param = |id: u32, n: &str, v: &str| {
            let mut p = SchObject::new(SchId(id), SchKind::Parameter);
            p.name = n.into();
            p.text = v.into();
            p
        };
        let s = sheet_with(vec![
            param(1, "Title", "DOC_TITLE"),
            param(2, "Both", "DOC_BOTH"),
            param(3, "CheckedBy", "*"),
            param(4, "Date", "*"),
            param(5, "ApprovedBy", "*"),
            param(6, "DocOnly", "DOC_ONLY"),
        ]);
        set_project_parameters(vec![
            ("ProjOnly".into(), "PRJ_ONLY".into()),
            ("Both".into(), "PRJ_BOTH".into()),
            ("CheckedBy".into(), "PRJ_CHECKED".into()),
            ("Date".into(), "PRJ_DATE".into()),
        ]);
        let got: Vec<String> = [
            "=Title",
            "=Both",
            "=CheckedBy",
            "=Date",
            "=ApprovedBy",
            "=ProjOnly",
            "=DocOnly",
            "=checkedby",
            "=ProjOnly+'/'+DocOnly",
        ]
        .iter()
        .map(|t| special_string(&s, t).into_owned())
        .collect();
        set_project_parameters(Vec::new());
        assert_eq!(
            got,
            [
                "DOC_TITLE",
                "DOC_BOTH",
                "PRJ_CHECKED",
                "PRJ_DATE",
                "*",
                "PRJ_ONLY",
                "DOC_ONLY",
                "PRJ_CHECKED",
                "PRJ_ONLY/DOC_ONLY",
            ]
        );
    }

    /// Q-240: the Standard block is drawn only on the measured A4 form; other forms get the placeholder; the File
    /// field abbreviates like RefEDA (`C:\Users\..\Sheet2.SchDoc`).
    #[test]
    fn standard_title_block_form_and_file_field() {
        let mut head = SchObject::new(SchId(0), SchKind::Sheet);
        head.props.set("TitleBlockOn", "T".to_string());
        head.props.set("SheetStyle", "0".to_string());
        let mut s = sheet_with(vec![head]);
        s.border = true;
        assert_eq!(title_block(&s), TitleBlock::StandardA4);
        s.objects[0].props.set("SheetStyle", "1".to_string());
        assert_eq!(title_block(&s), TitleBlock::Unmeasured);
        s.objects[0].props.set("SheetStyle", "0".to_string());
        s.objects[0]
            .props
            .set("DocumentBorderStyle", "1".to_string());
        assert_eq!(title_block(&s), TitleBlock::Unmeasured);
        s.objects[0].props.set("TitleBlockOn", "F".to_string());
        assert_eq!(title_block(&s), TitleBlock::Off);
        s.file_name = "Sheet2.SchDoc".into();
        assert_eq!(title_block_file(&s), "Sheet2.SchDoc");
        set_document_paths(vec![r"C:\Users\Owner\Projects\T\Sheet2.SchDoc".into()]);
        let f = title_block_file(&s);
        set_document_paths(Vec::new());
        assert_eq!(f, r"C:\Users\..\Sheet2.SchDoc");
        // painted: the A4 block once, the other forms as the placeholder
        s.objects[0].props.set("TitleBlockOn", "T");
        s.objects[0].props.set("DocumentBorderStyle", "0");
        let (_, st) = inventory_headless(&s, None);
        assert_eq!((st.title_block, st.title_block_placeholder), (1, 0));
        s.objects[0].props.set("SheetStyle", "2");
        let (_, st) = inventory_headless(&s, None);
        assert_eq!((st.title_block, st.title_block_placeholder), (0, 1));
    }

    /// Q-231 (owner click-through 2026-11-21 §6): a title-block expression shows its value; an expression that
    /// cannot be evaluated is shown as written behind the visible marker, never a guess.
    #[test]
    fn title_block_expressions_show_their_value_or_a_marker() {
        let mut a = SchObject::new(SchId(1), SchKind::Parameter);
        a.name = "PartA".into();
        a.text = "TR".into();
        let mut b = SchObject::new(SchId(2), SchKind::Parameter);
        b.name = "PartB".into();
        b.text = "7".into();
        let s = sheet_with(vec![a, b]);
        assert_eq!(
            special_string_state(&s, "=PartA+'-'+PartB"),
            (
                std::borrow::Cow::Owned("TR-7".to_string()),
                Special::Resolved
            )
        );
        assert_eq!(
            special_string(&s, "=Copy(DocumentName,1,Length(DocumentName)-7)"),
            "Power"
        );
        assert_eq!(
            special_string_state(&s, "=PartA+'-'+DrawnBy"),
            (
                std::borrow::Cow::Owned("[?] =PartA+'-'+DrawnBy".to_string()),
                Special::Unresolved
            )
        );
        assert_eq!(special_string(&s, "=PartA+'"), "[?] =PartA+'");
        assert_eq!(
            special_string_state(&s, "=Unknown"),
            (std::borrow::Cow::Borrowed("=Unknown"), Special::Plain)
        );
    }
}

/// Is a Compile Mask active (not collapsed)? Same reading as `tr_conn::mask::is_active` (`Collapsed=T`, the key
/// only when true – MEASURED, Q-133); tr-render does not depend on tr-conn.
pub fn compile_mask_active(o: &SchObject) -> bool {
    !o.props
        .get("Collapsed")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("T"))
}
