//! Stable object IDs.
//!
//! Every object in a [`crate::Board`] has an ID that is unique **within that board across all object kinds**, allocated
//! from one monotonically increasing counter and **never reused** (also not after the object is removed). IDs survive
//! edits, undo/redo and save/load of our own snapshot; they are not stored in RefEDA files (a reader assigns fresh IDs in
//! file order, so the same file read twice gives the same IDs).
//!
//! The typed wrappers (`NetId`, `PadId`, …) all wrap the same `u64` space, so an [`ObjectId`] can name any object.

use serde::{Deserialize, Serialize};

/// Untyped object ID (any kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

macro_rules! typed_id {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
        impl From<$name> for ObjectId { fn from(v: $name) -> ObjectId { ObjectId(v.0) } }
        impl $name { pub fn raw(self) -> u64 { self.0 } }
    )*};
}

typed_id!(
    NetId,
    NetClassId,
    DiffPairId,
    ComponentId,
    PadId,
    TrackId,
    ArcId,
    ViaId,
    FillId,
    RegionId,
    PolygonId,
    TextId,
    KeepoutId,
    RuleId,
    CutoutId,
    /// 3D body of a component (STEP model reference or extruded body) – since 0.3.0.
    BodyId
);

/// Monotonic allocator. `next` is the next ID handed out; never decreases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdAllocator {
    next: u64,
}

impl Default for IdAllocator {
    fn default() -> Self {
        IdAllocator { next: 1 }
    }
}

impl IdAllocator {
    pub fn alloc(&mut self) -> u64 {
        let v = self.next;
        self.next += 1;
        v
    }
    pub fn peek(&self) -> u64 {
        self.next
    }
}
