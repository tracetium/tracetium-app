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

/// The class name an argument stands for; `None` = it is computed from what is only known per object (or is no text).
fn text_of(e: &Expr) -> Option<String> {
    if !e.is_constant() {
        return None;
    }
    match e.eval(&Facts::default()) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// `InNetClass('X')`, `NetClass = 'X'` and the like anywhere in the query. A class name that is computed from what is
/// only known per object counts as this one: any class can be the one it selects.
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
        // a name computed per object stands for every class, both branches of the condition (review r1-1)
        for q in [
            "InNetClass(IIF(InNet('GND'), 'HV', 'LV'))",
            "NetClass = IIF(InNet('GND'), 'HV', 'LV')",
            "InNetClass(Net)",
        ] {
            for class in ["HV", "LV", "Power"] {
                assert!(query_names(q, class), "{q} / {class}");
            }
        }
        // a condition known without the object is still one name
        assert!(query_names("InNetClass(IIF(1 = 1, 'HV', 'LV'))", "HV"));
        assert!(!query_names("InNetClass(IIF(1 = 1, 'HV', 'LV'))", "LV"));
        assert!(query_names("InNetClass('it''s')", "it's"));
        // brackets of a bus name are plain characters
        assert!(query_names("InNetClass('D[0..3]')", "D[0..3]"));
    }

    /// Review r1-1: a rule whose class name is computed per object guards every class, in either scope.
    #[test]
    fn a_rule_with_a_computed_class_guards_every_class_in_both_scopes() {
        use crate::rules::{RuleKind, Scope};
        let q = || Scope::Query("InNetClass(IIF(InNet('GND'), 'HV', 'LV'))".into());
        let mut b = crate::BoardBuilder::new(2, 1_000_000);
        b.add_rule("First", 1, q(), Scope::All, RuleKind::Clearance { gap: 1 });
        b.add_rule("Second", 2, Scope::All, q(), RuleKind::Clearance { gap: 1 });
        b.add_rule(
            "Plain",
            3,
            Scope::NetClass("LV".into()),
            Scope::All,
            RuleKind::Clearance { gap: 1 },
        );
        let board = b.build();
        assert_eq!(board.rules_of_net_class("HV"), ["First", "Second"]);
        assert_eq!(board.rules_of_net_class("LV"), ["First", "Second", "Plain"]);
    }
}
