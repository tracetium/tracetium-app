//! One version read from its file, with what the reader could not use of it: two versions are only called the same
//! when everything of both could be compared.

use super::Kind;
use std::path::Path;
use tr_io_kicad::sexpr::{Doc, Node};
use tr_model::sch::Sheet;
use tr_model::Board;

/// So many notes of a file are quoted, the others are counted.
const QUOTED: usize = 4;

pub(super) enum Model {
    Sheet(Box<Sheet>),
    Board(Box<Board>),
}

/// A part of a file that is not in the model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gap {
    /// One sentence for the user.
    pub what: String,
    /// The part as the file spells it, where that is known: the same text in both versions is no difference.
    source: Option<String>,
}

impl From<String> for Gap {
    fn from(what: String) -> Gap {
        Gap { what, source: None }
    }
}

/// Leave out the parts that both versions spell alike: nobody reads them, but they are known to be the same.
pub(super) fn drop_same(old: &mut Vec<Gap>, new: &mut Vec<Gap>) {
    let same: Vec<Gap> = (old.iter())
        .filter(|g| g.source.is_some() && new.contains(g))
        .cloned()
        .collect();
    old.retain(|g| !same.contains(g));
    new.retain(|g| !same.contains(g));
}

/// Read a sheet or a board of either format. Second: what of the file is not in the model.
pub(super) fn file(path: &Path) -> Result<(Model, Vec<Gap>), String> {
    let failed = |e: String| format!("{}: {e}", path.display());
    let kind = Kind::of(&path.to_string_lossy())
        .ok_or_else(|| failed("no schematic sheet or board".to_string()))?;
    let kicad = crate::kicad::is_kicad_file(path);
    let bytes = std::fs::read(path).map_err(|e| crate::open_input::readable_io_error(&e, path))?;
    let name = super::file_name(path);
    let sheet = |s| Model::Sheet(Box::new(s));
    let board = |b| Model::Board(Box::new(b));
    Ok(match (kind, kicad) {
        (Kind::Sheet, true) => {
            let f = tr_io_kicad::sch_read::read_sch_bytes(&name, bytes)
                .map_err(|e| failed(e.to_string()))?;
            let mut gaps = kept(&f.doc, &f.kept);
            gaps.push(values(&f.doc));
            (sheet(f.sheet), gaps)
        }
        (Kind::Sheet, false) => {
            let (s, notes) = tr_io_refeda::schdoc::read_schdoc_bytes_reported(&name, &bytes)
                .map_err(|e| failed(e.to_string()))?;
            (sheet(s), notes.into_iter().map(Gap::from).collect())
        }
        (Kind::Board, true) => {
            let f = tr_io_kicad::pcb_read::read_pcb_bytes(&name, bytes)
                .map_err(|e| failed(e.to_string()))?;
            let mut gaps = kept(&f.doc, &f.kept);
            // where these are is not known: only the same text has the same ones
            let whole = values(&f.doc);
            let simplified = (f.approximated.iter())
                .map(|(what, n)| format!("{what} ({n})"))
                .chain(f.stack_notes);
            gaps.extend(simplified.map(|what| Gap {
                what,
                source: whole.source.clone(),
            }));
            gaps.push(whole);
            (board(f.board), gaps)
        }
        (Kind::Board, false) => {
            let (b, stats) =
                tr_io_refeda::pcbdoc::read_pcbdoc(path).map_err(|e| failed(e.to_string()))?;
            let gaps = stats.skipped.into_iter().chain(stats.notes);
            (board(b), gaps.map(Gap::from).collect())
        }
    })
}

/// What the objects of a KiCad file hold and the model does not: nobody lists it, so it is known to be the same only
/// when the whole text is.
fn values(doc: &Doc) -> Gap {
    Gap {
        what: "values of its objects that are not shown here, such as DNP, In BOM or a text size"
            .to_string(),
        source: Some(doc.root().map(|r| plain(r, doc.src())).unwrap_or_default()),
    }
}

/// The text of a list without what says nothing about the design: spaces, the program that wrote the file and the
/// ids of the objects.
fn plain(n: &Node, src: &str) -> String {
    fn add(n: &Node, src: &str, out: &mut String) {
        if let Some(text) = n.raw(src) {
            out.push_str(text);
        } else if !matches!(
            n.head(src),
            Some("uuid" | "tstamp" | "generator" | "generator_version")
        ) {
            out.push('(');
            n.items().iter().for_each(|i| add(i, src, out));
            out.push(')');
        }
        out.push(' ');
    }
    let mut out = String::new();
    add(n, src, &mut out);
    out
}

/// Do the two files hold the same? A KiCad file by its text ([`plain`]), any other one byte by byte.
pub(super) fn same_files(a: &Path, b: &Path) -> bool {
    let content = |p: &Path| {
        let bytes = std::fs::read(p).ok()?;
        if !crate::kicad::is_kicad_file(p) {
            return Some(bytes);
        }
        let doc = Doc::parse_bytes(bytes).ok()?;
        Some(plain(doc.root()?, doc.src()).into_bytes())
    };
    let a = content(a);
    a.is_some() && a == content(b)
}

/// "not shown: group (2)" for each kind of root list that has no object in the model, with its text.
fn kept(doc: &Doc, lists: &[(String, usize)]) -> Vec<Gap> {
    let src = doc.src();
    let text = |kind: &str| {
        let mut out = String::new();
        for n in doc.root().into_iter().flat_map(|r| r.children(src, kind)) {
            out.push_str(&plain(n, src));
        }
        out
    };
    let one = |(kind, n): &(String, usize)| Gap {
        what: format!("not shown: {kind} ({n})"),
        source: Some(text(kind)),
    };
    lists.iter().map(one).collect()
}

/// What of the file `path` could not be read. Nothing for a file that is not there (a document not saved yet).
pub(crate) fn gaps_of(path: &Path) -> Vec<Gap> {
    if !path.is_file() {
        return Vec::new();
    }
    match file(path) {
        Ok((_, gaps)) => gaps,
        Err(e) => vec![format!("its file cannot be read again: {e}").into()],
    }
}

/// The line about the gaps of the version `name`; `None` without one.
pub(crate) fn said(name: &str, gaps: &[Gap]) -> Option<String> {
    if gaps.is_empty() {
        return None;
    }
    let quoted: Vec<&str> = gaps.iter().take(QUOTED).map(|g| g.what.as_str()).collect();
    let quoted = quoted.join("; ");
    let more = match gaps.len().saturating_sub(QUOTED) {
        0 => String::new(),
        n => format!("; and {n} more"),
    };
    Some(format!(
        "{name}: not everything of the file could be read, and this is not compared – {quoted}{more}"
    ))
}
