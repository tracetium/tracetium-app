//! Which origin the Gerber files of an output folder count from. A Gerber X2 output counts from the board origin, the
//! other outputs from the absolute one; files an earlier run left in a folder keep the origin of that run, and a
//! folder sent to a board house with both has its holes off the copper.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the header of a Gerber file says about its origin: the value of `G04 Board_Origin=…`, or `None` = absolute.
/// The outer `None` = no Gerber file this program can tell the origin of.
fn origin_of(path: &Path) -> Option<Option<String>> {
    use std::io::Read;
    // `.gbr` as well as the usual extensions (`.GTL`, `.GKO`, …)
    let named = path.is_file() && crate::fab_view::is_fabrication_file(path);
    let mut head = Vec::new();
    let file = named.then(|| std::fs::File::open(path).ok())??;
    // the legend of a drill drawing stands before the format statement
    file.take(64 * 1024).read_to_end(&mut head).ok()?;
    if !tr_out::gerber::is_gerber(&head) {
        return None;
    }
    let head = String::from_utf8_lossy(&head);
    if let Some((_, rest)) = head.split_once("G04 Board_Origin=") {
        return Some(Some(rest.split('*').next()?.to_string()));
    }
    // a file of another program without the comment may count from anywhere
    // (plain files have no attributes, only the comment of the first line)
    let ours =
        head.starts_with("G04 Tracetium ") || head.contains("%TF.GenerationSoftware,Tracetium,");
    ours.then_some(None)
}

/// One warning per folder of the `written` files that also holds Gerber files counting from another origin, with their
/// names. Nothing is deleted.
pub(crate) fn warnings(written: &[PathBuf]) -> Vec<String> {
    let mut folders: BTreeMap<&Path, Option<String>> = BTreeMap::new();
    for file in written {
        if let (Some(dir), Some(origin)) = (file.parent(), origin_of(file)) {
            folders.entry(dir).or_insert(origin);
        }
    }
    let mut out = Vec::new();
    for (dir, origin) in folders {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut others: Vec<String> = entries
            .filter(|e| origin_of(&e.path()).is_some_and(|o| o != origin))
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        if others.is_empty() {
            continue;
        }
        others.sort();
        out.push(format!(
            "[Warning] {}: files of an earlier output count from another origin than the new ones, holes and copper do not match: {}. Delete them before you send the folder.",
            dir.display(),
            others.join(", ")
        ));
    }
    out
}
