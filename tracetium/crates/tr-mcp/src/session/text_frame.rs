//! The `set_text_frame` tool (Properties of a text frame: border, colours, fill, wrapping, alignment) and the style
//! fields get_sheet shows for a text frame – in their own module (code_guidelines G23).

use super::*;

/// The names of the four border widths, as Properties lists them.
const WIDTHS: [&str; 4] = ["smallest", "small", "medium", "large"];
/// Alignment as stored (`Alignment` absent / 0 = centre, 1 = left, 2 = right).
const ALIGN: [&str; 3] = ["center", "left", "right"];

/// A stored BGR colour (0x00BBGGRR) as #RRGGBB.
pub(super) fn hex(bgr: u32) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        bgr & 0xff,
        (bgr >> 8) & 0xff,
        (bgr >> 16) & 0xff
    )
}

/// #RRGGBB (or RRGGBB) as the stored BGR colour.
fn parse(key: &str, v: &Value) -> Result<Option<u32>, ToolError> {
    let Some(v) = v.get(key) else {
        return Ok(None);
    };
    let t = v.as_str().unwrap_or_default();
    let h = t.strip_prefix('#').unwrap_or(t);
    let rgb = (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(h, 16).ok())
        .flatten()
        .ok_or_else(|| ToolError::new("invalid", format!("{key} {v} is not #RRGGBB")))?;
    Ok(Some(
        (rgb >> 16) & 0xff | (rgb & 0xff00) | (rgb & 0xff) << 16,
    ))
}

fn text_color(o: &SchObject) -> u32 {
    o.props.get_i64("TextColor").unwrap_or(0) as u32
}

/// The style of a text frame as get_sheet lists it (the rows of its Properties).
pub(super) fn style(o: &SchObject, m: &mut Map<String, Value>) {
    if o.kind != SchKind::TextFrame {
        return;
    }
    m.insert("border".into(), json!(o.props.flag("ShowBorder")));
    m.insert("border_color".into(), json!(hex(o.color)));
    m.insert(
        "border_width".into(),
        json!(WIDTHS[usize::from(o.line_width.min(3))]),
    );
    m.insert("filled".into(), json!(o.solid));
    m.insert("fill_color".into(), json!(hex(o.area_color)));
    m.insert("text_color".into(), json!(hex(text_color(o))));
    let a = o.props.get_i64("Alignment").unwrap_or(0).clamp(0, 2) as usize;
    m.insert("alignment".into(), json!(ALIGN[a]));
    m.insert("word_wrap".into(), json!(o.props.flag("WordWrap")));
    m.insert("clip_to_area".into(), json!(o.props.flag("ClipToRect")));
}

/// A colour key as the reference stores it: black (0) is left out like every zero value (no RefEDA file holds
/// `Color=0` / `TextColor=0` on a text frame, see `schdoc::new::text_frame`).
fn set_colour(x: &mut SchObject, key: &str, c: u32) {
    if c == 0 {
        x.props.remove(key);
    } else {
        x.props.set(key, c.to_string());
    }
}

/// A Yes / No box of the Properties (stored as `T` or left out).
fn set_flag(x: &mut SchObject, key: &str, on: bool) {
    if on {
        x.props.set(key, "T".to_string());
    } else {
        x.props.remove(key);
    }
}

/// The Properties rows a call names; None = left as it is.
#[derive(Default)]
struct Style {
    border: Option<bool>,
    border_color: Option<u32>,
    width: Option<u8>,
    filled: Option<bool>,
    fill_color: Option<u32>,
    text_color: Option<u32>,
    align: Option<usize>,
    wrap: Option<bool>,
    clip: Option<bool>,
}

impl Style {
    fn from_args(args: &Value) -> Result<Style, ToolError> {
        let flag = |k: &str| args.get(k).and_then(Value::as_bool);
        let width = match args.get("border_width").and_then(Value::as_str) {
            None => None,
            Some(w) => Some(WIDTHS.iter().position(|n| *n == w).ok_or_else(|| {
                ToolError::new(
                    "invalid",
                    format!("border_width {w:?} is not one of {WIDTHS:?}"),
                )
            })? as u8),
        };
        let align = match args.get("alignment").and_then(Value::as_str) {
            None => None,
            Some(a) => Some(ALIGN.iter().position(|n| *n == a).ok_or_else(|| {
                ToolError::new(
                    "invalid",
                    format!("alignment {a:?} is not one of {ALIGN:?}"),
                )
            })?),
        };
        let border_color = parse("border_color", args)?;
        // a border colour or width asked for on a frame without a border: the border is shown (the colour would
        // otherwise change nothing in the picture) unless the call says border false
        let border = flag("border").or((border_color.is_some() || width.is_some()).then_some(true));
        Ok(Style {
            border,
            border_color,
            width,
            filled: flag("filled"),
            fill_color: parse("fill_color", args)?,
            text_color: parse("text_color", args)?,
            align,
            wrap: flag("word_wrap"),
            clip: flag("clip_to_area"),
        })
    }

    fn is_empty(&self) -> bool {
        self.border.is_none()
            && self.fill_color.is_none()
            && self.text_color.is_none()
            && self.filled.is_none()
            && self.wrap.is_none()
            && self.clip.is_none()
            && self.align.is_none()
    }

    /// The rows as the Properties panel writes them (field and record key together).
    fn apply(&self, x: &mut SchObject) {
        if let Some(b) = self.border {
            set_flag(x, "ShowBorder", b);
        }
        if let Some(c) = self.border_color {
            x.color = c;
            set_colour(x, "Color", c);
        }
        if let Some(w) = self.width {
            x.line_width = w;
        }
        if let Some(f) = self.filled {
            set_flag(x, "IsSolid", f);
            x.solid = f;
        }
        if let Some(c) = self.fill_color {
            x.area_color = c;
            set_colour(x, "AreaColor", c);
        }
        if let Some(c) = self.text_color {
            set_colour(x, "TextColor", c);
        }
        if let Some(a) = self.align {
            if a == 0 {
                x.props.remove("Alignment");
            } else {
                x.props.set("Alignment", a.to_string());
            }
        }
        if let Some(w) = self.wrap {
            set_flag(x, "WordWrap", w);
        }
        if let Some(c) = self.clip {
            set_flag(x, "ClipToRect", c);
        }
    }
}

/// Place › Text Frame with the Properties of the call. Unlike the canvas tool the frame is NOT filled unless
/// `filled` is true: a frame an assistant places over a drawing must not hide the objects under it. One undo step.
pub(super) fn place_text_frame(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let typed = args["text"].as_str().unwrap_or_default();
    if typed.contains('|') {
        return Err(ToolError::new("invalid", "text contains |"));
    }
    if typed.trim().is_empty() {
        return Err(ToolError::new("invalid", "text is empty"));
    }
    let mut style = Style::from_args(args)?;
    style.filled = style.filled.or(Some(false));
    let text = tr_ui::place::stored_text(typed, true);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let a = sheet_point(&ed.sheet, &args["from"], "from")?;
    let c = sheet_point(&ed.sheet, &args["to"], "to")?;
    let id =
        tr_ui::place::text_frame_with(ed, a, c, &text, |o| style.apply(o)).ok_or_else(|| {
            ToolError::new(
                "invalid",
                "from and to share an x or a y – a text frame is a rectangle with an area",
            )
            .hint("give two opposite corners")
        })?;
    placed(app, &doc, id, "text frame")
}

/// Properties of one or more text frames: the rows the panel shows, changed together in one undo step.
pub(super) fn set_text_frame(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let style = Style::from_args(args)?;
    if style.is_empty() {
        return Err(ToolError::new(
            "invalid",
            "Name at least one of border, border_color, border_width, filled, fill_color, text_color, \
             alignment, word_wrap, clip_to_area",
        ));
    }
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    // every id must be a whole number of the sheet: one that is not (8.0, 1e30, 2^32) is refused before
    // anything changes, so the call never edits only part of the frames it names
    let mut wanted: Vec<u64> = Vec::new();
    for v in args["ids"].as_array().into_iter().flatten() {
        let i = v
            .as_u64()
            .filter(|i| u32::try_from(*i).is_ok())
            .ok_or_else(|| {
                ToolError::new(
                    "invalid",
                    format!("ids holds {v}, which is not an object id"),
                )
                .hint("ids are whole numbers from get_sheet or the placement tools")
            })?;
        if !wanted.contains(&i) {
            wanted.push(i);
        }
    }
    let ids = sheet_ids(&ed.sheet, &wanted)?;
    if ids.is_empty() {
        return Err(ToolError::new("invalid", "ids is empty"));
    }
    for id in &ids {
        let o = ed.sheet.get(*id).ok_or_else(|| failed("object vanished"))?;
        if o.kind != SchKind::TextFrame {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "Object {} is a {} – these are the properties of a text frame (kind TextFrame)",
                    id.0,
                    sch_kind(o.kind)
                ),
            )
            .hint("get_sheet with kinds [\"TextFrame\"] gives the ids of the text frames"));
        }
    }
    let before: Vec<Value> = ids
        .iter()
        .filter_map(|id| ed.sheet.get(*id))
        .map(|o| {
            let mut m = Map::new();
            self::style(o, &mut m);
            Value::Object(m)
        })
        .collect();
    ed.modify_many(&ids, "Change Text Frame", |x| style.apply(x));
    let objects: Vec<Value> = ids
        .iter()
        .filter_map(|id| ed.sheet.get(*id))
        .map(|o| sch_object(&ed.sheet, o))
        .collect();
    let changed = objects.iter().zip(&before).any(|(o, b)| {
        b.as_object()
            .is_some_and(|b| b.iter().any(|(k, v)| o[k] != *v))
    });
    let undo = if changed {
        ed.undo_label().map(str::to_string)
    } else {
        None
    };
    ok(
        format!(
            "{doc}: {} text frame(s) {} (undo: {})",
            ids.len(),
            if changed {
                "changed"
            } else {
                "already had these properties – nothing changed"
            },
            undo.as_deref().unwrap_or("none")
        ),
        json!({"document": doc, "ids": ids.iter().map(|i| i.0).collect::<Vec<_>>(), "objects": objects,
            "before": before, "changed": changed, "undo": undo,
            "modified": if changed { vec![doc.clone()] } else { vec![] }}),
    )
}
