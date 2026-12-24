//! What a board knows when a rule scope is evaluated.

use super::Board;
use crate::layer::Layer;
use crate::rules::{Known, ObjCtx, Scope};

impl Board {
    /// Does `scope` select the object? Like [`crate::rules::scope_matches_kind`], with what the board knows on top of
    /// the context: its own layer names, the number of copper layers and the footprint of the component. Without them
    /// a query such as `IsTrack And OnLayer('Bottom Layer')` is not evaluated and its rule is passed over.
    pub fn scope_holds(&self, scope: &Scope, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
        let Scope::Query(q) = scope else {
            return crate::rules::scope_matches_known(scope, o, kind, &Known::default());
        };
        let layer_name = o.layer.map(|l| self.stackup.layer_name(l));
        let mut named = self
            .components
            .iter()
            .filter(|c| Some(c.designator.as_str()) == o.component);
        // components that share a designator but not the footprint: which one is meant is not known
        let footprint = named
            .next()
            .map(|c| c.footprint.as_str())
            .filter(|f| named.all(|c| c.footprint == *f));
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

    /// Names of the copper layers from top to bottom.
    pub fn copper_names(&self) -> Vec<String> {
        (0..self.copper_count())
            .map(|l| self.stackup.layer_name(Layer::Copper(l)))
            .collect()
    }

    /// No blind or buried vias: every via is on every copper layer.
    pub fn vias_span_all(&self) -> bool {
        let last = self.copper_count().saturating_sub(1);
        self.vias
            .iter()
            .all(|v| v.from.min(v.to) == 0 && v.from.max(v.to) >= last)
    }
}
