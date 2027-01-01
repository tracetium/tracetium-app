//! What a board knows when a rule scope is evaluated.

use super::Board;
use crate::layer::Layer;
use crate::pcb::{ComponentClass, DiffPairClass};
use crate::rules::{Known, ObjCtx, Scope};
use std::collections::HashMap;

/// The reference tool's own classes that have every component / every differential pair of the board.
const ALL_COMPONENTS: &str = "All Components";
const ALL_DIFF_PAIRS: &str = "All Differential Pairs";

/// Object name → the classes it is in, in class order. A class is its name, whether it has every object, its members.
fn class_map<'a>(
    all: impl Iterator<Item = &'a str>,
    classes: impl Iterator<Item = (&'a str, bool, &'a Vec<String>)>,
) -> HashMap<&'a str, Vec<&'a str>> {
    let mut map: HashMap<&str, Vec<&str>> = all.map(|n| (n, Vec::new())).collect();
    for (class, every, members) in classes {
        if every {
            map.values_mut().for_each(|v| v.push(class));
            continue;
        }
        for m in members {
            match map.get_mut(m.as_str()) {
                Some(v) if v.last() != Some(&class) => v.push(class),
                _ => {}
            }
        }
    }
    map
}

impl Board {
    /// Does `scope` select the object? Like [`crate::rules::scope_matches_kind`], with what the board knows on top of
    /// the context: its own layer names, the number of copper layers and the footprint of the component. Without them
    /// a query such as `IsTrack And OnLayer('Bottom Layer')` is not evaluated and its rule is passed over.
    pub fn scope_holds(&self, scope: &Scope, o: &ObjCtx, kind: Option<&str>) -> Option<bool> {
        let asks = |word: &str| match scope {
            Scope::Query(q) => q.to_ascii_lowercase().contains(word),
            Scope::DiffPairClass(_) => word == "class",
            _ => false,
        };
        if !matches!(scope, Scope::Query(_) | Scope::DiffPairClass(_)) {
            return crate::rules::scope_matches_known(scope, o, kind, &Known::default());
        }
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
        let names = if asks("existsonlayer") {
            self.copper_names()
        } else {
            Vec::new()
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (component_classes, diff_pair_classes, unlisted_components, unlisted_pairs) =
            if asks("class") {
                (
                    o.component.map(|d| self.component_class_names(d)),
                    o.diff_pair.map(|d| self.diff_pair_class_names(d)),
                    self.unlisted_component_class_names(),
                    self.unlisted_diff_pair_class_names(),
                )
            } else {
                Default::default()
            };
        let known = Known {
            copper_count: Some(self.copper_count()),
            layer_name: layer_name.as_deref(),
            footprint,
            all_layers: Some(&names),
            vias_on_all: self.vias_span_all(),
            component_classes: Some(component_classes.as_deref().unwrap_or_default()),
            diff_pair_classes: Some(diff_pair_classes.as_deref().unwrap_or_default()),
            unlisted_component_classes: &unlisted_components,
            unlisted_diff_pair_classes: &unlisted_pairs,
        };
        crate::rules::scope_matches_known(scope, o, kind, &known)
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

    /// Names of every component class `designator` is in, the reference tool's own ones included: "All Components" has
    /// every component, the others the members the file lists.
    pub fn component_class_names(&self, designator: &str) -> Vec<&str> {
        let own = |c: &ComponentClass| c.auto && c.name == ALL_COMPONENTS;
        self.component_classes
            .iter()
            .filter(|c| own(c) || c.members.iter().any(|m| m == designator))
            .map(|c| c.name.as_str())
            .collect()
    }

    /// Names of every differential pair class the pair `name` is in ("All Differential Pairs" has every pair).
    pub fn diff_pair_class_names(&self, name: &str) -> Vec<&str> {
        let own = |c: &DiffPairClass| c.auto && c.name == ALL_DIFF_PAIRS;
        self.diff_pair_classes
            .iter()
            .filter(|c| own(c) || c.members.iter().any(|m| m == name))
            .map(|c| c.name.as_str())
            .collect()
    }

    /// [`Board::component_class_names`] of every component at once, by designator.
    pub fn component_class_map(&self) -> HashMap<&str, Vec<&str>> {
        let all = self.components.iter().map(|c| c.designator.as_str());
        let of = |c: &'_ ComponentClass| c.auto && c.name == ALL_COMPONENTS;
        let list = self
            .component_classes
            .iter()
            .map(|c| (c.name.as_str(), of(c), &c.members));
        class_map(all, list)
    }

    /// [`Board::diff_pair_class_names`] of every pair at once, by name.
    pub fn diff_pair_class_map(&self) -> HashMap<&str, Vec<&str>> {
        let all = self.diff_pairs.iter().map(|d| d.name.as_str());
        let of = |c: &'_ DiffPairClass| c.auto && c.name == ALL_DIFF_PAIRS;
        let list = self
            .diff_pair_classes
            .iter()
            .map(|c| (c.name.as_str(), of(c), &c.members));
        class_map(all, list)
    }

    /// The reference tool's own component classes without members: who is in them is not known.
    pub fn unlisted_component_class_names(&self) -> Vec<&str> {
        self.component_classes
            .iter()
            .filter(|c| c.auto && c.members.is_empty() && c.name != ALL_COMPONENTS)
            .map(|c| c.name.as_str())
            .collect()
    }

    /// The reference tool's own differential pair classes without members: who is in them is not known.
    pub fn unlisted_diff_pair_class_names(&self) -> Vec<&str> {
        self.diff_pair_classes
            .iter()
            .filter(|c| c.auto && c.members.is_empty() && c.name != ALL_DIFF_PAIRS)
            .map(|c| c.name.as_str())
            .collect()
    }
}
