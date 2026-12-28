//! The rules of a board compiled for fast lookups (spec Q-041 §3.3).
//!
//! Every scope of every rule is parsed once and evaluated for every object row of [`BoardFacts`] into two bit sets:
//! `matches` and `unknown` (three-valued evaluation – a query that needs a fact this version does not have is
//! "not evaluated" for that object). [`RuleSet::rule_for`] / [`RuleSet::rule_for_pair`] then return the first
//! enabled rule in priority order whose bits match, and how many higher rules had to be skipped as not evaluated.
//! The same bit sets answer "how many objects does this scope select" (Test Queries of the rules editor) and
//! "which rule is never applied" ([`RuleSet::shadowed`]).

use crate::facts::BoardFacts;
use std::collections::BTreeMap;
use tr_model::query::{self, Expr, QueryError};
use tr_model::{Board, Layer, NetId, Rule, RuleId, RuleType, Scope};

/// Matches / unknown bits of one scope over the object rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bits {
    m: Vec<u64>,
    u: Vec<u64>,
    /// The scope is `All`: no bits stored.
    all: bool,
    len: usize,
}

impl Bits {
    fn all(len: usize) -> Bits {
        Bits {
            m: Vec::new(),
            u: Vec::new(),
            all: true,
            len,
        }
    }
    fn new(len: usize) -> Bits {
        let w = len.div_ceil(64);
        Bits {
            m: vec![0; w],
            u: vec![0; w],
            all: false,
            len,
        }
    }
    fn set(&mut self, i: usize, v: Option<bool>) {
        let (w, b) = (i / 64, 1u64 << (i % 64));
        match v {
            Some(true) => self.m[w] |= b,
            Some(false) => {}
            None => self.u[w] |= b,
        }
    }
    /// `Some(true / false)`, `None` = not evaluated for object `i`.
    pub fn get(&self, i: usize) -> Option<bool> {
        if self.all {
            return Some(true);
        }
        let (w, b) = (i / 64, 1u64 << (i % 64));
        if self.u[w] & b != 0 {
            None
        } else {
            Some(self.m[w] & b != 0)
        }
    }
    /// Number of objects the scope selects.
    pub fn count(&self) -> usize {
        if self.all {
            self.len
        } else {
            self.m.iter().map(|w| w.count_ones() as usize).sum()
        }
    }
    /// Number of objects the scope could not be evaluated for.
    pub fn unknown(&self) -> usize {
        self.u.iter().map(|w| w.count_ones() as usize).sum()
    }
    pub fn is_all(&self) -> bool {
        self.all
    }
}

/// One scope: the text (file truth), its parse result and its bits.
#[derive(Debug, Clone)]
pub struct CompiledScope {
    pub text: String,
    pub expr: Result<Expr, QueryError>,
    pub bits: Bits,
}

/// One rule of the set.
#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub id: RuleId,
    pub ty: RuleType,
    pub name: String,
    pub priority: u32,
    pub enabled: bool,
    /// For objects of the same net only (`NetScope::SameNet`).
    pub same_net: bool,
    pub scope1: CompiledScope,
    /// `Some` for binary rule types.
    pub scope2: Option<CompiledScope>,
}

/// A problem with a rule's scope, as a sentence that names the rule (spec §3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeIssue {
    pub rule: RuleId,
    pub rule_name: String,
    /// 1 or 2.
    pub scope: u8,
    pub kind: ScopeIssueKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeIssueKind {
    /// The query does not parse: the rule is never applied.
    Syntax,
    /// A name outside the keyword catalogue (most likely a typing error).
    UnknownName,
    /// The query could not be evaluated for some objects.
    NotEvaluated,
}

/// Result of a lookup.
#[derive(Debug, Clone, Copy)]
pub struct Lookup<'a> {
    pub rule: Option<&'a CompiledRule>,
    /// Higher-priority rules skipped because their scope is not evaluated for the object(s).
    pub skipped: usize,
}

pub struct RuleSet {
    /// Sorted by (type, priority, id).
    rules: Vec<CompiledRule>,
    by_type: BTreeMap<RuleType, (usize, usize)>,
    issues: Vec<ScopeIssue>,
    objects: usize,
    /// Net of every object row.
    nets: Vec<Option<tr_model::NetId>>,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Query text of a typed scope (rules that did not come from a file record).
pub fn scope_text(s: &Scope, board: &Board) -> String {
    match s {
        Scope::All => "All".into(),
        Scope::Net(n) => format!("InNet({})", quote(n)),
        Scope::NetClass(c) => format!("InNetClass({})", quote(c)),
        Scope::DiffPair(d) => format!("InDifferentialPair({})", quote(d)),
        Scope::DiffPairClass(c) => format!("InDifferentialPairClass({})", quote(c)),
        Scope::Layer(l) => format!("OnLayer({})", quote(&layer_name(board, *l))),
        Scope::Component(c) => format!("InComponent({})", quote(c)),
        Scope::Query(q) => q.clone(),
    }
}

fn layer_name(board: &Board, l: Layer) -> String {
    board.stackup().layer_name(l)
}

fn is_all(e: &Expr) -> bool {
    match e {
        Expr::Bool(true) => true,
        Expr::Call { name, args, .. } => name == "all" && args.is_empty(),
        _ => false,
    }
}

impl RuleSet {
    /// Compile the rules of `facts.board()`. Extra view rules ([`Rule::is_derived`]) are left out: they have no
    /// scopes of their own.
    pub fn compile(facts: &BoardFacts) -> RuleSet {
        RuleSet::compile_rules(facts, facts.board().rules().iter())
    }

    /// Like [`RuleSet::compile`] for the given rules instead of the board's own – the rules editor compiles its
    /// pending edits against the board's objects this way (Test Queries, shadowed rules) without touching the board.
    pub fn compile_rules<'r>(facts: &BoardFacts, list: impl Iterator<Item = &'r Rule>) -> RuleSet {
        let board = facts.board();
        let n = facts.len();
        let mut rules: Vec<CompiledRule> = Vec::new();
        let mut issues: Vec<ScopeIssue> = Vec::new();
        // (rule index, scope number) of every scope that needs per-object evaluation
        let mut pending: Vec<(usize, u8)> = Vec::new();
        for r in list.filter(|r| !r.is_derived()) {
            let ty = r.rule_type();
            let binary = ty.info().is_none_or(|i| i.binary);
            let mut scope = |k: u8, typed: &Scope, rules_len: usize| -> CompiledScope {
                let text = match r.scope_text(k) {
                    Some(t) => t.to_string(),
                    None => scope_text(typed, board),
                };
                let expr = query::parse(&text);
                let bits = match &expr {
                    Ok(e) if is_all(e) => Bits::all(n),
                    Ok(e) => {
                        for (name, col) in e.unknown_names() {
                            // the name as the user wrote it (the parser keeps names in lower case)
                            let written: String = text
                                .chars()
                                .skip(col.saturating_sub(1))
                                .take_while(|c| c.is_alphanumeric() || *c == '_')
                                .collect();
                            let name = if written.eq_ignore_ascii_case(name) {
                                written.as_str()
                            } else {
                                name
                            };
                            let hint = query::suggest(name)
                                .map(|s| format!(" – did you mean \"{s}\"?"))
                                .unwrap_or_default();
                            issues.push(ScopeIssue {
                                rule: r.id,
                                rule_name: r.name.clone(),
                                scope: k,
                                kind: ScopeIssueKind::UnknownName,
                                message: format!(
                                    "Rule \"{}\", scope {k}, column {col}: unknown name \"{name}\"{hint}",
                                    r.name
                                ),
                            });
                        }
                        pending.push((rules_len, k));
                        Bits::new(n)
                    }
                    Err(err) => {
                        issues.push(ScopeIssue {
                            rule: r.id,
                            rule_name: r.name.clone(),
                            scope: k,
                            kind: ScopeIssueKind::Syntax,
                            message: format!("Rule \"{}\", scope {k}, {err}", r.name),
                        });
                        // a scope that does not parse selects nothing and is unknown for nothing: the rule is
                        // never applied, and the issue says so
                        Bits::new(n)
                    }
                };
                CompiledScope { text, expr, bits }
            };
            let s1 = scope(1, &r.scope1, rules.len());
            let s2 = binary.then(|| scope(2, &r.scope2, rules.len()));
            rules.push(CompiledRule {
                id: r.id,
                ty,
                name: r.name.clone(),
                priority: r.priority,
                enabled: r.enabled,
                same_net: r.net_scope == tr_model::NetScope::SameNet,
                scope1: s1,
                scope2: s2,
            });
        }
        // one pass over the objects: the facts of a row are built once for all scopes
        if !pending.is_empty() {
            for i in 0..n {
                facts.with_facts(i, |f| {
                    for &(ri, k) in &pending {
                        let s = if k == 1 {
                            &mut rules[ri].scope1
                        } else {
                            rules[ri].scope2.as_mut().expect("binary scope")
                        };
                        let v = s.expr.as_ref().ok().and_then(|e| e.matches(f));
                        s.bits.set(i, v);
                    }
                });
            }
        }
        for &(ri, k) in &pending {
            let r = &rules[ri];
            let s = if k == 1 {
                &r.scope1
            } else {
                r.scope2.as_ref().expect("binary scope")
            };
            let u = s.bits.unknown();
            if u > 0 {
                issues.push(ScopeIssue {
                    rule: r.id,
                    rule_name: r.name.clone(),
                    scope: k,
                    kind: ScopeIssueKind::NotEvaluated,
                    message: format!(
                        "Rule \"{}\", scope {k}: not evaluated for {u} of {n} objects ({})",
                        r.name, s.text
                    ),
                });
            }
        }
        rules.sort_by(|a, b| (&a.ty, a.priority, a.id).cmp(&(&b.ty, b.priority, b.id)));
        let mut by_type: BTreeMap<RuleType, (usize, usize)> = BTreeMap::new();
        for (i, r) in rules.iter().enumerate() {
            let e = by_type.entry(r.ty.clone()).or_insert((i, i));
            e.1 = i + 1;
        }
        issues.sort_by(|a, b| (a.rule, a.scope, &a.message).cmp(&(b.rule, b.scope, &b.message)));
        RuleSet {
            rules,
            by_type,
            issues,
            objects: n,
            nets: facts.rows().iter().map(|r| r.net).collect(),
        }
    }

    /// Number of object rows the bits cover.
    pub fn objects(&self) -> usize {
        self.objects
    }
    /// Scope problems, sorted by rule.
    pub fn issues(&self) -> &[ScopeIssue] {
        &self.issues
    }
    /// The rules of a type in priority order (disabled ones included).
    pub fn of_type(&self, ty: &RuleType) -> &[CompiledRule] {
        match self.by_type.get(ty) {
            Some(&(a, z)) => &self.rules[a..z],
            None => &[],
        }
    }
    /// Rule types that have at least one rule.
    pub fn types(&self) -> impl Iterator<Item = &RuleType> {
        self.by_type.keys()
    }
    pub fn rule(&self, id: RuleId) -> Option<&CompiledRule> {
        self.rules.iter().find(|r| r.id == id)
    }

    /// The rule of type `ty` for the net `net` as a whole: the first enabled rule in priority order whose first scope
    /// selects the net itself ([`BoardFacts::with_net_facts`]) – `InNet`, `InNetClass`, never `IsPad` or
    /// `InComponent`. For a rule type the reference tool looks up by net.
    pub fn rule_for_net(
        &self,
        ty: &RuleType,
        facts: &BoardFacts,
        net: NetId,
    ) -> Option<&CompiledRule> {
        facts.with_net_facts(net, |f| {
            self.of_type(ty).iter().find(|r| {
                let selects = |e: &Expr| is_all(e) || e.matches(f) == Some(true);
                r.enabled && r.scope1.expr.as_ref().is_ok_and(selects)
            })
        })
    }

    /// The enabled rules of type `ty` whose first scope selects none of the board's nets as a whole. A scope
    /// that is already one of the [`RuleSet::issues`] is not among them.
    pub fn without_a_net<'a>(
        &'a self,
        ty: &RuleType,
        facts: &'a BoardFacts,
    ) -> impl Iterator<Item = &'a CompiledRule> {
        self.of_type(ty).iter().filter(move |r| {
            let said = self.issues.iter().any(|i| i.rule == r.id && i.scope == 1);
            let Some(e) = r.scope1.expr.as_ref().ok().filter(|_| !said) else {
                return false;
            };
            r.enabled
                && !is_all(e)
                && !facts
                    .board()
                    .nets()
                    .iter()
                    .any(|n| facts.with_net_facts(n.id, |f| e.matches(f) == Some(true)))
        })
    }

    /// The rule of type `ty` that applies to object row `a` (unary rule types): the first enabled rule in priority
    /// order whose first scope selects it.
    pub fn rule_for(&self, ty: &RuleType, a: usize) -> Lookup<'_> {
        let mut skipped = 0;
        for r in self.of_type(ty).iter().filter(|r| r.enabled) {
            match r.scope1.bits.get(a) {
                Some(true) => {
                    return Lookup {
                        rule: Some(r),
                        skipped,
                    }
                }
                Some(false) => {}
                None => skipped += 1,
            }
        }
        Lookup {
            rule: None,
            skipped,
        }
    }

    /// The rule of type `ty` that applies to the pair (binary rule types): first enabled rule in priority order
    /// with scope 1 selecting one object and scope 2 the other, in either order. A rule for objects of the same net
    /// only is left out when the nets differ.
    pub fn rule_for_pair(&self, ty: &RuleType, a: usize, b: usize) -> Lookup<'_> {
        let mut skipped = 0;
        let same_net = self.nets[a].is_some() && self.nets[a] == self.nets[b];
        let usable = |r: &&CompiledRule| r.enabled && (same_net || !r.same_net);
        for r in self.of_type(ty).iter().filter(usable) {
            let Some(s2) = &r.scope2 else {
                // a unary rule asked as a pair: either object
                match (r.scope1.bits.get(a), r.scope1.bits.get(b)) {
                    (Some(true), _) | (_, Some(true)) => {
                        return Lookup {
                            rule: Some(r),
                            skipped,
                        }
                    }
                    (Some(false), Some(false)) => {}
                    _ => skipped += 1,
                }
                continue;
            };
            let and = |x: Option<bool>, y: Option<bool>| match (x, y) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            };
            let ab = and(r.scope1.bits.get(a), s2.bits.get(b));
            let ba = and(r.scope1.bits.get(b), s2.bits.get(a));
            match (ab, ba) {
                (Some(true), _) | (_, Some(true)) => {
                    return Lookup {
                        rule: Some(r),
                        skipped,
                    }
                }
                (Some(false), Some(false)) => {}
                _ => skipped += 1,
            }
        }
        Lookup {
            rule: None,
            skipped,
        }
    }

    /// Unary rules that are never applied because higher-priority rules of the same type already select every
    /// object of their scope: `(shadowed rule, the highest rule that takes its objects)`. A rule whose scope selects
    /// no object at all is not listed (nothing to shadow).
    pub fn shadowed(&self) -> Vec<(RuleId, RuleId)> {
        let mut out = Vec::new();
        for &(a, z) in self.by_type.values() {
            let rules: Vec<&CompiledRule> = self.rules[a..z]
                .iter()
                .filter(|r| r.enabled && r.scope2.is_none())
                .collect();
            for (k, r) in rules.iter().enumerate().skip(1) {
                let mut selected = 0;
                let mut taken = 0;
                let mut by: BTreeMap<RuleId, usize> = BTreeMap::new();
                for i in 0..self.objects {
                    if r.scope1.bits.get(i) != Some(true) {
                        continue;
                    }
                    selected += 1;
                    if let Some(h) = rules[..k]
                        .iter()
                        .find(|h| h.scope1.bits.get(i) == Some(true))
                    {
                        taken += 1;
                        *by.entry(h.id).or_default() += 1;
                    }
                }
                if selected > 0 && taken == selected {
                    let top = by
                        .iter()
                        .max_by_key(|(id, n)| (**n, std::cmp::Reverse(**id)))
                        .map(|(id, _)| *id)
                        .expect("at least one taker");
                    out.push((r.id, top));
                }
            }
        }
        out
    }

    /// The model rule behind a compiled rule.
    pub fn model_rule<'b>(&self, board: &'b Board, id: RuleId) -> Option<&'b Rule> {
        board.rules().get(id)
    }
}
