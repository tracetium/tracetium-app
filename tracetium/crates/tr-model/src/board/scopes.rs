//! What a board knows when a rule scope is evaluated.

use super::{Board, ObjDesc};
use crate::ids::ComponentId;
use crate::layer::Layer;
use crate::rules::{resolve_scopes, Known, NetScope, ObjCtx, Rule, RuleKind, Scope};

impl Board {
    /// Does `scope` select the object? Like [`crate::rules::scope_matches_kind`], with what the board knows on top of
    /// the context: its own layer names, the number of copper layers and the footprint of the component. Without them
    /// a query such as `IsTrack And OnLayer('Bottom Layer')` is not evaluated and its rule is passed over.
    pub fn scope_holds(&self, scope: &Scope, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
        if !matches!(scope, Scope::Query(_)) {
            return crate::rules::scope_matches_known(scope, o, kind, &Known::default());
        }
        let mut named = self
            .components
            .iter()
            .filter(|c| Some(c.designator.as_str()) == o.component);
        // components that share a designator but not the footprint: which one is meant is not known
        let footprint = named
            .next()
            .map(|c| c.footprint.as_str())
            .filter(|f| named.all(|c| c.footprint == *f));
        self.scope_holds_with_footprint(scope, o, kind, footprint)
    }

    /// Evaluate a scope with the exact owning component, including when designators are shared.
    pub fn scope_holds_for_component(
        &self,
        scope: &Scope,
        o: &ObjCtx,
        kind: Option<&str>,
        component: Option<ComponentId>,
    ) -> Option<bool> {
        let footprint = component
            .and_then(|id| self.component(id))
            .map(|c| c.footprint.as_str());
        self.scope_holds_with_footprint(scope, o, kind, footprint)
    }

    fn scope_holds_with_footprint(
        &self,
        scope: &Scope,
        o: &ObjCtx,
        kind: Option<&str>,
        footprint: Option<&str>,
    ) -> Option<bool> {
        let Scope::Query(q) = scope else {
            return crate::rules::scope_matches_known(scope, o, kind, &Known::default());
        };
        let layer_name = o.layer.map(|l| self.stackup.layer_name(l));
        let names = if q.to_ascii_lowercase().contains("existsonlayer") {
            self.copper_names()
        } else {
            Vec::new()
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let known = Known {
            copper_count: Some(self.copper_count()),
            layer_name: layer_name.as_deref(),
            footprint,
            all_layers: Some(&names),
            vias_on_all: self.vias_span_all(),
        };
        crate::rules::scope_matches_known(scope, o, kind, &known)
    }

    /// First enabled rule for the object descriptions on `layer`, with exact component identities.
    /// Pair scopes match in either order; same-net rules are skipped when the nets differ.
    pub fn rule_for_descs<F>(
        &self,
        kind_ok: F,
        a: &ObjDesc,
        b: Option<&ObjDesc>,
        layer: Option<Layer>,
    ) -> Option<&Rule>
    where
        F: Fn(&RuleKind) -> bool,
    {
        let (an, ac, ad) = self.ctx_names(a.net);
        let (bn, bc, bd) = self.ctx_names(b.and_then(|b| b.net));
        let comp = |o: &ObjDesc| {
            o.component
                .and_then(|id| self.component(id))
                .map(|c| c.designator.as_str())
        };
        let ca = ObjCtx {
            net: an,
            classes: &ac,
            layer,
            component: comp(a),
            diff_pair: ad,
        };
        let cb = ObjCtx {
            net: bn,
            classes: &bc,
            layer,
            component: b.and_then(comp),
            diff_pair: bd,
        };
        let same_net = b.is_some_and(|b| a.net.is_some() && a.net == b.net);
        resolve_scopes(
            self.rules
                .iter()
                .filter(|r| b.is_none() || same_net || r.net_scope != NetScope::SameNet),
            kind_ok,
            (&ca, a),
            b.map(|b| (&cb, b)),
            |s, (ctx, desc)| {
                self.scope_holds_for_component(s, ctx, Some(desc.query_kind()), desc.component)
            },
        )
        .0
    }

    /// Names of the copper layers from top to bottom.
    pub fn copper_names(&self) -> Vec<String> {
        (0..self.copper_count())
            .map(|l| self.stackup.layer_name(Layer::Copper(l)))
            .collect()
    }

    /// Is it unknown for a via of the board whether `scope` selects it, because the scope asks for `ExistsOnLayer` and
    /// the board has blind or buried vias ([`Board::scope_holds`] does not know the layers of one via)? The checks that
    /// ask the board pass over a rule with such a scope.
    pub fn scope_unknown_for_vias(&self, scope: &Scope) -> bool {
        let asks =
            matches!(scope, Scope::Query(q) if q.to_ascii_lowercase().contains("existsonlayer"));
        if !asks || self.vias_span_all() {
            return false;
        }
        // the answer depends on the net and the component of a via only
        let same: std::collections::BTreeSet<_> =
            self.vias.iter().map(|v| (v.net, v.component)).collect();
        same.into_iter().any(|(net, component)| {
            let (net, classes, diff_pair) = self.ctx_names(net);
            let component = component.and_then(|c| self.component(c));
            let via = ObjCtx {
                net,
                classes: &classes,
                layer: Some(Layer::MultiLayer),
                component: component.map(|c| c.designator.as_str()),
                diff_pair,
            };
            self.scope_holds(scope, &via, Some("Via")).is_none()
        })
    }

    /// No blind or buried vias: every via is on every copper layer.
    pub fn vias_span_all(&self) -> bool {
        let last = self.copper_count().saturating_sub(1);
        self.vias
            .iter()
            .all(|v| v.from.min(v.to) == 0 && v.from.max(v.to) >= last)
    }
}
