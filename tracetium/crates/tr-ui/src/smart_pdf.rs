//! The bookmarks of File › Smart PDF… (Q-418): the sheets below the sheets that place them, then the board pages.

use std::collections::HashMap;
use tr_out::pdf_outline::Bookmark;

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
/// place comes last. Sheets of one file name in different folders are listed with their folder.
pub(crate) fn sheet_bookmarks(
    pages: &HashMap<String, usize>,
    top: &[String],
    children: &HashMap<String, Vec<String>>,
) -> Vec<Bookmark> {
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
    let mut out: Vec<Bookmark> = top
        .iter()
        .filter_map(|doc| sheet(doc, &mut left, children, &title))
        .collect();
    let mut rest: Vec<(usize, String)> = left.iter().map(|(d, p)| (*p, d.clone())).collect();
    rest.sort();
    out.extend(
        rest.iter()
            .filter_map(|(_, doc)| sheet(doc, &mut left, children, &title)),
    );
    out
}

/// The bookmark of `doc` and of the sheets below it that are still in `left`.
fn sheet(
    doc: &str,
    left: &mut HashMap<String, usize>,
    children: &HashMap<String, Vec<String>>,
    title: &dyn Fn(&str) -> String,
) -> Option<Bookmark> {
    let page = left.remove(doc)?;
    let below = children.get(doc).map_or(&[][..], Vec::as_slice);
    Some(Bookmark {
        title: title(doc),
        page: Some(page),
        at: None,
        children: below
            .iter()
            .filter_map(|c| sheet(c, left, children, title))
            .collect(),
        open: true,
    })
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
        text(&sheet_bookmarks(
            &pages.map(|(i, d)| (d.to_string(), i)).collect(),
            &own(top),
            &children.collect(),
        ))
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
}
