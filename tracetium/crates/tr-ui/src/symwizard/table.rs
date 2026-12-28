//! The pin table of the Symbol Wizard: text pasted from a spreadsheet or read from a CSV file → rows → pins, with a
//! problem named for every row that cannot be used. Nothing is guessed: an unknown type, side or part marks its row.
use crate::project::{pin_type, PinSide};
use std::collections::HashMap;

/// Columns of the table, in the order a table without a header row has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Number,
    Name,
    Type,
    Side,
    Group,
    Part,
}

impl Column {
    pub const ALL: [Column; 6] = [
        Column::Number,
        Column::Name,
        Column::Type,
        Column::Side,
        Column::Group,
        Column::Part,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Column::Number => "Number",
            Column::Name => "Name",
            Column::Type => "Type",
            Column::Side => "Side",
            Column::Group => "Group",
            Column::Part => "Part",
        }
    }

    /// The column a header cell names.
    fn from_header(cell: &str) -> Option<Column> {
        let k: String = cell
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        Some(match k.as_str() {
            "number" | "no" | "num" | "pin" | "pinnumber" | "pinno" | "designator"
            | "pindesignator" => Column::Number,
            "name" | "pinname" | "displayname" | "signal" => Column::Name,
            "type" | "pintype" | "electrical" | "electricaltype" | "direction" => Column::Type,
            "side" | "pinside" => Column::Side,
            "group" | "pingroup" | "bank" => Column::Group,
            "part" | "unit" => Column::Part,
            _ => return None,
        })
    }
}

/// The electrical types the wizard offers: what the table says and shows, and the pin's `Electrical` value.
pub const TYPES: [(&str, u8); 8] = [
    ("Input", 0),
    ("I/O", 1),
    ("Output", 2),
    ("Open Collector", 3),
    ("Passive", 4),
    ("HiZ", 5),
    ("Open Emitter", 6),
    ("Power", 7),
];

/// The `Electrical` value of a type cell: the names of [`TYPES`] and of the MCP tools, and spellings of data sheets that
/// have one meaning (`P` can be power or passive, so it has none).
pub fn type_code(cell: &str) -> Option<u8> {
    if let Some(v) = pin_type(cell) {
        return Some(v);
    }
    let k: String = cell
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    Some(match k.as_str() {
        "i" | "in" => 0,
        "io" | "inout" | "inputoutput" | "bidir" => 1,
        "o" | "out" => 2,
        "oc" | "od" | "opencollector" | "opendrain" => 3,
        "pas" => 4,
        "highz" | "tristate" | "3state" => 5,
        "oe" | "openemitter" => 6,
        "pwr" | "powerin" | "powerinput" | "powerout" | "poweroutput" | "supply" | "ground"
        | "gnd" => 7,
        _ => return None,
    })
}

/// The side of a side cell: `left`, `right`, `top`, `bottom` or the first letter.
pub fn side_of(cell: &str) -> Option<PinSide> {
    PinSide::parse(cell).or_else(|| {
        Some(match cell.trim().to_ascii_lowercase().as_str() {
            "l" => PinSide::Left,
            "r" => PinSide::Right,
            "t" => PinSide::Top,
            "b" => PinSide::Bottom,
            _ => return None,
        })
    })
}

/// The most parts of one symbol.
pub const MAX_PARTS: usize = 64;
/// The most rows of a table.
pub const MAX_ROWS: usize = 5000;

/// The part (1 = A) of a part cell: a number or letters as in a designator (`A`, `B`, …, `AA`).
pub fn part_of(cell: &str) -> Option<usize> {
    let c = cell.trim();
    let n = if c.chars().all(|c| c.is_ascii_digit()) {
        c.parse().ok()?
    } else if c.len() <= 2 && c.chars().all(|c| c.is_ascii_alphabetic()) {
        c.bytes().fold(0, |n, b| {
            n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1
        })
    } else {
        return None;
    };
    (1..=MAX_PARTS).contains(&n).then_some(n)
}

/// One row as text, trimmed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// The line of the text it starts on, from 1.
    pub line: usize,
    pub cells: [String; 6],
}

impl Row {
    pub fn get(&self, c: Column) -> &str {
        self.cells[c as usize].trim()
    }
}

/// A table read from text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Row>,
    /// What was left out of the text, one sentence each (extra columns).
    pub notes: Vec<String>,
    /// Why the text cannot be used as a table.
    pub errors: Vec<String>,
    /// `rows` is not all of the text: a wrong quote joined lines, or there are too many rows. Writing the text again from
    /// the rows would lose pins.
    pub incomplete: bool,
}

/// Cells of a delimited text; a cell in quotes may hold the delimiter, line breaks and doubled quotes. Each record has
/// the line it starts on. The second value: the first quote that is never closed, or closed in the middle of a cell (a
/// forgotten quote of an earlier line ends there).
fn records(text: &str, delimiter: char) -> (Vec<(usize, Vec<String>)>, Option<String>) {
    let mut out = Vec::new();
    let (mut line, mut start) = (1, 1);
    let mut record: Vec<String> = Vec::new();
    let mut cell = String::new();
    // the line of the open quote
    let mut quoted: Option<usize> = None;
    // the line of the quote that ended in this cell
    let mut closed: Option<usize> = None;
    let mut wrong: Option<String> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        if quoted.is_some() {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => closed = quoted.take(),
                '\r' if chars.peek() == Some(&'\n') => {}
                '\n' | '\r' => cell.push(' '),
                c => cell.push(c),
            }
        } else if c == '"' && cell.trim().is_empty() && closed.is_none() {
            cell.clear();
            quoted = Some(line);
        } else if c == delimiter {
            record.push(std::mem::take(&mut cell));
            closed = None;
        } else if c == '\n' {
            record.push(std::mem::take(&mut cell));
            out.push((start, std::mem::take(&mut record)));
            start = line;
            closed = None;
        } else if c != '\r' {
            if let Some(l) = closed.filter(|_| wrong.is_none() && !c.is_whitespace()) {
                wrong = Some(format!(
                    "line {l}: text follows the closing quote of a cell"
                ));
            }
            cell.push(c);
        }
    }
    record.push(cell);
    out.push((start, record));
    out.retain(|(_, r)| r.iter().any(|c| !c.trim().is_empty()));
    let open = quoted.map(|l| format!("line {l}: a quote is never closed"));
    (out, wrong.or(open))
}

/// The delimiter of a text: a tab when its first line has one (a paste from a spreadsheet), else the more frequent of
/// `;` and `,` in that line.
fn delimiter(text: &str) -> char {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut quoted = false;
    let (mut tabs, mut semicolons, mut commas) = (0, 0, 0);
    for c in first.chars() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\t' => tabs += 1,
            ';' => semicolons += 1,
            ',' => commas += 1,
            _ => {}
        }
    }
    if tabs > 0 {
        '\t'
    } else if semicolons > commas {
        ';'
    } else {
        ','
    }
}

impl Table {
    /// Read a table. The first row is a header when at least two of its cells name different columns; without a header
    /// the columns are Number, Name, Type, Side, Group, Part.
    pub fn parse(text: &str) -> Table {
        let mut t = Table::default();
        let text = text.trim_start_matches('\u{feff}');
        let (mut records, wrong) = records(text, delimiter(text));
        t.incomplete = wrong.is_some();
        t.errors.extend(wrong);
        let Some((_, first)) = records.first() else {
            return t;
        };
        let named: Vec<Option<Column>> = first.iter().map(|c| Column::from_header(c)).collect();
        let is_header = Column::ALL
            .iter()
            .filter(|c| named.contains(&Some(**c)))
            .count()
            >= 2;
        // the place of every column in a record
        let mut at: [Option<usize>; 6] = std::array::from_fn(Some);
        if is_header {
            at = Column::ALL.map(|c| named.iter().position(|n| *n == Some(c)));
            let left_out: Vec<&str> = first
                .iter()
                .enumerate()
                .filter(|(i, c)| !at.contains(&Some(*i)) && !c.trim().is_empty())
                .map(|(_, c)| c.trim())
                .collect();
            if !left_out.is_empty() {
                t.notes
                    .push(format!("Columns not used: {}", left_out.join(", ")));
            }
            for c in [Column::Number, Column::Name, Column::Type] {
                if at[c as usize].is_none() {
                    t.errors
                        .push(format!("the header row has no column {}", c.label()));
                }
            }
            records.remove(0);
        } else if records.iter().any(|(_, r)| r.len() > 6) {
            t.notes
                .push("Columns after the sixth are not used".to_string());
        }
        if records.len() > MAX_ROWS {
            t.errors.push(format!(
                "{} rows, the wizard takes at most {MAX_ROWS}",
                records.len()
            ));
            records.truncate(MAX_ROWS);
            t.incomplete = true;
        }
        t.rows = records
            .into_iter()
            .map(|(line, r)| Row {
                line,
                cells: at.map(|i| {
                    i.and_then(|i| r.get(i))
                        .map(|c| c.trim().to_string())
                        .unwrap_or_default()
                }),
            })
            .collect();
        t
    }

    /// The table as the text [`Table::parse`] reads back: a header row and tabs.
    pub fn to_text(&self) -> String {
        let line = |cells: Vec<String>| cells.join("\t") + "\n";
        let mut s = line(Column::ALL.map(|c| c.label().to_string()).to_vec());
        for r in &self.rows {
            s += &line(
                r.cells
                    .iter()
                    .map(|c| {
                        if c.contains(['\t', '\n', '\r', '"']) {
                            format!("\"{}\"", c.replace('"', "\"\""))
                        } else {
                            c.clone()
                        }
                    })
                    .collect(),
            );
        }
        s
    }
}

/// A usable row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub number: String,
    /// As stored: a `\` after every negated character.
    pub name: String,
    pub electrical: u8,
    /// None = the wizard places it by its type.
    pub side: Option<PinSide>,
    pub group: String,
    /// From 1.
    pub part: usize,
}

/// How the cells are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// Every group is a part of its own (a table without parts).
    pub part_per_group: bool,
    /// `/CS`, `~CS`, `!CS` and `CS#` are the negated name `CS`.
    pub bar_marks: bool,
}

/// The stored form of a name: `~{CS}` (the whole or a piece of a name) – and with `marks` a name with one mark in front
/// or a `#` behind – becomes `C\S\`. A name that has a `\` already stays as it is.
pub fn stored_name(name: &str, marks: bool) -> String {
    let bar = |s: &str| s.chars().flat_map(|c| [c, '\\']).collect::<String>();
    if name.contains('\\') {
        return name.to_string();
    }
    if name.contains("~{") {
        let mut out = String::new();
        let mut rest = name;
        while let Some((before, after)) = rest.split_once("~{") {
            let Some((inner, tail)) = after.split_once('}') else {
                break;
            };
            out += before;
            out += &bar(inner);
            rest = tail;
        }
        return out + rest;
    }
    if marks {
        let inner = name
            .strip_prefix(['/', '~', '!'])
            .or_else(|| name.strip_suffix('#'));
        // `/CS/PA1` has two functions, the mark does not say where the bar ends
        if let Some(i) = inner.filter(|i| !i.is_empty() && !i.contains(['/', '~', '!', '#'])) {
            return bar(i);
        }
    }
    name.to_string()
}

/// A text a pin can store: at most 255 characters of the pin record's 8-bit character set, no record separator.
fn storable(what: &str, s: &str) -> Result<(), String> {
    if let Some(c) = s
        .chars()
        .find(|c| *c == '|' || c.is_control() || u32::from(*c) > 255)
    {
        return Err(format!(
            "{what} has the character {c:?}, a pin cannot store it"
        ));
    }
    if s.chars().count() > 255 {
        return Err(format!("{what} is longer than 255 characters"));
    }
    Ok(())
}

/// The pins of the rows, or the problem of every row that has one (parallel to the rows).
pub fn pins(rows: &[Row], how: Reading) -> Vec<Result<Pin, String>> {
    let mut numbers: HashMap<String, Vec<usize>> = HashMap::new();
    for r in rows {
        numbers
            .entry(r.get(Column::Number).to_lowercase())
            .or_default()
            .push(r.line);
    }
    let has_parts = rows.iter().any(|r| !r.get(Column::Part).is_empty());
    let mut groups: Vec<&str> = Vec::new();
    if how.part_per_group && !has_parts {
        for g in rows.iter().map(|r| r.get(Column::Group)) {
            if !g.is_empty() && !groups.contains(&g) {
                groups.push(g);
            }
        }
    }
    rows.iter()
        .map(|r| {
            let mut problems = Vec::new();
            let number = r.get(Column::Number);
            if number.is_empty() {
                problems.push("no number".to_string());
            } else if let Some(others) = numbers
                .get(&number.to_lowercase())
                .filter(|lines| lines.len() > 1)
            {
                let others: Vec<String> = others
                    .iter()
                    .filter(|l| **l != r.line)
                    .map(usize::to_string)
                    .collect();
                problems.push(format!(
                    "number {number} is also on line {}",
                    others.join(", ")
                ));
            }
            let name = stored_name(r.get(Column::Name), how.bar_marks);
            problems.extend(storable("the number", number).err());
            problems.extend(storable("the name", &name).err());
            let kind = r.get(Column::Type);
            let electrical = type_code(kind);
            if electrical.is_none() {
                problems.push(if kind.is_empty() {
                    "no type".to_string()
                } else {
                    format!("unknown type {kind:?}")
                });
            }
            let side = r.get(Column::Side);
            if !side.is_empty() && side_of(side).is_none() {
                problems.push(format!("unknown side {side:?}"));
            }
            let (cell, group) = (r.get(Column::Part), r.get(Column::Group));
            let part = if has_parts {
                if cell.is_empty() {
                    problems.push("no part, other rows have one".to_string());
                } else if part_of(cell).is_none() {
                    problems.push(format!("part {cell:?} is not A, B, … or 1 to {MAX_PARTS}"));
                }
                part_of(cell)
            } else if how.part_per_group {
                let k = groups.iter().position(|g| *g == group).map(|k| k + 1);
                if k.is_none() {
                    problems.push("no group, every group is a part".to_string());
                } else if k > Some(MAX_PARTS) {
                    problems.push(format!("more than {MAX_PARTS} parts"));
                }
                k
            } else {
                Some(1)
            };
            match (electrical, part) {
                (Some(electrical), Some(part)) if problems.is_empty() => Ok(Pin {
                    number: number.to_string(),
                    name,
                    electrical,
                    side: side_of(side),
                    group: group.to_string(),
                    part,
                }),
                _ => Err(problems.join("; ")),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(t: &Table) -> Vec<Vec<&str>> {
        t.rows
            .iter()
            .map(|r| r.cells.iter().map(String::as_str).collect())
            .collect()
    }

    #[test]
    fn a_line_break_in_a_quoted_cell_is_one_space() {
        for text in ["1,\"two\r\nlines\",in\r\n", "1,\"two\nlines\" ,in\n"] {
            let t = Table::parse(text);
            assert_eq!(cells(&t), [["1", "two lines", "in", "", "", ""]]);
            assert!(!t.incomplete && t.errors.is_empty(), "{t:?}");
        }
    }

    #[test]
    fn a_paste_and_a_csv_with_quotes_give_the_same_rows() {
        let want = [
            vec!["1", "VDD", "Power", "Left", "Supply", ""],
            vec!["2", "PA0, TX", "I/O", "", "Port A", ""],
        ];
        for text in [
            "1\tVDD\tPower\tLeft\tSupply\r\n\r\n2\tPA0, TX\tI/O\t\tPort A\r\n",
            "\u{feff}Pin;Name;Type;Side;Group\n1;VDD;Power;Left;Supply\n2;PA0, TX;I/O;;Port A",
            "Name,Pin,Side,Group,Type\nVDD,1,Left,Supply,Power\n\"PA0, TX\",2,,Port A,I/O\n",
        ] {
            let t = Table::parse(text);
            assert_eq!(cells(&t), want, "{text:?}");
            assert!(t.errors.is_empty() && t.notes.is_empty(), "{t:?}");
            assert_eq!(cells(&Table::parse(&t.to_text())), want);
        }
    }

    #[test]
    fn what_a_text_has_too_much_or_too_little_of_is_named() {
        let t = Table::parse("Pin,Name,Ball,Type\n1,A,A1,in\n");
        assert_eq!(t.notes, ["Columns not used: Ball"]);
        assert_eq!(cells(&t), [["1", "A", "in", "", "", ""]]);
        let t = Table::parse("Pin,Name\n1,A\n");
        assert_eq!(t.errors, ["the header row has no column Type"]);
        let t = Table::parse("1,A,in\n2,\"B,in\n3,C,in\n");
        assert_eq!(t.errors, ["line 2: a quote is never closed"]);
        assert!(Table::parse(" \n\n").rows.is_empty());
        let t = Table::parse("1,\"two\nlines\",in\n2,B,in\n");
        assert_eq!(
            (t.rows[0].cells[1].as_str(), t.rows[1].line),
            ("two lines", 3)
        );
    }

    #[test]
    fn a_row_that_cannot_be_used_says_why_and_nothing_is_guessed() {
        let t = Table::parse(
            "1,A,input\n2,B,analog\na7,C,out\nA7,D,out\n,E,in\n6,F,\n7,G,P,middle\n8,Ω,in\n9,a|b,in",
        );
        let got = pins(&t.rows, Reading::default());
        let why: Vec<&str> = got
            .iter()
            .map(|r| r.as_ref().map_or_else(String::as_str, |_| ""))
            .collect();
        assert_eq!(
            why,
            [
                "",
                "unknown type \"analog\"",
                "number a7 is also on line 4",
                "number A7 is also on line 3",
                "no number",
                "no type",
                "unknown type \"P\"; unknown side \"middle\"",
                "the name has the character 'Ω', a pin cannot store it",
                "the name has the character '|', a pin cannot store it",
            ]
        );
    }

    #[test]
    fn parts_come_from_the_part_column_or_from_the_groups() {
        let parts = |text: &str, part_per_group| -> Vec<Result<usize, String>> {
            let how = Reading {
                part_per_group,
                bar_marks: false,
            };
            pins(&Table::parse(text).rows, how)
                .into_iter()
                .map(|r| r.map(|p| p.part))
                .collect()
        };
        let t = "1,A,in,,X\n2,B,in,,Y\n3,C,in,,X";
        assert_eq!(parts(t, false), [Ok(1), Ok(1), Ok(1)]);
        assert_eq!(parts(t, true), [Ok(1), Ok(2), Ok(1)]);
        assert_eq!(
            parts("1,A,in,,X\n2,B,in", true)[1],
            Err("no group, every group is a part".into())
        );
        let got = parts("1,A,in,,X,b\n2,B,in,,Y,1\n3,C,in\n4,D,in,,,1.5", true);
        assert_eq!(got[..2], [Ok(2), Ok(1)]);
        assert_eq!(got[2], Err("no part, other rows have one".into()));
        assert!(got[3].is_err());
        assert_eq!(
            [part_of("AA"), part_of("Z"), part_of("0")],
            [Some(27), Some(26), None]
        );
    }

    #[test]
    fn negated_names_are_stored_with_a_backslash_after_every_character() {
        for (name, marks, want) in [
            ("~{CS}", false, "C\\S\\"),
            ("PA4/~{NSS}", false, "PA4/N\\S\\S\\"),
            ("C\\S\\", true, "C\\S\\"),
            ("/CS", false, "/CS"),
            ("/CS", true, "C\\S\\"),
            ("CS#", true, "C\\S\\"),
            ("!CS", true, "C\\S\\"),
            ("/CS/PA1", true, "/CS/PA1"),
            ("PA0/TX", true, "PA0/TX"),
            ("~{CS", false, "~{CS"),
            ("/", true, "/"),
        ] {
            assert_eq!(stored_name(name, marks), want, "{name}");
        }
    }
}
