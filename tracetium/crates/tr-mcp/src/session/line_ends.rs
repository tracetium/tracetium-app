//! The end shapes of a drawn line (QUEUE Q-404): the arguments of draw_line and what get_sheet lists.
use super::{ToolError, DRAW_WIDTHS};
use serde_json::{json, Map, Value};
use tr_model::sch::SchObject;

/// Names of the line end shapes by stored value.
const LINE_ENDS: [&str; 7] = [
    "none",
    "arrow",
    "solid_arrow",
    "tail",
    "solid_tail",
    "circle",
    "square",
];

/// The value of the word argument `key` in `names`; `None` = not given.
pub(super) fn word(args: &Value, key: &str, names: &[&str]) -> Result<Option<usize>, ToolError> {
    let Some(w) = args.get(key).and_then(Value::as_str) else {
        return Ok(None);
    };
    let i = names.iter().position(|n| n.eq_ignore_ascii_case(w));
    i.map(Some).ok_or_else(|| {
        ToolError::new(
            "invalid",
            format!("{key} {w:?} is not one of {}", names.join(", ")),
        )
    })
}

/// The keys of the end shapes a draw_line call asks for, as the reference stores them (0 = no key).
pub(super) fn keys(args: &Value) -> Result<Vec<(&'static str, usize)>, ToolError> {
    let start = word(args, "start_shape", &LINE_ENDS)?.unwrap_or(0);
    let end = word(args, "end_shape", &LINE_ENDS)?.unwrap_or(0);
    let size = word(args, "shape_size", &DRAW_WIDTHS)?;
    if size.is_some() && start == 0 && end == 0 {
        return Err(ToolError::new(
            "invalid",
            "shape_size needs a start_shape or an end_shape",
        ));
    }
    let mut keys = vec![
        ("StartLineShape", start),
        ("EndLineShape", end),
        ("LineShapeSize", size.unwrap_or(0)),
    ];
    keys.retain(|k| k.1 != 0);
    Ok(keys)
}

/// The end shapes of `o` in its description; nothing for a line without them.
pub(super) fn describe(o: &SchObject, m: &mut Map<String, Value>) {
    let ends = tr_render::line_ends::stored(o);
    for (key, end) in ["start_shape", "end_shape"].into_iter().zip(ends) {
        if let Some(e) = end {
            m.insert(key.into(), json!(LINE_ENDS[e as usize]));
            let size = usize::from(tr_render::line_ends::size(o));
            m.insert("shape_size".into(), json!(DRAW_WIDTHS[size]));
        }
    }
}
