//! The tables of the board reports: cells with an optional number behind the text, sorting, filtering, CSV and Excel sheets.
use std::cmp::Ordering;

use tr_model::units::{to_mil, to_mm, Rect, UNITS_PER_MIL, UNITS_PER_MM};
use tr_model::{Layer, NetId, ObjectId};
use tr_out::workbook::{Sheet, Value};

/// One cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    /// The value of a number cell: sorts by it and is shown on the right.
    pub number: Option<f64>,
}

impl Cell {
    pub fn text(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            number: None,
        }
    }
    pub fn count(n: usize) -> Cell {
        Cell {
            text: n.to_string(),
            number: Some(n as f64),
        }
    }
    pub fn number(value: f64, decimals: usize) -> Cell {
        Cell {
            text: format!("{value:.decimals$}"),
            number: Some(value),
        }
    }
    /// The cell of an Excel sheet: a number stays a number and shows as many decimals as the text here.
    fn value(&self) -> Value {
        match self.number {
            Some(n) => {
                let decimals = self.text.split_once('.').map_or(0, |(_, d)| d.len());
                Value::Number(n, decimals)
            }
            None => Value::Text(self.text.clone()),
        }
    }
}

/// What a click on a row shows on the board.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// These objects, and a box to show besides them (may be empty).
    Objects(Vec<ObjectId>, Rect),
    /// Everything that belongs to these nets.
    Nets(Vec<NetId>),
    /// The layer becomes the current one.
    Layer(Layer),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub place: Option<Place>,
}

impl Row {
    pub fn new(cells: Vec<Cell>) -> Row {
        Row { cells, place: None }
    }
    pub fn at(cells: Vec<Cell>, place: Place) -> Row {
        Row {
            cells,
            place: Some(place),
        }
    }
}

/// The unit the lengths of a table are written in; the heads name it, the cells hold plain numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub mil: bool,
}

impl Unit {
    pub fn name(self) -> &'static str {
        if self.mil {
            "mil"
        } else {
            "mm"
        }
    }
    /// `Length (mm)`.
    pub fn head(self, what: &str) -> String {
        format!("{what} ({})", self.name())
    }
    pub fn length(self, c: i64) -> Cell {
        if self.mil {
            Cell::number(to_mil(c), 2)
        } else {
            Cell::number(to_mm(c), 3)
        }
    }
    /// A length that is not a whole number of units.
    pub fn long(self, v: f64) -> Cell {
        if self.mil {
            Cell::number(v / UNITS_PER_MIL as f64, 2)
        } else {
            Cell::number(v / UNITS_PER_MM as f64, 3)
        }
    }
}

/// An area in mm², whatever the unit of lengths.
pub fn area(units2: f64) -> Cell {
    let mm = UNITS_PER_MM as f64;
    Cell::number(units2 / (mm * mm), 2)
}

/// One table of a report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// Name of its tab and of its Excel sheet; the file name of its CSV ends with it.
    pub name: &'static str,
    pub heads: Vec<String>,
    pub rows: Vec<Row>,
    /// Said instead of an empty table.
    pub empty: &'static str,
}

impl Table {
    pub fn new(name: &'static str, heads: &[&str], empty: &'static str) -> Table {
        Table {
            name,
            heads: heads.iter().map(|h| h.to_string()).collect(),
            rows: Vec::new(),
            empty,
        }
    }

    /// The rows that hold `filter` in any cell (upper and lower case alike), in the order of `sort` = (column,
    /// descending). Equal rows keep their order; cells without a value come last.
    pub fn order(&self, sort: Option<(usize, bool)>, filter: &str) -> Vec<usize> {
        let filter = filter.trim().to_lowercase();
        let mut out: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                filter.is_empty()
                    || self.rows[i]
                        .cells
                        .iter()
                        .any(|c| c.text.to_lowercase().contains(&filter))
            })
            .collect();
        if let Some((column, descending)) = sort {
            let cell = |i: usize| self.rows[i].cells.get(column);
            out.sort_by(|&a, &b| match (cell(a), cell(b)) {
                (Some(a), Some(b)) => compare(a, b, descending),
                _ => Ordering::Equal,
            });
        }
        out
    }

    /// The table as CSV (RFC 4180), all rows in their own order.
    pub fn csv(&self) -> String {
        let mut out = String::new();
        let heads = self.heads.iter().map(String::as_str);
        csv_line(&mut out, heads);
        for r in &self.rows {
            csv_line(&mut out, r.cells.iter().map(|c| c.text.as_str()));
        }
        out
    }

    /// The table as a sheet of an Excel workbook, all rows in their own order.
    pub fn sheet(&self) -> Sheet {
        let cells = |r: &Row| r.cells.iter().map(Cell::value).collect();
        Sheet {
            name: self.name.to_string(),
            heads: self.heads.clone(),
            rows: self.rows.iter().map(cells).collect(),
        }
    }
}

fn csv_line<'a>(out: &mut String, fields: impl Iterator<Item = &'a str>) {
    for (i, f) in fields.enumerate() {
        if i > 0 {
            out.push(',');
        }
        tr_out::assembly::csv_field(out, f);
    }
    out.push_str("\r\n");
}

fn compare(a: &Cell, b: &Cell, descending: bool) -> Ordering {
    match (a.text.is_empty(), b.text.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let o = match (a.number, b.number) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        _ => a.text.to_lowercase().cmp(&b.text.to_lowercase()),
    };
    if descending {
        o.reverse()
    } else {
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let mut t = Table::new("T", &["Net", "Length"], "");
        for (name, v) in [("b, \"x\"", Some(10.0)), ("A", Some(9.0)), ("c", None)] {
            let v = v.map_or_else(Cell::default, |v| Cell::number(v, 1));
            t.rows.push(Row::new(vec![Cell::text(name), v]));
        }
        t
    }

    #[test]
    fn numbers_sort_by_value_and_missing_values_come_last_both_ways() {
        let t = table();
        assert_eq!(t.order(Some((1, false)), ""), [1, 0, 2]);
        assert_eq!(t.order(Some((1, true)), ""), [0, 1, 2]);
        assert_eq!(t.order(Some((0, false)), ""), [1, 0, 2]);
        assert_eq!(t.order(None, " C "), [2]);
    }

    #[test]
    fn csv_quotes_commas_and_quotes() {
        let want = "Net,Length\r\n\"b, \"\"x\"\"\",10.0\r\nA,9.0\r\nc,\r\n";
        assert_eq!(table().csv(), want);
    }
}
