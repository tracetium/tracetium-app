//! Check before a board file is written: every link of a pad or via to a template names a template of the file.
//!
//! `PadViaCacheLibraryLinksSection/Data` holds entries of 10 bytes, `u8 | u32 index | u8 kind (2 pad, 3 via) |
//! u32 template`. The template is a place in `PadViaLibraryCache/Data`: `u32 length | text of the library`, then per
//! template `u8 kind | u32 length | text`. The reference tool opens a board with a link to a template that is not
//! there without any object and without a message, so such a file is never made here.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::BTreeSet;

const LINKS: &str = "PadViaCacheLibraryLinksSection/Data";
const CACHE: &str = "PadViaLibraryCache/Data";
/// Bytes of one link.
const LINK_LEN: usize = 10;

fn find<'a>(streams: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a [u8]> {
    streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == key)
        .map(|(_, d)| d.as_slice())
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

/// How many whole templates `cache` holds; what follows a damaged one does not count.
fn templates(cache: &[u8]) -> usize {
    let block = |at: usize| -> Option<usize> {
        let len = usize::try_from(u32_at(cache, at)?).ok()?;
        let end = at.checked_add(4)?.checked_add(len)?;
        (end <= cache.len()).then_some(end)
    };
    let Some(mut at) = block(0) else { return 0 };
    let mut count = 0;
    while let Some(end) = block(at + 1) {
        at = end;
        count += 1;
    }
    count
}

/// The templates that `links` name and `cache` does not hold.
fn missing(links: Option<&[u8]>, cache: Option<&[u8]>) -> BTreeSet<u32> {
    let links = links.unwrap_or_default();
    if links.is_empty() {
        return BTreeSet::new();
    }
    let held = templates(cache.unwrap_or_default());
    links
        .chunks_exact(LINK_LEN)
        .filter_map(|link| u32_at(link, 6))
        .filter(|&t| usize::try_from(t).map_or(true, |t| t >= held))
        .collect()
}

/// Refuses `streams` when they link a template that is missing and was not missing in `before`, the file they were
/// made from. A file that came with such a link can still be saved: it does not get worse.
pub(crate) fn check_links(streams: &[(String, Vec<u8>)], before: &[u8]) -> crate::Result<()> {
    let now = missing(find(streams, LINKS), find(streams, CACHE));
    if now.is_empty() {
        return Ok(());
    }
    let old = crate::pcbwrite_remove::read_streams(before)?;
    let old = missing(find(&old, LINKS), find(&old, CACHE));
    if now.is_subset(&old) {
        return Ok(());
    }
    Err(crate::Error::Format(
        "the board was not saved: a pad or via would refer to a pad template that is not in the file, and RefEDA \
         would open such a board empty. The file on the disk is unchanged"
            .into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(kinds: &[u8]) -> Vec<u8> {
        let mut d = 4u32.to_le_bytes().to_vec();
        d.extend(b"|L=\0");
        for &k in kinds {
            d.push(k);
            d.extend(3u32.to_le_bytes());
            d.extend(b"|T\0");
        }
        d
    }

    fn links(templates: &[u32]) -> Vec<u8> {
        let mut d = Vec::new();
        for (n, t) in (0u32..).zip(templates) {
            d.push(0);
            d.extend(n.to_le_bytes());
            d.push(2);
            d.extend(t.to_le_bytes());
        }
        d
    }

    fn streams(l: &[u32], c: Option<Vec<u8>>) -> Vec<(String, Vec<u8>)> {
        let mut s = vec![(format!("/{LINKS}"), links(l))];
        s.extend(c.map(|c| (format!("/{CACHE}"), c)));
        s
    }

    fn file(s: &[(String, Vec<u8>)]) -> Vec<u8> {
        crate::records::compound_like_bytes(None, s).unwrap()
    }

    #[test]
    fn a_link_to_a_missing_template_is_refused() {
        let good = streams(&[0, 1, 1], Some(cache(&[2, 3])));
        let before = file(&good);
        assert!(check_links(&good, &before).is_ok());
        for bad in [
            streams(&[0, 2], Some(cache(&[2, 3]))),
            streams(&[0, u32::MAX], Some(cache(&[2, 3]))),
            streams(&[0], Some(cache(&[]))),
            streams(&[0], Some(Vec::new())),
            streams(&[0], None),
        ] {
            let e = check_links(&bad, &before).unwrap_err().to_string();
            assert!(e.contains("was not saved"), "{e}");
        }
        assert!(check_links(&streams(&[], None), &before).is_ok());
    }

    #[test]
    fn a_file_that_came_with_such_a_link_does_not_get_worse() {
        let before = file(&streams(&[0, 7], Some(cache(&[2]))));
        assert!(check_links(&streams(&[7, 0, 7], Some(cache(&[2]))), &before).is_ok());
        assert!(check_links(&streams(&[8, 0], Some(cache(&[2]))), &before).is_err());
    }

    #[test]
    fn a_damaged_list_of_templates_counts_only_whole_ones() {
        let whole = cache(&[2, 2, 3]);
        assert_eq!(templates(&whole), 3);
        assert_eq!(templates(&whole[..whole.len() - 1]), 2);
        let mut long = whole.clone();
        long[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(templates(&long), 0);
        for n in 0..whole.len() {
            templates(&whole[..n]);
        }
    }
}
