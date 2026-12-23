//! Special-string expressions of sheet texts (QUEUE Q-231, owner click-through 2026-11-21 §6: a title-block Part
//! Number showed the raw `=A+'-'+B` instead of its value).
//!
//! Syntax as documented for schematic special strings (local reference notes, schematic text objects / parameters):
//! a leading `=` starts an expression; `+` concatenates; single quotes enclose literal text (`''` inside is one
//! quote); a bare name or a double-quoted name is a parameter; `Copy(str, start, count)` (1-based) and
//! `Length(str)`; the arithmetic functions CEIL, FLOOR, FRAC, INT, MAX, MIN, POWER, SIGN, SQR, SQRT, TRUNC.
//! Numeric-looking values of bare names keep their stored text (leading zeros, decimals, signs; surrounding-blank
//! handling is UNVERIFIED, no reference measurement) when shown or concatenated as text, while still taking part in
//! arithmetic (`+`, `-`, numeric functions); text quoted in single quotes and values of double-quoted names never
//! take part in arithmetic. A parameter whose value is itself an expression is evaluated too; a circular reference is
//! detected and reported as unresolved instead of hanging.
//! Anything that cannot be evaluated (unknown name, unknown function, syntax error, cycle) is an error – the caller
//! shows a visible marker, never a guessed value.

/// Why an expression could not be evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprError {
    /// A name that is neither a parameter nor a known special string.
    Unknown(String),
    /// A function the evaluator does not know.
    Function(String),
    /// A parameter that refers back to itself (directly or through others).
    Cycle(String),
    /// Malformed text (unbalanced quote / bracket, missing operand, text in arithmetic …).
    Syntax,
}

#[derive(Debug, Clone, PartialEq)]
enum V {
    Str(String),
    Num(f64),
    /// Numeric-looking parameter value: keeps its stored text verbatim while taking part in arithmetic.
    ParamNum(String, f64),
}

impl V {
    fn text(&self) -> String {
        match self {
            V::Str(s) | V::ParamNum(s, _) => s.clone(),
            V::Num(n) => fmt_num(*n),
        }
    }
    fn as_num(&self) -> Option<f64> {
        match self {
            V::Num(n) | V::ParamNum(_, n) => Some(*n),
            V::Str(_) => None,
        }
    }
    fn num(&self) -> Result<f64, ExprError> {
        match self {
            V::Num(n) | V::ParamNum(_, n) => Ok(*n),
            V::Str(s) => numeric(s).ok_or(ExprError::Syntax),
        }
    }
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// A numeric-looking text: optional sign, digits, at most one decimal point, optional exponent – nothing else
/// (so "inf", "1k" or "" are text).
fn numeric(s: &str) -> Option<f64> {
    let t = s.trim();
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    let ok = !body.is_empty()
        && body.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && body
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if ok {
        t.parse::<f64>().ok().filter(|v| v.is_finite())
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Lit(String),
    Quoted(String),
    Num(f64),
    Name(String),
    Plus,
    Minus,
    Open,
    Close,
    Comma,
}

fn lex(s: &str) -> Result<Vec<Tok>, ExprError> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        match ch {
            ' ' | '\t' => i += 1,
            '+' => {
                out.push(Tok::Plus);
                i += 1
            }
            '-' => {
                out.push(Tok::Minus);
                i += 1
            }
            '(' => {
                out.push(Tok::Open);
                i += 1
            }
            ')' => {
                out.push(Tok::Close);
                i += 1
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1
            }
            '\'' | '"' => {
                let mut v = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        None => return Err(ExprError::Syntax),
                        Some(&q) if q == ch => {
                            if ch == '\'' && c.get(i + 1) == Some(&'\'') {
                                v.push('\'');
                                i += 2;
                            } else {
                                i += 1;
                                break;
                            }
                        }
                        Some(&x) => {
                            v.push(x);
                            i += 1
                        }
                    }
                }
                out.push(if ch == '\'' {
                    Tok::Lit(v)
                } else {
                    Tok::Quoted(v)
                });
            }
            d if d.is_ascii_digit() || d == '.' => {
                let st = i;
                while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                    i += 1;
                }
                let t: String = c[st..i].iter().collect();
                out.push(Tok::Num(t.parse().map_err(|_| ExprError::Syntax)?));
            }
            a if a.is_alphanumeric() || a == '_' => {
                let st = i;
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.') {
                    i += 1;
                }
                out.push(Tok::Name(c[st..i].iter().collect()));
            }
            _ => return Err(ExprError::Syntax),
        }
    }
    Ok(out)
}

/// Evaluates special-string expressions; `lookup` returns the stored text of a name (a parameter value, which may
/// itself start with `=`), or `None` for an unknown name.
pub struct Evaluator<'a> {
    lookup: &'a dyn Fn(&str) -> Option<String>,
    stack: Vec<String>,
}

impl<'a> Evaluator<'a> {
    pub fn new(lookup: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Evaluator {
            lookup,
            stack: Vec::new(),
        }
    }

    /// Evaluate the text after the leading `=`.
    pub fn eval(&mut self, expr: &str) -> Result<String, ExprError> {
        Ok(self.eval_v(expr)?.text())
    }

    fn eval_v(&mut self, expr: &str) -> Result<V, ExprError> {
        let toks = lex(expr)?;
        if toks.is_empty() {
            return Err(ExprError::Syntax);
        }
        let mut p = 0;
        let v = self.sum(&toks, &mut p)?;
        if p != toks.len() {
            return Err(ExprError::Syntax);
        }
        Ok(v)
    }

    fn sum(&mut self, t: &[Tok], p: &mut usize) -> Result<V, ExprError> {
        let mut acc = self.term(t, p)?;
        while let Some(op) = t.get(*p) {
            match op {
                Tok::Plus => {
                    *p += 1;
                    let r = self.term(t, p)?;
                    acc = match (acc.as_num(), r.as_num()) {
                        (Some(a), Some(b)) => V::Num(a + b),
                        _ => V::Str(acc.text() + &r.text()),
                    };
                }
                Tok::Minus => {
                    *p += 1;
                    let r = self.term(t, p)?;
                    acc = V::Num(acc.num()? - r.num()?);
                }
                _ => break,
            }
        }
        Ok(acc)
    }

    fn term(&mut self, t: &[Tok], p: &mut usize) -> Result<V, ExprError> {
        let tok = t.get(*p).cloned().ok_or(ExprError::Syntax)?;
        *p += 1;
        match tok {
            Tok::Lit(s) => Ok(V::Str(s)),
            Tok::Num(n) => Ok(V::Num(n)),
            Tok::Minus => Ok(V::Num(-self.term(t, p)?.num()?)),
            Tok::Open => {
                let v = self.sum(t, p)?;
                (t.get(*p) == Some(&Tok::Close))
                    .then(|| *p += 1)
                    .ok_or(ExprError::Syntax)?;
                Ok(v)
            }
            Tok::Quoted(name) => Ok(V::Str(self.param(&name)?.text())),
            Tok::Name(name) if t.get(*p) == Some(&Tok::Open) => {
                *p += 1;
                let mut args = Vec::new();
                if t.get(*p) == Some(&Tok::Close) {
                    *p += 1;
                } else {
                    loop {
                        args.push(self.sum(t, p)?);
                        match t.get(*p) {
                            Some(Tok::Comma) => *p += 1,
                            Some(Tok::Close) => {
                                *p += 1;
                                break;
                            }
                            _ => return Err(ExprError::Syntax),
                        }
                    }
                }
                call(&name, &args)
            }
            Tok::Name(name) => self.param(&name),
            _ => Err(ExprError::Syntax),
        }
    }

    /// A parameter's value: an expression value is evaluated (cycle-checked); a numeric-looking text keeps its
    /// stored text while also taking part in arithmetic.
    fn param(&mut self, name: &str) -> Result<V, ExprError> {
        let raw = (self.lookup)(name).ok_or_else(|| ExprError::Unknown(name.to_string()))?;
        match raw.strip_prefix('=') {
            Some(inner) if !inner.trim().is_empty() => {
                if self.stack.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                    return Err(ExprError::Cycle(name.to_string()));
                }
                self.stack.push(name.to_string());
                let v = self.eval_v(inner);
                self.stack.pop();
                v
            }
            _ => Ok(match numeric(&raw) {
                Some(n) => V::ParamNum(raw, n),
                None => V::Str(raw),
            }),
        }
    }
}

fn call(name: &str, a: &[V]) -> Result<V, ExprError> {
    let f = name.to_ascii_uppercase();
    let n = |i: usize| a.get(i).ok_or(ExprError::Syntax)?.num();
    let arity = |k: usize| {
        if a.len() == k {
            Ok(())
        } else {
            Err(ExprError::Syntax)
        }
    };
    let num = |v: f64| Ok(V::Num(v));
    match f.as_str() {
        "COPY" => {
            arity(3)?;
            let s: Vec<char> = a[0].text().chars().collect();
            let start = (n(1)?.trunc() as i64).max(1) as usize - 1;
            let count = n(2)?.trunc().max(0.0) as usize;
            Ok(V::Str(s.iter().skip(start).take(count).collect()))
        }
        "LENGTH" => {
            arity(1)?;
            num(a[0].text().chars().count() as f64)
        }
        "CEIL" => arity(1).and_then(|_| num(n(0)?.ceil())),
        "FLOOR" => arity(1).and_then(|_| num(n(0)?.floor())),
        "INT" | "TRUNC" => arity(1).and_then(|_| num(n(0)?.trunc())),
        "FRAC" => arity(1).and_then(|_| num(n(0)?.fract())),
        "SIGN" => arity(1).and_then(|_| {
            let v = n(0)?;
            num(if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            })
        }),
        "SQR" => arity(1).and_then(|_| num(n(0)? * n(0)?)),
        "SQRT" => arity(1).and_then(|_| {
            let v = n(0)?;
            if v < 0.0 {
                Err(ExprError::Syntax)
            } else {
                num(v.sqrt())
            }
        }),
        "MAX" => arity(2).and_then(|_| num(n(0)?.max(n(1)?))),
        "MIN" => arity(2).and_then(|_| num(n(0)?.min(n(1)?))),
        "POWER" => arity(2).and_then(|_| num(n(0)?.powf(n(1)?))),
        _ => Err(ExprError::Function(name.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(expr: &str, params: &[(&str, &str)]) -> Result<String, ExprError> {
        let look = |n: &str| {
            params
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .map(|(_, v)| v.to_string())
        };
        Evaluator::new(&look).eval(expr)
    }

    #[test]
    fn concatenation_of_parameters_and_quoted_text() {
        let p = [("A", "ABC"), ("B", "123"), ("C", "R2")];
        assert_eq!(ev("A+'-'+B+'-'+C", &p).unwrap(), "ABC-123-R2");
        assert_eq!(
            ev("'Project: ' + A + ', Rev: ' + C", &p).unwrap(),
            "Project: ABC, Rev: R2"
        );
        assert_eq!(ev("'it''s'", &p).unwrap(), "it's");
        assert_eq!(ev("a", &p).unwrap(), "ABC", "names are case-insensitive");
    }

    #[test]
    fn numbers_add_unless_quoted() {
        let p = [("N", "12"), ("M", "30")];
        assert_eq!(ev("N+M", &p).unwrap(), "42");
        assert_eq!(ev("\"N\"+\"M\"", &p).unwrap(), "1230");
        assert_eq!(ev("N+''+M", &p).unwrap(), "1230");
        assert_eq!(ev("M-N", &p).unwrap(), "18");
        assert_eq!(ev("N+'.5'", &p).unwrap(), "12.5");
    }

    #[test]
    fn copy_and_length() {
        let p = [("DocumentName", "Power.SchDoc")];
        assert_eq!(
            ev("Copy(DocumentName,1,length(DocumentName)-7)", &p).unwrap(),
            "Power"
        );
        assert_eq!(ev("COPY('abc', 2, 10)", &p).unwrap(), "bc");
        assert_eq!(ev("Length('')", &p).unwrap(), "0");
    }

    #[test]
    fn arithmetic_functions() {
        let p = [];
        assert_eq!(ev("CEIL(1.2)+FLOOR(1.8)", &p).unwrap(), "3");
        assert_eq!(ev("MAX(2,7)-MIN(2,7)", &p).unwrap(), "5");
        assert_eq!(ev("POWER(2,10)", &p).unwrap(), "1024");
        assert_eq!(ev("SQR(3)+SQRT(16)+SIGN(-4)", &p).unwrap(), "12");
        assert_eq!(ev("INT(-2.7)", &p).unwrap(), "-2");
        assert_eq!(ev("FRAC(2.25)", &p).unwrap(), "0.25");
    }

    #[test]
    fn nested_parameter_expressions_and_cycles() {
        let p = [("Full", "=A+'/'+B"), ("A", "x"), ("B", "y")];
        assert_eq!(ev("Full", &p).unwrap(), "x/y");
        let c = [("Comment", "=Value"), ("Value", "=Comment")];
        assert!(matches!(ev("Comment", &c), Err(ExprError::Cycle(_))));
    }

    #[test]
    fn errors_are_never_guessed() {
        let p = [("A", "x")];
        assert_eq!(ev("A+Nope", &p), Err(ExprError::Unknown("Nope".into())));
        assert_eq!(ev("A+'open", &p), Err(ExprError::Syntax));
        assert_eq!(ev("A+", &p), Err(ExprError::Syntax));
        assert_eq!(ev("(A", &p), Err(ExprError::Syntax));
        assert_eq!(ev("A-1", &p), Err(ExprError::Syntax), "text in arithmetic");
        assert_eq!(ev("Shout(A)", &p), Err(ExprError::Function("Shout".into())));
        assert_eq!(ev("", &p), Err(ExprError::Syntax));
        assert_eq!(ev("A ; B", &p), Err(ExprError::Syntax));
    }

    #[test]
    fn numeric_parameters_keep_stored_formatting_as_text() {
        let p = [
            ("PartNo", "0042"),
            ("Rev", "007"),
            ("Code", "-05"),
            ("Zeros", "000"),
            ("NegZero", "-0"),
            ("Dec", "1.00"),
            ("Plus", "+05"),
            ("Alias", "=PartNo"),
            // UNVERIFIED (no reference measurement): pins current behaviour only.
            ("Padded", " 7"),
            ("Spaced", " 0042 "),
        ];
        assert_eq!(ev("PartNo", &p).unwrap(), "0042");
        assert_eq!(ev("Code", &p).unwrap(), "-05");
        assert_eq!(ev("Zeros", &p).unwrap(), "000");
        assert_eq!(ev("NegZero", &p).unwrap(), "-0");
        assert_eq!(ev("Dec", &p).unwrap(), "1.00");
        assert_eq!(ev("Plus", &p).unwrap(), "+05");
        assert_eq!(ev("\"PartNo\"+\"Rev\"", &p).unwrap(), "0042007");
        assert_eq!(ev("PartNo+''+Rev", &p).unwrap(), "0042007");
        assert_eq!(ev("Copy(PartNo,1,2)", &p).unwrap(), "00");
        assert_eq!(ev("Length(PartNo)", &p).unwrap(), "4");
        assert_eq!(ev("Alias", &p).unwrap(), "0042");
        // UNVERIFIED (no reference measurement): pins current behaviour only.
        assert_eq!(ev("Padded", &p).unwrap(), " 7");
        assert_eq!(ev("Spaced", &p).unwrap(), " 0042 ");
        assert_eq!(ev("Padded+1", &p).unwrap(), "8");
    }

    #[test]
    fn bare_numeric_parameters_still_take_part_in_arithmetic() {
        let p = [
            ("PartNo", "0042"),
            ("Rev", "007"),
            ("Code", "-05"),
            ("Ver", "01.2"),
            ("N", "12"),
            ("M", "30"),
        ];
        assert_eq!(ev("PartNo+Rev", &p).unwrap(), "49");
        assert_eq!(ev("N+M", &p).unwrap(), "42");
        assert_eq!(ev("PartNo+1", &p).unwrap(), "43");
        assert_eq!(ev("PartNo-1", &p).unwrap(), "41");
        assert_eq!(ev("-Code", &p).unwrap(), "5");
        assert_eq!(ev("CEIL(Ver)", &p).unwrap(), "2");
    }
}
