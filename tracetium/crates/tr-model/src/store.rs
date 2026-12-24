//! `Store<I, T>`: objects of one kind ordered by ID (= creation order), O(log n) lookup by ID.

use serde::{Deserialize, Serialize};

/// Objects that carry their own ID.
pub trait HasId {
    type Id: Copy + Ord;
    fn id(&self) -> Self::Id;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Store<T> {
    items: Vec<T>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { items: Vec::new() }
    }
}

impl<T: HasId> Store<T> {
    /// Insert; IDs come from the board allocator, so they are always increasing → push keeps the order.
    pub(crate) fn insert(&mut self, t: T) {
        match self.items.last() {
            Some(l) if l.id() >= t.id() => {
                let pos = self.items.partition_point(|x| x.id() < t.id());
                assert!(
                    pos >= self.items.len() || self.items[pos].id() != t.id(),
                    "duplicate id"
                );
                self.items.insert(pos, t);
            }
            _ => self.items.push(t),
        }
    }
    fn pos(&self, id: T::Id) -> Option<usize> {
        self.items.binary_search_by(|x| x.id().cmp(&id)).ok()
    }
    pub fn get(&self, id: T::Id) -> Option<&T> {
        self.pos(id).map(|i| &self.items[i])
    }
    pub(crate) fn get_mut(&mut self, id: T::Id) -> Option<&mut T> {
        self.pos(id).map(move |i| &mut self.items[i])
    }
    pub(crate) fn remove(&mut self, id: T::Id) -> Option<T> {
        self.pos(id).map(|i| self.items.remove(i))
    }
    pub(crate) fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.items.retain(keep);
    }
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.items.iter()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn as_slice(&self) -> &[T] {
        &self.items
    }
}

impl<'a, T> IntoIterator for &'a Store<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

macro_rules! has_id {
    ($($t:ty => $id:ty),* $(,)?) => {$(
        impl HasId for $t { type Id = $id; fn id(&self) -> $id { self.id } }
    )*};
}
use crate::ids::*;
use crate::pcb::*;
use crate::rules::Rule;
has_id!(
    Net => NetId, NetClass => NetClassId, DiffPair => DiffPairId, Component => ComponentId, Pad => PadId,
    Track => TrackId, Arc => ArcId, Via => ViaId, Fill => FillId, Region => RegionId, Polygon => PolygonId,
    Text => TextId, Keepout => KeepoutId, Rule => RuleId, ComponentBody => BodyId
);
