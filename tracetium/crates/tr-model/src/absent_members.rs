//! Members of net classes the board has no net for ([`crate::NetClass::absent`], QUEUE Q-487).
use crate::{BoardBuilder, NetClassId, NetId};

impl BoardBuilder {
    /// Make the nets that carry the name of an absent member of a net class members of it.
    pub fn join_absent_class_members(&mut self) {
        let b = self.board();
        let mut found: Vec<(NetClassId, Vec<(String, NetId)>)> = Vec::new();
        for c in b.net_classes().iter().filter(|c| !c.absent.is_empty()) {
            let net = |name: &String| b.net_by_name(name).map(|n| (name.clone(), n.id));
            let nets: Vec<_> = c.absent.iter().filter_map(net).collect();
            if !nets.is_empty() {
                found.push((c.id, nets));
            }
        }
        for (class, nets) in found {
            let Some(c) = self.net_class_mut(class) else {
                continue;
            };
            c.absent.retain(|a| !nets.iter().any(|(name, _)| name == a));
            for (_, net) in nets {
                if !c.nets.contains(&net) {
                    c.nets.push(net);
                }
            }
        }
    }
}
