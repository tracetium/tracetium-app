//! The bookmarks of File › Smart PDF… (Q-418): the sheets below the sheets that place them, then the board pages.

use std::collections::HashMap;
use tr_out::pdf_outline::Bookmark;

/// Maximum nesting depth for sheet bookmarks; deeper sheets are listed at the top level with a warning.
pub(crate) const MAX_SHEET_DEPTH: usize = 256;

/// The bookmark of a document with `children` below it; it opens the first page of its content.
pub(crate) fn heading(path: &str, children: Vec<Bookmark>) -> Bookmark {
    Bookmark {
        title: file_name(path),
        page: children.first().and_then(|c| c.page),
        at: None,
        children,
        open: true,
    }
}

/// One bookmark per sheet of `pages` (document → page number): the top sheets, below each sheet the sheets of its
/// sheet symbols. A sheet that several sheets place is listed once, below the first; one that only sheets below itself
/// place comes last. Sheets of one file name in different folders are listed with their folder. Hierarchies deeper
/// than [`MAX_SHEET_DEPTH`] are flattened at the top level and return a warning message.
pub(crate) fn sheet_bookmarks(
    pages: &HashMap<String, usize>,
    top: &[String],
    children: &HashMap<String, Vec<String>>,
) -> (Vec<Bookmark>, Option<String>) {
    let mut same_name: HashMap<String, usize> = HashMap::new();
    for doc in pages.keys() {
        *same_name.entry(file_name(doc).to_lowercase()).or_default() += 1;
    }
    let title = |doc: &str| {
        let name = file_name(doc);
        if same_name.get(&name.to_lowercase()).is_some_and(|n| *n > 1) {
            doc.to_string()
        } else {
            name
        }
    };
    let mut left = pages.clone();
    let mut depth_exceeded = false;
    let mut out: Vec<Bookmark> = top
        .iter()
        .filter_map(|doc| sheet(doc, &mut left, children, &title, &mut depth_exceeded))
        .collect();
    let mut rest: Vec<(usize, String)> = left.iter().map(|(d, p)| (*p, d.clone())).collect();
    rest.sort();
    out.extend(
        rest.iter()
            .filter_map(|(_, doc)| sheet(doc, &mut left, children, &title, &mut depth_exceeded)),
    );
    let warning = depth_exceeded.then(|| {
        format!(
            "Smart PDF: sheet hierarchy deeper than {MAX_SHEET_DEPTH} levels; deeper sheets are listed at the top level"
        )
    });
    (out, warning)
}

/// The bookmark of `doc` and of the sheets below it that are still in `left`, built iteratively within
/// [`MAX_SHEET_DEPTH`].
fn sheet<'a>(
    doc: &str,
    left: &mut HashMap<String, usize>,
    children: &'a HashMap<String, Vec<String>>,
    title: &dyn Fn(&str) -> String,
    depth_exceeded: &mut bool,
) -> Option<Bookmark> {
    let page = left.remove(doc)?;
    let mut stack: Vec<(Bookmark, std::slice::Iter<'a, String>)> = vec![(
        Bookmark {
            title: title(doc),
            page: Some(page),
            at: None,
            children: Vec::new(),
            open: true,
        },
        children.get(doc).map_or(&[][..], Vec::as_slice).iter(),
    )];
    while let Some(top) = stack.last_mut() {
        if let Some(child) = top.1.next() {
            if stack.len() >= MAX_SHEET_DEPTH {
                if left.contains_key(child.as_str()) {
                    *depth_exceeded = true;
                }
                continue;
            }
            if let Some(child_page) = left.remove(child.as_str()) {
                stack.push((
                    Bookmark {
                        title: title(child),
                        page: Some(child_page),
                        at: None,
                        children: Vec::new(),
                        open: true,
                    },
                    children
                        .get(child.as_str())
                        .map_or(&[][..], Vec::as_slice)
                        .iter(),
                ));
            }
        } else if let Some((done, _)) = stack.pop() {
            if let Some((parent, _)) = stack.last_mut() {
                parent.children.push(done);
            } else {
                return Some(done);
            }
        }
    }
    None
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `title page [below]` of every bookmark.
    fn text(b: &[Bookmark]) -> String {
        let one = |b: &Bookmark| {
            let page = b.page.map_or(-1, |p| p as i64);
            format!("{} {page} [{}]", b.title, text(&b.children))
        };
        b.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    fn run(pages: &[&str], top: &[&str], children: &[(&str, &[&str])]) -> String {
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let pages = pages.iter().enumerate();
        let children = children.iter().map(|(d, c)| (d.to_string(), own(c)));
        let (marks, warning) = sheet_bookmarks(
            &pages.map(|(i, d)| (d.to_string(), i)).collect(),
            &own(top),
            &children.collect(),
        );
        assert!(warning.is_none());
        text(&marks)
    }

    #[test]
    fn sheets_are_below_the_sheet_that_places_them_first() {
        assert_eq!(
            run(
                &["a.SchDoc", "sub\\b.SchDoc", "top.SchDoc", "c.SchDoc"],
                &["top.SchDoc"],
                &[
                    ("top.SchDoc", &["sub\\b.SchDoc", "a.SchDoc"]),
                    ("sub\\b.SchDoc", &["c.SchDoc"]),
                    ("a.SchDoc", &["c.SchDoc"]),
                ],
            ),
            "top.SchDoc 2 [b.SchDoc 1 [c.SchDoc 3 []], a.SchDoc 0 []]"
        );
    }

    #[test]
    fn sheets_of_one_file_name_show_their_folder() {
        assert_eq!(
            run(
                &["a\\In.SchDoc", "b\\in.SchDoc", "c\\x"],
                &["a\\In.SchDoc", "b\\in.SchDoc", "c\\x"],
                &[]
            ),
            "a\\In.SchDoc 0 [], b\\in.SchDoc 1 [], x 2 []"
        );
    }

    #[test]
    fn sheets_in_a_circle_and_sheets_without_a_page() {
        assert_eq!(
            run(
                &["top", "x", "y"],
                &["top", "unreadable"],
                &[("top", &["gone"]), ("x", &["y"]), ("y", &["x"])],
            ),
            "top 0 [], x 1 [y 2 []]"
        );
        assert_eq!(run(&[], &[], &[]), "");
        assert_eq!(heading("p/B.PcbDoc", Vec::new()).page, None);
    }

    fn chain(count: usize) -> (HashMap<String, usize>, HashMap<String, Vec<String>>) {
        let pages: HashMap<String, usize> = (0..count)
            .map(|i| (format!("sheet{i}.SchDoc"), i))
            .collect();
        let children: HashMap<String, Vec<String>> = (0..count.saturating_sub(1))
            .map(|i| {
                (
                    format!("sheet{i}.SchDoc"),
                    vec![format!("sheet{}.SchDoc", i + 1)],
                )
            })
            .collect();
        (pages, children)
    }

    fn walk_pages(marks: &[Bookmark]) -> (Vec<usize>, usize) {
        let mut pages = Vec::new();
        let mut max_depth = 0;
        let mut stack: Vec<(&Bookmark, usize)> = marks.iter().rev().map(|b| (b, 1)).collect();
        while let Some((b, depth)) = stack.pop() {
            max_depth = max_depth.max(depth);
            if let Some(p) = b.page {
                pages.push(p);
            }
            for c in b.children.iter().rev() {
                stack.push((c, depth + 1));
            }
        }
        (pages, max_depth)
    }

    #[test]
    fn deep_sheet_hierarchy_is_bounded_and_reported_without_stack_overflow() {
        let count = 20_000;
        let (pages, children) = chain(count);
        let result = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let (marks, warning) =
                    sheet_bookmarks(&pages, &["sheet0.SchDoc".into()], &children);
                let warning = warning.expect("deep hierarchy should produce a warning");
                assert!(warning.contains(&MAX_SHEET_DEPTH.to_string()), "{warning}");
                assert_eq!(marks.len(), count.div_ceil(MAX_SHEET_DEPTH));
                let (mut seen, max_depth) = walk_pages(&marks);
                assert_eq!(max_depth, MAX_SHEET_DEPTH);
                seen.sort_unstable();
                assert_eq!(seen, (0..count).collect::<Vec<_>>());
                // Drop normally to verify destruction also fits comfortably on the stack.
            })
            .unwrap()
            .join();
        assert!(result.is_ok(), "deep sheet hierarchy aborted or panicked");
    }

    #[test]
    fn hierarchy_depth_boundary_warns_only_above_limit() {
        let (pages, children) = chain(MAX_SHEET_DEPTH);
        let (marks, warning) = sheet_bookmarks(&pages, &["sheet0.SchDoc".into()], &children);
        assert!(warning.is_none());
        assert_eq!(marks.len(), 1);
        let (mut seen, max_depth) = walk_pages(&marks);
        assert_eq!(max_depth, MAX_SHEET_DEPTH);
        seen.sort_unstable();
        assert_eq!(seen, (0..MAX_SHEET_DEPTH).collect::<Vec<_>>());

        let (pages, mut children) = chain(MAX_SHEET_DEPTH);
        children.insert(
            format!("sheet{}.SchDoc", MAX_SHEET_DEPTH - 1),
            vec!["sheet0.SchDoc".into()],
        );
        let (marks, warning) = sheet_bookmarks(&pages, &["sheet0.SchDoc".into()], &children);
        assert!(warning.is_none());
        assert_eq!(marks.len(), 1);
        assert_eq!(walk_pages(&marks).1, MAX_SHEET_DEPTH);

        let (pages, children) = chain(MAX_SHEET_DEPTH + 1);
        let (marks, warning) = sheet_bookmarks(&pages, &["sheet0.SchDoc".into()], &children);
        let warning = warning.expect("depth above limit should warn");
        assert!(warning.contains(&MAX_SHEET_DEPTH.to_string()), "{warning}");
        assert_eq!(marks.len(), 2);
        let (mut seen, max_depth) = walk_pages(&marks);
        assert_eq!(max_depth, MAX_SHEET_DEPTH);
        seen.sort_unstable();
        assert_eq!(seen, (0..=MAX_SHEET_DEPTH).collect::<Vec<_>>());
    }
}
