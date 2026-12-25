//! Members of net classes the board has no net for ([`crate::NetClass::absent`], QUEUE Q-487).
use crate::{BoardBuilder, NetClassId, NetId};

impl BoardBuilder {
    /// Make the net `net`, new or renamed, a member of the net classes that list its name without a net.
    pub fn join_absent_class_members(&mut self, net: NetId) {
        let Some(name) = self.board().net(net).map(|n| n.name.clone()) else {
            return;
        };
        let classes = self.board().net_classes().iter();
        let of: Vec<NetClassId> = classes
            .filter(|c| c.absent.contains(&name))
            .map(|c| c.id)
            .collect();
        for class in of {
            let Some(c) = self.net_class_mut(class) else {
                continue;
            };
            c.absent.retain(|a| *a != name);
            if !c.nets.contains(&net) {
                c.nets.push(net);
            }
        }
    }
}
