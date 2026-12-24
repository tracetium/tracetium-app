//! Bookmarks of a PDF file (the document outline, ISO 32000-1 §12.3.3), written by [`crate::pdf::write_pdf_bookmarks`].

use crate::pdf::{info_string, n, PT_PER_MM};
use std::fmt::Write as _;

/// One bookmark.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bookmark {
    /// Any letters; control characters (a line break) are written as spaces.
    pub title: String,
    /// The page it opens, 0 = the first one. `None`, or a page the file does not have: a heading without a target.
    pub page: Option<usize>,
    /// The place on the page that goes to the upper left corner of the window: x and y in mm from the lower left
    /// corner of the page. `None` shows the whole page.
    pub at: Option<(f64, f64)>,
    pub children: Vec<Bookmark>,
    /// The bookmarks below are shown when the file is opened.
    pub open: bool,
}

impl Bookmark {
    /// A bookmark for a whole page.
    pub fn page(title: impl Into<String>, page: usize) -> Bookmark {
        Bookmark {
            title: title.into(),
            page: Some(page),
            ..Default::default()
        }
    }
}

/// A bookmark and its neighbours; the numbers are places in the list.
struct Item<'a> {
    of: &'a Bookmark,
    parent: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
    /// How many bookmarks show below this one when it is open.
    shown: usize,
}

/// The bookmarks in the order they are listed, each before the ones below it. Without recursion: the depth is the
/// caller's.
fn items(tree: &[Bookmark]) -> Vec<Item<'_>> {
    let mut out: Vec<Item<'_>> = Vec::new();
    let mut todo: Vec<(&Bookmark, Option<usize>)> = tree.iter().rev().map(|b| (b, None)).collect();
    let mut last_top = None;
    while let Some((of, parent)) = todo.pop() {
        let i = out.len();
        let prev = match parent {
            Some(p) => {
                out[p].first.get_or_insert(i);
                out[p].last.replace(i)
            }
            None => last_top.replace(i),
        };
        if let Some(p) = prev {
            out[p].next = Some(i);
        }
        out.push(Item {
            of,
            parent,
            prev,
            next: None,
            first: None,
            last: None,
            shown: 0,
        });
        todo.extend(of.children.iter().rev().map(|c| (c, Some(i))));
    }
    // every bookmark comes after its parent: from the end each one is complete before it is added
    for i in (0..out.len()).rev() {
        if let Some(p) = out[i].parent {
            out[p].shown += 1 + if out[i].of.open { out[i].shown } else { 0 };
        }
    }
    out
}

/// The outline objects for `tree`: the root as object number `first_obj`, then one per bookmark. `page_obj` gives the
/// object number of a page, `None` for a page the file does not have. Empty without bookmarks.
pub(crate) fn objects(
    tree: &[Bookmark],
    first_obj: usize,
    page_obj: impl Fn(usize) -> Option<usize>,
) -> Vec<Vec<u8>> {
    let items = items(tree);
    let Some(last) = items.iter().rposition(|i| i.parent.is_none()) else {
        return Vec::new();
    };
    let num = |i: usize| first_obj + 1 + i;
    let top = items.iter().filter(|i| i.parent.is_none());
    let shown: usize = top.map(|i| 1 + if i.of.open { i.shown } else { 0 }).sum();
    let mut out = Vec::with_capacity(items.len() + 1);
    out.push(
        format!(
            "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {shown} >>",
            num(0),
            num(last)
        )
        .into_bytes(),
    );
    for i in &items {
        let title: String =
            i.of.title
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
        let mut o = format!(
            "<< /Title {} /Parent {} 0 R",
            info_string(&title),
            i.parent.map_or(first_obj, num)
        );
        for (key, to) in [
            ("Prev", i.prev),
            ("Next", i.next),
            ("First", i.first),
            ("Last", i.last),
        ] {
            if let Some(to) = to {
                let _ = write!(o, " /{key} {} 0 R", num(to));
            }
        }
        if i.shown > 0 {
            let sign = if i.of.open { "" } else { "-" };
            let _ = write!(o, " /Count {sign}{}", i.shown);
        }
        if let Some(page) = i.of.page.and_then(&page_obj) {
            let _ = write!(o, " /Dest [{page} 0 R ");
            match i.of.at {
                Some((x, y)) => {
                    o.push_str("/XYZ ");
                    n(&mut o, x * PT_PER_MM);
                    n(&mut o, y * PT_PER_MM);
                    o.push_str("null]");
                }
                None => o.push_str("/Fit]"),
            }
        }
        o.push_str(" >>");
        out.push(o.into_bytes());
    }
    out
}
