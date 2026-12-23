//! ISO 10303-21 ("STEP Part 21") exchange-structure reader and writer.
//!
//! Written from the published format description only. The parser is a
//! byte-level recursive-descent reader that keeps every entity instance as a
//! generic record (name + parameter tree), which is all the assembly merger
//! and the validator need. Strings are kept in their *encoded* form (the text
//! between the quotes, with `''` and `\X2\..\X0\` escapes untouched) so a
//! read/write round trip is lossless.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

/// One parameter value of an entity instance.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// `#123`
    Ref(u64),
    /// `42`
    Int(i64),
    /// `1.5E-3`
    Real(f64),
    /// `'text'` – encoded content between the quotes (escapes kept).
    Str(String),
    /// `.T.` – the identifier between the dots.
    Enum(String),
    /// `"0FF"` – hex digits between the quotes.
    Binary(String),
    /// `(a, b, c)`
    List(Vec<Param>),
    /// `LENGTH_MEASURE(1.E-7)` – a typed (select) value.
    Typed(String, Box<Param>),
    /// `$`
    Unset,
    /// `*`
    Derived,
}

impl Param {
    pub fn as_ref_id(&self) -> Option<u64> {
        match self {
            Param::Ref(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Param]> {
        match self {
            Param::List(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Param::Real(r) => Some(*r),
            Param::Int(i) => Some(*i as f64),
            Param::Typed(_, p) => p.as_f64(),
            _ => None,
        }
    }
    pub fn as_enum(&self) -> Option<&str> {
        match self {
            Param::Enum(e) => Some(e),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Param::Str(s) => Some(s),
            _ => None,
        }
    }
    /// Encode a plain Rust string as a STEP string parameter
    /// (apostrophes doubled, backslashes doubled, non-ASCII as `\X2\`).
    pub fn text(s: &str) -> Param {
        Param::Str(encode_string(s))
    }
    /// Visit every reference contained (recursively) in this parameter.
    pub fn for_each_ref(&self, f: &mut impl FnMut(u64)) {
        match self {
            Param::Ref(r) => f(*r),
            Param::List(l) => l.iter().for_each(|p| p.for_each_ref(f)),
            Param::Typed(_, p) => p.for_each_ref(f),
            _ => {}
        }
    }
    /// Rewrite every reference contained (recursively) in this parameter.
    pub fn map_refs(&mut self, f: &impl Fn(u64) -> u64) {
        match self {
            Param::Ref(r) => *r = f(*r),
            Param::List(l) => l.iter_mut().for_each(|p| p.map_refs(f)),
            Param::Typed(_, p) => p.map_refs(f),
            _ => {}
        }
    }
}

/// A single `NAME(params)` record.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub params: Vec<Param>,
}

/// The right-hand side of an entity instance.
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Simple(Part),
    /// `( A() B() C() )` – complex (multi-leaf) instance.
    Complex(Vec<Part>),
}

impl Record {
    pub fn simple(name: &str, params: Vec<Param>) -> Record {
        Record::Simple(Part {
            name: name.to_string(),
            params,
        })
    }
    /// Entity type name for simple records, `None` for complex ones.
    pub fn name(&self) -> Option<&str> {
        match self {
            Record::Simple(p) => Some(&p.name),
            Record::Complex(_) => None,
        }
    }
    pub fn params(&self) -> &[Param] {
        match self {
            Record::Simple(p) => &p.params,
            Record::Complex(_) => &[],
        }
    }
    /// Find the leaf with the given name (simple or complex record).
    pub fn part(&self, name: &str) -> Option<&Part> {
        match self {
            Record::Simple(p) if p.name == name => Some(p),
            Record::Simple(_) => None,
            Record::Complex(ps) => ps.iter().find(|p| p.name == name),
        }
    }
    pub fn part_mut(&mut self, name: &str) -> Option<&mut Part> {
        match self {
            Record::Simple(p) if p.name == name => Some(p),
            Record::Simple(_) => None,
            Record::Complex(ps) => ps.iter_mut().find(|p| p.name == name),
        }
    }
    pub fn is(&self, name: &str) -> bool {
        self.part(name).is_some()
    }
    /// All type names of this record (one for simple records).
    pub fn type_names(&self) -> Vec<&str> {
        match self {
            Record::Simple(p) => vec![p.name.as_str()],
            Record::Complex(ps) => ps.iter().map(|p| p.name.as_str()).collect(),
        }
    }
    pub fn for_each_ref(&self, f: &mut impl FnMut(u64)) {
        let parts: &[Part] = match self {
            Record::Simple(p) => std::slice::from_ref(p),
            Record::Complex(ps) => ps,
        };
        for p in parts {
            p.params.iter().for_each(|x| x.for_each_ref(f));
        }
    }
    pub fn map_refs(&mut self, f: &impl Fn(u64) -> u64) {
        let parts: &mut [Part] = match self {
            Record::Simple(p) => std::slice::from_mut(p),
            Record::Complex(ps) => ps,
        };
        for p in parts {
            p.params.iter_mut().for_each(|x| x.map_refs(f));
        }
    }
}

/// A parsed exchange structure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepFile {
    /// Header records in file order (FILE_DESCRIPTION, FILE_NAME, FILE_SCHEMA, …).
    pub header: Vec<Part>,
    /// Entity instances of all DATA sections, keyed by instance id.
    pub entities: BTreeMap<u64, Record>,
}

/// Record lookup by instance id ([`StepFile`] itself, or a [`DenseIndex`]
/// built once for scans that look up every reference).
pub trait Lookup {
    fn rec(&self, id: u64) -> Option<&Record>;
}

impl Lookup for StepFile {
    fn rec(&self, id: u64) -> Option<&Record> {
        self.entities.get(&id)
    }
}

/// Array-indexed view of a file's records (ids are dense in practice):
/// a lookup is one bounds check instead of a B-tree descent. Files with
/// sparse ids (max id > 4 × count + 1024) fall back to the map.
pub struct DenseIndex<'a> {
    f: &'a StepFile,
    slots: Vec<Option<&'a Record>>,
}

impl<'a> DenseIndex<'a> {
    pub fn new(f: &'a StepFile) -> Self {
        let max = f.max_id() as usize;
        let mut slots = vec![];
        if max <= 4 * f.entities.len() + 1024 {
            slots = vec![None; max + 1];
            for (&id, r) in &f.entities {
                slots[id as usize] = Some(r);
            }
        }
        DenseIndex { f, slots }
    }
    pub fn contains(&self, id: u64) -> bool {
        self.rec(id).is_some()
    }
}

impl Lookup for DenseIndex<'_> {
    fn rec(&self, id: u64) -> Option<&Record> {
        if self.slots.is_empty() {
            self.f.entities.get(&id)
        } else {
            self.slots.get(id as usize).copied().flatten()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "STEP parse error at line {} (byte {}): {}",
            self.line, self.offset, self.msg
        )
    }
}
impl std::error::Error for ParseError {}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn err<T>(&self, msg: impl Into<String>) -> Result<T, ParseError> {
        let line = 1 + self.s[..self.i.min(self.s.len())]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        Err(ParseError {
            offset: self.i,
            line,
            msg: msg.into(),
        })
    }

    /// Skip whitespace and `/* */` comments.
    fn ws(&mut self) -> Result<(), ParseError> {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"/*") {
                match find(&self.s[self.i + 2..], b"*/") {
                    Some(p) => self.i += 2 + p + 2,
                    None => return self.err("unterminated comment"),
                }
            } else {
                return Ok(());
            }
        }
    }

    fn peek(&mut self) -> Result<Option<u8>, ParseError> {
        self.ws()?;
        Ok(self.s.get(self.i).copied())
    }

    fn expect(&mut self, b: u8) -> Result<(), ParseError> {
        if self.peek()? == Some(b) {
            self.i += 1;
            Ok(())
        } else {
            self.err(format!("expected '{}'", b as char))
        }
    }

    fn keyword(&mut self) -> Result<&'a str, ParseError> {
        self.ws()?;
        let st = self.i;
        if self.i < self.s.len() && self.s[self.i] == b'!' {
            self.i += 1; // user-defined keyword
        }
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_alphanumeric()
                || self.s[self.i] == b'_'
                || self.s[self.i] == b'-')
        {
            self.i += 1;
        }
        if st == self.i {
            return self.err("expected keyword");
        }
        // SAFETY of from_utf8: ASCII only.
        Ok(std::str::from_utf8(&self.s[st..self.i]).unwrap())
    }

    fn uint(&mut self) -> Result<u64, ParseError> {
        let st = self.i;
        let mut v: u64 = 0;
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            v = v
                .checked_mul(10)
                .and_then(|v| v.checked_add((self.s[self.i] - b'0') as u64))
                .ok_or_else(|| ParseError {
                    offset: st,
                    line: 0,
                    msg: "id overflow".into(),
                })?;
            self.i += 1;
        }
        if st == self.i {
            return self.err("expected digits");
        }
        Ok(v)
    }

    fn param(&mut self) -> Result<Param, ParseError> {
        let c = match self.peek()? {
            Some(c) => c,
            None => return self.err("unexpected end of file in parameter list"),
        };
        match c {
            b'#' => {
                self.i += 1;
                Ok(Param::Ref(self.uint()?))
            }
            b'$' => {
                self.i += 1;
                Ok(Param::Unset)
            }
            b'*' => {
                self.i += 1;
                Ok(Param::Derived)
            }
            b'\'' => {
                self.i += 1;
                let st = self.i;
                loop {
                    match self.s.get(self.i) {
                        None => return self.err("unterminated string"),
                        Some(b'\'') => {
                            if self.s.get(self.i + 1) == Some(&b'\'') {
                                self.i += 2;
                            } else {
                                break;
                            }
                        }
                        Some(_) => self.i += 1,
                    }
                }
                let raw = String::from_utf8_lossy(&self.s[st..self.i]).into_owned();
                self.i += 1;
                Ok(Param::Str(raw))
            }
            b'"' => {
                self.i += 1;
                let st = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'"' {
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    return self.err("unterminated binary");
                }
                let raw = String::from_utf8_lossy(&self.s[st..self.i]).into_owned();
                self.i += 1;
                Ok(Param::Binary(raw))
            }
            b'.' if self
                .s
                .get(self.i + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_') =>
            {
                self.i += 1;
                let st = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'.' {
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    return self.err("unterminated enumeration");
                }
                let e = String::from_utf8_lossy(&self.s[st..self.i])
                    .trim()
                    .to_string();
                self.i += 1;
                Ok(Param::Enum(e))
            }
            b'(' => {
                self.i += 1;
                Ok(Param::List(self.param_list_rest()?))
            }
            b'-' | b'+' | b'0'..=b'9' | b'.' => self.number(),
            c if c.is_ascii_alphabetic() || c == b'!' => {
                let name = self.keyword()?.to_string();
                self.expect(b'(')?;
                let inner = self.param_list_rest()?;
                let v = if inner.len() == 1 {
                    inner.into_iter().next().unwrap()
                } else {
                    Param::List(inner)
                };
                Ok(Param::Typed(name, Box::new(v)))
            }
            _ => self.err(format!("unexpected character '{}'", c as char)),
        }
    }

    fn number(&mut self) -> Result<Param, ParseError> {
        let st = self.i;
        if matches!(self.s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut real = false;
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'0'..=b'9' => self.i += 1,
                b'.' => {
                    real = true;
                    self.i += 1
                }
                b'E' | b'e' => {
                    real = true;
                    self.i += 1;
                    if self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+') {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
        let txt = std::str::from_utf8(&self.s[st..self.i]).unwrap();
        if real {
            // "1." and ".5" are not valid Rust floats in every form; normalise.
            let mut t = txt.replace("E", "e");
            if t.contains(".e") {
                t = t.replace(".e", ".0e");
            }
            if t.ends_with('.') {
                t.push('0');
            }
            match t.parse::<f64>() {
                Ok(v) => Ok(Param::Real(v)),
                Err(_) => self.err(format!("bad real '{txt}'")),
            }
        } else {
            match txt.parse::<i64>() {
                Ok(v) => Ok(Param::Int(v)),
                Err(_) => self.err(format!("bad integer '{txt}'")),
            }
        }
    }

    /// Parse `a, b, c)` – the opening parenthesis has been consumed.
    fn param_list_rest(&mut self) -> Result<Vec<Param>, ParseError> {
        let mut v = Vec::new();
        if self.peek()? == Some(b')') {
            self.i += 1;
            return Ok(v);
        }
        loop {
            v.push(self.param()?);
            match self.peek()? {
                Some(b',') => self.i += 1,
                Some(b')') => {
                    self.i += 1;
                    return Ok(v);
                }
                _ => return self.err("expected ',' or ')' in parameter list"),
            }
        }
    }

    fn part(&mut self) -> Result<Part, ParseError> {
        let name = self.keyword()?.to_string();
        self.expect(b'(')?;
        let params = self.param_list_rest()?;
        Ok(Part { name, params })
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// Parse a complete Part 21 exchange structure.
pub fn parse(text: &str) -> Result<StepFile, ParseError> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
    };
    let kw = p.keyword()?;
    if kw != "ISO-10303-21" {
        return p.err("missing ISO-10303-21 start token");
    }
    p.expect(b';')?;
    let kw = p.keyword()?;
    if kw != "HEADER" {
        return p.err("missing HEADER section");
    }
    p.expect(b';')?;
    let mut file = StepFile::default();
    loop {
        p.ws()?;
        if p.s[p.i..].starts_with(b"ENDSEC") {
            p.keyword()?;
            p.expect(b';')?;
            break;
        }
        let part = p.part()?;
        p.expect(b';')?;
        file.header.push(part);
    }
    loop {
        let kw = p.keyword()?;
        match kw {
            "END-ISO-10303-21" => {
                p.expect(b';')?;
                break;
            }
            "DATA" => {
                if p.peek()? == Some(b'(') {
                    p.i += 1;
                    p.param_list_rest()?; // AP 2 data section parameters – ignored
                }
                p.expect(b';')?;
                loop {
                    match p.peek()? {
                        Some(b'#') => {
                            p.i += 1;
                            let id = p.uint()?;
                            p.expect(b'=')?;
                            let rec = if p.peek()? == Some(b'(') {
                                p.i += 1;
                                let mut parts = Vec::new();
                                while p.peek()? != Some(b')') {
                                    if p.peek()?.is_none() {
                                        return p.err("unterminated complex instance");
                                    }
                                    parts.push(p.part()?);
                                }
                                p.i += 1;
                                Record::Complex(parts)
                            } else {
                                Record::Simple(p.part()?)
                            };
                            p.expect(b';')?;
                            if file.entities.insert(id, rec).is_some() {
                                return p.err(format!("duplicate instance id #{id}"));
                            }
                        }
                        Some(_) => {
                            let kw = p.keyword()?;
                            if kw != "ENDSEC" {
                                return p.err(format!("expected instance or ENDSEC, got {kw}"));
                            }
                            p.expect(b';')?;
                            break;
                        }
                        None => return p.err("unterminated DATA section"),
                    }
                }
            }
            other => return p.err(format!("unexpected section keyword {other}")),
        }
    }
    Ok(file)
}

/// Encode a Rust string as STEP string content (without the quotes).
pub fn encode_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut wide: Vec<u16> = Vec::new();
    let flush = |out: &mut String, wide: &mut Vec<u16>| {
        if !wide.is_empty() {
            out.push_str("\\X2\\");
            for w in wide.iter() {
                let _ = write!(out, "{w:04X}");
            }
            out.push_str("\\X0\\");
            wide.clear();
        }
    };
    for c in s.chars() {
        if c.is_ascii() && !c.is_ascii_control() {
            flush(&mut out, &mut wide);
            match c {
                '\'' => out.push_str("''"),
                '\\' => out.push_str("\\\\"),
                _ => out.push(c),
            }
        } else if c.is_ascii_control() {
            flush(&mut out, &mut wide);
        } else {
            let mut buf = [0u16; 2];
            wide.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    flush(&mut out, &mut wide);
    out
}

/// Format a real the way Part 21 requires (always a decimal point).
pub fn fmt_real(v: f64, out: &mut String) {
    if !v.is_finite() {
        out.push_str("0.");
        return;
    }
    let a = v.abs();
    if a == 0.0 {
        out.push_str("0.");
    } else if (1e-4..1e15).contains(&a) {
        let s = format!("{v}");
        out.push_str(&s);
        if !s.contains('.') {
            out.push('.');
        }
    } else {
        let s = format!("{v:E}"); // e.g. 1.5E-7 or 1E-7
        let (m, e) = s.split_once('E').unwrap();
        out.push_str(m);
        if !m.contains('.') {
            out.push('.');
        }
        out.push('E');
        out.push_str(e);
    }
}

fn write_param(p: &Param, out: &mut String) {
    match p {
        Param::Ref(r) => {
            let _ = write!(out, "#{r}");
        }
        Param::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Param::Real(r) => fmt_real(*r, out),
        Param::Str(s) => {
            out.push('\'');
            out.push_str(s);
            out.push('\'');
        }
        Param::Enum(e) => {
            out.push('.');
            out.push_str(e);
            out.push('.');
        }
        Param::Binary(b) => {
            out.push('"');
            out.push_str(b);
            out.push('"');
        }
        Param::List(l) => {
            out.push('(');
            write_params(l, out);
            out.push(')');
        }
        Param::Typed(n, v) => {
            out.push_str(n);
            out.push('(');
            write_param(v, out);
            out.push(')');
        }
        Param::Unset => out.push('$'),
        Param::Derived => out.push('*'),
    }
}

fn write_params(ps: &[Param], out: &mut String) {
    for (i, p) in ps.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_param(p, out);
    }
}

fn write_part(p: &Part, out: &mut String) {
    out.push_str(&p.name);
    out.push('(');
    write_params(&p.params, out);
    out.push(')');
}

/// Serialise one record (right-hand side of `#id=`).
pub fn write_record(r: &Record, out: &mut String) {
    match r {
        Record::Simple(p) => write_part(p, out),
        Record::Complex(ps) => {
            out.push('(');
            for p in ps {
                write_part(p, out);
            }
            out.push(')');
        }
    }
}

impl fmt::Display for StepFile {
    /// Serialise the whole exchange structure (`to_string()` gives the file text).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_step())
    }
}

impl StepFile {
    /// Serialise the whole exchange structure.
    pub fn to_step(&self) -> String {
        let mut out = String::with_capacity(64 * self.entities.len() + 512);
        out.push_str("ISO-10303-21;\nHEADER;\n");
        for h in &self.header {
            write_part(h, &mut out);
            out.push_str(";\n");
        }
        out.push_str("ENDSEC;\nDATA;\n");
        for (id, r) in &self.entities {
            let _ = write!(out, "#{id}=");
            write_record(r, &mut out);
            out.push_str(";\n");
        }
        out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
        out
    }

    /// Standard AP214 header.
    pub fn ap214_header(name: &str, timestamp: &str) -> Vec<Part> {
        vec![
            Part {
                name: "FILE_DESCRIPTION".into(),
                params: vec![
                    Param::List(vec![Param::text("Tracetium PCB assembly")]),
                    Param::Str("2;1".into()),
                ],
            },
            Part {
                name: "FILE_NAME".into(),
                params: vec![
                    Param::text(name),
                    Param::text(timestamp),
                    Param::List(vec![Param::Str(String::new())]),
                    Param::List(vec![Param::Str(String::new())]),
                    Param::text("tr-3d"),
                    Param::text("Tracetium"),
                    Param::Str(String::new()),
                ],
            },
            Part {
                name: "FILE_SCHEMA".into(),
                params: vec![Param::List(vec![Param::text(
                    "AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }",
                )])],
            },
        ]
    }

    /// Ids of all instances whose record has the given (leaf) type.
    pub fn ids_of<'a>(&'a self, name: &'a str) -> impl Iterator<Item = u64> + 'a {
        self.entities
            .iter()
            .filter(move |(_, r)| r.is(name))
            .map(|(id, _)| *id)
    }

    pub fn get(&self, id: u64) -> Option<&Record> {
        self.entities.get(&id)
    }

    pub fn max_id(&self) -> u64 {
        self.entities.keys().next_back().copied().unwrap_or(0)
    }

    /// Count instances by type name (complex instances count each leaf).
    pub fn type_histogram(&self) -> BTreeMap<String, usize> {
        let mut h = BTreeMap::new();
        for r in self.entities.values() {
            for n in r.type_names() {
                *h.entry(n.to_string()).or_insert(0) += 1;
            }
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('x'),'2;1');\nFILE_NAME('a','b',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n/* c */#1=CARTESIAN_POINT('it''s',(0.,1.5E-3,-2.));\n#2=( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );\n#3=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#2,'d','c');\n#4=X(\"0F\",$,(#1,#3),.T.,7);\nENDSEC;\nEND-ISO-10303-21;\n";

    #[test]
    fn parse_small() {
        let f = parse(SMALL).unwrap();
        assert_eq!(f.header.len(), 3);
        assert_eq!(f.entities.len(), 4);
        let p = f.get(1).unwrap();
        assert_eq!(p.name(), Some("CARTESIAN_POINT"));
        assert_eq!(p.params()[0], Param::Str("it''s".into()));
        assert_eq!(p.params()[1].as_list().unwrap()[1], Param::Real(1.5e-3));
        assert!(matches!(f.get(2), Some(Record::Complex(v)) if v.len() == 3));
        let u = f.get(3).unwrap();
        assert_eq!(
            u.params()[0],
            Param::Typed("LENGTH_MEASURE".into(), Box::new(Param::Real(1e-7)))
        );
    }

    #[test]
    fn roundtrip() {
        let f = parse(SMALL).unwrap();
        let s = f.to_string();
        let g = parse(&s).unwrap();
        assert_eq!(f, g);
    }

    #[test]
    fn reals() {
        let mut s = String::new();
        for v in [0.0, 1.0, -2.5, 1e-7, 1.25e20, 0.1, 123456.0] {
            s.clear();
            fmt_real(v, &mut s);
            assert!(s.contains('.'), "{s}");
            let back = parse(&format!(
                "ISO-10303-21;HEADER;ENDSEC;DATA;#1=A({s});ENDSEC;END-ISO-10303-21;"
            ))
            .unwrap();
            assert_eq!(back.get(1).unwrap().params()[0], Param::Real(v), "{s}");
        }
    }

    #[test]
    fn errors() {
        assert!(parse("ISO-10303-21;HEADER;ENDSEC;DATA;#1=A(#2;ENDSEC;END-ISO-10303-21;").is_err());
        assert!(
            parse("ISO-10303-21;HEADER;ENDSEC;DATA;#1=A();#1=B();ENDSEC;END-ISO-10303-21;")
                .is_err()
        );
        assert!(parse("HEADER;").is_err());
    }

    #[test]
    fn encode() {
        assert_eq!(encode_string("a'b"), "a''b");
        assert_eq!(encode_string("µ"), "\\X2\\00B5\\X0\\");
    }
}
