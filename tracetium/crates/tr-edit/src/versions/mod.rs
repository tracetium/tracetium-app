//! Two versions of one schematic sheet or one board compared object by object (Show Physical Differences and
//! Compare Versions): what was removed, added or changed, and how. Pure: two models in, a list out.
//!
//! * [`sheets`]: objects are paired by their stored `UniqueID`, else by content and place. A component, a sheet
//!   symbol or a directive is ONE object with everything it owns, so a moved part is one change.
//! * [`boards`]: components are paired by the unique id of their schematic part, else by designator; free
//!   primitives have no stored id and are paired by place, then by a shared end or as the only one left of their kind.
//!
//! A pair is only made when it is unambiguous. What cannot be paired is listed as removed and added.

mod board;
mod sheet;

pub use board::boards;
pub use sheet::sheets;

use tr_model::sch::SchId;
use tr_model::{ObjectId, Point};

/// What happened to an object between the old and the new version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Change {
    Removed,
    Added,
    Changed,
}

impl Change {
    /// Every kind, in list order.
    pub const ALL: [Change; 3] = [Change::Removed, Change::Added, Change::Changed];
    /// The word shown for it.
    pub fn label(self) -> &'static str {
        match self {
            Change::Removed => "Removed",
            Change::Added => "Added",
            Change::Changed => "Changed",
        }
    }
    /// The sign shown with it, so that the kinds are told apart without colours.
    pub fn sign(self) -> &'static str {
        match self {
            Change::Removed => "−",
            Change::Added => "+",
            Change::Changed => "≠",
        }
    }
}

/// An object of one version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjRef {
    Sheet(SchId),
    /// An object of the sheet's second list (`Sheet::additional`), by index.
    Additional(usize),
    Board(ObjectId),
    /// A dimension of the board, by index.
    Dimension(usize),
}

/// One property that differs. Without `old` and `new` the text of `what` says it all ("moved 2.000 mm").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub what: String,
    pub old: String,
    pub new: String,
}

impl Detail {
    pub(crate) fn said(what: impl Into<String>) -> Detail {
        Detail {
            what: what.into(),
            old: String::new(),
            new: String::new(),
        }
    }
    pub(crate) fn of(
        what: impl Into<String>,
        old: impl Into<String>,
        new: impl Into<String>,
    ) -> Detail {
        Detail {
            what: what.into(),
            old: old.into(),
            new: new.into(),
        }
    }
    /// One line: "value 10k → 22k".
    pub fn text(&self) -> String {
        if self.old.is_empty() && self.new.is_empty() {
            return self.what.clone();
        }
        let shown = |s: &str| {
            if s.is_empty() {
                "(empty)".to_string()
            } else {
                s.to_string()
            }
        };
        format!("{} {} → {}", self.what, shown(&self.old), shown(&self.new))
    }
}

/// One difference between two versions.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub change: Change,
    /// What the object is: "Component", "Wire", "Track".
    pub kind: String,
    /// Its name or place, when it has one: "R1", "GND", "Top Layer".
    pub name: String,
    /// What differs (a changed object only).
    pub details: Vec<Detail>,
    /// The object in the old / new version. Both `None` = a setting of the document without a place.
    pub old: Option<ObjRef>,
    pub new: Option<ObjRef>,
    /// Where the object is (new version when it has it, else old); `None` = a setting of the document.
    pub at: Option<Point>,
}

impl Difference {
    /// The object in words: "Component R1", "Wire".
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            self.kind.clone()
        } else {
            format!("{} {}", self.kind, self.name)
        }
    }
    /// One line for a list: "R1 moved 2.000 mm, value 10k → 22k". Long lists of details end with their number.
    pub fn summary(&self) -> String {
        const SHOWN: usize = 3;
        if self.details.is_empty() {
            return self.title();
        }
        let head = if self.kind == "Component" && !self.name.is_empty() {
            self.name.clone()
        } else {
            self.title()
        };
        let mut said: Vec<String> = self.details.iter().take(SHOWN).map(Detail::text).collect();
        if self.details.len() > SHOWN {
            said.push(format!("{} more", self.details.len() - SHOWN));
        }
        format!("{head} {}", said.join(", "))
    }
}

/// List order: removed, added, changed; inside each by title, then by place.
pub(crate) fn sorted(mut v: Vec<Difference>) -> Vec<Difference> {
    v.sort_by_cached_key(|d| (d.change, d.title(), d.at.map(|p| (p.x, p.y))));
    v
}

/// `p - from`, held inside ±`i64::MAX`: a damaged file can name any place.
pub(crate) fn apart(p: Point, from: Point) -> Point {
    let d = |p: i64, from: i64| p.saturating_sub(from).max(-i64::MAX);
    Point::new(d(p.x, from.x), d(p.y, from.y))
}

/// "moved 2.000 mm".
pub(crate) fn moved(from: Point, to: Point) -> Detail {
    let d = apart(to, from);
    let mm = tr_model::units::to_mm(d.x).hypot(tr_model::units::to_mm(d.y));
    Detail::said(format!("moved {mm:.3} mm"))
}
