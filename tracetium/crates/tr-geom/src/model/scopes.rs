//! Rule scopes that ask about the object itself, for [`ModelClearance`].

use super::{Mask, ModelClearance, KIND_NAMES};
use crate::index::LayerId;
use tr_model::rules::{scope_matches_known, Known, ObjCtx, Scope};
use tr_model::Layer;

/// Does the scope's value depend on the object (kind, component) rather than
/// only on its net?
pub(super) fn object_scope(s: &Scope) -> bool {
    matches!(s, Scope::Component(_))
        // a pad or via on all layers is not on the layer the pair is looked at on
        || layer_scope(s)
        || scope_word(s, |w| {
            w.contains("component")
                || w.contains("footprint")
                || (w.len() > 2 && w.starts_with("is"))
        })
}

/// Can the scope's value differ between the copper layers?
pub(super) fn layer_scope(s: &Scope) -> bool {
    matches!(s, Scope::Layer(_))
        || scope_word(s, |w| {
            w.contains("layer") || w == "l" || w.starts_with("on")
        })
}

/// Is one of the words of a query (in lower case, quoted names left out) such as `f` asks for?
fn scope_word(s: &Scope, f: impl Fn(&str) -> bool) -> bool {
    match s {
        Scope::Query(q) => {
            // drop quoted literals (net names like 'ISO_5V'), then look at words
            let mut plain = String::with_capacity(q.len());
            let mut quoted = false;
            for ch in q.chars() {
                if ch == '\'' {
                    quoted = !quoted;
                } else if !quoted {
                    plain.push(ch.to_ascii_lowercase());
                }
            }
            plain
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(f)
        }
        _ => false,
    }
}

impl ModelClearance {
    /// Object-level rule bits of a context on a layer.
    pub(super) fn eval_obj(
        &self,
        (dense, kind, comp): (u32, u8, Option<u64>),
        l: LayerId,
    ) -> (Mask, Mask) {
        let nc = &self.net_ctx[dense as usize];
        let classes: Vec<&str> = nc.classes.iter().map(String::as_str).collect();
        let component = comp.and_then(|c| self.components.get(&c));
        let ctx = ObjCtx {
            net: nc.name.as_deref(),
            classes: &classes,
            layer: Some(Layer::Copper(l)),
            component: component.map(|c| c.0.as_str()),
            diff_pair: nc.diff_pair.as_deref(),
        };
        let names: Vec<&str> = self.layer_names.iter().map(String::as_str).collect();
        let known = Known {
            all_layers: Some(&names),
            vias_on_all: self.vias_span_all,
            copper_count: Some(self.n_layers),
            layer_name: self.layer_names.get(l as usize).map(String::as_str),
            footprint: component.map(|c| c.1.as_str()),
        };
        let kind = KIND_NAMES[kind as usize];
        let (mut m1, mut m2): (Mask, Mask) = (0, 0);
        for (bit, s1, s2) in &self.obj_rules {
            if scope_matches_known(s1, &ctx, kind, &known) == Some(true) {
                m1 |= 1 << bit;
            }
            if scope_matches_known(s2, &ctx, kind, &known) == Some(true) {
                m2 |= 1 << bit;
            }
        }
        (m1, m2)
    }
}
