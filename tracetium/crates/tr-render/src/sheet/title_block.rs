//! The title block of a sheet (sheet record key `TitleBlockOn`; QUEUE Q-240, Q-306): the Standard and the ANSI block as
//! measured in RefEDA 26.10.1 (geometry of its PDF output, ±5 mil). A block has one size on every sheet and stands in
//! the lower right corner of the zone margin.
use super::{frame_ink, Ctx, UNSUPPORTED_INK};
use egui::{Shape, Stroke};
use tr_model::sch::{Sheet, STANDARD_SHEET_ZONES};
use tr_model::units::{mil, Point};

/// Which title block a sheet shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBlock {
    /// `TitleBlockOn` is not `T` (an absent key counts as off; a new sheet stores `T`).
    Off,
    /// The Standard block (`DocumentBorderStyle` 0 or absent).
    Standard,
    /// The ANSI block (`DocumentBorderStyle=1`).
    Ansi,
    /// On, on a sheet form whose block was never measured (see [`title_block`]): drawn as the visible placeholder
    /// [`TITLE_BLOCK_PLACEHOLDER`] (D-112: never an invented shape, never dropped).
    Unmeasured,
}

/// The placeholder text of a title block on a sheet form without a measured look.
pub const TITLE_BLOCK_PLACEHOLDER: &str = "unsupported: standard title block";

/// Sheet styles (indexes in [`STANDARD_SHEET_ZONES`]) without a measured block: OrCAD B, C and D.
const UNMEASURED_STYLES: std::ops::RangeInclusive<usize> = 14..=16;

/// The sheet style whose name the size field shows; None for a number that names no style.
fn sheet_style(sheet: &Sheet) -> Option<usize> {
    let p = &sheet.objects.first()?.props;
    usize::try_from(p.get_i64("SheetStyle").unwrap_or(0))
        .ok()
        .filter(|i| *i < STANDARD_SHEET_ZONES.len())
}

/// Which title block `sheet` shows. Never measured, so [`TitleBlock::Unmeasured`]: OrCAD B to D, an unknown style and a
/// custom size that also stores a `SheetStyle`. OrCAD A was measured with the Standard and OrCAD E with the ANSI block;
/// the other pair of each is taken as the same, as on every size measured with both.
pub fn title_block(sheet: &Sheet) -> TitleBlock {
    let Some(p) = sheet.objects.first().map(|o| &o.props) else {
        return TitleBlock::Off;
    };
    if !p.flag("TitleBlockOn") {
        return TitleBlock::Off;
    }
    let block = match p.get_i64("DocumentBorderStyle").unwrap_or(0) {
        0 => TitleBlock::Standard,
        1 => TitleBlock::Ansi,
        _ => return TitleBlock::Unmeasured,
    };
    match sheet_style(sheet) {
        Some(0) => block,
        Some(i) if !p.flag("UseCustomSheet") && !UNMEASURED_STYLES.contains(&i) => block,
        _ => TitleBlock::Unmeasured,
    }
}

/// Lower right corner of the title block: the corner of the zone margin, or of the sheet when the zones are off
/// (measured, Q-428). The border makes no difference (measured, Q-306).
fn block_corner(sheet: &Sheet) -> Point {
    let hidden = |o: &tr_model::sch::SchObject| o.props.flag("ReferenceZonesOn");
    let m = if sheet.objects.first().is_some_and(hidden) {
        0
    } else {
        sheet.zone_layout().2
    };
    Point::new(sheet.width - m, m)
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

/// What a block draws: hairlines, captions and the size value in the sheet's font 1 (Times New Roman 10 on a new sheet),
/// black. Offsets in mil from its bottom-left corner; texts by their first glyph origin on the baseline. The right and
/// bottom edge belong to the frame and are missing without it.
struct Look {
    width: f64,
    lines: &'static [[f64; 4]],
    captions: &'static [(&'static str, f64, f64)],
    size_at: (f64, f64),
}

const STANDARD_HEIGHT: f64 = 800.0;

const STANDARD: Look = Look {
    width: 3500.0,
    lines: &[
        [0.0, 800.0, 3500.0, 800.0],
        [0.0, 500.0, 3500.0, 500.0],
        [0.0, 200.0, 3500.0, 200.0],
        [0.0, 100.0, 3500.0, 100.0],
        [0.0, 800.0, 0.0, 0.0],
        [2500.0, 500.0, 2500.0, 200.0],
        [500.0, 500.0, 500.0, 200.0],
        [2000.0, 200.0, 2000.0, 0.0],
    ],
    captions: &[
        ("Title", 47.7, 718.4),
        ("Size", 47.7, 418.9),
        ("Number", 550.3, 418.9),
        ("Revision", 2547.5, 418.9),
        ("Date:", 47.7, 119.4),
        ("Sheet   of", 2048.2, 119.4),
        ("File:", 47.7, 19.6),
        ("Drawn By:", 2048.2, 19.6),
    ],
    size_at: (97.6, 269.2),
};

/// The other filled fields of the Standard block (Title, Number, Revision, Sheet / of and Drawn By stay empty: the
/// block reads no parameters – measured with Title / DocumentNumber / Revision / DrawnBy set).
const DATE_AT: (f64, f64) = (500.4, 119.4);
const FILE_AT: (f64, f64) = (500.4, 19.6);

/// The ANSI block shows the size and nothing else: no date, no file, no parameter. It has no top line.
const ANSI: Look = Look {
    width: 4250.0,
    lines: &[
        [0.0, 0.0, 0.0, 1750.0],
        [0.0, 250.0, 4250.0, 250.0],
        [0.0, 630.0, 4250.0, 630.0],
        [0.0, 1250.0, 4250.0, 1250.0],
        [380.0, 250.0, 380.0, 630.0],
        [1490.0, 250.0, 1490.0, 630.0],
        [3890.0, 250.0, 3890.0, 630.0],
        [1000.0, 0.0, 1000.0, 250.0],
        [2500.0, 0.0, 2500.0, 250.0],
    ],
    captions: &[
        ("Size", 50.0, 550.0),
        ("FCSM No.", 430.0, 550.0),
        ("DWG No.", 1540.0, 550.0),
        ("Rev", 3940.0, 550.0),
        ("Scale", 50.0, 170.0),
        ("Sheet", 2550.0, 170.0),
    ],
    size_at: (50.0, 420.0),
};

/// Width and height of the Standard title block, mil.
pub const STANDARD_BLOCK_SIZE_MIL: (f64, f64) = (STANDARD.width, STANDARD_HEIGHT);

/// Bottom-left corner of the sheet's Standard title block; None when it shows none, the ANSI one or one that was never
/// measured.
pub fn standard_block_origin(sheet: &Sheet) -> Option<Point> {
    (title_block(sheet) == TitleBlock::Standard)
        .then(|| block_corner(sheet) + Point::mil(-STANDARD.width, 0.0))
}

/// Where the placeholder of an unmeasured title block sits (its square's centre): 2000 mil left of and 400 mil above
/// the frame corner – inside the area a block occupies (the Messages row jumps here).
pub fn title_block_placeholder_at(sheet: &Sheet) -> Point {
    block_corner(sheet) + Point::mil(-2000.0, 400.0)
}

/// The size value: the name of the sheet style, "Orcad A" for OrCAD A. A custom sheet shows "A4" (measured: it stores no
/// `SheetStyle`).
fn size_name(sheet: &Sheet) -> String {
    sheet_style(sheet)
        .map(|i| STANDARD_SHEET_ZONES[i].0.replace("OrCAD", "Orcad"))
        .unwrap_or_default()
}

/// Draw the sheet's title block, or the placeholder on a sheet form without a measured look.
pub(super) fn draw(cx: &mut Ctx<'_>, brand: bool) {
    let sheet = cx.sheet;
    let block = title_block(sheet);
    let look = match block {
        TitleBlock::Off => return,
        TitleBlock::Unmeasured => return placeholder(cx),
        TitleBlock::Standard => STANDARD,
        TitleBlock::Ansi => ANSI,
    };
    let col = frame_ink(brand);
    let o = block_corner(sheet) + Point::mil(-look.width, 0.0);
    let st = Stroke::new(1.0, col);
    for &[x0, y0, x1, y1] in look.lines {
        let seg = [
            cx.v.to_screen(o + Point::mil(x0, y0)),
            cx.v.to_screen(o + Point::mil(x1, y1)),
        ];
        cx.shapes.push(Shape::line_segment(seg, st));
    }
    let mut text = |s: &str, (x, y): (f64, f64)| {
        cx.text_on_baseline(o + Point::mil(x, y), s, 1, 0, false, col);
    };
    for &(s, x, y) in look.captions {
        text(s, (x, y));
    }
    text(&size_name(sheet), look.size_at);
    if block == TitleBlock::Standard {
        let date = TITLE_BLOCK_DATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        text(&date, DATE_AT);
        text(&title_block_file(sheet), FILE_AT);
    }
    cx.stats.title_block += 1;
}

fn placeholder(cx: &mut Ctx<'_>) {
    let at = title_block_placeholder_at(cx.sheet);
    let d = mil(20.0);
    cx.poly(
        &[
            at + Point::new(-d, -d),
            at + Point::new(d, -d),
            at + Point::new(d, d),
            at + Point::new(-d, d),
        ],
        true,
        Stroke::new(1.0, UNSUPPORTED_INK),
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
}
