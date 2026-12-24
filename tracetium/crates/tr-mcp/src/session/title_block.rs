//! The `fill_title_block` tool: ordinary free texts `=Title`, `=DocumentNumber`, … in the empty fields of the sheet's
//! Standard title block, as a sheet template holds them (QUEUE Q-403) – in its own module (code_guidelines G23).
//!
//! The block itself reads no parameters (measured, see `tr_render::sheet`), so its drawing stays as it is and the
//! sheet file gets nothing but texts.

use super::*;
use tr_model::sch::SchId;
use tr_model::Coord;
use tr_render::sheet::{special_string_state, standard_block_origin, title_block};
use tr_render::sheet::{Special, TitleBlock, DOC_PARAM_UNSET, STANDARD_BLOCK_SIZE_MIL};

/// One field of the block: the parameter it shows and where. Offsets in mil from the block's bottom-left corner.
struct Field {
    param: &'static str,
    /// Anchor of the text (`Justification` = `just`).
    at: (f64, f64),
    just: u8,
    /// The cell of the block the field is in: x0, y0, x1, y1.
    cell: [f64; 4],
}

const SHEET_CELL: [f64; 4] = [2000.0, 100.0, 3500.0, 200.0];

/// The cells are the measured lines of the block. The text positions were derived from the measured captions and the
/// values Size, Date and File, then confirmed on a saved sheet opened in the reference tool: every value stands in its
/// field within 3 mil of the point meant here. A text's anchor lies one descender (19.4 mil in Times New Roman 10)
/// below its baseline; everything is on the 10 mil grid.
/// - Title, Number, Revision: as Size "A4" sits under its caption – 50 mil right of it and 150 mil below;
/// - Drawn By: on the caption's baseline, 450 mil right of its start, as Date and File sit next to theirs;
/// - Sheet / of: on the caption's baseline, the number centred in the gap of "Sheet   of" (67 mil: one digit fits,
///   two digits touch the caption), the total one space after "of".
const FIELDS: [Field; 6] = [
    Field {
        param: "Title",
        at: (100.0, 550.0),
        just: 0,
        cell: [0.0, 500.0, 3500.0, 800.0],
    },
    Field {
        param: "DocumentNumber",
        at: (600.0, 250.0),
        just: 0,
        cell: [500.0, 200.0, 2500.0, 500.0],
    },
    Field {
        param: "Revision",
        at: (2600.0, 250.0),
        just: 0,
        cell: [2500.0, 200.0, 3500.0, 500.0],
    },
    Field {
        param: "SheetNumber",
        at: (2280.0, 100.0),
        just: 1,
        cell: SHEET_CELL,
    },
    Field {
        param: "SheetTotal",
        at: (2410.0, 100.0),
        just: 0,
        cell: SHEET_CELL,
    },
    Field {
        param: "DrawnBy",
        at: (2500.0, 0.0),
        just: 0,
        cell: [2000.0, 0.0, 3500.0, 100.0],
    },
];

/// Does the special string `text` (`=Title`, `=SheetNumber+'/'+SheetTotal`) name the parameter `param`?
fn names(text: &str, param: &str) -> bool {
    text.trim().strip_prefix('=').is_some_and(|expr| {
        // every second piece between quotes is a literal
        expr.split('\'').step_by(2).any(|code| {
            code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word.eq_ignore_ascii_case(param))
        })
    })
}

/// A visible text of the sheet or of its template (not of a part) with its place in the block.
struct BlockText {
    id: SchId,
    text: String,
    x: Coord,
    y: Coord,
}

fn inside(t: &BlockText, cell: [f64; 4]) -> bool {
    let low = Point::mil(cell[0], cell[1]);
    let high = Point::mil(cell[2], cell[3]);
    t.x >= low.x && t.x < high.x && t.y >= low.y && t.y < high.y
}

/// The texts anchored in the block whose bottom-left corner is `origin`.
fn block_texts(sheet: &Sheet, origin: Point) -> Vec<BlockText> {
    let (w, h) = STANDARD_BLOCK_SIZE_MIL;
    sheet
        .live()
        .filter(|o| matches!(o.kind, SchKind::Label | SchKind::TextFrame) && !o.hidden)
        .filter(|o| match o.owner.filter(|w| w.0 != 0) {
            None => true,
            Some(w) => sheet.get(w).is_some_and(|x| x.kind == SchKind::Template),
        })
        .map(|o| BlockText {
            id: o.id,
            text: o.text.clone(),
            x: o.location.x - origin.x,
            y: o.location.y - origin.y,
        })
        .filter(|t| inside(t, [0.0, 0.0, w, h]))
        .collect()
}

/// Place the special-string texts of the title-block fields that have none yet, as one undo step. A field that already
/// shows its parameter, or that holds another text, is left alone – so a repeated call changes nothing.
pub(super) fn fill_title_block(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let Some(origin) = standard_block_origin(&ed.sheet) else {
        let why = if title_block(&ed.sheet) == TitleBlock::Off {
            "shows no Standard title block – there is nothing to fill"
        } else {
            "has a title block whose field positions are not known: only the Standard block is supported, on \
             a standard sheet size or a custom one without a stored standard size"
        };
        return Err(ToolError::new("invalid", format!("{doc} {why}"))
            .hint("place_text puts a text such as =Title at a point you choose"));
    };
    let present = block_texts(&ed.sheet, origin);
    // per field: its status and the text it is about (None = the text to place)
    let plan: Vec<(&Field, &str, Option<SchId>)> = FIELDS
        .iter()
        .map(|f| {
            if let Some(t) = present.iter().find(|t| names(&t.text, f.param)) {
                return (f, "present", Some(t.id));
            }
            // the other field of the "Sheet   of" cell is no obstacle
            let foreign = present.iter().find(|t| {
                inside(t, f.cell)
                    && !FIELDS
                        .iter()
                        .any(|g| g.cell == f.cell && names(&t.text, g.param))
            });
            match foreign {
                Some(t) => (f, "occupied", Some(t.id)),
                None => (f, "placed", None),
            }
        })
        .collect();
    let added: Vec<SchObject> = plan
        .iter()
        .filter(|(_, _, id)| id.is_none())
        .map(|(f, _, _)| {
            let at = origin + Point::mil(f.at.0, f.at.1);
            let (mut o, _) = tr_ui::place::text_string_object(at, &format!("={}", f.param));
            if f.just != 0 {
                o.justification = f.just;
                o.props.set("Justification", f.just.to_string());
            }
            o
        })
        .collect();
    let new_ids = ed.change_and_add(Vec::new(), added, "Fill Title Block");
    let mut next = new_ids.iter().copied();
    let mut fields = Vec::new();
    let mut unset = Vec::new();
    let mut occupied = Vec::new();
    for (f, status, id) in plan {
        let id = id
            .or_else(|| next.next())
            .ok_or_else(|| failed(format!("the text ={} was not placed", f.param)))?;
        let o = ed.sheet.get(id).ok_or_else(|| failed("object vanished"))?;
        let mut m = Map::new();
        m.insert("field".into(), json!(f.param));
        m.insert("status".into(), json!(status));
        m.insert("id".into(), json!(id.0));
        m.insert("at".into(), pt_mil(o.location));
        m.insert("text".into(), json!(o.text));
        if status == "occupied" {
            occupied.push(f.param);
        } else {
            let own = format!("={}", f.param);
            let (value, state) = special_string_state(&ed.sheet, &own);
            let has_value = state == Special::Resolved && value != DOC_PARAM_UNSET;
            m.insert("value".into(), json!(has_value.then_some(value)));
            if !has_value {
                unset.push(f.param);
            }
        }
        fields.push(Value::Object(m));
    }
    let undo = (!new_ids.is_empty())
        .then(|| ed.undo_label().map(str::to_string))
        .flatten();
    let mut text = match &undo {
        Some(u) => format!(
            "{doc}: {} text(s) placed in the title block (undo: {u})",
            new_ids.len()
        ),
        None => format!("{doc}: nothing to place in the title block – nothing changed"),
    };
    if !occupied.is_empty() {
        text.push_str(&format!(
            "; left alone, another text is there: {}",
            occupied.join(", ")
        ));
    }
    if !unset.is_empty() {
        text.push_str(&format!(
            "; no value yet in the sheet or project parameters: {}",
            unset.join(", ")
        ));
    }
    let modified = if new_ids.is_empty() {
        vec![]
    } else {
        vec![doc.clone()]
    };
    ok(
        text,
        json!({"document": doc, "placed": new_ids.len(), "fields": fields, "unset": unset, "undo": undo,
            "modified": modified}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_is_named_by_its_own_word_outside_quotes() {
        assert!(names("=Title", "Title"));
        assert!(names(" = title ", "Title"));
        assert!(names("=SheetNumber+' / '+SheetTotal", "SheetTotal"));
        assert!(!names("=SubTitle", "Title"));
        assert!(!names("='Title'+Revision", "Title"));
        assert!(!names("Title", "Title"));
    }
}
