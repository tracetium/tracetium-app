//! Query language of rule scopes (RefEDA query text), parsed into an [`Expr`] tree and evaluated three-valued over
//! what is known about one object ([`Facts`]). Since 0.22.0 (QUEUE Q-041, phase 1).
//!
//! Grammar, highest precedence first (the reference documents a Pascal-like order): brackets · `Not`, unary `-` ·
//! `^ * / Div Mod And` · `+ - Or Xor` · `= <> < > <= >= Like Between … And …` · `&& ||`; equal levels left to right.
//! `And` binds tighter than a comparison, so `Net = 'A' And Layer = 'B'` needs brackets around the comparisons –
//! exactly as in the reference. Strings are single-quoted, a quote inside a string is doubled (`''`). Keywords and
//! names are case-insensitive.
//!
//! Evaluation never guesses: a name this module does not evaluate, or a fact the caller does not know, gives `None`
//! ("not evaluated"); `And` / `Or` use three-valued logic so a definite side still decides. A syntax error is a
//! [`QueryError`] with the 1-based column. Open points (UNVERIFIED against the reference): string comparison of names
//! is exact here (case-sensitive), `Like` is case-insensitive; a bare length compared with a number is not evaluated
//! (the documentation gives two different unit rules) – wrap the field in `AsMM(…)` / `AsMils(…)`.

use crate::layer::{Layer, Side};
use crate::units::{to_mil, to_mm, Coord};

/// A value during evaluation.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Num(f64),
    /// A length field that was not converted by `AsMM` / `AsMils` yet.
    Len(Coord),
    Str(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    UnterminatedString,
    UnexpectedChar,
    UnexpectedToken,
    UnexpectedEnd,
    MissingCloseParen,
    Empty,
}

/// Syntax error of a query: what, where (1-based column, in characters) and the offending text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    pub kind: ErrorKind,
    pub column: usize,
    pub token: String,
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let c = self.column;
        match self.kind {
            ErrorKind::UnterminatedString => write!(f, "column {c}: missing closing quote"),
            ErrorKind::UnexpectedChar => {
                write!(f, "column {c}: unexpected character \"{}\"", self.token)
            }
            ErrorKind::UnexpectedToken => write!(f, "column {c}: unexpected \"{}\"", self.token),
            ErrorKind::UnexpectedEnd => write!(f, "column {c}: the expression ends too early"),
            ErrorKind::MissingCloseParen => write!(f, "column {c}: \")\" expected"),
            ErrorKind::Empty => write!(f, "the expression is empty"),
        }
    }
}

impl std::error::Error for QueryError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    And,
    Or,
    Xor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Like,
    Add,
    Sub,
    Mul,
    Div,
    IntDiv,
    Mod,
    Pow,
}

/// Parsed query.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Bool(bool),
    Num(f64),
    Str(String),
    /// A keyword or function: lower-case name, arguments (empty for a bare keyword), 1-based column.
    Call {
        name: String,
        args: Vec<Expr>,
        column: usize,
    },
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// `value Between low And high` (inclusive).
    Between(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Num(f64),
    Sym(&'static str),
}

fn lex(q: &str) -> Result<Vec<(Tok, usize)>, QueryError> {
    let c: Vec<char> = q.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let err = |kind, i: usize, token: String| QueryError {
        kind,
        column: i + 1,
        token,
    };
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '\'' {
            let start = i;
            let mut s = String::new();
            i += 1;
            loop {
                match c.get(i) {
                    None => return Err(err(ErrorKind::UnterminatedString, start, s)),
                    Some('\'') if c.get(i + 1) == Some(&'\'') => {
                        s.push('\'');
                        i += 2;
                    }
                    Some('\'') => {
                        i += 1;
                        break;
                    }
                    Some(x) => {
                        s.push(*x);
                        i += 1;
                    }
                }
            }
            out.push((Tok::Str(s), start + 1));
        } else if ch.is_ascii_digit()
            || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let mut j = i + 1;
                if j < c.len() && (c[j] == '+' || c[j] == '-') {
                    j += 1;
                }
                if j < c.len() && c[j].is_ascii_digit() {
                    while j < c.len() && c[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let text: String = c[start..i].iter().collect();
            match text.parse::<f64>() {
                Ok(v) => out.push((Tok::Num(v), start + 1)),
                Err(_) => return Err(err(ErrorKind::UnexpectedToken, start, text)),
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push((Tok::Word(c[start..i].iter().collect()), start + 1));
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let sym = match two.as_str() {
                "<>" => Some("<>"),
                "<=" => Some("<="),
                ">=" => Some(">="),
                "&&" => Some("&&"),
                "||" => Some("||"),
                _ => None,
            };
            if let Some(s) = sym {
                out.push((Tok::Sym(s), i + 1));
                i += 2;
                continue;
            }
            let s = match ch {
                '(' => "(",
                ')' => ")",
                ',' => ",",
                '=' => "=",
                '<' => "<",
                '>' => ">",
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                '^' => "^",
                _ => return Err(err(ErrorKind::UnexpectedChar, i, ch.to_string())),
            };
            out.push((Tok::Sym(s), i + 1));
            i += 1;
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<(Tok, usize)>,
    p: usize,
    end: usize,
    /// Inside `Between low And high`: the `And` belongs to the range.
    no_and: bool,
}

impl Parser {
    fn word(&self, w: &str) -> bool {
        matches!(self.t.get(self.p), Some((Tok::Word(x), _)) if x.eq_ignore_ascii_case(w))
    }
    fn sym(&self, s: &str) -> bool {
        matches!(self.t.get(self.p), Some((Tok::Sym(x), _)) if *x == s)
    }
    fn fail<T>(&self) -> Result<T, QueryError> {
        Err(match self.t.get(self.p) {
            Some((t, col)) => QueryError {
                kind: ErrorKind::UnexpectedToken,
                column: *col,
                token: match t {
                    Tok::Word(w) => w.clone(),
                    Tok::Str(s) => format!("'{s}'"),
                    Tok::Num(n) => n.to_string(),
                    Tok::Sym(s) => (*s).to_string(),
                },
            },
            None => QueryError {
                kind: ErrorKind::UnexpectedEnd,
                column: self.end,
                token: String::new(),
            },
        })
    }
    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, Box::new(a), Box::new(b))
    }
    // `&&` `||`
    fn level0(&mut self) -> Result<Expr, QueryError> {
        let mut a = self.level1()?;
        loop {
            let op = if self.sym("&&") {
                BinOp::And
            } else if self.sym("||") {
                BinOp::Or
            } else {
                return Ok(a);
            };
            self.p += 1;
            a = Self::bin(op, a, self.level1()?);
        }
    }
    // comparisons
    fn level1(&mut self) -> Result<Expr, QueryError> {
        let mut a = self.level2()?;
        loop {
            if self.word("between") {
                self.p += 1;
                let saved = std::mem::replace(&mut self.no_and, true);
                let lo = self.level2();
                let lo = match lo {
                    Ok(x) => x,
                    Err(e) => {
                        self.no_and = saved;
                        return Err(e);
                    }
                };
                if !self.word("and") {
                    self.no_and = saved;
                    return self.fail();
                }
                self.p += 1;
                let hi = self.level2();
                self.no_and = saved;
                a = Expr::Between(Box::new(a), Box::new(lo), Box::new(hi?));
                continue;
            }
            let op = if self.word("like") {
                BinOp::Like
            } else if self.sym("=") {
                BinOp::Eq
            } else if self.sym("<>") {
                BinOp::Ne
            } else if self.sym("<=") {
                BinOp::Le
            } else if self.sym(">=") {
                BinOp::Ge
            } else if self.sym("<") {
                BinOp::Lt
            } else if self.sym(">") {
                BinOp::Gt
            } else {
                return Ok(a);
            };
            self.p += 1;
            a = Self::bin(op, a, self.level2()?);
        }
    }
    // `+ - Or Xor`
    fn level2(&mut self) -> Result<Expr, QueryError> {
        let mut a = self.level3()?;
        loop {
            let op = if self.sym("+") {
                BinOp::Add
            } else if self.sym("-") {
                BinOp::Sub
            } else if self.word("or") {
                BinOp::Or
            } else if self.word("xor") {
                BinOp::Xor
            } else {
                return Ok(a);
            };
            self.p += 1;
            a = Self::bin(op, a, self.level3()?);
        }
    }
    // `^ * / Div Mod And`
    fn level3(&mut self) -> Result<Expr, QueryError> {
        let mut a = self.level4()?;
        loop {
            let op = if self.sym("*") {
                BinOp::Mul
            } else if self.sym("/") {
                BinOp::Div
            } else if self.sym("^") {
                BinOp::Pow
            } else if self.word("div") {
                BinOp::IntDiv
            } else if self.word("mod") {
                BinOp::Mod
            } else if self.word("and") && !self.no_and {
                BinOp::And
            } else {
                return Ok(a);
            };
            self.p += 1;
            a = Self::bin(op, a, self.level4()?);
        }
    }
    // `Not`, unary minus
    fn level4(&mut self) -> Result<Expr, QueryError> {
        if self.word("not") {
            self.p += 1;
            return Ok(Expr::Not(Box::new(self.level4()?)));
        }
        if self.sym("-") {
            self.p += 1;
            return Ok(Expr::Neg(Box::new(self.level4()?)));
        }
        self.atom()
    }
    fn close(&mut self) -> Result<(), QueryError> {
        if self.sym(")") {
            self.p += 1;
            return Ok(());
        }
        Err(QueryError {
            kind: ErrorKind::MissingCloseParen,
            column: self.t.get(self.p).map_or(self.end, |x| x.1),
            token: String::new(),
        })
    }
    fn atom(&mut self) -> Result<Expr, QueryError> {
        let Some((tok, col)) = self.t.get(self.p).cloned() else {
            return self.fail();
        };
        match tok {
            Tok::Sym("(") => {
                self.p += 1;
                let saved = std::mem::replace(&mut self.no_and, false);
                let e = self.level0();
                self.no_and = saved;
                let e = e?;
                self.close()?;
                Ok(e)
            }
            Tok::Num(n) => {
                self.p += 1;
                Ok(Expr::Num(n))
            }
            Tok::Str(s) => {
                self.p += 1;
                Ok(Expr::Str(s))
            }
            Tok::Word(w) => {
                let lw = w.to_ascii_lowercase();
                if matches!(
                    lw.as_str(),
                    "and" | "or" | "xor" | "not" | "div" | "mod" | "like" | "between"
                ) {
                    return self.fail();
                }
                self.p += 1;
                if lw == "true" || lw == "false" {
                    return Ok(Expr::Bool(lw == "true"));
                }
                let mut args = Vec::new();
                if self.sym("(") {
                    self.p += 1;
                    let saved = std::mem::replace(&mut self.no_and, false);
                    let r = (|| {
                        if !self.sym(")") {
                            loop {
                                args.push(self.level0()?);
                                if self.sym(",") {
                                    self.p += 1;
                                } else {
                                    break;
                                }
                            }
                        }
                        self.close()
                    })();
                    self.no_and = saved;
                    r?;
                }
                Ok(Expr::Call {
                    name: lw,
                    args,
                    column: col,
                })
            }
            Tok::Sym(_) => self.fail(),
        }
    }
}

/// Parse a query.
pub fn parse(q: &str) -> Result<Expr, QueryError> {
    let t = lex(q)?;
    if t.is_empty() {
        return Err(QueryError {
            kind: ErrorKind::Empty,
            column: 1,
            token: String::new(),
        });
    }
    let mut p = Parser {
        t,
        p: 0,
        end: q.chars().count() + 1,
        no_and: false,
    };
    let e = p.level0()?;
    if p.p != p.t.len() {
        return p.fail();
    }
    Ok(e)
}

/// What is known about one object. The first block is always known (`None` / empty = "has none"); every field of the
/// second block is `None` when the caller does not know it, and a query that needs it is then not evaluated.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts<'a> {
    /// Net name; `None` = no net.
    pub net: Option<&'a str>,
    /// Net classes of the net.
    pub net_classes: &'a [&'a str],
    /// Designator of the owning component; `None` = free primitive.
    pub component: Option<&'a str>,
    /// Differential pair of the net; `None` = not in a pair.
    pub diff_pair: Option<&'a str>,

    /// Object kind: "Pad" (through-hole), "SMDPad", "Via", "Track", "Arc", "Fill", "Region", "Cutout" (polygon
    /// cut-out region), "BoardCutout", "Polygon", "Text", "Component", "Object" (anything else).
    pub kind: Option<&'a str>,
    /// The object's layer.
    pub layer: Option<Layer>,
    /// Number of copper layers of the board (to tell the bottom layer from a mid layer).
    pub copper_count: Option<u8>,
    /// The object's layer by the name the board gives it (custom names of the stack).
    pub layer_name: Option<&'a str>,
    /// Names of every layer the object has a shape on (a through-hole pad: all copper layers).
    pub exists_on: Option<&'a [&'a str]>,
    pub footprint: Option<&'a str>,
    pub component_classes: Option<&'a [&'a str]>,
    /// Full pad name `Designator-Pad`.
    pub pad_name: Option<&'a str>,
    pub pad_classes: Option<&'a [&'a str]>,
    /// The polygon pour this primitive belongs to: `Some(None)` = none, `Some(Some(name))` = that pour.
    pub polygon: Option<Option<&'a str>>,
    pub diff_pair_classes: Option<&'a [&'a str]>,
    pub keepout: Option<bool>,
    pub locked: Option<bool>,
    /// Name property (net, component designator, pad full name, polygon name …).
    pub name: Option<&'a str>,
    pub width: Option<Coord>,
    pub hole: Option<Coord>,
    pub via_size: Option<Coord>,
    pub net_pin_count: Option<u32>,
    pub comp_pin_count: Option<u32>,
    /// Extra names of the caller, asked first for every bare keyword (lower case, no arguments) – the attribute
    /// rows of Find Similar Objects behind a Filter panel expression (QUEUE Q-124). `None` from it = not its name.
    pub ext: Option<Ext<'a>>,
}

/// Resolver of caller-defined bare keywords (see [`Facts::ext`]).
#[derive(Clone, Copy)]
pub struct Ext<'a>(pub &'a dyn Fn(&str) -> Option<Value>);

impl std::fmt::Debug for Ext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ext(..)")
    }
}

/// Wildcard match: `*` = any run, `?` = one character.
pub fn wildcard(pattern: &str, text: &str, ignore_case: bool) -> bool {
    let norm = |s: &str| -> Vec<char> {
        if ignore_case {
            s.chars().flat_map(char::to_lowercase).collect()
        } else {
            s.chars().collect()
        }
    };
    let (p, t) = (norm(pattern), norm(text));
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// A name argument against a value: wildcards when the pattern has any, else exact.
fn name_match(pattern: &str, text: &str) -> bool {
    if pattern.contains(['*', '?']) {
        wildcard(pattern, text, false)
    } else {
        pattern == text
    }
}

/// Layer names compare without case, blanks and hyphens ("TopLayer" = "Top Layer", "MultiLayer" = "Multi-Layer").
fn layer_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

fn or3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}
fn and3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

fn truth(v: Option<Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(b),
        Value::Str(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::Str(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Num(n) => Some(*n),
        Value::Str(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A string that is a length with its unit (`0.254mm`, `10mil`, `1.5 mm`) – how Find Similar Objects shows lengths
/// (QUEUE Q-124). Other strings: `None`.
pub fn length_text(s: &str) -> Option<Coord> {
    let t = s.trim();
    let lower = t.to_ascii_lowercase();
    let (num, unit) = match lower.strip_suffix("mm") {
        Some(n) => (n, 1),
        None => (lower.strip_suffix("mil")?, 2),
    };
    let v: f64 = num.trim().parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some(if unit == 1 {
        crate::units::mm(v)
    } else {
        crate::units::mil(v)
    })
}

fn compare(op: BinOp, a: &Value, b: &Value) -> Option<bool> {
    use std::cmp::Ordering::*;
    let ord = match (a, b) {
        (Value::Bool(_), _) | (_, Value::Bool(_)) => {
            let (x, y) = (truth(Some(a.clone()))?, truth(Some(b.clone()))?);
            return match op {
                BinOp::Eq => Some(x == y),
                BinOp::Ne => Some(x != y),
                _ => None,
            };
        }
        (Value::Len(x), Value::Len(y)) => x.cmp(y),
        // a length field against a length written with its unit ('0.254mm', '10mil' – Q-124)
        (Value::Len(x), Value::Str(y)) => x.cmp(&length_text(y)?),
        (Value::Str(x), Value::Len(y)) => length_text(x)?.cmp(y),
        (Value::Len(_), _) | (_, Value::Len(_)) => return None,
        // two lengths with units compare by length, so '0.254mm' = '10mil' (Q-124)
        (Value::Str(x), Value::Str(y)) => match (length_text(x), length_text(y)) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => x.as_str().cmp(y.as_str()),
        },
        _ => number(a)?.partial_cmp(&number(b)?)?,
    };
    Some(match op {
        BinOp::Eq => ord == Equal,
        BinOp::Ne => ord != Equal,
        BinOp::Lt => ord == Less,
        BinOp::Le => ord != Greater,
        BinOp::Gt => ord == Greater,
        BinOp::Ge => ord != Less,
        _ => return None,
    })
}

impl Expr {
    /// Is the value the same for every object? Literals, operators and the system functions over such values are;
    /// a keyword, a field or a function of the object is not (QUEUE Q-384: `IIF(InNet('GND'), 'HV', 'LV')`).
    pub fn is_constant(&self) -> bool {
        match self {
            Expr::Bool(_) | Expr::Num(_) | Expr::Str(_) => true,
            Expr::Not(a) | Expr::Neg(a) => a.is_constant(),
            Expr::Bin(_, a, b) => a.is_constant() && b.is_constant(),
            Expr::Between(a, b, c) => [a, b, c].into_iter().all(|x| x.is_constant()),
            Expr::Call { name, args, .. } => {
                args.iter().all(Expr::is_constant)
                    && system(name, args, &Facts::default()).is_some()
            }
        }
    }

    /// Does the object match? `None` = cannot be decided from `f` (or the query is not boolean).
    pub fn matches(&self, f: &Facts) -> Option<bool> {
        truth(self.eval(f))
    }

    /// Every keyword / function name used (lower case) with its column.
    pub fn names(&self) -> Vec<(&str, usize)> {
        fn walk<'e>(e: &'e Expr, out: &mut Vec<(&'e str, usize)>) {
            match e {
                Expr::Call { name, args, column } => {
                    out.push((name.as_str(), *column));
                    args.iter().for_each(|a| walk(a, out));
                }
                Expr::Not(a) | Expr::Neg(a) => walk(a, out),
                Expr::Bin(_, a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                Expr::Between(a, b, c) => {
                    walk(a, out);
                    walk(b, out);
                    walk(c, out);
                }
                Expr::Bool(_) | Expr::Num(_) | Expr::Str(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    /// Names that are not in the keyword catalogue ([`is_known_name`]) – most likely typing errors.
    pub fn unknown_names(&self) -> Vec<(&str, usize)> {
        self.names()
            .into_iter()
            .filter(|(n, _)| !is_known_name(n))
            .collect()
    }

    /// Evaluate. `None` = not evaluated.
    pub fn eval(&self, f: &Facts) -> Option<Value> {
        match self {
            Expr::Bool(b) => Some(Value::Bool(*b)),
            Expr::Num(n) => Some(Value::Num(*n)),
            Expr::Str(s) => Some(Value::Str(s.clone())),
            Expr::Not(a) => truth(a.eval(f)).map(|b| Value::Bool(!b)),
            Expr::Neg(a) => match a.eval(f)? {
                Value::Num(n) => Some(Value::Num(-n)),
                Value::Len(l) => Some(Value::Len(-l)),
                _ => None,
            },
            Expr::Between(v, lo, hi) => {
                let (v, lo, hi) = (v.eval(f)?, lo.eval(f)?, hi.eval(f)?);
                and3(compare(BinOp::Ge, &v, &lo), compare(BinOp::Le, &v, &hi)).map(Value::Bool)
            }
            Expr::Bin(op, a, b) => match op {
                BinOp::And => and3(truth(a.eval(f)), truth(b.eval(f))).map(Value::Bool),
                BinOp::Or => or3(truth(a.eval(f)), truth(b.eval(f))).map(Value::Bool),
                BinOp::Xor => Some(Value::Bool(truth(a.eval(f))? != truth(b.eval(f))?)),
                BinOp::Like => match (a.eval(f)?, b.eval(f)?) {
                    (Value::Str(t), Value::Str(p)) => Some(Value::Bool(wildcard(&p, &t, true))),
                    _ => None,
                },
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    compare(*op, &a.eval(f)?, &b.eval(f)?).map(Value::Bool)
                }
                _ => {
                    let (x, y) = (number(&a.eval(f)?)?, number(&b.eval(f)?)?);
                    let r = match op {
                        BinOp::Add => x + y,
                        BinOp::Sub => x - y,
                        BinOp::Mul => x * y,
                        BinOp::Div if y != 0.0 => x / y,
                        BinOp::IntDiv if y != 0.0 => (x / y).trunc(),
                        BinOp::Mod if y != 0.0 => x % y,
                        BinOp::Pow => x.powf(y),
                        _ => return None,
                    };
                    Some(Value::Num(r))
                }
            },
            Expr::Call { name, args, .. } => call(name, args, f),
        }
    }
}

fn strings(args: &[Expr], f: &Facts) -> Option<Vec<String>> {
    args.iter()
        .map(|a| match a.eval(f)? {
            Value::Str(s) => Some(s),
            _ => None,
        })
        .collect()
}

fn kind_is(f: &Facts, names: &[&str]) -> Option<Value> {
    let k = f.kind?;
    Some(Value::Bool(names.iter().any(|n| k.eq_ignore_ascii_case(n))))
}

fn on_layer_name(f: &Facts, wanted: &str) -> Option<bool> {
    let w = layer_key(wanted);
    if let Some(n) = f.layer_name {
        return Some(layer_key(n) == w);
    }
    let l = f.layer?;
    // without the board's own names only the default names are certain
    let n = f.copper_count?;
    if layer_key(&l.default_name(n)) == w {
        return Some(true);
    }
    // a default name of ANOTHER layer of the same board is a certain "no"; a custom name cannot be judged
    let other_default = (0..n)
        .map(Layer::Copper)
        .chain([
            Layer::MultiLayer,
            Layer::KeepOut,
            Layer::Overlay(Side::Top),
            Layer::Overlay(Side::Bottom),
            Layer::Paste(Side::Top),
            Layer::Paste(Side::Bottom),
            Layer::SolderMask(Side::Top),
            Layer::SolderMask(Side::Bottom),
        ])
        .any(|x| x != l && layer_key(&x.default_name(n)) == w);
    other_default.then_some(false)
}

fn call(name: &str, args: &[Expr], f: &Facts) -> Option<Value> {
    let b = |v: bool| Some(Value::Bool(v));
    let n = args.len();
    let layer = f.layer;
    let bottom = f.copper_count.map(|c| c.saturating_sub(1));
    if n == 0 {
        if let Some(v) = f.ext.and_then(|x| (x.0)(name)) {
            return Some(v);
        }
    }
    match (name, n) {
        ("all", 0) => b(true),
        // object types
        ("ispad", 0) => kind_is(f, &["Pad", "SMDPad"]),
        ("issmdpad" | "issmtpin", 0) => kind_is(f, &["SMDPad"]),
        ("isthrupin", 0) => kind_is(f, &["Pad"]),
        ("isvia", 0) => kind_is(f, &["Via"]),
        ("istrack", 0) => kind_is(f, &["Track"]),
        ("isarc", 0) => kind_is(f, &["Arc"]),
        ("isfill", 0) => kind_is(f, &["Fill"]),
        ("isregion", 0) => kind_is(f, &["Region", "Cutout", "BoardCutout"]),
        ("iscopperregion", 0) => kind_is(f, &["Region"]),
        ("iscutoutregion", 0) => kind_is(f, &["Cutout"]),
        ("isboardcutoutregion", 0) => kind_is(f, &["BoardCutout"]),
        ("istext", 0) => kind_is(f, &["Text"]),
        ("ispolygon" | "ispoly", 0) => kind_is(f, &["Polygon"]),
        ("iscomponent", 0) => kind_is(f, &["Component"]),
        // kind-based as before 0.22.0 (the documentation says "net objects with a net" – UNVERIFIED which holds;
        // the reference's own files scope board-outline clearance with `IsElectrical or IsPoly`)
        ("iselectrical", 0) => kind_is(
            f,
            &[
                "Pad", "SMDPad", "Via", "Track", "Arc", "Fill", "Region", "Polygon",
            ],
        ),
        ("iskeepout", 0) => f.keepout.map(Value::Bool),
        ("isfree", 0) => b(f.component.is_none()),
        ("iscomponentprimitive", 0) => b(f.component.is_some()),
        // membership
        ("inanynet", 0) => b(f.net.is_some()),
        ("innet", 1..) => {
            let a = strings(args, f)?;
            b(f.net.is_some_and(|x| a.iter().any(|p| name_match(p, x))))
        }
        ("innetclass", 1) => {
            let a = strings(args, f)?;
            b(f.net_classes.iter().any(|c| name_match(&a[0], c)))
        }
        ("inanycomponent", 0) => b(f.component.is_some()),
        ("incomponent", 1..) => {
            let a = strings(args, f)?;
            b(f.component
                .is_some_and(|x| a.iter().any(|p| name_match(p, x))))
        }
        ("incomponentclass", 1) => {
            let a = strings(args, f)?;
            if f.component.is_none() {
                return b(false);
            }
            b(f.component_classes?.iter().any(|c| name_match(&a[0], c)))
        }
        ("hasfootprint", 1) => {
            let a = strings(args, f)?;
            if f.component.is_none() {
                return b(false);
            }
            b(name_match(&a[0], f.footprint?))
        }
        ("haspad", 1) => {
            let a = strings(args, f)?;
            b(name_match(&a[0], f.pad_name?))
        }
        ("inpadclass", 1) => {
            let a = strings(args, f)?;
            b(f.pad_classes?.iter().any(|c| name_match(&a[0], c)))
        }
        ("inpolygon" | "inpoly", 0) => b(f.polygon?.is_some()),
        ("innamedpolygon", 1) => {
            let a = strings(args, f)?;
            b(f.polygon?.is_some_and(|x| name_match(&a[0], x)))
        }
        ("inanydifferentialpair", 0) => b(f.diff_pair.is_some()),
        ("indifferentialpair", 1..) => {
            let a = strings(args, f)?;
            b(f.diff_pair
                .is_some_and(|x| a.iter().any(|p| name_match(p, x))))
        }
        ("indifferentialpairclass", 1) => {
            let a = strings(args, f)?;
            if f.diff_pair.is_none() {
                return b(false);
            }
            b(f.diff_pair_classes?.iter().any(|c| name_match(&a[0], c)))
        }
        // layers
        ("onlayer", 1) => {
            let a = strings(args, f)?;
            on_layer_name(f, &a[0]).map(Value::Bool)
        }
        ("existsonlayer", 1) => {
            let a = strings(args, f)?;
            if let Some(names) = f.exists_on {
                let w = layer_key(&a[0]);
                return b(names.iter().any(|x| layer_key(x) == w));
            }
            match (on_layer_name(f, &a[0]), layer?) {
                (Some(true), _) => b(true),
                // a multi-layer object has shapes on other layers than its own
                (_, Layer::MultiLayer) => None,
                (r, _) => r.map(Value::Bool),
            }
        }
        ("onmultilayer", 0) => b(layer? == Layer::MultiLayer),
        ("ontoplayer", 0) => b(layer? == Layer::Copper(0)),
        ("onbottomlayer", 0) => match layer? {
            Layer::Copper(i) => b(i == bottom?),
            _ => b(false),
        },
        ("onoutside", 0) => match layer? {
            Layer::Copper(0) => b(true),
            Layer::Copper(i) => b(i == bottom?),
            _ => b(false),
        },
        ("oncopper", 0) => b(matches!(layer?, Layer::Copper(_) | Layer::MultiLayer)),
        ("ontopsilkscreen", 0) => b(layer? == Layer::Overlay(Side::Top)),
        ("onbottomsilkscreen", 0) => b(layer? == Layer::Overlay(Side::Bottom)),
        ("onsilkscreen", 0) => b(matches!(layer?, Layer::Overlay(_))),
        ("onmechanical", 0) => b(matches!(layer?, Layer::Mechanical(_))),
        // fields
        ("net" | "n", 0) => Some(Value::Str(f.net.unwrap_or("No Net").to_string())),
        ("component", 0) => Some(Value::Str(f.component.unwrap_or("Free").to_string())),
        ("footprint", 0) => f.footprint.map(|s| Value::Str(s.to_string())),
        ("name", 0) => f.name.map(|s| Value::Str(s.to_string())),
        ("layer" | "l", 0) => f.layer_name.map(|s| Value::Str(s.to_string())),
        ("width" | "w", 0) => f.width.map(Value::Len),
        ("hole" | "holesize" | "holediameter", 0) => f.hole.map(Value::Len),
        ("viasize" | "viadiameter", 0) => f.via_size.map(Value::Len),
        ("netpincount", 0) => f.net_pin_count.map(|v| Value::Num(v as f64)),
        ("comppincount", 0) => f.comp_pin_count.map(|v| Value::Num(v as f64)),
        ("locked", 0) => f.locked.map(Value::Bool),
        ("keepout", 0) => f.keepout.map(Value::Bool),
        ("asmm", 1) => match args[0].eval(f)? {
            Value::Len(l) => Some(Value::Num(to_mm(l))),
            Value::Str(s) => length_text(&s).map(|l| Value::Num(to_mm(l))),
            _ => None,
        },
        ("asmils", 1) => match args[0].eval(f)? {
            Value::Len(l) => Some(Value::Num(to_mil(l))),
            Value::Str(s) => length_text(&s).map(|l| Value::Num(to_mil(l))),
            _ => None,
        },
        _ => system(name, args, f),
    }
}

/// The documentation's global system functions (any editor; QUEUE Q-124): arithmetic, trigonometry (radians),
/// logarithms, aggregates and the string functions. Arguments are numbers or numeric strings. `Random` is not
/// evaluated (a query must give the same answer twice).
fn system(name: &str, args: &[Expr], f: &Facts) -> Option<Value> {
    let num = |k: usize| -> Option<f64> { number(&args.get(k)?.eval(f)?) };
    let all = || -> Option<Vec<f64>> { (0..args.len()).map(num).collect() };
    let n1 = |g: fn(f64) -> f64| -> Option<Value> {
        let v = g(num(0)?);
        v.is_finite().then_some(Value::Num(v))
    };
    let text = |k: usize| -> Option<String> {
        match args.get(k)?.eval(f)? {
            Value::Str(s) => Some(s),
            Value::Num(n) => Some(n.to_string()),
            _ => None,
        }
    };
    match (name, args.len()) {
        ("abs", 1) => n1(f64::abs),
        ("ceil", 1) => n1(f64::ceil),
        ("floor", 1) => n1(f64::floor),
        ("frac", 1) => n1(f64::fract),
        ("int" | "trunc", 1) => n1(f64::trunc),
        // halves away from zero: 5.5 → 6, −5.5 → −6
        ("round", 1) => n1(f64::round),
        ("sign", 1) => n1(|x| {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }),
        ("sqr", 1) => n1(|x| x * x),
        ("sqrt", 1) => n1(f64::sqrt),
        ("zero", 1) => n1(|x| if x == 0.0 { 0.0 } else { 1.0 }),
        ("power", 2) => {
            let v = num(0)?.powf(num(1)?);
            v.is_finite().then_some(Value::Num(v))
        }
        ("sin", 1) => n1(f64::sin),
        ("cos", 1) => n1(f64::cos),
        ("tan", 1) => n1(f64::tan),
        ("cotan", 1) => n1(|x| 1.0 / x.tan()),
        ("asin", 1) => n1(f64::asin),
        ("acos", 1) => n1(f64::acos),
        ("atan", 1) => n1(f64::atan),
        ("sinh", 1) => n1(f64::sinh),
        ("cosh", 1) => n1(f64::cosh),
        ("tanh", 1) => n1(f64::tanh),
        ("exp", 1) => n1(f64::exp),
        ("ln", 1) => n1(f64::ln),
        ("lg", 1) => n1(f64::log10),
        ("log", 1) => n1(f64::log2),
        ("max", 1..) => all()?.into_iter().reduce(f64::max).map(Value::Num),
        ("min", 1..) => all()?.into_iter().reduce(f64::min).map(Value::Num),
        ("sum", 1..) => Some(Value::Num(all()?.into_iter().sum())),
        ("prod", 1..) => Some(Value::Num(all()?.into_iter().product())),
        ("avg", k @ 1..) => Some(Value::Num(all()?.into_iter().sum::<f64>() / k as f64)),
        ("pred", 1) => n1(|x| x - 1.0),
        ("succ", 1) => n1(|x| x + 1.0),
        // IIF(L, A, B) = ((L = True) And A) Or ((L = False) And B)
        ("iif", 3) => match truth(args[0].eval(f))? {
            true => args[1].eval(f),
            false => args[2].eval(f),
        },
        ("length", 1) => Some(Value::Num(text(0)?.chars().count() as f64)),
        // Pos(Substr, S): 1-based index of the first occurrence, 0 when absent, case-sensitive
        ("pos", 2) => {
            let (sub, s) = (text(0)?, text(1)?);
            Some(Value::Num(match s.find(&sub) {
                Some(b) => s[..b].chars().count() as f64 + 1.0,
                None => 0.0,
            }))
        }
        // Copy(S, Index, Count): 1-based; empty past the end, cut when Count reaches beyond it
        ("copy", 3) => {
            let s = text(0)?;
            let (i, c) = (num(1)?, num(2)?);
            if i < 1.0 || c < 0.0 {
                return Some(Value::Str(String::new()));
            }
            Some(Value::Str(
                s.chars().skip(i as usize - 1).take(c as usize).collect(),
            ))
        }
        _ => None,
    }
}

/// Keyword catalogue of the reference's PCB query language (lower case, sorted): names the documentation lists.
/// A name outside it is most likely a typing error; a name inside it that [`Expr::eval`] does not handle is simply
/// "not evaluated". The list is best effort (field names are incomplete) – treat a miss as a warning, not an error.
#[rustfmt::skip]
const KNOWN: &[&str] = &[
    "abs", "acos", "all", "arcradius", "arcstartangle", "arcstopangle", "area", "asin", "asmils", "asmm", "atan",
    "autoassignedname", "autoposition", "avg", "backdrillbottom", "backdrilltop", "bigcolumncount", "bigrowcount",
    "ceil", "channeloffset", "classtype", "color", "columncount", "comment", "compcenterofpadsx",
    "compcenterofpadsy", "compcenterx", "compcentery", "component", "componentinlayerclass", "componenttype",
    "compparametervalue", "comppincount", "comppincount_bottom", "comppincount_internal", "comppincount_surface",
    "comppincount_thruhole", "comppincount_top", "copy", "cos", "cosh", "cotan", "drillpair", "drilltype",
    "existsonlayer", "exp", "floor", "footprint", "footprintparametervalue", "frac", "fromtopad1", "fromtopad2", "h",
    "hascompparameter", "hascompparametervalue", "hascylindermodel", "hasextrudedmodel", "hasfootprint",
    "hasfootprintpad", "hasfootprintparameter", "hasfootprintparametervalue", "hasgenericstepmodel", "hasmask",
    "hasmaskexpansiononlayer", "haspad", "hasparameter", "hasparametervalue", "haspastemask", "hasrectangularhole",
    "hasroundhole", "hasslothole", "hassoldermask", "hasspheremodel", "hassquarehole", "hasstepmodel",
    "hasviafeature", "hasviatype", "hasviolations", "height", "hide", "hole", "holediameter", "holesize", "holetype",
    "id", "iif", "inanycomponent", "inanydifferentialpair", "inanynet", "inanyxsignal", "inbga", "inchannelclass",
    "incomponent", "incomponentclass", "indifferentialpair", "indifferentialpairclass", "indip",
    "indrilllayerpair", "inedgeconnector", "infromto", "infromtoclass", "inlayerclass", "inlayerstackregion",
    "inlcc", "innamedpolygon", "innamedunion", "innet", "innetclass", "inpadclass", "inpga", "inpoly", "inpolygon",
    "inpolygonclass", "inregion", "inregionabsolute", "inregionrelative", "insip", "insmsip", "insmtcomponent",
    "insoic", "instructureclass", "int", "inthrucomponent", "inunion", "inviashielding", "inxsignal",
    "inxsignalclass", "isangulardimension", "isarc", "isassytestpoint", "isbarcodetext", "isbaselinedimension",
    "isbga", "isblindvia", "isboard", "isboardcutoutregion", "isboardoutline", "isbold", "isbondfinger",
    "isbondwire", "isbondwireconnected", "isburiedvia", "iscenterdimension", "ischamferedrectanglepad", "isclass",
    "iscomment", "iscomponent", "iscomponentarc", "iscomponentbody", "iscomponentfill", "iscomponentpad",
    "iscomponentprimitive", "iscomponentselected", "iscomponenttext", "iscomponenttrack", "iscomponentvia",
    "isconnection", "iscoordinate", "iscopperregion", "iscustomshapepad", "iscutoutregion", "isdatamatrixtext",
    "isdatumdimension", "isdesignator", "isdifferentialpair", "isdimension", "isdip", "isedgeconnector",
    "iselectrical", "isembeddedboard", "isfabtestpoint", "isfill", "isfree", "isfromto", "isgraphicalcomponent",
    "ishorizontal", "isitalic", "isjumpercomponent", "iskeepout", "islcc", "isleaderdimension",
    "islineardiameterdimension", "islineardimension", "islinkedtoanypadvialibrary", "islinkedtopadvialibrary",
    "islinkedtopadviatemplate", "ismechanicalcomponent", "ismicrovia", "ismodified", "isnamedpolygon", "isnet",
    "isnetselected", "isnettiecomponent", "isnobomcomponent", "isobjectkind", "isoblique", "isobliquenegative",
    "isobliquepositive", "isoctagonalpad", "isoriginaldimension", "isovalpad", "ispad", "ispadholevalid", "ispga",
    "ispoly", "ispolygon", "isqrcodetext", "isradialdiameterdimension", "isradialdimension", "isrectangularpad",
    "isregion", "isroom", "isroundedrectangularpad", "isroundpad", "isrule", "isselected", "isshieldingvia",
    "issip", "isskipvia", "issmdpad", "issmsip", "issmtcomponent", "issmtpin", "issoic", "issplitplane",
    "issquarepad", "isstackedvia", "isstandardcomponent", "isstitchingvia", "isstroketext", "issubnetjumper",
    "isteardrop", "istestpoint", "istext", "isthrucomponent", "isthrupin", "isthruvia", "istrack",
    "istruetypetext", "isuserrouted", "isvertical", "isvia", "isviolation", "iswire", "isxsignal", "keepout", "kind",
    "l", "layer", "length", "lg", "ln", "locked", "log", "manhat", "max", "min", "mirror", "n", "name",
    "negativenet", "net", "netlength", "netpincount", "netviacount", "objectkind", "onbottom", "onbottomlayer",
    "onbottompaste", "onbottomsilkscreen", "onbottomsoldermask", "oncopper", "ongrid", "oninverted", "onlayer",
    "onmechanical", "onmid", "onmultilayer", "onoutside", "onpaste", "onplane", "onsignal", "onsilkscreen",
    "onsoldermask", "ontop", "ontoplayer", "ontoppaste", "ontopsilkscreen", "ontopsoldermask", "padisplated",
    "padstackmode", "padxoffset", "padyoffset", "parametervalue", "pastemaskexpansion", "pos", "positivenet",
    "power", "pred", "prod", "random", "restricted", "rotation", "round", "rowcount", "rulecategory",
    "ruleenabled", "rulepriority", "ruletype", "sign", "sin", "sinh", "soldermaskexpansion", "sqr", "sqrt",
    "startlayer", "stoplayer", "stringtext", "stringtype", "strtonumber", "strtonumberdef", "succ", "sum", "tan",
    "tanh", "testpoint", "textheight", "textkind", "textwidth", "touchesroom", "tracecopperheight", "traceheight",
    "tracelength", "trunc", "viadiameter", "viasize", "w", "width", "withinroom", "x1", "x2", "y1", "y2", "zero",
];

/// The keyword catalogue (lower case, sorted) – the Query Helper lists it (QUEUE Q-124).
pub fn catalogue() -> &'static [&'static str] {
    KNOWN
}

/// Is `name` (any case) a keyword the reference documents? Per-rule-type keywords `IsRule_…` are accepted as a family.
pub fn is_known_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("isrule_") || KNOWN.binary_search(&n.as_str()).is_ok()
}

/// The catalogue name closest to `name` (edit distance ≤ 2), for a "did you mean" hint.
pub fn suggest(name: &str) -> Option<&'static str> {
    let n: Vec<char> = name.to_ascii_lowercase().chars().collect();
    let dist = |k: &str| -> usize {
        let k: Vec<char> = k.chars().collect();
        let mut row: Vec<usize> = (0..=k.len()).collect();
        for (i, a) in n.iter().enumerate() {
            let mut prev = row[0];
            row[0] = i + 1;
            for (j, b) in k.iter().enumerate() {
                let cur = row[j + 1];
                row[j + 1] = (prev + usize::from(a != b)).min(cur + 1).min(row[j] + 1);
                prev = cur;
            }
        }
        row[k.len()]
    };
    KNOWN
        .iter()
        .map(|k| (dist(k), *k))
        .filter(|(d, k)| *d <= 2 && *d > 0 && k.len() > 3)
        .min()
        .map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_sorted_and_unique() {
        assert!(KNOWN.windows(2).all(|w| w[0] < w[1]), "sorted, no doubles");
        assert!(KNOWN.iter().all(|k| *k == k.to_ascii_lowercase()));
    }
}
