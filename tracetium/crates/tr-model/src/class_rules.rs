//! Which design rules name a net class (QUEUE Q-384): such a class is neither renamed nor removed, or the rule would
//! select nothing without a word.
use crate::query::{self, BinOp, Expr, Facts, Value};
use crate::rules::{Rule, Scope};
use crate::Board;

/// Does a string of a query stand for `class`? Without case (whether the reference tool compares with it is
/// UNVERIFIED), wildcards as the query language has them; a bare `*` means every class, not this one.
fn stands_for(pattern: &str, class: &str) -> bool {
    pattern != "*" && query::wildcard(pattern, class, true)
}

fn text_of(e: &Expr) -> Option<String> {
    match e.eval(&Facts::default()) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// `InNetClass('X')`, `NetClass = 'X'` and the like anywhere in the query. A class name that is computed from what is
/// only known per object counts as this one.
fn names(e: &Expr, class: &str) -> bool {
    let is = |e: &Expr| text_of(e).is_none_or(|s| stands_for(&s, class));
    let field = |e: &Expr| matches!(e, Expr::Call { name, args, .. } if name == "netclass" && args.is_empty());
    match e {
        Expr::Call { name, args, .. } => {
            (name == "innetclass" && args.iter().any(is)) || args.iter().any(|a| names(a, class))
        }
        Expr::Not(a) | Expr::Neg(a) => names(a, class),
        Expr::Bin(op, a, b) => {
            let compared = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Like)
                && ((field(a) && is(b)) || (field(b) && is(a)));
            compared || names(a, class) || names(b, class)
        }
        Expr::Between(a, b, c) => [a, b, c].into_iter().any(|x| names(x, class)),
        Expr::Bool(_) | Expr::Num(_) | Expr::Str(_) => false,
    }
}

/// Does the scope text `q` name the class? A text that is no query: does it hold the name in quotes?
fn query_names(q: &str, class: &str) -> bool {
    match query::parse(q) {
        Ok(e) => names(&e, class),
        Err(_) => q
            .to_lowercase()
            .contains(&crate::simple_scope::quote(class).to_lowercase()),
    }
}

impl Rule {
    /// Does one of the two scopes name the net class `class`? A disabled rule counts like any other.
    pub fn names_net_class(&self, class: &str) -> bool {
        let scope = |n: u8, typed: &Scope| match (self.scope_text(n), typed) {
            (Some(q), _) => query_names(q, class),
            (None, Scope::Query(q)) => query_names(q, class),
            (None, Scope::NetClass(c)) => stands_for(c, class),
            _ => false,
        };
        scope(1, &self.scope1) || scope(2, &self.scope2)
    }
}

impl Board {
    /// Names of the rules that name the net class `class`, in the order of the board.
    pub fn rules_of_net_class(&self, class: &str) -> Vec<&str> {
        self.rules()
            .iter()
            .filter(|r| !r.is_derived() && r.names_net_class(class))
            .map(|r| r.name.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::query_names;

    #[test]
    fn a_query_names_a_class_by_function_field_and_wildcard() {
        for q in [
            "InNetClass('HV')",
            "innetclass('hv')",
            "InNetClass('H?')",
            "InNetClass('H' + 'V')",
            "InNet('GND') Or Not InNetClass('HV')",
            "(NetClass = 'HV') And OnLayer('Top Layer')",
            "OnLayer('Top Layer') && InNetClass('HV'", // no query: the quoted name
        ] {
            assert!(query_names(q, "HV"), "{q}");
        }
        for q in [
            "All",
            "InNet('HV')",
            "InNetClass('HV2')",
            "InNetClass('*')",
            "InComponentClass('HV')",
            "InNet('HV') And InNetClass('Power')",
        ] {
            assert!(!query_names(q, "HV"), "{q}");
        }
        assert!(query_names("InNetClass('it''s')", "it's"));
        // brackets of a bus name are plain characters
        assert!(query_names("InNetClass('D[0..3]')", "D[0..3]"));
    }
}
