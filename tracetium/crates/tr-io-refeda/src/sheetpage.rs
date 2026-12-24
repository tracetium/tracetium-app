//! Page options of a SchDoc sheet record (QUEUE Q-347, Q-306): size, border, reference zones and title block. The keys
//! are the ones measured in RefEDA 26.10.1: `SheetStyle` (absent = A4), `UseCustomSheet=T` with `CustomX` / `CustomY`
//! in 10 mil units and no `SheetStyle`, `BorderOn`, `TitleBlockOn` and `DocumentBorderStyle=1` (ANSI); a switched-off flag
//! has no key. `ReferenceZonesOn` is the exception: `T` hides the zones (Q-428).
use tr_model::sch::{Props, SchObject, Sheet, MAX_PAGE_UNITS, STANDARD_SHEET_ZONES};
use tr_model::units::{mil, Coord};

/// Most columns and rows of reference zones a sheet can have (the same limits as [`Sheet::zone_layout`]).
pub const MAX_ZONES: (u32, u32) = (64, 26);

/// Size, zones and margin of a custom sheet. The file stores lengths in whole steps of 10 mil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomPage {
    pub width: Coord,
    pub height: Coord,
    pub x_zones: u32,
    pub y_zones: u32,
    pub margin: Coord,
}

impl CustomPage {
    /// The page as the file can store it: lengths rounded to 10 mil. `Err` = why there is no such page.
    pub fn checked(self) -> Result<CustomPage, String> {
        let p = CustomPage {
            width: units(self.width).saturating_mul(mil(10.0)),
            height: units(self.height).saturating_mul(mil(10.0)),
            margin: units(self.margin).saturating_mul(mil(10.0)),
            ..self
        };
        if p.width <= 0 || p.height <= 0 {
            // a damaged file can hold both as 0, and one field cannot mend the other: name the way out
            return Err(
                "width and height must be at least 10mil; Sheet Size A4, then Custom, resets both"
                    .into(),
            );
        }
        if units(p.width.max(p.height)) > MAX_PAGE_UNITS {
            return Err(format!(
                "width and height must be at most {}mil",
                MAX_PAGE_UNITS * 10
            ));
        }
        // before rounding: a few mil below 0 must not pass as 0
        if self.margin < 0 {
            return Err("must not be below 0".into());
        }
        if p.margin >= p.width.min(p.height) / 2 {
            return Err("the margin must be less than half of the width and height".into());
        }
        let zones = |n: u32, max: u32| (1..=max).contains(&n);
        if !zones(p.x_zones, MAX_ZONES.0) || !zones(p.y_zones, MAX_ZONES.1) {
            return Err(format!(
                "use 1 to {} X zones and 1 to {} Y zones",
                MAX_ZONES.0, MAX_ZONES.1
            ));
        }
        Ok(p)
    }
}

/// A length in the 10 mil units of the sheet record, rounded.
fn units(v: Coord) -> i64 {
    let u = mil(10.0);
    v.saturating_add(u / 2).div_euclid(u)
}

/// Look of the title block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockStyle {
    Standard,
    Ansi,
}

/// What the sheet record says about the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPage {
    /// Index in [`STANDARD_SHEET_ZONES`]; `None` = custom size.
    pub style: Option<usize>,
    /// Size, zones and margin in use, whichever kind the sheet is.
    pub page: CustomPage,
    pub border: bool,
    /// Reference zones switched on; they show with and without the border.
    pub zones: bool,
    pub title_block: bool,
    pub block_style: BlockStyle,
    /// `TemplateFileName`, when the sheet has a template.
    pub template: Option<String>,
}

/// Page options of a sheet read from a SchDoc; `None` for a sheet of another format (it has no such record).
pub fn sheet_page(sheet: &Sheet) -> Option<SheetPage> {
    sheet.header.get("HEADER")?;
    let o = sheet.objects.first()?;
    if o.kind != tr_model::sch::SchKind::Sheet {
        return None;
    }
    let p = &o.props;
    let (x_zones, y_zones, margin) = sheet.zone_layout();
    let style = (!p.flag("UseCustomSheet")).then(|| {
        let n = usize::try_from(p.get_i64("SheetStyle").unwrap_or(0)).unwrap_or(0);
        if n < STANDARD_SHEET_ZONES.len() {
            n
        } else {
            0
        }
    });
    Some(SheetPage {
        style,
        page: CustomPage {
            width: sheet.width,
            height: sheet.height,
            x_zones,
            y_zones,
            margin,
        },
        border: p.flag("BorderOn"),
        zones: !p.flag("ReferenceZonesOn"),
        title_block: p.flag("TitleBlockOn"),
        block_style: if p.get_i64("DocumentBorderStyle") == Some(1) {
            BlockStyle::Ansi
        } else {
            BlockStyle::Standard
        },
        template: p
            .get("TemplateFileName")
            .filter(|t| !t.trim().is_empty())
            .map(str::to_string),
    })
}

fn set_flag(p: &mut Props, key: &str, on: bool) {
    if on {
        p.set(key, "T");
    } else {
        p.remove(key);
    }
}

/// Give the sheet a standard size (index in [`STANDARD_SHEET_ZONES`]). The stored custom size stays for later.
pub fn set_standard_size(sheet_record: &mut SchObject, style: usize) {
    let p = &mut sheet_record.props;
    p.remove("UseCustomSheet");
    if style == 0 {
        p.remove("SheetStyle");
    } else {
        p.set("SheetStyle", style.to_string());
    }
}

/// Give the sheet a custom size; `Err` leaves it as it is.
pub fn set_custom_size(sheet_record: &mut SchObject, page: CustomPage) -> Result<(), String> {
    let c = page.checked()?;
    let p = &mut sheet_record.props;
    p.remove("SheetStyle");
    p.set("UseCustomSheet", "T");
    p.set("CustomX", units(c.width).to_string());
    p.set("CustomY", units(c.height).to_string());
    p.set("CustomXZones", c.x_zones.to_string());
    p.set("CustomYZones", c.y_zones.to_string());
    p.set("CustomMarginWidth", units(c.margin).to_string());
    Ok(())
}

/// Draw the sheet border or not. The zones have their own switch ([`set_zones`]).
pub fn set_border(sheet_record: &mut SchObject, on: bool) {
    set_flag(&mut sheet_record.props, "BorderOn", on);
}

/// Show or hide the reference zones (the key is inverted in the file).
pub fn set_zones(sheet_record: &mut SchObject, on: bool) {
    set_flag(&mut sheet_record.props, "ReferenceZonesOn", !on);
}

/// Show the title block or not; its style stays.
pub fn set_title_block(sheet_record: &mut SchObject, on: bool) {
    set_flag(&mut sheet_record.props, "TitleBlockOn", on);
}

/// Choose the look of the title block, also while it is hidden.
pub fn set_block_style(sheet_record: &mut SchObject, style: BlockStyle) {
    let p = &mut sheet_record.props;
    match style {
        BlockStyle::Standard => p.remove("DocumentBorderStyle"),
        BlockStyle::Ansi => p.set("DocumentBorderStyle", "1"),
    }
}
