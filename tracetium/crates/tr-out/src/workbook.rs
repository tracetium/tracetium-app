//! Tables of a report as an Excel workbook: one sheet for every table, a bold frozen header, fitted columns.
use rust_xlsxwriter::{DocProperties, ExcelDateTime, Format, Workbook, Worksheet, XlsxError};

/// One sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    /// At most 31 characters, none of `[]:*?/\`.
    pub name: String,
    pub heads: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Text(String),
    /// The whole value and the number of decimals it is shown with.
    Number(f64, usize),
}

/// The bytes of the .xlsx; the same tables always give the same bytes. Errors are the writer's messages: a sheet
/// name Excel does not take, a text or a table over its limits.
pub fn workbook(sheets: &[Sheet]) -> Result<Vec<u8>, String> {
    write(sheets).map_err(|e| e.to_string())
}

fn write(sheets: &[Sheet]) -> Result<Vec<u8>, XlsxError> {
    let mut wb = Workbook::new();
    // the library would write the current time
    let created = ExcelDateTime::from_ymd(2000, 1, 1)?;
    wb.set_properties(&DocProperties::new().set_creation_datetime(&created));
    let bold = Format::new().set_bold();
    for s in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(&s.name)?;
        for (c, head) in (0..).zip(&s.heads) {
            ws.write_string_with_format(0, c, head, &bold)?;
        }
        for (r, row) in (1..).zip(&s.rows) {
            for (c, value) in (0..).zip(row) {
                cell(ws, r, c, value)?;
            }
        }
        ws.set_freeze_panes(1, 0)?;
        ws.autofit();
    }
    wb.save_to_buffer()
}

fn cell(ws: &mut Worksheet, r: u32, c: u16, value: &Value) -> Result<(), XlsxError> {
    match value {
        Value::Empty => {}
        Value::Text(t) if t.is_empty() => {}
        Value::Text(t) => {
            ws.write_string(r, c, t)?;
        }
        // a sheet has no infinity and no "not a number"
        Value::Number(v, _) if !v.is_finite() => {
            ws.write_string(r, c, v.to_string())?;
        }
        Value::Number(v, decimals) => {
            let shown = match decimals {
                0 => "0".to_string(),
                n => format!("0.{}", "0".repeat(*n)),
            };
            ws.write_number_with_format(r, c, *v, &Format::new().set_num_format(shown))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(name: &str, value: Value) -> Sheet {
        Sheet {
            name: name.into(),
            heads: vec!["Net".into(), "Total (mm)".into()],
            rows: vec![vec![Value::Text("=SIG".into()), value]],
        }
    }

    #[test]
    fn the_same_tables_give_the_same_bytes() {
        let sheets = [
            sheet("Nets", Value::Number(9.398, 3)),
            sheet("Classes", Value::Number(f64::NAN, 3)),
            sheet("Pairs", Value::Empty),
        ];
        let bytes = workbook(&sheets).unwrap();
        assert_eq!(&bytes[..2], b"PK");
        assert_eq!(bytes, workbook(&sheets).unwrap());
    }

    #[test]
    fn what_excel_does_not_take_is_an_error() {
        let long = Value::Text("x".repeat(32_768));
        assert!(workbook(&[sheet("Nets", long)]).is_err());
        assert!(workbook(&[sheet("a/b", Value::Empty)]).is_err());
    }
}
