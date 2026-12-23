//! The scope forms the drop-downs of the rules editor generate (since 0.25.0, Q-041 phase 6): All, Net, Net Class,
//! Layer, Net and Layer. [`SimpleScope::of`] recognises them in a query text (through the query parser, so case and
//! spacing do not matter); [`SimpleScope::to_query`] writes the text the editor stores. Anything else is a custom
//! query.

use crate::query::{self, BinOp, Expr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimpleScope {
    All,
    Net(String),
    NetClass(String),
    /// Layer name as the board's stack names it.
    Layer(String),
    NetAndLayer(String, String),
}

/// `'name'` with a quote inside the name doubled (the query language's own escape).
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn call1<'a>(e: &'a Expr, want: &str) -> Option<&'a str> {
    match e {
        Expr::Call { name, args, .. } if name == want => match args.as_slice() {
            [Expr::Str(s)] => Some(s),
            _ => None,
        },
        _ => None,
    }
}

impl SimpleScope {
    /// The simple form of a query text; `None` = a custom query (or one that does not parse).
    pub fn of(text: &str) -> Option<SimpleScope> {
        let e = query::parse(text).ok()?;
        match &e {
            Expr::Call { name, args, .. } if name == "all" && args.is_empty() => {
                return Some(SimpleScope::All)
            }
            Expr::Bin(BinOp::And, a, b) => {
                let (n, l) = (call1(a, "innet")?, call1(b, "onlayer")?);
                return Some(SimpleScope::NetAndLayer(n.to_string(), l.to_string()));
            }
            _ => {}
        }
        if let Some(n) = call1(&e, "innet") {
            return Some(SimpleScope::Net(n.to_string()));
        }
        if let Some(n) = call1(&e, "innetclass") {
            return Some(SimpleScope::NetClass(n.to_string()));
        }
        call1(&e, "onlayer").map(|n| SimpleScope::Layer(n.to_string()))
    }

    /// The query text of the form.
    pub fn to_query(&self) -> String {
        match self {
            SimpleScope::All => "All".into(),
            SimpleScope::Net(n) => format!("InNet({})", quote(n)),
            SimpleScope::NetClass(c) => format!("InNetClass({})", quote(c)),
            SimpleScope::Layer(l) => format!("OnLayer({})", quote(l)),
            SimpleScope::NetAndLayer(n, l) => {
                format!("InNet({}) And OnLayer({})", quote(n), quote(l))
            }
        }
    }

    /// Name of the drop-down entry.
    pub fn label(&self) -> &'static str {
        match self {
            SimpleScope::All => "All",
            SimpleScope::Net(_) => "Net",
            SimpleScope::NetClass(_) => "Net Class",
            SimpleScope::Layer(_) => "Layer",
            SimpleScope::NetAndLayer(..) => "Net and Layer",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_what_the_drop_downs_write() {
        for s in [
            SimpleScope::All,
            SimpleScope::Net("GND".into()),
            SimpleScope::NetClass("Power".into()),
            SimpleScope::Layer("Top Layer".into()),
            SimpleScope::NetAndLayer("+3V3".into(), "Bottom Layer".into()),
            SimpleScope::Net("Paul's net".into()),
        ] {
            assert_eq!(SimpleScope::of(&s.to_query()), Some(s.clone()), "{s:?}");
        }
        assert_eq!(
            SimpleScope::Net("Paul's net".into()).to_query(),
            "InNet('Paul''s net')"
        );
    }

    #[test]
    fn case_and_spacing_do_not_matter_everything_else_is_custom() {
        assert_eq!(SimpleScope::of(" all "), Some(SimpleScope::All));
        assert_eq!(
            SimpleScope::of("innet( 'A' )"),
            Some(SimpleScope::Net("A".into()))
        );
        assert_eq!(
            SimpleScope::of("InNet('A') and OnLayer('Top Layer')"),
            Some(SimpleScope::NetAndLayer("A".into(), "Top Layer".into()))
        );
        for custom in [
            "InNet('A') Or InNet('B')",
            "InNet('A', 'B')",
            "OnLayer('Top Layer') And InNet('A')",
            "IsPad",
            "not All",
            "InNet('A",
            "",
            "InComponent('U1')",
        ] {
            assert_eq!(SimpleScope::of(custom), None, "{custom}");
        }
    }
}
