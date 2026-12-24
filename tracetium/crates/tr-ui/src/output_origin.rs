//! Which origin the Gerber files of an output folder count from: the board origin, or the absolute one where an OutJob
//! output asks for it. Files an earlier run left in a folder keep the origin of that run, and a folder sent to a board
//! house with both has its holes off the copper.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tr_model::units::{from_refeda, UNITS_PER_MM};
use tr_model::{Point, Rect};

/// The farthest origin accepted from a header: 1 km in 1/10000 mil.
const MAX_STEPS: u64 = (1_000_000 * UNITS_PER_MM / 254) as u64;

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

/// The point the Gerber files of `dir` count from, by their own headers (the board may have got another origin since
/// they were written); 0/0 where no file states one. The error names what the files say when that is no single point.
pub(crate) fn of_folder(dir: &Path) -> Result<Point, String> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let stated: BTreeSet<Option<String>> = entries.filter_map(|e| origin_of(&e.path())).collect();
    if stated.len() > 1 {
        return Err("the files count from different origins".into());
    }
    let Some(text) = stated.into_iter().next().flatten() else {
        return Ok(Point::ORIGIN);
    };
    // in 1/10000 mil; a KiCad board may lie farther out than the 32 bits of a PcbDoc, up to 1 km
    let number = |t: &str| {
        let steps = t.trim().parse::<i64>().ok()?;
        (steps.unsigned_abs() <= MAX_STEPS).then(|| from_refeda(steps))
    };
    let point = text.split_once('|');
    point
        .and_then(|(x, y)| Some(Point::new(number(x)?, number(y)?)))
        .ok_or_else(|| "the origin in their headers cannot be read".into())
}

/// Move the findings of files that count from `origin` onto the board they were made from.
pub(crate) fn onto_board(result: &mut tr_check::dfm::DfmResult, origin: Point) {
    for f in &mut result.findings {
        let v = &mut f.violation;
        v.at = v.at + origin;
        v.bbox = Rect::new(v.bbox.min + origin, v.bbox.max + origin);
        v.line = v.line.map(|(a, b)| (a + origin, b + origin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_beyond_the_range_of_a_pcbdoc_is_read_up_to_1_km() {
        let dir = std::env::temp_dir().join(format!("tr-ui-far-origin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |x: &str| {
            let text = format!("%FSLAX46Y46*%\nG04 Board_Origin={x}|-{x}*\nM02*\n");
            std::fs::write(dir.join("top.gbr"), text).unwrap();
            of_folder(&dir)
        };
        // one step is 2.54 nm
        assert_eq!(read("2400000000"), Ok(Point::mm(6096.0, -6096.0)));
        assert_eq!(read("393700000000"), Ok(Point::mm(999_998.0, -999_998.0)));
        for bad in [
            "393700800000",
            "9223372036854775807",
            "99999999999999999999",
            "x",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
