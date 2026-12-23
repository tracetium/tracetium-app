//! The strict JSON layer shared by the text forms of **our own file formats** (the harness library now): a reader
//! that turns text into a tree of values with line numbers, and the one string quoting the writers use.
//!
//! The reader never panics and never allocates from a count in the input: the input is bounded by [`Limits`]
//! (bytes, entries of one list or object, values in the whole file, nesting depth) before memory is spent on it.
//! It keeps every key of an object in file order, repeated keys included, so the format reader on top can reject
//! repeated and unknown keys. A number that is not an integer of 64 bits (fraction, exponent, too large) is kept
//! as written in [`Val::OtherNumber`] – our formats store no floating point numbers, so the format reader rejects
//! it with a message that names the value.
//!
//! Accepted: RFC 8259 JSON, UTF-8, LF or CR LF line ends, an optional byte order mark at the start.

use std::fmt;

/// Bounds of what the reader accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest text in bytes.
    pub max_bytes: usize,
    /// Most entries of one list or keys of one object; four times as many values in the whole text.
    pub max_entries: usize,
    /// Deepest nesting of lists and objects.
    pub max_depth: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_bytes: 16 * 1024 * 1024,
            max_entries: 1_000_000,
            max_depth: 8,
        }
    }
}

/// One value of the tree and the line (from 1) where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub line: u32,
    pub val: Val,
}

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    /// A number that is not an integer of 64 bits, as written.
    OtherNumber(String),
    Str(String),
    Arr(Vec<Node>),
    /// Keys in file order; a repeated key appears twice.
    Obj(Vec<(String, Node)>),
}

impl Val {
    /// What the value is, for messages ("a text", "the number 1.5", …).
    pub fn what(&self) -> String {
        match self {
            Val::Null => "null".to_string(),
            Val::Bool(_) => "a boolean".to_string(),
            Val::Int(v) => format!("the number {v}"),
            Val::OtherNumber(text) => format!("the number {text}"),
            Val::Str(_) => "a text".to_string(),
            Val::Arr(_) => "a list".to_string(),
            Val::Obj(_) => "an object".to_string(),
        }
    }
}

/// The two classes of [`JsonError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonErrorKind {
    /// The text is not JSON.
    Syntax,
    /// The text is over one of the [`Limits`].
    TooLarge,
}

/// Why a text is not JSON the reader accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    pub kind: JsonErrorKind,
    /// Line (from 1) where the problem is.
    pub line: u32,
    pub message: String,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for JsonError {}

/// Reads a whole text into a tree. Anything after the one top-level value except white space is an error.
pub fn parse(text: &str, limits: Limits) -> Result<Node, JsonError> {
    if text.len() > limits.max_bytes {
        return Err(JsonError {
            kind: JsonErrorKind::TooLarge,
            line: 1,
            message: format!(
                "the text has {} bytes, more than the limit of {}",
                text.len(),
                limits.max_bytes
            ),
        });
    }
    let bytes = text.as_bytes();
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let mut p = Parser {
        bytes,
        pos: start,
        line: 1,
        values: 0,
        limits,
    };
    p.skip_ws();
    let node = p.value(0)?;
    p.skip_ws();
    if p.pos < p.bytes.len() {
        return Err(p.err("unexpected text after the end of the document"));
    }
    Ok(node)
}

/// A JSON string literal of `text`. Everything except `"`, `\` and control characters is written as it is (UTF-8).
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: u32,
    values: usize,
    limits: Limits,
}

impl Parser<'_> {
    fn err(&self, message: impl Into<String>) -> JsonError {
        JsonError {
            kind: JsonErrorKind::Syntax,
            line: self.line,
            message: message.into(),
        }
    }

    fn too_large(&self, message: impl Into<String>) -> JsonError {
        JsonError {
            kind: JsonErrorKind::TooLarge,
            line: self.line,
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'\n' => {
                    self.pos += 1;
                    self.line = self.line.saturating_add(1);
                }
                _ => break,
            }
        }
    }

    fn count_value(&mut self) -> Result<(), JsonError> {
        self.values += 1;
        if self.values > self.limits.max_entries.saturating_mul(4) {
            return Err(self.too_large(format!(
                "more than {} values in the document",
                self.limits.max_entries.saturating_mul(4)
            )));
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Node, JsonError> {
        self.count_value()?;
        let line = self.line;
        let val = match self.peek() {
            None => return Err(self.err("the document ends where a value is expected")),
            Some(b'{') => self.object(depth + 1)?,
            Some(b'[') => self.array(depth + 1)?,
            Some(b'"') => Val::Str(self.string()?),
            Some(b't') => self.word("true", Val::Bool(true))?,
            Some(b'f') => self.word("false", Val::Bool(false))?,
            Some(b'n') => self.word("null", Val::Null)?,
            Some(b'-' | b'0'..=b'9') => self.number()?,
            Some(_) => return Err(self.err("a value is expected here")),
        };
        Ok(Node { line, val })
    }

    fn word(&mut self, word: &str, val: Val) -> Result<Val, JsonError> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(val)
        } else {
            Err(self.err("a value is expected here"))
        }
    }

    fn enter(&self, depth: usize) -> Result<(), JsonError> {
        if depth > self.limits.max_depth {
            return Err(self.too_large(format!(
                "lists and objects nested deeper than {}",
                self.limits.max_depth
            )));
        }
        Ok(())
    }

    fn object(&mut self, depth: usize) -> Result<Val, JsonError> {
        self.enter(depth)?;
        self.pos += 1; // {
        let mut entries: Vec<(String, Node)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Val::Obj(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("a key in double quotes is expected"));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err(format!("':' is expected after the key \"{key}\"")));
            }
            self.pos += 1;
            self.skip_ws();
            let node = self.value(depth)?;
            if entries.len() >= self.limits.max_entries {
                return Err(self.too_large(format!(
                    "an object with more than {} keys",
                    self.limits.max_entries
                )));
            }
            entries.push((key, node));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Val::Obj(entries));
                }
                _ => return Err(self.err("',' or '}' is expected")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Val, JsonError> {
        self.enter(depth)?;
        self.pos += 1; // [
        let mut items: Vec<Node> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Val::Arr(items));
        }
        loop {
            self.skip_ws();
            let node = self.value(depth)?;
            if items.len() >= self.limits.max_entries {
                return Err(self.too_large(format!(
                    "a list with more than {} entries",
                    self.limits.max_entries
                )));
            }
            items.push(node);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Val::Arr(items));
                }
                _ => return Err(self.err("',' or ']' is expected")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.err("\\u needs four hex digits"))?;
        let mut v = 0u32;
        for d in digits {
            let n = (*d as char)
                .to_digit(16)
                .ok_or_else(|| self.err("\\u needs four hex digits"))?;
            v = v * 16 + n;
        }
        self.pos += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let run_start = self.pos;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            // The input is a &str and the run stops only at ASCII bytes, so the slice is valid UTF-8.
            out.push_str(std::str::from_utf8(&self.bytes[run_start..self.pos]).unwrap_or_default());
            match self.peek() {
                None => return Err(self.err("a text is not closed by '\"'")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let esc = self
                        .peek()
                        .ok_or_else(|| self.err("a text is not closed by '\"'"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&first) {
                                if !self.bytes[self.pos..].starts_with(b"\\u") {
                                    return Err(self.err("a lone surrogate in a \\u escape"));
                                }
                                self.pos += 2;
                                let second = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&second) {
                                    return Err(self.err("a lone surrogate in a \\u escape"));
                                }
                                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else {
                                first
                            };
                            let c = char::from_u32(code)
                                .ok_or_else(|| self.err("a lone surrogate in a \\u escape"))?;
                            out.push(c);
                        }
                        _ => return Err(self.err("an unknown escape after '\\' in a text")),
                    }
                }
                Some(_) => {
                    return Err(
                        self.err("a control character inside a text (write it as an escape)")
                    )
                }
            }
        }
    }

    fn number(&mut self) -> Result<Val, JsonError> {
        let start = self.pos;
        let mut integer = true;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("a digit is expected in a number")),
        }
        if self.peek() == Some(b'.') {
            integer = false;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("a digit is expected after '.' in a number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            integer = false;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("a digit is expected in the exponent of a number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .unwrap_or_default()
            .to_string();
        if integer {
            if let Ok(v) = text.parse::<i64>() {
                return Ok(Val::Int(v));
            }
        }
        Ok(Val::OtherNumber(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Result<Node, JsonError> {
        parse(text, Limits::default())
    }

    #[test]
    fn keeps_repeated_keys_in_file_order_with_lines() {
        let node = p("{\n  \"b\": 1,\n  \"a\": [true, null],\n  \"b\": \"x\"\n}\n").unwrap();
        let Val::Obj(entries) = node.val else {
            panic!("object expected")
        };
        let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["b", "a", "b"]);
        assert_eq!(entries[1].1.line, 3);
        assert_eq!(entries[2].1.val, Val::Str("x".to_string()));
    }

    #[test]
    fn numbers_that_are_not_i64_integers_are_kept_as_written() {
        for text in ["1.5", "1e3", "-0.0", "99999999999999999999"] {
            assert_eq!(p(text).unwrap().val, Val::OtherNumber(text.to_string()));
        }
        assert_eq!(p("-42").unwrap().val, Val::Int(-42));
        assert!(p("01").is_err());
        assert!(p("1.").is_err());
        assert!(p("-").is_err());
    }

    #[test]
    fn escapes_and_quoting_round_trip() {
        let text = "a\"b\\c\nd\te\u{1}f – ž \u{1F600}";
        let node = p(&quoted(text)).unwrap();
        assert_eq!(node.val, Val::Str(text.to_string()));
        assert_eq!(
            p("\"\\ud83d\\ude00\\/\"").unwrap().val,
            Val::Str("\u{1F600}/".to_string())
        );
        assert!(p("\"\\ud83d\"").is_err());
        assert!(p("\"a\nb\"").is_err());
        assert!(p("\"\\x\"").is_err());
    }

    #[test]
    fn limits_and_syntax_errors_name_the_line() {
        let deep = "[".repeat(9) + &"]".repeat(9);
        let e = p(&deep).unwrap_err();
        assert!(e.message.contains("nested deeper"));
        assert_eq!(e.kind, JsonErrorKind::TooLarge);
        let small = Limits {
            max_entries: 2,
            ..Limits::default()
        };
        assert!(parse("[1, 2, 3]", small)
            .unwrap_err()
            .message
            .contains("more than 2 entries"));
        let e = p("{\n  \"a\": 1\n  \"b\": 2\n}").unwrap_err();
        assert_eq!((e.kind, e.line), (JsonErrorKind::Syntax, 3));
        assert!(p("{} x").is_err());
        assert!(p("").is_err());
        assert_eq!(p("\u{feff}[]").unwrap().val, Val::Arr(Vec::new()));
        let big = Limits {
            max_bytes: 3,
            ..Limits::default()
        };
        assert_eq!(
            parse("[1, 2]", big).unwrap_err().kind,
            JsonErrorKind::TooLarge
        );
    }
}
